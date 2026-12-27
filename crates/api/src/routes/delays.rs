//! Delays and pauses (owner decision, 18 Dec 2026; docs/superpowers/specs/
//! 2026-12-18-rounds-and-delays-design.md). Studio only: a client never reads a suggestion.
//!
//! - `GET /api/projects/{id}/delays?expected_on=` (`project.view`, studio): what the portal
//!   suggests (only with `date_change.request` or `milestone.edit`), whether the project is on
//!   hold, and what resuming would do (only with `project.edit`). `expected_on`: the day the person
//!   picked for a step the studio is late on; the suggestion is worked out to it. `can_move`: the
//!   caller may move the dates or ask the client (`date_change.request`, the project's Lead since
//!   B19); `can_keep`: the caller may keep them (`milestone.edit`, the team too).
//! - `POST /api/projects/{id}/delays/move {cause, subject, days?, scope?, expected_on?, shown,
//!   note?}` (`date_change.request`): `200 {shift_id, moves}`; `409 dates_changed` (what moves
//!   now differs from `shown`); `422 not_suggested | not_late | expected_on_required |
//!   needs_client | expected_on_past | plan_sent | date_change_pending | paused | past_delivery |
//!   dates_out_of_order | nothing_to_move | too_many_days | project_archived` (the project gate
//!   answers `project_archived` before any of these).
//!   409 answers carry no new suggestion: read `GET …/delays` again.
//! - `POST /api/projects/{id}/delays/keep {cause, subject, note?}` (`milestone.edit`): `204`. The
//!   studio absorbs the delay and nothing reaches the client, so the team keeps it (owner, B19:
//!   moving the client's agreed dates is the Lead's, keeping them is not).
//! - `POST /api/projects/{id}/delays/ask {subject, expected_on, scope?, shown, reason, agreed?}`
//!   (`date_change.request`; with `agreed` also `client_decision.record`): the studio is late on
//!   dates the client agreed (owner answer 2). `200 {group_id, requests, moves}`; `422` as move,
//!   `nothing_to_ask | reason_required` and the agreement codes.
//! - `POST /api/projects/{id}/pause {reason?}` (`project.edit`): `201 {id}`; `422 already_paused |
//!   project_archived | project_delivered | invalid_reason`. The client is told (owner answer 3).
//! - `POST /api/projects/{id}/resume {move_dates, days}` (`project.edit`): `200 {days, moved,
//!   moves}`; `409 days_changed {days}`; `422 not_paused | plan_sent | date_change_pending` and
//!   `plan_shift`'s codes (only with `move_dates`).

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::NaiveDate;
use db::delays::{MoveInput, MoveOutcome, PauseOutcome, ResumeOutcome, Suggestion};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::delays::{Cause, Scope, StepMove};
use domain::ids::ProjectId;
use domain::planning::{MilestoneKind, today_ist};
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;
use uuid::Uuid;

use crate::routes::history::{AgreementBody, agreement};
use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/delays", get(read))
        .route("/api/projects/{id}/delays/move", post(move_dates))
        .route("/api/projects/{id}/delays/keep", post(keep))
        .route("/api/projects/{id}/delays/ask", post(ask))
        .route("/api/projects/{id}/pause", post(pause))
        .route("/api/projects/{id}/resume", post(resume))
}

const NOTE_MAX_CHARS: usize = 500;

/// One step whose dates move.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MoveView {
    pub milestone_id: Uuid,
    pub milestone_name: String,
    pub kind: MilestoneKind,
    /// The day it was due (agreed, else planned) and the day it will be.
    pub from: NaiveDate,
    pub to: NaiveDate,
    pub start_to: NaiveDate,
    pub end_to: NaiveDate,
    /// The client agreed this date.
    pub agreed: bool,
}

fn moves_view(moves: &[StepMove], names: &HashMap<Uuid, String>) -> Vec<MoveView> {
    moves
        .iter()
        .map(|m| MoveView {
            milestone_id: m.milestone_id,
            milestone_name: names.get(&m.milestone_id).cloned().unwrap_or_default(),
            kind: m.kind,
            from: m.due_from(),
            to: m.due_to(),
            start_to: m.start_to,
            end_to: m.end_to,
            agreed: m.agreed_from.is_some(),
        })
        .collect()
}

/// What the portal suggests.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SuggestionView {
    /// `client_late` or `studio_late`.
    pub cause: Cause,
    /// The review version (client late) or the milestone (studio late): what a decision names.
    pub subject: Uuid,
    pub milestone_id: Uuid,
    pub milestone_name: String,
    /// "Version 2" of the late review.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
    pub due_on: NaiveDate,
    /// Client late: the day the answer arrived; absent while it is still awaited.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrived_on: Option<NaiveDate>,
    /// Working days to move by.
    pub days: u32,
    /// Studio late: the day the step is now expected (pre-filled from the studio note).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_on: Option<NaiveDate>,
    /// "Move dates": this step and the open ones after it, delivery too.
    pub moves: Vec<MoveView>,
    /// "Move only steps before delivery", when it fits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_delivery: Option<Vec<MoveView>>,
    /// Why "before delivery" is not offered (`past_delivery`, ...).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before_delivery_refused: Option<String>,
    /// Why nothing can move now (`plan_sent`, `date_change_pending`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
    /// The studio is late on dates the client agreed: they approve the move.
    pub asks_client: bool,
    /// The client is emailed the new dates (they were sent a plan before).
    pub tells_client: bool,
}

fn suggestion_view(s: &Suggestion, names: &HashMap<Uuid, String>) -> SuggestionView {
    let (before_delivery, refused) = match &s.before_delivery {
        Ok(m) => (Some(moves_view(m, names)), None),
        Err(code) => (None, Some((*code).to_string())),
    };
    SuggestionView {
        cause: s.cause,
        subject: s.subject,
        milestone_id: s.milestone.as_uuid(),
        milestone_name: s.milestone_name.clone(),
        client_number: s.client_number,
        due_on: s.due_on,
        arrived_on: s.arrived_on,
        days: s.days,
        expected_on: s.expected_on,
        moves: moves_view(&s.moves, names),
        before_delivery,
        before_delivery_refused: refused,
        blocked: s.blocked.map(str::to_string),
        asks_client: s.asks_client,
        tells_client: s.tells_client,
    }
}

/// The project is on hold.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PausedView {
    pub id: Uuid,
    pub paused_on: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// What resuming today would do.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ResumeView {
    /// Working days paused (the resume day not counted).
    pub days: u32,
    pub moves: Vec<MoveView>,
    /// Why the dates cannot move now; "Resume, keep dates" still works.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct DelaysView {
    pub suggestions: Vec<SuggestionView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paused: Option<PausedView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume: Option<ResumeView>,
    /// The caller may move the dates or ask the client to (`date_change.request`: the project's
    /// Lead, B19).
    pub can_move: bool,
    /// The caller may keep the dates as they are (`milestone.edit`): the studio absorbs the
    /// delay and nothing reaches the client.
    pub can_keep: bool,
    /// The caller may pause and resume (`project.edit`).
    pub can_pause: bool,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct DelaysQuery {
    pub expected_on: Option<NaiveDate>,
}

async fn names(
    c: &mut sqlx::PgConnection,
    project: ProjectId,
) -> Result<HashMap<Uuid, String>, sqlx::Error> {
    Ok(db::milestones::list_studio(c, project)
        .await?
        .into_iter()
        .map(|m| (m.id.as_uuid(), m.name))
        .collect())
}

fn studio_only(p: &domain::principal::Principal) -> Result<(), ApiError> {
    if p.side == Side::Studio {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

#[utoipa::path(
    get, path = "/api/projects/{id}/delays", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), DelaysQuery),
    responses((status = 200, body = DelaysView), (status = 404))
)]
async fn read(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    Query(q): Query<DelaysQuery>,
) -> Result<Json<DelaysView>, ApiError> {
    let project = parse_project_id(&raw)?;
    studio_only(&p)?;
    require_in(&p, Cap::ProjectView, project)?;
    crate::scope::check_dates(&[q.expected_on])?;
    let can_move = can(&p, Cap::DateChangeRequest, Some(project));
    let can_keep = can(&p, Cap::MilestoneEdit, Some(project));
    let can_pause = can(&p, Cap::ProjectEdit, Some(project));
    let now = state.clock.now();
    let today = today_ist(now);
    let view = with_user(&state.db, p.user_id, async |c| {
        if db::projects::get_studio(c, project).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        let names = names(c, project).await?;
        let suggestions = if can_move || can_keep {
            db::delays::suggestions_for(c, project, now, q.expected_on)
                .await?
                .iter()
                .map(|s| suggestion_view(s, &names))
                .collect()
        } else {
            Vec::new()
        };
        let open = db::delays::pauses(c, project)
            .await?
            .into_iter()
            .find(|r| r.resumed_on.is_none());
        let resume = if can_pause && open.is_some() {
            db::delays::resume_plan(c, project, today)
                .await?
                .map(|r| ResumeView {
                    days: r.days,
                    moves: moves_view(&r.moves, &names),
                    blocked: r.blocked.map(str::to_string),
                })
        } else {
            None
        };
        Ok(DelaysView {
            suggestions,
            paused: open.map(|r| PausedView {
                id: r.id,
                paused_on: r.paused_on,
                reason: r.reason,
            }),
            resume,
            can_move,
            can_keep,
            can_pause,
        })
    })
    .await?;
    Ok(Json(view))
}

/// One step as the dialog showed it.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ShownMove {
    pub milestone_id: Uuid,
    pub to: NaiveDate,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MoveBody {
    pub cause: Cause,
    pub subject: Uuid,
    /// Client late: the working days to move by (at most the suggested days).
    #[serde(default)]
    pub days: Option<u32>,
    /// `from_here` (default) or `before_delivery`.
    #[serde(default)]
    pub scope: Option<Scope>,
    /// Studio late: the day the step now comes.
    #[serde(default)]
    pub expected_on: Option<NaiveDate>,
    pub shown: Vec<ShownMove>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MovedAnswer {
    pub shift_id: Uuid,
    pub moves: Vec<MoveView>,
}

fn note_of(note: Option<&str>) -> Result<Option<String>, ApiError> {
    let note = note.map(str::trim).filter(|n| !n.is_empty());
    if note.is_some_and(|n| crate::scope::bad_multiline(n) || n.chars().count() > NOTE_MAX_CHARS) {
        return Err(ApiError::Unprocessable("invalid_note"));
    }
    Ok(note.map(str::to_string))
}

fn input_of(body: &MoveBody) -> Result<MoveInput, ApiError> {
    crate::scope::check_dates(&[body.expected_on])?;
    Ok(MoveInput {
        cause: body.cause,
        subject: body.subject,
        days: body.days.unwrap_or(0),
        scope: body.scope.unwrap_or(Scope::FromHere),
        expected_on: body.expected_on,
        shown: body.shown.iter().map(|s| (s.milestone_id, s.to)).collect(),
        note: note_of(body.note.as_deref())?,
    })
}

fn refused(o: MoveOutcome) -> ApiError {
    match o {
        MoveOutcome::Changed => ApiError::Conflict("dates_changed"),
        MoveOutcome::Refused(code) => ApiError::Unprocessable(code),
        _ => ApiError::NotFound,
    }
}

#[utoipa::path(
    post, path = "/api/projects/{id}/delays/move", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = MoveBody,
    responses((status = 200, body = MovedAnswer), (status = 404), (status = 409), (status = 422))
)]
async fn move_dates(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<MoveBody>, JsonRejection>,
) -> Result<Json<MovedAnswer>, ApiError> {
    let project = parse_project_id(&raw)?;
    studio_only(&p)?;
    require_in(&p, Cap::DateChangeRequest, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let input = input_of(&body)?;
    let now = state.clock.now();
    let answer = with_user(
        &state.db,
        p.user_id,
        async |c| match db::delays::move_dates(c, project, &input, p.user_id, now).await? {
            MoveOutcome::Moved { shift, moves } => {
                let names = names(c, project).await?;
                Ok(MovedAnswer {
                    shift_id: shift,
                    moves: moves_view(&moves, &names),
                })
            }
            other => Err(refused(other)),
        },
    )
    .await?;
    Ok(Json(answer))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct KeepBody {
    pub cause: Cause,
    pub subject: Uuid,
    #[serde(default)]
    pub note: Option<String>,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/delays/keep", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = KeepBody,
    responses((status = 204), (status = 404), (status = 422))
)]
async fn keep(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<KeepBody>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let project = parse_project_id(&raw)?;
    studio_only(&p)?;
    // B19: keeping the dates is the team's (nothing reaches the client); moving them is the
    // Lead's (`date_change.request`).
    require_in(&p, Cap::MilestoneEdit, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let input = MoveInput {
        cause: body.cause,
        subject: body.subject,
        days: 0,
        scope: Scope::FromHere,
        expected_on: None,
        shown: Vec::new(),
        note: note_of(body.note.as_deref())?,
    };
    let now = state.clock.now();
    with_user(
        &state.db,
        p.user_id,
        async |c| match db::delays::keep_dates(c, project, &input, p.user_id, now).await? {
            MoveOutcome::Kept { .. } => Ok(()),
            other => Err(refused(other)),
        },
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AskClientBody {
    /// The milestone the studio is late on.
    pub subject: Uuid,
    /// The day it now comes.
    pub expected_on: NaiveDate,
    #[serde(default)]
    pub scope: Option<Scope>,
    pub shown: Vec<ShownMove>,
    /// For the client: why (1-500 characters).
    pub reason: String,
    /// The client already agreed (on a call, ...): recorded as approved at once.
    #[serde(default)]
    pub agreed: Option<AgreementBody>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AskedAnswer {
    pub group_id: Uuid,
    pub requests: usize,
    pub moves: Vec<MoveView>,
    /// The client's answer was recorded with the ask.
    pub recorded: bool,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/delays/ask", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = AskClientBody,
    responses((status = 200, body = AskedAnswer), (status = 404), (status = 409), (status = 422))
)]
async fn ask(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<AskClientBody>, JsonRejection>,
) -> Result<Json<AskedAnswer>, ApiError> {
    let project = parse_project_id(&raw)?;
    studio_only(&p)?;
    require_in(&p, Cap::DateChangeRequest, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.agreed.is_some() {
        require_in(&p, Cap::ClientDecisionRecord, project)?;
    }
    crate::scope::check_dates(&[Some(body.expected_on)])?;
    let reason = body.reason.trim().to_string();
    if reason.is_empty()
        || crate::scope::bad_multiline(&reason)
        || reason.chars().count() > NOTE_MAX_CHARS
    {
        return Err(ApiError::Unprocessable("reason_required"));
    }
    let input = MoveInput {
        cause: Cause::StudioLate,
        subject: body.subject,
        days: 0,
        scope: body.scope.unwrap_or(Scope::FromHere),
        expected_on: Some(body.expected_on),
        shown: body.shown.iter().map(|s| (s.milestone_id, s.to)).collect(),
        note: None,
    };
    let now = state.clock.now();
    let answer = with_user(&state.db, p.user_id, async |c| {
        let agreed = match &body.agreed {
            Some(a) => Some(agreement(c, project, a, now).await?),
            None => None,
        };
        match db::delays::ask_client(c, project, &input, &reason, agreed.as_ref(), p.user_id, now)
            .await?
        {
            MoveOutcome::Asked {
                group,
                requests,
                moves,
                ..
            } => {
                let names = names(c, project).await?;
                Ok(AskedAnswer {
                    group_id: group,
                    requests,
                    moves: moves_view(&moves, &names),
                    recorded: agreed.is_some(),
                })
            }
            other => Err(refused(other)),
        }
    })
    .await?;
    Ok(Json(answer))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PauseBody {
    /// For the client (up to 200 characters).
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PausedAnswer {
    pub id: Uuid,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/pause", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = PauseBody,
    responses((status = 201, body = PausedAnswer), (status = 404), (status = 422))
)]
async fn pause(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<PauseBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    studio_only(&p)?;
    require_in(&p, Cap::ProjectEdit, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    let id = with_user(&state.db, p.user_id, async |c| {
        match db::delays::pause(c, project, body.reason.as_deref(), p.user_id, now).await? {
            PauseOutcome::Paused(id) => Ok(id),
            PauseOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
            PauseOutcome::NotFound => Err(ApiError::NotFound),
        }
    })
    .await?;
    Ok((StatusCode::CREATED, Json(PausedAnswer { id })).into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResumeBody {
    /// Move every open date by the working days paused.
    pub move_dates: bool,
    /// The working days the dialog showed.
    pub days: u32,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ResumedAnswer {
    pub days: u32,
    pub moved: bool,
    pub moves: Vec<MoveView>,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/resume", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = ResumeBody,
    responses((status = 200, body = ResumedAnswer), (status = 404), (status = 409), (status = 422))
)]
async fn resume(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<ResumeBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    studio_only(&p)?;
    require_in(&p, Cap::ProjectEdit, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        match db::delays::resume(c, project, body.move_dates, body.days, p.user_id, now).await? {
            ResumeOutcome::Resumed { days, moved, moves } => {
                let names = names(c, project).await?;
                Ok(Json(ResumedAnswer {
                    days,
                    moved,
                    moves: moves_view(&moves, &names),
                })
                .into_response())
            }
            ResumeOutcome::Changed { days } => Ok((
                StatusCode::CONFLICT,
                Json(json!({ "error": "days_changed", "days": days })),
            )
                .into_response()),
            ResumeOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
            ResumeOutcome::NotFound => Err(ApiError::NotFound),
        }
    })
    .await
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(read, move_dates, keep, ask, pause, resume),
    components(schemas(
        MoveView,
        SuggestionView,
        PausedView,
        ResumeView,
        DelaysView,
        ShownMove,
        MoveBody,
        MovedAnswer,
        KeepBody,
        AskClientBody,
        AskedAnswer,
        PauseBody,
        PausedAnswer,
        ResumeBody,
        ResumedAnswer,
        Cause,
        Scope
    ))
)]
pub struct Doc;
