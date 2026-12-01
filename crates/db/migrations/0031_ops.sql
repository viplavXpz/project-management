-- Plan 8 H7: monitoring and Admin alerts.
--
-- The watchdog (role xp_ops, the `watchdog` binary) checks the site, the disks, the backups, the
-- WAL archive, dead jobs, record bursts and sign-in lockouts, and raises Admin alerts through
-- Plan 7's `app.notify_raise_alert` (cross-plan ruling 4: the one alert interface). This
-- migration holds everything the watchdog and the Admin "System" page need:
--
--  1. Role check, and the alert kinds Plan 8 appends to Plan 7's list.
--  2. app.ops_checks (the last result per check) and app.ops_check_report.
--  3. app.ops_samples (disk free/total) and app.ops_disk_report (the watchdog and the worker).
--  4. The watchdog's reads: ops_disk_latest, ops_dead_jobs, ops_archiver, ops_stuck_alerts,
--     ops_sign_in_alerts_since.
--  5. The System page's reads for xp_app (studio people only; the API checks settings.manage).
--  6. Grants. xp_ops has NO table rights: it executes the functions listed here, plus the two
--     earlier ones it needs (app.ops_backup_status from H8, app.ops_record_bursts from H4) and
--     Plan 7's app.notify_raise_alert.

------------------------------------------------------------------------------------------
-- 1. Role, alert kinds
------------------------------------------------------------------------------------------

do $$
begin
    if not exists (select 1 from pg_roles where rolname = 'xp_ops') then
        raise exception 'role xp_ops is missing: run scripts/test-db.ps1, scripts/dev-db.ps1 or deploy/roles/add-ops-role.sql'
            using errcode = 'P0001';
    end if;
end
$$;

grant usage on schema app to xp_ops;

-- Plan 7's list plus Plan 8's (appended, as Plan 7's AlertKind documents):
-- site_recovered, disk_low, backup_missing, jobs_dead, tls_expiring, archiver_failing,
-- notifier_stalled, ops_test.
create or replace function app.notify_alert_kinds() returns text[]
language sql immutable
as $$
    select array[
        'site_down', 'disk_full', 'backup_failed', 'many_decisions_recorded',
        'email_paused', 'whatsapp_limit_near', 'delivery_failing', 'many_sign_in_failures',
        'site_recovered', 'disk_low', 'backup_missing', 'jobs_dead', 'tls_expiring',
        'archiver_failing', 'notifier_stalled', 'ops_test'
    ]::text[]
$$;

------------------------------------------------------------------------------------------
-- 2. The last result of each check
------------------------------------------------------------------------------------------

-- One row per check (`site`, `disk`, `backups`, `archive`, `jobs`, `tls`, `bursts`, `sign_ins`,
-- `notifier`, and `watchdog` itself, which says it is alive). `since` is when `ok` last changed.
-- `detail` is a short line with no personal data.
create table app.ops_checks (
    kind       text primary key check (kind ~ '^[a-z_]{1,40}$'),
    ok         boolean not null,
    since      timestamptz not null,
    checked_at timestamptz not null,
    detail     text not null default '' check (char_length(detail) <= 300)
);
revoke all on app.ops_checks from public;
alter table app.ops_checks enable row level security;
alter table app.ops_checks force row level security;
create policy owner_all on app.ops_checks as permissive for all to xp_migrator
    using (true) with check (true);

create function app.ops_check_report(p_kind text, p_ok boolean, p_detail text, p_now timestamptz)
returns void
language sql volatile security definer
set search_path = app, pg_temp
as $$
    insert into app.ops_checks as c (kind, ok, since, checked_at, detail)
    values (p_kind, p_ok, p_now, p_now, left(coalesce(p_detail, ''), 300))
    on conflict (kind) do update
        set ok = excluded.ok,
            since = case when c.ok = excluded.ok then c.since else excluded.since end,
            checked_at = excluded.checked_at,
            detail = excluded.detail
$$;

------------------------------------------------------------------------------------------
-- 3. Disk samples
------------------------------------------------------------------------------------------

-- Free and total bytes of a named disk (`docker`, `scratch:video`, `scratch:general`). One row
-- per name every five minutes; a week is kept.
create table app.ops_samples (
    id          uuid primary key default uuidv7(),
    name        text not null check (name ~ '^[a-z0-9:_./-]{1,80}$'),
    at          timestamptz not null default now(),
    free_bytes  bigint not null check (free_bytes >= 0),
    total_bytes bigint not null check (total_bytes > 0)
);
create index ops_samples_name_at_idx on app.ops_samples (name, at desc);
revoke all on app.ops_samples from public;
alter table app.ops_samples enable row level security;
alter table app.ops_samples force row level security;
create policy owner_all on app.ops_samples as permissive for all to xp_migrator
    using (true) with check (true);

-- Executable by the watchdog (the Docker disk) and by the worker (its scratch pools). A report
-- within five minutes of the last one for the same name replaces it.
create function app.ops_disk_report(p_name text, p_free bigint, p_total bigint)
returns void
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_updated integer;
begin
    update app.ops_samples s
    set at = now(), free_bytes = p_free, total_bytes = p_total
    where s.id = (select l.id from app.ops_samples l where l.name = p_name
                  order by l.at desc, l.id desc limit 1)
      and s.at > now() - interval '5 minutes';
    get diagnostics v_updated = row_count;
    if v_updated = 0 then
        insert into app.ops_samples (name, free_bytes, total_bytes) values (p_name, p_free, p_total);
        delete from app.ops_samples where name = p_name and at < now() - interval '7 days';
    end if;
end
$$;

-- The newest sample of each name from the last two hours (a pool whose worker stopped is no
-- disk problem).
create function app.ops_disk_latest()
returns table (name text, at timestamptz, free_bytes bigint, total_bytes bigint)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select distinct on (s.name) s.name, s.at, s.free_bytes, s.total_bytes
    from app.ops_samples s
    where s.at > now() - interval '2 hours'
    order by s.name, s.at desc, s.id desc
$$;

------------------------------------------------------------------------------------------
-- 4. The watchdog's reads
------------------------------------------------------------------------------------------

-- Jobs in the dead letter changed since `p_since`: how many, and the newest. The kind is not
-- reported (no ids, no payload).
create function app.ops_dead_jobs(p_since timestamptz)
returns table (n bigint, newest timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select count(*), max(j.updated_at)
    from app.jobs j
    where j.status = 'dead' and j.updated_at >= p_since
$$;

-- When a check first reported (the `watchdog` check's first row): "no backup recorded yet" is a
-- problem only a day after the watchdog started.
create function app.ops_check_since(p_kind text)
returns timestamptz
language sql stable security definer
set search_path = app, pg_temp
as $$
    select c.since from app.ops_checks c where c.kind = p_kind
$$;

-- The WAL archiver (`pg_stat_archiver`) and whether archiving is on at all.
create function app.ops_archiver()
returns table (enabled boolean, archived_count bigint, failed_count bigint,
               last_archived_at timestamptz, last_failed_at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select current_setting('archive_mode') <> 'off',
           a.archived_count, a.failed_count, a.last_archived_time, a.last_failed_time
    from pg_catalog.pg_stat_archiver a
$$;

-- Admin alerts that were raised at least `p_older` before `p_now` and still wait for the
-- notifier (it is down or stuck): at most 10, oldest first. Titles only: they are generic.
create function app.ops_stuck_alerts(p_now timestamptz, p_older interval)
returns table (id uuid, kind text, title text, at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select o.id, o.action, coalesce(o.data ->> 'title', ''), o.at
    from app.notify_outbox o
    where o.source = 'alert' and o.status <> 'done' and o.at <= p_now - p_older
    order by o.at, o.id
    limit 10
$$;

-- The sign-in lockout rows written since `p_since` (H6/FB-R2): the person, the IST day, the
-- count. No contact, no name.
create function app.ops_sign_in_alerts_since(p_since timestamptz)
returns table (user_id uuid, day date, failures integer, at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select a.user_id, a.day, a.failures, a.at
    from app.ops_sign_in_alerts a
    where a.at >= p_since
    order by a.at, a.user_id
$$;

------------------------------------------------------------------------------------------
-- 5. The System page (xp_app; studio people only, the API checks settings.manage)
------------------------------------------------------------------------------------------

create function app.ops_system_checks()
returns table (kind text, ok boolean, since timestamptz, checked_at timestamptz, detail text)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select c.kind, c.ok, c.since, c.checked_at, c.detail
    from app.ops_checks c
    where app.notify_context_is_studio()
    order by c.kind
$$;

create function app.ops_system_disk()
returns table (name text, at timestamptz, free_bytes bigint, total_bytes bigint)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select d.name, d.at, d.free_bytes, d.total_bytes
    from app.ops_disk_latest() d
    where app.notify_context_is_studio()
    order by d.name
$$;

create function app.ops_system_backups()
returns table (kind text, last_at timestamptz, last_ok boolean, last_ok_at timestamptz, last_bytes bigint)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select b.kind, b.last_at, b.last_ok, b.last_ok_at, b.last_bytes
    from app.ops_backup_status() b
    where app.notify_context_is_studio()
    order by b.kind
$$;

create function app.ops_system_archiver()
returns table (enabled boolean, archived_count bigint, failed_count bigint,
               last_archived_at timestamptz, last_failed_at timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select a.enabled, a.archived_count, a.failed_count, a.last_archived_at, a.last_failed_at
    from app.ops_archiver() a
    where app.notify_context_is_studio()
$$;

------------------------------------------------------------------------------------------
-- 6. Grants
------------------------------------------------------------------------------------------

revoke all on function app.ops_check_report(text, boolean, text, timestamptz) from public;
revoke all on function app.ops_disk_report(text, bigint, bigint) from public;
revoke all on function app.ops_disk_latest() from public;
revoke all on function app.ops_dead_jobs(timestamptz) from public;
revoke all on function app.ops_archiver() from public;
revoke all on function app.ops_check_since(text) from public;
revoke all on function app.ops_stuck_alerts(timestamptz, interval) from public;
revoke all on function app.ops_sign_in_alerts_since(timestamptz) from public;
revoke all on function app.ops_system_checks() from public;
revoke all on function app.ops_system_disk() from public;
revoke all on function app.ops_system_backups() from public;
revoke all on function app.ops_system_archiver() from public;

grant execute on function app.ops_check_report(text, boolean, text, timestamptz) to xp_ops;
grant execute on function app.ops_disk_report(text, bigint, bigint) to xp_ops, xp_worker;
grant execute on function app.ops_disk_latest() to xp_ops;
grant execute on function app.ops_dead_jobs(timestamptz) to xp_ops;
grant execute on function app.ops_archiver() to xp_ops;
grant execute on function app.ops_check_since(text) to xp_ops;
grant execute on function app.ops_stuck_alerts(timestamptz, interval) to xp_ops;
grant execute on function app.ops_sign_in_alerts_since(timestamptz) to xp_ops;
-- Earlier slices' functions the watchdog calls (H8's backup status, H4's burst query) and
-- Plan 7's alert entry point.
grant execute on function app.ops_backup_status() to xp_ops;
grant execute on function app.ops_record_bursts(interval, int, timestamptz) to xp_ops;
grant execute on function app.notify_raise_alert(uuid, text, text, text, text, timestamptz) to xp_ops;

grant execute on function app.ops_system_checks() to xp_app;
grant execute on function app.ops_system_disk() to xp_app;
grant execute on function app.ops_system_backups() to xp_app;
grant execute on function app.ops_system_archiver() to xp_app;
