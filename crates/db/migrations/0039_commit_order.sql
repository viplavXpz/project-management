-- FIN-A, RACE-1: what people did to one project reads in the order it was committed.
--
-- A request reads the clock before it waits for the project lock, so a write queued behind
-- another would carry an earlier time than the one it waited for. Every project write now takes
-- its time from `app.project_clock` once it holds the lock (`db::history::after_lock`); the
-- audit trigger does the same for entries whose time was read outside (the API's own entries).
-- `audit_events.id` and `project_history.seq` (0033) are given out under the lock, so they break
-- a tie in commit order.

-- `p_now`, but never earlier than the project's latest history or audit entry. Definer: a client
-- cannot read the audit log, and gets nothing from it but this time. Another studio's project
-- answers `p_now`.
create function app.project_clock(p_project uuid, p_now timestamptz) returns timestamptz
language sql volatile security definer
set search_path = app, pg_temp
as $$
    select greatest(
        p_now,
        (select max(h.at) from app.project_history h
         where h.project_id = p.id),
        (select max(a.at) from app.audit_events a
         where a.studio_id = p.studio_id and a.project_id = p.id))
    from (select 1) one
    left join app.projects p on p.id = p_project and p.studio_id = app.current_studio_id()
$$;
revoke all on function app.project_clock(uuid, timestamptz) from public;
grant execute on function app.project_clock(uuid, timestamptz) to xp_app;

-- After `audit_events_project` (triggers fire by name), which fills `project_id`. Only people's
-- own writes: migrations, restores and fixtures (no user context) keep their times.
create function app.audit_commit_order() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    if new.project_id is not null and app.current_user_id() is not null then
        new.at := app.project_clock(new.project_id, new.at);
    end if;
    return new;
end
$$;
revoke all on function app.audit_commit_order() from public;
grant execute on function app.audit_commit_order() to xp_app;
create trigger audit_events_time before insert on app.audit_events
    for each row execute function app.audit_commit_order();
