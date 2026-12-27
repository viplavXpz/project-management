-- Audit of 23 Dec, A14 and A15: background work that stops or piles up now alerts someone, and
-- the Gmail mailbox check can no longer hold up the rest of the sales jobs.
--
--  1. The alert kind `queue_stuck` (appended, as notify::alerts::AlertKind::ALL).
--  2. app.sales_job_enqueue_unless_pending: enqueue only when no job of the same kind and
--     payload is queued or running (the periodic mailbox check, every 3 minutes, never piles up
--     behind a slow one).
--  3. app.sales_job_claim_lane: claim a due job of the given kinds only (`p_only`), or of every
--     other kind. The runner gives mail its own slot with it.
--  4. The watchdog's reads (xp_ops): app.ops_dead_sales_jobs (the sales jobs' dead letter) and
--     app.ops_queue_ages (the oldest waiting media job, sales job and notification).
--
-- Expand-only: new functions, and `notify_alert_kinds` replaced with one name more. The release
-- before keeps calling app.sales_job_claim and app.sales_job_enqueue, which stay as they are.
-- Re-runnable: every function is `create or replace`, and the grants repeat harmlessly. Each
-- replace waits at most 3 s for a lock, so a slow reader cannot stall the site behind this.

set local lock_timeout = '3s';

------------------------------------------------------------------------------------------
-- 1. The alert kind
------------------------------------------------------------------------------------------

create or replace function app.notify_alert_kinds() returns text[]
language sql immutable
as $$
    select array[
        'site_down', 'disk_full', 'backup_failed', 'many_decisions_recorded',
        'email_paused', 'whatsapp_limit_near', 'delivery_failing', 'many_sign_in_failures',
        'site_recovered', 'disk_low', 'backup_missing', 'jobs_dead', 'tls_expiring',
        'archiver_failing', 'notifier_stalled', 'ops_test',
        'assistant.budget',
        'queue_stuck'
    ]::text[]
$$;

------------------------------------------------------------------------------------------
-- 2. Enqueue unless one is pending
------------------------------------------------------------------------------------------

-- As app.sales_job_enqueue, but answers false (and adds nothing) while a job of the same kind
-- and the same payload is queued or running. Two callers at once are ordered by a lock on the
-- kind, so they never both add one.
create or replace function app.sales_job_enqueue_unless_pending(
    p_kind text, p_payload jsonb, p_key text, p_run_after timestamptz
) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_payload jsonb := coalesce(p_payload, '{}'::jsonb);
    v_n int;
begin
    if v_studio is null then
        raise exception 'no sales context' using errcode = '42501';
    end if;
    perform pg_advisory_xact_lock(hashtext('sales_job_pending:' || p_kind));
    if exists (
        select 1 from app.sales_jobs j
        where j.studio_id = v_studio and j.kind = p_kind and j.payload = v_payload
          and j.status in ('queued', 'running')
    ) then
        return false;
    end if;
    insert into app.sales_jobs (studio_id, kind, payload, idempotency_key, run_after, created_at, updated_at)
    values (v_studio, p_kind, v_payload, p_key, p_run_after, now(), now())
    on conflict (studio_id, idempotency_key) do nothing;
    get diagnostics v_n = row_count;
    if v_n > 0 then
        perform pg_notify('sales_jobs', '');
    end if;
    return v_n > 0;
end
$$;

------------------------------------------------------------------------------------------
-- 3. Claim within a lane
------------------------------------------------------------------------------------------

-- As app.sales_job_claim, limited to the kinds in `p_kinds` (`p_only`) or to every other kind
-- (`not p_only`).
create or replace function app.sales_job_claim_lane(
    p_now timestamptz, p_lease_secs int, p_kinds text[], p_only boolean
)
returns table (id uuid, studio_id uuid, kind text, payload jsonb, attempts int,
               max_attempts int, lease_token uuid)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
    v_lost boolean;
begin
    -- A job whose lease ran out on its last attempt is dead, not run again (any lane).
    update app.sales_jobs j
    set status = 'dead', attempts = j.attempts + 1, lease_token = null, lease_expires_at = null,
        last_error = 'the lease ran out on the last attempt', updated_at = p_now, finished_at = p_now
    where j.status = 'running' and j.lease_expires_at < p_now and j.attempts + 1 >= j.max_attempts;
    select j.id, j.status = 'running' into v_id, v_lost
    from app.sales_jobs j
    where ((j.status = 'queued' and j.run_after <= p_now)
           or (j.status = 'running' and j.lease_expires_at < p_now))
      and (j.kind = any (coalesce(p_kinds, '{}'::text[]))) = p_only
    order by j.run_after, j.id
    for update skip locked
    limit 1;
    if v_id is null then
        return;
    end if;
    return query
    update app.sales_jobs j
    set status = 'running',
        attempts = j.attempts + case when v_lost then 1 else 0 end,
        lease_token = gen_random_uuid(),
        lease_expires_at = p_now + make_interval(secs => p_lease_secs),
        updated_at = p_now
    where j.id = v_id
    returning j.id, j.studio_id, j.kind, j.payload, j.attempts, j.max_attempts, j.lease_token;
end
$$;

------------------------------------------------------------------------------------------
-- 4. The watchdog's reads
------------------------------------------------------------------------------------------

-- Sales jobs that went dead since `p_since`: how many, and the newest. No kind, ids or payload.
create or replace function app.ops_dead_sales_jobs(p_since timestamptz)
returns table (n bigint, newest timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select count(*), max(j.updated_at)
    from app.sales_jobs j
    where j.status = 'dead' and j.updated_at >= p_since
$$;

-- What waits, per queue, at `p_now`: how many items are due and not picked up, and since when
-- the oldest waits. A running item whose lease ran out (its runner died) waits since then.
--   media_jobs     app.jobs (the media workers)
--   sales_jobs     app.sales_jobs (the API's sales runner)
--   notify_outbox  events the notifier has not fanned out yet (Admin alerts left out: a
--                  waiting alert has its own, quicker check, app.ops_stuck_alerts, and the
--                  fallback email)
--   notify_sends   due emails and WhatsApp messages not sent yet; email of a studio whose
--                  notification email is paused is left out (it has its own alert)
-- One row per queue, always (zero and null when nothing waits). Counts and times only.
create or replace function app.ops_queue_ages(p_now timestamptz)
returns table (queue text, waiting bigint, oldest timestamptz)
language sql stable security definer
set search_path = app, pg_temp
as $$
    select 'media_jobs'::text, count(*),
           min(case when j.status = 'running' then j.lease_expires_at else j.run_after end)
    from app.jobs j
    where (j.status = 'queued' and j.run_after <= p_now)
       or (j.status = 'running' and j.lease_expires_at < p_now)
    union all
    select 'sales_jobs'::text, count(*),
           min(case when j.status = 'running' then j.lease_expires_at else j.run_after end)
    from app.sales_jobs j
    where (j.status = 'queued' and j.run_after <= p_now)
       or (j.status = 'running' and j.lease_expires_at < p_now)
    union all
    select 'notify_outbox'::text, count(*),
           min(case when o.status = 'leased' then o.lease_expires_at else o.at end)
    from app.notify_outbox o
    where o.source <> 'alert'
      and ((o.status = 'pending' and o.at <= p_now)
           or (o.status = 'leased' and o.lease_expires_at < p_now))
    union all
    select 'notify_sends'::text, count(*),
           min(case when s.status = 'sending' then s.lease_expires_at else s.send_after end)
    from app.notify_sends s
    where ((s.status in ('held', 'queued') and s.send_after <= p_now)
           or (s.status = 'sending' and s.lease_expires_at < p_now))
      and not (s.channel = 'email' and exists (
            select 1 from app.notify_channel_state cs
            where cs.studio_id = s.studio_id and cs.channel = 'email'
              and cs.paused_at is not null
              and (cs.resumed_at is null or cs.resumed_at < cs.paused_at)))
$$;

------------------------------------------------------------------------------------------
-- Grants
------------------------------------------------------------------------------------------

revoke all on function app.sales_job_enqueue_unless_pending(text, jsonb, text, timestamptz) from public;
revoke all on function app.sales_job_claim_lane(timestamptz, int, text[], boolean) from public;
revoke all on function app.ops_dead_sales_jobs(timestamptz) from public;
revoke all on function app.ops_queue_ages(timestamptz) from public;

grant execute on function app.sales_job_enqueue_unless_pending(text, jsonb, text, timestamptz) to xp_app;
grant execute on function app.sales_job_claim_lane(timestamptz, int, text[], boolean) to xp_app;
grant execute on function app.ops_dead_sales_jobs(timestamptz) to xp_ops;
grant execute on function app.ops_queue_ages(timestamptz) to xp_ops;
