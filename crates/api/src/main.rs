//! The API server.
//!
//! - `api`: serve until SIGTERM or Ctrl-C, then stop accepting connections, let requests in
//!   flight finish (each bounded by `REQUEST_TIMEOUT_SECS`) and give background sends up to
//!   `SHUTDOWN_GRACE_SECS` to complete.
//! - `api healthcheck`: exit 0 when `GET /api/health` on the local server answers 200 (the
//!   container health check; the image has no curl).

use std::{process::ExitCode, sync::Arc, time::Duration};

use api::config::{EmailProvider, LogFormat, StorageProvider, WhatsAppProvider};
use api::{AppState, Config, build_app, ops};
use auth::google::{GoogleVerifier, GoogleVerifierConfig, IdTokenVerifier, UnconfiguredVerifier};
use domain::clock::SystemClock;
use providers::{
    CaptureEmail, EmailSender, FakeWhatsApp, MetaCloudWhatsApp, MetaConfig, SesEmail,
    WhatsAppSender,
};
use storage::{MemoryStore, ObjectStore, S3Store};

fn bind_addr() -> String {
    std::env::var("BIND_ADDR")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "127.0.0.1:8080".into())
}

#[tokio::main]
async fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return match ops::healthcheck(&ops::local_addr_for(&bind_addr())).await {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("healthcheck: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let format = match LogFormat::from_env() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("fatal: {e}");
            return ExitCode::FAILURE;
        }
    };
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "info,tower_http=info".into());
    match format {
        LogFormat::Text => tracing_subscriber::fmt().with_env_filter(filter).init(),
        LogFormat::Json => tracing_subscriber::fmt()
            .json()
            .flatten_event(true)
            .with_current_span(true)
            .with_span_list(false)
            .with_env_filter(filter)
            .init(),
    }
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("fatal: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    // Config::from_env refuses EMAIL_PROVIDER=ses / WHATSAPP_PROVIDER=meta without their
    // settings, and the capture/fake providers on a public origin (unless ALLOW_FAKE_PROVIDERS).
    let config = Config::from_env()?;

    let email: Arc<dyn EmailSender> = match config.email_provider {
        EmailProvider::Capture => {
            tracing::warn!("EMAIL_PROVIDER=capture: emails are kept in memory, not delivered");
            let capture = CaptureEmail::new();
            #[cfg(feature = "test-endpoints")]
            api::test_support::install(&capture);
            Arc::new(capture)
        }
        EmailProvider::Ses => Arc::new(SesEmail::new(&config.ses_region, &config.ses_from).await),
    };
    let whatsapp: Arc<dyn WhatsAppSender> = match config.whatsapp_provider {
        WhatsAppProvider::Fake => {
            tracing::warn!("WHATSAPP_PROVIDER=fake: WhatsApp messages are recorded, not delivered");
            Arc::new(FakeWhatsApp::new())
        }
        WhatsAppProvider::Meta => Arc::new(MetaCloudWhatsApp::new(MetaConfig {
            base_url: "https://graph.facebook.com".into(),
            api_version: config.whatsapp_api_version.clone(),
            phone_number_id: config.whatsapp_phone_number_id.clone(),
            token: config.whatsapp_token.clone(),
            otp_template: config.whatsapp_otp_template.clone(),
            language: config.whatsapp_otp_template_language.clone(),
            invite_language: config.whatsapp_invite_template_language.clone(),
        })?),
    };

    let google: Arc<dyn IdTokenVerifier> = if config.google_configured() {
        Arc::new(GoogleVerifier::new(GoogleVerifierConfig::google(
            config.google_client_id.clone(),
            config.google_client_secret.clone(),
            config.google_redirect_uri(),
        ))?)
    } else {
        tracing::warn!(
            "GOOGLE_CLIENT_ID/GOOGLE_CLIENT_SECRET/GOOGLE_WORKSPACE_DOMAIN not set: staff sign-in is disabled"
        );
        Arc::new(UnconfiguredVerifier)
    };

    // Config::from_env refuses missing STORAGE_* values for s3, and memory storage on a
    // non-local origin.
    let storage: Arc<dyn ObjectStore> = match config.storage_provider {
        StorageProvider::Memory => {
            tracing::warn!(
                "STORAGE_PROVIDER=memory: uploads are kept in memory and lost on restart"
            );
            Arc::new(MemoryStore::new())
        }
        StorageProvider::S3 => Arc::new(S3Store::new(&config.s3_config()).await?),
    };

    // Runtime xp_app pool; every released connection runs `RESET app.user_id`.
    let db = db::pool::app_pool_options(config.db_pool_size)
        .connect(&config.app_database_url)
        .await?;
    let grace = Duration::from_secs(config.shutdown_grace_secs);
    // Plan 7 (S6): the live hub; stopped when shutdown starts, so open streams end and the
    // graceful shutdown can finish.
    let live = api::live::Hub::new(db.clone());
    let state = AppState {
        live: live.clone(),
        db: db.clone(),
        config: Arc::new(config),
        clock: Arc::new(SystemClock),
        email,
        whatsapp,
        google,
        storage,
        sales: Arc::new(api::sales_deps::SalesDeps::from_env()),
        assistant: assistant_deps(),
    };
    let addr = bind_addr();
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("listening on {addr}");
    // Waiting shares and guest access; a run cut off by a stop leaves everything as it was.
    let runner = tokio::spawn(api::share_runner::run(state.clone()));
    // Sales CRM: the sales job pool (its own table). A stop ends its claiming at once; the jobs
    // running then get the grace period (alongside the requests in flight) and the rest are
    // given back, not left leased for 6 minutes (round 5, 9.6).
    let (stop_jobs, jobs_stop) = tokio::sync::watch::channel(false);
    let sales_jobs = tokio::spawn(api::sales_jobs::run(state.clone(), jobs_stop, grace));
    let shutdown = async move {
        ops::shutdown_signal().await;
        live.stop();
        let _ = stop_jobs.send(true);
    };
    ops::serve(listener, build_app(state), shutdown).await?;
    runner.abort();
    // The sales jobs' wait is bounded by `grace` from the signal (the margin covers giving back
    // their leases); it runs alongside the background sends' drain, so a stop still fits in
    // REQUEST_TIMEOUT_SECS + SHUTDOWN_GRACE_SECS.
    let jobs_abort = sales_jobs.abort_handle();
    let jobs = async {
        if tokio::time::timeout(grace + Duration::from_secs(2), sales_jobs)
            .await
            .is_err()
        {
            tracing::warn!("sales jobs did not stop in time; abandoning them");
            jobs_abort.abort();
        }
    };
    let sends = async {
        let pending = ops::background().running();
        if pending > 0 {
            tracing::info!(pending, "waiting for background sends");
            if !ops::background().drain(grace).await {
                tracing::warn!(
                    pending = ops::background().running(),
                    "background sends still running at shutdown; abandoning them"
                );
            }
        }
    };
    tokio::join!(jobs, sends);
    db.close().await;
    tracing::info!("stopped");
    Ok(())
}

/// The AI helper's model: Gemini when `GEMINI_API_KEY` is set; without it every chat says the
/// helper is not set up. A test build (feature `test-endpoints`) always runs on the scripted fake
/// instead, so no browser test calls Google.
fn assistant_deps() -> Arc<api::state::AssistantDeps> {
    #[cfg(feature = "test-endpoints")]
    return api::state::AssistantDeps::new(api::test_support_assistant::fake());
    #[cfg(not(feature = "test-endpoints"))]
    match providers::gemini::GeminiHttp::from_env() {
        Some(gemini) => api::state::AssistantDeps::new(Arc::new(gemini)),
        None => api::state::AssistantDeps::not_configured(),
    }
}
