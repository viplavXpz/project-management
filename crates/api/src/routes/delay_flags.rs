//! Client delay flags (studio only): "feedback was due Tue and arrived Thu".
//!
//! - `POST /api/projects/{id}/delay-flags` (`milestone.edit`: recording that feedback arrived
//!   late reaches nobody outside the studio, so the team may, as it keeps the dates, B19):
//!   `201 {id}`; `422 not_late | invalid_note`.
//! - `GET /api/projects/{id}/delay-flags` (`delay_flag.view`).
//! - `POST /api/projects/{id}/delay-flags/{fid}/settle` (`milestone.edit`, as
//!   `POST …/delays/keep`): `204`. The dates stay as they are: the delay leaves the studio home's
//!   "needs you" (asking the client for a new date, the Lead's, settles it by itself). The flag
//!   stays. Settling twice is fine.
//!
//! Nothing shifts automatically; the flag is evidence the studio can act on.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::NaiveDate;
use db::delay_flags::{FlagOutcome, NewFlag};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{DelayFlagId, MilestoneId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/delay-flags", get(list).post(create))
        .route("/api/projects/{id}/delay-flags/{fid}/settle", post(settle))
}

const NOTE_MAX_CHARS: usize = 500;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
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
    // B19: what reaches nobody outside the studio is the team's (round 7, 5.2).
    require_in(&p, Cap::MilestoneEdit, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    crate::scope::check_dates(&[Some(body.expected_on), Some(body.arrived_on)])?;
    let note = body.note.as_deref().unwrap_or("").trim();
    if crate::scope::bad_multiline(note) || note.chars().count() > NOTE_MAX_CHARS {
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
    /// When somebody decided that the dates stay as they are.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled_at: Option<String>,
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
                settled_at: f.settled_at.map(instant),
            })
            .collect(),
    ))
}

#[utoipa::path(
    post, path = "/api/projects/{id}/delay-flags/{fid}/settle", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("fid" = uuid::Uuid, Path, description = "Delay flag id")),
    responses((status = 204), (status = 403), (status = 404),
              (status = 422, description = "project_archived"))
)]
async fn settle(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_f)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    let project = parse_project_id(&raw)?;
    // Keeping the dates is the team's, as `POST …/delays/keep` (B19; round 7, 5.2).
    require_in(&p, Cap::MilestoneEdit, project)?;
    let flag: DelayFlagId = parse_id(&raw_f)?;
    let now = state.clock.now();
    let found = with_user(&state.db, p.user_id, async |c| {
        db::delay_flags::settle(c, project, flag, p.user_id, now).await
    })
    .await?;
    if found {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(create, list, settle),
    components(schemas(CreateFlag, CreatedFlag, DelayFlagView))
)]
pub struct Doc;
