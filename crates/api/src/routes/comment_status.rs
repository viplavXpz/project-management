//! Studio status actions on comments (Plan 4 E2; D14, D6).
//!
//! `POST /api/projects/{id}/comments/{cid}/status {action: start|not_changing|reopen|resolve,
//! reason?}`: `comment.resolve_any`, or `comment.resolve_own` and assigned to the caller
//! (anyone else: the uniform `404`). `200 {status}`; `422 bad_transition | reason_required |
//! reason_too_long | extra_round_pending | project_archived`. "Not changing" carries the
//! reason the client reads.

//! `PUT /api/projects/{id}/comments/{cid}/done {done}` (UX redesign S1, owner answer 6): the same
//! people. The fix is made and waits for the next version; the client's view does not change.
//! `204`; `422 bad_transition | extra_round_pending | project_archived`.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{post, put},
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
    Router::new()
        .route("/api/projects/{id}/comments/{cid}/status", post(act))
        .route("/api/projects/{id}/comments/{cid}/done", put(done))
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
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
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

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CommentDoneBody {
    /// `true`: made, waiting for the next version. `false`: not yet after all.
    pub done: bool,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/comments/{cid}/done", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    request_body = CommentDoneBody,
    responses((status = 204), (status = 400), (status = 404), (status = 422))
)]
async fn done(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_c)): Path<(String, String)>,
    body: Result<Json<CommentDoneBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let project = parse_project_id(&raw)?;
    let comment: CommentId = parse_id(&raw_c)?;
    let may_any = can(&p, Cap::CommentResolveAny, Some(project));
    if p.side != Side::Studio || !(may_any || can(&p, Cap::CommentResolveOwn, Some(project))) {
        return Err(ApiError::NotFound);
    }
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        outcome(
            db::comment_status::set_done(c, project, comment, p.user_id, body.done, may_any, now)
                .await?,
        )
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(act, done),
    components(schemas(CommentStatusBody, CommentStatusAnswer, CommentDoneBody))
)]
pub struct Doc;
