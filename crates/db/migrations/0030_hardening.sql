-- Plan 8: production hardening, audit and launch.
--
-- One migration for the plan. Each slice appends its own section, headed `-- H<n>: …`; the fix
-- round after the gate uses 0031. Nothing here references objects created by 0026-0029 (Plans 6
-- and 7 are built in parallel).

------------------------------------------------------------------------------------------
-- H3: decision-history export (D3, D6)
------------------------------------------------------------------------------------------
--
-- * `history.export` (StudioOnly, project-scoped) for the built-in Lead and Admin of existing
--   studios (freshly seeded studios get it from `db::roles`). Custom roles are not touched.
-- * `app.decision_exports`: one row per PDF export. The CSV is served at once and leaves no
--   row (its audit entry holds the fingerprint). The requester reads and inserts their own rows
--   (`xp_app`); the worker reads and finishes them only through the definer functions below.
-- * Job kind `decision_export_pdf`, enqueued by the request side with the export id as its only
--   payload (no names, no notes).
-- * Objects: `exports/{studio}/{export}/source.html` (the API writes it, the worker deletes it
--   after printing) and `exports/{studio}/{export}/export.pdf`. Both are gone 24 h after the
--   request: `app.worker_exports_sweep` deletes the expired rows and returns their keys for the
--   collector.

create table app.decision_exports (
    id           uuid primary key default uuidv7(),
    studio_id    uuid not null references app.studios (id),
    project_id   uuid not null,
    requested_by uuid not null references app.users (id),
    format       text not null check (format in ('pdf')),
    status       text not null default 'queued'
                 check (status in ('queued', 'ready', 'failed', 'expired')),
    rows         integer not null check (rows >= 0),
    fingerprint  text not null check (fingerprint ~ '^[0-9a-f]{64}$'),
    object_key   text null,
    bytes        bigint null check (bytes is null or bytes >= 0),
    created_at   timestamptz not null,
    expires_at   timestamptz not null,
    finished_at  timestamptz null,
    check (expires_at > created_at),
    check ((status = 'ready') = (object_key is not null)),
    foreign key (project_id, studio_id) references app.projects (id, studio_id) on delete cascade
);
create index decision_exports_expires_idx on app.decision_exports (expires_at);
create index decision_exports_requester_idx on app.decision_exports (requested_by, created_at desc);

alter table app.decision_exports enable row level security;
alter table app.decision_exports force row level security;
create policy owner_all on app.decision_exports as permissive for all to xp_migrator
    using (true) with check (true);
-- The requester only, a studio user, in their own studio, on a project they can see. Whether
-- they hold `history.export` is checked in code (domain::can) before any query.
create policy app_select on app.decision_exports as permissive for select to xp_app
    using (
        studio_id = (select app.current_studio_id())
        and requested_by = (select app.current_user_id())
        and (select app.current_side()) = 'studio'
    );
create policy app_insert on app.decision_exports as permissive for insert to xp_app
    with check (
        studio_id = (select app.current_studio_id())
        and requested_by = (select app.current_user_id())
        and (select app.current_side()) = 'studio'
        and project_id in (select app.visible_project_ids())
        and status = 'queued' and object_key is null and bytes is null and finished_at is null
    );
grant select on app.decision_exports to xp_app;
grant insert (id, studio_id, project_id, requested_by, format, status, rows, fingerprint,
              created_at, expires_at)
    on app.decision_exports to xp_app;

-- The job kind. The list is 0022's plus `decision_export_pdf` (request side only).
alter table app.jobs drop constraint jobs_kind_check;
alter table app.jobs add constraint jobs_kind_check check (kind in (
    'process_video', 'process_image', 'process_model', 'process_final', 'process_brief',
    'render_model_poster', 'comment_snapshot', 'expire_uploads', 'gc_objects',
    'decision_export_pdf'));

drop policy app_insert on app.jobs;
create policy app_insert on app.jobs as permissive for insert to xp_app
    with check (
        studio_id = (select app.current_studio_id())
        and kind in ('process_video', 'process_image', 'process_model', 'process_final',
                     'process_brief', 'comment_snapshot', 'decision_export_pdf')
        and status = 'queued' and attempts = 0 and lease_token is null
    );

-- 0022's enqueue, with `decision_export_pdf`.
create or replace function app.job_enqueue(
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
    end if;
    return v_id;
end
$$;

-- The worker's side: what to print, and the outcome. Keys are fixed by the export's own ids,
-- so a worker can never point an export at another object.
create function app.worker_export_source(p_id uuid)
returns table (studio_id uuid, status text, source_key text, pdf_key text, expires_at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select e.studio_id, e.status,
           'exports/' || e.studio_id || '/' || e.id || '/source.html',
           'exports/' || e.studio_id || '/' || e.id || '/export.pdf',
           e.expires_at
    from app.decision_exports e
    where e.id = p_id
$$;

-- Finish a queued export: `ready` with the PDF's key and size, or `failed`. Returns whether it
-- changed the row (false when the export is gone, expired or already finished).
create function app.worker_export_done(p_id uuid, p_key text, p_bytes bigint, p_ok boolean,
                                       p_now timestamptz)
returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_changed integer;
begin
    if p_ok and (p_key is null or p_bytes is null or p_bytes < 0) then
        raise exception 'worker_export_done: a ready export needs its key and size'
            using errcode = '22023';
    end if;
    update app.decision_exports e
    set status = case when p_ok then 'ready' else 'failed' end,
        object_key = case when p_ok then p_key end,
        bytes = case when p_ok then p_bytes end,
        finished_at = p_now
    where e.id = p_id and e.status = 'queued' and e.expires_at > p_now
      and (not p_ok or p_key = 'exports/' || e.studio_id || '/' || e.id || '/export.pdf');
    get diagnostics v_changed = row_count;
    return v_changed = 1;
end
$$;

-- Delete exports past their expiry; returns every object key they may have left behind.
create function app.worker_exports_sweep(p_now timestamptz)
returns table (studio_id uuid, object_key text)
language sql volatile security definer
set search_path = app, pg_temp
as $$
    with gone as (
        delete from app.decision_exports e
        where e.expires_at <= p_now
        returning e.studio_id, e.id
    )
    select g.studio_id, k.key
    from gone g
    cross join lateral (values
        ('exports/' || g.studio_id || '/' || g.id || '/source.html'),
        ('exports/' || g.studio_id || '/' || g.id || '/export.pdf')) as k (key)
$$;

revoke all on function app.worker_export_source(uuid) from public;
revoke all on function app.worker_export_done(uuid, text, bigint, boolean, timestamptz) from public;
revoke all on function app.worker_exports_sweep(timestamptz) from public;
grant execute on function app.worker_export_source(uuid) to xp_worker;
grant execute on function app.worker_export_done(uuid, text, bigint, boolean, timestamptz) to xp_worker;
grant execute on function app.worker_exports_sweep(timestamptz) to xp_worker;

-- H3 grant: history.export for the built-in Lead and Admin of existing studios (D3).
insert into app.role_capabilities (role_id, studio_id, cap_key)
select r.id, r.studio_id, 'history.export'
from app.roles r
where r.is_builtin and r.builtin_key in ('admin', 'lead')
on conflict (role_id, cap_key) do nothing;
