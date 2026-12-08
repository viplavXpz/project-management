//! `GET /api/assistant/status`: whether the web shows the Ask button (controller ruling 2). The
//! same checks as the chat, answered in a `200` with the reason, never a `404` or a `5xx`. The
//! button is never decided from `studio_caps`: the built-in Freelancer role holds
//! `assistant.use`, and only the mark on the person refuses a freelancer.

use axum::{Json, Router, extract::State, routing::get};
use db::tx::with_user_read_only;
use serde::Serialize;

use super::Refused;
use crate::{AppState, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/assistant/status", get(status))
}

/// Why the helper is not available to the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssistantUnavailable {
    /// The studio's switch is off.
    Off,
    /// Their role does not hold `assistant.use` (or they are a client).
    NotAllowed,
    /// They are marked as a freelancer.
    Freelancer,
    /// An Admin viewing as someone else.
    Preview,
    /// No Gemini key is set.
    NotConfigured,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AssistantStatus {
    pub available: bool,
    /// Present when not available, except after an internal failure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<AssistantUnavailable>,
}

fn unavailable(reason: Option<AssistantUnavailable>) -> Json<AssistantStatus> {
    Json(AssistantStatus {
        available: false,
        reason,
    })
}

#[utoipa::path(
    get, path = "/api/assistant/status", tag = "assistant",
    operation_id = "assistant_status",
    security(("session" = [])),
    responses(
        (status = 200, body = AssistantStatus, description = "Whether the Ask button shows, and why not"),
        (status = 401, description = "signed_out")
    )
)]
async fn status(State(state): State<AppState>, Authed(p): Authed) -> Json<AssistantStatus> {
    use AssistantUnavailable as U;
    let refused = match super::refusal(&state, &p).await {
        Ok(r) => r,
        Err(e) => {
            tracing::error!(error = %e, "assistant status: the access check failed");
            return unavailable(None);
        }
    };
    match refused {
        Some(Refused::Preview) => return unavailable(Some(U::Preview)),
        Some(Refused::NotAllowed) => return unavailable(Some(U::NotAllowed)),
        Some(Refused::Freelancer) => return unavailable(Some(U::Freelancer)),
        None => {}
    }
    let settings = with_user_read_only(&state.db, p.user_id, async |c| {
        db::assistant::settings(c).await
    })
    .await;
    match settings {
        Err(e) => {
            tracing::error!(error = %e, "assistant status: settings could not be read");
            unavailable(None)
        }
        Ok(s) if !s.enabled => unavailable(Some(U::Off)),
        Ok(_) if !state.assistant.gemini.is_configured() => unavailable(Some(U::NotConfigured)),
        Ok(_) => Json(AssistantStatus {
            available: true,
            reason: None,
        }),
    }
}

/// This module's slice of the OpenAPI contract (merged in `super::Doc`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(status),
    components(schemas(AssistantStatus, AssistantUnavailable))
)]
pub struct Doc;
