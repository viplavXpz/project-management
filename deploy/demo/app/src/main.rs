//! The demo stack's server (deploy/demo). It runs the product's own API and notifier code with:
//!
//! - every email and WhatsApp message appended to `/capture/messages.jsonl` instead of sent
//!   (the demo door's "Messages" view reads it);
//! - Google sign-in replaced by [`DemoGoogle`], so staff accept their invitations through the real
//!   callback without Google;
//! - the `test-endpoints` feature (the door signs in with `POST /api/test/sign-in-as`).
//!
//! It refuses to start on anything but a localhost origin.
//!
//! `xp-demo api | healthcheck | notifier | notifier-healthcheck | migrate | bootstrap <email> <name> | bucket <origin>`

use std::io::Write;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use api::{AppState, Config, build_app, ops};
use async_trait::async_trait;
use auth::google::{GoogleError, IdClaims, IdTokenVerifier};
use domain::clock::{Clock, SystemClock};
use notify::config::NotifierConfig;
use notify::senders::{Pacer, Senders};
use providers::{EmailMessage, EmailSender, ProviderError, ProviderMessageId, TemplateMessage, WhatsAppSender};
use axum::{Json, Router, http::StatusCode, routing::{get, post}};
use serde_json::{Value, json};
use storage::{ObjectStore, S3Store};

type Res<T> = Result<T, Box<dyn std::error::Error>>;

const FILE: &str = "/capture/messages.jsonl";
static LOCK: Mutex<u64> = Mutex::new(0);

/// Append one line. Both containers write with O_APPEND, one write call per line.
fn keep(v: Value) -> Result<ProviderMessageId, ProviderError> {
    let mut n = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    *n += 1;
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(FILE)
        .and_then(|mut f| f.write_all(format!("{v}\n").as_bytes()))
        .map_err(|e| ProviderError::Rejected(format!("demo capture: {e}")))?;
    Ok(ProviderMessageId(format!("demo-{}-{n}", std::process::id())))
}

#[derive(Clone)]
struct Capture;

#[async_trait]
impl EmailSender for Capture {
    async fn send(&self, m: EmailMessage) -> Result<ProviderMessageId, ProviderError> {
        keep(json!({ "at": SystemClock.now(), "kind": "email", "to": m.to, "subject": m.subject,
            "text": m.text, "html": m.html, "reply_to": m.reply_to }))
    }
}

/// The message as the person would read it: the approved template's text with its parameters.
fn whatsapp_text(template: &str, body: &[String]) -> Option<String> {
    use domain::notify::templates::{PROJECT_INVITATION, get};
    let mut s = match template {
        // Not notifications: the bodies of docs/operations/whatsapp-templates.md and Meta's own.
        "xp_sign_in_code" => "{{1}} is your verification code.",
        "xp_invitation" => "{{1}} invited you to the Xperienz studio portal. Open {{2}} and sign in with this phone number.",
        t if t == PROJECT_INVITATION.name => PROJECT_INVITATION.body,
        t => get(t)?.body,
    }
    .to_string();
    for (i, v) in body.iter().enumerate() {
        s = s.replace(&format!("{{{{{}}}}}", i + 1), v);
    }
    Some(s)
}

#[async_trait]
impl WhatsAppSender for Capture {
    async fn send_template(&self, to: &str, template: &str, params: Vec<String>) -> Result<ProviderMessageId, ProviderError> {
        keep(json!({ "at": SystemClock.now(), "kind": "whatsapp", "to": to, "template": template,
            "text": whatsapp_text(template, &params), "params": params }))
    }
    async fn send_message(&self, m: &TemplateMessage) -> Result<ProviderMessageId, ProviderError> {
        keep(json!({ "at": SystemClock.now(), "kind": "whatsapp", "to": m.to_e164, "template": m.template,
            "text": whatsapp_text(&m.template, &m.body), "params": m.body,
            // The template's "Open" button.
            "link": m.url_suffix.as_ref().map(|s| if m.template == domain::notify::templates::PROJECT_INVITATION.name { format!("/projects/{s}") } else { format!("/n/{s}") }) }))
    }
}

/// The "authorization code" is `<nonce>.<email>`: the demo's seed takes the nonce from the
/// redirect of `/api/auth/google/start` and calls the real callback. No Google involved.
struct DemoGoogle {
    client_id: String,
    domain: String,
}

#[async_trait]
impl IdTokenVerifier for DemoGoogle {
    async fn verify_code(&self, code: &str, _pkce: &str) -> Result<IdClaims, GoogleError> {
        let (nonce, email) = code.split_once('.').ok_or(GoogleError::NotConfigured)?;
        let now = SystemClock.now().timestamp();
        serde_json::from_value(json!({
            "iss": "https://accounts.google.com", "aud": self.client_id, "exp": now + 600,
            "iat": now - 1, "nonce": nonce, "sub": format!("demo-{email}"), "email": email,
            "email_verified": true, "hd": self.domain,
        }))
        .map_err(|_| GoogleError::NotConfigured)
    }
}

fn local_only(origin: &str) -> Res<()> {
    if api::test_support::allowed_origin(origin) {
        Ok(())
    } else {
        Err(format!("the demo server only runs on a localhost origin, not {origin}").into())
    }
}

fn bind_addr() -> String {
    std::env::var("BIND_ADDR").unwrap_or_else(|_| "0.0.0.0:8080".into())
}

/// The notices that wait for an Undo, for the end of quiet hours, or for the notifier's next pass.
const WAITING: &str = "select (select count(*) from app.notify_outbox where status <> 'done') \
     + (select count(*) from app.notify_sends where status in ('held', 'queued', 'sending'))";

fn oops(e: impl std::fmt::Display) -> StatusCode {
    tracing::error!("deliver now: {e}");
    StatusCode::INTERNAL_SERVER_ERROR
}

async fn waiting() -> Result<Json<Value>, StatusCode> {
    let db = owner().await.map_err(oops)?;
    let n: i64 = sqlx::query_scalar(WAITING).fetch_one(&db).await.map_err(oops)?;
    db.close().await;
    Ok(Json(json!({ "waiting": n })))
}

/// `POST /api/demo/deliver`: at night everybody is briefly in a time zone where it is day, so the
/// real notifier sends what its quiet hours hold; then the people's own time zones come back.
async fn deliver() -> Result<Json<Value>, StatusCode> {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    let db = owner().await.map_err(oops)?;
    let before: i64 = sqlx::query_scalar(WAITING).fetch_one(&db).await.map_err(oops)?;
    let mut left = before;
    if before > 0 {
        let minute = (SystemClock.now().timestamp() / 60 + 330) % 1440;
        let zone = match minute {
            540..1260 => "Asia/Kolkata",
            1260.. | ..31 => "UTC",
            _ => "Pacific/Kiritimati",
        };
        let own: Vec<(sqlx::types::Uuid, Option<String>, Option<String>)> = sqlx::query_as("select user_id, time_zone, time_zone_source from app.notify_profiles")
            .fetch_all(&db).await.map_err(oops)?;
        sqlx::query("insert into app.notify_profiles (user_id, studio_id, time_zone, time_zone_source) select id, studio_id, $1, 'browser' from app.users \
             on conflict (user_id) do update set time_zone = excluded.time_zone, time_zone_source = excluded.time_zone_source")
            .bind(zone).execute(&db).await.map_err(oops)?;
        for _ in 0..50 {
            for q in ["update app.notify_outbox set at = at - interval '31 seconds' where status = 'pending' and at > now() - interval '31 seconds'",
                "update app.notify_sends set send_after = now() where status in ('held', 'queued') and send_after > now()"] {
                let _ = sqlx::query(q).execute(&db).await;
            }
            left = sqlx::query_scalar(WAITING).fetch_one(&db).await.unwrap_or(left);
            if left == 0 { break; }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        sqlx::query("update app.notify_profiles set time_zone = null, time_zone_source = null").execute(&db).await.map_err(oops)?;
        for (user, tz, source) in own {
            sqlx::query("update app.notify_profiles set time_zone = $2, time_zone_source = $3 where user_id = $1")
                .bind(user).bind(tz).bind(source).execute(&db).await.map_err(oops)?;
        }
    }
    db.close().await;
    Ok(Json(json!({ "delivered": before - left, "waiting": left })))
}

async fn run_api() -> Res<()> {
    let config = Config::from_env()?;
    local_only(&config.app_origin)?;
    let storage: Arc<dyn ObjectStore> = Arc::new(S3Store::new(&config.s3_config()).await?);
    let db = db::pool::app_pool_options(config.db_pool_size)
        .connect(&config.app_database_url)
        .await?;
    let live = api::live::Hub::new(db.clone());
    let google = DemoGoogle {
        client_id: config.google_client_id.clone(),
        domain: config.google_workspace_domain.clone(),
    };
    let state = AppState {
        live: live.clone(),
        db: db.clone(),
        config: Arc::new(config),
        clock: Arc::new(SystemClock),
        email: Arc::new(Capture),
        whatsapp: Arc::new(Capture),
        google: Arc::new(google),
        storage,
    };
    let listener = tokio::net::TcpListener::bind(bind_addr()).await?;
    tracing::info!("demo api listening on {}", bind_addr());
    let shutdown = async move {
        ops::shutdown_signal().await;
        live.stop();
    };
    // Outside the product's request time limit; only this page's own requests (a custom door, localhost).
    let app = build_app(state).merge(
        Router::new().route("/api/demo/waiting", get(waiting)).route("/api/demo/deliver", post(deliver)),
    );
    ops::serve(listener, app, shutdown).await?;
    ops::background().drain(Duration::from_secs(5)).await;
    db.close().await;
    Ok(())
}

/// The product's watchdog, with the capture instead of its fallback email.
async fn run_watchdog() -> Res<()> {
    let cfg = api::watchdog::WatchdogConfig::from_env()?;
    let stop = tokio_util::sync::CancellationToken::new();
    let s = stop.clone();
    tokio::spawn(async move {
        ops::shutdown_signal().await;
        s.cancel();
    });
    api::watchdog::run(cfg, Arc::new(Capture), stop).await?;
    Ok(())
}

async fn run_notifier() -> Res<()> {
    let cfg = NotifierConfig::from_env()?;
    local_only(&cfg.app_origin)?;
    let senders = Senders {
        email: Arc::new(Capture),
        whatsapp: Arc::new(Capture),
        email_live: cfg.email_live,
        whatsapp_live: cfg.whatsapp_live,
        stand_in_email: false,
        stand_in_whatsapp: false,
        pacer: Pacer::default(),
    };
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let stop = tokio_util::sync::CancellationToken::new();
    let s = stop.clone();
    tokio::spawn(async move {
        ops::shutdown_signal().await;
        s.cancel();
    });
    notify::runner::run(cfg, senders, clock, stop).await?;
    Ok(())
}

fn notifier_health() -> Res<()> {
    let cfg = NotifierConfig::from_env()?;
    let age = std::fs::metadata(&cfg.heartbeat_file)?.modified()?.elapsed()?;
    if age > Duration::from_secs(90) {
        return Err(format!("heartbeat is {} s old", age.as_secs()).into());
    }
    Ok(())
}

async fn owner() -> Res<sqlx::PgPool> {
    Ok(sqlx::PgPool::connect(&std::env::var("MIGRATOR_DATABASE_URL")?).await?)
}

async fn bootstrap(email: &str, name: &str) -> Res<()> {
    let pool = owner().await?;
    db::migrate(&pool).await?;
    let domain = std::env::var("GOOGLE_WORKSPACE_DOMAIN").unwrap_or_default();
    let opts = api::bootstrap::BootstrapOptions {
        studio_name: "Xperienz",
        admin_email: email,
        admin_name: name,
        workspace_domain: (!domain.is_empty()).then_some(domain.as_str()),
    };
    api::bootstrap::run(&pool, &opts, SystemClock.now()).await?;
    println!("studio ready");
    Ok(())
}

/// CORS and lifecycle rules of the demo's bucket (Garage's CLI has no command for them).
async fn bucket(origin: &str) -> Res<()> {
    local_only(origin)?;
    let env = |k: &str| std::env::var(k);
    let config = storage::S3Config {
        endpoint: env("STORAGE_ENDPOINT")?,
        public_endpoint: env("STORAGE_PUBLIC_ENDPOINT")?,
        region: env("STORAGE_REGION")?,
        bucket: env("STORAGE_BUCKET")?,
        access_key_id: env("STORAGE_ACCESS_KEY_ID")?,
        secret_access_key: env("STORAGE_SECRET_ACCESS_KEY")?,
        path_style: true,
    };
    S3Store::new(&config).await?.ensure_bucket_dev(&[origin]).await?;
    println!("bucket ready");
    Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done: Res<()> = match args.as_slice() {
        ["api"] => run_api().await,
        ["healthcheck"] => ops::healthcheck(&ops::local_addr_for(&bind_addr())).await.map_err(Into::into),
        ["notifier"] => run_notifier().await,
        ["watchdog"] => run_watchdog().await,
        ["watchdog-healthcheck"] => api::watchdog::healthcheck().map_err(Into::into),
        ["notifier-healthcheck"] => notifier_health(),
        ["migrate"] => async { Ok(db::migrate(&owner().await?).await?) }.await,
        ["bucket", origin] => bucket(origin).await,
        ["bootstrap", email, name] => bootstrap(email, name).await,
        _ => Err("usage: xp-demo api|healthcheck|notifier|notifier-healthcheck|migrate|bootstrap <email> <name>|bucket <origin>".into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("xp-demo: {e}");
            ExitCode::FAILURE
        }
    }
}
