//! Studio status actions on comments (Plan 4 E2; D14, D6).
//!
//! `POST /api/projects/{id}/comments/{cid}/status {action: start|not_changing|reopen|resolve,
//! reason?}`: `comment.resolve_any`, or `comment.resolve_own` and assigned to the caller
//! (anyone else: the uniform `404`). `200 {status}`; `422 bad_transition | reason_required |
//! reason_too_long | extra_round_pending | project_archived`. "Not changing" carries the
//! reason the client reads.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    response::{IntoResponse, Response},
    routing::post,
};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::CommentId;
use domain::principal::Side;
use domain::review::{CommentStatus, StudioAction};
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::media::outcome,
    scope::{parse_id, parse_project_id},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/comments/{cid}/status", post(act))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CommentStatusBody {
    pub action: StudioAction,
    /// Required for `not_changing` (1-600 characters; the client reads it).
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CommentStatusAnswer {
    pub status: CommentStatus,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/comments/{cid}/status", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    request_body = CommentStatusBody,
    responses((status = 200, body = CommentStatusAnswer), (status = 400), (status = 404), (status = 422))
)]
async fn act(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_c)): Path<(String, String)>,
    body: Result<Json<CommentStatusBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    let comment: CommentId = parse_id(&raw_c)?;
    let may_any = can(&p, Cap::CommentResolveAny, Some(project));
    if p.side != Side::Studio || !(may_any || can(&p, Cap::CommentResolveOwn, Some(project))) {
        return Err(ApiError::NotFound);
    }
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let now = state.clock.now();
    let status = with_user(&state.db, p.user_id, async |c| {
        outcome(
            db::comment_status::studio_action(
                c,
                project,
                comment,
                p.user_id,
                body.action,
                body.reason.as_deref(),
                may_any,
                now,
            )
            .await?,
        )
    })
    .await?;
    Ok(Json(CommentStatusAnswer { status }).into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(act),
    components(schemas(CommentStatusBody, CommentStatusAnswer))
)]
pub struct Doc;
