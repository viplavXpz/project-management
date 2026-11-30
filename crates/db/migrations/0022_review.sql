-- Plan 4: client review. Comments (client drafts, sent and studio-logged feedback, studio
-- comments), assignments, addressed-in marks, conflict flags, rounds, approvals, extra-round
-- requests and comment snapshots, with audience-exact row-level security; the review columns
-- of versions, files and milestones; Plan 3B's on-behalf primitive widened to review decisions.
-- This migration carries every Plan 4 slice's schema (D42); slices write no migration.
--
-- 1. Altered tables: versions (review window stamps), files (the studio's 3D look for clients,
--    D36), milestones (review reopen).
-- 2. New tables: rounds, comments, comment_assignments, comment_addresses, conflict_flags,
--    approvals, approval_requests, comment_snapshots.
-- 3. The review window (`app.allow_review_write`, Concurrency rule 7): a transaction-local
--    setting opened by db::review_core::allowing_review_write. The client policies that move a
--    comment out of the draft batch (status, number, round, verdicts, hold-backs of others) and
--    that insert rounds, approvals, extra-round requests, auto delay flags and review history
--    accept a client only while it is on.
-- 4. Guards: comment immutability after send and audience rules on updates; rounds change only
--    `counted` (true -> false); a review milestone's status changes only inside
--    `app.review_status_write` (D18, set by db::review_core::apply_review_status); Plan 3B's
--    app.guard_client_decision() also covers rounds, approvals and approval requests.
-- 5. Plan 3B's tables widened: on_behalf_records.subject_kind adds round, approval and
--    extra_round_request; project_history.kind adds the six review kinds (D41).
--    Which record a review decision links (D39, D6; ruling F3-1):
--    * a recorded round: a record of kind `round` whose subject is the round;
--    * an approval made in a recorded round: the round's record (kind `round`, subject the
--      approval's round); a recorded whole-version approval (`record-approval`): one record of
--      kind `approval` whose subject is the version;
--    * the extra-round request of a recorded round: the round's record (or, reserved, a record
--      of kind `extra_round_request` whose subject is the request).
--    History rows: feedback_sent, items_approved, extra_round_requested -> subject the round;
--    version_approved -> subject the version; extra_round_decided -> the request;
--    review_reopened -> the milestone.
-- 6. The view app.open_requests (security invoker) unions pending date changes and approval
--    requests. Jobs: `comment_snapshot` is enqueued by the request side; the worker may insert
--    snapshot and poster jobs.
-- 7. Row-level security and column grants (see each table). Every time is supplied by the
--    caller (the injected Clock), never `now()`.

------------------------------------------------------------------------------------------
-- 1. Altered tables
------------------------------------------------------------------------------------------

-- D20: stamped once at the first share of a review version (Slice D).
alter table app.versions
    add column review_opened_at timestamptz null,
    add column feedback_due_on  date null;
grant update (review_opened_at, feedback_due_on) on app.versions to xp_app;

-- D36: the 3D look clients get, chosen by the studio per file.
alter table app.files
    add column model_lighting text not null default 'studio'
        check (model_lighting in ('studio', 'softbox', 'daylight')),
    add column model_exposure real not null default 1
        check (model_exposure between 0.25 and 4);
grant update (model_lighting, model_exposure) on app.files to xp_app;

-- 0017's client file guard, with the look columns (a client never changes them).
create or replace function app.guard_file_update() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if current_user <> 'xp_app' then
        return new;
    end if;
    if app.current_side() is distinct from 'client' then
        return new;
    end if;
    if new.status is distinct from old.status
       and not (old.status = 'uploading' and new.status in ('uploaded', 'rejected')) then
        raise exception 'client may not set file status %', new.status using errcode = '42501';
    end if;
    if not (new.flags <@ (old.flags || array['client_hash_missing']::text[])) then
        raise exception 'client may not set file flags' using errcode = '42501';
    end if;
    if (new.failure_code, new.exr_view, new.note, new.deleted_at, new.deleted_by,
        new.model_lighting, new.model_exposure)
       is distinct from (old.failure_code, old.exr_view, old.note, old.deleted_at, old.deleted_by,
                         old.model_lighting, old.model_exposure) then
        raise exception 'client may change only the upload result of a brief' using errcode = '42501';
    end if;
    return new;
end
$$;

-- D18: a Lead reopens a completed review with a reason (Slice D).
alter table app.milestones
    add column review_reopened_at   timestamptz null,
    add column review_reopen_reason text null
        check (review_reopen_reason is null
               or char_length(btrim(review_reopen_reason)) between 1 and 500);
grant update (review_reopened_at, review_reopen_reason) on app.milestones to xp_app;

-- Comments reference an item together with its version.
create unique index version_items_id_version_key on app.version_items (id, version_id);

------------------------------------------------------------------------------------------
-- 2. Tables
------------------------------------------------------------------------------------------

-- One press of Send feedback (or one round recorded for the client, D38). `number` is the
-- project-wide send ordinal, never reused (D4). An extra round (D6) is counted until a Lead
-- declines it; declining or "not counted" turns `counted` off, never back on.
create table app.rounds (
    id                 uuid primary key default uuidv7(),
    studio_id          uuid not null references app.studios (id),
    project_id         uuid not null,
    milestone_id       uuid not null,
    version_id         uuid not null,
    number             int  not null check (number > 0),
    extra              boolean not null,
    counted            boolean not null default true,
    not_counted_reason text null
                       check (not_counted_reason is null
                              or char_length(btrim(not_counted_reason)) between 1 and 600),
    not_counted_by     uuid null,
    not_counted_at     timestamptz null,
    sent_by            uuid not null,
    sent_at            timestamptz not null,
    -- The version's feedback_due_on at the send (D22), and the IST day the feedback arrived:
    -- the agreement's agreed_on for a recorded round.
    feedback_due_on    date null,
    arrived_on         date not null,
    comment_count      int not null default 0 check (comment_count >= 0),
    approved_count     int not null default 0 check (approved_count >= 0),
    on_behalf_id       uuid null,
    foreign key (project_id, studio_id) references app.projects (id, studio_id),
    foreign key (milestone_id, project_id, studio_id)
        references app.milestones (id, project_id, studio_id) on delete restrict,
    foreign key (version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete restrict,
    foreign key (sent_by, studio_id) references app.users (id, studio_id),
    foreign key (not_counted_by, studio_id) references app.users (id, studio_id),
    foreign key (on_behalf_id, project_id, studio_id)
        references app.on_behalf_records (id, project_id, studio_id),
    unique (id, studio_id),
    unique (id, project_id, studio_id),
    constraint rounds_number_key unique (project_id, number),
    check (counted or not_counted_reason is not null),
    check ((not_counted_reason is null) = (not_counted_by is null)
           and (not_counted_by is null) = (not_counted_at is null))
);
create index rounds_version_idx on app.rounds (version_id);
create index rounds_milestone_idx on app.rounds (milestone_id);
create unique index rounds_on_behalf_key on app.rounds (on_behalf_id) where on_behalf_id is not null;

-- Every comment of the review: client drafts (`pending`, client-only), studio-logged client
-- feedback (`logged`, studio-only until recorded, D38), sent client comments and studio
-- comments (`side = 'studio'`, never client-visible, D26). Anchors are typed columns (D11);
-- `fps_*` are copied from the file by the server (checked by the insert guard).
create table app.comments (
    id                      uuid primary key default uuidv7(),
    studio_id               uuid not null references app.studios (id),
    project_id              uuid not null,
    milestone_id            uuid not null,
    version_id              uuid not null,
    version_item_id         uuid not null,
    slot_id                 uuid not null,
    file_id                 uuid not null,
    side                    text not null check (side in ('client', 'studio')),
    author_id               uuid not null,
    logged_by               uuid null,
    body                    text not null check (char_length(body) between 1 and 4000),
    anchor_kind             text not null check (anchor_kind in ('whole', 'point', 'rect', 'pin')),
    x                       double precision null,
    y                       double precision null,
    w                       double precision null,
    h                       double precision null,
    frame_index             bigint null check (frame_index is null or frame_index >= 0),
    fps_num                 int null check (fps_num is null or fps_num > 0),
    fps_den                 int null check (fps_den is null or fps_den > 0),
    range_start             bigint null,
    range_end               bigint null,
    pin                     jsonb null check (pin is null or jsonb_typeof(pin) = 'object'),
    status                  text not null
                            check (status in ('pending', 'logged', 'open', 'in_progress',
                                              'addressed', 'verified', 'reopened',
                                              'not_changing', 'resolved')),
    number                  int null check (number is null or number > 0),
    round_id                uuid null,
    sent_at                 timestamptz null,
    held_back_by            uuid null,
    held_back_at            timestamptz null,
    pending_verdict         text null check (pending_verdict in ('verified')),
    reopens_comment_id      uuid null,
    not_changing_reason     text null
                            check (not_changing_reason is null
                                   or char_length(btrim(not_changing_reason)) between 1 and 600),
    addressed_in_version_id uuid null,
    created_at              timestamptz not null,
    updated_at              timestamptz not null,
    deleted_at              timestamptz null,
    deleted_by              uuid null,
    foreign key (project_id, studio_id) references app.projects (id, studio_id),
    foreign key (milestone_id, project_id, studio_id)
        references app.milestones (id, project_id, studio_id) on delete restrict,
    foreign key (version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete restrict,
    foreign key (version_item_id, version_id)
        references app.version_items (id, version_id) on delete restrict,
    foreign key (slot_id, project_id, studio_id)
        references app.slots (id, project_id, studio_id) on delete restrict,
    foreign key (file_id, project_id, studio_id)
        references app.files (id, project_id, studio_id) on delete restrict,
    foreign key (author_id, studio_id) references app.users (id, studio_id),
    foreign key (logged_by, studio_id) references app.users (id, studio_id),
    foreign key (held_back_by, studio_id) references app.users (id, studio_id),
    foreign key (deleted_by, studio_id) references app.users (id, studio_id),
    foreign key (round_id, project_id, studio_id)
        references app.rounds (id, project_id, studio_id) on delete restrict,
    foreign key (reopens_comment_id, project_id, studio_id)
        references app.comments (id, project_id, studio_id) on delete restrict,
    foreign key (addressed_in_version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete restrict,
    unique (id, studio_id),
    unique (id, project_id, studio_id),
    -- Studio comments are internal notes: open or resolved, never numbered, never in a round,
    -- never logged, held back, checked or reopening anything (D26).
    constraint comments_studio_shape_check check (
        side = 'client'
        or (status in ('open', 'resolved') and number is null and round_id is null
            and logged_by is null and held_back_by is null and pending_verdict is null
            and reopens_comment_id is null and not_changing_reason is null
            and addressed_in_version_id is null)),
    constraint comments_resolved_studio_check check (status <> 'resolved' or side = 'studio'),
    -- Client comments: drafts and logged rows are unsent; everything else was sent in a round,
    -- with its number and time (D13).
    constraint comments_sent_check check (
        side = 'studio'
        or ((status in ('pending', 'logged')) = (round_id is null)
            and (round_id is null) = (number is null)
            and (round_id is null) = (sent_at is null))),
    -- D38: a logged comment is client feedback written by the studio; it keeps logged_by after
    -- it is recorded, so the client's card can say so.
    constraint comments_logged_check check (status <> 'logged' or logged_by is not null),
    constraint comments_logged_by_check
        check (logged_by is null or (side = 'client' and author_id = logged_by)),
    constraint comments_pin_anchor_check check ((anchor_kind = 'pin') = (pin is not null)),
    constraint comments_point_check
        check (anchor_kind <> 'point' or (x is not null and y is not null)),
    constraint comments_rect_check
        check (anchor_kind <> 'rect'
               or (x is not null and y is not null and w is not null and h is not null)),
    constraint comments_fps_check check ((fps_num is null) = (fps_den is null)),
    constraint comments_range_check check (
        (range_start is null) = (range_end is null)
        and (range_start is null
             or (frame_index is not null and range_start <= frame_index
                 and frame_index <= range_end))),
    constraint comments_not_changing_check
        check ((status = 'not_changing') = (not_changing_reason is not null)),
    constraint comments_addressed_check
        check (status not in ('addressed', 'verified') or addressed_in_version_id is not null),
    constraint comments_held_back_check
        check ((held_back_by is null) = (held_back_at is null)
               and (held_back_by is null or status = 'pending')),
    constraint comments_verdict_check check (pending_verdict is null or status = 'addressed'),
    constraint comments_deleted_check
        check ((deleted_at is null) = (deleted_by is null)
               and (deleted_at is null or status in ('pending', 'logged')))
);
-- D13: numbers per milestone, stable across versions; a duplicate is retried (rule 6).
create unique index comments_number_key on app.comments (milestone_id, number)
    where number is not null;
create index comments_version_status_idx on app.comments (version_id, status);
create index comments_project_cursor_idx on app.comments (project_id, updated_at, id);
create index comments_round_idx on app.comments (round_id) where round_id is not null;
create index comments_reopens_idx on app.comments (reopens_comment_id)
    where reopens_comment_id is not null;

-- One current assignee per comment (D27); the history is in the studio audit.
create table app.comment_assignments (
    comment_id  uuid primary key,
    studio_id   uuid not null references app.studios (id),
    project_id  uuid not null,
    assignee_id uuid not null,
    assigned_by uuid not null,
    assigned_at timestamptz not null,
    foreign key (comment_id, project_id, studio_id)
        references app.comments (id, project_id, studio_id) on delete restrict,
    foreign key (assignee_id, studio_id) references app.users (id, studio_id),
    foreign key (assigned_by, studio_id) references app.users (id, studio_id)
);
create index comment_assignments_assignee_idx on app.comment_assignments (assignee_id);
create index comment_assignments_project_idx on app.comment_assignments (project_id);

-- D15: "this version addresses that comment", ticked while the version is editable and
-- applied when it is shared.
create table app.comment_addresses (
    comment_id uuid not null,
    version_id uuid not null,
    studio_id  uuid not null references app.studios (id),
    project_id uuid not null,
    marked_by  uuid not null,
    marked_at  timestamptz not null,
    primary key (comment_id, version_id),
    foreign key (comment_id, project_id, studio_id)
        references app.comments (id, project_id, studio_id) on delete restrict,
    foreign key (version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete restrict,
    foreign key (marked_by, studio_id) references app.users (id, studio_id)
);
create index comment_addresses_version_idx on app.comment_addresses (version_id);

-- D25: two comments of one milestone flagged as conflicting, stored ordered.
create table app.conflict_flags (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    milestone_id uuid not null,
    comment_a    uuid not null,
    comment_b    uuid not null,
    side         text not null check (side in ('client', 'studio')),
    note         text null check (note is null or char_length(btrim(note)) between 1 and 300),
    flagged_by   uuid not null,
    created_at   timestamptz not null,
    cleared_by   uuid null,
    cleared_at   timestamptz null,
    foreign key (milestone_id, project_id, studio_id)
        references app.milestones (id, project_id, studio_id) on delete restrict,
    foreign key (comment_a, project_id, studio_id)
        references app.comments (id, project_id, studio_id) on delete restrict,
    foreign key (comment_b, project_id, studio_id)
        references app.comments (id, project_id, studio_id) on delete restrict,
    foreign key (flagged_by, studio_id) references app.users (id, studio_id),
    foreign key (cleared_by, studio_id) references app.users (id, studio_id),
    check (comment_a < comment_b),
    check ((cleared_by is null) = (cleared_at is null))
);
create unique index conflict_flags_active_pair_key on app.conflict_flags (comment_a, comment_b)
    where cleared_at is null;
create index conflict_flags_milestone_idx on app.conflict_flags (milestone_id);

-- D17: approvals are per (slot, file), final and never revoked; a carried-over item stays
-- approved. A recorded approval carries its record (D39).
create table app.approvals (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    milestone_id uuid not null,
    version_id   uuid not null,
    slot_id      uuid not null,
    file_id      uuid not null,
    round_id     uuid null,
    approved_by  uuid not null,
    approved_at  timestamptz not null,
    on_behalf_id uuid null,
    foreign key (milestone_id, project_id, studio_id)
        references app.milestones (id, project_id, studio_id) on delete restrict,
    foreign key (version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete restrict,
    foreign key (slot_id, project_id, studio_id)
        references app.slots (id, project_id, studio_id) on delete restrict,
    foreign key (file_id, project_id, studio_id)
        references app.files (id, project_id, studio_id) on delete restrict,
    foreign key (round_id, project_id, studio_id)
        references app.rounds (id, project_id, studio_id) on delete restrict,
    foreign key (approved_by, studio_id) references app.users (id, studio_id),
    foreign key (on_behalf_id, project_id, studio_id)
        references app.on_behalf_records (id, project_id, studio_id),
    unique (id, studio_id),
    constraint approvals_pair_key unique (slot_id, file_id)
);
create index approvals_milestone_idx on app.approvals (milestone_id);
create index approvals_version_idx on app.approvals (version_id);

-- D7: requests the studio decides (extra rounds now; a priced change later joins as a kind).
create table app.approval_requests (
    id            uuid primary key default uuidv7(),
    studio_id     uuid not null references app.studios (id),
    project_id    uuid not null,
    kind          text not null check (kind in ('extra_round')),
    round_id      uuid not null unique,
    payload       jsonb not null default '{}' check (jsonb_typeof(payload) = 'object'),
    status        text not null default 'pending'
                  check (status in ('pending', 'approved', 'declined', 'withdrawn')),
    requested_by  uuid not null,
    requested_at  timestamptz not null,
    decided_by    uuid null,
    decided_at    timestamptz null,
    decision_note text null
                  check (decision_note is null or char_length(btrim(decision_note)) between 1 and 500),
    on_behalf_id  uuid null,
    foreign key (project_id, studio_id) references app.projects (id, studio_id),
    foreign key (round_id, project_id, studio_id)
        references app.rounds (id, project_id, studio_id) on delete restrict,
    foreign key (requested_by, studio_id) references app.users (id, studio_id),
    foreign key (decided_by, studio_id) references app.users (id, studio_id),
    foreign key (on_behalf_id, project_id, studio_id)
        references app.on_behalf_records (id, project_id, studio_id),
    unique (id, studio_id),
    check ((status = 'pending') = (decided_at is null)
           and (decided_at is null) = (decided_by is null)),
    check (status <> 'declined' or decision_note is not null)
);
create index approval_requests_project_idx on app.approval_requests (project_id, status);

-- D30: one studio-only JPEG per sent or recorded comment (the worker writes them).
create table app.comment_snapshots (
    comment_id   uuid primary key,
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    object_key   text not null unique,
    content_type text not null,
    width        int not null check (width > 0),
    height       int not null check (height > 0),
    created_at   timestamptz not null,
    foreign key (comment_id, project_id, studio_id)
        references app.comments (id, project_id, studio_id) on delete restrict
);

------------------------------------------------------------------------------------------
-- 3. The review window and draft marks
------------------------------------------------------------------------------------------

create function app.review_window_open() returns boolean
language sql stable
as $$
    select coalesce(current_setting('app.allow_review_write', true), '') = 'on'
$$;
revoke all on function app.review_window_open() from public;
grant execute on function app.review_window_open() to xp_app;

-- The draft-side marks (verdicts and hold-backs). Their columns are not readable by xp_app:
-- a client reads them here, for the versions it can see; any other context gets no row, so a
-- studio SQL context cannot read them even on sent rows (Review Focus 1).
create function app.client_draft_marks(p_version uuid)
returns table (comment_id uuid, pending_verdict text, held_back_by uuid, held_back_at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select c.id, c.pending_verdict, c.held_back_by, c.held_back_at
    from app.comments c
    where app.current_side() = 'client'
      and c.version_id = p_version
      and c.studio_id = app.current_studio_id()
      and c.project_id in (select app.visible_project_ids())
      and c.side = 'client'
      and c.deleted_at is null
      and (c.pending_verdict is not null or c.held_back_by is not null)
      and exists (
          select 1 from app.versions v
          where v.id = c.version_id and v.deleted_at is null
            and (v.visibility = 'shared' or v.released_at is not null))
$$;
revoke all on function app.client_draft_marks(uuid) from public;
grant execute on function app.client_draft_marks(uuid) to xp_app;

-- Soft delete of a comment (an update that hides the row from its own reader needs the
-- owner's rights, see 0017): a client deletes its own draft; a studio user deletes a logged
-- comment (any holder of client_decision.record, checked by the caller, D38). Returns whether
-- it deleted. The project lock and the capability are the caller's.
create function app.soft_delete_comment(p_comment uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
    v_side text := app.current_side();
begin
    if v_user is null or v_side is null then
        return false;
    end if;
    update app.comments c
    set deleted_at = p_at, deleted_by = v_user, updated_at = p_at
    where c.id = p_comment
      and c.studio_id = app.current_studio_id()
      and c.project_id in (select app.visible_project_ids())
      and c.deleted_at is null
      and c.side = 'client'
      and ((v_side = 'client' and c.status = 'pending' and c.author_id = v_user
            and exists (select 1 from app.versions v
                        where v.id = c.version_id and v.deleted_at is null
                          and v.visibility = 'shared'))
           or (v_side = 'studio' and c.status = 'logged'));
    return found;
end
$$;
revoke all on function app.soft_delete_comment(uuid, timestamptz) from public;
grant execute on function app.soft_delete_comment(uuid, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- 4. Guards
------------------------------------------------------------------------------------------

-- A new comment matches its item (version, slot, file), milestone and project, and carries
-- the file's own frame rate (D11: never the browser's). SECURITY DEFINER so the item and file
-- are read whatever the caller's row-level view.
create function app.guard_comment_insert() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_ok boolean;
begin
    select (vi.version_id = new.version_id and vi.slot_id = new.slot_id
            and vi.file_id = new.file_id and v.milestone_id = new.milestone_id
            and v.project_id = new.project_id
            and (f.fps_num is not distinct from new.fps_num or new.fps_num is null)
            and (f.fps_den is not distinct from new.fps_den or new.fps_den is null))
    into v_ok
    from app.version_items vi
    join app.versions v on v.id = vi.version_id
    join app.files f on f.id = vi.file_id
    where vi.id = new.version_item_id;
    if v_ok is distinct from true then
        raise exception 'comment_item_mismatch' using errcode = 'P0001';
    end if;
    return new;
end
$$;
revoke all on function app.guard_comment_insert() from public;
grant execute on function app.guard_comment_insert() to xp_app;
create trigger comments_insert_guard before insert on app.comments
    for each row execute function app.guard_comment_insert();

-- Comment updates (any user context; the owner is not checked):
-- * identity (side, project, milestone, version, item, slot, file, author, logged_by, the
--   reopened comment, created_at) never changes (`comment_fixed`);
-- * body and anchor change only while the row is a draft or logged, or a studio comment that
--   is open (`comment_sent`): the studio's record is the client's words (D11);
-- * a client context moves status, number, round and sending columns, verdicts and other
--   people's hold-backs only inside the review window (`review_window_closed`), and only on
--   client rows;
-- * a studio context never touches verdicts or hold-backs and never changes a draft
--   (`comment_not_visible`; the select policy hides drafts too).
create function app.guard_comment_update() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
declare
    v_side text;
begin
    if app.current_user_id() is null then
        return new;
    end if;
    v_side := app.current_side();
    if (new.side, new.project_id, new.milestone_id, new.version_id, new.version_item_id,
        new.slot_id, new.file_id, new.author_id, new.logged_by, new.reopens_comment_id,
        new.created_at, new.studio_id)
       is distinct from
       (old.side, old.project_id, old.milestone_id, old.version_id, old.version_item_id,
        old.slot_id, old.file_id, old.author_id, old.logged_by, old.reopens_comment_id,
        old.created_at, old.studio_id) then
        raise exception 'comment_fixed' using errcode = 'P0001';
    end if;
    if (new.body, new.anchor_kind, new.x, new.y, new.w, new.h, new.frame_index, new.fps_num,
        new.fps_den, new.range_start, new.range_end, new.pin)
       is distinct from
       (old.body, old.anchor_kind, old.x, old.y, old.w, old.h, old.frame_index, old.fps_num,
        old.fps_den, old.range_start, old.range_end, old.pin)
       and not (old.status in ('pending', 'logged')
                or (old.side = 'studio' and old.status = 'open')) then
        raise exception 'comment_sent' using errcode = 'P0001';
    end if;
    if v_side = 'studio' then
        if old.status = 'pending' or new.status = 'pending' then
            raise exception 'comment_not_visible' using errcode = 'P0001';
        end if;
        if (new.pending_verdict, new.held_back_by, new.held_back_at)
           is distinct from (old.pending_verdict, old.held_back_by, old.held_back_at) then
            raise exception 'comment_not_visible' using errcode = 'P0001';
        end if;
    else
        if old.status = 'logged' or new.status = 'logged' then
            raise exception 'comment_not_visible' using errcode = 'P0001';
        end if;
        if not app.review_window_open()
           and ((new.status, new.number, new.round_id, new.sent_at, new.pending_verdict,
                 new.not_changing_reason, new.addressed_in_version_id)
                is distinct from
                (old.status, old.number, old.round_id, old.sent_at, old.pending_verdict,
                 old.not_changing_reason, old.addressed_in_version_id)
                or ((new.held_back_by, new.held_back_at)
                    is distinct from (old.held_back_by, old.held_back_at)
                    and old.author_id is distinct from app.current_user_id())) then
            raise exception 'review_window_closed' using errcode = 'P0001';
        end if;
    end if;
    return new;
end
$$;
revoke all on function app.guard_comment_update() from public;
grant execute on function app.guard_comment_update() to xp_app;
create trigger comments_update_guard before update on app.comments
    for each row execute function app.guard_comment_update();

-- Rounds: only the "not counted" columns change, and `counted` only true -> false (D4, D6).
create function app.guard_round_update() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if app.current_user_id() is null then
        return new;
    end if;
    if (new.id, new.studio_id, new.project_id, new.milestone_id, new.version_id, new.number,
        new.extra, new.sent_by, new.sent_at, new.feedback_due_on, new.arrived_on,
        new.comment_count, new.approved_count, new.on_behalf_id)
       is distinct from
       (old.id, old.studio_id, old.project_id, old.milestone_id, old.version_id, old.number,
        old.extra, old.sent_by, old.sent_at, old.feedback_due_on, old.arrived_on,
        old.comment_count, old.approved_count, old.on_behalf_id)
       or (new.counted and not old.counted)
       or (not old.counted
           and (new.not_counted_reason, new.not_counted_by, new.not_counted_at)
               is distinct from (old.not_counted_reason, old.not_counted_by, old.not_counted_at)) then
        raise exception 'round_fixed' using errcode = 'P0001';
    end if;
    return new;
end
$$;
revoke all on function app.guard_round_update() from public;
grant execute on function app.guard_round_update() to xp_app;
create trigger rounds_update_guard before update on app.rounds
    for each row execute function app.guard_round_update();

-- D18: a review milestone's status follows the review. A user context changes it only inside
-- `app.review_status_write` (db::review_core::apply_review_status), so no manual path can
-- bypass the rule even if the API forgets. A milestone turned into (or out of) a review keeps
-- its status. The owner (migrations, fixtures) is not checked.
create function app.guard_review_milestone_status() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    if app.current_user_id() is null then
        return new;
    end if;
    if new.status is distinct from old.status and new.kind = 'review' and old.kind = 'review'
       and coalesce(current_setting('app.review_status_write', true), '') <> 'on' then
        raise exception 'review_status_automatic' using errcode = 'P0001';
    end if;
    return new;
end
$$;
revoke all on function app.guard_review_milestone_status() from public;
grant execute on function app.guard_review_milestone_status() to xp_app;
create trigger milestones_review_status_guard before update of status on app.milestones
    for each row execute function app.guard_review_milestone_status();

-- Whether a review milestone's review is complete (D17): its current review version (the
-- latest shared one) has items, and every item's (slot, file) is approved.
create function app.review_complete(p_milestone uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    with cur as (
        select v.id from app.versions v
        where v.milestone_id = p_milestone and v.kind = 'review' and v.visibility = 'shared'
          and v.deleted_at is null
        order by v.client_number desc
        limit 1
    )
    select exists (select 1 from app.version_items vi join cur on vi.version_id = cur.id)
       and not exists (
           select 1 from app.version_items vi join cur on vi.version_id = cur.id
           where not exists (select 1 from app.approvals a
                             where a.slot_id = vi.slot_id and a.file_id = vi.file_id))
$$;
revoke all on function app.review_complete(uuid) from public;
grant execute on function app.review_complete(uuid) to xp_app;

-- The one writer of a review milestone's automatic status (D18), called by
-- db::review_core::apply_review_status. A client's send or approval completes a review, but a
-- client context may not update milestones under row-level security; this definer function
-- writes for either side and re-checks the rule itself: `done` only when the review is
-- complete; `in_progress` (a share or a reopen) only for the studio; never `not_started`.
-- The milestone must be a review milestone of a project the caller sees. Returns whether the
-- status changed. The project lock and the audit entry are the caller's.
create function app.write_review_status(p_milestone uuid, p_status text, p_at timestamptz)
returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_side text := app.current_side();
    v_changed integer;
begin
    if app.current_user_id() is null or v_side is null then
        return false;
    end if;
    if not exists (
        select 1 from app.milestones m
        where m.id = p_milestone and m.kind = 'review'
          and m.studio_id = app.current_studio_id()
          and m.project_id in (select app.visible_project_ids())) then
        return false;
    end if;
    if p_status = 'done' then
        if not app.review_complete(p_milestone) then
            raise exception 'review_not_complete' using errcode = 'P0001';
        end if;
    elsif p_status = 'in_progress' then
        if v_side <> 'studio' then
            raise exception 'review_status_automatic' using errcode = 'P0001';
        end if;
    else
        raise exception 'review_status_automatic' using errcode = 'P0001';
    end if;
    perform set_config('app.review_status_write', 'on', true);
    update app.milestones
    set status = p_status,
        completed_at = case when p_status = 'done' then coalesce(completed_at, p_at) end
    where id = p_milestone and status <> p_status;
    get diagnostics v_changed = row_count;
    perform set_config('app.review_status_write', '', true);
    return v_changed > 0;
end
$$;
revoke all on function app.write_review_status(uuid, text, timestamptz) from public;
grant execute on function app.write_review_status(uuid, text, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- 5. Plan 3B's primitive widened to review decisions
------------------------------------------------------------------------------------------

alter table app.on_behalf_records drop constraint on_behalf_records_subject_kind_check;
alter table app.on_behalf_records add constraint on_behalf_records_subject_kind_check
    check (subject_kind in ('plan_confirmation', 'date_change_decision', 'round', 'approval',
                            'extra_round_request'));

alter table app.project_history drop constraint project_history_kind_check;
alter table app.project_history add constraint project_history_kind_check
    check (kind in ('plan_confirmed', 'date_change_approved', 'date_change_declined',
                    'finals_released', 'finals_withdrawn',
                    'feedback_sent', 'items_approved', 'version_approved',
                    'extra_round_requested', 'extra_round_decided', 'review_reopened'));

-- Client decisions (the client's own, or the studio's with a record) and the studio's own
-- events (releases, withdrawals, extra-round decisions, review reopens: never recorded).
alter table app.project_history drop constraint project_history_honest_check;
alter table app.project_history add constraint project_history_honest_check check (
    case when kind in ('plan_confirmed', 'date_change_approved', 'date_change_declined',
                       'feedback_sent', 'items_approved', 'version_approved',
                       'extra_round_requested')
         then (actor_side = 'studio') = (on_behalf_id is not null)
         else actor_side = 'studio' and on_behalf_id is null
    end);

-- Gate S-2 for the review kinds: a record precedes the decision row it links (rounds and
-- requests get their ids in Rust), so a `round` or `extra_round_request` subject must not
-- exist yet; an `approval` record's subject is a shared review version of the project.
create or replace function app.on_behalf_subject_open(p_project uuid, p_kind text, p_subject uuid)
returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case p_kind
        when 'plan_confirmation' then exists (
            select 1 from app.plan_snapshots s
            where s.id = p_subject and s.project_id = p_project
              and s.studio_id = app.current_studio_id() and s.status = 'sent')
        when 'date_change_decision' then exists (
            select 1 from app.date_change_requests r
            where r.id = p_subject and r.project_id = p_project
              and r.studio_id = app.current_studio_id() and r.status = 'pending')
        when 'round' then not exists (select 1 from app.rounds r where r.id = p_subject)
        when 'extra_round_request' then
            not exists (select 1 from app.approval_requests q where q.id = p_subject)
        when 'approval' then exists (
            select 1 from app.versions v
            join app.milestones m on m.id = v.milestone_id
            where v.id = p_subject and v.project_id = p_project
              and v.studio_id = app.current_studio_id() and v.kind = 'review'
              and v.ever_shared and v.deleted_at is null)
        else false
    end
$$;

-- Gate S-3 for the review kinds: the history row tells the decision as it stands.
create or replace function app.history_matches_decision(p_kind text, p_project uuid, p_subject uuid,
                                                        p_record uuid, p_actor uuid)
returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case
        when p_kind = 'plan_confirmed' then exists (
            select 1 from app.plan_snapshots s
            where s.id = p_subject and s.project_id = p_project
              and s.studio_id = app.current_studio_id() and s.status = 'confirmed'
              and s.confirmed_by = p_actor and s.on_behalf_id is not distinct from p_record)
        when p_kind in ('date_change_approved', 'date_change_declined') then exists (
            select 1 from app.date_change_requests r
            where r.id = p_subject and r.project_id = p_project
              and r.studio_id = app.current_studio_id()
              and r.status = case p_kind when 'date_change_approved' then 'approved'
                                         else 'declined' end
              and r.decided_by = p_actor and r.on_behalf_id is not distinct from p_record)
        when p_kind in ('feedback_sent', 'items_approved') then exists (
            select 1 from app.rounds r
            where r.id = p_subject and r.project_id = p_project
              and r.studio_id = app.current_studio_id()
              and r.sent_by = p_actor and r.on_behalf_id is not distinct from p_record)
        when p_kind = 'extra_round_requested' then exists (
            select 1 from app.rounds r
            join app.approval_requests q on q.round_id = r.id
            where r.id = p_subject and r.project_id = p_project
              and r.studio_id = app.current_studio_id() and r.extra
              and q.requested_by = p_actor
              and r.on_behalf_id is not distinct from p_record)
        when p_kind = 'version_approved' then exists (
            select 1 from app.approvals a
            where a.version_id = p_subject and a.project_id = p_project
              and a.studio_id = app.current_studio_id()
              and a.approved_by = p_actor and a.on_behalf_id is not distinct from p_record)
        when p_kind = 'extra_round_decided' then p_record is null and exists (
            select 1 from app.approval_requests q
            where q.id = p_subject and q.project_id = p_project
              and q.studio_id = app.current_studio_id()
              and q.status in ('approved', 'declined') and q.decided_by = p_actor)
        when p_kind = 'review_reopened' then p_record is null and exists (
            select 1 from app.milestones m
            where m.id = p_subject and m.project_id = p_project
              and m.studio_id = app.current_studio_id() and m.kind = 'review'
              and m.review_reopened_at is not null)
        else false
    end
$$;

drop policy app_insert on app.project_history;
create policy app_insert on app.project_history as permissive for insert to xp_app
    with check (
        project_id in (select app.visible_project_ids())
        and actor_id = (select app.current_user_id())
        and (
            (
                (select app.current_side()) = 'studio'
                and actor_side = 'studio'
                and (kind in ('finals_released', 'finals_withdrawn')
                     or (select app.history_matches_decision(kind, project_id, subject_id,
                                                             on_behalf_id, actor_id)))
            )
            or (
                (select app.current_side()) = 'client'
                and actor_side = 'client'
                and on_behalf_id is null
                and (
                    ((select app.change_window_open())
                     and kind in ('plan_confirmed', 'date_change_approved', 'date_change_declined'))
                    or ((select app.review_window_open())
                        and kind in ('feedback_sent', 'items_approved', 'version_approved',
                                     'extra_round_requested'))
                )
                and (select app.history_matches_decision(kind, project_id, subject_id, null,
                                                         actor_id))
            )
        )
    );

-- Plan 3B's backstop (0021), extended to the review decisions (D39, D41):
-- * rounds, approvals and approval requests: a studio context must name itself as the
--   sender / approver / requester (`client_decision_forged`) and link a record of the
--   decision (`client_decision_unrecorded`; which record, see the header); a client context
--   must link none and be the actor itself (`client_decision_forged`);
-- * approval requests start pending with no decision (`decision_inserted`); a decision is the
--   studio's own (never recorded), by itself, from pending only, and is then fixed
--   (`decision_fixed`); the request, requester and record never change;
-- * plan snapshots and date-change requests: unchanged from 0021.
create or replace function app.guard_client_decision() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
    v_actor uuid;
    v_kind text;
    v_ok boolean;
begin
    if v_user is null then
        return new;
    end if;
    if tg_table_name in ('rounds', 'approvals', 'approval_requests') then
        if tg_table_name = 'approval_requests' and tg_op = 'UPDATE' then
            if (new.id, new.studio_id, new.project_id, new.kind, new.round_id, new.payload,
                new.requested_by, new.requested_at, new.on_behalf_id)
               is distinct from
               (old.id, old.studio_id, old.project_id, old.kind, old.round_id, old.payload,
                old.requested_by, old.requested_at, old.on_behalf_id)
               or (old.status <> 'pending'
                   and (new.status, new.decided_by, new.decided_at, new.decision_note)
                       is distinct from
                       (old.status, old.decided_by, old.decided_at, old.decision_note)) then
                raise exception 'decision_fixed' using errcode = 'P0001';
            end if;
            if old.status = 'pending' and new.status <> 'pending' then
                if app.current_side() is distinct from 'studio' then
                    raise exception 'client_decision_forged' using errcode = 'P0001';
                end if;
                if new.decided_by is distinct from v_user then
                    raise exception 'client_decision_forged' using errcode = 'P0001';
                end if;
            end if;
            return new;
        end if;
        if tg_op <> 'INSERT' then
            -- rounds have their own guard; approvals are never updated (no grant).
            return new;
        end if;
        if tg_table_name = 'rounds' then
            v_actor := new.sent_by;
            v_ok := new.on_behalf_id is not null
                and app.on_behalf_matches(new.on_behalf_id, new.project_id, 'round', new.id);
        elsif tg_table_name = 'approvals' then
            v_actor := new.approved_by;
            v_ok := new.on_behalf_id is not null
                and case when new.round_id is not null
                         then app.on_behalf_matches(new.on_behalf_id, new.project_id, 'round',
                                                    new.round_id)
                         else app.on_behalf_matches(new.on_behalf_id, new.project_id, 'approval',
                                                    new.version_id)
                    end;
        else
            if new.status <> 'pending' or new.decided_by is not null or new.decided_at is not null
               or new.decision_note is not null then
                raise exception 'decision_inserted' using errcode = 'P0001';
            end if;
            v_actor := new.requested_by;
            v_ok := new.on_behalf_id is not null
                and (app.on_behalf_matches(new.on_behalf_id, new.project_id, 'round',
                                           new.round_id)
                     or app.on_behalf_matches(new.on_behalf_id, new.project_id,
                                              'extra_round_request', new.id));
        end if;
        if app.current_side() = 'studio' then
            if v_actor is distinct from v_user then
                raise exception 'client_decision_forged' using errcode = 'P0001';
            end if;
            if not v_ok then
                raise exception 'client_decision_unrecorded' using errcode = 'P0001';
            end if;
        else
            if new.on_behalf_id is not null or v_actor is distinct from v_user then
                raise exception 'client_decision_forged' using errcode = 'P0001';
            end if;
        end if;
        return new;
    end if;

    -- 0021 unchanged from here.
    if tg_table_name = 'plan_snapshots' then
        v_kind := 'plan_confirmation';
        if tg_op = 'INSERT' then
            if new.status <> 'sent' or new.confirmed_by is not null
               or new.confirmed_at is not null or new.on_behalf_id is not null then
                raise exception 'decision_inserted' using errcode = 'P0001';
            end if;
            return new;
        end if;
        if not (old.status = 'sent' and new.status = 'confirmed') then
            if (new.confirmed_by, new.confirmed_at, new.on_behalf_id)
               is distinct from (old.confirmed_by, old.confirmed_at, old.on_behalf_id)
               or (new.status is distinct from old.status
                   and not ((old.status = 'sent' and new.status in ('withdrawn', 'superseded'))
                            or (old.status = 'withdrawn' and new.status in ('sent', 'superseded'))
                            or (old.status = 'confirmed' and new.status = 'superseded'))) then
                raise exception 'decision_fixed' using errcode = 'P0001';
            end if;
            return new;
        end if;
        v_actor := new.confirmed_by;
    else
        v_kind := 'date_change_decision';
        if tg_op = 'INSERT' then
            if new.status <> 'pending' or new.decided_by is not null or new.decided_at is not null
               or new.decision_note is not null or new.on_behalf_id is not null then
                raise exception 'decision_inserted' using errcode = 'P0001';
            end if;
            return new;
        end if;
        if old.status <> 'pending' or new.status = 'pending' then
            if (new.status, new.decided_by, new.decided_at, new.decision_note, new.on_behalf_id)
               is distinct from
               (old.status, old.decided_by, old.decided_at, old.decision_note, old.on_behalf_id) then
                raise exception 'decision_fixed' using errcode = 'P0001';
            end if;
            return new;
        end if;
        if new.status = 'withdrawn' then
            if app.current_side() is distinct from 'studio' then
                raise exception 'client_decision_forged' using errcode = 'P0001';
            end if;
            if new.decided_by is distinct from v_user or new.decision_note is not null
               or new.on_behalf_id is not null then
                raise exception 'decision_fixed' using errcode = 'P0001';
            end if;
            return new;
        end if;
        v_actor := new.decided_by;
    end if;
    if app.current_side() = 'studio' then
        if v_actor is distinct from v_user then
            raise exception 'client_decision_forged' using errcode = 'P0001';
        end if;
        if new.on_behalf_id is null
           or not app.on_behalf_matches(new.on_behalf_id, new.project_id, v_kind, new.id) then
            raise exception 'client_decision_unrecorded' using errcode = 'P0001';
        end if;
    else
        if new.on_behalf_id is not null or v_actor is distinct from v_user then
            raise exception 'client_decision_forged' using errcode = 'P0001';
        end if;
    end if;
    return new;
end
$$;

create trigger rounds_decision_guard before insert on app.rounds
    for each row execute function app.guard_client_decision();
create trigger approvals_decision_guard before insert on app.approvals
    for each row execute function app.guard_client_decision();
create trigger approval_requests_decision_guard before insert or update on app.approval_requests
    for each row execute function app.guard_client_decision();

------------------------------------------------------------------------------------------
-- 6. Open requests and jobs
------------------------------------------------------------------------------------------

-- D7: every open request of either kind, under the caller's row-level view.
create view app.open_requests with (security_invoker = true) as
    select r.project_id,
           case r.kind when 'move' then 'date_move'
                       when 'remove' then 'milestone_remove'
                       else 'make_internal' end as kind,
           r.id,
           'client'::text as decider_side,
           r.requested_at
    from app.date_change_requests r
    where r.status = 'pending'
    union all
    select q.project_id, q.kind, q.id, 'studio'::text, q.requested_at
    from app.approval_requests q
    where q.status = 'pending';
grant select on app.open_requests to xp_app;

alter table app.jobs drop constraint jobs_kind_check;
alter table app.jobs add constraint jobs_kind_check check (kind in (
    'process_video', 'process_image', 'process_model', 'process_final', 'process_brief',
    'render_model_poster', 'comment_snapshot', 'expire_uploads', 'gc_objects'));

drop policy app_insert on app.jobs;
create policy app_insert on app.jobs as permissive for insert to xp_app
    with check (
        studio_id = (select app.current_studio_id())
        and kind in ('process_video', 'process_image', 'process_model', 'process_final',
                     'process_brief', 'comment_snapshot')
        and status = 'queued' and attempts = 0 and lease_token is null
    );
drop policy worker_insert on app.jobs;
create policy worker_insert on app.jobs as permissive for insert to xp_worker
    with check (
        kind in ('render_model_poster', 'comment_snapshot', 'expire_uploads', 'gc_objects')
        and status = 'queued' and attempts = 0 and lease_token is null
    );

-- 0016's enqueue, with `comment_snapshot` (enqueued at send by the request side, D30).
create or replace function app.job_enqueue(
    p_id uuid, p_studio uuid, p_kind text, p_payload jsonb, p_key text, p_priority smallint,
    p_run_after timestamptz, p_max_attempts integer, p_now timestamptz
) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
begin
    if p_studio is null
       or p_studio is distinct from app.current_studio_id()
       or p_kind not in ('process_video', 'process_image', 'process_model', 'process_final',
                         'process_brief', 'comment_snapshot') then
        raise exception 'job_enqueue refused' using errcode = '42501';
    end if;
    insert into app.jobs
        (id, studio_id, kind, payload, idempotency_key, priority, status, run_after,
         attempts, max_attempts, created_at, updated_at)
    values
        (p_id, p_studio, p_kind, p_payload, p_key, p_priority, 'queued', p_run_after,
         0, p_max_attempts, p_now, p_now)
    on conflict (studio_id, idempotency_key) do nothing
    returning id into v_id;
    if v_id is null then
        select j.id into v_id
        from app.jobs j
        where j.studio_id = p_studio and j.idempotency_key = p_key;
    end if;
    return v_id;
end
$$;

------------------------------------------------------------------------------------------
-- 7. Row-level security and grants
------------------------------------------------------------------------------------------

alter table app.rounds              enable row level security;
alter table app.comments            enable row level security;
alter table app.comment_assignments enable row level security;
alter table app.comment_addresses   enable row level security;
alter table app.conflict_flags      enable row level security;
alter table app.approvals           enable row level security;
alter table app.approval_requests   enable row level security;
alter table app.comment_snapshots   enable row level security;
alter table app.rounds              force row level security;
alter table app.comments            force row level security;
alter table app.comment_assignments force row level security;
alter table app.comment_addresses   force row level security;
alter table app.conflict_flags      force row level security;
alter table app.approvals           force row level security;
alter table app.approval_requests   force row level security;
alter table app.comment_snapshots   force row level security;

create policy owner_all on app.rounds              as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.comments            as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.comment_assignments as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.comment_addresses   as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.conflict_flags      as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.approvals           as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.approval_requests   as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.comment_snapshots   as permissive for all to xp_migrator using (true) with check (true);

-- comments ----------------------------------------------------------------------------------
-- Studio: every live comment of its projects except client drafts (logged rows included).
-- Client: client-side comments of versions it can see, never logged ones; drafts deleted by
-- any client member stay readable as tombstones for the polling clients (ruling F3-3).
create policy app_select_studio on app.comments as permissive for select to xp_app
    using (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and deleted_at is null
        and (side = 'studio' or status <> 'pending')
    );
create policy app_select_client on app.comments as permissive for select to xp_app
    using (
        (select app.current_side()) = 'client'
        and side = 'client'
        and status <> 'logged'
        and project_id in (select app.visible_project_ids())
        and exists (select 1 from app.versions v where v.id = comments.version_id)
        and (deleted_at is null or status = 'pending')
    );

-- Client drafts on shared versions, as themself; studio comments and logged client feedback
-- (D38), as themself.
create policy app_insert_client on app.comments as permissive for insert to xp_app
    with check (
        (select app.current_side()) = 'client'
        and side = 'client'
        and status = 'pending'
        and author_id = (select app.current_user_id())
        and logged_by is null
        and held_back_by is null and pending_verdict is null
        and deleted_at is null
        and project_id in (select app.visible_project_ids())
        and exists (select 1 from app.versions v
                    where v.id = comments.version_id and v.visibility = 'shared')
    );
create policy app_insert_studio on app.comments as permissive for insert to xp_app
    with check (
        (select app.current_side()) = 'studio'
        and author_id = (select app.current_user_id())
        and project_id in (select app.visible_project_ids())
        and deleted_at is null
        and ((side = 'studio' and status = 'open')
             or (side = 'client' and status = 'logged'
                 and logged_by = (select app.current_user_id())))
    );

-- Client: its own drafts at any time; inside the review window, any client row of a version
-- it can see (send, verdicts, hold-backs). Studio: any row it can read except drafts.
create policy app_update_client on app.comments as permissive for update to xp_app
    using (
        (select app.current_side()) = 'client'
        and side = 'client'
        and status <> 'logged'
        and project_id in (select app.visible_project_ids())
        and exists (select 1 from app.versions v where v.id = comments.version_id)
        and ((select app.review_window_open())
             or (status = 'pending' and author_id = (select app.current_user_id())))
    )
    with check (
        (select app.current_side()) = 'client'
        and side = 'client'
        and status <> 'logged'
        and project_id in (select app.visible_project_ids())
        and ((select app.review_window_open())
             or (status = 'pending' and author_id = (select app.current_user_id())))
    );
create policy app_update_studio on app.comments as permissive for update to xp_app
    using (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and deleted_at is null
        and status <> 'pending'
    )
    with check (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and status <> 'pending'
    );

-- The draft-side marks are not readable by xp_app (app.client_draft_marks reads them).
grant select (id, studio_id, project_id, milestone_id, version_id, version_item_id, slot_id,
              file_id, side, author_id, logged_by, body, anchor_kind, x, y, w, h, frame_index,
              fps_num, fps_den, range_start, range_end, pin, status, number, round_id, sent_at,
              reopens_comment_id, not_changing_reason, addressed_in_version_id, created_at,
              updated_at, deleted_at, deleted_by)
    on app.comments to xp_app;
grant insert (id, studio_id, project_id, milestone_id, version_id, version_item_id, slot_id,
              file_id, side, author_id, logged_by, body, anchor_kind, x, y, w, h, frame_index,
              fps_num, fps_den, range_start, range_end, pin, status, reopens_comment_id,
              created_at, updated_at)
    on app.comments to xp_app;
grant update (body, anchor_kind, x, y, w, h, frame_index, fps_num, fps_den, range_start,
              range_end, pin, status, number, round_id, sent_at, held_back_by, held_back_at,
              pending_verdict, not_changing_reason, addressed_in_version_id, updated_at)
    on app.comments to xp_app;

-- comment_assignments, comment_snapshots: studio only ----------------------------------------
create policy app_studio on app.comment_assignments as permissive for all to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()))
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
grant select, insert, update, delete on app.comment_assignments to xp_app;

create policy app_select on app.comment_snapshots as permissive for select to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
grant select on app.comment_snapshots to xp_app;

-- comment_addresses: studio all; a client only the marks of versions shared with it ---------
create policy app_select on app.comment_addresses as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and (
            (select app.current_side()) = 'studio'
            or exists (select 1 from app.versions v
                       where v.id = comment_addresses.version_id and v.visibility = 'shared')
        )
    );
create policy app_insert on app.comment_addresses as permissive for insert to xp_app
    with check (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and marked_by = (select app.current_user_id())
    );
create policy app_delete on app.comment_addresses as permissive for delete to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
grant select, insert, delete on app.comment_addresses to xp_app;

-- conflict_flags (D25) -----------------------------------------------------------------------
-- Client: client flags. Studio: studio flags, and client flags once both comments are sent
-- (the studio's view of comments hides drafts, so both must be readable to it).
create policy app_select on app.conflict_flags as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and (
            ((select app.current_side()) = 'client' and side = 'client')
            or ((select app.current_side()) = 'studio'
                and (side = 'studio'
                     or (exists (select 1 from app.comments c where c.id = conflict_flags.comment_a)
                         and exists (select 1 from app.comments c where c.id = conflict_flags.comment_b))))
        )
    );
create policy app_insert on app.conflict_flags as permissive for insert to xp_app
    with check (
        project_id in (select app.visible_project_ids())
        and flagged_by = (select app.current_user_id())
        and side = (select app.current_side())
        and cleared_at is null
    );
-- Clearing: a client clears client flags; the studio clears flags it can see (the flagger, a
-- client sender or comment.resolve_any are checked by the caller).
create policy app_update on app.conflict_flags as permissive for update to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and (side = (select app.current_side()) or (select app.current_side()) = 'studio')
    )
    with check (
        project_id in (select app.visible_project_ids())
        and (side = (select app.current_side()) or (select app.current_side()) = 'studio')
        and (cleared_by is null or cleared_by = (select app.current_user_id()))
    );
grant select on app.conflict_flags to xp_app;
grant insert (id, studio_id, project_id, milestone_id, comment_a, comment_b, side, note,
              flagged_by, created_at)
    on app.conflict_flags to xp_app;
grant update (cleared_by, cleared_at) on app.conflict_flags to xp_app;

-- rounds, approvals, approval_requests -------------------------------------------------------
-- Read: the studio, every row of its projects; a client, the rows of versions it can see.
-- Insert: a client only inside the review window; the studio always (its rows need a record,
-- app.guard_client_decision). Update: the studio only (not counted; extra-round decisions).
create policy app_select on app.rounds as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio'
             or exists (select 1 from app.versions v where v.id = rounds.version_id))
    );
create policy app_insert on app.rounds as permissive for insert to xp_app
    with check (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.review_window_open()))
    );
create policy app_update on app.rounds as permissive for update to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()))
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
grant select on app.rounds to xp_app;
grant insert (id, studio_id, project_id, milestone_id, version_id, number, extra, counted,
              sent_by, sent_at, feedback_due_on, arrived_on, comment_count, approved_count,
              on_behalf_id)
    on app.rounds to xp_app;
grant update (counted, not_counted_reason, not_counted_by, not_counted_at) on app.rounds to xp_app;

create policy app_select on app.approvals as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio'
             or exists (select 1 from app.versions v where v.id = approvals.version_id))
    );
create policy app_insert on app.approvals as permissive for insert to xp_app
    with check (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.review_window_open()))
    );
grant select on app.approvals to xp_app;
grant insert (id, studio_id, project_id, milestone_id, version_id, slot_id, file_id, round_id,
              approved_by, approved_at, on_behalf_id)
    on app.approvals to xp_app;

create policy app_select on app.approval_requests as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio'
             or exists (select 1 from app.rounds r where r.id = approval_requests.round_id))
    );
create policy app_insert on app.approval_requests as permissive for insert to xp_app
    with check (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.review_window_open()))
    );
create policy app_update on app.approval_requests as permissive for update to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()))
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
grant select on app.approval_requests to xp_app;
grant insert (id, studio_id, project_id, kind, round_id, payload, status, requested_by,
              requested_at, on_behalf_id)
    on app.approval_requests to xp_app;
grant update (status, decided_by, decided_at, decision_note) on app.approval_requests to xp_app;

-- client_delay_flags: a client's late send or approval writes the automatic flag (D22), only
-- inside the review window; the flag stays studio-only (no client select policy).
create policy app_insert_client_auto on app.client_delay_flags as permissive for insert to xp_app
    with check (
        (select app.current_side()) = 'client'
        and (select app.review_window_open())
        and source = 'auto'
        and flagged_by is null
        and project_id in (select app.visible_project_ids())
    );

-- xp_worker (D30): the anchor of a comment, never its words; snapshots are its to write ----
grant select (id, studio_id, project_id, version_id, file_id, anchor_kind, frame_index,
              fps_num, fps_den, pin, status, deleted_at)
    on app.comments to xp_worker;
create policy worker_select on app.comments as permissive for select to xp_worker using (true);
grant select, insert, update on app.comment_snapshots to xp_worker;
create policy worker_all on app.comment_snapshots as permissive for all to xp_worker
    using (true) with check (true);
