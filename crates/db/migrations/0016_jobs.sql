-- Durable job queue for media processing (Plan 3, Task 3).
--
-- Model
-- * One row per job. A claim (worker, `for update skip locked`) moves `queued` -> `running` and
--   hands out a fresh `lease_token`; every later write of the job (heartbeat, success, failure,
--   release, defer) and the worker's result commit require that token while the job is still
--   `running` (fencing). The reaper requeues `running` jobs whose lease expired and counts the
--   attempt; a requeue clears the token, so a stale worker can never commit.
-- * Transient failures back off and retry up to `max_attempts`, then become `dead` (the dead
--   letter). Permanent failures become `failed` at once. Admins replay `dead`/`failed` jobs.
-- * Every time is supplied by the caller (the injected Clock), never `now()`.
--
-- Roles
-- * xp_app (request side): inserts the five pipeline kinds in the context user's studio, reads
--   its studio's jobs only as a studio user (the admin list; `settings.manage` is checked in
--   code), and may update only the replay columns. Pipeline jobs are enqueued through the
--   SECURITY DEFINER function `app.job_enqueue`: clients enqueue too (brief uploads) but cannot
--   read jobs, and Postgres applies the SELECT policy to `insert ... on conflict`, so the
--   idempotent insert-or-return-existing must run as the owner. The function re-checks what
--   the insert policy checks (own studio, pipeline kind, fresh row).
-- * xp_worker (the media worker, no user context): reads and updates every job, and inserts
--   only maintenance kinds. It has no privilege on users, sessions or planning tables.
--
-- The role xp_worker is created by the database init scripts (xp_migrator has no CREATEROLE).

do $$
begin
    if not exists (select 1 from pg_roles where rolname = 'xp_worker') then
        raise exception 'role xp_worker is missing: run scripts/dev-db.ps1 or deploy/roles/add-worker-role.sql'
            using errcode = 'P0001';
    end if;
end
$$;

create table app.jobs (
    id               uuid primary key default uuidv7(),
    studio_id        uuid not null references app.studios (id),
    kind             text not null check (kind in (
                         'process_video', 'process_image', 'process_model', 'process_final',
                         'process_brief', 'render_model_poster', 'expire_uploads', 'gc_objects')),
    payload          jsonb not null default '{}'::jsonb,
    idempotency_key  text not null check (length(idempotency_key) between 1 and 200),
    -- Lower runs first.
    priority         smallint not null default 100,
    status           text not null default 'queued' check (status in (
                         'queued', 'running', 'succeeded', 'failed', 'dead', 'cancelled')),
    run_after        timestamptz not null,
    -- Finished runs that counted (failures and lost leases; never releases or deferrals).
    attempts         integer not null default 0 check (attempts >= 0),
    max_attempts     integer not null check (max_attempts >= 1),
    lease_token      uuid,
    lease_owner      text check (lease_owner is null or length(lease_owner) <= 200),
    lease_expires_at timestamptz,
    -- `code: detail`, detail at most 2 KB and scrubbed of signed-URL query strings.
    last_error       text check (last_error is null or length(last_error) <= 2200),
    created_at       timestamptz not null default now(),
    updated_at       timestamptz not null default now(),
    finished_at      timestamptz,
    unique (studio_id, idempotency_key),
    -- A lease exists exactly while the job runs.
    check ((status = 'running') = (lease_token is not null and lease_expires_at is not null))
);
create index jobs_claim_idx on app.jobs (status, run_after, priority);
create index jobs_lease_idx on app.jobs (lease_expires_at) where status = 'running';

alter table app.jobs enable row level security;
alter table app.jobs force row level security;

create policy owner_all on app.jobs as permissive for all to xp_migrator
    using (true) with check (true);

-- xp_app: enqueue pipeline jobs in the context user's own studio, fresh rows only.
create policy app_insert on app.jobs as permissive for insert to xp_app
    with check (
        studio_id = (select app.current_studio_id())
        and kind in ('process_video', 'process_image', 'process_model', 'process_final',
                     'process_brief')
        and status = 'queued' and attempts = 0 and lease_token is null
    );
-- xp_app: studio users read their studio's jobs (admin list).
create policy app_select on app.jobs as permissive for select to xp_app
    using (
        (select app.current_side()) = 'studio'
        and studio_id = (select app.current_studio_id())
    );
-- xp_app: replay only (column grant below), back to `queued`.
create policy app_update on app.jobs as permissive for update to xp_app
    using (
        (select app.current_side()) = 'studio'
        and studio_id = (select app.current_studio_id())
    )
    with check (
        (select app.current_side()) = 'studio'
        and studio_id = (select app.current_studio_id())
        and status = 'queued'
    );

-- xp_worker: the whole queue, across the studio(s); it never has a user context.
create policy worker_select on app.jobs as permissive for select to xp_worker
    using (true);
create policy worker_update on app.jobs as permissive for update to xp_worker
    using (true) with check (true);
create policy worker_insert on app.jobs as permissive for insert to xp_worker
    with check (
        kind in ('render_model_poster', 'expire_uploads', 'gc_objects')
        and status = 'queued' and attempts = 0 and lease_token is null
    );

grant usage on schema app to xp_worker;
grant select, insert on app.jobs to xp_app;
grant update (status, run_after, attempts, last_error, updated_at) on app.jobs to xp_app;
grant select, insert, update on app.jobs to xp_worker;

-- Enqueue a pipeline job in the context user's studio, or return the existing job with the
-- same idempotency key (unchanged). Refuses (42501) without a context user, for another
-- studio, or for a maintenance kind: the same rules as the app_insert policy.
create function app.job_enqueue(
    p_id uuid, p_studio uuid, p_kind text, p_payload jsonb, p_key text, p_priority smallint,
    p_run_after timestamptz, p_max_attempts integer, p_now timestamptz
) returns uuid
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
begin
    if p_studio is null
       or p_studio is distinct from app.current_studio_id()
       or p_kind not in ('process_video', 'process_image', 'process_model', 'process_final',
                         'process_brief') then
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
    end if;
    return v_id;
end
$$;

revoke all on function app.job_enqueue(uuid, uuid, text, jsonb, text, smallint, timestamptz, integer, timestamptz) from public;
grant execute on function app.job_enqueue(uuid, uuid, text, jsonb, text, smallint, timestamptz, integer, timestamptz) to xp_app;
