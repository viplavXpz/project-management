//! `unreachable-tidy --dry-run` or `unreachable-tidy --apply`
//!
//! The one-off removal of the Indian landline and customer-care numbers already stored (the
//! owner, 29 Dec 2026): deletes them, picks a new main number where the main one went, and
//! deletes the leads left with no number that have no call, meeting, email or WhatsApp; the
//! others left with no number are listed, not deleted. `--dry-run` does the same work and rolls
//! it back. Prints numbers and lead ids, never a name. Safe to run again.
//!
//! Back up first, and run outside calling hours (before 09:00 or after 19:00 IST).
//!
//! Reads `APP_DATABASE_URL` (the API's own role) and works in the sales system context of the
//! studio, in one transaction.

use std::process::ExitCode;

use domain::ids::StudioId;

const USAGE: &str = "usage: unreachable-tidy --dry-run | --apply\n\
Back up first. Run outside calling hours (before 09:00 or after 19:00 IST).";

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
    match run(dry_run).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("failed, nothing was written: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(dry_run: bool) -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("APP_DATABASE_URL").map_err(|_| "APP_DATABASE_URL is not set")?;
    let pool = sqlx::PgPool::connect(&url).await?;
    let studio: Option<uuid::Uuid> = sqlx::query_scalar("select app.auth_single_studio_id()")
        .fetch_one(&pool)
        .await?;
    let studio = StudioId(studio.ok_or("no studio yet")?);
    let report = db::sales::crm::numbers::run_remove_unreachable(&pool, studio, dry_run).await?;
    println!(
        "{}",
        if dry_run {
            "dry run: nothing was written; --apply would do this"
        } else {
            "applied"
        }
    );
    for m in &report.matched {
        println!("  {}  {}  lead {}", m.e164, m.reason.as_str(), m.person);
    }
    println!("numbers matched: {}", report.matched.len());
    println!(
        "numbers: {} before, {} after",
        report.numbers.0, report.numbers.1
    );
    println!("leads: {} before, {} after", report.leads.0, report.leads.1);
    println!("new main numbers: {}", report.mains_set);
    println!(
        "leads with no number and no history, deleted: {}",
        report.deleted.len()
    );
    for id in &report.deleted {
        println!("  {id}");
    }
    println!(
        "leads with no number but with history, kept (check by hand): {}",
        report.kept.len()
    );
    for id in &report.kept {
        println!("  {id}");
    }
    Ok(())
}
