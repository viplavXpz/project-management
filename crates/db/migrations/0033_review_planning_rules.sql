-- E2E fix round, batch FX3: review, planning and concurrency rules.
--
--  1. SPEC-1 / DATA-1: the Delivery milestone becomes Done only by a release. A user context
--     may move it to Done only while a released final of it exists, and out of Done only once
--     none is released (a withdrawal). Migrations and fixtures (no user context) are not checked.
--  2. SPEC-3: the studio's working days for anyone of the studio (clients included), so the one
--     due-day rule (`domain::needs_you::client_due_on`) runs with the live calendar everywhere.
--  3. SPEC-4: `app.review_complete` answers the notifier too, which has no user context (the
--     digest reuses the facts loader), through an unscoped inner function nobody may call.
--  4. RACE-1: `project_history.seq`, the commit order of a project's history (rows are appended
--     under the project lock); "latest" reads order by it, never by a timestamp.
--  5. RACE-3: whether the client has unsent drafts or checks on a version (one bit for the
--     studio, like `app.client_review_started`).
--  6. CLIENT-9: approving a version closes a pending extra-round request of its milestone
--     (declined, "the version was approved"); a client approver has no update right on requests
--     or rounds, so a narrow definer function does it.
--  7. DATA-8: review milestones whose status does not follow their review (pre-Plan-4 manual
--     statuses) are normalised.
--  8. CLIENT-1: a send that approves some items without comments (no round) is recorded as
--     `items_approved` about the version; the history guard accepts that subject.

------------------------------------------------------------------------------------------
-- 1. Delivery by release only
------------------------------------------------------------------------------------------

create function app.guard_delivery_milestone_status() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_released boolean;
begin
    if app.current_user_id() is null then
        return new;
    end if;
    if new.kind <> 'delivery' or new.status is not distinct from old.status then
        return new;
    end if;
    select exists (select 1 from app.versions v
                   where v.milestone_id = new.id and v.kind = 'final'
                     and v.released_at is not null and v.deleted_at is null)
    into v_released;
    if new.status = 'done' and not v_released then
        raise exception 'delivery_by_release' using errcode = 'P0001';
    end if;
    if old.status = 'done' and old.kind = 'delivery' and v_released then
        raise exception 'delivery_by_release' using errcode = 'P0001';
    end if;
    return new;
end
$$;
revoke all on function app.guard_delivery_milestone_status() from public;
grant execute on function app.guard_delivery_milestone_status() to xp_app;
create trigger milestones_delivery_status_guard before update of status on app.milestones
    for each row execute function app.guard_delivery_milestone_status();

------------------------------------------------------------------------------------------
-- 2. The studio's working days (SPEC-3)
------------------------------------------------------------------------------------------

-- Whether the connection is the notifier's: its login, or `set role xp_notifier` (only a member
-- may). Neither changes inside a definer function, unlike current_user. Owner only: the definer
-- functions below ask it.
create function app.session_is_notifier() returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select session_user = 'xp_notifier'
        or coalesce(current_setting('role', true), '') = 'xp_notifier'
$$;
revoke all on function app.session_is_notifier() from public;

-- Working weekdays (ISO numbers) and holiday dates of `p_studio`. Anyone of that studio may
-- read them (a client's due days use them); a user of another studio gets no row. The notifier
-- (its own login, no user context) reads any studio's.
create function app.studio_working_days(p_studio uuid)
returns table (weekdays smallint[], holidays date[])
language sql stable security definer
set search_path = app, pg_temp
as $$
    select wc.working_weekdays,
           coalesce((select array_agg(h.on_date order by h.on_date)
                     from app.holidays h where h.studio_id = wc.studio_id), '{}')
    from app.working_calendar wc
    where wc.studio_id = p_studio
      and (app.session_is_notifier() or app.current_studio_id() = p_studio)
$$;
revoke all on function app.studio_working_days(uuid) from public;
grant execute on function app.studio_working_days(uuid) to xp_app, xp_notifier;

------------------------------------------------------------------------------------------
-- 3. The notifier reuses the facts loader (SPEC-4)
------------------------------------------------------------------------------------------

-- 0023's rule without its scope. Owner only (no grants): the migration below and
-- `app.review_complete` use it.
create function app.review_complete_unscoped(p_milestone uuid) returns boolean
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
revoke all on function app.review_complete_unscoped(uuid) from public;

-- 0023 scopes the answer to the context user's projects. The notifier logs in as its own role,
-- has no user context and already reads these tables whole (`notifier_select`), so it gets the
-- answer too (`app.session_is_notifier`).
create or replace function app.review_complete(p_milestone uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select (app.session_is_notifier()
            or exists (select 1 from app.milestones m
                       where m.id = p_milestone
                         and m.studio_id = app.current_studio_id()
                         and m.project_id in (select app.visible_project_ids())))
       and app.review_complete_unscoped(p_milestone)
$$;
grant execute on function app.review_complete(uuid) to xp_notifier;

------------------------------------------------------------------------------------------
-- 4. History in commit order (RACE-1)
------------------------------------------------------------------------------------------

alter table app.project_history add column seq bigint generated always as identity;
create index project_history_seq_idx on app.project_history (project_id, seq);

------------------------------------------------------------------------------------------
-- 5. Unsent client drafts on a version (RACE-3)
------------------------------------------------------------------------------------------

create function app.client_has_drafts(p_version uuid) returns boolean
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
                        and c.status = 'pending' and c.deleted_at is null)
              or exists (select 1 from app.comments c
                         where c.addressed_in_version_id = v.id
                           and c.pending_verdict is not null)
          )
    )
$$;
revoke all on function app.client_has_drafts(uuid) from public;
grant execute on function app.client_has_drafts(uuid) to xp_app;

-- The Lead confirmed it (RACE-3): the client's unsent drafts on `p_version` are soft-deleted and
-- their unsent checks cleared. Studio only. Like `app.soft_delete_comment` it needs the owner's
-- rights; `app.guard_comment_update` hides drafts from the studio, so the user is blanked for
-- these two writes and put back. Answers how many were discarded, never their content.
create function app.discard_client_drafts(p_version uuid, p_at timestamptz) returns int
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
    v_drafts int;
    v_checks int;
begin
    if app.current_side() is distinct from 'studio' or not app.client_has_drafts(p_version) then
        return 0;
    end if;
    perform set_config('app.user_id', '', true);
    update app.comments
    set deleted_at = p_at, deleted_by = v_user, updated_at = p_at
    where version_id = p_version and side = 'client' and status = 'pending'
      and deleted_at is null;
    get diagnostics v_drafts = row_count;
    update app.comments set pending_verdict = null, updated_at = p_at
    where addressed_in_version_id = p_version and pending_verdict is not null;
    get diagnostics v_checks = row_count;
    perform set_config('app.user_id', v_user::text, true);
    return v_drafts + v_checks;
end
$$;
revoke all on function app.discard_client_drafts(uuid, timestamptz) from public;
grant execute on function app.discard_client_drafts(uuid, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- 6. Approval closes a pending extra round (CLIENT-9)
------------------------------------------------------------------------------------------

-- Declines every pending extra-round request of the milestone's rounds once its review is
-- complete, exactly as a Lead's decline does (approval_requests::decide_extra): the round stops
-- counting, its open comments become `not_changing` and lose their ticks, all with the reason.
-- The approver is the decider on the rows.
--
-- `app.guard_client_decision` refuses a client deciding a request, and stays as it is. This
-- function is the one exception, so it checks for itself: an active user who sees the project,
-- a complete review, and (for a client) the review window their approval opened. The guards read
-- the user from `app.user_id`; it is blanked for these writes only and put back.
create function app.close_extra_on_approval(p_milestone uuid, p_note text, p_at timestamptz)
returns table (closed_request uuid, closed_round uuid, closed_number int, closed_comments uuid[])
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
    v_reason text := 'Extra round not accepted: ' || p_note;
    v_row record;
    v_comments uuid[];
begin
    if v_user is null or not app.review_complete(p_milestone)
       or (app.current_side() is distinct from 'studio' and not app.review_window_open())
       or not exists (select 1 from app.milestones m
                      where m.id = p_milestone and m.studio_id = app.current_studio_id()
                        and m.project_id in (select app.visible_project_ids())) then
        return;
    end if;
    perform set_config('app.user_id', '', true);
    for v_row in
        select q.id as request, r.id as round, r.number
        from app.approval_requests q join app.rounds r on r.id = q.round_id
        where r.milestone_id = p_milestone and q.kind = 'extra_round' and q.status = 'pending'
        order by q.id for update of q
    loop
        update app.approval_requests
        set status = 'declined', decided_by = v_user, decided_at = p_at, decision_note = p_note
        where id = v_row.request;
        update app.rounds
        set counted = false, not_counted_reason = v_reason, not_counted_by = v_user,
            not_counted_at = p_at
        where id = v_row.round and counted;
        select coalesce(array_agg(x.id), '{}') into v_comments
        from (select c.id from app.comments c
              where c.round_id = v_row.round and c.side = 'client'
                and c.status in ('open', 'in_progress', 'reopened')
              order by c.id for update) x;
        update app.comments
        set status = 'not_changing', not_changing_reason = v_reason, updated_at = p_at
        where id = any(v_comments);
        delete from app.comment_addresses a where a.comment_id = any(v_comments);
        closed_request := v_row.request;
        closed_round := v_row.round;
        closed_number := v_row.number;
        closed_comments := v_comments;
        return next;
    end loop;
    perform set_config('app.user_id', v_user::text, true);
end
$$;
revoke all on function app.close_extra_on_approval(uuid, text, timestamptz) from public;
grant execute on function app.close_extra_on_approval(uuid, text, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- 7. Review milestones follow their review (DATA-8)
------------------------------------------------------------------------------------------

-- Done only when the current review is complete; complete (and never reopened) is Done. A
-- review milestone that is not complete goes back to In progress when a version was ever shared
-- on it, else to Not started. A migration has no user context, so it must use the unscoped
-- rule: `app.review_complete` is always false here and would reopen every finished review.
update app.milestones m
set status = case when exists (select 1 from app.versions v
                               where v.milestone_id = m.id and v.kind = 'review'
                                 and v.ever_shared and v.deleted_at is null)
                  then 'in_progress' else 'not_started' end,
    completed_at = null
where m.kind = 'review' and m.status = 'done' and not app.review_complete_unscoped(m.id);

update app.milestones m
set status = 'done', completed_at = coalesce(m.completed_at, now())
where m.kind = 'review' and m.status <> 'done' and m.review_reopened_at is null
  and app.review_complete_unscoped(m.id);

------------------------------------------------------------------------------------------
-- 8. Items approved without a round (CLIENT-1)
------------------------------------------------------------------------------------------

-- 0023's function, with `items_approved` also about a version (approvals outside a round).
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
