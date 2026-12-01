-- Plan 8 (hardening, audit and launch). One migration; each slice appends its own section,
-- headed `-- H<n>: ...`. Nothing here references objects of Plans 6 and 7 (0026-0029).

------------------------------------------------------------------------------------------
-- H2: the audit viewer
--
-- `audit_events.project_id` is derived by a before-insert trigger from the entry itself, so no
-- `db::audit::record` call site changes: first `data.project_id` / `data.project` (when that is
-- a project of the same studio), else the target, through a fixed map of target type to table.
-- Target types that name no project (users, roles, invitations, ...) stay null: studio level.
-- A source scan (`audit_target_types_are_mapped`) keeps the two lists complete.
------------------------------------------------------------------------------------------

alter table app.audit_events add column project_id uuid null;

create function app.audit_project_of(p_studio uuid, p_type text, p_id uuid, p_data jsonb)
returns uuid
language plpgsql
stable
security definer
set search_path = app, pg_temp
as $$
declare
    cand text := coalesce(p_data ->> 'project_id', p_data ->> 'project');
    found uuid;
begin
    if cand ~* '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$' then
        select id into found from app.projects where id = cand::uuid and studio_id = p_studio;
        if found is not null then
            return found;
        end if;
    end if;
    if p_id is null then
        return null;
    end if;
    case p_type
        when 'project' then
            select id into found from app.projects where id = p_id and studio_id = p_studio;
        when 'milestone' then
            select project_id into found from app.milestones where id = p_id and studio_id = p_studio;
        when 'task' then
            select project_id into found from app.tasks where id = p_id and studio_id = p_studio;
        when 'version' then
            select project_id into found from app.versions where id = p_id and studio_id = p_studio;
        when 'file' then
            select project_id into found from app.files where id = p_id and studio_id = p_studio;
        when 'slot' then
            select project_id into found from app.slots where id = p_id and studio_id = p_studio;
        when 'date_change_request' then
            select project_id into found from app.date_change_requests where id = p_id and studio_id = p_studio;
        when 'plan_snapshot' then
            select project_id into found from app.plan_snapshots where id = p_id and studio_id = p_studio;
        when 'round' then
            select project_id into found from app.rounds where id = p_id and studio_id = p_studio;
        when 'approval' then
            select project_id into found from app.approvals where id = p_id and studio_id = p_studio;
        when 'approval_request' then
            select project_id into found from app.approval_requests where id = p_id and studio_id = p_studio;
        when 'comment' then
            select project_id into found from app.comments where id = p_id and studio_id = p_studio;
        when 'conflict_flag' then
            select project_id into found from app.conflict_flags where id = p_id and studio_id = p_studio;
        when 'delay_flag' then
            select project_id into found from app.client_delay_flags where id = p_id and studio_id = p_studio;
        when 'studio_note' then
            select project_id into found from app.studio_notes where id = p_id and studio_id = p_studio;
        when 'on_behalf_record' then
            select project_id into found from app.on_behalf_records where id = p_id and studio_id = p_studio;
        else
            found := null;
    end case;
    return found;
end;
$$;
revoke all on function app.audit_project_of(uuid, text, uuid, jsonb) from public;

create function app.audit_derive_project()
returns trigger
language plpgsql
security definer
set search_path = app, pg_temp
as $$
begin
    if new.project_id is null then
        new.project_id := app.audit_project_of(new.studio_id, new.target_type, new.target_id, new.data);
    end if;
    return new;
end;
$$;
revoke all on function app.audit_derive_project() from public;

create trigger audit_events_project
    before insert on app.audit_events
    for each row execute function app.audit_derive_project();

-- Backfill (as the owner: the log is append-only for xp_app only).
update app.audit_events
   set project_id = app.audit_project_of(studio_id, target_type, target_id, data)
 where project_id is null;

create index audit_events_project_at_idx
    on app.audit_events (studio_id, project_id, at desc, id desc) where project_id is not null;
create index audit_events_on_behalf_at_idx
    on app.audit_events (studio_id, at desc, id desc) where data ? 'on_behalf';
create index audit_events_actor_at_idx
    on app.audit_events (studio_id, actor_user_id, at desc, id desc);
create index audit_events_studio_at_id_idx
    on app.audit_events (studio_id, at desc, id desc);
