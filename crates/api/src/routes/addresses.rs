//! "Addressed in" ticks (Plan 4 B2; D15), one comment per call, while the version is editable.
//!
//! - `GET /api/projects/{id}/versions/{vid}/addresses` (`version.view_internal`, studio): the
//!   comments of the milestone this version may address (sent on an earlier version, open, in
//!   progress or reopened), the caller's assignments first, each with `ticked`, plus
//!   `editable` (`false` with `reason: "version_frozen"` once the version was shared).
//! - `PUT /api/projects/{id}/versions/{vid}/addresses/{cid}` and `DELETE …` (`version.upload`
//!   and `comment.resolve_any`, or `comment.resolve_own` for a comment assigned to the caller):
//!   `204`; `422 version_frozen | project_archived | other_milestone | comment_not_open`.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, put},
};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{CommentId, ProjectId, UserId, VersionId};
use domain::media::can_edit_items;
use domain::principal::{Principal, Side};
use serde::Serialize;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::media::outcome,
    scope::{parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/versions/{vid}/addresses", get(list))
        .route(
            "/api/projects/{id}/versions/{vid}/addresses/{cid}",
            put(mark).delete(unmark),
        )
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AddressCandidate {
    pub comment_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<i32>,
    pub status: String,
    pub body: String,
    /// The studio number of the version the comment was made on.
    pub version_number: i32,
    pub slot_name: String,
    pub assigned_to_me: bool,
    pub ticked: bool,
    /// Marked done (made, waiting for the next version): the picker pre-ticks it.
    pub done: bool,
    /// Its extra round still waits for the studio's answer: ticking it is refused
    /// `extra_round_pending`.
    pub waiting: bool,
}

impl AddressCandidate {
    pub(crate) fn of(c: db::addresses::Candidate, me: UserId) -> Self {
        AddressCandidate {
            comment_id: c.id.as_uuid(),
            number: c.number,
            status: c.status,
            body: c.body,
            version_number: c.version_number,
            slot_name: c.slot_name,
            assigned_to_me: c.assignee == Some(me),
            ticked: c.ticked,
            done: c.done,
            waiting: c.waiting,
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AddressesView {
    pub editable: bool,
    /// Why ticks cannot change: `version_frozen` | `project_archived`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    pub candidates: Vec<AddressCandidate>,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/versions/{vid}/addresses", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    responses((status = 200, body = AddressesView), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_v)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    let version: VersionId = parse_id(&raw_v)?;
    require_in(&p, Cap::VersionViewInternal, project)?;
    let view = with_user(&state.db, p.user_id, async |c| {
        let belongs: bool = sqlx::query_scalar(
            "select exists (select 1 from app.versions where id = $1 and project_id = $2)",
        )
        .bind(version.as_uuid())
        .bind(project.as_uuid())
        .fetch_one(&mut *c)
        .await?;
        let facts = db::versions::facts(c, version).await?;
        let (true, Some(facts)) = (belongs, facts) else {
            return Err(ApiError::NotFound);
        };
        let reason = can_edit_items(&facts).err();
        let candidates = db::addresses::candidates(c, version, p.user_id).await?;
        Ok(AddressesView {
            editable: reason.is_none(),
            reason,
            candidates: candidates
                .into_iter()
                .map(|c| AddressCandidate::of(c, p.user_id))
                .collect(),
        })
    })
    .await?;
    Ok(Json(view).into_response())
}

/// D15: `version.upload` plus `comment.resolve_any`, or `comment.resolve_own` on a comment
/// assigned to the caller. Anything else is the uniform `404`.
async fn may_tick(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    comment: CommentId,
) -> Result<(), ApiError> {
    if p.side != Side::Studio || !can(p, Cap::VersionUpload, Some(project)) {
        return Err(ApiError::NotFound);
    }
    if can(p, Cap::CommentResolveAny, Some(project)) {
        return Ok(());
    }
    if can(p, Cap::CommentResolveOwn, Some(project))
        && db::addresses::assignee_of(c, comment).await? == Some(p.user_id)
    {
        return Ok(());
    }
    Err(ApiError::NotFound)
}

fn path_ids(
    raw: &str,
    raw_v: &str,
    raw_c: &str,
) -> Result<(ProjectId, VersionId, CommentId), ApiError> {
    Ok((parse_project_id(raw)?, parse_id(raw_v)?, parse_id(raw_c)?))
}

#[utoipa::path(
    put, path = "/api/projects/{id}/versions/{vid}/addresses/{cid}", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    responses((status = 204), (status = 404), (status = 422))
)]
async fn mark(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_v, raw_c)): Path<(String, String, String)>,
) -> Result<Response, ApiError> {
    let (project, version, comment) = path_ids(&raw, &raw_v, &raw_c)?;
    require_in(&p, Cap::VersionUpload, project)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        may_tick(c, &p, project, comment).await?;
        outcome(db::addresses::mark(c, project, version, comment, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/versions/{vid}/addresses/{cid}", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    responses((status = 204), (status = 404), (status = 422))
)]
async fn unmark(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_v, raw_c)): Path<(String, String, String)>,
) -> Result<Response, ApiError> {
    let (project, version, comment) = path_ids(&raw, &raw_v, &raw_c)?;
    require_in(&p, Cap::VersionUpload, project)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        may_tick(c, &p, project, comment).await?;
        outcome(db::addresses::unmark(c, project, version, comment, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, mark, unmark),
    components(schemas(AddressCandidate, AddressesView))
)]
pub struct Doc;
