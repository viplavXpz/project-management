-- The studio fixes of the 23 Dec 2026 audit (owner decisions D1, D2, D12, D14). Expand-only: one
-- function is redefined, functions and policies are added, one nullable column. The release before
-- this one keeps working on it.
--
--  1. D2: someone on a project only as a guest (to QC one draft, or for a comment passed on to
--     them) holds no more there than a freelancer would: `app.guest_caps()`. They still share a draft
--     they made themselves (`app.artist_may_share`, unchanged).
--  2. D1: `version.share` is the Lead's. On a project a role reaches only by being on it, it counts
--     where the person created the project or is its contact. Roles that reach every project (Admin,
--     Lead Artist) are not narrowed. So "the Lead shares", "QC required" (only the Lead shares without
--     it), take back, finals and the two settings follow the project, and artists keep full control
--     of the projects they created (9 Dec 2026).
--     Both in `app.current_user_has_project_cap`; the API decides the same in
--     `db::principal_loader::project_grant`.
--  3. D14: client contacts and company details. A studio person without `people.view_client_contacts`
--     reads client people only of the projects they see (their names stay on what they wrote); one
--     without the companies right (`project.create`, or sales) reads only the companies of the
--     projects they see.
--  4. D12: `notifications.batch_items`, so the comments a client adds to an open round within 15
--     minutes are one notice per person.
--
-- Redefined from its latest definition (0032): `app.current_user_has_project_cap`.

------------------------------------------------------------------------------------------
-- 1. Guests
------------------------------------------------------------------------------------------

-- The capabilities a guest membership may use: the freelancer's list (`db::roles::FREELANCER_CAPS`;
-- a test keeps the two the same).
create function app.guest_caps() returns text[]
language sql immutable
set search_path = app, pg_temp
as $$
    select array['project.view', 'milestone.view_internal_work', 'version.view_internal',
                 'version.view_shared', 'version.upload', 'comment.create', 'comment.resolve_own',
                 'files.view_internal', 'brief.upload', 'final.download', 'final.upload',
                 'people.view_artist_names', 'work.status_own']::text[]
$$;
revoke all on function app.guest_caps() from public;
grant execute on function app.guest_caps() to xp_app;

------------------------------------------------------------------------------------------
-- 2. The project capability, with guests and the Lead's share
------------------------------------------------------------------------------------------

create or replace function app.current_user_has_project_cap(p_project uuid, p_cap text) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case app.current_side()
        when 'studio' then
            app.current_user_has_studio_cap(p_cap)
            and exists (select 1 from app.projects p
                        where p.id = p_project and p.studio_id = app.current_studio_id())
            and exists (
                select 1
                from app.studio_memberships m
                join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id
                where m.user_id = app.current_user_id()
                  and (r.project_scope = 'all'
                       or exists (select 1 from app.project_members pm
                                  join app.projects p on p.id = pm.project_id
                                  where pm.project_id = p_project
                                    and pm.user_id = m.user_id
                                    and pm.status = 'active'
                                    -- D2: a guest holds a freelancer's rights here.
                                    and (not pm.guest or p_cap = any (app.guest_caps()))
                                    -- D1: the Lead's share: the project's creator or contact.
                                    and (p_cap <> 'version.share'
                                         or (not pm.guest
                                             and (p.created_by = pm.user_id
                                                  or p.contact_user_id = pm.user_id))))))
        when 'client' then exists (
            select 1
            from app.users u
            join app.project_members pm on pm.user_id = u.id and pm.studio_id = u.studio_id
            join app.roles r on r.id = pm.role_id and r.studio_id = pm.studio_id
            join app.role_capabilities rc on rc.role_id = r.id and rc.cap_key = p_cap
            where u.id = app.current_user_id()
              and u.status = 'active'
              and u.side = 'client'
              and r.side = 'client'
              and pm.project_id = p_project
              and pm.status = 'active')
        else false
    end
$$;
revoke all on function app.current_user_has_project_cap(uuid, text) from public;
grant execute on function app.current_user_has_project_cap(uuid, text) to xp_app;

------------------------------------------------------------------------------------------
-- 3. Client contacts and company details
------------------------------------------------------------------------------------------

-- Whether the caller reads every client person's contact details: `people.view_client_contacts`,
-- whoever manages people (`users.manage`), or sales (whose leads become client contacts).
create function app.current_user_sees_client_contacts() returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.current_user_has_studio_cap('people.view_client_contacts')
        or app.current_user_has_studio_cap('users.manage')
        or app.sales_has_cap('sales.use')
        or app.sales_has_cap('sales.see_all')
$$;

-- Whether the caller reads every company: whoever makes projects, or sales (as the Companies list,
-- `routes::companies::lists_companies`).
create function app.current_user_lists_companies() returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select app.current_user_has_studio_cap('project.create')
        or app.sales_has_cap('sales.use')
        or app.sales_has_cap('sales.see_all')
$$;

-- The client people of the projects the caller sees, members now or before.
create function app.visible_project_client_ids() returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select pm.user_id from app.project_members pm
    where pm.role_id is not null and pm.project_id in (select app.visible_project_ids())
$$;

-- The companies of the projects the caller sees.
create function app.visible_project_company_ids() returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select p.client_company_id from app.projects p
    where p.id in (select app.visible_project_ids())
$$;

revoke all on function app.current_user_sees_client_contacts() from public;
revoke all on function app.current_user_lists_companies() from public;
revoke all on function app.visible_project_client_ids() from public;
revoke all on function app.visible_project_company_ids() from public;
grant execute on function app.current_user_sees_client_contacts() to xp_app;
grant execute on function app.current_user_lists_companies() to xp_app;
grant execute on function app.visible_project_client_ids() to xp_app;
grant execute on function app.visible_project_company_ids() to xp_app;

-- The owner passes first: the definer functions (app.current_side and the rest) read app.users
-- as xp_migrator, which these xp_app policies reach too.
create policy app_client_contacts on app.users as restrictive for select to xp_app
    using (current_user = 'xp_migrator'
           or side = 'studio'
           or (select app.current_side()) is distinct from 'studio'
           or (select app.current_user_sees_client_contacts())
           or id in (select app.visible_project_client_ids()));

create policy app_companies_right on app.companies as restrictive for select to xp_app
    using (current_user = 'xp_migrator'
           or (select app.current_side()) is distinct from 'studio'
           or (select app.current_user_lists_companies())
           or id in (select app.visible_project_company_ids()));

------------------------------------------------------------------------------------------
-- 4. One notice for the comments added to a round within 15 minutes
------------------------------------------------------------------------------------------

-- The items of a grouped notice (`{key, kind, id, item}`, as `notify_sends.batch_items`).
alter table app.notifications add column batch_items jsonb null
    check (batch_items is null or jsonb_typeof(batch_items) = 'array');
