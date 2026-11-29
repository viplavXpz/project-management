//! Applies the embedded schema migrations as the schema owner (`MIGRATOR_DATABASE_URL`).
//! Idempotent: already-applied migrations are skipped. Used by the containers' one-shot
//! `migrate` service and by the browser-test setup.

use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let Ok(url) = std::env::var("MIGRATOR_DATABASE_URL") else {
        eprintln!("MIGRATOR_DATABASE_URL is not set");
        return ExitCode::FAILURE;
    };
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
