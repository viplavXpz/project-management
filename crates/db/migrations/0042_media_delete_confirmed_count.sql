-- RETEST NEW-4: the bulk media delete counts exactly what the Admin confirmed. The status shown
-- before the delete (privacy.rs media_status) leaves rejected uploads out, so the delete leaves
-- them alone too: they are already refused files whose objects are queued for collection, and
-- the reported count, the bytes and the stored batch now equal the confirmed numbers.
-- Redefinition of 0040's app.media_delete_project (the latest definition); only the `status`
-- filter of the update is new. Grants are kept by `create or replace`.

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
          and f.status <> 'rejected'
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
