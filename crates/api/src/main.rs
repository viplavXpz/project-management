use std::{process::ExitCode, sync::Arc};

use api::{AppState, Config, build_app, config::EmailProvider, config::WhatsAppProvider};
use domain::clock::SystemClock;
use providers::{CaptureEmail, FakeWhatsApp};
use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info,tower_http=info".into()),
        )
        .init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("fatal: {e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::from_env()?;
    // Real SES / Meta senders arrive with the OTP task; until then only the
    // capture/fake providers exist, so refuse to start with anything else.
    if config.email_provider != EmailProvider::Capture
        || config.whatsapp_provider != WhatsAppProvider::Fake
    {
        return Err(
            "only EMAIL_PROVIDER=capture and WHATSAPP_PROVIDER=fake are supported yet".into(),
        );
    }
    let db = PgPoolOptions::new()
        .max_connections(10)
        .connect(&config.app_database_url)
        .await?;
    let state = AppState {
        db,
        config: Arc::new(config),
        clock: Arc::new(SystemClock),
        email: Arc::new(CaptureEmail::new()),
        whatsapp: Arc::new(FakeWhatsApp::new()),
    };
    let addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("listening on {addr}");
    axum::serve(listener, build_app(state)).await?;
    Ok(())
}
