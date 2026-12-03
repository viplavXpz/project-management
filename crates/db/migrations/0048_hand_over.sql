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
--  3. Forgetting a person covers the reason of a hand-over (audit, assignment, what was said).
--
-- Redefined from their latest definitions: `app.round_touched` (0043), `app.release_unassigned`
-- (0032), `app.notify_audit_actions` (0043), `app.privacy_erase_core` (0030),
-- `app.notify_forget_core` (0045). `app.live_query` (0043) is unchanged: a hand-over
-- writes comment_assignments, which has its hints.

-- Both tables are changed below, and every writer of the running release takes them in this order
-- (or only one): taken at once, the migration never waits for a writer that waits for it.
lock table app.project_members, app.comment_assignments in access exclusive mode;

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

-- Who had the comment before, when it was passed on: what an Undo goes back to. `reason` and
-- `handed_over_at` are for who has it now; they go with the assignment. They hold only while
-- `handed_over_at` is `assigned_at`: the release before this one assigns without naming them.
alter table app.comment_assignments
    add column passed_from uuid null,
    add column handed_over_at timestamptz null,
    add column reason text null check (reason is null or char_length(reason) between 1 and 300),
    add constraint comment_assignments_passed_from_fkey
        foreign key (passed_from, studio_id) references app.users (id, studio_id);

-- A studio person who is on the project only for work passed on to them. They see the whole
-- project (D8), until the last of it is closed.
alter table app.project_members
    add column guest boolean not null default false,
    add constraint project_members_guest_check check (not guest or role_id is null);
-- A milestone or a task given by a Lead makes someone who had left a normal member again. Someone
-- who is here as a guest at that moment stays one: that work keeps them (`guest_is_spent`), and when
-- it is taken away again they leave with their last comment, as they would have without it.
grant update (guest) on app.project_members to xp_app;

-- THE rule of what keeps a guest besides a milestone or a task: an open comment, or one the client
-- has not checked yet (they may open it again, and it keeps its holder). Task 6 adds open QC
-- requests here, and only here. Runs as the caller.
create function app.guest_has_review_work(p_project uuid, p_user uuid) returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select exists (
        select 1 from app.comment_assignments a
        join app.comments c on c.id = a.comment_id
        where a.project_id = p_project and a.assignee_id = p_user
          and c.deleted_at is null and c.status in ('open', 'in_progress', 'reopened', 'addressed'))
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

-- Whether the minute in which `p_user` can take back a hand-over they made is still running: until
-- it is over, a guest keeps their access though nothing else is left. Runs as the caller.
create function app.hand_over_undo_open(p_project uuid, p_user uuid, p_at timestamptz)
returns boolean
language sql stable
set search_path = app, pg_temp
as $$
    select exists (select 1 from app.comment_assignments a
                   where a.project_id = p_project and a.passed_from = p_user
                     and a.assigned_at > p_at - interval '1 minute')
$$;

-- The people the caller may pass work of `p_project` on to (D7): every active full-time studio
-- person, and freelancers only when they are on the project; a freelancer sees only people of the
-- project. Never the caller. Runs as the caller, and nobody for a client.
create function app.colleagues(p_project uuid, p_today date)
returns table (user_id uuid, name text, freelancer boolean, on_project boolean,
               access_ends_on date)
language sql stable
set search_path = app, pg_temp
as $$
    select x.id, x.display_name, x.is_freelancer, x.here, x.ends
    from (select u.id, u.display_name, m.is_freelancer,
                 case when m.is_freelancer then m.access_ends_on end as ends,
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

-- Put someone the caller may pass work on to on the project as a guest: true. False when they are
-- on it already, null when they cannot be picked (D7, or deactivated a moment ago). The caller
-- holds the project lock and gives them the work in the same transaction. The person's row is
-- locked after the project, as a deactivation does, and everything is decided after that lock: a
-- deactivation either came first and is seen, or comes after and takes the work away again. The
-- caller themself (an Undo, which brings the work back to them) is locked and asked the same.
create function app.ensure_guest(p_project uuid, p_user uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_here boolean;
begin
    if not coalesce(app.current_side() = 'studio', false)
       or p_project not in (select app.visible_project_ids())
       or app.project_is_archived(p_project) then
        raise exception 'not_allowed' using errcode = '42501';
    end if;
    perform 1 from app.users u
    where u.id = p_user and u.studio_id = app.current_studio_id() and u.status = 'active'
    for share;
    if not found then
        return null;
    end if;
    if p_user = app.current_user_id() then
        return case when app.can_have_work(p_project, p_user,
                                           (p_at at time zone 'Asia/Kolkata')::date)
                    then false end;
    end if;
    select c.on_project into v_here
    from app.colleagues(p_project, (p_at at time zone 'Asia/Kolkata')::date) c
    where c.user_id = p_user;
    if not found then
        return null;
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
               or not app.hand_over_undo_open(pm.project_id, pm.user_id, p_at))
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

-- 0043's list with `comments.handed_over` (= domain::notify::catalogue::AUDIT_ACTIONS): one message
-- to the new holder and one line for the Lead. Its `comment.assigned` rows announce nothing; they
-- say what came back within 30 seconds.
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
revoke all on function app.hand_over_undo_open(uuid, uuid, timestamptz) from public;
revoke all on function app.colleagues(uuid, date) from public;
revoke all on function app.colleagues_busy(uuid, date, date) from public;
revoke all on function app.ensure_guest(uuid, uuid, timestamptz) from public;
revoke all on function app.release_spent_guests(timestamptz, uuid, uuid) from public;
grant execute on function app.guest_has_review_work(uuid, uuid) to xp_app;
grant execute on function app.guest_is_spent(uuid, uuid) to xp_app;
grant execute on function app.hand_over_undo_open(uuid, uuid, timestamptz) to xp_app;
grant execute on function app.colleagues(uuid, date) to xp_app;
grant execute on function app.colleagues_busy(uuid, date, date) to xp_app;
grant execute on function app.ensure_guest(uuid, uuid, timestamptz) to xp_app;
grant execute on function app.release_spent_guests(timestamptz, uuid, uuid) to xp_app;

------------------------------------------------------------------------------------------
-- 3. Forgetting a person: the reason of a hand-over
------------------------------------------------------------------------------------------

-- The hand-overs with a reason that `p_user` made, gave up or received. Its history is one audit
-- entry, `comments.handed_over`; nothing else keeps the text for longer than the assignment.
create function app.privacy_hand_overs(p_user uuid)
returns table (id bigint, project_id uuid, at timestamptz)
language sql stable
set search_path = app, pg_temp
as $$
    select a.id, a.project_id, a.at
    from app.audit_events a
    join app.users u on u.id = p_user and u.studio_id = a.studio_id
    where a.action = 'comments.handed_over' and a.data ->> 'reason' is not null
      and (a.actor_user_id = p_user
           or a.data #>> '{after,assignee}' = p_user::text
           or a.data #> '{before,assignees}' ? p_user::text)
$$;
revoke all on function app.privacy_hand_overs(uuid) from public;

-- 0030's function with the reasons.
create or replace function app.privacy_erase_core(p_user uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid;
    v_side text;
    v_name text;
    v_email text;
    v_phone text;
    v_anon text;
    v_contacts text[];
begin
    select u.studio_id, u.side, u.display_name, u.email::text, u.phone
    into v_studio, v_side, v_name, v_email, v_phone
    from app.users u where u.id = p_user
    for update;
    if not found then
        return false;
    end if;
    v_anon := case when v_side = 'client' then 'Former client member' else 'Former studio member' end;
    v_contacts := array_remove(array[lower(v_email), lower(v_phone)], null);

    -- Sign-in state: sessions (and previews of them), codes and send logs by identifier,
    -- invitation throttling by identifier, invitations addressed to them (their delivery rows
    -- go with them).
    delete from app.sessions s
    where s.studio_id = v_studio and (s.user_id = p_user or s.preview_target_id = p_user);
    if cardinality(v_contacts) > 0 then
        delete from app.otp_challenges c
        where c.studio_id = v_studio and lower(c.identifier) = any(v_contacts);
        delete from app.otp_send_log l
        where l.studio_id = v_studio and lower(l.identifier) = any(v_contacts);
        delete from app.invite_throttle_log t
        where t.studio_id = v_studio and t.kind = 'delivery' and lower(t.subject) = any(v_contacts);
    end if;
    delete from app.invitations i where i.studio_id = v_studio and i.user_id = p_user;

    -- Copies of the name in the history, and contact values (and, on rows about them, the
    -- name) in audit data.
    update app.project_history h
    set facts = jsonb_set(h.facts, '{actor_name}', to_jsonb(v_anon))
    where h.studio_id = v_studio and h.actor_id = p_user
      and h.facts ? 'actor_name' and h.facts ->> 'actor_name' is distinct from v_anon;
    if cardinality(v_contacts) > 0 then
        update app.audit_events a
        set data = app.privacy_scrub(a.data, v_contacts, array[]::text[], v_anon)
        where a.studio_id = v_studio
          and exists (select 1 from unnest(v_contacts) c
                      where strpos(lower(a.data::text), c) > 0);
    end if;
    if v_name is distinct from v_anon then
        update app.audit_events a
        set data = app.privacy_scrub(a.data, array[]::text[], array[v_name], v_anon)
        where a.studio_id = v_studio
          and (a.target_id = p_user or a.actor_user_id = p_user)
          and strpos(a.data::text, v_name) > 0;
    end if;

    -- 0048: the reason of a hand-over they made, gave up or received: in the history of the
    -- hand-over, and beside the assignment while it stands.
    update app.audit_events a
    set data = jsonb_set(a.data, '{reason}', to_jsonb(app.privacy_redaction_text(p_at)))
    where a.id in (select h.id from app.privacy_hand_overs(p_user) h)
      and a.data ->> 'reason' is distinct from app.privacy_redaction_text(p_at);
    update app.comment_assignments a
    set reason = app.privacy_redaction_text(p_at)
    where a.studio_id = v_studio and a.reason is not null
      and p_user in (a.assigned_by, a.passed_from, a.assignee_id)
      and a.reason is distinct from app.privacy_redaction_text(p_at);

    -- Live decision-history exports of their projects still carry their name (gate S-4): gone,
    -- objects queued for collection now.
    perform app.privacy_drop_exports(v_studio, array(
        select pm.project_id from app.project_members pm where pm.user_id = p_user
        union select r.project_id from app.on_behalf_records r
              where r.studio_id = v_studio and r.recorded_by = p_user
        union select h.project_id from app.project_history h
              where h.studio_id = v_studio and h.actor_id = p_user), p_at);

    -- The person: anonymous, no contact, no Google binding, deactivated for good.
    update app.users u
    set display_name = v_anon,
        email = null,
        phone = null,
        google_sub = null,
        status = 'deactivated',
        deactivated_at = coalesce(u.deactivated_at, p_at),
        erased_at = coalesce(u.erased_at, p_at)
    where u.id = p_user;
    return true;
end
$$;

-- 0045's function with what was said of the reasons.
create or replace function app.notify_forget_core(p_user uuid, p_at timestamptz) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid;
    v_phone  text;
    v_out    timestamptz;
    v_rules  app.privacy_rules_t;
    v_projects uuid[];
    v_linked uuid[];
    v_removed text := app.privacy_redaction_text(p_at);
    v_inbound uuid[] := '{}';
    v_asked uuid[] := '{}';
    v_passed text[];
begin
    select u.studio_id, u.phone into v_studio, v_phone
    from app.users u where u.id = p_user;
    if not found then
        return;
    end if;
    select f.whatsapp_opted_out_at into v_out from app.notify_profiles f where f.user_id = p_user;
    if v_phone is not null and v_out is not null then
        insert into app.notify_whatsapp_tombstones (studio_id, phone_sha256, at)
        values (v_studio, app.notify_phone_hash(v_phone), p_at)
        on conflict do nothing;
    end if;

    v_rules := app.privacy_rules(p_user);
    v_projects := app.privacy_projects_of(p_user);

    -- Their questions about a plan: the text goes, here and in what was sent on about it.
    select coalesce(array_agg(o.id), '{}') into v_asked
    from app.notify_outbox o
    join app.plan_questions q on q.id = o.subject_id and q.studio_id = o.studio_id
    where o.studio_id = v_studio and o.action = 'plan_question' and q.asked_by = p_user;
    update app.plan_questions q set body = v_removed
    where q.studio_id = v_studio and q.asked_by = p_user and q.body is distinct from v_removed;
    if cardinality(v_asked) > 0 then
        update app.notifications n set body = v_removed
        where n.outbox_id = any(v_asked) and n.body is distinct from v_removed;
        update app.notify_sends s
        set status = 'cancelled', cancel_reason = 'privacy', payload = null,
            updated_at = now(), final_at = coalesce(s.final_at, p_at)
        where s.outbox_id = any(v_asked) and s.status in ('held', 'queued');
        -- A message without a payload is never sent, tried again or sent another way: one that is
        -- with the provider at this moment ends there (`finish` of notify/src/deliver.rs).
        update app.notify_sends s set payload = null
        where s.outbox_id = any(v_asked) and s.payload is not null;
    end if;

    -- 0048: the reason of a hand-over they made, gave up or received, in what was said of it. A
    -- notice carries the time of its audit entry, so it is found also when the outbox was pruned.
    select coalesce(array_agg(h.id::text), '{}') into v_passed from app.privacy_hand_overs(p_user) h;
    if cardinality(v_passed) > 0 then
        update app.notify_outbox o set data = jsonb_set(o.data, '{reason}', to_jsonb(v_removed))
        where o.source = 'audit' and o.source_id = any(v_passed) and o.studio_id = v_studio
          and o.data ->> 'reason' is distinct from v_removed;
        update app.notifications n set body = v_removed
        from app.privacy_hand_overs(p_user) h
        where n.studio_id = v_studio and n.project_id = h.project_id and n.created_at = h.at
          and n.event in ('handed_over', 'assigned_to_you') and n.body not in ('', v_removed);
        -- A message may be about several hand-overs: its items name theirs.
        update app.notify_sends s
        set status = case when s.status in ('held', 'queued') then 'cancelled' else s.status end,
            cancel_reason = case when s.status in ('held', 'queued') then 'privacy'
                                 else s.cancel_reason end,
            final_at = case when s.status in ('held', 'queued') then coalesce(s.final_at, p_at)
                            else s.final_at end,
            payload = null,
            batch_items = (select coalesce(jsonb_agg(i.e - 'note' order by i.n), '[]'::jsonb)
                           from jsonb_array_elements(s.batch_items) with ordinality i(e, n)),
            updated_at = now()
        where s.studio_id = v_studio and s.event = 'assigned_to_you'
          and exists (select 1 from jsonb_array_elements(s.batch_items) e
                      where e ->> 'hand_over' = any(v_passed) and e ? 'note');
    end if;

    -- The person's inbound WhatsApp replies and everything forwarded from them.
    if v_phone is not null then
        select coalesce(array_agg(o.id), '{}') into v_inbound
        from app.notify_outbox o
        where o.studio_id = v_studio and o.source = 'inbound' and o.data ->> 'from' = v_phone;
        if cardinality(v_inbound) > 0 then
            -- The forwarded text lives in the notices (body) and the composed sends.
            update app.notifications n
            set title = app.privacy_clip(app.privacy_scrub_text(n.title, v_rules, true), 500),
                body = v_removed
            where n.outbox_id = any(v_inbound) and n.body is distinct from v_removed;
            update app.notify_sends s
            set status = 'cancelled', cancel_reason = 'privacy', payload = null,
                updated_at = now(), final_at = coalesce(s.final_at, p_at)
            where s.outbox_id = any(v_inbound) and s.status in ('held', 'queued');
            update app.notify_sends s
            set payload = null
            where s.outbox_id = any(v_inbound) and s.payload is not null;
            delete from app.notify_outbox o where o.id = any(v_inbound);
        end if;
    end if;

    -- Their own notification rows go.
    delete from app.notify_sends s where s.user_id = p_user;
    delete from app.notifications n where n.user_id = p_user;
    delete from app.notify_prefs p where p.user_id = p_user;
    delete from app.notify_profiles f where f.user_id = p_user;
    -- whatsapp_consent is append-only (the consent record) and holds no contact value.

    -- Other people's rows that mention them.
    if v_rules.probe is null then
        return;
    end if;
    -- Questions about a plan that other people wrote.
    update app.plan_questions q
    set body = x.body
    from (select p.id, app.privacy_clip(
                     app.privacy_scrub_text(p.body, v_rules, p.project_id = any(v_projects)), 500) as body
          from app.plan_questions p
          where p.studio_id = v_studio and p.body ~* v_rules.probe) x
    where q.id = x.id and q.body is distinct from x.body;
    -- Outbox rows linked to the person: their projects, their own actions, about them, or
    -- linked to nothing at all.
    select coalesce(array_agg(o.id), '{}') into v_linked
    from app.notify_outbox o
    where o.studio_id = v_studio
      and (o.project_id = any(v_projects) or o.actor_id = p_user or o.subject_id = p_user
           or strpos(o.data::text, p_user::text) > 0
           or (o.project_id is null and o.actor_id is null and o.subject_id is null
               and not o.data ? 'person_id'));
    update app.notify_outbox o
    set data = x.data
    from (select q.id, app.privacy_scrub_text_json(q.data, v_rules, q.id = any(v_linked)) as data
          from app.notify_outbox q
          where q.studio_id = v_studio and q.data::text ~* v_rules.probe) x
    where o.id = x.id and o.data is distinct from x.data;
    -- Notices and sends: linked through their outbox row or project; one whose outbox row is
    -- already purged and that names no project may be about anybody.
    update app.notifications n
    set title = x.title, body = x.body
    from (select q.id,
                 app.privacy_clip(app.privacy_scrub_text(q.title, v_rules, l.linked), 500) as title,
                 app.privacy_clip(app.privacy_scrub_text(q.body, v_rules, l.linked), 4000) as body
          from app.notifications q
          cross join lateral (select
              coalesce(q.project_id = any(v_projects), false)
              or coalesce(q.outbox_id = any(v_linked), false)
              or (q.project_id is null and q.outbox_id is null) as linked) l
          where q.studio_id = v_studio
            and (q.title ~* v_rules.probe or q.body ~* v_rules.probe)) x
    where n.id = x.id and (n.title, n.body) is distinct from (x.title, x.body);
    update app.notify_sends s
    set payload = x.payload, batch_items = x.batch_items
    from (select q.id,
                 app.privacy_scrub_text_json(q.payload, v_rules, l.linked) as payload,
                 app.privacy_scrub_text_json(q.batch_items, v_rules, l.linked) as batch_items
          from app.notify_sends q
          cross join lateral (select
              coalesce(q.project_id = any(v_projects), false)
              or coalesce(q.outbox_id = any(v_linked), false)
              or (q.project_id is null and q.outbox_id is null) as linked) l
          where q.studio_id = v_studio
            and (q.payload::text ~* v_rules.probe or q.batch_items::text ~* v_rules.probe)) x
    where s.id = x.id
      and (s.payload, s.batch_items) is distinct from (x.payload, x.batch_items);
end
$$;
