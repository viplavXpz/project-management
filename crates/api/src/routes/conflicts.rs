//! Conflict flags (D25, Plan 4 Slice A).
//!
//! - `POST /api/projects/{id}/conflicts {a, b, note?}` (`comment.create`): flag two comments of
//!   one milestone as conflicting; the side is the caller's. `201 {id}`;
//!   `422 same_comment | not_same_review | already_flagged | comment_closed | note_too_long |
//!   bad_characters | project_archived`.
//! - `DELETE /api/projects/{id}/conflicts/{fid}`: the flagger, a client sender (client flags) or
//!   `comment.resolve_any` (studio) clears it; anyone else gets the uniform `404`.
//!
//! Flags are listed with the comments (`GET …/versions/{vid}/comments`, field `conflicts`):
//! clients read client flags; the studio reads studio flags, and client flags once both
//! comments are sent.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, post},
};
use db::conflicts::ConflictRow;
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{CommentId, ConflictFlagId, ProjectId};
use domain::principal::{Principal, Side};
use domain::review::{CommentSide, SendMode, client_powers};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::uploads::outcome_of,
    scope::{instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/conflicts", post(create))
        .route(
            "/api/projects/{id}/comments/{cid}/disagree",
            axum::routing::put(disagree),
        )
        .route("/api/projects/{id}/conflicts/{fid}", delete(remove))
}

/// An active conflict flag between two comments (stored ordered: `a < b`).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ConflictFlag {
    pub id: Uuid,
    pub a: Uuid,
    pub b: Uuid,
    pub side: CommentSide,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Whether the caller flagged it (they may clear it).
    pub mine: bool,
    pub created_at: String,
}

pub fn flag_view(f: ConflictRow, me: domain::ids::UserId) -> ConflictFlag {
    ConflictFlag {
        id: f.id.as_uuid(),
        a: f.comment_a.as_uuid(),
        b: f.comment_b.as_uuid(),
        side: f.side,
        note: f.note,
        mine: f.flagged_by == me,
        created_at: instant(f.created_at),
    }
}

/// The project's feedback send mode (D2).
pub async fn send_mode(c: &mut PgConnection, project: ProjectId) -> Result<SendMode, ApiError> {
    let mode: Option<String> =
        sqlx::query_scalar("select feedback_send_mode from app.projects where id = $1")
            .bind(project.as_uuid())
            .fetch_optional(c)
            .await?;
    let mode = mode.ok_or(ApiError::NotFound)?;
    Ok(SendMode::parse(&mode).unwrap_or_default())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct NewConflict {
    pub a: Uuid,
    pub b: Uuid,
    /// Up to 300 characters.
    pub note: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ConflictCreated {
    pub id: Uuid,
}

fn side_of(p: &Principal) -> CommentSide {
    match p.side {
        Side::Client => CommentSide::Client,
        Side::Studio => CommentSide::Studio,
    }
}

#[utoipa::path(
    post, path = "/api/projects/{id}/conflicts", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = NewConflict,
    responses((status = 201, body = ConflictCreated), (status = 400), (status = 404), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw_project): Path<String>,
    body: Result<Json<NewConflict>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::CommentCreate, project)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let id = with_user(&state.db, p.user_id, async |c| {
        outcome_of(
            db::conflicts::flag(
                c,
                project,
                CommentId(body.a),
                CommentId(body.b),
                side_of(&p),
                p.user_id,
                body.note.as_deref(),
                now,
            )
            .await?,
        )
    })
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(ConflictCreated { id: id.as_uuid() }),
    )
        .into_response())
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/conflicts/{fid}", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("fid" = uuid::Uuid, Path, description = "Conflict flag id")),
    responses((status = 204), (status = 404))
)]
async fn remove(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_flag)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::CommentCreate, project)?;
    let id: ConflictFlagId = parse_id(&raw_flag)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let may_clear_any = match p.side {
            Side::Client => client_powers(&p, project, send_mode(c, project).await?).send,
            Side::Studio => can(&p, Cap::CommentResolveAny, Some(project)),
        };
        outcome_of(db::conflicts::clear(c, project, id, p.user_id, may_clear_any, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DisagreeBody {
    pub disagree: bool,
}

/// A client person disagrees with a colleague's comment (critique M3), or no longer does. It stays
/// through the send: the team and, once sent, the studio read who. `422 own_comment |
/// comment_closed | project_archived`.
#[utoipa::path(
    put, path = "/api/projects/{id}/comments/{cid}/disagree", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    request_body = DisagreeBody,
    responses((status = 204), (status = 400), (status = 404), (status = 422))
)]
async fn disagree(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_c)): Path<(String, String)>,
    body: Result<Json<DisagreeBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let project = parse_project_id(&raw)?;
    if p.side != Side::Client {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::CommentCreate, project)?;
    let comment: CommentId = parse_id(&raw_c)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        outcome_of(
            db::conflicts::set_disagree(c, project, comment, p.user_id, body.disagree, now).await?,
        )
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(create, remove, disagree),
    components(schemas(ConflictFlag, NewConflict, ConflictCreated, DisagreeBody))
)]
pub struct Doc;
