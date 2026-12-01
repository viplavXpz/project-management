//! Plan 7 S3 test endpoints (feature `test-endpoints`; local origins only), for the admin
//! notification page and one-click unsubscribe specs.
//!
//! - `POST /api/test/notify/pause-email {reason?}`: notification email is paused, as the rate
//!   guard would (no alert is raised).
//! - `POST /api/test/ops/report {checks?, disks?, backups?}` (Plan 8 H7): replaces what the
//!   watchdog reported (checks, disk samples, backup outcomes), as the watchdog would, for the
//!   System page spec. `checks: [{kind, ok, detail}]`, `disks: [{name, free, total}]`,
//!   `backups: [{kind, ok, bytes}]`.
//! - `GET /api/test/notify/unsubscribe-link?email=&category=`: the signed link a notification
//!   email carries for that person and category, as `{path, api_path}`:
//!   `/unsubscribe?…` (the page) and `/api/notify/unsubscribe?…` (the one-click URL).

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::{get, post},
};
use domain::ids::UserId;
use domain::notify::catalogue::{Category, Channel};
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use crate::test_support::owner_pool;
use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/test/notify/pause-email", post(pause_email))
        .route("/api/test/ops/report", post(ops_report))
        .route("/api/test/notify/unsubscribe-link", get(unsubscribe_link))
}

#[derive(Deserialize, Default)]
struct PauseBody {
    reason: Option<String>,
}

async fn pause_email(
    State(state): State<AppState>,
    body: Option<Json<PauseBody>>,
) -> Result<Json<Value>, ApiError> {
    let db = owner_pool(&state, 1).await?;
    let reason = body
        .and_then(|Json(b)| b.reason)
        .unwrap_or_else(|| "10 of 200 emails bounced in 30 days (5.0%)".to_string());
    sqlx::query(
        "insert into app.notify_channel_state (studio_id, channel, paused_at, paused_reason) \
         select id, 'email', $1, $2 from app.studios \
         on conflict (studio_id, channel) do update \
           set paused_at = excluded.paused_at, paused_reason = excluded.paused_reason, updated_at = now()",
    )
    .bind(state.clock.now())
    .bind(reason)
    .execute(&db)
    .await?;
    db.close().await;
    Ok(Json(json!({ "paused": true })))
}

#[derive(Deserialize, Default)]
struct OpsReport {
    #[serde(default)]
    checks: Vec<OpsCheck>,
    #[serde(default)]
    disks: Vec<OpsDisk>,
    #[serde(default)]
    backups: Vec<OpsBackup>,
}

#[derive(Deserialize)]
struct OpsCheck {
    kind: String,
    ok: bool,
    #[serde(default)]
    detail: String,
}

#[derive(Deserialize)]
struct OpsDisk {
    name: String,
    free: i64,
    total: i64,
}

#[derive(Deserialize)]
struct OpsBackup {
    kind: String,
    ok: bool,
    bytes: Option<i64>,
}

async fn ops_report(
    State(state): State<AppState>,
    body: Option<Json<OpsReport>>,
) -> Result<Json<Value>, ApiError> {
    let db = owner_pool(&state, 1).await?;
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let now = state.clock.now();
    sqlx::query("delete from app.ops_checks")
        .execute(&db)
        .await?;
    sqlx::query("delete from app.ops_samples")
        .execute(&db)
        .await?;
    sqlx::query("delete from app.ops_backup_runs")
        .execute(&db)
        .await?;
    sqlx::query("delete from app.notify_outbox where source = 'alert'")
        .execute(&db)
        .await?;
    for c in &body.checks {
        sqlx::query("select app.ops_check_report($1, $2, $3, $4)")
            .bind(&c.kind)
            .bind(c.ok)
            .bind(&c.detail)
            .bind(now)
            .execute(&db)
            .await?;
    }
    for d in &body.disks {
        sqlx::query("select app.ops_disk_report($1, $2, $3)")
            .bind(&d.name)
            .bind(d.free)
            .bind(d.total)
            .execute(&db)
            .await?;
    }
    for b in &body.backups {
        sqlx::query("select app.ops_record_backup($1, $2, $3, 'e2e')")
            .bind(&b.kind)
            .bind(b.ok)
            .bind(b.bytes)
            .execute(&db)
            .await?;
    }
    db.close().await;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct LinkQuery {
    email: String,
    category: String,
}

async fn unsubscribe_link(
    State(state): State<AppState>,
    Query(q): Query<LinkQuery>,
) -> Result<Json<Value>, ApiError> {
    let db = owner_pool(&state, 1).await?;
    let user: Option<Uuid> =
        sqlx::query_scalar("select id from app.users where email::text = lower($1)")
            .bind(&q.email)
            .fetch_optional(&db)
            .await?;
    db.close().await;
    let (Some(user), Some(category)) = (user, Category::parse(&q.category)) else {
        return Err(ApiError::NotFound);
    };
    let key = notify::config::unsubscribe_key(&state.config.notify_unsubscribe_secret);
    let token = notify::links::unsubscribe_token(&key, UserId(user), category, Channel::Email);
    let query = format!("u={user}&c={}&ch=email&t={token}", category.as_str());
    Ok(Json(json!({
        "path": format!("/unsubscribe?{query}"),
        "api_path": format!("/api/notify/unsubscribe?{query}"),
    })))
}
