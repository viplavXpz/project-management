//! Applies the embedded schema migrations as the schema owner (`MIGRATOR_DATABASE_URL`).
//! Idempotent: already-applied migrations are skipped. Used by the containers' one-shot
//! `migrate` service and by the browser-test setup.
//!
//! `MIGRATE_CREATE_DATABASE=1` first creates the database when it does not exist (the parallel
//! browser tests give each worker its own database). Never set in production.
//!
//! `MIGRATE_DB_MAY_BE_AHEAD=1`: the database may hold migrations of a newer release (after
//! `deploy/rollback.sh` or `deploy/backup/restore.sh`, which set `XP_MIGRATE_DB_AHEAD=1` in
//! deploy/.env; compose passes it on). Without it such a database is refused, and every service
//! that waits for `migrate` stays down (round 2, 6.4). `release.sh` always runs it strict.
//!
//! Exit 75 (EX_TEMPFAIL): a lock was not granted within `db::MIGRATION_LOCK_TIMEOUT`, or Postgres
//! cancelled the migration to break a deadlock; nothing of that migration was applied, and running
//! it again is safe (`release.sh` does, up to 3 times).

use std::process::ExitCode;

use sqlx::migrate::MigrateDatabase;

#[tokio::main]
async fn main() -> ExitCode {
    let Ok(url) = std::env::var("MIGRATOR_DATABASE_URL") else {
        eprintln!("MIGRATOR_DATABASE_URL is not set");
        return ExitCode::FAILURE;
    };
    if std::env::var("MIGRATE_CREATE_DATABASE").as_deref() == Ok("1") {
        match sqlx::Postgres::database_exists(&url).await {
            Ok(true) => {}
            Ok(false) => {
                if let Err(e) = sqlx::Postgres::create_database(&url).await {
                    eprintln!("could not create the database: {e}");
                    return ExitCode::FAILURE;
                }
            }
            Err(e) => {
                eprintln!("could not check whether the database exists: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let pool = match sqlx::PgPool::connect(&url).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("could not connect as the schema owner: {e}");
            return ExitCode::FAILURE;
        }
    };
    let ahead = std::env::var("MIGRATE_DB_MAY_BE_AHEAD").as_deref() == Ok("1");
    if ahead {
        println!("the database may be ahead of this release: migrations it does not know are kept");
    }
    match db::migrate_with(&pool, ahead).await {
        Ok(()) => {
            println!("migrations are up to date");
            ExitCode::SUCCESS
        }
        Err(e) if db::is_lock_timeout(&e) => {
            eprintln!(
                "migration failed: a lock was not granted within {} (55P03, another session holds it), or a deadlock with another session (40P01); nothing of that migration was applied, run it again: {e}",
                db::MIGRATION_LOCK_TIMEOUT
            );
            ExitCode::from(75)
        }
        Err(e) => {
            eprintln!("migration failed: {e}");
            ExitCode::FAILURE
        }
    }
}
