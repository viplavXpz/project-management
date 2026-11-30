//! Change requests: the only way an agreed date moves, and the only way a milestone with an
//! agreed date is removed or made internal.
//!
//! - `POST /api/projects/{id}/date-changes {milestone_id, kind?, to_date?, reason}`
//!   (`date_change.request`): `kind` is `move` (default, needs `to_date`), `remove` or
//!   `make_internal` (no `to_date`). `201 {id}`; `422 plan_sent | not_agreed | same_date |
//!   earlier_than_planned_end | dates_out_of_order | delivery_required | invalid_reason`,
//!   `409 request_pending`.
//! - `GET /api/projects/{id}/date-changes` (`project.view`): clients do not see who asked. A
//!   decided request outlives its milestone (`milestone_id` absent, the name kept).
//! - `POST /api/date-changes/{id}/decide {approve, note?}` (`date_change.decide`): `204`;
//!   `409 already_decided`; `422 plan_sent | planned_end_after_new_date | dates_out_of_order |
//!   request_stale` (approvals only).
//! - `POST /api/date-changes/{id}/withdraw` (`date_change.request`): `204`; `409 already_decided`.
//!
//! Until a request is approved the old date stands and the project shows "At risk".

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::NaiveDate;
use db::date_changes::{Asked, DecideOutcome, RequestInput, RequestOutcome};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{DateChangeId, MilestoneId};
use domain::planning::ChangeKind;
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::milestones::PersonRef,
    scope::{instant, load_in_project, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/date-changes", get(list).post(create))
        .route("/api/date-changes/{id}/decide", post(decide))
        .route("/api/date-changes/{id}/withdraw", post(withdraw))
}

const REASON_MAX_CHARS: usize = 500;
const NOTE_MAX_CHARS: usize = 500;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CreateRequest {
    pub milestone_id: Uuid,
    /// `move` (the default) asks for a new agreed date; `remove` and `make_internal` ask to
    /// remove the agreed milestone or make it internal.
    #[serde(default)]
    pub kind: Option<ChangeKind>,
    /// Required for a move; must be absent otherwise.
    #[serde(default)]
    pub to_date: Option<NaiveDate>,
    pub reason: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CreatedRequest {
    pub id: Uuid,
    /// `non_working_day` or `holiday` when the new date is a day off (shown, never blocking).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<&'static str>,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/date-changes", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = CreateRequest,
    responses((status = 201, body = CreatedRequest), (status = 404), (status = 409), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<CreateRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::DateChangeRequest, project)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    if let Some(d) = body.to_date {
        crate::scope::check_date(d)?;
    }
    let reason = body.reason.trim();
    if reason.is_empty()
        || crate::scope::has_control(reason)
        || reason.chars().count() > REASON_MAX_CHARS
    {
        return Err(ApiError::Unprocessable("invalid_reason"));
    }
    let asked = match (body.kind.unwrap_or(ChangeKind::Move), body.to_date) {
        (ChangeKind::Move, Some(date)) => Asked::Move(date),
        (ChangeKind::Remove, None) => Asked::Remove,
        (ChangeKind::MakeInternal, None) => Asked::MakeInternal,
        _ => return Err(ApiError::InvalidRequest),
    };
    let now = state.clock.now();
    let (id, warning) = with_user(&state.db, p.user_id, async |c| {
        let input = RequestInput {
            milestone: MilestoneId(body.milestone_id),
            asked,
            reason: reason.to_string(),
        };
        let warning = match asked {
            Asked::Move(date) => {
                let calendar = db::calendar::get(c).await?;
                let holidays: Vec<NaiveDate> = calendar.holidays.iter().map(|(d, _)| *d).collect();
                if holidays.contains(&date) {
                    Some("holiday")
                } else if !domain::planning::is_working_day(date, &calendar.weekdays, &holidays) {
                    Some("non_working_day")
                } else {
                    None
                }
            }
            Asked::Remove | Asked::MakeInternal => None,
        };
        match db::date_changes::request(c, project, &input, p.user_id, now).await? {
            RequestOutcome::Created(id) => Ok((id, warning)),
            RequestOutcome::NotFound => Err(ApiError::NotFound),
            RequestOutcome::Refused("request_pending") => {
                Err(ApiError::Conflict("request_pending"))
            }
            RequestOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        }
    })
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedRequest {
            id: id.as_uuid(),
            warning,
        }),
    )
        .into_response())
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DateChangeView {
    pub id: Uuid,
    /// `move`, `remove` or `make_internal`.
    pub kind: ChangeKind,
    /// Absent once the milestone is gone (an approved removal); the name stays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milestone_id: Option<Uuid>,
    pub milestone_name: String,
    /// The agreed date when the request was made.
    pub from_date: NaiveDate,
    /// The date asked for (moves only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_date: Option<NaiveDate>,
    pub reason: String,
    /// `pending`, `approved`, `declined` or `withdrawn`.
    pub status: String,
    pub requested_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision_note: Option<String>,
    /// Studio users only: who asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requested_by: Option<PersonRef>,
    /// Studio users only: who decided (a client lead) or withdrew (the studio).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<PersonRef>,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/date-changes", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = Vec<DateChangeView>), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<Vec<DateChangeView>>, ApiError> {
    let project = parse_project_id(&raw)?;
    let studio = p.side == Side::Studio;
    let (rows, names) = load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
        let rows = if studio {
            db::date_changes::list(c, project).await?
        } else {
            // Plan 3B Task 7 shows the client its record; until then this view has no field for it.
            db::date_changes::list_client(c, project)
                .await?
                .into_iter()
                .map(|r| r.without_record())
                .collect()
        };
        let names = if studio {
            let ids: Vec<Uuid> = rows
                .iter()
                .flat_map(|r| {
                    [
                        Some(r.requested_by.as_uuid()),
                        r.decided_by.map(|u| u.as_uuid()),
                    ]
                })
                .flatten()
                .collect();
            db::tasks::display_names(c, &ids).await?
        } else {
            Default::default()
        };
        Ok(Some((rows, names)))
    })
    .await?;
    Ok(Json(
        rows.into_iter()
            // A request the studio withdrew before the client saw it is not the client's business.
            .filter(|r| studio || r.status != "withdrawn")
            .map(|r| DateChangeView {
                id: r.id.as_uuid(),
                kind: r.kind,
                milestone_id: r.milestone_id.map(|m| m.as_uuid()),
                milestone_name: r.milestone_name,
                from_date: r.from_date,
                to_date: r.to_date,
                reason: r.reason,
                status: r.status,
                requested_at: instant(r.requested_at),
                decided_at: r.decided_at.map(instant),
                decision_note: r.decision_note,
                requested_by: names.get(&r.requested_by.as_uuid()).map(|name| PersonRef {
                    user_id: r.requested_by.as_uuid(),
                    name: name.clone(),
                }),
                decided_by: r.decided_by.and_then(|u| {
                    names.get(&u.as_uuid()).map(|name| PersonRef {
                        user_id: u.as_uuid(),
                        name: name.clone(),
                    })
                }),
            })
            .collect(),
    ))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct DecideBody {
    pub approve: bool,
    pub note: Option<String>,
}

#[utoipa::path(
    post, path = "/api/date-changes/{id}/decide", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Date-change request id")),
    request_body = DecideBody,
    responses((status = 204), (status = 404), (status = 409), (status = 422))
)]
async fn decide(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<DecideBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let id: DateChangeId = parse_id(&raw)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let note = body
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    if note.is_some_and(|n| crate::scope::has_control(n) || n.chars().count() > NOTE_MAX_CHARS) {
        return Err(ApiError::Unprocessable("invalid_note"));
    }
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        // The capability is checked against the request's own project, before anything changes.
        let project = db::date_changes::project_of(c, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        if !can(&p, Cap::DateChangeDecide, Some(project)) {
            return Err(ApiError::NotFound);
        }
        match db::date_changes::decide(c, id, body.approve, note, p.user_id, now).await? {
            DecideOutcome::Approved | DecideOutcome::Declined => Ok(()),
            DecideOutcome::AlreadyDecided => Err(ApiError::Conflict("already_decided")),
            DecideOutcome::NotFound => Err(ApiError::NotFound),
            DecideOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        }
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    post, path = "/api/date-changes/{id}/withdraw", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Date-change request id")),
    responses((status = 204), (status = 404), (status = 409))
)]
async fn withdraw(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let id: DateChangeId = parse_id(&raw)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let project = db::date_changes::project_of(c, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        if !can(&p, Cap::DateChangeRequest, Some(project)) {
            return Err(ApiError::NotFound);
        }
        if db::date_changes::withdraw(c, id, p.user_id, now).await? {
            Ok(())
        } else {
            Err(ApiError::Conflict("already_decided"))
        }
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(create, list, decide, withdraw),
    components(schemas(CreateRequest, CreatedRequest, DateChangeView, DecideBody))
)]
pub struct Doc;
