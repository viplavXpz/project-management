-- The checks the restore drill runs on a restored database (Plan 8 H8; deploy/backup/drill.sh).
-- One line per fact, `name|value`, so the script can show and compare them. Read-only except
-- the last statement, which re-applies the recorded erasures and note redactions (the same call
-- restore.sh makes) and so proves it works on a restored database.
\pset tuples_only on
\pset format unaligned
\set ON_ERROR_STOP on

select 'migration_version|' || coalesce(max(version)::text, 'none')
from _sqlx_migrations
where success;

-- Row counts of the tables a loss would hurt most (a table the migrations have not created yet
-- is reported as "absent", not an error).
select 'count|' || t || '|' ||
       case when to_regclass(t) is null then 'absent'
            else (xpath('/row/c/text()', query_to_xml(format('select count(*) as c from %s', t), false, true, '')))[1]::text
       end
from unnest(array[
    'app.studios', 'app.users', 'app.projects', 'app.milestones', 'app.versions', 'app.files',
    'app.comments', 'app.on_behalf_records', 'app.project_history', 'app.audit_events',
    'app.privacy_requests'
]) as t;

-- The newest audit event: how recent the restored state is.
select 'newest_audit|' || coalesce(max(at)::text, 'none') from app.audit_events;

-- Recorded erasures and redactions replayed on the restored data (idempotent).
select 'privacy_reapplied|' || app.privacy_reapply();
