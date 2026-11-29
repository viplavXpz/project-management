//! Client delay flags (studio only): "feedback was due Tue and arrived Thu".
//!
//! - `POST /api/projects/{id}/delay-flags` (`date_change.request`: the lead decides what to do
//!   about a delay): `201 {id}`; `422 not_late | invalid_note`.
//! - `GET /api/projects/{id}/delay-flags` (`delay_flag.view`).
//!
//! Nothing shifts automatically; the flag is evidence the lead can act on.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::NaiveDate;
use db::delay_flags::{FlagOutcome, NewFlag};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::MilestoneId;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/delay-flags", get(list).post(create))
}

const NOTE_MAX_CHARS: usize = 500;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CreateFlag {
    pub milestone_id: Option<Uuid>,
    pub expected_on: NaiveDate,
    pub arrived_on: NaiveDate,
    pub note: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CreatedFlag {
    pub id: Uuid,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/delay-flags", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = CreateFlag,
    responses((status = 201, body = CreatedFlag), (status = 404), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<CreateFlag>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::DateChangeRequest, project)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    crate::scope::check_dates(&[Some(body.expected_on), Some(body.arrived_on)])?;
    let note = body.note.as_deref().unwrap_or("").trim();
    if crate::scope::has_control(note) || note.chars().count() > NOTE_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_note"));
    }
    let now = state.clock.now();
    let id = with_user(&state.db, p.user_id, async |c| {
        let flag = NewFlag {
            project,
            milestone: body.milestone_id.map(MilestoneId),
            expected_on: body.expected_on,
            arrived_on: body.arrived_on,
            note,
            by: p.user_id,
        };
        match db::delay_flags::create(c, &flag, now).await? {
            FlagOutcome::Created(id) => Ok(id),
            FlagOutcome::NotFound => Err(ApiError::NotFound),
            FlagOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        }
    })
    .await?;
    Ok((StatusCode::CREATED, Json(CreatedFlag { id: id.as_uuid() })).into_response())
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DelayFlagView {
    pub id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milestone_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milestone_name: Option<String>,
    pub expected_on: NaiveDate,
    pub arrived_on: NaiveDate,
    pub days_late: i64,
    pub note: String,
    /// `manual` now; `auto` once reviews create flags themselves (Plan 4).
    pub source: String,
    pub created_at: String,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/delay-flags", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = Vec<DelayFlagView>), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<Vec<DelayFlagView>>, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::DelayFlagView, project)?;
    let rows = with_user(&state.db, p.user_id, async |c| {
        if db::projects::get_studio(c, project).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        Ok(db::delay_flags::list(c, project).await?)
    })
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|f| DelayFlagView {
                id: f.id.as_uuid(),
                milestone_id: f.milestone_id.map(|m| m.as_uuid()),
                milestone_name: f.milestone_name,
                expected_on: f.expected_on,
                arrived_on: f.arrived_on,
                days_late: f.days_late,
                note: f.note,
                source: f.source,
                created_at: instant(f.created_at),
            })
            .collect(),
    ))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(create, list),
    components(schemas(CreateFlag, CreatedFlag, DelayFlagView))
)]
pub struct Doc;
