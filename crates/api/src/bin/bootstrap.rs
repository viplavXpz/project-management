//! `bootstrap --studio-name Xperienz --admin-email you@company.com [--admin-name "Your Name"]`
//!
//! First-run setup, run as the schema owner: applies the migrations, creates the studio, seeds
//! the built-in roles and invites the first Admin (who then signs in with Google). Safe to run
//! again. Reads `MIGRATOR_DATABASE_URL` and (optionally) `GOOGLE_WORKSPACE_DOMAIN`.

use std::process::ExitCode;

use api::bootstrap::{BootstrapOptions, Outcome, run};
use chrono::Utc;

const USAGE: &str =
    "usage: bootstrap --studio-name <name> --admin-email <email> [--admin-name <name>]";

struct Args {
    studio_name: String,
    admin_email: String,
    admin_name: String,
}

fn parse_args(args: impl Iterator<Item = String>) -> Result<Args, String> {
    let (mut studio_name, mut admin_email, mut admin_name) = (None, None, None);
    let mut args = args;
    while let Some(flag) = args.next() {
        let slot = match flag.as_str() {
            "--studio-name" => &mut studio_name,
            "--admin-email" => &mut admin_email,
            "--admin-name" => &mut admin_name,
            other => return Err(format!("unknown argument {other}")),
        };
        *slot = Some(args.next().ok_or_else(|| format!("{flag} needs a value"))?);
    }
    Ok(Args {
        studio_name: studio_name.ok_or("--studio-name is required")?,
        admin_email: admin_email.ok_or("--admin-email is required")?,
        admin_name: admin_name.unwrap_or_else(|| "Admin".to_string()),
    })
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let Ok(url) = std::env::var("MIGRATOR_DATABASE_URL") else {
        eprintln!("MIGRATOR_DATABASE_URL is not set");
        return ExitCode::FAILURE;
    };
    let domain = std::env::var("GOOGLE_WORKSPACE_DOMAIN").unwrap_or_default();

    let pool = match sqlx::PgPool::connect(&url).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("could not connect as the schema owner: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = db::migrate(&pool).await {
        eprintln!("migration failed: {e}");
        return ExitCode::FAILURE;
    }
    let opts = BootstrapOptions {
        studio_name: &args.studio_name,
        admin_email: &args.admin_email,
        admin_name: &args.admin_name,
        workspace_domain: (!domain.is_empty()).then_some(domain.as_str()),
    };
    match run(&pool, &opts, Utc::now()).await {
        Ok(Outcome::Created { .. }) => {
            println!(
                "Studio ready. {} has been invited as the first Admin: they can now sign in with Google.",
                args.admin_email
            );
            ExitCode::SUCCESS
        }
        Ok(Outcome::AlreadyBootstrapped) => {
            println!("Already set up: nothing changed.");
            ExitCode::SUCCESS
        }
        Ok(Outcome::InvitationRefreshed) => {
            println!("The first Admin's invitation had expired: a new one was issued.");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("bootstrap failed: {e}");
            ExitCode::FAILURE
        }
    }
}
