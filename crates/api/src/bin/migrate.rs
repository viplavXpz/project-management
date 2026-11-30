//! Applies the embedded schema migrations as the schema owner (`MIGRATOR_DATABASE_URL`).
//! Idempotent: already-applied migrations are skipped. Used by the containers' one-shot
//! `migrate` service and by the browser-test setup.
//!
//! `MIGRATE_CREATE_DATABASE=1` first creates the database when it does not exist (the parallel
//! browser tests give each worker its own database). Never set in production.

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
    match db::migrate(&pool).await {
        Ok(()) => {
            println!("migrations are up to date");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("migration failed: {e}");
            ExitCode::FAILURE
        }
    }
}
