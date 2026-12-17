//! The AI helper's scripted model for the browser tests (feature `test-endpoints`; local origins
//! only).
//!
//! With the feature, `main` holds a [`FakeGemini`] instead of the real adapter (see [`fake`]), so
//! no test build ever calls Google.
//!
//! - `POST /api/test/assistant/script {replies: [...]}` queues what the model says next, each
//!   reply `{text?, tool_calls?: [{name, args}], tokens_in?, tokens_out?}`. `reset: true` drops
//!   what is still queued first, so a spec starts a conversation from a clean script.
//! - `POST /api/test/assistant/make-freelancer {email}` marks a studio person as a freelancer
//!   (access ending in about a year), so a spec can show the helper refuses them whatever their
//!   role.

use std::sync::{Arc, OnceLock};

use axum::{Json, Router, extract::State, routing::post};
use providers::gemini::{ChatReply, FakeGemini};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{AppState, error::ApiError};

static FAKE: OnceLock<Arc<FakeGemini>> = OnceLock::new();

/// The scripted model the API runs on (made on first use; the same one for the whole process).
pub fn fake() -> Arc<FakeGemini> {
    FAKE.get_or_init(|| Arc::new(FakeGemini::default())).clone()
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/test/assistant/script", post(script))
        .route("/api/test/assistant/make-freelancer", post(make_freelancer))
}

#[derive(Deserialize)]
struct ToolCall {
    name: String,
    #[serde(default)]
    args: Value,
}

#[derive(Deserialize)]
struct Reply {
    text: Option<String>,
    #[serde(default)]
    tool_calls: Vec<ToolCall>,
    #[serde(default = "ten")]
    tokens_in: u32,
    #[serde(default = "five")]
    tokens_out: u32,
}

fn ten() -> u32 {
    10
}
fn five() -> u32 {
    5
}

#[derive(Deserialize)]
struct Body {
    replies: Vec<Reply>,
    /// Drop whatever is still queued first (default false).
    #[serde(default)]
    reset: bool,
}

async fn script(
    State(state): State<AppState>,
    Json(body): Json<Body>,
) -> Result<Json<Value>, ApiError> {
    if !crate::test_support::allowed_origin(&state.config.app_origin) {
        return Err(ApiError::NotFound);
    }
    let fake = fake();
    if body.reset {
        fake.clear();
    }
    let queued = body.replies.len();
    for r in body.replies {
        fake.push(ChatReply {
            text: r.text,
            tool_calls: r.tool_calls.into_iter().map(|c| (c.name, c.args)).collect(),
            signatures: vec![],
            tokens_in: r.tokens_in,
            tokens_out: r.tokens_out,
        });
    }
    Ok(Json(json!({ "queued": queued, "left": fake.left() })))
}

#[derive(Deserialize)]
struct Who {
    email: String,
}

async fn make_freelancer(
    State(state): State<AppState>,
    Json(body): Json<Who>,
) -> Result<axum::http::StatusCode, ApiError> {
    let admin = crate::test_support::owner_pool(&state, 1).await?;
    let ends = (state.clock.now() + chrono::Duration::days(400)).date_naive();
    let changed = sqlx::query(
        "update app.studio_memberships m set is_freelancer = true, access_ends_on = $2          from app.users u where u.id = m.user_id and u.email = $1::citext",
    )
    .bind(body.email.trim())
    .bind(ends)
    .execute(&admin)
    .await?
    .rows_affected();
    if changed == 0 {
        return Err(ApiError::NotFound);
    }
    Ok(axum::http::StatusCode::NO_CONTENT)
}
