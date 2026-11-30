//! Sending the plan to the client and the client confirming it.
//!
//! - `POST /api/projects/{id}/plan/send` (`plan.send`): `200 {version, warnings}`. Warnings are
//!   dates on a non-working day or holiday: shown to the lead, never blocking. Refusals are
//!   `422`: `empty_plan`, `delivery_required`, `dates_out_of_order`, `no_client_lead`,
//!   `already_confirmed`.
//! - `GET /api/projects/{id}/plan` (`project.view`): the studio sees the plan state and who
//!   confirmed; the client sees only what was sent to them (names, kinds, statuses, and dates for
//!   client-facing milestones), never a draft.
//! - `POST /api/projects/{id}/plan/confirm {version}` (`plan.confirm`): `200 {locked}`;
//!   `409 plan_changed | already_confirmed | not_sent`. Confirming locks the agreed dates.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    routing::{get, post},
};
use chrono::NaiveDate;
use db::plans::{ConfirmOutcome, PlanContentMilestone, SendOutcome};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::ProjectId;
use domain::planning::{MilestoneKind, PlanStatus, WorkStatus, is_working_day};
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::milestones::PersonRef,
    scope::{instant, load_in_project, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/plan", get(read))
        .route("/api/projects/{id}/plan/send", post(send))
        .route("/api/projects/{id}/plan/confirm", post(confirm))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DateWarning {
    pub milestone_id: Uuid,
    pub name: String,
    pub date: NaiveDate,
    /// `non_working_day` or `holiday`.
    pub reason: &'static str,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SendResult {
    pub version: i32,
    pub warnings: Vec<DateWarning>,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/plan/send", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = SendResult), (status = 404), (status = 422))
)]
async fn send(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<SendResult>, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::PlanSend, project)?;
    let now = state.clock.now();
    let (version, warnings) = with_user(&state.db, p.user_id, async |c| {
        let version = match db::plans::send(c, project, p.user_id, now).await? {
            SendOutcome::Sent { version, .. } => version,
            SendOutcome::NotFound => return Err(ApiError::NotFound),
            SendOutcome::Refused(code) => return Err(ApiError::Unprocessable(code)),
        };
        let calendar = db::calendar::get(c).await?;
        let holidays: Vec<NaiveDate> = calendar.holidays.iter().map(|(d, _)| *d).collect();
        let milestones = db::milestones::list_studio(c, project).await?;
        let warnings = milestones
            .into_iter()
            .filter(|m| m.kind.client_facing())
            .filter_map(|m| {
                let date = m.agreed_date.unwrap_or(m.planned_end);
                if is_working_day(date, &calendar.weekdays, &holidays) {
                    return None;
                }
                let reason = if holidays.contains(&date) {
                    "holiday"
                } else {
                    "non_working_day"
                };
                Some(DateWarning {
                    milestone_id: m.id.as_uuid(),
                    name: m.name,
                    date,
                    reason,
                })
            })
            .collect::<Vec<_>>();
        Ok::<_, ApiError>((version, warnings))
    })
    .await?;
    Ok(Json(SendResult { version, warnings }))
}

/// One milestone of a sent plan.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanMilestoneView {
    pub name: String,
    pub kind: MilestoneKind,
    pub position: i32,
    pub status: WorkStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_date: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_date: Option<NaiveDate>,
}

fn milestone_views(content: Vec<PlanContentMilestone>) -> Vec<PlanMilestoneView> {
    content
        .into_iter()
        .map(|m| PlanMilestoneView {
            name: m.name,
            kind: m.kind,
            position: m.position,
            status: m.status,
            start_date: m.start,
            due_date: m.due,
        })
        .collect()
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanSnapshotStudio {
    pub version: i32,
    /// `sent` or `confirmed`.
    pub status: String,
    pub sent_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed_by: Option<PersonRef>,
    pub milestones: Vec<PlanMilestoneView>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanStudioView {
    pub plan_status: PlanStatus,
    /// A plan was sent before; with a Draft status this means "changed since it was sent".
    pub ever_sent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<PlanSnapshotStudio>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanSnapshotClient {
    pub version: i32,
    pub status: String,
    pub sent_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed_at: Option<String>,
    pub milestones: Vec<PlanMilestoneView>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanClientView {
    pub plan_status: PlanStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<PlanSnapshotClient>,
}

/// Documentation-only: the studio or the client shape, by audience.
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum PlanDoc {
    Studio(PlanStudioView),
    Client(PlanClientView),
}

#[utoipa::path(
    get, path = "/api/projects/{id}/plan", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = PlanDoc), (status = 404))
)]
async fn read(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    let project = parse_project_id(&raw)?;
    match p.side {
        Side::Studio => {
            let (plan, snapshot, ever, name) =
                load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
                    let Some(row) = db::projects::get_studio(c, project).await? else {
                        return Ok(None);
                    };
                    let snapshot = db::plans::current_for_studio(c, project).await?;
                    let ever = db::plans::ever_sent(c, project).await?;
                    let name = match snapshot.as_ref().and_then(|s| s.confirmed_by) {
                        Some(user) => db::tasks::display_names(c, &[user.as_uuid()])
                            .await?
                            .remove(&user.as_uuid())
                            .map(|name| (user, name)),
                        None => None,
                    };
                    Ok(Some((row.plan_status, snapshot, ever, name)))
                })
                .await?;
            let view = PlanStudioView {
                plan_status: PlanStatus::parse(&plan).unwrap_or(PlanStatus::Draft),
                ever_sent: ever,
                snapshot: snapshot.map(|s| PlanSnapshotStudio {
                    version: s.version,
                    status: s.status,
                    sent_at: instant(s.sent_at),
                    confirmed_at: s.confirmed_at.map(instant),
                    confirmed_by: name.map(|(user, name)| PersonRef {
                        user_id: user.as_uuid(),
                        name,
                    }),
                    milestones: milestone_views(s.milestones),
                }),
            };
            Ok(Json(view).into_response())
        }
        Side::Client => {
            let (row, snapshot) =
                load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
                    let Some(row) = db::projects::get_client(c, project).await? else {
                        return Ok(None);
                    };
                    let snapshot = db::plans::current_for_client(c, project).await?;
                    Ok(Some((row, snapshot)))
                })
                .await?;
            let view = PlanClientView {
                plan_status: PlanStatus::parse(&row.plan_status).unwrap_or(PlanStatus::Draft),
                snapshot: snapshot.map(|s| PlanSnapshotClient {
                    version: s.version,
                    status: s.status,
                    sent_at: instant(s.sent_at),
                    confirmed_at: s.confirmed_at.map(instant),
                    milestones: milestone_views(s.milestones),
                }),
            };
            Ok(Json(view).into_response())
        }
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ConfirmBody {
    pub version: i32,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ConfirmResult {
    /// How many milestones got an agreed date.
    pub locked: usize,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/plan/confirm", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = ConfirmBody,
    responses((status = 200, body = ConfirmResult), (status = 404), (status = 409))
)]
async fn confirm(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<ConfirmBody>, JsonRejection>,
) -> Result<Json<ConfirmResult>, ApiError> {
    let project: ProjectId = parse_project_id(&raw)?;
    require_in(&p, Cap::PlanConfirm, project)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let now = state.clock.now();
    let locked = with_user(&state.db, p.user_id, async |c| {
        match db::plans::confirm(c, project, body.version, p.user_id, now).await? {
            ConfirmOutcome::Confirmed { locked } => Ok(locked.len()),
            ConfirmOutcome::AlreadyConfirmed => Err(ApiError::Conflict("already_confirmed")),
            ConfirmOutcome::PlanChanged => Err(ApiError::Conflict("plan_changed")),
            ConfirmOutcome::NotSent => Err(ApiError::Conflict("not_sent")),
            ConfirmOutcome::NotFound => Err(ApiError::NotFound),
        }
    })
    .await?;
    Ok(Json(ConfirmResult { locked }))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(send, read, confirm),
    components(schemas(
        DateWarning,
        SendResult,
        PlanMilestoneView,
        PlanSnapshotStudio,
        PlanStudioView,
        PlanSnapshotClient,
        PlanClientView,
        PlanDoc,
        ConfirmBody,
        ConfirmResult
    ))
)]
pub struct Doc;
