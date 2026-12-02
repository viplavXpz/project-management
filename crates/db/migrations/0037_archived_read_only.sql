-- E2E fix FX2 (FUZZ-1): an archived project is read-only for every planning write.
--
-- The app already refused media and review writes on an archived project; planning writes (plan
-- send, invitations, tasks, milestones, assignees, delay flags, the studio note, the contact,
-- people, project edits) each had to remember to. One rule instead, at the database: a write by
-- the app login (`xp_app`, the request path) to a row of an archived project fails with
-- `project_archived`, which the API answers `422 project_archived`. The worker, the notifier
-- and the migrator are not the request path and are not held back. Un-archiving is the one
-- project update that is allowed.
--
-- Taking access away is always allowed (XSEC-1, XSEC-2): a person is marked removed, an
-- invitation is revoked, and (only while a person's access is being ended, which
-- db::review_core::allow_access_removal marks) their assignments go. Exactly those changes: adding
-- someone, bringing them back, changing a role or extending an invitation stays refused.

-- Whether a project is archived, whatever the caller's row-level view.
create function app.project_is_archived(p_id uuid) returns boolean
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce((select archived_at is not null from app.projects where id = p_id), false)
$$;
revoke all on function app.project_is_archived(uuid) from public;
grant execute on function app.project_is_archived(uuid) to xp_app, xp_worker, xp_migrator;

-- Runs as the caller (so `current_user` is the role the request runs as).
create function app.refuse_when_archived() returns trigger
language plpgsql
as $$
declare
    pid uuid;
    v_old jsonb;
    v_new jsonb;
begin
    -- The request path only; and not while taking something back, which is always allowed on an
    -- archived project (withdrawing a final, withdrawing a request): those db functions set
    -- `app.archived_ok` for their own transaction.
    if current_user <> 'xp_app' or coalesce(current_setting('app.archived_ok', true), '') = 'on' then
        return coalesce(new, old);
    end if;
    if tg_table_name = 'projects' then
        if tg_op = 'UPDATE' and old.archived_at is not null and new.archived_at is not null then
            raise exception 'project_archived' using errcode = 'P0001';
        end if;
        return new;
    end if;
    -- A removal of access changes the named column and nothing else (and the touch time).
    if tg_op = 'UPDATE' then
        v_old := to_jsonb(old) - 'updated_at';
        v_new := to_jsonb(new) - 'updated_at';
        if tg_table_name = 'project_members' and v_new ->> 'status' = 'removed'
           and v_new - 'status' = v_old - 'status' then
            return new;
        end if;
        if tg_table_name = 'invitations' and v_old ->> 'revoked_at' is null
           and v_new ->> 'revoked_at' is not null
           and v_new - 'revoked_at' = v_old - 'revoked_at' then
            return new;
        end if;
    end if;
    if coalesce(current_setting('app.archived_ok', true), '') = 'remove_access' then
        if tg_table_name = 'milestone_assignees' and tg_op = 'DELETE' then
            return old;
        end if;
        if tg_table_name = 'tasks' and tg_op = 'UPDATE'
           and v_new ->> 'assignee_user_id' is null
           and v_new - 'assignee_user_id' = v_old - 'assignee_user_id' then
            return new;
        end if;
    end if;
    pid := (to_jsonb(coalesce(new, old)) ->> tg_argv[0])::uuid;
    if pid is not null and app.project_is_archived(pid) then
        raise exception 'project_archived' using errcode = 'P0001';
    end if;
    return coalesce(new, old);
end
$$;
revoke all on function app.refuse_when_archived() from public;
grant execute on function app.refuse_when_archived() to xp_app, xp_worker, xp_migrator;

create trigger projects_archived_guard before update on app.projects
    for each row execute function app.refuse_when_archived('id');
create trigger milestones_archived_guard before insert or update or delete on app.milestones
    for each row execute function app.refuse_when_archived('project_id');
create trigger tasks_archived_guard before insert or update or delete on app.tasks
    for each row execute function app.refuse_when_archived('project_id');
create trigger milestone_assignees_archived_guard before insert or update or delete on app.milestone_assignees
    for each row execute function app.refuse_when_archived('project_id');
create trigger plan_snapshots_archived_guard before insert or update or delete on app.plan_snapshots
    for each row execute function app.refuse_when_archived('project_id');
create trigger date_change_requests_archived_guard before insert or update or delete on app.date_change_requests
    for each row execute function app.refuse_when_archived('project_id');
create trigger client_delay_flags_archived_guard before insert or update or delete on app.client_delay_flags
    for each row execute function app.refuse_when_archived('project_id');
create trigger studio_notes_archived_guard before insert or update or delete on app.studio_notes
    for each row execute function app.refuse_when_archived('project_id');
create trigger project_members_archived_guard before insert or update or delete on app.project_members
    for each row execute function app.refuse_when_archived('project_id');
create trigger invitations_archived_guard before insert or update or delete on app.invitations
    for each row execute function app.refuse_when_archived('project_id');
