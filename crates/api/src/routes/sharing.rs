//! Sharing, release, withdrawal and watermarks (Plan 3, Task 13; Plan 3B Task 8).
//!
//! - `POST /api/projects/{id}/versions/{vid}/share` (`version.share`): `200 {client_number}`;
//!   `422 project_archived | final_not_shareable | internal_milestone | already_shared |
//!   empty_version | files_not_ready`.
//! - `POST …/versions/{vid}/unshare` (`version.share`): `204`; `422 not_shared`. Allowed on
//!   archived projects (taking something back from a client is always possible).
//! - `POST …/versions/{vid}/release` (`version.share`, finals only): `204`;
//!   `422 project_archived | not_final | not_delivery_milestone | already_released |
//!   empty_version | files_not_ready`. Also re-releases a withdrawn final (Plan 3B D11): it
//!   keeps its client number, and the audit entry carries `rerelease: true`.
//! - `POST …/versions/{vid}/withdraw {reason}` (`version.share`, Plan 3B D11): `204`;
//!   `422 not_final | not_released | withdraw_reason_required | withdraw_reason_too_long`.
//!   Takes a released final back from the client: the client no longer reaches the version, its
//!   masters or new links to them (a link issued in the last 5 minutes lives until it expires);
//!   the version stays frozen and undeletable and keeps its client number and download log. The
//!   reason (1–300 characters) is shown to the client. Allowed on archived projects.
//! - `PUT /api/projects/{id}/watermark {enabled}` and `PUT …/versions/{vid}/watermark {mode}`
//!   (`watermark.manage`): `204`. Allowed on archived projects.
//!
//! Every write locks the project first and writes its audit entry with before/after values in
//! the same transaction (`db::versions`). Sharing does not change the project's turn or stage
//! yet (D26).

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{post, put},
};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{ProjectId, VersionId};
use domain::media::WatermarkMode;
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::media::outcome,
    scope::{parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/versions/{vid}/share", post(share))
        .route("/api/projects/{id}/versions/{vid}/unshare", post(unshare))
        .route("/api/projects/{id}/versions/{vid}/release", post(release))
        .route("/api/projects/{id}/versions/{vid}/withdraw", post(withdraw))
        .route("/api/projects/{id}/watermark", put(project_watermark))
        .route(
            "/api/projects/{id}/versions/{vid}/watermark",
            put(version_watermark),
        )
}

fn ids(raw_project: &str, raw_version: &str) -> Result<(ProjectId, VersionId), ApiError> {
    Ok((parse_project_id(raw_project)?, parse_id(raw_version)?))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Shared {
    /// The number the client knows this version by (kept across unshare and share).
    pub client_number: i32,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/share", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Version id"),
    ),
    responses((status = 200, body = Shared), (status = 404), (status = 422))
)]
async fn share(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Json<Shared>, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    require_in(&p, Cap::VersionShare, project)?;
    let now = state.clock.now();
    let client_number = with_user(&state.db, p.user_id, async |c| {
        outcome(db::versions::share(c, project, version, p.user_id, now).await?)
    })
    .await?;
    Ok(Json(Shared { client_number }))
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/unshare", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Version id"),
    ),
    responses((status = 204), (status = 404), (status = 422))
)]
async fn unshare(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    require_in(&p, Cap::VersionShare, project)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        outcome(db::versions::unshare(c, project, version, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/release", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Final version id"),
    ),
    responses((status = 204), (status = 404), (status = 422))
)]
async fn release(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    require_in(&p, Cap::VersionShare, project)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        outcome(db::versions::release(c, project, version, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct WithdrawBody {
    /// Why the files are taken back (1–300 characters after trimming). The client reads it.
    pub reason: String,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/withdraw", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Final version id"),
    ),
    request_body = WithdrawBody,
    responses(
        (status = 204), (status = 400), (status = 404),
        (status = 422, description = "not_final, not_released, withdraw_reason_required, withdraw_reason_too_long")
    )
)]
async fn withdraw(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<WithdrawBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    require_in(&p, Cap::VersionShare, project)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        outcome(db::versions::withdraw(c, project, version, &body.reason, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ProjectWatermarkBody {
    pub enabled: bool,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/watermark", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = ProjectWatermarkBody,
    responses((status = 204), (status = 404), (status = 422, description = "project_archived"))
)]
async fn project_watermark(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<ProjectWatermarkBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::WatermarkManage, project)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        outcome(
            db::versions::set_project_watermark(c, project, body.enabled, p.user_id, now).await?,
        )
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct VersionWatermarkBody {
    /// `inherit` follows the project's setting; `off` switches the overlay off for this version.
    pub mode: WatermarkMode,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/versions/{vid}/watermark", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Version id"),
    ),
    request_body = VersionWatermarkBody,
    responses((status = 204), (status = 400), (status = 404), (status = 422, description = "project_archived"))
)]
async fn version_watermark(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<VersionWatermarkBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    require_in(&p, Cap::WatermarkManage, project)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        outcome(db::versions::set_watermark(c, project, version, body.mode, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        share,
        unshare,
        release,
        withdraw,
        project_watermark,
        version_watermark
    ),
    components(schemas(Shared, WithdrawBody, ProjectWatermarkBody, VersionWatermarkBody))
)]
pub struct Doc;
