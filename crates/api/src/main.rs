use std::{net::SocketAddr, process::ExitCode, sync::Arc};

use api::{AppState, Config, build_app, config::EmailProvider, config::WhatsAppProvider};
use auth::google::{GoogleVerifier, GoogleVerifierConfig, IdTokenVerifier, UnconfiguredVerifier};
use domain::clock::SystemClock;
use providers::{
    CaptureEmail, EmailSender, FakeWhatsApp, MetaCloudWhatsApp, MetaConfig, SesEmail,
    WhatsAppSender,
};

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
    // Config::from_env refuses EMAIL_PROVIDER=ses / WHATSAPP_PROVIDER=meta without their settings.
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

    // Runtime xp_app pool; every released connection runs `RESET app.user_id`.
    let db = db::pool::app_pool_options(10)
        .connect(&config.app_database_url)
        .await?;
    let state = AppState {
        db,
        config: Arc::new(config),
        clock: Arc::new(SystemClock),
        email,
        whatsapp,
        google,
    };
    let addr = std::env::var("BIND_ADDR").unwrap_or_else(|_| "127.0.0.1:8080".into());
    let listener = tokio::net::TcpListener::bind(&addr).await?;
    tracing::info!("listening on {addr}");
    axum::serve(
        listener,
        build_app(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
