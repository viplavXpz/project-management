-- The team runs itself, slice 2: feedback assigns itself, Pass on, guests (owner, 3 Dec 2026).
--
--  1. `comment_assignments.auto`: the portal gave it by itself (nobody assigned it). Such an
--     assignment does not close the round to late comments (D6); everything a person does still
--     does. `app.auto_assign_round` writes them in the transaction of the send, because a
--     client's transaction may not write assignments.
--
-- Redefined from their latest definitions: `app.round_touched` (0043).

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
