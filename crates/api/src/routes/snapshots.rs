//! Studio-only comment snapshot URLs (C2, D30).
//!
//! - `GET /api/projects/{id}/comments/{cid}/snapshot` (studio, `version.view_internal`):
//!   `{url, expires_at}`, a 1 h inline link to the JPEG the worker made of a sent or recorded
//!   comment (the exact video frame, the still, or the 3D view from the pin's camera).
//!   Clients never get snapshots: a client, a client in preview, a comment without a snapshot
//!   yet and an unknown comment all answer the identical `404` (their lists use the sprite
//!   tile, the thumbnail or the model poster instead). Row-level security hides snapshots from
//!   the client side as well, so the check is not the only one.

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderValue, header},
    response::{IntoResponse, Response},
    routing::get,
};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::CommentId;
use domain::principal::Side;
use serde::Serialize;
use storage::Disposition;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::media::PLAYBACK_TTL,
    scope::{instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/comments/{cid}/snapshot", get(snapshot))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SnapshotUrl {
    pub url: String,
    pub expires_at: String,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/comments/{cid}/snapshot", tag = "review",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("cid" = uuid::Uuid, Path, description = "Comment id"),
    ),
    responses(
        (status = 200, body = SnapshotUrl),
        (status = 404, description = "Not found, not yet rendered, or not the studio"),
        (status = 503, description = "storage_unavailable")
    )
)]
async fn snapshot(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_comment)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    let comment: CommentId = parse_id(&raw_comment)?;
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::VersionViewInternal, project)?;
    let row: Option<(String, String)> = with_user(&state.db, p.user_id, async |c| {
        sqlx::query_as(
            "select s.object_key, s.content_type \
             from app.comment_snapshots s join app.comments c on c.id = s.comment_id \
             where s.comment_id = $1 and s.project_id = $2 and c.deleted_at is null",
        )
        .bind(comment.as_uuid())
        .bind(project.as_uuid())
        .fetch_optional(&mut *c)
        .await
    })
    .await?;
    let (key, content_type) = row.ok_or(ApiError::NotFound)?;
    let now = state.clock.now();
    let signed = state
        .storage
        .presign_get(&key, PLAYBACK_TTL, now, &content_type, Disposition::Inline)
        .await?;
    let mut res = Json(SnapshotUrl {
        url: signed.url,
        expires_at: instant(now + chrono::Duration::hours(1)),
    })
    .into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(res)
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(snapshot), components(schemas(SnapshotUrl)))]
pub struct Doc;
