-- Sales CRM, Wave 0 Task 3: the sales job table (its own pool inside the API, never the media
-- queue), and live access hints when a sales grant changes. (The sales live topics are in 0054.)
--
-- Jobs. Same lease rules as app.jobs: a claim moves queued -> running with a fresh lease token;
-- finishing needs that token while the job still runs (fencing); a running job whose lease
-- expired can be claimed again (a crashed or rolled-over API instance) and that counts as an
-- attempt. `for update skip locked` means two API instances never claim the same job. Every
-- time comes from the caller's clock (no now() in the rules). All access is through definer
-- functions; xp_app has no table rights.
--
-- Live. Topics sales_today, sales_inbox, sales_person, sales_calls, sales_board; audience
-- `sales_all` reaches holders of sales.see_all (the API's filter decides). Sales hints are
-- written by app.sales_live_hint, ids only.

create table app.sales_jobs (
    id               uuid primary key default uuidv7(),
    studio_id        uuid not null references app.studios (id),
    kind             text not null check (kind ~ '^[a-z_]+\.[a-z_]+$'),
    payload          jsonb not null default '{}'::jsonb,
    idempotency_key  text not null check (length(idempotency_key) between 1 and 300),
    status           text not null default 'queued'
                     check (status in ('queued', 'running', 'succeeded', 'failed', 'dead')),
    run_after        timestamptz not null,
    attempts         int not null default 0 check (attempts >= 0),
    max_attempts     int not null default 4 check (max_attempts >= 1),
    lease_token      uuid null,
    lease_expires_at timestamptz null,
    last_error       text null check (last_error is null or length(last_error) <= 2000),
    created_at       timestamptz not null,
    updated_at       timestamptz not null,
    finished_at      timestamptz null,
    unique (studio_id, idempotency_key),
    check ((status = 'running') = (lease_token is not null and lease_expires_at is not null))
);
create index sales_jobs_due_idx on app.sales_jobs (run_after) where status = 'queued';
create index sales_jobs_lease_idx on app.sales_jobs (lease_expires_at) where status = 'running';

alter table app.sales_jobs enable row level security;
alter table app.sales_jobs force row level security;
create policy owner_all on app.sales_jobs as permissive for all to xp_migrator using (true) with check (true);
-- The sales lead may read the queue (a later admin view); nobody writes it directly.
create policy app_select on app.sales_jobs as permissive for select to xp_app
    using (studio_id = (select app.sales_studio_id()) and (select app.sales_sees_all()));
grant select on app.sales_jobs to xp_app;

-- Enqueue in the caller's sales context (a user's studio, or the system context's). Returns
-- true when a job was added, false when the key was already used (the job stays as it is).
-- created_at / updated_at are bookkeeping (transaction time); the rule (run_after) is the caller's.
create function app.sales_job_enqueue(
    p_kind text, p_payload jsonb, p_key text, p_run_after timestamptz
) returns boolean
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_studio uuid := app.sales_studio_id();
    v_n int;
begin
    if v_studio is null then
        raise exception 'no sales context' using errcode = '42501';
    end if;
    insert into app.sales_jobs (studio_id, kind, payload, idempotency_key, run_after, created_at, updated_at)
    values (v_studio, p_kind, coalesce(p_payload, '{}'::jsonb), p_key, p_run_after, now(), now())
    on conflict (studio_id, idempotency_key) do nothing;
    get diagnostics v_n = row_count;
    if v_n > 0 then
        perform pg_notify('sales_jobs', '');
    end if;
    return v_n > 0;
end
$$;

-- Claim one due job: queued and due, or running with an expired lease (counted as an attempt
-- that was lost). Returns nothing when none is due.
create function app.sales_job_claim(p_now timestamptz, p_lease_secs int)
returns table (id uuid, studio_id uuid, kind text, payload jsonb, attempts int,
               max_attempts int, lease_token uuid)
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_id uuid;
    v_lost boolean;
begin
    -- A job whose lease ran out on its last attempt is dead, not run again.
    update app.sales_jobs j
    set status = 'dead', attempts = j.attempts + 1, lease_token = null, lease_expires_at = null,
        last_error = 'the lease ran out on the last attempt', updated_at = p_now, finished_at = p_now
    where j.status = 'running' and j.lease_expires_at < p_now and j.attempts + 1 >= j.max_attempts;
    select j.id, j.status = 'running' into v_id, v_lost
    from app.sales_jobs j
    where (j.status = 'queued' and j.run_after <= p_now)
       or (j.status = 'running' and j.lease_expires_at < p_now)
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

-- Delete finished jobs: succeeded ones finished before p_succeeded_before, dead ones before
-- p_dead_before. Returns how many went.
create function app.sales_job_purge(p_succeeded_before timestamptz, p_dead_before timestamptz)
returns integer
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_n integer;
begin
    delete from app.sales_jobs j
    where (j.status = 'succeeded' and j.finished_at < p_succeeded_before)
       or (j.status = 'dead' and j.finished_at < p_dead_before);
    get diagnostics v_n = row_count;
    return v_n;
end
$$;

-- Finish a claimed job (fenced by the lease token). p_outcome: 'succeeded'; 'retry' (counts an
-- attempt; requeued at p_retry_at, or dead once attempts reach max_attempts); 'dead'.
-- Returns the job's new status, or null when the lease was lost.
create function app.sales_job_finish(
    p_id uuid, p_token uuid, p_outcome text, p_error text, p_retry_at timestamptz, p_now timestamptz
) returns text
language plpgsql volatile security definer
set search_path = app, pg_temp
as $$
declare
    v_status text;
begin
    if p_outcome not in ('succeeded', 'retry', 'dead') then
        raise exception 'unknown outcome %', p_outcome using errcode = '22023';
    end if;
    update app.sales_jobs j
    set attempts = j.attempts + case when p_outcome = 'succeeded' then 0 else 1 end,
        status = case
            when p_outcome = 'succeeded' then 'succeeded'
            when p_outcome = 'dead' then 'dead'
            when j.attempts + 1 >= j.max_attempts then 'dead'
            else 'queued' end,
        run_after = case when p_outcome = 'retry' and p_retry_at is not null
                         then p_retry_at else j.run_after end,
        last_error = case when p_outcome = 'succeeded' then j.last_error
                          else left(p_error, 2000) end,
        lease_token = null,
        lease_expires_at = null,
        updated_at = p_now,
        finished_at = case
            when p_outcome = 'succeeded' or p_outcome = 'dead'
                 or j.attempts + 1 >= j.max_attempts then p_now end
    where j.id = p_id and j.status = 'running' and j.lease_token = p_token
    returning j.status into v_status;
    return v_status;
end
$$;

-- A sales grant that changes is an access change for that user (their stream re-checks).
create function app.sales_grants_live() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.live_events (studio_id, project_id, audience, user_id, topic, subject_id)
    select r.studio_id, null, 'user', r.user_id, 'access', null
    from (select * from new_rows union all select * from old_rows) r
    on conflict do nothing;
    perform pg_notify('xp_live', '');
    return null;
end
$$;
create function app.sales_grants_live_ins() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.live_events (studio_id, project_id, audience, user_id, topic, subject_id)
    select r.studio_id, null, 'user', r.user_id, 'access', null from new_rows r
    on conflict do nothing;
    perform pg_notify('xp_live', '');
    return null;
end
$$;
create function app.sales_grants_live_del() returns trigger
language plpgsql security definer
set search_path = app, pg_temp
as $$
begin
    insert into app.live_events (studio_id, project_id, audience, user_id, topic, subject_id)
    select r.studio_id, null, 'user', r.user_id, 'access', null from old_rows r
    on conflict do nothing;
    perform pg_notify('xp_live', '');
    return null;
end
$$;
create trigger sales_grants_live_ins after insert on app.sales_grants
    referencing new table as new_rows
    for each statement execute function app.sales_grants_live_ins();
create trigger sales_grants_live_upd after update on app.sales_grants
    referencing old table as old_rows new table as new_rows
    for each statement execute function app.sales_grants_live();
create trigger sales_grants_live_del after delete on app.sales_grants
    referencing old table as old_rows
    for each statement execute function app.sales_grants_live_del();

revoke all on function app.sales_job_enqueue(text, jsonb, text, timestamptz) from public;
revoke all on function app.sales_job_claim(timestamptz, int) from public;
revoke all on function app.sales_job_purge(timestamptz, timestamptz) from public;
grant execute on function app.sales_job_purge(timestamptz, timestamptz) to xp_app;
revoke all on function app.sales_job_finish(uuid, uuid, text, text, timestamptz, timestamptz) from public;
revoke all on function app.sales_grants_live() from public;
revoke all on function app.sales_grants_live_ins() from public;
revoke all on function app.sales_grants_live_del() from public;
grant execute on function app.sales_job_enqueue(text, jsonb, text, timestamptz) to xp_app;
grant execute on function app.sales_job_claim(timestamptz, int) to xp_app;
grant execute on function app.sales_job_finish(uuid, uuid, text, text, timestamptz, timestamptz) to xp_app;
grant execute on function app.sales_grants_live() to xp_app;
grant execute on function app.sales_grants_live_ins() to xp_app;
grant execute on function app.sales_grants_live_del() to xp_app;
