-- UX redesign, slice S1: review rules (owner answers of 2 Dec 2026).
--
--  1. Studio "done" on a fix (owner answer 6): `app.comment_done`, studio-only. A table of its own
--     (like comment_assignments), so nothing of it can reach a client: the comment row, its
--     `updated_at` and the client's live hints are not touched.
--  2. Late comments join the round (owner answer 1): `app.round_additions`, one row per later
--     send that joined a round instead of making one; `app.round_touched` and
--     `app.joinable_round` decide whether a round still takes them. The round row itself stays as
--     it was written (app.guard_round_update is unchanged): reads add the additions up.
--  3. Pasted feedback: `comments.whole_version`, about the whole version and not one item.
--  4. "I'm done" (client reviewers): `app.ready_notices` and `app.notify_client_ready`, which
--     writes the message to the outbox itself. Never the audit log (the studio reads it), and the
--     studio's list of sent messages leaves the event out. The client team reads who is done.
--  5. From the independent critique (M1, M3, M10): `app.comment_disputes` (a client person
--     disagrees with a colleague's comment; it stays after the send), `app.client_unsent` (how
--     many unsent comments by whom, for the person recording an approval; never their text), and
--     a reopening comment ("Not yet") without text.
--
-- Redefined from their latest definitions: `app.history_matches_decision` (0033),
-- `app.notify_audit_actions` (0029), `app.live_query` (0028); policy `app_studio_read` on
-- app.notify_sends (0028).

------------------------------------------------------------------------------------------
-- 1. Done, waiting for the next version
------------------------------------------------------------------------------------------

create table app.comment_done (
    comment_id uuid primary key,
    studio_id  uuid not null references app.studios (id),
    project_id uuid not null,
    done_by    uuid not null,
    done_at    timestamptz not null,
    foreign key (comment_id, project_id, studio_id)
        references app.comments (id, project_id, studio_id) on delete restrict,
    foreign key (done_by, studio_id) references app.users (id, studio_id)
);
create index comment_done_project_idx on app.comment_done (project_id);

alter table app.comment_done enable row level security;
alter table app.comment_done force row level security;
create policy owner_all on app.comment_done as permissive for all to xp_migrator
    using (true) with check (true);
create policy app_studio on app.comment_done as permissive for all to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()))
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids())
                and done_by = (select app.current_user_id()));
grant select, insert, delete on app.comment_done to xp_app;

-- A mark says "made, waiting for the next version" of the comment as it stood: any change of its
-- status (addressed by a share, not changing, started again, reopened) ends it, and so does
-- giving the comment to someone else (they have it to do). Owner's rights: a client's send may
-- change the status, and a client never sees the marks.
create function app.clear_comment_done() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_comment uuid;
begin
    if tg_table_name = 'comments' then
        v_comment := new.id;
    elsif tg_op = 'INSERT' or new.assignee_id is distinct from old.assignee_id then
        v_comment := new.comment_id;
    end if;
    if exists (select 1 from app.comment_done where comment_id = v_comment) then
        delete from app.comment_done where comment_id = v_comment;
    end if;
    return null;
end
$$;
create trigger comments_clear_done after update of status on app.comments
    for each row when (old.status is distinct from new.status)
    execute function app.clear_comment_done();
create trigger comment_assignments_clear_done after insert or update on app.comment_assignments
    for each row execute function app.clear_comment_done();

------------------------------------------------------------------------------------------
-- 2. Late comments join the round
------------------------------------------------------------------------------------------

create table app.round_additions (
    id             uuid primary key,
    studio_id      uuid not null references app.studios (id),
    project_id     uuid not null,
    round_id       uuid not null,
    added_by       uuid not null,
    added_at       timestamptz not null,
    comment_count  int not null check (comment_count > 0),
    approved_count int not null default 0 check (approved_count >= 0),
    foreign key (round_id, project_id, studio_id)
        references app.rounds (id, project_id, studio_id) on delete restrict,
    foreign key (added_by, studio_id) references app.users (id, studio_id)
);
create index round_additions_round_idx on app.round_additions (round_id);

-- Whether the studio started on a round: a comment of it was ever assigned, moved by the studio
-- or marked done (the audit log remembers it after an undo), is assigned or no longer open now,
-- or a newer version of the milestone was ever started (a deleted one too). Owner only; asked
-- through the functions below.
create function app.round_touched(p_round uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
               select 1 from app.comments c
               where c.round_id = p_round
                 and (c.status <> 'open'
                      or exists (select 1 from app.comment_assignments a where a.comment_id = c.id)
                      or exists (select 1 from app.comment_done x where x.comment_id = c.id)))
        or exists (
               select 1 from app.rounds r
               join app.audit_events e on e.project_id = r.project_id and e.studio_id = r.studio_id
                and e.action in ('comment.assigned', 'comment.status_changed', 'comment.done')
               join app.comments c on c.id = e.target_id and c.round_id = r.id
               where r.id = p_round)
        or exists (
               select 1 from app.rounds r
               join app.versions v on v.id = r.version_id
               join app.versions n on n.milestone_id = v.milestone_id and n.number > v.number
               where r.id = p_round)
$$;

-- The round a send of comments on `p_version` joins: the version's latest counted round, when
-- nothing of it was touched, it is not an extra round still waiting for the studio, and the
-- review was not reopened since. For anyone who sees the version. Called under the project lock
-- by a send (the decision), without it by the panel (information).
create function app.joinable_round(p_version uuid)
returns table (round_id uuid, number int, extra boolean)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select r.id, r.number, r.extra
    from (select r0.* from app.rounds r0
          where r0.version_id = p_version and r0.counted
          order by r0.number desc limit 1) r
    join app.versions v on v.id = r.version_id and v.deleted_at is null and v.visibility = 'shared'
    join app.milestones m on m.id = r.milestone_id
    where r.studio_id = app.current_studio_id()
      and r.project_id in (select app.visible_project_ids())
      and not exists (select 1 from app.approval_requests q
                      where q.round_id = r.id and q.status = 'pending')
      and (m.review_reopened_at is null or r.sent_at > m.review_reopened_at)
      and not app.round_touched(r.id)
$$;

-- The backstop of the send (S-4's way): a client adds to a round only while it takes additions,
-- as themself.
create function app.guard_round_addition() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if app.current_user_id() is null then
        return new;
    end if;
    if not exists (select 1 from app.rounds r
                   cross join lateral app.joinable_round(r.version_id) j
                   where r.id = new.round_id and r.project_id = new.project_id
                     and j.round_id = r.id) then
        raise exception 'round_touched' using errcode = 'P0001';
    end if;
    return new;
end
$$;
create trigger round_additions_insert_guard before insert on app.round_additions
    for each row execute function app.guard_round_addition();

alter table app.round_additions enable row level security;
alter table app.round_additions force row level security;
create policy owner_all on app.round_additions as permissive for all to xp_migrator
    using (true) with check (true);
-- Read like the round (both sides); written by a client inside the review window only, never
-- changed.
create policy app_select on app.round_additions as permissive for select to xp_app
    using (exists (select 1 from app.rounds r where r.id = round_additions.round_id));
create policy app_insert on app.round_additions as permissive for insert to xp_app
    with check (
        (select app.current_side()) = 'client'
        and (select app.review_window_open())
        and added_by = (select app.current_user_id())
        and project_id in (select app.visible_project_ids())
    );
create policy notifier_select on app.round_additions as permissive for select to xp_notifier using (true);
grant select, insert on app.round_additions to xp_app;
grant select on app.round_additions to xp_notifier;

------------------------------------------------------------------------------------------
-- 3. Feedback about the whole version
------------------------------------------------------------------------------------------

-- The least invasive shape: the comment still belongs to an item (the version's first one, so
-- every foreign key, guard, snapshot and link keeps working) with a `whole` anchor, and this flag
-- says it is about the version. Only meaningful while the anchor is `whole`. Never updated (no
-- grant).
alter table app.comments add column whole_version boolean not null default false;
grant select (whole_version), insert (whole_version) on app.comments to xp_app;

------------------------------------------------------------------------------------------
-- 4. "I'm done": a client member tells the client leads
------------------------------------------------------------------------------------------

-- When a person last told their leads about a version. The project's client team reads it; the
-- studio never.
create table app.ready_notices (
    version_id uuid not null,
    user_id    uuid not null,
    studio_id  uuid not null references app.studios (id),
    project_id uuid not null,
    -- The last message, and the last press (a press within 12 hours sends no message).
    told_at    timestamptz not null,
    done_at    timestamptz not null,
    primary key (version_id, user_id),
    foreign key (version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete cascade,
    foreign key (user_id, studio_id) references app.users (id, studio_id) on delete cascade
);
alter table app.ready_notices enable row level security;
alter table app.ready_notices force row level security;
create policy owner_all on app.ready_notices as permissive for all to xp_migrator
    using (true) with check (true);
create policy app_client on app.ready_notices as permissive for select to xp_app
    using ((select app.current_side()) = 'client'
           and project_id in (select app.visible_project_ids())
           and exists (select 1 from app.versions v where v.id = ready_notices.version_id));
grant select on app.ready_notices to xp_app;

-- The people at the client who can send or approve for everyone (the client leads), other than
-- the caller: active people of a project the calling client sees. Nothing for the studio.
create function app.client_leads(p_project uuid)
returns table (user_id uuid, name text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.id, u.display_name
    from app.project_members pm
    join app.users u on u.id = pm.user_id and u.side = 'client' and u.status = 'active'
    where pm.project_id = p_project and pm.status = 'active' and pm.role_id is not null
      and app.current_side() = 'client'
      and pm.studio_id = app.current_studio_id()
      and p_project in (select app.visible_project_ids())
      and u.id <> app.current_user_id()
      and exists (select 1 from app.role_capabilities rc
                  where rc.role_id = pm.role_id
                    and rc.cap_key in ('feedback.send', 'version.approve'))
    order by lower(u.display_name), u.id
$$;

-- "I'm done" on a version: one outbox row for the client leads, at most once per person and
-- version in 12 hours. False when it was told already. The caller checked the rules and holds the
-- project lock; this re-checks who may. The message goes straight to the outbox, which no person
-- can read: an audit row would tell the studio.
create function app.notify_client_ready(p_version uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user    uuid := app.current_user_id();
    v_version app.versions;
    v_told    timestamptz;
begin
    select v.* into v_version from app.versions v
    where v.id = p_version and v.kind = 'review' and v.visibility = 'shared'
      and v.deleted_at is null
      and v.studio_id = app.current_studio_id()
      and v.project_id in (select app.visible_project_ids());
    if not found or v_user is null or app.current_side() is distinct from 'client'
       or not app.current_user_has_project_cap(v_version.project_id, 'comment.create') then
        raise exception 'not_allowed' using errcode = '42501';
    end if;
    perform pg_advisory_xact_lock(hashtextextended('client_ready:' || p_version || ':' || v_user, 0));
    select told_at into v_told from app.ready_notices
    where version_id = p_version and user_id = v_user;
    if v_told is not null and p_at < v_told + interval '12 hours' then
        update app.ready_notices set done_at = greatest(done_at, p_at)
        where version_id = p_version and user_id = v_user;
        return false;
    end if;
    insert into app.ready_notices (version_id, user_id, studio_id, project_id, told_at, done_at)
    values (p_version, v_user, v_version.studio_id, v_version.project_id, p_at, p_at)
    on conflict (version_id, user_id) do update
    set told_at = excluded.told_at, done_at = excluded.done_at;
    insert into app.notify_outbox
        (studio_id, source, action, project_id, actor_id, actor_side, subject_type, subject_id,
         data, at)
    values (v_version.studio_id, 'scan', 'client_ready', v_version.project_id, v_user, 'client',
            'version', p_version, jsonb_build_object('event', 'client_ready'), p_at);
    perform pg_notify('xp_notify', '');
    return true;
end
$$;

-- The studio's delivery log never shows that a client person told their lead something.
drop policy app_studio_read on app.notify_sends;
create policy app_studio_read on app.notify_sends as permissive for select to xp_app
    using (studio_id = (select app.current_studio_id()) and (select app.notify_context_is_studio())
           and event <> 'client_ready');

------------------------------------------------------------------------------------------
-- 5. Disagreeing, unsent comments at an approval, and "Not yet" without text
------------------------------------------------------------------------------------------

-- A client person disagrees with a colleague's comment. Readable with the comment: by the client
-- team from the start, by the studio once the comment is sent (its own row-level view of
-- comments), so it says nothing about an unsent one.
create table app.comment_disputes (
    comment_id uuid not null,
    user_id    uuid not null,
    studio_id  uuid not null references app.studios (id),
    project_id uuid not null,
    created_at timestamptz not null,
    primary key (comment_id, user_id),
    foreign key (comment_id, project_id, studio_id)
        references app.comments (id, project_id, studio_id) on delete restrict,
    foreign key (user_id, studio_id) references app.users (id, studio_id)
);
alter table app.comment_disputes enable row level security;
alter table app.comment_disputes force row level security;
create policy owner_all on app.comment_disputes as permissive for all to xp_migrator
    using (true) with check (true);
create policy app_select on app.comment_disputes as permissive for select to xp_app
    using (project_id in (select app.visible_project_ids())
           and exists (select 1 from app.comments c
                       where c.id = comment_disputes.comment_id and c.deleted_at is null));
create policy app_insert on app.comment_disputes as permissive for insert to xp_app
    with check ((select app.current_side()) = 'client'
                and user_id = (select app.current_user_id())
                and project_id in (select app.visible_project_ids())
                and exists (select 1 from app.comments c
                            where c.id = comment_disputes.comment_id and c.side = 'client'
                              and c.deleted_at is null));
create policy app_delete on app.comment_disputes as permissive for delete to xp_app
    using ((select app.current_side()) = 'client' and user_id = (select app.current_user_id()));
grant select, insert, delete on app.comment_disputes to xp_app;

-- Who disputes a comment, as far as the caller may know: the disagreeing people, and those who
-- flagged it as conflicting with another comment. Runs as the caller (row-level security).
create function app.disputed_by(p_comment uuid) returns text[]
language sql stable
set search_path = app, pg_temp
as $$
    select coalesce(array_agg(distinct coalesce(u.display_name, 'A former member')), '{}')
    from (select d.user_id from app.comment_disputes d where d.comment_id = p_comment
          union
          select f.flagged_by from app.conflict_flags f
          where p_comment in (f.comment_a, f.comment_b) and f.side = 'client'
            and f.cleared_at is null) x
    left join app.users u on u.id = x.user_id
$$;

-- The unsent client comments of a version by author: a name and a count, never their text. Only
-- for a studio person who may record the client's decisions on the project, asked when they are
-- about to record an approval (which leaves these comments unsent).
create function app.client_unsent(p_version uuid)
returns table (name text, n bigint)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce(u.display_name, 'A former member'), count(*)
    from app.comments c
    join app.versions v on v.id = c.version_id and v.deleted_at is null and v.visibility = 'shared'
    left join app.users u on u.id = c.author_id
    where c.version_id = p_version and c.side = 'client' and c.status = 'pending'
      and c.deleted_at is null
      and app.current_side() = 'studio'
      and v.studio_id = app.current_studio_id()
      and v.project_id in (select app.visible_project_ids())
      and app.current_user_has_project_cap(v.project_id, 'client_decision.record')
    group by c.author_id, u.display_name
    order by lower(u.display_name), c.author_id
$$;

-- "Not yet" needs no words: a client's comment that reopens another may be empty.
alter table app.comments drop constraint comments_body_check;
alter table app.comments add constraint comments_body_check check (
    char_length(body) <= 4000
    and (body <> '' or (reopens_comment_id is not null and side = 'client' and logged_by is null)));

------------------------------------------------------------------------------------------
-- 6. History, notifications and live hints
------------------------------------------------------------------------------------------

-- 0033's function: `feedback_sent` and `items_approved` also about a round someone added to.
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
            -- 0043: comments (and item approvals) added to a round the studio had not started
            -- on, by the person who added them. Never a recorded answer.
            or (p_record is null and exists (
                select 1 from app.round_additions x
                where x.round_id = p_subject and x.project_id = p_project
                  and x.studio_id = app.current_studio_id() and x.added_by = p_actor
                  and (p_kind = 'feedback_sent' or x.approved_count > 0)))
            -- CLIENT-1 (0033): items approved without a round (no comments) are about the
            -- version, like a whole-version approval.
            or (p_kind = 'items_approved' and exists (
                select 1 from app.approvals a
                where a.version_id = p_subject and a.project_id = p_project
                  and a.studio_id = app.current_studio_id() and a.round_id is null
                  and a.approved_by = p_actor and a.on_behalf_id is not distinct from p_record))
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
            -- C-6 (fix round A): approving a reopened review again writes no approval when
            -- every item already is (approvals are final); the version must then be fully
            -- approved, and a recorded one links an `approval` record of it.
            or (exists (select 1 from app.versions v
                        where v.id = p_subject and v.project_id = p_project
                          and v.studio_id = app.current_studio_id() and v.kind = 'review'
                          and exists (select 1 from app.version_items vi where vi.version_id = v.id)
                          and not exists (
                              select 1 from app.version_items vi
                              where vi.version_id = v.id
                                and not exists (select 1 from app.approvals a
                                                where a.slot_id = vi.slot_id
                                                  and a.file_id = vi.file_id)))
                and (p_record is null
                     or app.on_behalf_matches(p_record, p_project, 'approval', p_subject)))
        when p_kind = 'changes_checked' then exists (
            select 1 from app.versions v
            where v.id = p_subject and v.project_id = p_project
              and v.studio_id = app.current_studio_id() and v.kind = 'review'
              and exists (select 1 from app.comments c
                          where c.addressed_in_version_id = v.id and c.side = 'client'
                            and c.status = 'verified'))
            and (p_record is null
                 or app.on_behalf_matches(p_record, p_project, 'approval', p_subject))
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

-- 0029's list with `round.added` (= domain::notify::catalogue::AUDIT_ACTIONS).
create or replace function app.notify_audit_actions() returns text[]
language sql immutable
as $$
    select array[
        'comment.assigned',
        'date_change.approved',
        'date_change.declined',
        'date_change.requested',
        'delay_flag.created',
        'extra_round.requested',
        'items.approved',
        'milestone.assigned',
        'milestone.updated',
        'plan.confirmed',
        'plan.sent',
        'round.added',
        'round.not_counted',
        'round.sent',
        'studio_note.posted',
        'task.created',
        'task.updated',
        'version.approved',
        'version.shared'
    ]::text[]
$$;

-- 0028's hints with `comment_done` (the studio only) and `round_additions`.
create or replace function app.live_query(p_table text) returns text
language sql immutable
as $$
    select case p_table
        when 'comments' then
            'select studio_id, project_id, app.live_comment_audience(side, status), null::uuid, ''comments'', version_id from {r}'
        when 'conflict_flags' then
            'select r.studio_id, r.project_id, case when r.side = ''studio'' then ''studio''
                    when exists (select 1 from app.comments c
                                 where c.id in (r.comment_a, r.comment_b) and c.status = ''pending'')
                    then ''client'' else ''both'' end,
                    null::uuid, ''comments'', r.milestone_id from {r} r'
        when 'comment_addresses' then
            'select r.studio_id, r.project_id,
                    coalesce((select app.live_comment_audience(c.side, c.status)
                              from app.comments c where c.id = r.comment_id), ''studio''),
                    null::uuid, ''comments'', r.version_id from {r} r'
        when 'comment_snapshots' then
            'select studio_id, project_id, ''studio'', null::uuid, ''comments'', null::uuid from {r}'
        when 'comment_assignments' then
            'select studio_id, project_id, ''studio'', null::uuid, ''comments'', null::uuid from {r}
             union all
             select studio_id, project_id, ''user'', assignee_id, ''work'', null::uuid from {r}'
        when 'comment_disputes' then
            'select r.studio_id, r.project_id, app.live_comment_audience(c.side, c.status), null::uuid, ''comments'', c.version_id
             from {r} r join app.comments c on c.id = r.comment_id'
        when 'comment_done' then
            'select studio_id, project_id, ''studio'', null::uuid, ''comments'', null::uuid from {r}
             union all
             select r.studio_id, r.project_id, ''user'', a.assignee_id, ''work'', null::uuid
             from {r} r join app.comment_assignments a on a.comment_id = r.comment_id'
        when 'versions' then
            'select studio_id, project_id,
                    case when visibility = ''shared'' or released_at is not null then ''both'' else ''studio'' end,
                    null::uuid, ''versions'', id from {r}'
        when 'version_items' then
            'select studio_id, project_id, app.live_version_audience(version_id), null::uuid, ''versions'', version_id from {r}'
        when 'files' then
            'select studio_id, project_id, app.live_file_audience(id), null::uuid, ''versions'', null::uuid from {r}'
        when 'renditions' then
            'select studio_id, project_id, app.live_file_audience(file_id), null::uuid, ''versions'', null::uuid from {r}'
        when 'milestones' then
            'select studio_id, project_id, case when kind = ''internal'' then ''studio'' else ''both'' end,
                    null::uuid, ''planning'', id from {r}'
        when 'tasks' then
            'select studio_id, project_id, ''studio'', null::uuid, ''planning'', milestone_id from {r}
             union all
             select studio_id, project_id, ''user'', assignee_user_id, ''work'', null::uuid from {r}
             where assignee_user_id is not null'
        when 'milestone_assignees' then
            'select studio_id, project_id, ''studio'', null::uuid, ''planning'', milestone_id from {r}
             union all
             select studio_id, project_id, ''user'', user_id, ''work'', null::uuid from {r}'
        when 'client_delay_flags' then
            'select studio_id, project_id, ''studio'', null::uuid, ''planning'', milestone_id from {r}'
        when 'rounds' then
            'select studio_id, project_id, ''both'', null::uuid, ''review'', version_id from {r}'
        when 'round_additions' then
            'select r.studio_id, r.project_id, ''both'', null::uuid, ''review'', x.version_id
             from {r} r join app.rounds x on x.id = r.round_id'
        when 'approvals' then
            'select studio_id, project_id, ''both'', null::uuid, ''review'', version_id from {r}'
        when 'approval_requests' then
            'select studio_id, project_id, ''both'', null::uuid, ''review'', null::uuid from {r}'
        when 'plan_snapshots' then
            'select studio_id, project_id, ''both'', null::uuid, ''planning'', null::uuid from {r}'
        when 'date_change_requests' then
            'select studio_id, project_id, ''both'', null::uuid, ''planning'', milestone_id from {r}'
        when 'project_history' then
            'select studio_id, project_id, ''both'', null::uuid, ''history'', id from {r}'
        when 'studio_notes' then
            'select studio_id, project_id, ''both'', null::uuid, ''project'', null::uuid from {r}'
        when 'projects' then
            'select studio_id, id, ''both'', null::uuid, ''project'', null::uuid from {r}'
        when 'notifications' then
            'select studio_id, project_id, ''user'', user_id, ''notices'', null::uuid from {r}'
        when 'project_members' then
            'select studio_id, project_id, ''user'', user_id, ''access'', null::uuid from {r}'
        when 'studio_memberships' then
            'select studio_id, null::uuid, ''user'', user_id, ''access'', null::uuid from {r}'
        when 'users' then
            'select studio_id, null::uuid, ''user'', id, ''access'', null::uuid from {r}'
        when 'roles' then
            'select m.studio_id, null::uuid, ''user'', m.user_id, ''access'', null::uuid
             from {r} r join app.studio_memberships m on m.role_id = r.id
             union all
             select pm.studio_id, pm.project_id, ''user'', pm.user_id, ''access'', null::uuid
             from {r} r join app.project_members pm on pm.role_id = r.id and pm.status = ''active'''
        when 'role_capabilities' then
            'select m.studio_id, null::uuid, ''user'', m.user_id, ''access'', null::uuid
             from {r} r join app.studio_memberships m on m.role_id = r.role_id
             union all
             select pm.studio_id, pm.project_id, ''user'', pm.user_id, ''access'', null::uuid
             from {r} r join app.project_members pm on pm.role_id = r.role_id and pm.status = ''active'''
        end
$$;

do $$
declare
    t text;
begin
    foreach t in array array['comment_disputes', 'comment_done', 'round_additions'] loop
        execute format(
            'create trigger %I after insert on app.%I referencing new table as new_rows
             for each statement execute function app.live_capture()', t || '_live_ins', t);
        execute format(
            'create trigger %I after update on app.%I referencing old table as old_rows new table as new_rows
             for each statement execute function app.live_capture()', t || '_live_upd', t);
        execute format(
            'create trigger %I after delete on app.%I referencing old table as old_rows
             for each statement execute function app.live_capture()', t || '_live_del', t);
    end loop;
end
$$;

------------------------------------------------------------------------------------------
-- 7. Function grants
------------------------------------------------------------------------------------------

revoke all on function app.round_touched(uuid) from public;
revoke all on function app.joinable_round(uuid) from public;
revoke all on function app.guard_round_addition() from public;
revoke all on function app.clear_comment_done() from public;
revoke all on function app.client_leads(uuid) from public;
revoke all on function app.notify_client_ready(uuid, timestamptz) from public;
revoke all on function app.disputed_by(uuid) from public;
revoke all on function app.client_unsent(uuid) from public;
grant execute on function app.disputed_by(uuid) to xp_app;
grant execute on function app.client_unsent(uuid) to xp_app;
grant execute on function app.joinable_round(uuid) to xp_app;
grant execute on function app.guard_round_addition() to xp_app;
grant execute on function app.clear_comment_done() to xp_app;
grant execute on function app.client_leads(uuid) to xp_app;
grant execute on function app.notify_client_ready(uuid, timestamptz) to xp_app;
