-- Dev/test bootstrap. Run once as the Postgres superuser.
-- xp_migrator owns the schema and runs migrations (and #[sqlx::test] databases).
-- xp_app is the runtime role: not owner, not superuser, subject to forced RLS.
create role xp_migrator login password 'xp_migrator_dev' createdb;
create role xp_app login password 'xp_app_dev' nosuperuser nobypassrls;
grant xp_app to xp_migrator; -- lets tests run `SET ROLE xp_app`
create database xperienz owner xp_migrator;
