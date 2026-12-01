//! Plan 7 test endpoints (feature `test-endpoints`; local origins only). The browser tests run
//! no notifier service: they drain the engine in this process with the fake senders and read
//! what was "sent".
//!
//! - `POST /api/test/notify/drain {now?, scan?}`: fan out and deliver until nothing is due at `now`
//!   (default: the app clock) → `{fanout, deliver}`.
//! - `GET  /api/test/notify/sent?to=<email|+phone>` → `{emails: [...], whatsapp: [...]}`.
//! - `POST /api/test/notify/informed {user_id? | email?, phone?}`: record that the person saw
//!   the first-sign-in WhatsApp notice (S5 shows it), optionally giving them a phone, so
//!   WhatsApp may be used for them.
//!
//! The engine connects as `xp_notifier`: `NOTIFIER_DATABASE_URL`, else the owner URL with
//! `set role xp_notifier`.

use std::sync::LazyLock;

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::{get, post},
};
use chrono::{DateTime, Utc};
use notify::config::NotifierConfig;
use notify::deliver::drain as drain_engine;
use notify::senders::Senders;
use providers::{CaptureEmail, FakeWhatsApp};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use tokio::sync::OnceCell;
use uuid::Uuid;

use crate::test_support::{allowed_origin, owner_pool};
use crate::{AppState, error::ApiError};

static EMAIL: LazyLock<CaptureEmail> = LazyLock::new(CaptureEmail::new);
static WHATSAPP: LazyLock<FakeWhatsApp> = LazyLock::new(FakeWhatsApp::new);
static POOL: OnceCell<PgPool> = OnceCell::const_new();

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/test/notify/drain", post(drain))
        .route("/api/test/notify/sent", get(sent))
        .route("/api/test/notify/informed", post(informed))
}

async fn notifier_pool(state: &AppState) -> Result<&'static PgPool, ApiError> {
    if !allowed_origin(&state.config.app_origin) {
        return Err(ApiError::NotFound);
    }
    let own = std::env::var("NOTIFIER_DATABASE_URL")
        .ok()
        .filter(|u| !u.trim().is_empty());
    let owner = state.config.migrator_database_url.clone();
    POOL.get_or_try_init(|| async move {
        match own {
            Some(url) => PgPoolOptions::new().max_connections(4).connect(&url).await,
            None if !owner.is_empty() => {
                PgPoolOptions::new()
                    .max_connections(4)
                    .after_connect(|conn, _| {
                        Box::pin(async move {
                            sqlx::query("set role xp_notifier").execute(conn).await?;
                            Ok(())
                        })
                    })
                    .connect(&owner)
                    .await
            }
            None => Err(sqlx::Error::Configuration(
                "NOTIFIER_DATABASE_URL or MIGRATOR_DATABASE_URL is needed".into(),
            )),
        }
    })
    .await
    .map_err(ApiError::Db)
}

#[derive(Deserialize, Default)]
struct DrainBody {
    now: Option<DateTime<Utc>>,
    /// Run the day's reminder, digest and double-booking scans at `now` first (S4).
    #[serde(default)]
    scan: bool,
}

async fn drain(
    State(state): State<AppState>,
    body: Option<Json<DrainBody>>,
) -> Result<Json<Value>, ApiError> {
    let db = notifier_pool(&state).await?;
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let now = body.now.unwrap_or_else(|| state.clock.now());
    let cfg = NotifierConfig::for_tests(&state.config.app_origin);
    if body.scan {
        notify::runner::Scans::default()
            .run(db, &state.config.app_origin, now)
            .await;
    }
    let senders = Senders::fakes(&EMAIL, &WHATSAPP);
    let (fanout, deliver) = drain_engine(db, &senders, &cfg, now)
        .await
        .map_err(|_| ApiError::Internal("notify_drain_failed"))?;
    Ok(Json(json!({ "fanout": fanout, "deliver": deliver })))
}

#[derive(Deserialize)]
struct SentQuery {
    to: String,
}

async fn sent(
    State(state): State<AppState>,
    Query(q): Query<SentQuery>,
) -> Result<Json<Value>, ApiError> {
    if !allowed_origin(&state.config.app_origin) {
        return Err(ApiError::NotFound);
    }
    let emails: Vec<Value> = EMAIL
        .sent()
        .into_iter()
        .filter(|m| m.to.eq_ignore_ascii_case(&q.to))
        .map(|m| {
            json!({
                "to": m.to, "subject": m.subject, "text": m.text, "html": m.html,
                "from": m.from, "reply_to": m.reply_to, "configuration_set": m.configuration_set,
                "headers": m.headers,
            })
        })
        .collect();
    let whatsapp: Vec<Value> = WHATSAPP
        .messages()
        .into_iter()
        .filter(|m| m.to_e164 == q.to)
        .map(|m| {
            json!({
                "to": m.to_e164, "template": m.template, "language": m.language,
                "body": m.body, "url_suffix": m.url_suffix,
            })
        })
        .collect();
    Ok(Json(json!({ "emails": emails, "whatsapp": whatsapp })))
}

#[derive(Deserialize)]
struct InformedBody {
    user_id: Option<Uuid>,
    email: Option<String>,
    /// Also give the person this phone (E.164): the review fixture's people have none.
    phone: Option<String>,
}

async fn informed(
    State(state): State<AppState>,
    Json(b): Json<InformedBody>,
) -> Result<Json<Value>, ApiError> {
    let db = owner_pool(&state, 1).await?;
    let now = state.clock.now();
    let user: Option<(Uuid, Uuid)> = sqlx::query_as(
        "select id, studio_id from app.users \
         where id = $1 or ($2::text is not null and email::text = lower($2))",
    )
    .bind(b.user_id)
    .bind(&b.email)
    .fetch_optional(&db)
    .await?;
    let Some((user, studio)) = user else {
        return Err(ApiError::NotFound);
    };
    if let Some(phone) = &b.phone {
        sqlx::query("update app.users set phone = $2 where id = $1")
            .bind(user)
            .bind(phone)
            .execute(&db)
            .await?;
    }
    sqlx::query(
        "insert into app.notify_profiles (user_id, studio_id, whatsapp_informed_at) values ($1, $2, $3) \
         on conflict (user_id) do update set whatsapp_informed_at = excluded.whatsapp_informed_at",
    )
    .bind(user)
    .bind(studio)
    .bind(now)
    .execute(&db)
    .await?;
    sqlx::query(
        "insert into app.whatsapp_consent (studio_id, user_id, event, source, at) \
         values ($1, $2, 'informed', 'portal', $3)",
    )
    .bind(studio)
    .bind(user)
    .bind(now)
    .execute(&db)
    .await?;
    db.close().await;
    Ok(Json(json!({ "user_id": user })))
}
