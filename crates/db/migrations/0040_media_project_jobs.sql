-- FIN-B (MEDIA-20, the archived project's bulk delete): deleting a project's media ends the
-- processing jobs of those files, and restoring the batch queues a fresh run for every restored
-- file that was still waiting for processing, so none is left "processing" with nothing behind it.
-- (0035 did the same for a single file in soft_delete_file.)

create or replace function app.media_delete_project(p_project uuid, p_at timestamptz)
returns table (outcome text, files integer, bytes bigint)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
#variable_conflict use_column
declare
    v_studio uuid := app.current_studio_id();
    v_by uuid := app.current_user_id();
    v_archived boolean;
    v_ids uuid[];
    v_bytes bigint;
begin
    if v_studio is null or not app.current_user_has_studio_cap('settings.manage') then
        raise exception 'media deletion needs settings.manage' using errcode = '42501';
    end if;
    select p.archived_at is not null into v_archived
    from app.projects p
    where p.id = p_project and p.studio_id = v_studio
      and p.id in (select app.visible_project_ids())
    for no key update;
    if not found then
        raise exception 'no such project' using errcode = '42501';
    end if;
    if not v_archived then
        return query select 'project_not_archived'::text, 0, 0::bigint;
        return;
    end if;
    with gone as (
        update app.files f set deleted_at = p_at, deleted_by = v_by
        where f.project_id = p_project and f.studio_id = v_studio and f.deleted_at is null
        returning f.id, f.size_bytes
    )
    select coalesce(array_agg(id order by id), '{}'), coalesce(sum(size_bytes), 0)::bigint
    into v_ids, v_bytes from gone;
    if cardinality(v_ids) > 0 then
        insert into app.media_batch (studio_id, project_id, file_ids, bytes, deleted_at, deleted_by)
        values (v_studio, p_project, v_ids, v_bytes, p_at, v_by);
        -- A running job finds its lease gone at the next heartbeat and stops its tools.
        update app.jobs j
        set status = 'cancelled', lease_token = null, lease_owner = null,
            lease_expires_at = null, finished_at = p_at, updated_at = p_at,
            last_error = 'file_deleted'
        where j.studio_id = v_studio
          and j.payload ->> 'file_id' = any (select x::text from unnest(v_ids) x)
          and j.kind in ('process_video', 'process_image', 'process_model', 'process_final',
                         'process_brief', 'render_model_poster')
          and j.status in ('queued', 'running');
    end if;
    return query select 'ok'::text, cardinality(v_ids), v_bytes;
end
$$;

create or replace function app.media_restore_project(p_project uuid, p_at timestamptz)
returns table (outcome text, files integer)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
#variable_conflict use_column
declare
    v_studio uuid := app.current_studio_id();
    v_by uuid := app.current_user_id();
    v_batch app.media_batch;
    v_n integer;
begin
    if v_studio is null or not app.current_user_has_studio_cap('settings.manage') then
        raise exception 'media restore needs settings.manage' using errcode = '42501';
    end if;
    perform 1 from app.projects p
    where p.id = p_project and p.studio_id = v_studio
      and p.id in (select app.visible_project_ids())
    for no key update;
    if not found then
        raise exception 'no such project' using errcode = '42501';
    end if;
    select * into v_batch from app.media_batch b
    where b.project_id = p_project and b.restored_at is null
    order by b.deleted_at desc, b.id desc
    limit 1;
    if not found then
        return query select 'nothing_to_restore'::text, 0;
        return;
    end if;
    -- Lock the batch's files first (gate C-8): a purge in flight holds them (`for update skip
    -- locked`) until it has flagged them, so the check below sees its flag; once locked here,
    -- the purge skips them.
    perform 1 from app.files f where f.id = any(v_batch.file_ids) order by f.id for update;
    if exists (select 1 from app.files f
               where f.id = any(v_batch.file_ids) and 'objects_purged' = any(f.flags)) then
        return query select 'too_late_to_restore'::text, 0;
        return;
    end if;
    update app.files f set deleted_at = null, deleted_by = null
    where f.id = any(v_batch.file_ids) and f.deleted_at = v_batch.deleted_at;
    get diagnostics v_n = row_count;
    -- Files that were still waiting for (or in) processing when the delete ended their jobs get
    -- a fresh run; the next run number follows the runs so far.
    insert into app.jobs (studio_id, kind, payload, idempotency_key, priority, status, run_after,
                          attempts, max_attempts, created_at, updated_at)
    select v_studio,
           case when f.purpose = 'final' then 'process_final'
                when f.purpose = 'brief' then 'process_brief'
                when f.media_kind = 'video' then 'process_video'
                when f.media_kind = 'image' then 'process_image'
                else 'process_model' end,
           jsonb_build_object('file_id', f.id),
           'process:' || f.id::text || ':' || (
               coalesce((select max(split_part(j.idempotency_key, ':', 3)::bigint)
                         from app.jobs j
                         where j.studio_id = v_studio
                           and j.idempotency_key like 'process:' || f.id::text || ':%'), 1) + 1)::text,
           case when f.purpose = 'review' and f.media_kind = 'video' then
                    (case when f.size_bytes <= 200000000 then 90
                          when f.size_bytes <= 1000000000 then 100
                          when f.size_bytes <= 4294967296 then 110 else 120 end)
                else 100 end,
           'queued', p_at, 0,
           case when f.purpose in ('final', 'brief') then 5
                when f.media_kind = 'image' then 4 else 3 end,
           p_at, p_at
    from app.files f
    where f.id = any(v_batch.file_ids) and f.deleted_at is null
      and f.status in ('uploaded', 'processing')
      and not (f.purpose = 'review' and f.media_kind = 'document')
      and exists (select 1 from app.jobs j
                  where j.studio_id = v_studio
                    and j.payload ->> 'file_id' = f.id::text
                    and j.status = 'cancelled' and j.last_error = 'file_deleted')
      and not exists (select 1 from app.jobs j
                      where j.studio_id = v_studio
                        and j.payload ->> 'file_id' = f.id::text
                        and j.status in ('queued', 'running'));
    update app.media_batch b set restored_at = p_at, restored_by = v_by where b.id = v_batch.id;
    return query select 'ok'::text, v_n;
end
$$;
