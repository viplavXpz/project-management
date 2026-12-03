-- The team runs itself, slice 2: feedback assigns itself, Pass on, guests (owner, 3 Dec 2026).
--
--  1. `comment_assignments.auto`: the portal gave it by itself (nobody assigned it). Such an
--     assignment does not close the round to late comments (D6); everything a person does still
--     does. `app.auto_assign_round` writes them in the transaction of the send, because a
--     client's transaction may not write assignments.
--
--  2. Pass on (D7, D8): `comment_assignments.passed_from`; `project_members.guest`, someone who is
--     on the project only for work passed on to them, and the rules that end it. Who can be picked
--     and how busy they are: `app.colleagues`, `app.colleagues_busy`.
--
-- Redefined from their latest definitions: `app.round_touched` (0043), `app.release_unassigned`
-- (0032), `app.notify_audit_actions` (0043). `app.live_query` (0043) is unchanged: a hand-over
-- writes comment_assignments, which has its hints.

------------------------------------------------------------------------------------------
-- 1. Feedback assigns itself
------------------------------------------------------------------------------------------

-- The release before this one assigns without naming `auto`, also over an automatic one: the
-- audit log says it was a person then.
alter table app.comment_assignments
    add column auto boolean not null default false,
    alter column assigned_by drop not null,
    add constraint comment_assignments_by_check check (auto or assigned_by is not null);

-- Whether `p_user` can be given work on `p_project` on `p_today`, as a Lead's own assignment
-- decides it (`ASSIGNABLE` in db/src/assignments.rs): an active studio person, not a freelancer
-- whose access ended, reaching every project or an active member of this one. Runs as the caller.
create function app.can_have_work(p_project uuid, p_user uuid, p_today date) returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select exists (
        select 1
        from app.projects p
        join app.users u on u.id = p_user and u.studio_id = p.studio_id
        join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
        join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
        where p.id = p_project and u.side = 'studio' and u.status = 'active'
          and not (m.is_freelancer and coalesce(m.access_ends_on < p_today, false))
          and (r.project_scope = 'all'
               or exists (select 1 from app.project_members pm
                          where pm.project_id = p.id and pm.user_id = u.id
                            and pm.role_id is null and pm.status = 'active')))
$$;

-- 0043's function. Only what a person gave counts as started; `comment.auto_assigned` is not in
-- the list of actions.
create or replace function app.round_touched(p_round uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
               select 1 from app.comments c
               where c.round_id = p_round
                 and (c.status <> 'open'
                      or exists (select 1 from app.comment_assignments a
                                 where a.comment_id = c.id and not a.auto)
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

-- Give the open comments of a round that nobody has to the person who uploaded the file each is
-- on, if they can still be given work and do not give out work themselves; else to the only
-- person on the milestone; else to nobody (D5). Never a comment the client team disagrees on, nor
-- a round that waits for the studio's yes. It takes a round, never a person, and answers how many
-- it gave. Called by a send, a recorded answer and an accepted extra round, under the project
-- lock. One audit entry per comment, by nobody; one outbox row per person, so each hears it once.
create function app.auto_assign_round(p_round uuid, p_at timestamptz) returns int
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_round app.rounds;
    v_given int;
begin
    select r.* into v_round from app.rounds r
    where r.id = p_round
      and r.studio_id = app.current_studio_id()
      and r.project_id in (select app.visible_project_ids());
    if not found or app.current_user_id() is null
       or not coalesce(
           (app.current_side() = 'client' and app.review_window_open())
           or (app.current_side() = 'studio'
               and (app.current_user_has_project_cap(v_round.project_id, 'client_decision.record')
                    or app.current_user_has_project_cap(v_round.project_id, 'extra_round.decide'))),
           false) then
        raise exception 'not_allowed' using errcode = '42501';
    end if;
    if not v_round.counted
       or exists (select 1 from app.approval_requests q
                  where q.round_id = p_round and q.status = 'pending') then
        return 0;
    end if;
    with facts as (
        select (p_at at time zone 'Asia/Kolkata')::date as today
    ), only_one as (
        select (array_agg(a.user_id))[1] as user_id
        from app.milestone_assignees a
        where a.milestone_id = v_round.milestone_id
        having count(*) = 1
    ), chosen as (
        select c.id,
               case
                   when app.can_have_work(c.project_id, f.uploaded_by, facts.today)
                        and not exists (select 1 from app.studio_memberships m
                                        join app.role_capabilities rc on rc.role_id = m.role_id
                                        where m.user_id = f.uploaded_by
                                          and rc.cap_key = 'comment.assign')
                       then f.uploaded_by
                   when app.can_have_work(c.project_id, o.user_id, facts.today)
                       then o.user_id
               end as holder
        from app.comments c
        cross join facts
        join app.files f on f.id = c.file_id
        left join only_one o on true
        where c.round_id = p_round and c.status = 'open' and c.side = 'client'
          and c.deleted_at is null
          and cardinality(app.disputed_by(c.id)) = 0
    ), given as (
        insert into app.comment_assignments
            (comment_id, studio_id, project_id, assignee_id, assigned_by, assigned_at, auto)
        select x.id, v_round.studio_id, v_round.project_id, x.holder, null, p_at, true
        from chosen x where x.holder is not null
        on conflict (comment_id) do nothing
        returning comment_id, assignee_id
    ), logged as (
        insert into app.audit_events
            (studio_id, actor_user_id, action, target_type, target_id, data, at)
        select v_round.studio_id, null, 'comment.auto_assigned', 'comment', g.comment_id,
               jsonb_build_object('project', v_round.project_id, 'round', p_round,
                                  'before', jsonb_build_object('assignee', null),
                                  'after', jsonb_build_object('assignee', g.assignee_id)),
               p_at
        from given g join app.comments c on c.id = g.comment_id
        order by c.number
    ), told as (
        insert into app.notify_outbox
            (studio_id, source, action, project_id, subject_type, subject_id, data, at)
        select v_round.studio_id, 'scan', 'round_assigned', v_round.project_id, 'round', p_round,
               jsonb_build_object('event', 'assigned_to_you', 'assignee', g.assignee_id,
                                  'comments', jsonb_agg(g.comment_id order by c.number)),
               p_at
        from given g join app.comments c on c.id = g.comment_id
        group by g.assignee_id
    )
    select count(*) into v_given from given;
    if v_given > 0 then
        perform pg_notify('xp_notify', '');
    end if;
    return v_given;
end
$$;

revoke all on function app.can_have_work(uuid, uuid, date) from public;
revoke all on function app.auto_assign_round(uuid, timestamptz) from public;
grant execute on function app.can_have_work(uuid, uuid, date) to xp_app;
grant execute on function app.auto_assign_round(uuid, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- 2. Pass on, and guests
------------------------------------------------------------------------------------------

-- Who had the comment before, when it was passed on: what an Undo goes back to.
alter table app.comment_assignments
    add column passed_from uuid null,
    add constraint comment_assignments_passed_from_fkey
        foreign key (passed_from, studio_id) references app.users (id, studio_id);

-- A studio person who is on the project only for work passed on to them. They see the whole
-- project (D8), until the last of it is closed.
alter table app.project_members
    add column guest boolean not null default false,
    add constraint project_members_guest_check check (not guest or role_id is null);
-- A milestone or a task given by a Lead makes someone who had left a normal member again.
grant update (guest) on app.project_members to xp_app;

-- THE rule of what keeps a guest besides a milestone or a task: an open comment. Task 6 adds open
-- QC requests here, and only here. Runs as the caller.
create function app.guest_has_review_work(p_project uuid, p_user uuid) returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select exists (
        select 1 from app.comment_assignments a
        join app.comments c on c.id = a.comment_id
        where a.project_id = p_project and a.assignee_id = p_user
          and c.deleted_at is null and c.status in ('open', 'in_progress', 'reopened'))
$$;

-- Nothing left of any kind.
create function app.guest_is_spent(p_project uuid, p_user uuid) returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select not app.guest_has_review_work(p_project, p_user)
       and not exists (select 1 from app.milestone_assignees a
                       where a.project_id = p_project and a.user_id = p_user)
       and not exists (select 1 from app.tasks t
                       where t.project_id = p_project and t.assignee_user_id = p_user)
$$;

-- 0032's function: a guest's access does not end with a milestone or a task while other work
-- keeps them.
create or replace function app.release_unassigned(p_project uuid, p_users uuid[]) returns setof uuid
language sql volatile security definer
set search_path = app, pg_temp
as $$
    update app.project_members pm set status = 'removed'
    where pm.project_id = p_project and pm.user_id = any(p_users)
      and pm.role_id is null and pm.status = 'active'
      and p_project in (select app.visible_project_ids())
      -- XSEC-8: recording the client's decision can remove the work too; whoever records it ends
      -- the access that went with it (only of people with no assignment left).
      and ((app.current_side() = 'studio'
            and (app.may_write_project_member(p_project, null)
                 or app.current_user_has_project_cap(p_project, 'client_decision.record')))
           or (app.current_side() = 'client' and app.change_window_open()))
      and not exists (select 1 from app.milestone_assignees a
                      where a.project_id = p_project and a.user_id = pm.user_id)
      and not exists (select 1 from app.tasks t
                      where t.project_id = p_project and t.assignee_user_id = pm.user_id)
      and not (pm.guest and app.guest_has_review_work(p_project, pm.user_id))
    returning pm.user_id
$$;

-- The people the caller may pass work of `p_project` on to (D7): every active full-time studio
-- person, and freelancers only when they are on the project; a freelancer sees only people of the
-- project. Never the caller. Runs as the caller, and nobody for a client.
create function app.colleagues(p_project uuid, p_today date)
returns table (user_id uuid, name text, freelancer boolean, on_project boolean)
language sql stable
set search_path = app, pg_temp
as $$
    select x.id, x.display_name, x.is_freelancer, x.here
    from (select u.id, u.display_name, m.is_freelancer,
                 app.can_have_work(p_project, u.id, p_today) as here
          from app.users u
          join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
          where u.side = 'studio' and u.status = 'active'
            and u.studio_id = app.current_studio_id()
            and not (m.is_freelancer and coalesce(m.access_ends_on < p_today, false))) x
    where app.current_side() = 'studio'
      and p_project in (select app.visible_project_ids())
      and x.id <> app.current_user_id()
      and (x.here
           or not (x.is_freelancer
                   or exists (select 1 from app.studio_memberships me
                              where me.user_id = app.current_user_id() and me.is_freelancer)))
$$;

-- When the studio's people are busy between two days, on every project of the studio that is not
-- archived: no project, no name of the work, and nothing outside those days. An artist sees only
-- their own projects, so this is the owner's to answer; the API says only a count of days and the
-- first free one. What counts as busy is decided in domain::schedule::counts_as_booking.
create function app.colleagues_busy(p_project uuid, p_from date, p_to date)
returns table (user_id uuid, whole_milestone text, status text, placeholder boolean,
               from_day date, to_day date)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select b.user_id, b.kind, b.status, b.placeholder,
           greatest(b.planned_start, p_from), least(b.planned_end, p_to)
    from (select t.assignee_user_id as user_id, null::text as kind, t.status,
                 m.dates_placeholder as placeholder, t.planned_start, t.planned_end, t.project_id
          from app.tasks t join app.milestones m on m.id = t.milestone_id
          where t.assignee_user_id is not null
          union all
          select a.user_id, m.kind, m.status, m.dates_placeholder, m.planned_start, m.planned_end,
                 m.project_id
          from app.milestone_assignees a join app.milestones m on m.id = a.milestone_id
          where not exists (select 1 from app.tasks t where t.milestone_id = m.id)) b
    join app.projects p on p.id = b.project_id and p.archived_at is null
    where p.studio_id = app.current_studio_id()
      and app.current_side() = 'studio'
      and p_project in (select app.visible_project_ids())
      and b.planned_start <= p_to and b.planned_end >= p_from
      and p_to - p_from <= 31
$$;

-- Put someone the caller may pass work on to on the project as a guest. False when they are on it
-- already. The caller holds the project lock and gives them the work in the same transaction.
create function app.ensure_guest(p_project uuid, p_user uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_today date := (p_at at time zone 'Asia/Kolkata')::date;
    v_here boolean;
begin
    select c.on_project into v_here from app.colleagues(p_project, v_today) c
    where c.user_id = p_user;
    if not found or app.project_is_archived(p_project) then
        raise exception 'not_allowed' using errcode = '42501';
    end if;
    if v_here then
        return false;
    end if;
    insert into app.project_members as pm (project_id, user_id, studio_id, role_id, status, guest)
    values (p_project, p_user, app.current_studio_id(), null, 'active', true)
    on conflict (project_id, user_id) do update set status = 'active', guest = true
    where pm.status <> 'active' and pm.role_id is null;
    insert into app.audit_events
        (studio_id, actor_user_id, action, target_type, target_id, data, at)
    values (app.current_studio_id(), app.current_user_id(), 'project_member.guest_added',
            'project', p_project, jsonb_build_object('user', p_user), p_at);
    return true;
end
$$;

-- End the access of guests with nothing left, and the closed comments they still held (a comment
-- the client opens again is then the Lead's to give). With a project and a person: that one, at
-- once, for someone who sees the project and holds its lock. Without: every spent guest, for the
-- periodic runner, which has no user; one whose Undo may still come keeps their access until it
-- cannot, and a project someone is writing to waits for the next run. Answers how many ended.
create function app.release_spent_guests(p_at timestamptz, p_project uuid default null,
                                         p_user uuid default null)
returns int
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    g record;
    v_n int := 0;
begin
    if (p_project is null) <> (p_user is null)
       or (p_project is null) <> (app.current_user_id() is null)
       or (p_project is not null
           and not (coalesce(app.current_side() = 'studio', false)
                    and p_project in (select app.visible_project_ids()))) then
        raise exception 'not_allowed' using errcode = '42501';
    end if;
    for g in
        select pm.project_id, pm.user_id, pm.studio_id from app.project_members pm
        where pm.guest and pm.status = 'active' and pm.role_id is null
          and (p_project is null or (pm.project_id = p_project and pm.user_id = p_user))
          and app.guest_is_spent(pm.project_id, pm.user_id)
          and (p_project is not null
               or not exists (select 1 from app.comment_assignments a
                              where a.project_id = pm.project_id and a.passed_from = pm.user_id
                                and a.assigned_at > p_at - interval '1 minute'))
        order by pm.project_id, pm.user_id
    loop
        perform 1 from app.projects p where p.id = g.project_id for no key update skip locked;
        continue when not found;
        -- Asked again under the lock.
        update app.project_members pm set status = 'removed'
        where pm.project_id = g.project_id and pm.user_id = g.user_id
          and pm.guest and pm.status = 'active'
          and app.guest_is_spent(pm.project_id, pm.user_id);
        continue when not found;
        with gone as (
            delete from app.comment_assignments a
            where a.project_id = g.project_id and a.assignee_id = g.user_id
            returning a.comment_id)
        insert into app.audit_events
            (studio_id, actor_user_id, action, target_type, target_id, data, at)
        select g.studio_id, null, 'comment.unassigned', 'comment', gone.comment_id,
               jsonb_build_object('project', g.project_id,
                                  'before', jsonb_build_object('assignee', g.user_id),
                                  'after', jsonb_build_object('assignee', null),
                                  'reason', 'left_project'), p_at
        from gone;
        insert into app.audit_events
            (studio_id, actor_user_id, action, target_type, target_id, data, at)
        values (g.studio_id, app.current_user_id(), 'project_member.released', 'project',
                g.project_id,
                jsonb_build_object('user', g.user_id, 'reason', 'guest_work_done'), p_at);
        v_n := v_n + 1;
    end loop;
    return v_n;
end
$$;

-- 0043's list with `comments.handed_over` (= domain::notify::catalogue::AUDIT_ACTIONS): the Lead's
-- one line about work passed on. The new holder hears through `comment.assigned`, as ever.
create or replace function app.notify_audit_actions() returns text[]
language sql immutable
as $$
    select array[
        'comment.assigned',
        'comments.handed_over',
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

revoke all on function app.guest_has_review_work(uuid, uuid) from public;
revoke all on function app.guest_is_spent(uuid, uuid) from public;
revoke all on function app.colleagues(uuid, date) from public;
revoke all on function app.colleagues_busy(uuid, date, date) from public;
revoke all on function app.ensure_guest(uuid, uuid, timestamptz) from public;
revoke all on function app.release_spent_guests(timestamptz, uuid, uuid) from public;
grant execute on function app.guest_has_review_work(uuid, uuid) to xp_app;
grant execute on function app.guest_is_spent(uuid, uuid) to xp_app;
grant execute on function app.colleagues(uuid, date) to xp_app;
grant execute on function app.colleagues_busy(uuid, date, date) to xp_app;
grant execute on function app.ensure_guest(uuid, uuid, timestamptz) to xp_app;
grant execute on function app.release_spent_guests(timestamptz, uuid, uuid) to xp_app;
