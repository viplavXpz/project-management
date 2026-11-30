-- Gate review of Plan 3, worker side (W-11/O-13, B-1, W-13).
--
-- 1. Finding a file's jobs: `fail_stranded_files`, the newer-run check of a commit and the
--    request side's run numbering all look jobs up by `payload->>'file_id'` or by the
--    `process:{file}:N` key; without an index each lookup scans the whole queue.
-- 2. Job retention: the worker deletes finished jobs after a while (succeeded and cancelled
--    after 30 days, failed and dead after 90), so the queue does not grow without bound. It
--    may delete only finished rows; queued and running ones are never touched.

create index jobs_file_idx on app.jobs (studio_id, (payload->>'file_id'))
    where payload ? 'file_id';

-- `process:{file}:%` prefix lookups (the default collation's btree cannot serve LIKE).
create index jobs_key_pattern_idx on app.jobs (studio_id, idempotency_key text_pattern_ops);

create index jobs_finished_idx on app.jobs (finished_at)
    where status in ('succeeded', 'cancelled', 'failed', 'dead');

grant delete on app.jobs to xp_worker;
create policy worker_delete on app.jobs as permissive for delete to xp_worker
    using (status in ('succeeded', 'cancelled', 'failed', 'dead'));
