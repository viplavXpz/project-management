-- E2E fix round FX5 (media): MEDIA-5, MEDIA-7, MEDIA-20 and the media parts of RACE-4.
--
-- 1. MEDIA-7: a begun upload that is cancelled, rejected or expires leaves the neutral slot it
--    created ("Master 1") empty, so the next first master was "Master 3". The session now
--    remembers the slot its begin created (`created_slot_id`), and app.upload_release_slot
--    soft-deletes it again when no version item holds it. Callable by the request side (abort)
--    and by the worker (the expiry job); both only act on a session's own slot.
-- 2. MEDIA-20: deleting a file cancels its queued and running processing jobs
--    (app.soft_delete_file), so a deleted video no longer waits in the queue or keeps the
--    video worker busy; a running job loses its lease at the next heartbeat.
-- 3. MEDIA-5 (0030's enqueue, kinds kept): a new processing run of a file supersedes the dead or failed runs before it
--    (app.job_enqueue): after an outage a dead job no longer lingers in the Admin list once the
--    file was processed again.

------------------------------------------------------------------------------------------
-- 1. Slots of cancelled uploads
------------------------------------------------------------------------------------------

alter table app.upload_sessions add column created_slot_id uuid null;

create function app.upload_set_created_slot(p_session uuid, p_slot uuid) returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
begin
    if app.current_user_id() is null then
        raise exception 'upload_set_created_slot needs a signed-in user' using errcode = '42501';
    end if;
    update app.upload_sessions s
    set created_slot_id = p_slot
    where s.id = p_session
      and s.created_by = app.current_user_id()
      and s.studio_id = app.current_studio_id()
      and s.created_slot_id is null
      and s.status = 'active'
      -- XSEC-10: only an empty slot the same person made on the same project.
      and exists (select 1 from app.slots sl
                  where sl.id = p_slot and sl.project_id = s.project_id
                    and sl.studio_id = s.studio_id and sl.created_by = s.created_by
                    and sl.deleted_at is null
                    and not exists (select 1 from app.version_items vi where vi.slot_id = sl.id));
end
$$;

create function app.upload_release_slot(p_session uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_slot uuid;
    v_by uuid;
begin
    select s.created_slot_id, s.created_by into v_slot, v_by
    from app.upload_sessions s
    where s.id = p_session
      -- XSEC-10: only once the upload ended without a file; for its own person or whoever may
      -- upload there, or the worker's expiry job (no user context).
      and s.status in ('aborted', 'expired')
      and case when app.current_user_id() is null
               then session_user in ('xp_worker', 'xp_migrator')
                    or coalesce(current_setting('role', true), '') = 'xp_worker'
               else s.studio_id = app.current_studio_id()
                    and (s.created_by = app.current_user_id()
                         or app.current_user_has_project_cap(s.project_id, 'version.upload')
                         or app.current_user_has_project_cap(s.project_id, 'final.upload'))
          end;
    if v_slot is null then
        return false;
    end if;
    update app.slots sl
    set deleted_at = p_at, deleted_by = v_by
    where sl.id = v_slot
      and sl.deleted_at is null
      and not exists (select 1 from app.version_items vi where vi.slot_id = sl.id);
    return found;
end
$$;

revoke all on function app.upload_set_created_slot(uuid, uuid) from public;
revoke all on function app.upload_release_slot(uuid, timestamptz) from public;
grant execute on function app.upload_set_created_slot(uuid, uuid) to xp_app;
grant execute on function app.upload_release_slot(uuid, timestamptz) to xp_app, xp_worker;

------------------------------------------------------------------------------------------
-- 2. Deleting a file cancels its jobs
------------------------------------------------------------------------------------------

create or replace function app.soft_delete_file(p_file uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
    v_side text := app.current_side();
    v_done boolean;
begin
    if v_user is null or v_side is null then
        return false;
    end if;
    update app.files f
    set deleted_at = p_at, deleted_by = v_user
    where f.id = p_file
      and f.studio_id = app.current_studio_id()
      and f.project_id in (select app.visible_project_ids())
      and f.deleted_at is null
      -- The capability check is 0032's (SEC-11): this later definition must keep it.
      and ((v_side = 'studio'
            and (f.uploaded_by = v_user
                 or app.current_user_has_project_cap(f.project_id, 'version.upload')
                 or app.current_user_has_project_cap(f.project_id, 'final.upload')
                 or app.current_user_has_project_cap(f.project_id, 'brief.upload')
                 or app.current_user_has_project_cap(f.project_id, 'project.edit')))
           or (v_side = 'client' and f.purpose = 'brief' and f.uploaded_by = v_user))
      and not exists (
          select 1
          from app.version_items vi
          join app.versions v on v.id = vi.version_id
          where vi.file_id = f.id and v.deleted_at is null
      );
    v_done := found;
    if v_done then
        -- MEDIA-20: the file is gone, so its processing is pointless. A running job finds its
        -- lease gone at the next heartbeat and stops its tools.
        update app.jobs j
        set status = 'cancelled', lease_token = null, lease_owner = null,
            lease_expires_at = null, finished_at = p_at, updated_at = p_at,
            last_error = 'file_deleted'
        where j.studio_id = app.current_studio_id()
          and j.payload ->> 'file_id' = p_file::text
          and j.kind in ('process_video', 'process_image', 'process_model', 'process_final',
                         'process_brief', 'render_model_poster')
          and j.status in ('queued', 'running');
    end if;
    return v_done;
end
$$;

------------------------------------------------------------------------------------------
-- 3. A newer run supersedes dead and failed ones
------------------------------------------------------------------------------------------

create or replace function app.job_enqueue(
    p_id uuid, p_studio uuid, p_kind text, p_payload jsonb, p_key text, p_priority smallint,
    p_run_after timestamptz, p_max_attempts integer, p_now timestamptz
) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
    v_inserted boolean := false;
begin
    if p_studio is null
       or p_studio is distinct from app.current_studio_id()
       or p_kind not in ('process_video', 'process_image', 'process_model', 'process_final',
                         'process_brief', 'comment_snapshot', 'decision_export_pdf') then
        raise exception 'job_enqueue refused' using errcode = '42501';
    end if;
    insert into app.jobs
        (id, studio_id, kind, payload, idempotency_key, priority, status, run_after,
         attempts, max_attempts, created_at, updated_at)
    values
        (p_id, p_studio, p_kind, p_payload, p_key, p_priority, 'queued', p_run_after,
         0, p_max_attempts, p_now, p_now)
    on conflict (studio_id, idempotency_key) do nothing
    returning id into v_id;
    if v_id is null then
        select j.id into v_id
        from app.jobs j
        where j.studio_id = p_studio and j.idempotency_key = p_key;
    else
        v_inserted := true;
    end if;
    if v_inserted and p_kind like 'process%' and p_payload ? 'file_id' then
        -- MEDIA-5: the earlier runs of this file that stopped (dead or failed) are history now.
        update app.jobs j
        set status = 'cancelled', finished_at = coalesce(j.finished_at, p_now), updated_at = p_now
        where j.studio_id = p_studio
          and j.id <> v_id
          and j.payload ->> 'file_id' = p_payload ->> 'file_id'
          and j.kind = p_kind
          and j.status in ('dead', 'failed');
    end if;
    return v_id;
end
$$;
