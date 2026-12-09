-- Artists run their own projects (owner decision, 9 Dec 2026): a staff artist creates a project,
-- plans it, deals with the client, shares and delivers, on the projects they are on, with no
-- Lead's sign-off. Freelancers keep what they had.
--
--  1. The built-in Artist role of existing studios gets the rights a new studio's seed now gives
--     it (`db::roles::ARTIST_CAPS`). Its scope stays "assigned": only the projects the artist is
--     on. `project.create` and `schedule.view_all` are studio-wide (a project to start; the whole
--     schedule, read only, to see who is free).
--  2. Anyone marked as a freelancer who holds the built-in Artist role moves to the built-in
--     Freelancer role, whose list is the old Artist list (less the AI helper). The API now refuses
--     to give a freelancer a role with more than that list.
--  3. Creating a project needs `project.create` (no longer a role reaching every project), and
--     `projects.created_by` with `app.join_created_project`: whoever creates a project and only
--     reaches the projects they are on joins it, in the same transaction, so they see what they
--     made.
--
-- Numbers 0051-0062 belong to the CRM branch; main uses 0080 onwards.

------------------------------------------------------------------------------------------
-- 1. The Artist role's new rights
------------------------------------------------------------------------------------------

insert into app.role_capabilities (role_id, studio_id, cap_key)
select r.id, r.studio_id, c.cap
from app.roles r
cross join (values
    ('project.create'), ('project.edit'), ('project.archive'),
    ('milestone.edit'), ('task.edit'), ('task.assign'), ('plan.send'), ('date_change.request'),
    ('client_decision.record'), ('delay_flag.view'), ('studio_note.post'),
    ('schedule.view_all'),
    ('version.share'), ('comment.assign'), ('comment.resolve_any'),
    ('round.mark_not_counted'), ('extra_round.decide'), ('watermark.manage'),
    ('people.view_client_contacts'), ('client.invite'),
    ('history.export')
) as c (cap)
where r.is_builtin and r.builtin_key = 'artist'
on conflict (role_id, cap_key) do nothing;

------------------------------------------------------------------------------------------
-- 2. Freelancers keep the old list
------------------------------------------------------------------------------------------

update app.studio_memberships m
set role_id = f.id
from app.roles a, app.roles f
where m.role_id = a.id
  and m.is_freelancer
  and a.is_builtin and a.builtin_key = 'artist'
  and f.is_builtin and f.builtin_key = 'freelancer'
  and f.studio_id = a.studio_id
  and m.studio_id = a.studio_id;

------------------------------------------------------------------------------------------
-- 3. The creator of a project
------------------------------------------------------------------------------------------

-- Who may insert a project: whoever holds `project.create` (0006 asked for a role that reaches
-- every project, so the creator could see what they made; an artist now joins it instead). The API
-- checks the same right first.
create or replace function app.can_create_projects() returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.current_user_has_studio_cap('project.create')
$$;

alter table app.projects add column created_by uuid null;
alter table app.projects alter column created_by set default app.current_user_id();

-- The caller joins the project they have just created, when their role reaches only the
-- projects they are on. True when they joined (false: not theirs, not that kind of role, or
-- already a member).
create function app.join_created_project(p_project uuid) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.project_members (project_id, user_id, studio_id, role_id, status)
    select p.id, p.created_by, p.studio_id, null, 'active'
    from app.projects p
    join app.studio_memberships m on m.user_id = p.created_by and m.studio_id = p.studio_id
    join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
    where p.id = p_project
      and p.created_by = app.current_user_id()
      and p.studio_id = app.current_studio_id()
      and r.project_scope = 'assigned'
    on conflict (project_id, user_id) do nothing;
    return found;
end
$$;
revoke all on function app.join_created_project(uuid) from public;
grant execute on function app.join_created_project(uuid) to xp_app;
