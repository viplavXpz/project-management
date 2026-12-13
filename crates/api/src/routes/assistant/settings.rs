//! The studio's helper switch and limits, on Admin > System (`app.assistant_settings`):
//! `GET|PUT /api/assistant/settings`, for people who hold `settings.manage` (everyone else gets
//! the uniform `404`). The GET also says how many tokens the studio used this IST month, for the
//! page's "used so far" line.

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    routing::get,
};
use db::audit::{AuditEntry, record};
use db::tx::{with_user, with_user_read_only};
use domain::capability::Cap;
use domain::planning::today_ist;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::assistant::limits;
use crate::scope::require;
use crate::{AppState, error::ApiError, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/assistant/settings", get(read).put(change))
}

/// Messages one person may send in a day: at least one, at most this many.
pub const MAX_DAILY_MESSAGES: i32 = 1_000;
/// The studio's monthly cap in tokens: 0 (nothing allowed) up to this.
pub const MAX_MONTHLY_TOKENS: i64 = 1_000_000_000;

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AssistantSettingsView {
    pub enabled: bool,
    /// Messages one person may send in a day.
    pub daily_messages: i32,
    /// The studio's monthly cap, in Gemini tokens.
    pub monthly_tokens: i64,
    /// Tokens the studio has used so far this month (IST), everyone's.
    pub month_tokens_used: i64,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct AssistantSettingsBody {
    pub enabled: bool,
    /// 1 to 1000.
    pub daily_messages: i32,
    /// 0 to 1,000,000,000.
    pub monthly_tokens: i64,
}

#[utoipa::path(
    get, path = "/api/assistant/settings", tag = "assistant",
    operation_id = "assistant_settings",
    security(("session" = [])),
    responses(
        (status = 200, body = AssistantSettingsView),
        (status = 401, description = "signed_out"),
        (status = 404, description = "not_found: needs settings.manage")
    )
)]
async fn read(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<AssistantSettingsView>, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let today = today_ist(state.clock.now());
    let (s, used) = with_user_read_only(&state.db, p.user_id, async |c| {
        let s = db::assistant::settings(c).await?;
        let used = limits::month_used(c, today).await?;
        Ok::<_, sqlx::Error>((s, used))
    })
    .await?;
    Ok(Json(AssistantSettingsView {
        enabled: s.enabled,
        daily_messages: s.daily_messages,
        monthly_tokens: s.monthly_tokens,
        month_tokens_used: used,
    }))
}

#[utoipa::path(
    put, path = "/api/assistant/settings", tag = "assistant",
    operation_id = "assistant_settings_change",
    security(("session" = [])),
    request_body = AssistantSettingsBody,
    responses(
        (status = 200, body = AssistantSettingsView),
        (status = 400, description = "invalid_request: a limit is out of range"),
        (status = 401, description = "signed_out"),
        (status = 404, description = "not_found: needs settings.manage")
    )
)]
async fn change(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<AssistantSettingsBody>, JsonRejection>,
) -> Result<Json<AssistantSettingsView>, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let Json(b) = body.map_err(|_| ApiError::InvalidRequest)?;
    if !(1..=MAX_DAILY_MESSAGES).contains(&b.daily_messages)
        || !(0..=MAX_MONTHLY_TOKENS).contains(&b.monthly_tokens)
    {
        return Err(ApiError::InvalidRequest);
    }
    let now = state.clock.now();
    let today = today_ist(now);
    let (s, used) = with_user(&state.db, p.user_id, async |c| {
        // What it was, for the Audit's "from ... to ...".
        let before = db::assistant::settings(c).await?;
        sqlx::query(
            "insert into app.assistant_settings \
                 (studio_id, enabled, daily_messages, monthly_tokens, updated_by, updated_at) \
             values (app.current_studio_id(), $1, $2, $3, $4, $5) \
             on conflict (studio_id) do update set enabled = excluded.enabled, \
                 daily_messages = excluded.daily_messages, \
                 monthly_tokens = excluded.monthly_tokens, \
                 updated_by = excluded.updated_by, updated_at = excluded.updated_at",
        )
        .bind(b.enabled)
        .bind(b.daily_messages)
        .bind(b.monthly_tokens)
        .bind(p.user_id.as_uuid())
        .bind(now)
        .execute(&mut *c)
        .await?;
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "assistant.settings_changed",
                target_type: "studio",
                target_id: Some(p.studio_id.as_uuid()),
                data: json!({
                    "enabled": b.enabled,
                    "daily_messages": b.daily_messages,
                    "monthly_tokens": b.monthly_tokens,
                    "before": {
                        "enabled": before.enabled,
                        "daily_messages": before.daily_messages,
                        "monthly_tokens": before.monthly_tokens,
                    },
                }),
                at: now,
            },
        )
        .await?;
        let s = db::assistant::settings(c).await?;
        let used = limits::month_used(c, today).await?;
        Ok::<_, ApiError>((s, used))
    })
    .await?;
    Ok(Json(AssistantSettingsView {
        enabled: s.enabled,
        daily_messages: s.daily_messages,
        monthly_tokens: s.monthly_tokens,
        month_tokens_used: used,
    }))
}

/// This module's slice of the OpenAPI contract (merged in `super::Doc`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(read, change),
    components(schemas(AssistantSettingsView, AssistantSettingsBody))
)]
pub struct Doc;
