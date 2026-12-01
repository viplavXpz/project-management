-- Dev/test bootstrap. Run once as the Postgres superuser.
-- xp_migrator owns the schema and runs migrations (and #[sqlx::test] databases).
-- xp_app is the runtime role: not owner, not superuser, subject to forced RLS.
create role xp_migrator login password 'xp_migrator_dev' createdb;
create role xp_app login password 'xp_app_dev' nosuperuser nobypassrls;
grant xp_app to xp_migrator; -- lets tests run `SET ROLE xp_app`
create database xperienz owner xp_migrator;
-- xp_worker is the media worker: claims jobs and records results through definer functions only.
create role xp_worker login password 'xp_worker_dev' nosuperuser nobypassrls;
grant xp_worker to xp_migrator; -- lets migrations grant to it and tests run `SET ROLE xp_worker`
-- Plan 7: xp_notifier is the notification service: reads what recipients and wording need, writes notification tables only.
create role xp_notifier login password 'xp_notifier_dev' nosuperuser nobypassrls;
grant xp_notifier to xp_migrator; -- lets migrations grant to it and tests run `SET ROLE xp_notifier`
-- Plan 8 H7: xp_ops is the watchdog: executes the ops functions only, no table rights at all.
create role xp_ops login password 'xp_ops_dev' nosuperuser nobypassrls;
grant xp_ops to xp_migrator; -- lets migrations grant to it and tests run `SET ROLE xp_ops`
