-- Adds the watchdog role (xp_ops, Plan 8 H7) to an existing cluster (idempotent). Run as the Postgres superuser,
-- before the first `migrate` of migration 0031 (it stops when xp_ops is missing).
--
-- Production (docs/operations/alerts.md, "Setting it up"): the password is WATCHDOG_DB_PASSWORD,
-- which the postgres container already has in its environment, so it never appears on a
-- command line:
--   xp exec -T postgres sh -c 'psql -U postgres -d postgres -v ON_ERROR_STOP=1 \
--       -v ops_pw="$WATCHDOG_DB_PASSWORD" -f -' < deploy/roles/add-ops-role.sql
-- Dev cluster (scripts/dev-db.ps1): the fixed dev password, only when asked for explicitly:
--   psql -U postgres -v ON_ERROR_STOP=1 -v dev=1 -f deploy/roles/add-ops-role.sql
--
-- With a password the role is created, or its password set when it exists (so a re-run after
-- a rotation, or on a cluster where the role came from a dev script, ends with the right
-- password). Without a password and without `dev=1` it stops: it never falls back silently to
-- the dev password on a production cluster.
\set ON_ERROR_STOP on
\if :{?ops_pw}
\elif :{?dev}
\set ops_pw xp_ops_dev
\else
\echo 'add-ops-role.sql: give the password with -v ops_pw=... (or -v dev=1 on a dev cluster)'
do $$ begin raise exception 'no ops_pw given' using errcode = 'P0001'; end $$;
\endif
select length(:'ops_pw') = 0 as empty_pw \gset
\if :empty_pw
\echo 'add-ops-role.sql: the password is empty (is WATCHDOG_DB_PASSWORD set in deploy/.env?)'
do $$ begin raise exception 'empty ops_pw' using errcode = 'P0001'; end $$;
\endif
select not exists (select 1 from pg_roles where rolname = 'xp_ops') as missing \gset
\if :missing
create role xp_ops login password :'ops_pw' nosuperuser nobypassrls;
\else
alter role xp_ops login password :'ops_pw' nosuperuser nobypassrls;
\endif
grant xp_ops to xp_migrator;
