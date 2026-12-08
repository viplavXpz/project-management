//! People, companies, statuses and assignment. Owner: lane A. Path prefixes:
//! `/api/sales/people`, `/api/sales/companies`, `/api/sales/statuses`, `/api/sales/assign`.
//!
//! The foundation lays the wrap-up seam (contract C5.1) as a stub that answers `501` for a
//! person the caller sees (`404` otherwise); lane A replaces its body, never its path or shapes.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use chrono::{DateTime, Utc};
use db::tx::with_user;
use domain::sales::ids::SalesPersonId;
use domain::sales::wrapup::WrapUp;
use serde::Serialize;
use uuid::Uuid;

use super::SalesUser;
use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/sales/people/{id}/wrap-up", post(wrap_up))
}

/// What the wrap-up answers (contract C5.1).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WrapUpResponse {
    /// The next person in the rep's Today order, to open at once.
    pub next_person_id: Option<SalesPersonId>,
    pub tries: i32,
    pub next_try_at: Option<DateTime<Utc>>,
    pub parked: bool,
}

#[utoipa::path(
    post, path = "/api/sales/people/{id}/wrap-up", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = WrapUp,
    responses(
        (status = 200, body = WrapUpResponse),
        (status = 404, description = "not_found"),
        (status = 422, description = "invalid")
    )
)]
async fn wrap_up(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<WrapUp>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    let person = SalesPersonId(id);
    let seen = with_user(&state.db, p.user_id, async |c| {
        db::sales::people::person(c, person).await
    })
    .await?;
    if seen.is_none() {
        return Err(ApiError::NotFound);
    }
    let Json(_body) = body.map_err(ApiError::bad_json)?;
    // Lane A builds the wrap-up. Until then: not built yet.
    Ok((
        StatusCode::NOT_IMPLEMENTED,
        Json(serde_json::json!({ "error": "not_implemented" })),
    )
        .into_response())
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(paths(wrap_up), components(schemas(WrapUpResponse, WrapUp)))]
pub struct Doc;
