//! `watchdog`: the monitoring service (Plan 8 H7). See `api::watchdog`.
//!
//! - `watchdog`: run until SIGTERM or Ctrl-C.
//! - `watchdog healthcheck`: exit 0 when the last round finished less than three minutes ago
//!   (the container health check).

use std::process::ExitCode;
use std::sync::Arc;

use api::watchdog::{self, WatchdogConfig};
use providers::{CaptureEmail, EmailSender, SesEmail};
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return match watchdog::healthcheck() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("healthcheck: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    if std::env::var("LOG_FORMAT").as_deref() == Ok("json") {
        tracing_subscriber::fmt()
            .json()
            .with_env_filter(filter)
            .init();
    } else {
        tracing_subscriber::fmt().with_env_filter(filter).init();
    }
    let cfg = match WatchdogConfig::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("watchdog: {e}");
            return ExitCode::FAILURE;
        }
    };
    tracing::info!(?cfg, "starting");
    let region = std::env::var("SES_REGION").unwrap_or_default();
    let from = std::env::var("SES_FROM").unwrap_or_default();
    let email: Arc<dyn EmailSender> = match std::env::var("EMAIL_PROVIDER").as_deref() {
        Ok("ses") if !region.trim().is_empty() && !from.trim().is_empty() => {
            Arc::new(SesEmail::new(region.trim(), from.trim()).await)
        }
        _ => {
            if !cfg.fallback_to.is_empty() {
                tracing::warn!(
                    "EMAIL_PROVIDER is not ses (or SES_REGION / SES_FROM are missing): the fallback email is not delivered"
                );
            }
            Arc::new(CaptureEmail::new())
        }
    };
    let shutdown = CancellationToken::new();
    tokio::spawn(stop_on_signal(shutdown.clone()));
    match watchdog::run(cfg, email, shutdown).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("watchdog: {e}");
            ExitCode::FAILURE
        }
    }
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
    shutdown.cancel();
}
