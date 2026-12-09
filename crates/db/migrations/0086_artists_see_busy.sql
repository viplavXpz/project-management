-- Artists see who is busy across the studio (owner decision, 9 Dec 2026): an artist reads the whole
-- schedule (`schedule.view_all`) but reaches only the projects they are on. On the projects they
-- cannot see, they get when each colleague is busy, and nothing else: no project, client,
-- milestone or task, as `app.colleagues_busy` (0048) gives the hand-over screen.
--
-- Rows are one per booking (a task with a person, or a milestone without tasks with its
-- assignees), not finished, on a project that is not archived and that the caller cannot see.
-- A role that reaches every project gets nothing here (it sees those projects in full).

create function app.studio_busy(p_from date, p_to date)
returns table (user_id uuid, from_day date, to_day date)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select b.user_id, greatest(b.planned_start, p_from), least(b.planned_end, p_to)
    from (select t.assignee_user_id as user_id, t.status, t.planned_start, t.planned_end,
                 t.project_id
          from app.tasks t
          where t.assignee_user_id is not null
          union all
          select a.user_id, m.status, m.planned_start, m.planned_end, m.project_id
          from app.milestone_assignees a join app.milestones m on m.id = a.milestone_id
          where not exists (select 1 from app.tasks t where t.milestone_id = m.id)) b
    join app.projects p on p.id = b.project_id and p.archived_at is null
    where p.studio_id = app.current_studio_id()
      and app.current_side() = 'studio'
      and app.current_user_has_studio_cap('schedule.view_all')
      and b.project_id not in (select app.visible_project_ids())
      and b.status <> 'done'
      and b.planned_start <= p_to and b.planned_end >= p_from
      and p_to - p_from <= 400
$$;
revoke all on function app.studio_busy(date, date) from public;
grant execute on function app.studio_busy(date, date) to xp_app;
