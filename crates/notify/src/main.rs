//! `xp-notifier`: the notification service (Plan 7).
//!
//! - `xp-notifier [run]`: the service (fan-out, delivery, maintenance) until SIGTERM or Ctrl-C.
//! - `xp-notifier healthcheck`: exit 0 when the database answers and the heartbeat file is
//!   younger than 90 s.
//! - `xp-notifier alert --kind <k> --title <t> --detail <d> [--dedupe <key>]`: raise an admin
//!   alert (cross-plan ruling 4). When the database cannot take it, the alert is emailed
//!   directly to `ALERT_FALLBACK_EMAIL` (Plan 8 H7).

use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use domain::clock::{Clock, SystemClock};
use notify::alerts::{AdminAlert, AlertKind, RaiseOutcome, raise_or_email};
use notify::config::NotifierConfig;
use notify::runner;
use notify::senders::Senders;
use tokio_util::sync::CancellationToken;

const HEARTBEAT_MAX_AGE: Duration = Duration::from_secs(90);

#[tokio::main]
async fn main() -> ExitCode {
    let _ = dotenvy::dotenv();
    let cfg = match NotifierConfig::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("xp-notifier: {e}");
            return ExitCode::FAILURE;
        }
    };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    if cfg.log_json {
        tracing_subscriber::fmt()
            .json()
            .with_env_filter(filter)
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        None | Some("run") => run(cfg).await,
        Some("healthcheck") => healthcheck(&cfg).await,
        Some("alert") => alert(&cfg, &args[1..]).await,
        Some(other) => Err(format!(
            "unknown command {other:?} (use run, healthcheck or alert)"
        )),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xp-notifier: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cfg: NotifierConfig) -> Result<(), String> {
    tracing::info!(?cfg, "starting");
    let senders = Senders::from_config(&cfg).await?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let shutdown = CancellationToken::new();
    tokio::spawn(stop_on_signal(shutdown.clone()));
    runner::run(cfg, senders, clock, shutdown).await
}

async fn healthcheck(cfg: &NotifierConfig) -> Result<(), String> {
    let db = runner::connect(&cfg.database_url, 1).await?;
    sqlx::query("select 1")
        .execute(&db)
        .await
        .map_err(|e| format!("database: {e}"))?;
    let modified = std::fs::metadata(&cfg.heartbeat_file)
        .and_then(|m| m.modified())
        .map_err(|e| format!("heartbeat file: {e}"))?;
    let age = modified.elapsed().unwrap_or_default();
    if age > HEARTBEAT_MAX_AGE {
        return Err(format!("heartbeat is {} s old", age.as_secs()));
    }
    Ok(())
}

/// `--name value` pairs.
fn flag<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .map(String::as_str)
}

async fn alert(cfg: &NotifierConfig, args: &[String]) -> Result<(), String> {
    let kind = flag(args, "--kind").ok_or("--kind is required")?;
    let kind = AlertKind::parse(kind).ok_or_else(|| {
        let known: Vec<&str> = AlertKind::ALL.iter().map(|k| k.as_str()).collect();
        format!("unknown kind {kind:?} (one of {})", known.join(", "))
    })?;
    let title = flag(args, "--title").ok_or("--title is required")?;
    let detail = flag(args, "--detail").unwrap_or_default();
    let dedupe = flag(args, "--dedupe").map_or_else(|| kind.as_str().to_string(), str::to_string);
    // Lazy: a database that is down is the fallback's case, not a start-up error.
    let db = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(10))
        .connect_lazy(&cfg.database_url)
        .map_err(|e| format!("database: {e}"))?;
    let email: Arc<dyn providers::EmailSender> = match cfg.email_provider {
        notify::config::EmailProvider::Ses => {
            Arc::new(providers::SesEmail::new(&cfg.ses_region, &cfg.ses_notify_from).await)
        }
        notify::config::EmailProvider::Capture => Arc::new(providers::CaptureEmail::new()),
    };
    let from = (!cfg.ses_notify_from.is_empty()).then_some(cfg.ses_notify_from.as_str());
    let outcome = raise_or_email(
        &db,
        email.as_ref(),
        &cfg.alert_fallback_to,
        from,
        &AdminAlert {
            kind,
            dedupe_key: dedupe,
            title: title.to_string(),
            detail: detail.to_string(),
        },
        SystemClock.now(),
    )
    .await?;
    println!(
        "{}",
        match outcome {
            RaiseOutcome::Raised => "raised".to_string(),
            RaiseOutcome::Deduped => "deduped (same key within 6 hours)".to_string(),
            RaiseOutcome::Emailed(n) =>
                format!("database unavailable: emailed {n} fallback address(es) directly"),
        }
    );
    Ok(())
}

async fn stop_on_signal(shutdown: CancellationToken) {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = term.recv() => {}
                    _ = tokio::signal::ctrl_c() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
    tracing::info!("stop requested");
    shutdown.cancel();
}
