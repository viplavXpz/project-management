//! Slots: the stable named items of a milestone's versions ("Hero 16:9", "Still 07"; D7).
//! Studio only.
//!
//! - `GET /api/projects/{id}/milestones/{mid}/slots` (`version.view_internal`).
//! - `POST .../slots {name}`, `PATCH .../slots/{sid} {name}` (`version.upload`). Refusals:
//!   `422 bad_slot_name | slot_name_taken | project_archived`.
//!
//! A milestone or slot of another project is the uniform `404`.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, SlotId};
use domain::principal::{Principal, Side};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::milestones::owned,
    routes::uploads::outcome_of,
    scope::{has_control, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{id}/milestones/{mid}/slots",
            get(list).post(create),
        )
        .route(
            "/api/projects/{id}/milestones/{mid}/slots/{sid}",
            axum::routing::patch(rename),
        )
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SlotView {
    pub id: Uuid,
    pub name: String,
    pub position: i32,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CreatedSlot {
    pub id: Uuid,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SlotName {
    /// 1 to 80 characters, one line, unique on the milestone ignoring case.
    pub name: String,
}

/// The studio-side gate: clients never see slots on their own (they see slot names on items).
fn gate(p: &Principal, cap: Cap, project: ProjectId) -> Result<(), ApiError> {
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    require_in(p, cap, project)
}

fn clean(name: &str) -> Result<&str, ApiError> {
    if has_control(name) {
        Err(ApiError::Unprocessable("bad_slot_name"))
    } else {
        Ok(name)
    }
}

#[utoipa::path(
    get, path = "/api/projects/{id}/milestones/{mid}/slots", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("mid" = uuid::Uuid, Path, description = "Milestone id")),
    responses((status = 200, body = Vec<SlotView>), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_milestone)): Path<(String, String)>,
) -> Result<Json<Vec<SlotView>>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    gate(&p, Cap::VersionViewInternal, project)?;
    let milestone: MilestoneId = parse_id(&raw_milestone)?;
    let rows = with_user(&state.db, p.user_id, async |c| {
        owned(c, project, milestone).await?;
        Ok::<_, ApiError>(db::slots::list(c, milestone).await?)
    })
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|s| SlotView {
                id: s.id.as_uuid(),
                name: s.name,
                position: s.position,
            })
            .collect(),
    ))
}

#[utoipa::path(
    post, path = "/api/projects/{id}/milestones/{mid}/slots", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("mid" = uuid::Uuid, Path, description = "Milestone id")),
    request_body = SlotName,
    responses((status = 201, body = CreatedSlot), (status = 400), (status = 404), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_milestone)): Path<(String, String)>,
    body: Result<Json<SlotName>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    gate(&p, Cap::VersionUpload, project)?;
    let milestone: MilestoneId = parse_id(&raw_milestone)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let name = clean(&body.name)?;
    let now = state.clock.now();
    let id = with_user(&state.db, p.user_id, async |c| {
        owned(c, project, milestone).await?;
        outcome_of(db::slots::create(c, project, milestone, name, p.user_id, now).await?)
    })
    .await?;
    Ok((StatusCode::CREATED, Json(CreatedSlot { id: id.as_uuid() })).into_response())
}

#[utoipa::path(
    patch, path = "/api/projects/{id}/milestones/{mid}/slots/{sid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("mid" = uuid::Uuid, Path, description = "Milestone id"),
           ("sid" = uuid::Uuid, Path, description = "Slot id")),
    request_body = SlotName,
    responses((status = 204), (status = 400), (status = 404), (status = 422))
)]
async fn rename(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_milestone, raw_slot)): Path<(String, String, String)>,
    body: Result<Json<SlotName>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    gate(&p, Cap::VersionUpload, project)?;
    let milestone: MilestoneId = parse_id(&raw_milestone)?;
    let slot: SlotId = parse_id(&raw_slot)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let name = clean(&body.name)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        owned(c, project, milestone).await?;
        if !db::slots::list(c, milestone).await?.iter().any(|s| s.id == slot) {
            return Err(ApiError::NotFound);
        }
        outcome_of(db::slots::rename(c, project, slot, name, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, create, rename),
    components(schemas(SlotView, CreatedSlot, SlotName))
)]
pub struct Doc;
