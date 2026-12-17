//! Change requests: the only way an agreed date moves, and the only way a milestone with an
//! agreed date is removed or made internal.
//!
//! - `POST /api/projects/{id}/date-changes {milestone_id, kind?, to_date?, reason}`
//!   (`date_change.request`): `kind` is `move` (default, needs `to_date`), `remove` or
//!   `make_internal` (no `to_date`). `201 {id}`; `422 plan_sent | not_agreed | same_date |
//!   earlier_than_planned_end | dates_out_of_order | delivery_required | invalid_reason`,
//!   `409 request_pending`.
//! - `GET /api/projects/{id}/date-changes` (`project.view`): clients do not see who asked. A
//!   decided request outlives its milestone (`milestone_id` absent, the name kept). A decision
//!   the studio recorded on the client's behalf carries `on_behalf` (the client: how, when and
//!   the note; the studio adds the recorder).
//! - `POST /api/date-changes/{id}/decide {approve, note?}` (`date_change.decide`): `204`;
//!   `409 already_decided | request_withdrawn`; `422 plan_sent | planned_end_after_new_date | dates_out_of_order |
//!   request_stale` (approvals only).
//! - `POST /api/date-changes/{id}/withdraw` (`date_change.request`): `204`; `409 already_decided | request_withdrawn`.
//! - `POST /api/date-changes/{id}/record-decision {approve, agreed}` (`client_decision.record`
//!   on the request's project): the client's decision, recorded on their behalf (Plan 3B D7),
//!   under the client's rules. `204`; `409 already_decided`; `422` as `decide` plus the
//!   agreement codes.
//! - `POST /api/projects/{id}/date-changes/record {milestone_id, kind?, to_date?, reason,
//!   agreed}` (`date_change.request` and `client_decision.record`): a change the client agreed
//!   before it was raised in the portal, requested and approved in one step. `201 {id}`;
//!   `409 request_pending`; `422` the request and decision codes and the agreement codes.
//!
//! - `POST /api/date-changes/groups/{group}/decide {approve, note?}` (`date_change.decide` on the
//!   group's project): every pending request of one ask at once (0127; the studio is late on
//!   several agreed dates). `204`; `404` when none is pending; `422` as `decide` (nothing is
//!   decided then).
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
use db::date_changes::{Asked, DecideOutcome, RecordChangeOutcome, RequestInput, RequestOutcome};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{DateChangeId, MilestoneId, ProjectId};
use domain::planning::ChangeKind;
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::history::{
        ActorRef, AgreementBody, OnBehalfClient, OnBehalfStudio, StudioNames, agreement,
    },
    routes::milestones::PersonRef,
    scope::{instant, load_in_project, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/date-changes", get(list).post(create))
        .route("/api/date-changes/{id}/decide", post(decide))
        .route("/api/date-changes/{id}/withdraw", post(withdraw))
        .route(
            "/api/date-changes/groups/{group}/decide",
            post(decide_group),
        )
        .route(
            "/api/date-changes/{id}/record-decision",
            post(record_decision),
        )
        .route(
            "/api/projects/{id}/date-changes/record",
            post(record_change),
        )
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

/// The request a body asks for: the change and the trimmed reason (`422 invalid_reason`,
/// `invalid_date`; `400` for a kind and date that do not fit together).
fn request_input(
    milestone_id: Uuid,
    kind: Option<ChangeKind>,
    to_date: Option<NaiveDate>,
    reason: &str,
) -> Result<RequestInput, ApiError> {
    if let Some(d) = to_date {
        crate::scope::check_date(d)?;
    }
    let reason = reason.trim();
    if reason.is_empty()
        || crate::scope::bad_multiline(reason)
        || reason.chars().count() > REASON_MAX_CHARS
    {
        return Err(ApiError::Unprocessable("invalid_reason"));
    }
    let asked = match (kind.unwrap_or(ChangeKind::Move), to_date) {
        (ChangeKind::Move, Some(date)) => Asked::Move(date),
        (ChangeKind::Remove, None) => Asked::Remove,
        (ChangeKind::MakeInternal, None) => Asked::MakeInternal,
        _ => return Err(ApiError::InvalidRequest),
    };
    Ok(RequestInput {
        milestone: MilestoneId(milestone_id),
        asked,
        reason: reason.to_string(),
    })
}

/// `non_working_day` or `holiday` when a move asks for a day off (shown, never blocking).
async fn day_off_warning(
    c: &mut PgConnection,
    asked: Asked,
) -> Result<Option<&'static str>, sqlx::Error> {
    Ok(match asked {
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
    })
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
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let input = request_input(body.milestone_id, body.kind, body.to_date, &body.reason)?;
    let now = state.clock.now();
    let (id, warning) = with_user(&state.db, p.user_id, async |c| {
        let warning = day_off_warning(c, input.asked).await?;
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

/// A request as studio users see it.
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
    /// Studio users only: who decided (a client lead), withdrew (the studio), or recorded the
    /// client's decision (named with `people.view_artist_names`, otherwise "Studio" with no id).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decided_by: Option<ActorRef>,
    /// Set when the studio recorded the decision on the client's behalf.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<OnBehalfStudio>,
    /// The requests of one ask share it (the studio is late on several agreed dates): they are
    /// approved or declined together (`POST /api/date-changes/groups/{group}/decide`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_id: Option<Uuid>,
}

/// A request as client users see it: never who asked, decided or recorded.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DateChangeClientView {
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
    /// `pending`, `approved` or `declined`.
    pub status: String,
    pub requested_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decision_note: Option<String>,
    /// How and when the client agreed, when the studio recorded the decision on their behalf.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<OnBehalfClient>,
    /// The requests of one ask share it: "Approve all new dates" answers them together.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_id: Option<Uuid>,
}

/// Documentation-only: the studio or the client shape, by audience.
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum DateChangeListDoc {
    Studio(Vec<DateChangeView>),
    Client(Vec<DateChangeClientView>),
}

#[utoipa::path(
    get, path = "/api/projects/{id}/date-changes", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = DateChangeListDoc), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    if p.side == Side::Client {
        let rows = load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
            Ok(Some(db::date_changes::list_client(c, project).await?))
        })
        .await?;
        let out: Vec<DateChangeClientView> = rows
            .into_iter()
            // A request the studio withdrew before the client saw it is not the client's business.
            .filter(|r| r.status != "withdrawn")
            .map(|r| DateChangeClientView {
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
                on_behalf: r.on_behalf.map(|o| OnBehalfClient {
                    via: o.via,
                    agreed_on: o.agreed_on,
                    note: o.note,
                }),
                group_id: r.group_id,
            })
            .collect();
        return Ok(Json(out).into_response());
    }
    let (rows, names, studio_names) =
        load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
            let rows = db::date_changes::list(c, project).await?;
            // Who asked and who decided in the portal, as before; a recorder follows the
            // studio naming rule.
            let ids: Vec<Uuid> = rows
                .iter()
                .flat_map(|r| {
                    [
                        Some(r.requested_by.as_uuid()),
                        r.decided_by
                            .filter(|_| r.on_behalf.is_none())
                            .map(|u| u.as_uuid()),
                    ]
                })
                .flatten()
                .collect();
            let names = db::tasks::display_names(c, &ids).await?;
            let recorders = rows
                .iter()
                .filter_map(|r| r.on_behalf.as_ref().map(|o| o.recorded_by));
            let studio_names = StudioNames::load(c, &p, project, recorders).await?;
            Ok(Some((rows, names, studio_names)))
        })
        .await?;
    let out: Vec<DateChangeView> = rows
        .into_iter()
        .map(|r| {
            let on_behalf = r.on_behalf.map(|o| {
                studio_names.on_behalf(o.via, o.agreed_on, o.note, o.recorded_by, o.recorded_at)
            });
            let decided_by = match &on_behalf {
                Some(o) => Some(o.recorded_by.clone()),
                None => r.decided_by.and_then(|u| {
                    names
                        .get(&u.as_uuid())
                        .map(|name| ActorRef::named(u, name.clone()))
                }),
            };
            DateChangeView {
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
                decided_by,
                on_behalf,
                group_id: r.group_id,
            }
        })
        .collect();
    Ok(Json(out).into_response())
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
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let note = body
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    if note.is_some_and(|n| crate::scope::bad_multiline(n) || n.chars().count() > NOTE_MAX_CHARS) {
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
            DecideOutcome::Approved => {
                // Plan 5 (owner answer 3): the bar extends to the new client date.
                db::schedule_change::extend_after_approval(c, id, p.user_id, now).await?;
                Ok(())
            }
            DecideOutcome::Declined => Ok(()),
            DecideOutcome::AlreadyDecided => Err(ApiError::Conflict("already_decided")),
            DecideOutcome::Withdrawn => Err(ApiError::Conflict("request_withdrawn")),
            DecideOutcome::NotFound => Err(ApiError::NotFound),
            DecideOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        }
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    post, path = "/api/date-changes/groups/{group}/decide", tag = "planning",
    security(("session" = [])),
    params(("group" = uuid::Uuid, Path, description = "The ask's group id")),
    request_body = DecideBody,
    responses((status = 204), (status = 404), (status = 409), (status = 422))
)]
async fn decide_group(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<DecideBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let group: Uuid = raw.parse().map_err(|_| ApiError::NotFound)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let note = body
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    if note.is_some_and(|n| crate::scope::bad_multiline(n) || n.chars().count() > NOTE_MAX_CHARS) {
        return Err(ApiError::Unprocessable("invalid_note"));
    }
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let project: Option<Uuid> = sqlx::query_scalar(
            "select project_id from app.date_change_requests where group_id = $1 limit 1",
        )
        .bind(group)
        .fetch_optional(&mut *c)
        .await?;
        let project = ProjectId(project.ok_or(ApiError::NotFound)?);
        if !can(&p, Cap::DateChangeDecide, Some(project)) {
            return Err(ApiError::NotFound);
        }
        match db::delays::decide_group(c, project, group, body.approve, note, p.user_id, None, now)
            .await?
        {
            db::delays::GroupOutcome::Decided { .. } => Ok(()),
            db::delays::GroupOutcome::NotFound => Err(ApiError::Conflict("already_decided")),
            db::delays::GroupOutcome::Refused("already_decided") => {
                Err(ApiError::Conflict("already_decided"))
            }
            db::delays::GroupOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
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

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct RecordDecisionBody {
    pub approve: bool,
    pub agreed: AgreementBody,
}

#[utoipa::path(
    post, path = "/api/date-changes/{id}/record-decision", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Date-change request id")),
    request_body = RecordDecisionBody,
    responses((status = 204), (status = 400), (status = 404), (status = 409), (status = 422))
)]
async fn record_decision(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<RecordDecisionBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let id: DateChangeId = parse_id(&raw)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        // The capability is checked against the request's own project, before the body.
        let project = db::date_changes::project_of(c, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        if !can(&p, Cap::ClientDecisionRecord, Some(project)) {
            return Err(ApiError::NotFound);
        }
        let Ok(Json(body)) = body else {
            return Err(ApiError::InvalidRequest);
        };
        let agreed = agreement(c, project, &body.agreed, now).await?;
        match db::date_changes::record_decision(c, id, body.approve, p.user_id, &agreed, now)
            .await?
        {
            DecideOutcome::Approved => {
                // Plan 5 (owner answer 3): the bar extends to the new client date.
                db::schedule_change::extend_after_approval(c, id, p.user_id, now).await?;
                Ok(())
            }
            DecideOutcome::Declined => Ok(()),
            DecideOutcome::AlreadyDecided => Err(ApiError::Conflict("already_decided")),
            DecideOutcome::Withdrawn => Err(ApiError::Conflict("request_withdrawn")),
            DecideOutcome::NotFound => Err(ApiError::NotFound),
            DecideOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        }
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct RecordChangeBody {
    pub milestone_id: Uuid,
    /// `move` (the default), `remove` or `make_internal`.
    #[serde(default)]
    pub kind: Option<ChangeKind>,
    /// Required for a move; must be absent otherwise.
    #[serde(default)]
    pub to_date: Option<NaiveDate>,
    pub reason: String,
    pub agreed: AgreementBody,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/date-changes/record", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = RecordChangeBody,
    responses((status = 201, body = CreatedRequest), (status = 400), (status = 404),
              (status = 409), (status = 422))
)]
async fn record_change(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<RecordChangeBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project: ProjectId = parse_project_id(&raw)?;
    require_in(&p, Cap::DateChangeRequest, project)?;
    require_in(&p, Cap::ClientDecisionRecord, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let input = request_input(body.milestone_id, body.kind, body.to_date, &body.reason)?;
    let now = state.clock.now();
    let (id, warning) = with_user(&state.db, p.user_id, async |c| {
        let agreed = agreement(c, project, &body.agreed, now).await?;
        let warning = day_off_warning(c, input.asked).await?;
        match db::date_changes::record_agreed_change(c, project, &input, p.user_id, &agreed, now)
            .await?
        {
            RecordChangeOutcome::Approved(id) => {
                // Plan 5 (owner answer 3): the bar extends to the new client date.
                db::schedule_change::extend_after_approval(c, id, p.user_id, now).await?;
                Ok((id, warning))
            }
            RecordChangeOutcome::NotFound => Err(ApiError::NotFound),
            RecordChangeOutcome::Refused(code @ ("request_pending" | "already_decided")) => {
                Err(ApiError::Conflict(code))
            }
            RecordChangeOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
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

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        create,
        list,
        decide,
        decide_group,
        withdraw,
        record_decision,
        record_change
    ),
    components(schemas(
        CreateRequest,
        CreatedRequest,
        DateChangeView,
        DateChangeClientView,
        DateChangeListDoc,
        DecideBody,
        RecordDecisionBody,
        RecordChangeBody
    ))
)]
pub struct Doc;
