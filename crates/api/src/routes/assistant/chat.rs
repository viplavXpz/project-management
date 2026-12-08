//! The helper's chat (design 5.1, 5.2).
//!
//! - `POST /api/assistant/chat {message}`: who may use it is [`super::may_use`] (else `404`, or
//!   `403 preview_read_only` in a preview); then the body (`400 invalid_request`). Task 0 answers
//!   `501 {"error":"not_built"}` past the checks; lane 2 builds the chat.

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;
use serde_json::json;

use crate::{AppState, error::ApiError, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/assistant/chat", post(chat))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AssistantChatBody {
    /// What the person asked.
    pub message: String,
}

#[utoipa::path(
    post, path = "/api/assistant/chat", tag = "assistant",
    security(("session" = [])),
    request_body = AssistantChatBody,
    responses(
        (status = 400), (status = 401), (status = 403), (status = 404),
        (status = 501, description = "Not built yet")
    )
)]
async fn chat(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<AssistantChatBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    super::may_use(&state, &p).await?;
    let Json(_body) = body.map_err(ApiError::bad_json)?;
    Ok((
        StatusCode::NOT_IMPLEMENTED,
        Json(json!({ "error": "not_built" })),
    )
        .into_response())
}

/// This module's slice of the OpenAPI contract (merged in `super::Doc`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(chat), components(schemas(AssistantChatBody)))]
pub struct Doc;
