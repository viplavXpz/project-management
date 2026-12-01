//! An Admin deletes, and may restore, an archived project's media (Plan 8 H5, D15; owner
//! answer on retention: keep everything, delete by hand). `settings.manage` only; anything
//! else is the uniform `404`.
//!
//! - `GET /api/admin/projects/{id}/media`: live files and bytes, and the newest deletion that
//!   can still be undone ("Media deleted on 2 Dec by Asha · Restore until 1 Jan").
//! - `POST /api/admin/projects/{id}/media/delete {confirm_code}`: soft-deletes every live file
//!   (review files, finals, briefs; their renditions follow) of an **archived** project:
//!   `200 {files, bytes}`; `422 project_not_archived | confirm_mismatch`. The objects are
//!   purged 30 days later; B2 keeps hidden versions 30 days more.
//! - `POST /api/admin/projects/{id}/media/restore`: undoes the newest deletion while none of
//!   its objects has been queued for purge: `200 {files}`; `422 nothing_to_restore |
//!   too_late_to_restore`.
//!
//! Both changes are audited (`project.media_deleted`, `project.media_restored`). History,
//! comments and decisions are untouched.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    routing::{get, post},
};
use db::privacy::{self, MediaOutcome};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::ProjectId;
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, parse_id, require},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/projects/{id}/media", get(status))
        .route("/api/admin/projects/{id}/media/delete", post(delete))
        .route("/api/admin/projects/{id}/media/restore", post(restore))
}

/// The newest deletion of the project's media that is not undone.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MediaDeletionView {
    pub deleted_at: String,
    pub deleted_by: String,
    pub files: i32,
    pub bytes: i64,
    /// After this instant the objects are queued for purge and it cannot be undone.
    pub restore_until: String,
    pub restorable: bool,
    /// Every file of the batch has been queued for purge: removed from storage.
    pub purged: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectMediaView {
    pub archived: bool,
    pub live_files: i64,
    pub live_bytes: i64,
    pub deleted: Option<MediaDeletionView>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MediaDeleted {
    pub files: i32,
    pub bytes: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MediaRestored {
    pub files: i32,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaDeleteBody {
    /// The project code, typed by the Admin (case-insensitive).
    pub confirm_code: String,
}

#[utoipa::path(
    get, path = "/api/admin/projects/{id}/media", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = ProjectMediaView), (status = 404))
)]
async fn status(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<ProjectMediaView>, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let project: ProjectId = parse_id(&raw)?;
    let s = with_user(&state.db, p.user_id, async |c| {
        privacy::media_status(c, project).await
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(ProjectMediaView {
        archived: s.archived,
        live_files: s.live_files,
        live_bytes: s.live_bytes,
        deleted: s.deleted.map(|b| MediaDeletionView {
            deleted_at: instant(b.deleted_at),
            deleted_by: b.deleted_by,
            files: b.files,
            bytes: b.bytes,
            restore_until: instant(b.restore_until),
            restorable: b.restorable,
            purged: b.purged,
        }),
    }))
}

#[utoipa::path(
    post, path = "/api/admin/projects/{id}/media/delete", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = MediaDeleteBody,
    responses(
        (status = 200, body = MediaDeleted), (status = 400), (status = 403), (status = 404),
        (status = 422, description = "project_not_archived, confirm_mismatch")
    )
)]
async fn delete(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<MediaDeleteBody>, JsonRejection>,
) -> Result<Json<MediaDeleted>, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let project: ProjectId = parse_id(&raw)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let now = state.clock.now();
    let out = with_user(&state.db, p.user_id, async |c| {
        let code: Option<String> =
            sqlx::query_scalar("select code from app.projects where id = $1")
                .bind(project.as_uuid())
                .fetch_optional(&mut *c)
                .await?;
        let code = code.ok_or(ApiError::NotFound)?;
        if !body.confirm_code.trim().eq_ignore_ascii_case(code.trim()) {
            return Err(ApiError::Unprocessable("confirm_mismatch"));
        }
        Ok(privacy::delete_project_media(c, project, p.user_id, now).await?)
    })
    .await?;
    match out {
        MediaOutcome::Deleted { files, bytes } => Ok(Json(MediaDeleted { files, bytes })),
        MediaOutcome::NotFound => Err(ApiError::NotFound),
        MediaOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        MediaOutcome::Restored { .. } => Err(ApiError::Internal("unexpected media outcome")),
    }
}

#[utoipa::path(
    post, path = "/api/admin/projects/{id}/media/restore", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses(
        (status = 200, body = MediaRestored), (status = 403), (status = 404),
        (status = 422, description = "nothing_to_restore, too_late_to_restore")
    )
)]
async fn restore(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<MediaRestored>, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let project: ProjectId = parse_id(&raw)?;
    let now = state.clock.now();
    let out = with_user(&state.db, p.user_id, async |c| {
        privacy::restore_project_media(c, project, p.user_id, now).await
    })
    .await?;
    match out {
        MediaOutcome::Restored { files } => Ok(Json(MediaRestored { files })),
        MediaOutcome::NotFound => Err(ApiError::NotFound),
        MediaOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        MediaOutcome::Deleted { .. } => Err(ApiError::Internal("unexpected media outcome")),
    }
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(status, delete, restore),
    components(schemas(
        ProjectMediaView,
        MediaDeletionView,
        MediaDeleted,
        MediaRestored,
        MediaDeleteBody
    ))
)]
pub struct Doc;
