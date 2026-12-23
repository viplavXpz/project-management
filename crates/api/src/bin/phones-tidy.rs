//! `phones-tidy --dry-run` or `phones-tidy --apply`
//!
//! The one-off tidy of the sales numbers stored before migration 0137 (the owner, 23 Dec 2026):
//! classifies every number with the phone plan (landlines, toll-free, shared-cost and premium
//! numbers, and the numbers known to be a company's, are kept but not usable), moves the main
//! number off them, and closes the open leads left with no number to call as NNF ("No mobile
//! number to call", with a history entry). `--dry-run` writes nothing and prints what `--apply`
//! would do. Prints counts only, never a name or a number. Safe to run again: a second run
//! changes nothing.
//!
//! Run outside calling hours (before 09:00 or after 19:00 IST).
//!
//! Reads `APP_DATABASE_URL` (the API's own role) and works in the sales system context of the
//! studio, in one transaction.

use std::process::ExitCode;

use chrono::Utc;
use domain::ids::StudioId;

const USAGE: &str = "usage: phones-tidy --dry-run | --apply\n\
Run outside calling hours (before 09:00 or after 19:00 IST).\n\
Check \"numbers hidden because they equal the company's phone\" on the dry run before --apply.";

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dry_run = match args.as_slice() {
        [a] if a == "--dry-run" => true,
        [a] if a == "--apply" => false,
        [a] if a == "--help" || a == "-h" => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let Ok(url) = std::env::var("APP_DATABASE_URL") else {
        eprintln!("APP_DATABASE_URL is not set");
        return ExitCode::FAILURE;
    };
    let pool = match sqlx::PgPool::connect(&url).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("could not connect: {e}");
            return ExitCode::FAILURE;
        }
    };
    let studio: Option<uuid::Uuid> = match sqlx::query_scalar("select app.auth_single_studio_id()")
        .fetch_one(&pool)
        .await
    {
        Ok(s) => s,
        Err(e) => {
            eprintln!("could not find the studio: {e}");
            return ExitCode::FAILURE;
        }
    };
    let Some(studio) = studio.map(StudioId) else {
        eprintln!("no studio yet: nothing to tidy");
        return ExitCode::SUCCESS;
    };
    let counts = db::sales::with_system(&pool, studio, async |c| {
        db::sales::crm::numbers::tidy(c, studio, dry_run, Utc::now()).await
    })
    .await;
    match counts {
        Ok(counts) => {
            println!(
                "{}",
                if dry_run {
                    "dry run: nothing was written; --apply would do this"
                } else {
                    "applied"
                }
            );
            for line in counts.lines() {
                println!("{line}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("the tidy failed and wrote nothing: {e}");
            ExitCode::FAILURE
        }
    }
}
