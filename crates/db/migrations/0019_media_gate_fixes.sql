-- Plan 3 gate review, request side (backend/API findings).
--
-- 1. Slots can be removed (P-1/QA3-2): a slot that no live version holds is soft-deleted
--    through app.soft_delete_slot (deleted_at/deleted_by), so the items of soft-deleted draft
--    versions keep their slot (history, D21) and the name becomes free again. Ever-shared and
--    released versions are never deleted, so "no live version" covers them too. Deleted slots
--    are invisible to xp_app, and an item can never be put into one (trigger backstop).
-- 2. Version numbers (B-7): app.next_version_number reads every version of the milestone,
--    soft-deleted ones included, so the API no longer probes numbers in a savepoint loop.
-- 3. The media project lock (S-3): app.lock_media_project locks the project row
--    `FOR NO KEY UPDATE` for any caller who can see it, so a client's brief write no longer
--    opens the agreed-change window (which admits more than the lock) just to lock the row.
-- 4. Rejected uploads (B-3): app.gc_rejected_original queues the original's key of the
--    caller's own rejected upload for collection (a complete may have succeeded in storage
--    after all). xp_app still has no privilege on app.gc_queue.
--
-- Corrections to earlier comments (S-8): 0016 says xp_worker "has no privilege on users,
-- sessions or planning tables" and 0017 that it has "no grant on users, sessions, planning
-- tables". Precisely: xp_worker has no privilege on app.users, the sign-in sessions, the audit
-- log, or any planning table except app.projects, of which it reads only (id, studio_id, name,
-- proxy_4k); it reads and updates app.upload_sessions (status, completed_at) for the upload
-- expiry job. It cannot call app.current_side() or other context functions meaningfully (it
-- has no user context), which is why app.guard_file_update tests current_user first.
--
-- Order note (B-10): 0018 was written on main before 0016/0017 landed on this branch, so a
-- database migrated from main has 0018 applied before 0016/0017; sqlx applies every version not
-- recorded yet, lower ones included, on the next run (README, "Migration order").

------------------------------------------------------------------------------------------
-- 1. Slot removal
------------------------------------------------------------------------------------------

alter table app.slots
    add column deleted_at timestamptz null,
    add column deleted_by uuid null,
    add foreign key (deleted_by, studio_id) references app.users (id, studio_id),
    add check ((deleted_at is null) = (deleted_by is null));

drop index app.slots_milestone_name_key;
create unique index slots_milestone_name_key on app.slots (milestone_id, lower(name))
    where deleted_at is null;

drop policy app_select on app.slots;
create policy app_select on app.slots as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and deleted_at is null
        and (
            (select app.current_side()) = 'studio'
            or exists (select 1 from app.version_items vi where vi.slot_id = slots.id)
        )
    );
drop policy app_update on app.slots;
create policy app_update on app.slots as permissive for update to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids())
           and deleted_at is null)
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));

-- Remove a slot unless a live version holds it. Studio side only, on projects the caller can
-- see; returns whether it deleted. The capability check, the project lock, the audit entry and
-- the `slot_in_use` error code are the caller's.
create function app.soft_delete_slot(p_slot uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
begin
    if v_user is null or app.current_side() is distinct from 'studio' then
        return false;
    end if;
    update app.slots s
    set deleted_at = p_at, deleted_by = v_user
    where s.id = p_slot
      and s.studio_id = app.current_studio_id()
      and s.project_id in (select app.visible_project_ids())
      and s.deleted_at is null
      and not exists (
          select 1
          from app.version_items vi
          join app.versions v on v.id = vi.version_id
          where vi.slot_id = s.id
            and (v.deleted_at is null or v.ever_shared or v.released_at is not null)
      );
    return found;
end
$$;
revoke all on function app.soft_delete_slot(uuid, timestamptz) from public;
grant execute on function app.soft_delete_slot(uuid, timestamptz) to xp_app;

-- The item guard of 0017, plus: never into a deleted slot.
create or replace function app.guard_version_item() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_version app.versions%rowtype;
    v_slot_milestone uuid;
    v_slot_deleted boolean;
    v_purpose text;
begin
    if tg_op in ('UPDATE', 'DELETE') then
        select * into v_version from app.versions where id = old.version_id;
        if v_version.ever_shared or v_version.released_at is not null then
            raise exception 'version_frozen' using errcode = 'P0001';
        end if;
    end if;
    if tg_op = 'DELETE' then
        return old;
    end if;
    select * into v_version from app.versions where id = new.version_id;
    if v_version.ever_shared or v_version.released_at is not null then
        raise exception 'version_frozen' using errcode = 'P0001';
    end if;
    select milestone_id, deleted_at is not null into v_slot_milestone, v_slot_deleted
    from app.slots where id = new.slot_id;
    if v_slot_milestone is distinct from v_version.milestone_id then
        raise exception 'slot_milestone_mismatch' using errcode = 'P0001';
    end if;
    if v_slot_deleted then
        raise exception 'slot_not_found' using errcode = 'P0001';
    end if;
    select purpose into v_purpose from app.files where id = new.file_id;
    if v_purpose is distinct from v_version.kind then
        raise exception 'file_purpose_mismatch' using errcode = 'P0001';
    end if;
    return new;
end
$$;

------------------------------------------------------------------------------------------
-- 2. Version numbers
------------------------------------------------------------------------------------------

-- The milestone's next studio number: max + 1 over every version, soft-deleted ones included.
-- Studio side, on a milestone of a project the caller can see; null otherwise. Call it under
-- the project lock.
create function app.next_version_number(p_milestone uuid) returns integer
language sql stable security definer
set search_path = app, pg_temp
as $$
    select coalesce(max(v.number), 0) + 1
    from app.milestones m
    left join app.versions v on v.milestone_id = m.id
    where m.id = p_milestone
      and m.studio_id = app.current_studio_id()
      and m.project_id in (select app.visible_project_ids())
      and app.current_side() = 'studio'
    group by m.id
$$;
revoke all on function app.next_version_number(uuid) from public;
grant execute on function app.next_version_number(uuid) to xp_app;

------------------------------------------------------------------------------------------
-- 3. The media project lock
------------------------------------------------------------------------------------------

-- Lock the project row `FOR NO KEY UPDATE` for a caller who can see it (either side) and
-- answer what media writes need; no row when the caller cannot see the project.
create function app.lock_media_project(p_project uuid)
returns table (studio_id uuid, archived boolean, watermark_enabled boolean)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
begin
    if app.current_user_id() is null then
        return;
    end if;
    return query
        select p.studio_id, p.archived_at is not null, p.watermark_enabled
        from app.projects p
        where p.id = p_project
          and p.studio_id = app.current_studio_id()
          and p.id in (select app.visible_project_ids())
        for no key update;
end
$$;
revoke all on function app.lock_media_project(uuid) from public;
grant execute on function app.lock_media_project(uuid) to xp_app;

------------------------------------------------------------------------------------------
-- 4. Rejected uploads
------------------------------------------------------------------------------------------

-- Queue the original of the caller's own rejected upload for collection (idempotent). The
-- collector drops keys that are still in use, so this can never remove a live object.
create function app.gc_rejected_original(p_file uuid, p_at timestamptz) returns void
language sql volatile security definer
set search_path = app, pg_temp
as $$
    insert into app.gc_queue (object_key, studio_id, reason, not_before)
    select f.object_key, f.studio_id, 'upload_rejected', p_at
    from app.files f
    where f.id = p_file
      and f.status = 'rejected'
      and f.uploaded_by = app.current_user_id()
      and f.studio_id = app.current_studio_id()
      and f.project_id in (select app.visible_project_ids())
    on conflict (object_key) do nothing
$$;
revoke all on function app.gc_rejected_original(uuid, timestamptz) from public;
grant execute on function app.gc_rejected_original(uuid, timestamptz) to xp_app;
