-- Adds the notifier role to an existing cluster (idempotent). Run as the Postgres superuser,
-- before the first `migrate` of Plan 7 (migration 0028 stops when xp_notifier is missing).
--
-- Production (deploy/backup/README.md, "Plan 7 upgrade"): the password is NOTIFIER_DB_PASSWORD,
-- which the postgres container already has in its environment, so it never appears on a
-- command line:
--   xp exec -T postgres sh -c 'psql -U postgres -d postgres -v ON_ERROR_STOP=1 \
--       -v notifier_pw="$NOTIFIER_DB_PASSWORD" -f -' < deploy/roles/add-notifier-role.sql
-- Dev cluster (scripts/dev-db.ps1): the fixed dev password, only when asked for explicitly:
--   psql -U postgres -v ON_ERROR_STOP=1 -v dev=1 -f deploy/roles/add-notifier-role.sql
--
-- With a password the role is created, or its password set when it exists (so a re-run after
-- a rotation, or on a cluster where the role came from a dev script, ends with the right
-- password). Without a password and without `dev=1` it stops: it never falls back silently to
-- the dev password on a production cluster.
\set ON_ERROR_STOP on
\if :{?notifier_pw}
\elif :{?dev}
\set notifier_pw xp_notifier_dev
\else
\echo 'add-notifier-role.sql: give the password with -v notifier_pw=... (or -v dev=1 on a dev cluster)'
do $$ begin raise exception 'no notifier_pw given' using errcode = 'P0001'; end $$;
\endif
select length(:'notifier_pw') = 0 as empty_pw \gset
\if :empty_pw
\echo 'add-notifier-role.sql: the password is empty (is NOTIFIER_DB_PASSWORD set in deploy/.env?)'
do $$ begin raise exception 'empty notifier_pw' using errcode = 'P0001'; end $$;
\endif
select not exists (select 1 from pg_roles where rolname = 'xp_notifier') as missing \gset
\if :missing
create role xp_notifier login password :'notifier_pw' nosuperuser nobypassrls;
\else
alter role xp_notifier login password :'notifier_pw' nosuperuser nobypassrls;
\endif
grant xp_notifier to xp_migrator;
