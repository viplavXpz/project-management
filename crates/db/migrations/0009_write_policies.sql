-- Final-review hardening of Plan 2 (finding I1): row-level security now separates reading from
-- writing on the tables clients may read, and a few tables clients never needed to read in
-- full are narrowed.
--
-- * Reads stay as they were on the client-visible planning tables (the client's per-audience
--   queries decide which columns leave the database).
-- * Writes are for studio users. The only client writes are the two decisions that belong to
--   the client (confirming a plan, deciding a date change); those code paths declare a
--   transaction-local "change window" (app.allow_agreed_change), and the update policies of
--   the rows they touch accept a client only while the window is open. A direct SQL write by a
--   client context outside those paths therefore changes nothing.
-- * client_companies and studio_memberships are no longer readable in full by clients: a client
--   sees only their own company and their own membership row.
-- * The agreed-date trigger now also covers INSERT.

create function app.change_window_open() returns boolean
language sql stable
as $$
    select coalesce(current_setting('app.allow_agreed_change', true), '') = 'on'
$$;

-- The companies the context user belongs to (as a client user).
create function app.my_company_ids() returns setof uuid
language sql stable security definer
set search_path = app, pg_temp
as $$
    select cu.client_company_id
    from app.client_users cu
    where cu.user_id = app.current_user_id()
$$;

revoke all on function app.change_window_open() from public;
revoke all on function app.my_company_ids() from public;
grant execute on function app.change_window_open() to xp_app;
grant execute on function app.my_company_ids() to xp_app;

-- Agreed dates cannot be inserted outside the window either.
create function app.guard_agreed_insert() returns trigger
language plpgsql
as $$
begin
    if new.agreed_date is not null and not app.change_window_open() then
        raise exception 'agreed_date_locked' using errcode = 'P0001';
    end if;
    return new;
end
$$;
create trigger milestones_agreed_insert_guard before insert on app.milestones
    for each row execute function app.guard_agreed_insert();
revoke all on function app.guard_agreed_insert() from public;
grant execute on function app.guard_agreed_insert() to xp_app;

------------------------------------------------------------------------------------------
-- projects
------------------------------------------------------------------------------------------
-- (the insert policy app_insert from 0006 stays: studio users who reach every project)
drop policy app_visible on app.projects;
create policy app_select on app.projects as permissive for select to xp_app
    using (id in (select app.visible_project_ids()));
create policy app_update on app.projects as permissive for update to xp_app
    using (
        id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.change_window_open()))
    )
    with check (
        id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.change_window_open()))
    );

------------------------------------------------------------------------------------------
-- milestones, plan snapshots, date-change requests, studio notes
------------------------------------------------------------------------------------------
drop policy app_visible on app.milestones;
create policy app_select on app.milestones as permissive for select to xp_app
    using (project_id in (select app.visible_project_ids()));
create policy app_insert on app.milestones as permissive for insert to xp_app
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
create policy app_update on app.milestones as permissive for update to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.change_window_open()))
    )
    with check (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.change_window_open()))
    );
create policy app_delete on app.milestones as permissive for delete to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));

drop policy app_visible on app.plan_snapshots;
create policy app_select on app.plan_snapshots as permissive for select to xp_app
    using (project_id in (select app.visible_project_ids()));
create policy app_insert on app.plan_snapshots as permissive for insert to xp_app
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
create policy app_update on app.plan_snapshots as permissive for update to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.change_window_open()))
    )
    with check (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.change_window_open()))
    );

drop policy app_visible on app.date_change_requests;
create policy app_select on app.date_change_requests as permissive for select to xp_app
    using (project_id in (select app.visible_project_ids()));
create policy app_insert on app.date_change_requests as permissive for insert to xp_app
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
create policy app_update on app.date_change_requests as permissive for update to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.change_window_open()))
    )
    with check (
        project_id in (select app.visible_project_ids())
        and ((select app.current_side()) = 'studio' or (select app.change_window_open()))
    );

drop policy app_visible on app.studio_notes;
create policy app_select on app.studio_notes as permissive for select to xp_app
    using (project_id in (select app.visible_project_ids()));
create policy app_insert on app.studio_notes as permissive for insert to xp_app
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));

------------------------------------------------------------------------------------------
-- client_companies, studio_memberships
------------------------------------------------------------------------------------------
drop policy app_studio on app.client_companies;
create policy app_select on app.client_companies as permissive for select to xp_app
    using (
        studio_id = (select app.current_studio_id())
        and ((select app.current_side()) = 'studio' or id in (select app.my_company_ids()))
    );
create policy app_insert on app.client_companies as permissive for insert to xp_app
    with check (studio_id = (select app.current_studio_id()) and (select app.current_side()) = 'studio');

drop policy app_studio on app.studio_memberships;
create policy app_select on app.studio_memberships as permissive for select to xp_app
    using (
        studio_id = (select app.current_studio_id())
        and ((select app.current_side()) = 'studio' or user_id = (select app.current_user_id()))
    );
create policy app_insert on app.studio_memberships as permissive for insert to xp_app
    with check (studio_id = (select app.current_studio_id()) and (select app.current_side()) = 'studio');
create policy app_update on app.studio_memberships as permissive for update to xp_app
    using (studio_id = (select app.current_studio_id()) and (select app.current_side()) = 'studio')
    with check (studio_id = (select app.current_studio_id()) and (select app.current_side()) = 'studio');
