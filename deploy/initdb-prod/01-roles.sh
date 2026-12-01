#!/bin/sh
# Production database roles. Runs once, when the Postgres data directory is first created.
#
#   xp_migrator  owns the schema; used only by the one-shot `migrate`/`bootstrap` commands
#   xp_app       the runtime role: not an owner, not a superuser, subject to forced row-level security
#   xp_worker    the media worker: no table rights of its own, works through definer functions
#   xp_notifier  the notification service (Plan 7): reads for recipients and wording, writes notification tables
#   xp_ops       the watchdog (Plan 8 H7): executes the ops functions only, no table rights
#
# The passwords come from the environment (see deploy/.env.example), never from this file.
# The role names are fixed: the database guards recognise `xp_migrator` as the owner.
set -eu

psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname postgres \
	-v app_pw="$APP_DB_PASSWORD" -v mig_pw="$MIGRATOR_DB_PASSWORD" -v worker_pw="$WORKER_DB_PASSWORD" -v notifier_pw="$NOTIFIER_DB_PASSWORD" -v ops_pw="$WATCHDOG_DB_PASSWORD" <<'SQL'
create role xp_migrator login password :'mig_pw';
create role xp_app login password :'app_pw' nosuperuser nobypassrls;
grant xp_app to xp_migrator;
create role xp_worker login password :'worker_pw' nosuperuser nobypassrls;
grant xp_worker to xp_migrator;
create role xp_notifier login password :'notifier_pw' nosuperuser nobypassrls;
grant xp_notifier to xp_migrator;
create role xp_ops login password :'ops_pw' nosuperuser nobypassrls;
grant xp_ops to xp_migrator;
create database xperienz owner xp_migrator;
SQL
