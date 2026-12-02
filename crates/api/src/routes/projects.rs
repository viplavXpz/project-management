//! Projects: reads for both audiences and the project-level writes.
//!
//! - `GET /api/projects` (`?include_archived=true`, studio only), `GET /api/projects/{id}`: studio
//!   and client users get different response structs from different queries. Stage, health and
//!   whose turn it is are **computed** from the plan (`domain::planning`), never stored.
//! - `GET /api/projects/counters` (studio): the numbers above the projects list.
//! - `POST /api/projects` (`project.create`), `PATCH /api/projects/{id}` (`project.edit`),
//!   `POST /api/projects/{id}/archive|unarchive` (`project.archive`).
//!
//! Anything the caller cannot access, and anything that does not exist, is the same
//! `404 not_found`. Errors: `409 code_taken`, `422 invalid_code | invalid_name | invalid_job_type |
//! invalid_round_limit | invalid_send_mode | unknown_company | unknown_template`.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, NaiveDate, Utc};
use db::audit::{AuditEntry, record};
use db::projects::{ClientProject, NewProject, PlanFacts, ProjectPatch, StudioProject};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{ClientCompanyId, ProjectId, TemplateId};
use domain::planning::{
    Health, PlanStatus, PlanUpdate, Stage, Turn, client_late, client_overdue_days, delivery_date,
    health, plan_update, stage, today_ist, turn, turn_due_with,
};
use domain::principal::{Principal, Side};
use domain::studio_home::{HealthReasonCode, HealthReasonView};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, load_in_project, parse_id, parse_project_id, require, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects", get(list).post(create))
        .route("/api/projects/counters", get(counters))
        .route("/api/projects/{id}", get(detail).patch(update))
        .route("/api/projects/{id}/archive", post(archive))
        .route("/api/projects/{id}/unarchive", post(unarchive))
}

const CODE_MAX_CHARS: usize = 40;
const NAME_MAX_CHARS: usize = 120;
const JOB_TYPE_MAX_CHARS: usize = 60;
const ROUND_LIMIT_MAX: i32 = 20;

/// A studio note and when it was posted.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NoteView {
    pub body: String,
    pub posted_at: String,
}

/// What studio users see of a project.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectSummaryStudio {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub client_company_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_type: Option<String>,
    pub round_limit: i32,
    /// Counted rounds (D4): approved extra rounds included, declined and "not counted" ones not.
    pub rounds_used: i32,
    /// Approved extra rounds ("1/3 +1 extra").
    pub extra_rounds: i32,
    pub feedback_send_mode: String,
    pub plan_status: PlanStatus,
    pub archived: bool,
    pub stage: Stage,
    pub health: Health,
    /// Why, as data (the daily summary's own source). Present exactly when `health` is not
    /// `on_track`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health_reason: Option<HealthReasonView>,
    pub turn: Turn,
    /// A plan confirmed before is being changed: `not_sent` or `waiting_for_client`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_update: Option<PlanUpdate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_date: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_note: Option<NoteView>,
    /// When it is the client's turn: the earliest due day of what waits on them (reviews'
    /// feedback days; a sent plan or a date-change request two working days after it was sent,
    /// SPEC-3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_due_on: Option<NaiveDate>,
    /// Studio only (D21): how many days the client's feedback is overdue, when it is.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_overdue_days: Option<i64>,
    /// The IST day the project was created. A recorded agreement may date from up to a year
    /// before it (owner answer P-1).
    pub created_on: NaiveDate,
}

/// The agreed date that was missed: the client's one sentence about lateness (owner answer 5).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ClientLate {
    pub milestone_name: String,
    pub agreed_date: NaiveDate,
    /// The Lead's one sentence why: the studio note posted since the agreed day. `null` when the
    /// Lead has not written one (the studio home asks for it).
    pub reason: Option<String>,
}

/// What client users see of a project. No health (At risk and the reasons behind it are the
/// studio's): only `late`. No code, company, job type or members.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectSummaryClient {
    pub id: Uuid,
    pub name: String,
    pub round_limit: i32,
    /// Counted rounds (D4).
    pub rounds_used: i32,
    /// Approved extra rounds.
    pub extra_rounds: i32,
    pub plan_status: PlanStatus,
    /// Archived: still readable, nothing can be changed or uploaded.
    pub archived: bool,
    pub stage: Stage,
    /// Present only when an agreed date was missed: the earliest one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub late: Option<ClientLate>,
    pub turn: Turn,
    /// The studio is changing a plan confirmed before (`not_sent`), or the change waits for the
    /// client (`waiting_for_client`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_update: Option<PlanUpdate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_date: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_note: Option<NoteView>,
    /// When it is the client's turn: the earliest due day of what waits on them (a review's
    /// feedback day, "Feedback was due Tue 2 Dec": no health penalty, D21; a sent plan or a
    /// date-change request two working days after it was sent, SPEC-3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn_due_on: Option<NaiveDate>,
}

struct Computed {
    stage: Stage,
    /// The studio's view: internal overruns count as At risk.
    health: Health,
    turn: Turn,
    delivery_date: Option<NaiveDate>,
    plan_update: Option<PlanUpdate>,
    turn_due_on: Option<NaiveDate>,
    /// Studio-only.
    client_overdue_days: Option<i64>,
}

fn compute(facts: &PlanFacts, today: NaiveDate) -> Computed {
    let f = facts.planning();
    Computed {
        stage: stage(&f),
        health: health(&f, today),
        turn: turn(&f),
        delivery_date: delivery_date(&f),
        plan_update: plan_update(&f),
        turn_due_on: turn_due_with(&f, &facts.waiting_due),
        client_overdue_days: client_overdue_days(&f, today),
    }
}

fn rounds(n: u32) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

fn note_view(note: Option<&(String, DateTime<Utc>)>) -> Option<NoteView> {
    note.map(|(body, at)| NoteView {
        body: body.clone(),
        posted_at: instant(*at),
    })
}

fn plan_status_of(text: &str) -> PlanStatus {
    PlanStatus::parse(text).unwrap_or(PlanStatus::Draft)
}

pub(crate) fn studio_view(
    row: StudioProject,
    facts: &PlanFacts,
    note: Option<&(String, DateTime<Utc>)>,
    today: NaiveDate,
) -> ProjectSummaryStudio {
    let c = compute(facts, today);
    ProjectSummaryStudio {
        id: row.id,
        code: row.code,
        name: row.name,
        client_company_name: row.client_company_name,
        job_type: row.job_type,
        round_limit: row.round_limit,
        rounds_used: rounds(facts.rounds_used),
        extra_rounds: rounds(facts.extra_rounds),
        feedback_send_mode: row.feedback_send_mode,
        plan_status: plan_status_of(&row.plan_status),
        archived: row.archived_at.is_some(),
        stage: c.stage,
        health: c.health,
        health_reason: facts.health_reason(today),
        turn: c.turn,
        plan_update: c.plan_update,
        delivery_date: c.delivery_date,
        studio_note: note_view(note),
        turn_due_on: c.turn_due_on,
        client_overdue_days: c.client_overdue_days,
        created_on: row.created_on,
    }
}

/// The missed agreed date of each project that has one, with the milestone's name as the client
/// reads it: `milestones::list_client_many` (while a sent plan is being changed, the plan they
/// were last sent), never the live one.
async fn client_lates(
    c: &mut sqlx::PgConnection,
    facts: &HashMap<Uuid, PlanFacts>,
    notes: &HashMap<Uuid, (String, DateTime<Utc>)>,
    today: NaiveDate,
) -> Result<HashMap<Uuid, ClientLate>, sqlx::Error> {
    let late: Vec<(Uuid, Uuid, NaiveDate)> = facts
        .iter()
        .filter_map(|(project, f)| {
            let (position, agreed) = client_late(&f.planning(), today)?;
            let (milestone, _) = f.milestone_names.get(&position)?;
            Some((*project, *milestone, agreed))
        })
        .collect();
    if late.is_empty() {
        return Ok(HashMap::new());
    }
    let ids: Vec<ProjectId> = late.iter().map(|(p, ..)| ProjectId(*p)).collect();
    let shown = db::milestones::list_client_many(c, &ids).await?;
    Ok(late
        .into_iter()
        .filter_map(|(project, milestone, agreed_date)| {
            let m = shown
                .get(&project)?
                .iter()
                .find(|m| m.id.as_uuid() == milestone)?;
            Some((
                project,
                ClientLate {
                    milestone_name: m.name.clone(),
                    agreed_date,
                    reason: db::notes::late_reason(notes.get(&project), agreed_date),
                },
            ))
        })
        .collect())
}

fn client_view(
    row: ClientProject,
    facts: &PlanFacts,
    late: Option<ClientLate>,
    note: Option<&(String, DateTime<Utc>)>,
    today: NaiveDate,
) -> ProjectSummaryClient {
    let mut c = compute(facts, today);
    // A draft plan the client was never shown is the studio's private working copy: no
    // delivery date and no health judgement leak out of it.
    let delivery_agreed = facts
        .milestones
        .iter()
        .any(|m| m.kind == domain::planning::MilestoneKind::Delivery && m.agreed_date.is_some());
    if facts.plan == PlanStatus::Draft && !delivery_agreed {
        c.delivery_date = None;
    }
    ProjectSummaryClient {
        id: row.id,
        name: row.name,
        round_limit: row.round_limit,
        rounds_used: rounds(facts.rounds_used),
        extra_rounds: rounds(facts.extra_rounds),
        plan_status: plan_status_of(&row.plan_status),
        archived: row.archived,
        stage: c.stage,
        late,
        turn: c.turn,
        plan_update: c.plan_update,
        delivery_date: c.delivery_date,
        studio_note: note_view(note),
        turn_due_on: c.turn_due_on,
    }
}

#[derive(Debug, Deserialize)]
struct ListQuery {
    include_archived: Option<bool>,
}

#[utoipa::path(
    get, path = "/api/projects", tag = "projects",
    security(("session" = [])),
    params(("include_archived" = Option<bool>, Query, description = "Studio users only: also list archived projects")),
    responses((status = 200, body = ProjectListDoc, description = "Studio users get the studio shape, client users the client shape"), (status = 401, description = "signed_out"))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Query(q): Query<ListQuery>,
) -> Result<Response, ApiError> {
    let today = today_ist(state.clock.now());
    // RLS filters inside with_user; `can` is checked again per row (belt and braces).
    let visible = |id: Uuid| domain::can::can(&p, Cap::ProjectView, Some(ProjectId(id)));
    match p.side {
        Side::Studio => {
            let include = q.include_archived.unwrap_or(false);
            let (rows, facts, notes) = with_user(&state.db, p.user_id, async |c| {
                let rows = db::projects::list_studio_filtered(c, include).await?;
                let facts = db::projects::facts_all(c).await?;
                let notes = db::notes::current_all(c).await?;
                Ok::<_, ApiError>((rows, facts, notes))
            })
            .await?;
            let blank = PlanFacts::empty();
            let out: Vec<ProjectSummaryStudio> = rows
                .into_iter()
                .filter(|r| visible(r.id))
                .map(|r| {
                    let id = r.id;
                    studio_view(r, facts.get(&id).unwrap_or(&blank), notes.get(&id), today)
                })
                .collect();
            Ok(Json(out).into_response())
        }
        Side::Client => {
            let (rows, facts, notes, mut late) = with_user(&state.db, p.user_id, async |c| {
                let rows = db::projects::list_client(c).await?;
                let facts = db::projects::facts_all(c).await?;
                let notes = db::notes::current_all(c).await?;
                let late = client_lates(c, &facts, &notes, today).await?;
                Ok::<_, ApiError>((rows, facts, notes, late))
            })
            .await?;
            let blank = PlanFacts::empty();
            let out: Vec<ProjectSummaryClient> = rows
                .into_iter()
                .filter(|r| visible(r.id))
                .map(|r| {
                    let id = r.id;
                    client_view(
                        r,
                        facts.get(&id).unwrap_or(&blank),
                        late.remove(&id),
                        notes.get(&id),
                        today,
                    )
                })
                .collect();
            Ok(Json(out).into_response())
        }
    }
}

#[utoipa::path(
    get, path = "/api/projects/{id}", tag = "projects",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    responses((status = 200, body = ProjectDetailDoc), (status = 401, description = "signed_out"), (status = 404, description = "not_found: unknown OR inaccessible, identical"))
)]
async fn detail(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let id = parse_project_id(&raw)?;
    let today = today_ist(state.clock.now());
    match p.side {
        Side::Studio => {
            let row = load_in_project(&state, &p, id, Cap::ProjectView, async |c| {
                db::projects::get_studio(c, id).await
            })
            .await?;
            let (facts, note) = with_user(&state.db, p.user_id, async |c| {
                let facts = db::projects::facts(c, id)
                    .await?
                    .unwrap_or_else(PlanFacts::empty);
                let note = db::notes::current(c, id).await?;
                Ok::<_, ApiError>((facts, note))
            })
            .await?;
            Ok(Json(studio_view(row, &facts, note.as_ref(), today)).into_response())
        }
        Side::Client => {
            let row = load_in_project(&state, &p, id, Cap::ProjectView, async |c| {
                db::projects::get_client(c, id).await
            })
            .await?;
            let (facts, note, late) = with_user(&state.db, p.user_id, async |c| {
                let facts = db::projects::facts(c, id)
                    .await?
                    .unwrap_or_else(PlanFacts::empty);
                let facts = HashMap::from([(id.as_uuid(), facts)]);
                let note = db::notes::current(c, id).await?;
                let notes = note.iter().map(|n| (id.as_uuid(), n.clone())).collect();
                let late = client_lates(c, &facts, &notes, today)
                    .await?
                    .remove(&id.as_uuid());
                Ok::<_, ApiError>((facts, note, late))
            })
            .await?;
            let facts = &facts[&id.as_uuid()];
            Ok(Json(client_view(row, facts, late, note.as_ref(), today)).into_response())
        }
    }
}

/// The numbers above the projects list.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Counters {
    pub waiting_on_client: u32,
    pub at_risk: u32,
    pub late: u32,
    pub due_this_week: u32,
    /// Projects whose client feedback is overdue (D21).
    pub client_overdue: u32,
}

#[utoipa::path(
    get, path = "/api/projects/counters", tag = "projects",
    security(("session" = [])),
    responses((status = 200, body = Counters), (status = 404))
)]
async fn counters(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<Counters>, ApiError> {
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    let today = today_ist(state.clock.now());
    let (rows, facts) = with_user(&state.db, p.user_id, async |c| {
        let rows = db::projects::list_studio(c).await?;
        let facts = db::projects::facts_all(c).await?;
        Ok::<_, ApiError>((rows, facts))
    })
    .await?;
    let (monday, sunday) = domain::planning::week_of(today);
    let mut out = Counters {
        waiting_on_client: 0,
        at_risk: 0,
        late: 0,
        due_this_week: 0,
        client_overdue: 0,
    };
    for row in rows {
        if !domain::can::can(&p, Cap::ProjectView, Some(ProjectId(row.id))) {
            continue;
        }
        let Some(f) = facts.get(&row.id) else {
            continue;
        };
        let c = compute(f, today);
        if c.stage == Stage::Delivered {
            continue;
        }
        if c.turn == Turn::Client {
            out.waiting_on_client += 1;
        }
        if c.client_overdue_days.is_some() {
            out.client_overdue += 1;
        }
        match c.health {
            Health::AtRisk => out.at_risk += 1,
            Health::Late => out.late += 1,
            Health::OnTrack => {}
        }
        if c.delivery_date.is_some_and(|d| d >= monday && d <= sunday) {
            out.due_this_week += 1;
        }
    }
    Ok(Json(out))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateProject {
    pub company_id: Uuid,
    pub code: String,
    pub name: String,
    pub job_type: Option<String>,
    /// Default 3.
    pub round_limit: Option<i32>,
    /// `any_member` (default) or `client_lead_only`.
    pub feedback_send_mode: Option<String>,
    /// Start from a saved milestone list.
    pub template_id: Option<Uuid>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CreatedProject {
    pub id: Uuid,
}

fn clean(text: &str, max: usize, code: &'static str) -> Result<String, ApiError> {
    let t = text.trim();
    if t.is_empty() || crate::scope::has_control(t) || t.chars().count() > max {
        return Err(ApiError::Unprocessable(code));
    }
    Ok(t.to_string())
}

fn send_mode(text: &str) -> Result<&'static str, ApiError> {
    match text {
        "any_member" => Ok("any_member"),
        "client_lead_only" => Ok("client_lead_only"),
        _ => Err(ApiError::Unprocessable("invalid_send_mode")),
    }
}

fn round_limit(n: i32) -> Result<i32, ApiError> {
    if (0..=ROUND_LIMIT_MAX).contains(&n) {
        Ok(n)
    } else {
        Err(ApiError::Unprocessable("invalid_round_limit"))
    }
}

fn job_type(text: &str) -> Result<Option<String>, ApiError> {
    let t = text.trim();
    if t.is_empty() {
        return Ok(None);
    }
    if crate::scope::has_control(t) || t.chars().count() > JOB_TYPE_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_job_type"));
    }
    Ok(Some(t.to_string()))
}

#[utoipa::path(
    post, path = "/api/projects", tag = "projects",
    security(("session" = [])),
    request_body = CreateProject,
    responses((status = 201, body = CreatedProject), (status = 404), (status = 409), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<CreateProject>, JsonRejection>,
) -> Result<Response, ApiError> {
    require(&p, Cap::ProjectCreate)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let code = clean(&body.code, CODE_MAX_CHARS, "invalid_code")?;
    // A code is an identifier people type and read out: plain ASCII letters, digits, dash,
    // underscore and dot. No spaces, emoji, right-to-left text or look-alike letters (FUZZ-10).
    if !code
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(ApiError::Unprocessable("invalid_code"));
    }
    let name = clean(&body.name, NAME_MAX_CHARS, "invalid_name")?;
    let job = body
        .job_type
        .as_deref()
        .map(job_type)
        .transpose()?
        .flatten();
    let rounds = round_limit(body.round_limit.unwrap_or(3))?;
    let mode = send_mode(body.feedback_send_mode.as_deref().unwrap_or("any_member"))?;
    let now = state.clock.now();
    let id = ProjectId::new();
    with_user(&state.db, p.user_id, async |c| {
        let companies = db::companies::list(c).await?;
        if !companies.iter().any(|co| co.id == body.company_id) {
            return Err(ApiError::Unprocessable("unknown_company"));
        }
        let template = match body.template_id {
            None => None,
            Some(t) => Some(
                db::templates::get(c, TemplateId(t))
                    .await?
                    .ok_or(ApiError::Unprocessable("unknown_template"))?,
            ),
        };
        let new = NewProject {
            id,
            company: ClientCompanyId(body.company_id),
            code: &code,
            name: &name,
            job_type: job.as_deref(),
            round_limit: rounds,
            feedback_send_mode: mode,
            now,
        };
        if !db::projects::insert(c, &new).await? {
            return Err(ApiError::Conflict("code_taken"));
        }
        if let Some(t) = &template {
            db::templates::apply_to_project(c, t.id, id, today_ist(now)).await?;
        }
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "project.created",
                target_type: "project",
                target_id: Some(id.as_uuid()),
                data: json!({ "code": code, "template": body.template_id }),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedProject { id: id.as_uuid() }),
    )
        .into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateProject {
    #[serde(default, deserialize_with = "crate::routes::milestones::not_null")]
    pub name: Option<String>,
    /// An empty string clears the job type.
    #[serde(default, deserialize_with = "crate::routes::milestones::not_null")]
    pub job_type: Option<String>,
    #[serde(default, deserialize_with = "crate::routes::milestones::not_null")]
    pub round_limit: Option<i32>,
    #[serde(default, deserialize_with = "crate::routes::milestones::not_null")]
    pub feedback_send_mode: Option<String>,
}

#[utoipa::path(
    patch, path = "/api/projects/{id}", tag = "projects",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = UpdateProject,
    responses((status = 204), (status = 404), (status = 422))
)]
async fn update(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<UpdateProject>, JsonRejection>,
) -> Result<Response, ApiError> {
    let id = parse_project_id(&raw)?;
    require_in(&p, Cap::ProjectEdit, id)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let name = body
        .name
        .as_deref()
        .map(|n| clean(n, NAME_MAX_CHARS, "invalid_name"))
        .transpose()?;
    let job = body.job_type.as_deref().map(job_type).transpose()?;
    let rounds = body.round_limit.map(round_limit).transpose()?;
    let mode = body
        .feedback_send_mode
        .as_deref()
        .map(send_mode)
        .transpose()?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let patch = ProjectPatch {
            name: name.as_deref(),
            job_type: job.as_ref().map(|j| j.as_deref()),
            round_limit: rounds,
            feedback_send_mode: mode,
        };
        if !db::projects::update(c, id, &patch, now).await? {
            return Err(ApiError::NotFound);
        }
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "project.updated",
                target_type: "project",
                target_id: Some(id.as_uuid()),
                data: json!({ "round_limit": rounds, "feedback_send_mode": mode, "renamed": name.is_some() }),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn set_archived(
    state: &AppState,
    p: &Principal,
    raw: &str,
    archived: bool,
) -> Result<Response, ApiError> {
    let id: ProjectId = parse_id(raw)?;
    require_in(p, Cap::ProjectArchive, id)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        if !db::projects::set_archived(c, id, archived, now).await? {
            return Err(ApiError::NotFound);
        }
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: if archived {
                    "project.archived"
                } else {
                    "project.unarchived"
                },
                target_type: "project",
                target_id: Some(id.as_uuid()),
                data: json!({}),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    post, path = "/api/projects/{id}/archive", tag = "projects",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 204), (status = 404))
)]
async fn archive(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    set_archived(&state, &p, &raw, true).await
}

#[utoipa::path(
    post, path = "/api/projects/{id}/unarchive", tag = "projects",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 204), (status = 404))
)]
async fn unarchive(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    set_archived(&state, &p, &raw, false).await
}

/// Documentation-only: the list is the studio shape for studio users, the client shape for
/// client users (per-audience projections; data is removed, never hidden).
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum ProjectListDoc {
    Studio(Vec<ProjectSummaryStudio>),
    Client(Vec<ProjectSummaryClient>),
}

/// Documentation-only: see [`ProjectListDoc`].
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum ProjectDetailDoc {
    Studio(ProjectSummaryStudio),
    Client(ProjectSummaryClient),
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, detail, counters, create, update, archive, unarchive),
    components(schemas(
        ProjectSummaryStudio,
        ProjectSummaryClient,
        ClientLate,
        HealthReasonView,
        HealthReasonCode,
        NoteView,
        Counters,
        CreateProject,
        CreatedProject,
        UpdateProject,
        ProjectListDoc,
        ProjectDetailDoc
    ))
)]
pub struct Doc;
