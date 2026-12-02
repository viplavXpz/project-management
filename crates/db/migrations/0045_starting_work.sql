-- UX redesign S3: starting work.
--   1. Templates can store how long each milestone takes, and when a template was last used.
--   2. A project's client company can be corrected while nothing has reached a client.
--   3. The outbox finds the earlier rows of one subject (a change undone within 30 seconds).
-- New functions only: no function of an earlier migration is redefined.

------------------------------------------------------------------------------------------
-- 1. Templates
------------------------------------------------------------------------------------------

-- Working days; null when nobody has said (the plan then gives every milestone equal time).
alter table app.template_milestones
    add column length_days int null check (length_days between 1 and 250);
alter table app.milestone_templates add column last_used_at timestamptz null;
-- The row policy (studio only, same studio) already covers updates.
grant update (last_used_at) on app.milestone_templates to xp_app;

------------------------------------------------------------------------------------------
-- 2. The client company of a project
------------------------------------------------------------------------------------------

-- Whether the company is settled: something was sent to or shared with a client, or a client
-- person was ever invited. Definer: the answer must not depend on which rows the caller may read.
-- Internal ("_raw"): called by the two functions below only.
create function app.project_company_fixed_raw(p_project uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select exists (select 1 from app.plan_snapshots where project_id = p_project)
        or exists (select 1 from app.versions where project_id = p_project
                     and (visibility = 'shared' or client_number is not null))
        or exists (select 1 from app.date_change_requests where project_id = p_project)
        or exists (select 1 from app.project_history where project_id = p_project)
        or exists (select 1 from app.studio_notes where project_id = p_project and body <> '')
        or exists (select 1 from app.invitations where project_id = p_project)
        or exists (select 1 from app.project_members where project_id = p_project and role_id is not null)
$$;
revoke all on function app.project_company_fixed_raw(uuid) from public;

-- For the request: a studio person, about a project they can see. Anyone else is told "fixed".
create function app.project_company_fixed(p_project uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select case
        when app.current_side() = 'studio' and p_project in (select app.visible_project_ids())
        then app.project_company_fixed_raw(p_project)
        else true end
$$;
revoke all on function app.project_company_fixed(uuid) from public;
grant execute on function app.project_company_fixed(uuid) to xp_app;

-- The company of a visible project, held against a change until the transaction ends (an
-- invitation made meanwhile can never end up in another company than its project).
create function app.hold_project_company(p_project uuid) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_company uuid;
begin
    if p_project not in (select app.visible_project_ids()) then
        return null;
    end if;
    select client_company_id into v_company from app.projects where id = p_project for key share;
    return v_company;
end
$$;
revoke all on function app.hold_project_company(uuid) from public;
grant execute on function app.hold_project_company(uuid) to xp_app;

-- The backstop under the API's check.
create function app.projects_company_guard() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if new.client_company_id is distinct from old.client_company_id
       and app.current_user_id() is not null
       and (app.current_side() is distinct from 'studio' or app.project_company_fixed_raw(old.id)) then
        raise exception 'company_fixed' using errcode = 'P0001';
    end if;
    return new;
end
$$;
revoke all on function app.projects_company_guard() from public;
grant execute on function app.projects_company_guard() to xp_app;
create trigger projects_company_guard before update of client_company_id on app.projects
    for each row execute function app.projects_company_guard();
grant update (client_company_id) on app.projects to xp_app;

------------------------------------------------------------------------------------------
-- 3. Undone within 30 seconds
------------------------------------------------------------------------------------------

create index notify_outbox_subject_idx on app.notify_outbox (subject_id, at) where subject_id is not null;
