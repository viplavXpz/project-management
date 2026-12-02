-- UX redesign, integration: a draft is not offered or accepted for sharing while a file is still
-- on its way to it, whichever browser sends it (critique M2). Until now an upload session did not
-- know its version: only the browser did, and it added the file after the upload finished.
--
-- 1. upload_sessions.version_id / slot_id: what the upload is for (review and final files; null
--    for briefs and for sessions from before this migration). Written once, by begin.
-- 2. app.unfinished_uploads: the uploads still running for these versions. Sessions are visible
--    to their creator only, so this narrow definer function answers for studio people who see
--    the project (and for the notifier, whose daily summary is the studio home).
-- 3. app.version_stop_uploads: whoever may share the version may stop waiting for an upload
--    nobody finishes. It only ends the session's time; the worker's expire_uploads cleans up.
-- 4. milestones/tasks moved_from_start, moved_from_end, moved_at: where the dates of given-out work
--    were before they moved, so My work says "Moved from 8-11 Dec" on every device. A trigger
--    writes them, so every way of moving dates counts.
-- No function is redefined.

alter table app.upload_sessions
    add column version_id uuid null,
    -- No foreign key, like created_slot_id: the attach checks it again.
    add column slot_id uuid null,
    add constraint upload_sessions_version_fkey
        foreign key (version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete restrict,
    add constraint upload_sessions_slot_check check (slot_id is null or version_id is not null);
create index upload_sessions_version_idx on app.upload_sessions (version_id)
    where version_id is not null;
grant insert (version_id, slot_id) on app.upload_sessions to xp_app;

create function app.unfinished_uploads(p_versions uuid[], p_at timestamptz)
returns table (version_id uuid, user_id uuid, started_at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select s.version_id, s.created_by, s.created_at
    from app.upload_sessions s
    where s.version_id = any(p_versions)
      and s.status in ('active', 'completing')
      and s.expires_at > p_at
      and (app.session_is_notifier()
           or (app.current_side() = 'studio'
               and s.studio_id = app.current_studio_id()
               and s.project_id in (select app.visible_project_ids())))
    order by s.created_at, s.id
$$;
revoke all on function app.unfinished_uploads(uuid[], timestamptz) from public;
grant execute on function app.unfinished_uploads(uuid[], timestamptz) to xp_app, xp_notifier;

-- A session that is completing is seconds from done: it is left alone.
create function app.version_stop_uploads(p_version uuid, p_at timestamptz) returns setof uuid
language sql volatile security definer
set search_path = app, pg_temp
as $$
    update app.upload_sessions s
    set expires_at = p_at
    where s.version_id = p_version
      and s.status = 'active'
      and s.expires_at > p_at
      and app.current_side() = 'studio'
      and s.studio_id = app.current_studio_id()
      and s.project_id in (select app.visible_project_ids())
      and app.current_user_has_project_cap(s.project_id, 'version.share')
    returning s.id
$$;
revoke all on function app.version_stop_uploads(uuid, timestamptz) from public;
grant execute on function app.version_stop_uploads(uuid, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- Dates that moved (My work)
------------------------------------------------------------------------------------------

alter table app.milestones
    add column moved_from_start date null,
    add column moved_from_end   date null,
    add column moved_at         timestamptz null;
alter table app.tasks
    add column moved_from_start date null,
    add column moved_from_end   date null,
    add column moved_at         timestamptz null;

-- Several moves within three days count as one, from the first dates; back to them is no move.
-- Placeholder dates promised nothing, and work nobody had yet moved for nobody. Security definer:
-- a client who says yes to a new date moves it too, and may not read who works on it.
create function app.note_moved_dates() returns trigger
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_given boolean;
begin
    if (new.planned_start, new.planned_end) is not distinct from (old.planned_start, old.planned_end) then
        return new;
    end if;
    if tg_table_name = 'tasks' then
        v_given := old.assignee_user_id is not null;
    else
        v_given := not old.dates_placeholder
            and exists (select 1 from app.milestone_assignees a where a.milestone_id = old.id);
    end if;
    if not v_given then
        return new;
    end if;
    if old.moved_at is null or old.moved_at < now() - interval '3 days' then
        new.moved_from_start := old.planned_start;
        new.moved_from_end := old.planned_end;
    end if;
    new.moved_at := now();
    if (new.moved_from_start, new.moved_from_end) is not distinct from (new.planned_start, new.planned_end) then
        new.moved_from_start := null;
        new.moved_from_end := null;
        new.moved_at := null;
    end if;
    return new;
end
$$;
revoke all on function app.note_moved_dates() from public;
create trigger milestones_note_moved before update of planned_start, planned_end on app.milestones
    for each row execute function app.note_moved_dates();
create trigger tasks_note_moved before update of planned_start, planned_end on app.tasks
    for each row execute function app.note_moved_dates();
