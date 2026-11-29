-- Adds the media worker role to an existing cluster (idempotent). Run as the Postgres superuser:
--   psql -v worker_pw='...' -f deploy/roles/add-worker-role.sql   (dev default: xp_worker_dev)
\if :{?worker_pw}
\else
\set worker_pw xp_worker_dev
\endif
select not exists (select 1 from pg_roles where rolname = 'xp_worker') as missing \gset
\if :missing
create role xp_worker login password :'worker_pw' nosuperuser nobypassrls;
\endif
grant xp_worker to xp_migrator;
