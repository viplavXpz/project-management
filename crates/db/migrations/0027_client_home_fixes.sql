-- Plan 6 fix round (gate C-3 + S-3). Sections:
--   1. Contact eligibility counts only studio-wide roles (`roles.project_scope = 'all'`): a role
--      limited to assigned projects can never be a project's contact, even holding
--      studio_note.post (C-3 ruling). `contact_eligible()` (the picker, `set()`) and
--      `db::contact::candidates` follow through `contact_eligible_raw`.
--   2. `app.project_contact()` also requires that the contact still reaches the project: a
--      studio-wide role, or an active assignment (S-3). With (1) the first always holds for an
--      eligible contact; the reach check stays explicit so a later change to (1) cannot reopen it.
--
-- 0026 is not edited: both functions are replaced here with the same signatures and grants.

------------------------------------------------------------------------------------------
-- 1. Studio-wide roles only
------------------------------------------------------------------------------------------
create or replace function app.contact_eligible_raw(p_user uuid, p_studio uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1
        from app.users u
        join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id
        join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
        join app.role_capabilities rc on rc.role_id = m.role_id and rc.studio_id = m.studio_id
        where u.id = p_user
          and u.studio_id = p_studio
          and u.side = 'studio'
          and u.status = 'active'
          and not m.is_freelancer
          and r.project_scope = 'all'
          and rc.cap_key = 'studio_note.post'
    )
$$;
revoke all on function app.contact_eligible_raw(uuid, uuid) from public;

------------------------------------------------------------------------------------------
-- 2. The contact must still reach the project
------------------------------------------------------------------------------------------
-- Internal: whether studio user `p_user` reaches `p_project` (a studio-wide role, or an active
-- assignment to it). Only the definer functions call it.
create function app.contact_reaches_raw(p_user uuid, p_project uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (
        select 1
        from app.projects p
        join app.studio_memberships m on m.user_id = p_user and m.studio_id = p.studio_id
        join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
        where p.id = p_project
          and (r.project_scope = 'all'
               or exists (select 1 from app.project_members pm
                          where pm.project_id = p.id and pm.user_id = p_user
                            and pm.status = 'active'))
    )
$$;
revoke all on function app.contact_reaches_raw(uuid, uuid) from public;

create or replace function app.project_contact(p_project uuid) returns table (display_name text, email text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select u.display_name, u.email::text
    from app.projects p
    join app.users u on u.id = p.contact_user_id and u.studio_id = p.studio_id
    where p.id = p_project
      and p.id in (select app.visible_project_ids())
      and app.contact_eligible_raw(u.id, p.studio_id)
      and app.contact_reaches_raw(u.id, p.id)
$$;
revoke all on function app.project_contact(uuid) from public;
grant execute on function app.project_contact(uuid) to xp_app;
