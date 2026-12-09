-- A client's feedback still goes to the artist who uploaded the work (0048), now that artists run
-- their own projects (0085, 9 Dec 2026).
--
-- 0048 gives each client comment to the uploader of its file, unless the uploader holds
-- `comment.assign`: that stood for "a Lead uploaded it, so they hand it out". Since 0085 the
-- built-in Artist holds `comment.assign` too (they hand out comments on their own projects), so
-- an artist's own uploads stopped getting their feedback. The Lead case is now a role that holds
-- `comment.assign` and reaches every project; nothing else changes.

create or replace function app.auto_assign_round(p_round uuid, p_at timestamptz) returns int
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
                                        join app.roles r on r.id = m.role_id
                                        where m.user_id = f.uploaded_by
                                          and rc.cap_key = 'comment.assign'
                                          and r.project_scope = 'all')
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
