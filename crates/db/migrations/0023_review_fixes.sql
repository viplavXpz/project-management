-- Plan 4 fix migration (Slice D, owner-approved): three schema gaps found by slices A and B.
--
-- 1. A studio context may clear a client's unsent check (`pending_verdict`) in the same update
--    that moves the comment out of `addressed` (Slice B closed such rows with a savepoint and
--    skipped them on `comments_verdict_check`). It may only clear it, never set it, and only
--    on that move; hold-backs stay out of its reach.
-- 2. `app.client_review_started(version)`: whether the client has started on a version, as the
--    studio may know it without seeing anything (D24, D39): a draft, an unsent check, a round
--    or an approval (recorded ones included). A boolean only: no count, no content.
-- 3. A conflict flag's active pair is unique per side: the client's flag of a pair and the
--    studio's flag of the same pair are independent (the client must not learn of a studio flag
--    through `already_flagged`).
-- 4. The worker reads a comment's number and side (Slice C): a pin snapshot draws the number,
--    and the worker checks it snapshots only sent client comments. Never the body.
--
-- Review gate fix round A (items 5-10; item 5 changes sections 1 and 2 in place, items 6-10
-- are sections 6-10):
-- 5. S-4: the comment guard's studio backstop. An addressed comment leaves `addressed` (to
--    verified or reopened only) inside a recorded decision only (`app.recording_decision`); a
--    logged comment opens only into a round that has an on-behalf record; a comment's number,
--    round and send time never change once set (any context). C-2: a client's checks of the
--    changes a version addressed count as the client having started on it.
-- 6. S-6: `app.review_complete` answers only for a milestone of the caller's studio on a
--    project the caller sees (no cross-tenant oracle).
-- 7. P-2: a recorded answer without comments (checks or item approvals only) carries its own
--    `approval` record of the version, like `record-approval`: a version may have several
--    `approval` records (one per recorded answer). Every other kind stays one per subject.
-- 8. C-2 / P-2: the history kind `changes_checked` ("2 changes checked on Version 2"), for an
--    answer of checks without comments or approvals, the client's own or recorded.
-- 9. C-11: one automatic client delay flag per version (`version_id`, unique for `auto`).
-- 10. C-7: a one-off poster for every ready model that has none yet (models processed before
--     posters existed). Idempotent (`poster:{file}:backfill`); see the note there.

------------------------------------------------------------------------------------------
-- 1. The studio clears an unsent check when it moves a comment out of `addressed`
--    (and, fix round A S-4, the studio backstop: see the header, item 5)
------------------------------------------------------------------------------------------

-- Fix round A (S-4): whether the transaction is inside a recorded client decision of
-- `p_project` made by the caller: `app.recorded_decision` (transaction-local, set by
-- db::review_core::recording) names an on-behalf record of that project the caller recorded.
-- Only the recorded flows (record-feedback, record-approval) set it, right after inserting
-- their record. SECURITY DEFINER: the record is read whatever the caller's row-level view.
create function app.recording_decision(p_project uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1 from app.on_behalf_records r
        where r.id = case when coalesce(current_setting('app.recorded_decision', true), '')
                               ~ '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'
                          then current_setting('app.recorded_decision', true)::uuid end
          and r.project_id = p_project
          and r.studio_id = app.current_studio_id()
          and r.recorded_by = app.current_user_id()
          and r.subject_kind in ('round', 'approval')
    )
$$;
revoke all on function app.recording_decision(uuid) from public;
grant execute on function app.recording_decision(uuid) to xp_app;

create or replace function app.guard_comment_update() returns trigger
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
    -- S-4: a comment's number, round and send time are written once, at its send.
    if (old.number is not null and new.number is distinct from old.number)
       or (old.round_id is not null and new.round_id is distinct from old.round_id)
       or (old.sent_at is not null and new.sent_at is distinct from old.sent_at) then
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
        if (new.held_back_by, new.held_back_at)
           is distinct from (old.held_back_by, old.held_back_at) then
            raise exception 'comment_not_visible' using errcode = 'P0001';
        end if;
        -- The one change the studio may make to a check: clear it while moving the comment
        -- out of `addressed` (the check no longer applies to anything).
        if new.pending_verdict is distinct from old.pending_verdict
           and not (new.pending_verdict is null
                    and old.status = 'addressed' and new.status <> 'addressed') then
            raise exception 'comment_not_visible' using errcode = 'P0001';
        end if;
        -- S-4: the studio answers for the client only through a recorded decision. An
        -- addressed comment leaves `addressed` only for verified or reopened, and only inside
        -- one; a logged comment leaves `logged` only to open, into a recorded round.
        if old.status = 'addressed' and new.status <> 'addressed'
           and not (new.status in ('verified', 'reopened')
                    and app.recording_decision(new.project_id)) then
            raise exception 'comment_not_recorded' using errcode = 'P0001';
        end if;
        if old.status = 'logged' and new.status <> 'logged'
           and not (new.status = 'open'
                    and exists (select 1 from app.rounds r
                                where r.id = new.round_id and r.project_id = new.project_id
                                  and r.on_behalf_id is not null)) then
            raise exception 'comment_not_recorded' using errcode = 'P0001';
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

------------------------------------------------------------------------------------------
-- 2. Whether the client has started on a version (D24, D39)
------------------------------------------------------------------------------------------

-- True when the version has a client draft (held back or not), a client comment sent or
-- recorded on it, an unsent check on a comment it addressed, a round or an approval (recorded
-- ones included). SECURITY DEFINER so a studio context learns this one bit about drafts and
-- checks it cannot read; false for a version the caller cannot see.
create function app.client_review_started(p_version uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1 from app.versions v
        where v.id = p_version
          and v.studio_id = app.current_studio_id()
          and v.project_id in (select app.visible_project_ids())
          and v.deleted_at is null
          and (
              exists (select 1 from app.comments c
                      where c.version_id = v.id and c.side = 'client'
                        and c.status <> 'logged' and c.deleted_at is null)
              or exists (select 1 from app.comments c
                         where c.addressed_in_version_id = v.id
                           and c.pending_verdict is not null)
              -- Fix round A (C-2): a change of this version the client checked (looks good,
              -- or still needs work), in the portal or recorded.
              or exists (select 1 from app.comments c
                         where c.addressed_in_version_id = v.id and c.side = 'client'
                           and c.status in ('verified', 'reopened'))
              or exists (select 1 from app.rounds r where r.version_id = v.id)
              or exists (select 1 from app.approvals a where a.version_id = v.id)
          )
    )
$$;
revoke all on function app.client_review_started(uuid) from public;
grant execute on function app.client_review_started(uuid) to xp_app;

------------------------------------------------------------------------------------------
-- 3. One active flag of a pair per side
------------------------------------------------------------------------------------------

drop index app.conflict_flags_active_pair_key;
create unique index conflict_flags_active_pair_key
    on app.conflict_flags (comment_a, comment_b, side)
    where cleared_at is null;

------------------------------------------------------------------------------------------
-- 4. The worker reads a comment's number and side (never its words)
------------------------------------------------------------------------------------------

grant select (number, side) on app.comments to xp_worker;

------------------------------------------------------------------------------------------
-- 6. S-6: review completeness only for what the caller may see
------------------------------------------------------------------------------------------

-- 0022's function, answering false for a milestone of another studio or of a project the
-- caller does not see (it was a cross-tenant oracle on any milestone id).
create or replace function app.review_complete(p_milestone uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    with cur as (
        select v.id from app.versions v
        join app.milestones m on m.id = v.milestone_id
        where v.milestone_id = p_milestone and v.kind = 'review' and v.visibility = 'shared'
          and v.deleted_at is null
          and m.studio_id = app.current_studio_id()
          and m.project_id in (select app.visible_project_ids())
        order by v.client_number desc
        limit 1
    )
    select exists (select 1 from app.version_items vi join cur on vi.version_id = cur.id)
       and not exists (
           select 1 from app.version_items vi join cur on vi.version_id = cur.id
           where not exists (select 1 from app.approvals a
                             where a.slot_id = vi.slot_id and a.file_id = vi.file_id))
$$;

------------------------------------------------------------------------------------------
-- 7. P-2: several recorded answers on one version
------------------------------------------------------------------------------------------

-- An `approval` record's subject is the version (the approvals link it, and the history row
-- names the version): a version gets one per recorded answer without comments (record-feedback
-- with checks or item approvals only) and one per record-approval. Every other kind keeps one
-- record per subject (409 already_recorded). The index keeps the constraint's name, which the
-- API maps.
alter table app.on_behalf_records drop constraint on_behalf_records_one_per_subject;
create unique index on_behalf_records_one_per_subject
    on app.on_behalf_records (subject_kind, subject_id)
    where subject_kind <> 'approval';

------------------------------------------------------------------------------------------
-- 8. C-2 / P-2: the history of an answer of checks only
------------------------------------------------------------------------------------------

alter table app.project_history drop constraint project_history_kind_check;
alter table app.project_history add constraint project_history_kind_check
    check (kind in ('plan_confirmed', 'date_change_approved', 'date_change_declined',
                    'finals_released', 'finals_withdrawn',
                    'feedback_sent', 'items_approved', 'version_approved',
                    'extra_round_requested', 'extra_round_decided', 'review_reopened',
                    'changes_checked'));

alter table app.project_history drop constraint project_history_honest_check;
alter table app.project_history add constraint project_history_honest_check check (
    case when kind in ('plan_confirmed', 'date_change_approved', 'date_change_declined',
                       'feedback_sent', 'items_approved', 'version_approved',
                       'extra_round_requested', 'changes_checked')
         then (actor_side = 'studio') = (on_behalf_id is not null)
         else actor_side = 'studio' and on_behalf_id is null
    end);

-- 0022's function with `changes_checked`: the subject is a review version of the project with
-- a verified change; a recorded one links an `approval` record of that version.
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
                                     'extra_round_requested', 'changes_checked'))
                )
                and (select app.history_matches_decision(kind, project_id, subject_id, null,
                                                         actor_id))
            )
        )
    );

------------------------------------------------------------------------------------------
-- 9. C-11: one automatic delay flag per version
------------------------------------------------------------------------------------------

-- The version whose late answer raised an automatic flag. A version's first late answer (a
-- round, an approval, checks; the client's or recorded) flags it; later ones do not (the
-- insert is `on conflict do nothing`). Manual flags carry none.
alter table app.client_delay_flags
    add column version_id uuid null,
    add constraint client_delay_flags_version_fkey
        foreign key (version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete set null (version_id);
create unique index client_delay_flags_auto_version_key
    on app.client_delay_flags (version_id) where source = 'auto' and version_id is not null;

------------------------------------------------------------------------------------------
-- 10. C-7: posters for models processed before posters existed
------------------------------------------------------------------------------------------

-- A one-off job per ready, live model with a current `glb_web` and no current poster. Done
-- here rather than in a worker startup sweep: it runs exactly once per database (the
-- migrator's bookkeeping), needs no new worker query or grant, and every later model gets its
-- poster from its process run (`poster:{file}:{n}`). Idempotent all the same (the key
-- `poster:{file}:backfill` is unique per studio). A database with no models queues nothing.
insert into app.jobs (id, studio_id, kind, payload, idempotency_key, priority, status,
                      run_after, attempts, max_attempts, created_at, updated_at)
select uuidv7(), f.studio_id, 'render_model_poster', jsonb_build_object('file_id', f.id),
       'poster:' || f.id || ':backfill', 100, 'queued', now(), 0, 3, now(), now()
from app.files f
where f.media_kind = 'model' and f.status = 'ready' and f.deleted_at is null
  and exists (select 1 from app.renditions r
              where r.file_id = f.id and r.kind = 'glb_web' and r.superseded_at is null)
  and not exists (select 1 from app.renditions r
                  where r.file_id = f.id and r.kind = 'model_poster' and r.superseded_at is null)
on conflict (studio_id, idempotency_key) do nothing;