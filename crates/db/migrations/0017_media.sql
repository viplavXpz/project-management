-- Media (Plan 3): slots, versions and their items, files, renditions, upload sessions and the
-- object GC queue, with client-aware row-level security and the xp_worker grants.
--
-- Model
-- * A version belongs to one milestone and is a set of items, one per slot. An item holds a
--   new file or carries one over from an earlier version (D7). Items freeze once a version is
--   first shared or released, even after unsharing.
-- * History survives (D21): versions and files are soft-deleted (deleted_at/deleted_by), only
--   through app.soft_delete_version / app.soft_delete_file, which refuse a version that was
--   ever shared or released and a file still held by a live version. Every foreign key from
--   media rows is RESTRICT, so neither a milestone with slots or versions nor a file with
--   items or renditions can be removed, not even by the owner.
-- * Reads are client-aware (the 0007/0009 pattern):
--     studio side: rows of visible projects that are not soft-deleted (deleted files stay
--       readable for the audit trail through the security-barrier view files_including_deleted);
--     client side: shared or released versions, their items, the slots those items use, their
--       files and renditions, plus the briefs of their own projects; never a deleted row;
--     upload sessions: only their creator, on either side.
--   Which *columns* a client gets (never original_name, number, uploaded_by, hashes, probe,
--   flags, failure details) is decided by the per-audience queries in the db crate, as for the
--   Plan 2 tables: row-level security cannot hide columns per side.
-- * Writes: studio users within visible projects (capabilities are checked in domain::can);
--   clients only their own brief files and upload sessions, and on their briefs only the
--   upload result (status uploading -> uploaded/rejected, sha256_claimed, the
--   client_hash_missing flag), guarded by a trigger because column grants cannot differ by side.
-- * xp_worker (D12) reads media rows and the project's name and proxy_4k setting, records
--   file results and renditions, and owns gc_queue. It has no grant on users, sessions,
--   planning tables or the audit log.
-- * Instants come from the application (Clock); column defaults exist only as a fallback.

------------------------------------------------------------------------------------------
-- Project settings
------------------------------------------------------------------------------------------

alter table app.projects
    add column watermark_enabled boolean not null default true,
    add column proxy_4k boolean not null default false;

grant update (watermark_enabled, proxy_4k) on app.projects to xp_app;

------------------------------------------------------------------------------------------
-- Tables
------------------------------------------------------------------------------------------

create table app.slots (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    milestone_id uuid not null,
    name         text not null check (char_length(name) between 1 and 80 and btrim(name) <> ''),
    position     int  not null check (position >= 0),
    created_by   uuid not null,
    created_at   timestamptz not null default now(),
    foreign key (milestone_id, project_id, studio_id)
        references app.milestones (id, project_id, studio_id) on delete restrict,
    foreign key (created_by, studio_id) references app.users (id, studio_id),
    unique (id, studio_id),
    unique (id, project_id, studio_id)
);
create unique index slots_milestone_name_key on app.slots (milestone_id, lower(name));
create index slots_project_idx on app.slots (project_id);

create table app.versions (
    id             uuid primary key default uuidv7(),
    studio_id      uuid not null references app.studios (id),
    project_id     uuid not null,
    milestone_id   uuid not null,
    kind           text not null check (kind in ('review', 'final')),
    -- Studio number: per milestone, counting every version (never shown to clients).
    number         int  not null check (number > 0),
    -- Client number: assigned once, at the first share, sequential among shared versions.
    client_number  int  null check (client_number > 0),
    label          text null check (label is null or char_length(label) <= 80),
    note           text null check (note is null or char_length(note) <= 500),
    visibility     text not null default 'internal' check (visibility in ('internal', 'shared')),
    ever_shared    boolean not null default false,
    watermark_mode text not null default 'inherit' check (watermark_mode in ('inherit', 'off')),
    shared_at      timestamptz null,
    shared_by      uuid null,
    unshared_at    timestamptz null,
    released_at    timestamptz null,
    released_by    uuid null,
    created_by     uuid not null,
    created_at     timestamptz not null default now(),
    updated_at     timestamptz null,
    deleted_at     timestamptz null,
    deleted_by     uuid null,
    foreign key (milestone_id, project_id, studio_id)
        references app.milestones (id, project_id, studio_id) on delete restrict,
    foreign key (created_by, studio_id) references app.users (id, studio_id),
    foreign key (shared_by, studio_id) references app.users (id, studio_id),
    foreign key (released_by, studio_id) references app.users (id, studio_id),
    foreign key (deleted_by, studio_id) references app.users (id, studio_id),
    unique (id, studio_id),
    unique (id, project_id, studio_id),
    constraint versions_number_key unique (milestone_id, number),
    -- Only final versions are released; released finals are never "shared for review".
    check (kind = 'final' or released_at is null),
    check (kind = 'review' or not ever_shared),
    check (visibility = 'internal' or ever_shared),
    check (not ever_shared or client_number is not null),
    check ((released_at is null) = (released_by is null)),
    check ((deleted_at is null) = (deleted_by is null))
);
create unique index versions_client_number_key on app.versions (milestone_id, client_number)
    where client_number is not null;
create index versions_project_idx on app.versions (project_id);

create table app.files (
    id              uuid primary key default uuidv7(),
    studio_id       uuid not null references app.studios (id),
    project_id      uuid not null,
    purpose         text not null check (purpose in ('review', 'final', 'brief')),
    media_kind      text not null check (media_kind in ('video', 'image', 'model', 'document')),
    source_format   text not null check (btrim(source_format) <> ''),
    original_name   text not null check (char_length(original_name) between 1 and 255),
    content_type    text not null,
    size_bytes      bigint not null check (size_bytes between 1 and 10737418240),
    object_key      text not null unique,
    sha256_claimed  bytea null check (sha256_claimed is null or octet_length(sha256_claimed) = 32),
    sha256_verified bytea null check (sha256_verified is null or octet_length(sha256_verified) = 32),
    status          text not null default 'uploading'
                    check (status in ('uploading', 'uploaded', 'processing', 'ready', 'failed',
                                      'corrupt', 'rejected')),
    failure_code    text null,
    flags           text[] not null default '{}',
    width           int null check (width is null or width > 0),
    height          int null check (height is null or height > 0),
    fps_num         int null check (fps_num is null or fps_num > 0),
    fps_den         int null check (fps_den is null or fps_den > 0),
    frame_count     bigint null check (frame_count is null or frame_count >= 0),
    duration_ms     bigint null check (duration_ms is null or duration_ms >= 0),
    has_alpha       boolean null,
    -- Studio only (tool output, statistics); never selected by client queries.
    probe           jsonb null,
    exr_view        text null check (exr_view is null or exr_view in ('standard', 'aces_sdr')),
    -- Briefs only.
    note            text null check (note is null or char_length(note) <= 300),
    uploaded_by     uuid not null,
    created_at      timestamptz not null default now(),
    ready_at        timestamptz null,
    deleted_at      timestamptz null,
    deleted_by      uuid null,
    foreign key (project_id, studio_id) references app.projects (id, studio_id),
    foreign key (uploaded_by, studio_id) references app.users (id, studio_id),
    foreign key (deleted_by, studio_id) references app.users (id, studio_id),
    unique (id, studio_id),
    unique (id, project_id, studio_id),
    -- Documents are stored as briefs only (review and final files are video, image or model).
    check (purpose = 'brief' or media_kind <> 'document'),
    check (note is null or purpose = 'brief'),
    check ((fps_num is null) = (fps_den is null)),
    check ((deleted_at is null) = (deleted_by is null))
);
create index files_project_purpose_idx on app.files (project_id, purpose);

create table app.version_items (
    id                      uuid primary key default uuidv7(),
    studio_id               uuid not null references app.studios (id),
    project_id              uuid not null,
    version_id              uuid not null,
    slot_id                 uuid not null,
    file_id                 uuid not null,
    position                int  not null check (position >= 0),
    carried_from_version_id uuid null,
    foreign key (version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete restrict,
    foreign key (slot_id, project_id, studio_id)
        references app.slots (id, project_id, studio_id) on delete restrict,
    foreign key (file_id, project_id, studio_id)
        references app.files (id, project_id, studio_id) on delete restrict,
    foreign key (carried_from_version_id, project_id, studio_id)
        references app.versions (id, project_id, studio_id) on delete restrict,
    unique (id, studio_id),
    constraint version_items_slot_key unique (version_id, slot_id),
    constraint version_items_position_key unique (version_id, position) deferrable initially deferred,
    check (carried_from_version_id is null or carried_from_version_id <> version_id)
);
create index version_items_file_idx on app.version_items (file_id);
create index version_items_slot_idx on app.version_items (slot_id);

create table app.renditions (
    id            uuid primary key default uuidv7(),
    studio_id     uuid not null references app.studios (id),
    project_id    uuid not null,
    file_id       uuid not null,
    kind          text not null
                  check (kind in ('video_720', 'video_1080', 'video_2160', 'sprite', 'poster',
                                  'image_thumb', 'image_review', 'image_full', 'glb_web',
                                  'glb_mobile', 'model_poster')),
    object_key    text not null unique,
    content_type  text not null,
    size_bytes    bigint not null check (size_bytes >= 0),
    width         int null check (width is null or width > 0),
    height        int null check (height is null or height > 0),
    meta          jsonb not null default '{}',
    created_at    timestamptz not null default now(),
    superseded_at timestamptz null,
    foreign key (file_id, project_id, studio_id)
        references app.files (id, project_id, studio_id) on delete restrict,
    unique (id, studio_id)
);
-- One current rendition per kind; a re-process supersedes and inserts in the same commit.
create unique index renditions_current_key on app.renditions (file_id, kind)
    where superseded_at is null;

create table app.upload_sessions (
    id               uuid primary key default uuidv7(),
    studio_id        uuid not null references app.studios (id),
    project_id       uuid not null,
    file_id          uuid not null unique,
    s3_upload_id     text not null check (btrim(s3_upload_id) <> ''),
    part_bytes       bigint not null check (part_bytes > 0),
    parts            int not null check (parts between 1 and 10000),
    status           text not null default 'active'
                     check (status in ('active', 'completing', 'completed', 'aborted', 'expired')),
    created_by       uuid not null,
    created_at       timestamptz not null default now(),
    expires_at       timestamptz not null,
    completing_since timestamptz null,
    completed_at     timestamptz null,
    foreign key (file_id, project_id, studio_id)
        references app.files (id, project_id, studio_id) on delete restrict,
    foreign key (created_by, studio_id) references app.users (id, studio_id),
    unique (id, studio_id),
    check (status <> 'completing' or completing_since is not null),
    check ((status = 'completed') = (completed_at is not null))
);
create index upload_sessions_creator_idx on app.upload_sessions (created_by, status);

-- Objects to delete from storage (worker only): outputs of a fenced-out commit, renditions of
-- deleted files. Soft-deleted originals are found by gc_objects from files.deleted_at.
create table app.gc_queue (
    object_key text primary key,
    studio_id  uuid not null references app.studios (id),
    reason     text not null check (btrim(reason) <> ''),
    not_before timestamptz not null
);

------------------------------------------------------------------------------------------
-- Integrity backstops (the application checks the same rules first, with error codes)
------------------------------------------------------------------------------------------

-- Versions: "ever shared" and a release are permanent; a client number is assigned once;
-- versions of internal milestones are never shared (`internal_milestone`) and only finals on
-- the Delivery milestone are released (`not_delivery_milestone`). SECURITY DEFINER so that the
-- milestone is read whatever the caller's row-level view.
create function app.guard_version_update() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_milestone_kind text;
begin
    select m.kind into v_milestone_kind from app.milestones m where m.id = new.milestone_id;
    if new.visibility = 'shared' and old.visibility = 'internal'
       and v_milestone_kind = 'internal' then
        raise exception 'internal_milestone' using errcode = 'P0001';
    end if;
    -- (A released review version is refused by the table's check constraint.)
    if new.kind = 'final' and new.released_at is not null and old.released_at is null
       and v_milestone_kind is distinct from 'delivery' then
        raise exception 'not_delivery_milestone' using errcode = 'P0001';
    end if;
    if old.ever_shared and not new.ever_shared then
        raise exception 'version_ever_shared' using errcode = 'P0001';
    end if;
    if old.client_number is not null and new.client_number is distinct from old.client_number then
        raise exception 'client_number_fixed' using errcode = 'P0001';
    end if;
    if old.released_at is not null and new.released_at is distinct from old.released_at then
        raise exception 'version_released' using errcode = 'P0001';
    end if;
    if new.kind is distinct from old.kind or new.number is distinct from old.number
       or new.milestone_id is distinct from old.milestone_id then
        raise exception 'version_identity_fixed' using errcode = 'P0001';
    end if;
    return new;
end
$$;
create trigger versions_update_guard before update on app.versions
    for each row execute function app.guard_version_update();

-- Items: frozen once the version was shared or released; the slot is on the version's
-- milestone; the file's purpose matches the version's kind. SECURITY DEFINER so that the check
-- reads the real rows whatever the caller's row-level view.
create function app.guard_version_item() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
declare
    v_version app.versions%rowtype;
    v_slot_milestone uuid;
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
    select milestone_id into v_slot_milestone from app.slots where id = new.slot_id;
    if v_slot_milestone is distinct from v_version.milestone_id then
        raise exception 'slot_milestone_mismatch' using errcode = 'P0001';
    end if;
    select purpose into v_purpose from app.files where id = new.file_id;
    if v_purpose is distinct from v_version.kind then
        raise exception 'file_purpose_mismatch' using errcode = 'P0001';
    end if;
    return new;
end
$$;
create trigger version_items_guard before insert or update or delete on app.version_items
    for each row execute function app.guard_version_item();

-- Files: a client context may change only the upload result of its own brief (the row is
-- already restricted by the update policy): status uploading -> uploaded | rejected, the
-- claimed hash, and the client_hash_missing flag. Anything else is a privilege error.
-- SECURITY INVOKER on purpose: only direct xp_app writes are guarded; the worker and the
-- definer function app.soft_delete_file (which runs as the owner) apply their own rules.
create function app.guard_file_update() returns trigger
language plpgsql
set search_path = app, pg_temp
as $$
begin
    -- Two statements: SQL does not promise to short-circuit `or`, and xp_worker may not call
    -- app.current_side().
    if current_user <> 'xp_app' then
        return new;
    end if;
    if app.current_side() is distinct from 'client' then
        return new;
    end if;
    if new.status is distinct from old.status
       and not (old.status = 'uploading' and new.status in ('uploaded', 'rejected')) then
        raise exception 'client may not set file status %', new.status using errcode = '42501';
    end if;
    if not (new.flags <@ (old.flags || array['client_hash_missing']::text[])) then
        raise exception 'client may not set file flags' using errcode = '42501';
    end if;
    if (new.failure_code, new.exr_view, new.note, new.deleted_at, new.deleted_by)
       is distinct from (old.failure_code, old.exr_view, old.note, old.deleted_at, old.deleted_by) then
        raise exception 'client may change only the upload result of a brief' using errcode = '42501';
    end if;
    return new;
end
$$;
create trigger files_update_guard before update on app.files
    for each row execute function app.guard_file_update();

revoke all on function app.guard_version_update() from public;
revoke all on function app.guard_version_item() from public;
revoke all on function app.guard_file_update() from public;
grant execute on function app.guard_version_update() to xp_app, xp_worker;
grant execute on function app.guard_version_item() to xp_app, xp_worker;
grant execute on function app.guard_file_update() to xp_app, xp_worker;

------------------------------------------------------------------------------------------
-- Soft delete (the only way deleted_at is written)
------------------------------------------------------------------------------------------
-- An UPDATE that sets deleted_at would produce a row the caller's SELECT policy no longer
-- admits, which Postgres refuses; and the rules (who may delete, what must survive) are the
-- same for every caller. Both functions act only on rows the context user can see, take the
-- instant from the caller (Clock) and return whether they deleted. The capability checks
-- (version.upload, brief.upload / project.edit) and the project lock are the caller's.

-- A version, unless it was ever shared or released (D21, `version_shared`). Studio side only.
create function app.soft_delete_version(p_version uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
begin
    if v_user is null or app.current_side() is distinct from 'studio' then
        return false;
    end if;
    update app.versions v
    set deleted_at = p_at, deleted_by = v_user, updated_at = p_at
    where v.id = p_version
      and v.studio_id = app.current_studio_id()
      and v.project_id in (select app.visible_project_ids())
      and v.deleted_at is null
      and not v.ever_shared
      and v.released_at is null;
    return found;
end
$$;

-- A file, unless a live (not deleted) version still holds it. Studio users delete any file of
-- a visible project; a client deletes only a brief they uploaded.
create function app.soft_delete_file(p_file uuid, p_at timestamptz) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_user uuid := app.current_user_id();
    v_side text := app.current_side();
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
      and (v_side = 'studio' or (f.purpose = 'brief' and f.uploaded_by = v_user))
      and not exists (
          select 1
          from app.version_items vi
          join app.versions v on v.id = vi.version_id
          where vi.file_id = f.id and v.deleted_at is null
      );
    return found;
end
$$;

revoke all on function app.soft_delete_version(uuid, timestamptz) from public;
revoke all on function app.soft_delete_file(uuid, timestamptz) from public;
grant execute on function app.soft_delete_version(uuid, timestamptz) to xp_app;
grant execute on function app.soft_delete_file(uuid, timestamptz) to xp_app;

------------------------------------------------------------------------------------------
-- Row-level security
------------------------------------------------------------------------------------------

alter table app.slots           enable row level security;
alter table app.versions        enable row level security;
alter table app.files           enable row level security;
alter table app.version_items   enable row level security;
alter table app.renditions      enable row level security;
alter table app.upload_sessions enable row level security;
alter table app.gc_queue        enable row level security;

alter table app.slots           force row level security;
alter table app.versions        force row level security;
alter table app.files           force row level security;
alter table app.version_items   force row level security;
alter table app.renditions      force row level security;
alter table app.upload_sessions force row level security;
alter table app.gc_queue        force row level security;

create policy owner_all on app.slots           as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.versions        as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.files           as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.version_items   as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.renditions      as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.upload_sessions as permissive for all to xp_migrator using (true) with check (true);
create policy owner_all on app.gc_queue        as permissive for all to xp_migrator using (true) with check (true);

-- versions: the studio sees live versions of visible projects; a client only shared or
-- released ones.
create policy app_select on app.versions as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and deleted_at is null
        and (
            (select app.current_side()) = 'studio'
            or visibility = 'shared'
            or released_at is not null
        )
    );
create policy app_insert on app.versions as permissive for insert to xp_app
    with check (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and created_by = (select app.current_user_id())
    );
create policy app_update on app.versions as permissive for update to xp_app
    using (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and deleted_at is null
    )
    with check (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
    );

-- version_items: those of versions the caller can see (through the versions policy).
create policy app_select on app.version_items as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and (
            (select app.current_side()) = 'studio'
            or exists (select 1 from app.versions v where v.id = version_items.version_id)
        )
    );
create policy app_insert on app.version_items as permissive for insert to xp_app
    with check (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
    );
create policy app_update on app.version_items as permissive for update to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()))
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));
create policy app_delete on app.version_items as permissive for delete to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));

-- slots: a client sees a slot only when a visible item uses it.
create policy app_select on app.slots as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and (
            (select app.current_side()) = 'studio'
            or exists (select 1 from app.version_items vi where vi.slot_id = slots.id)
        )
    );
create policy app_insert on app.slots as permissive for insert to xp_app
    with check (
        (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and created_by = (select app.current_user_id())
    );
create policy app_update on app.slots as permissive for update to xp_app
    using ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()))
    with check ((select app.current_side()) = 'studio' and project_id in (select app.visible_project_ids()));

-- files: live files of visible projects; a client only briefs and files of visible items.
create policy app_select on app.files as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and deleted_at is null
        and (
            (select app.current_side()) = 'studio'
            or purpose = 'brief'
            or exists (select 1 from app.version_items vi where vi.file_id = files.id)
        )
    );
create policy app_insert on app.files as permissive for insert to xp_app
    with check (
        project_id in (select app.visible_project_ids())
        and uploaded_by = (select app.current_user_id())
        and ((select app.current_side()) = 'studio' or purpose = 'brief')
    );
create policy app_update on app.files as permissive for update to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and deleted_at is null
        and (
            (select app.current_side()) = 'studio'
            or (purpose = 'brief' and uploaded_by = (select app.current_user_id()))
        )
    )
    with check (
        project_id in (select app.visible_project_ids())
        and (
            (select app.current_side()) = 'studio'
            or (purpose = 'brief' and uploaded_by = (select app.current_user_id()))
        )
    );

-- Deleted files stay readable to the studio for the audit trail. The view runs as its owner
-- (whose policy admits every row) and applies the studio and project filter itself;
-- security_barrier keeps caller-supplied predicates from running before that filter.
create view app.files_including_deleted with (security_barrier = true) as
    select f.*
    from app.files f
    where f.studio_id = (select app.current_studio_id())
      and (select app.current_side()) = 'studio'
      and f.project_id in (select app.visible_project_ids());

-- renditions: those of files the caller can see. Written only by the worker.
create policy app_select on app.renditions as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and (
            (select app.current_side()) = 'studio'
            or exists (select 1 from app.files f where f.id = renditions.file_id)
        )
    );

-- upload_sessions: only the creator, on either side. A client may open one only for a brief
-- they are uploading.
create policy app_select on app.upload_sessions as permissive for select to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and created_by = (select app.current_user_id())
    );
create policy app_insert on app.upload_sessions as permissive for insert to xp_app
    with check (
        project_id in (select app.visible_project_ids())
        and created_by = (select app.current_user_id())
        and (
            (select app.current_side()) = 'studio'
            or exists (
                select 1 from app.files f
                where f.id = upload_sessions.file_id
                  and f.purpose = 'brief'
                  and f.uploaded_by = (select app.current_user_id())
            )
        )
    );
create policy app_update on app.upload_sessions as permissive for update to xp_app
    using (
        project_id in (select app.visible_project_ids())
        and created_by = (select app.current_user_id())
    )
    with check (
        project_id in (select app.visible_project_ids())
        and created_by = (select app.current_user_id())
    );

-- gc_queue: no xp_app policy and no xp_app privileges.

------------------------------------------------------------------------------------------
-- Privileges for xp_app
------------------------------------------------------------------------------------------

grant select on app.slots to xp_app;
grant insert (id, studio_id, project_id, milestone_id, name, position, created_by, created_at)
    on app.slots to xp_app;
grant update (name, position) on app.slots to xp_app;

-- deleted_at/deleted_by only through app.soft_delete_version.
grant select on app.versions to xp_app;
grant insert (id, studio_id, project_id, milestone_id, kind, number, label, note, watermark_mode,
              created_by, created_at)
    on app.versions to xp_app;
grant update (client_number, label, note, visibility, ever_shared, watermark_mode, shared_at,
              shared_by, unshared_at, released_at, released_by, updated_at)
    on app.versions to xp_app;

-- status starts as 'uploading' (default); results are the worker's; deleted_at/deleted_by only
-- through app.soft_delete_file.
grant select on app.files to xp_app;
grant insert (id, studio_id, project_id, purpose, media_kind, source_format, original_name,
              content_type, size_bytes, object_key, sha256_claimed, exr_view, note, uploaded_by,
              created_at)
    on app.files to xp_app;
grant update (status, sha256_claimed, failure_code, flags, exr_view, note) on app.files to xp_app;
grant select on app.files_including_deleted to xp_app;

grant select, delete on app.version_items to xp_app;
grant insert (id, studio_id, project_id, version_id, slot_id, file_id, position,
              carried_from_version_id)
    on app.version_items to xp_app;
grant update (file_id, position, carried_from_version_id) on app.version_items to xp_app;

grant select on app.renditions to xp_app;

grant select on app.upload_sessions to xp_app;
grant insert (id, studio_id, project_id, file_id, s3_upload_id, part_bytes, parts, created_by,
              created_at, expires_at)
    on app.upload_sessions to xp_app;
grant update (status, completing_since, completed_at) on app.upload_sessions to xp_app;

------------------------------------------------------------------------------------------
-- xp_worker (D12): no user context, so its policies are not per user; what it may touch is
-- limited by the tables and columns granted here.
------------------------------------------------------------------------------------------

grant usage on schema app to xp_worker;

grant select (id, studio_id, name, proxy_4k) on app.projects to xp_worker;
create policy worker_select on app.projects as permissive for select to xp_worker using (true);

grant select on app.files to xp_worker;
grant update (status, failure_code, flags, sha256_verified, width, height, fps_num, fps_den,
              frame_count, duration_ms, has_alpha, probe, ready_at)
    on app.files to xp_worker;
create policy worker_select on app.files as permissive for select to xp_worker using (true);
create policy worker_update on app.files as permissive for update to xp_worker
    using (true) with check (true);

grant select, insert on app.renditions to xp_worker;
grant update (object_key, content_type, size_bytes, width, height, meta, superseded_at)
    on app.renditions to xp_worker;
create policy worker_select on app.renditions as permissive for select to xp_worker using (true);
create policy worker_insert on app.renditions as permissive for insert to xp_worker with check (true);
create policy worker_update on app.renditions as permissive for update to xp_worker
    using (true) with check (true);

grant select on app.versions to xp_worker;
create policy worker_select on app.versions as permissive for select to xp_worker using (true);

grant select on app.version_items to xp_worker;
create policy worker_select on app.version_items as permissive for select to xp_worker using (true);

grant select on app.upload_sessions to xp_worker;
grant update (status, completed_at) on app.upload_sessions to xp_worker;
create policy worker_select on app.upload_sessions as permissive for select to xp_worker using (true);
create policy worker_update on app.upload_sessions as permissive for update to xp_worker
    using (true) with check (true);

grant select, insert, update, delete on app.gc_queue to xp_worker;
create policy worker_all on app.gc_queue as permissive for all to xp_worker
    using (true) with check (true);
