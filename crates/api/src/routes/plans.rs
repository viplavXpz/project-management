//! Sending the plan to the client and the client confirming it.
//!
//! - `POST /api/projects/{id}/plan/send` (`plan.send`): `200 {version, warnings, notices}`.
//!   Warnings are dates on a non-working day or holiday: shown to the lead, never blocking.
//!   `notices: ["no_client_confirmer"]` when nobody at the client can confirm in the portal: the
//!   studio records their confirmation when they agree (Plan 3B D8; information, never a
//!   refusal). `invited`: the client people who have not signed in yet; their invitation goes
//!   again with the plan in it (needs `client.invite` too; without it the list is empty and
//!   nothing is sent to them). Refusals are `422`: `empty_plan`, `delivery_required`, `dates_out_of_order`,
//!   `dates_not_set`, `already_confirmed`.
//! - `GET /api/projects/{id}/plan` (`project.view`): the studio sees the plan state and who
//!   confirmed; the client sees only what was sent to them (names, kinds, statuses, and dates for
//!   client-facing milestones), never a draft. A confirmation the studio recorded on the
//!   client's behalf carries `on_behalf` (the client: how, when and the note; the studio adds
//!   the recorder).
//! - `POST /api/projects/{id}/plan/confirm {version}` (`plan.confirm`): `200 {locked}`;
//!   `409 plan_changed | already_confirmed | not_sent`. Confirming locks the agreed dates.
//! - `POST /api/projects/{id}/plan/record-confirmation {version?, dates, agreed}`
//!   (`client_decision.record`, and `plan.send` too from Draft: gate C-2): the client's
//!   confirmation, recorded on their behalf (D6). `version` is the Sent version the Lead saw
//!   (absent for a Draft); `dates` are the client-facing milestones the Lead saw, in plan
//!   order, with their names (gate C-6). `200 {version, locked}`; `409 plan_changed |
//!   already_confirmed | already_recorded`; `422` the send rules (from Draft) and the
//!   agreement codes.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    routing::{get, post},
};
use chrono::NaiveDate;
use db::plans::{
    ConfirmOutcome, PlanContentMilestone, RecordConfirmOutcome, SeenDate, SendOutcome,
};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId};
use domain::planning::{MilestoneKind, PlanStatus, WorkStatus, is_working_day};
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::history::{
        ActorRef, AgreementBody, OnBehalfClient, OnBehalfStudio, StudioNames, agreement,
    },
    scope::{instant, load_in_project, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/plan", get(read))
        .route("/api/projects/{id}/plan/send", post(send))
        .route("/api/projects/{id}/plan/confirm", post(confirm))
        .route(
            "/api/projects/{id}/plan/record-confirmation",
            post(record_confirmation),
        )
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
    /// Information for the lead, never blocking: `no_client_confirmer` when nobody at the
    /// client can confirm in the portal (record their confirmation when they agree).
    pub notices: Vec<String>,
    /// Client people who have not signed in yet: no notification reaches them, so their
    /// invitation went again with the plan in it.
    pub invited: Vec<crate::routes::invitations::InvitedWithPlan>,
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
    let (version, warnings, notices, invited, deliveries) =
        with_user(&state.db, p.user_id, async |c| {
            let (version, no_confirmer) = match db::plans::send(c, project, p.user_id, now).await? {
                SendOutcome::Sent {
                    version,
                    no_confirmer,
                    ..
                } => (version, no_confirmer),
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
            let notices = if no_confirmer {
                vec!["no_client_confirmer".to_string()]
            } else {
                Vec::new()
            };
            let (invited, deliveries) = if domain::can::can(&p, Cap::ClientInvite, Some(project)) {
                crate::routes::invitations::renew_for_plan(c, &p, project, now).await?
            } else {
                (Vec::new(), Vec::new())
            };
            Ok::<_, ApiError>((version, warnings, notices, invited, deliveries))
        })
        .await?;
    // After the commit: the plan the message names is really there.
    for (id, delivery, invite) in deliveries {
        crate::routes::invitations::deliver(&state, id, delivery, Some(invite));
    }
    Ok(Json(SendResult {
        version,
        warnings,
        notices,
        invited,
    }))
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
    /// Who confirmed: the client person, or for a recorded confirmation the studio recorder
    /// (named with `people.view_artist_names`, otherwise "Studio").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmed_by: Option<ActorRef>,
    /// Set when the studio recorded the confirmation on the client's behalf.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<OnBehalfStudio>,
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
    /// How and when the client agreed, when the studio recorded it on their behalf.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<OnBehalfClient>,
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
            let (plan, snapshot, ever, name, studio_names) =
                load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
                    let Some(row) = db::projects::get_studio(c, project).await? else {
                        return Ok(None);
                    };
                    let snapshot = db::plans::current_for_studio(c, project).await?;
                    let ever = db::plans::ever_sent(c, project).await?;
                    let recorder = snapshot
                        .as_ref()
                        .and_then(|s| s.on_behalf.as_ref())
                        .map(|r| r.recorded_by);
                    // The client who confirmed is named; a studio recorder follows the studio
                    // naming rule (people.view_artist_names, otherwise "Studio").
                    let name = match snapshot.as_ref().and_then(|s| s.confirmed_by) {
                        Some(user) if recorder.is_none() => {
                            db::tasks::display_names(c, &[user.as_uuid()])
                                .await?
                                .remove(&user.as_uuid())
                                .map(|name| (user, name))
                        }
                        _ => None,
                    };
                    let studio_names = StudioNames::load(c, &p, project, recorder).await?;
                    Ok(Some((row.plan_status, snapshot, ever, name, studio_names)))
                })
                .await?;
            let view = PlanStudioView {
                plan_status: PlanStatus::parse(&plan).unwrap_or(PlanStatus::Draft),
                ever_sent: ever,
                snapshot: snapshot.map(|s| {
                    let on_behalf = s.on_behalf.map(|r| {
                        studio_names.on_behalf(
                            r.via,
                            r.agreed_on,
                            r.note,
                            r.recorded_by,
                            r.recorded_at,
                        )
                    });
                    let confirmed_by = match (&on_behalf, name) {
                        (Some(r), _) => Some(r.recorded_by.clone()),
                        (None, Some((user, name))) => Some(ActorRef::named(user, name)),
                        (None, None) => None,
                    };
                    PlanSnapshotStudio {
                        version: s.version,
                        status: s.status,
                        sent_at: instant(s.sent_at),
                        confirmed_at: s.confirmed_at.map(instant),
                        confirmed_by,
                        on_behalf,
                        milestones: milestone_views(s.milestones),
                    }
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
                    on_behalf: s.on_behalf.map(|r| OnBehalfClient {
                        via: r.via,
                        agreed_on: r.agreed_on,
                        note: r.note,
                    }),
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
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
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

/// A client-facing milestone as the Lead saw it when recording, in plan order.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SeenDateBody {
    pub milestone_id: Uuid,
    pub due_date: NaiveDate,
    /// The name the Lead saw. When given, a different live name is `409 plan_changed`.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct RecordConfirmationBody {
    /// The Sent version the Lead saw; absent when the plan is a Draft (recording from Draft
    /// sends the plan too, so it also needs `plan.send`).
    #[serde(default)]
    pub version: Option<i32>,
    /// Every client-facing milestone as the Lead saw it, in plan order: a different order,
    /// date or (when given) name is `409 plan_changed`.
    pub dates: Vec<SeenDateBody>,
    pub agreed: AgreementBody,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RecordConfirmationResult {
    /// The confirmed version.
    pub version: i32,
    /// How many milestones got an agreed date.
    pub locked: usize,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/plan/record-confirmation", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = RecordConfirmationBody,
    responses((status = 200, body = RecordConfirmationResult), (status = 400), (status = 404),
              (status = 409), (status = 422))
)]
async fn record_confirmation(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<RecordConfirmationBody>, JsonRejection>,
) -> Result<Json<RecordConfirmationResult>, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::ClientDecisionRecord, project)?;
    // Gate C-2: recording from Draft sends the plan as well, so it needs `plan.send` (D7's
    // rule for the one-step change, applied to plans).
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.version.is_none() {
        require_in(&p, Cap::PlanSend, project)?;
    }
    let seen: Vec<SeenDate> = body
        .dates
        .iter()
        .map(|d| SeenDate {
            milestone: MilestoneId(d.milestone_id),
            due: d.due_date,
            name: d.name.clone(),
        })
        .collect();
    let now = state.clock.now();
    let (version, locked) = with_user(&state.db, p.user_id, async |c| {
        let agreed = agreement(c, project, &body.agreed, now).await?;
        match db::plans::record_confirmation(
            c,
            project,
            body.version,
            &seen,
            p.user_id,
            &agreed,
            now,
        )
        .await?
        {
            RecordConfirmOutcome::Confirmed { version, locked } => Ok((version, locked.len())),
            RecordConfirmOutcome::AlreadyConfirmed => Err(ApiError::Conflict("already_confirmed")),
            RecordConfirmOutcome::PlanChanged => Err(ApiError::Conflict("plan_changed")),
            RecordConfirmOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
            RecordConfirmOutcome::NotFound => Err(ApiError::NotFound),
        }
    })
    .await?;
    Ok(Json(RecordConfirmationResult { version, locked }))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(send, read, confirm, record_confirmation),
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
        ConfirmResult,
        SeenDateBody,
        RecordConfirmationBody,
        RecordConfirmationResult
    ))
)]
pub struct Doc;
