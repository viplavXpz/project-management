//! Projects: reads for both audiences and the project-level writes.
//!
//! - `GET /api/projects` (`?include_archived=true`, studio only), `GET /api/projects/{id}`: studio
//!   and client users get different response structs from different queries. Stage, health and
//!   whose turn it is are **computed** from the plan (`domain::planning`), never stored.
//! - `GET /api/projects/counters` (studio): the numbers above the projects list.
//! - `POST /api/projects` (`project.create`; `client.invite` too when it names a client person):
//!   the whole start in one transaction. The code is optional (made from the client's name and the
//!   year), the company is an id or a name, a delivery date spreads the milestones backwards over
//!   the working days (`domain::spread`), and the client person is invited. Their invitation is
//!   not sent yet unless `send_now`: sending the plan sends it with the plan in it.
//! - `PATCH /api/projects/{id}` with `company_id`: another client company, only while nothing was
//!   sent to or shared with a client and no client person was invited (`422 company_fixed`).
//! - `PATCH /api/projects/{id}` (`project.edit`),
//!   `POST /api/projects/{id}/archive|unarchive` (`project.archive`).
//!
//! Anything the caller cannot access, and anything that does not exist, is the same
//! `404 not_found`. Errors: `409 code_taken`, `422 invalid_code | invalid_name | invalid_job_type |
//! invalid_round_limit | invalid_send_mode | unknown_company | unknown_template | company_needed |
//! company_fixed | invalid_date | round_mode_locked`, and for the client person the invitation's own codes
//! (`routes::invitations`).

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
use db::milestones::{EditOutcome, MilestoneInput};
use db::projects::{
    ClientProject, CompanyOutcome, NewProject, PlanFacts, ProjectPatch, StudioProject,
};
use db::templates::TemplateItem;
use db::tx::with_user;
use domain::capability::Cap;
use domain::identifier::Identifier;
use domain::ids::{ClientCompanyId, MilestoneId, ProjectId, RoleId, TemplateId};
use domain::planning::{
    Health, MilestoneKind, PlanStatus, PlanUpdate, Stage, Turn, client_late, client_overdue_days,
    delivery_date, health, plan_update, stage, today_ist, turn, turn_due_with,
};
use domain::principal::{Principal, ProjectScope, Side};
use domain::review::RoundMode;
use domain::schedule::Calendar;
use domain::spread::spread_back;
use domain::studio_home::{HealthReasonCode, HealthReasonView};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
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

pub(crate) const CODE_MAX_CHARS: usize = 40;
pub(crate) const NAME_MAX_CHARS: usize = 120;
const JOB_TYPE_MAX_CHARS: usize = 60;
const ROUND_LIMIT_MAX: i32 = 20;
const BRIEF_NOTE_MAX_CHARS: usize = 2000;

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
    pub client_company_id: Uuid,
    pub client_company_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job_type: Option<String>,
    pub round_limit: i32,
    /// How the rounds are counted (0125): shared across the project, or on each review step.
    pub round_mode: RoundMode,
    /// Counted rounds (D4): approved extra rounds included, declined and "not counted" ones not.
    pub rounds_used: i32,
    /// Approved extra rounds ("1/3 +1 extra").
    pub extra_rounds: i32,
    /// The same per step, for the steps with a round (step mode only; empty when shared).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub step_rounds: Vec<StepRounds>,
    /// The project has a round (counted or not), so `round_mode` can no longer change.
    pub round_mode_fixed: bool,
    pub feedback_send_mode: String,
    /// Who shares review versions with the client: `artist` or `lead` (`PUT …/sharing`).
    pub share_by: String,
    /// Sharing waits for a colleague's QC.
    pub qc_required: bool,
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
    /// UX D4: `date` (milestones follow their start dates, Final delivery last) or `manual`.
    pub milestone_order: String,
    /// A few words about the brief, given when the project was created from a draft.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brief_note: Option<String>,
    /// The project is paused (0126): nothing counts as late, reminders stop.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_hold: Option<OnHold>,
}

/// On hold since `since`, with the reason the client reads.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct OnHold {
    pub since: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

fn on_hold(facts: &PlanFacts) -> Option<OnHold> {
    facts
        .on_hold
        .clone()
        .map(|(since, reason)| OnHold { since, reason })
}

/// The agreed date that was missed: the client's one sentence about lateness (owner answer 5).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ClientLate {
    pub milestone_name: String,
    pub agreed_date: NaiveDate,
    /// The Lead's one sentence why: the studio note posted since the agreed day. Always set:
    /// without it the client is not told about the lateness at all (UX review 11.2; the studio
    /// home asks for it).
    pub reason: Option<String>,
    /// The day the studio now expects it, when it gave one with the reason and it is not past
    /// (UX review 11.2: "We now expect it by Thu 17 Dec").
    pub expected_on: Option<NaiveDate>,
}

/// What client users see of a project. No health (At risk and the reasons behind it are the
/// studio's): only `late`. No code, company, job type or members.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectSummaryClient {
    pub id: Uuid,
    pub name: String,
    pub round_limit: i32,
    /// How the rounds are counted (0125): shared across the project, or on each review step.
    pub round_mode: RoundMode,
    /// Counted rounds (D4).
    pub rounds_used: i32,
    /// Approved extra rounds.
    pub extra_rounds: i32,
    /// The same per step, for the steps with a round (step mode only; empty when shared).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub step_rounds: Vec<StepRounds>,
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
    /// The project is paused (0126): "On hold since Mon 11 Jan", with the studio's reason.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_hold: Option<OnHold>,
}

/// One step's rounds (0125): "Look: 1 of 2 feedback rounds used".
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct StepRounds {
    pub milestone_id: Uuid,
    /// The step's name (studio only: a client reads the names their plan shows).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milestone_name: Option<String>,
    /// Counted rounds on the step, approved extra rounds included.
    pub rounds_used: i32,
    /// Approved extra rounds on the step.
    pub extra_rounds: i32,
}

fn round_mode_of(text: &str) -> RoundMode {
    RoundMode::parse(text).unwrap_or_default()
}

/// The steps' rounds when each review step has its own (nothing when they are shared), named
/// for the studio.
fn step_rounds(mode: RoundMode, facts: &PlanFacts, named: bool) -> Vec<StepRounds> {
    if mode != RoundMode::Milestone {
        return Vec::new();
    }
    facts
        .step_rounds
        .iter()
        .map(|(m, used, extra)| StepRounds {
            milestone_id: *m,
            milestone_name: named
                .then(|| {
                    facts
                        .milestone_names
                        .values()
                        .find(|(id, _)| id == m)
                        .map(|(_, name)| name.clone())
                })
                .flatten(),
            rounds_used: rounds(*used),
            extra_rounds: rounds(*extra),
        })
        .collect()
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
    let mode = round_mode_of(&row.round_mode);
    ProjectSummaryStudio {
        id: row.id,
        code: row.code,
        name: row.name,
        client_company_id: row.client_company_id,
        client_company_name: row.client_company_name,
        job_type: row.job_type,
        round_limit: row.round_limit,
        round_mode: mode,
        rounds_used: rounds(facts.rounds_used),
        extra_rounds: rounds(facts.extra_rounds),
        step_rounds: step_rounds(mode, facts, true),
        round_mode_fixed: !facts.step_rounds.is_empty(),
        feedback_send_mode: row.feedback_send_mode,
        share_by: row.share_by,
        qc_required: row.qc_required,
        milestone_order: row.milestone_order,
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
        brief_note: row.brief_note,
        on_hold: on_hold(facts),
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
    let expected = db::notes::expected_all(c).await?;
    Ok(late
        .into_iter()
        .filter_map(|(project, milestone, agreed_date)| {
            let m = shown
                .get(&project)?
                .iter()
                .find(|m| m.id.as_uuid() == milestone)?;
            // UX review 11.2: a client is told about lateness only with the studio's reason. A
            // bare "Late" alarms and explains nothing; until the reason is written the studio's
            // home asks for it, and the client keeps seeing the agreed dates.
            let reason = db::notes::late_reason(notes.get(&project), agreed_date)?;
            Some((
                project,
                ClientLate {
                    milestone_name: m.name.clone(),
                    agreed_date,
                    reason: Some(reason),
                    expected_on: expected.get(&project).copied().filter(|d| *d >= today),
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
    let mode = round_mode_of(&row.round_mode);
    ProjectSummaryClient {
        id: row.id,
        name: row.name,
        round_limit: row.round_limit,
        round_mode: mode,
        rounds_used: rounds(facts.rounds_used),
        extra_rounds: rounds(facts.extra_rounds),
        step_rounds: step_rounds(mode, facts, false),
        plan_status: plan_status_of(&row.plan_status),
        archived: row.archived,
        stage: c.stage,
        late,
        turn: c.turn,
        plan_update: c.plan_update,
        delivery_date: c.delivery_date,
        studio_note: note_view(note),
        turn_due_on: c.turn_due_on,
        on_hold: on_hold(facts),
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct ListQuery {
    pub(crate) include_archived: Option<bool>,
}

#[utoipa::path(
    get, path = "/api/projects", tag = "projects",
    security(("session" = [])),
    params(("include_archived" = Option<bool>, Query, description = "Studio users only: also list archived projects")),
    responses((status = 200, body = ProjectListDoc, description = "Studio users get the studio shape, client users the client shape"), (status = 401, description = "signed_out"))
)]
pub(crate) async fn list(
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
pub(crate) async fn detail(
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
    /// The client company, by id. Exactly one of `company_id` and `company_name`.
    pub company_id: Option<Uuid>,
    /// The client company, by name (any letter case): the studio's own one, else a new one.
    pub company_name: Option<String>,
    /// Left out: made from the client's name and the year ("KEST-26-1").
    pub code: Option<String>,
    pub name: String,
    pub job_type: Option<String>,
    /// Default 3.
    pub round_limit: Option<i32>,
    /// `project` (default: the rounds are shared across the project) or `milestone` (each review
    /// step gets `round_limit` rounds).
    pub round_mode: Option<RoundMode>,
    /// `any_member` (default) or `client_lead_only`.
    pub feedback_send_mode: Option<String>,
    /// Start from a saved milestone list.
    pub template_id: Option<Uuid>,
    /// The day the client gets the final files. The template's milestones are spread backwards
    /// from it over the studio's working days; without a template the plan starts with the final
    /// delivery alone. Without a date the template's milestones have placeholder dates.
    pub delivery_date: Option<NaiveDate>,
    /// The first person at the client, invited with the project.
    pub client_person: Option<ClientPerson>,
}

/// The first person at the client.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ClientPerson {
    pub name: String,
    /// Their email address: what they sign in with.
    pub contact: String,
    /// Optional: their WhatsApp number. The invitation also goes there.
    #[serde(default)]
    pub phone: Option<String>,
    /// A client role. Default: the built-in Client lead, so someone can confirm the plan.
    pub role_id: Option<Uuid>,
    /// Send the invitation at once. Default `false`: it goes with the plan when that is sent
    /// (`POST /api/projects/{id}/plan/send`), or when someone resends it.
    #[serde(default)]
    pub send_now: bool,
}

/// The client person's invitation.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CreatedInvitation {
    pub expires_at: String,
    /// The message is on its way; `false`: it goes with the plan.
    pub sent: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CreatedProject {
    pub id: Uuid,
    pub code: String,
    pub company_id: Uuid,
    /// Nothing is refused for these: `delivery_too_soon` (fewer working days than milestones, or
    /// than the template's lengths add up to), `delivery_not_working_day`.
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitation: Option<CreatedInvitation>,
    /// Whether anything goes to the client because of this request. `false`: nothing was sent to
    /// the client yet; the plan is a draft and the invitation waits for it. `true` only when
    /// `client_person.send_now` sent the invitation.
    pub client_notified: bool,
}

pub(crate) fn clean(text: &str, max: usize, code: &'static str) -> Result<String, ApiError> {
    let t = text.trim();
    if t.is_empty() || crate::scope::has_control(t) || t.chars().count() > max {
        return Err(ApiError::Unprocessable(code));
    }
    Ok(t.to_string())
}

pub(crate) fn send_mode(text: &str) -> Result<&'static str, ApiError> {
    match text {
        "any_member" => Ok("any_member"),
        "client_lead_only" => Ok("client_lead_only"),
        _ => Err(ApiError::Unprocessable("invalid_send_mode")),
    }
}

pub(crate) fn round_limit(n: i32) -> Result<i32, ApiError> {
    if (0..=ROUND_LIMIT_MAX).contains(&n) {
        Ok(n)
    } else {
        Err(ApiError::Unprocessable("invalid_round_limit"))
    }
}

pub(crate) fn job_type(text: &str) -> Result<Option<String>, ApiError> {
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
    let code = body
        .code
        .as_deref()
        .map(|c| clean(c, CODE_MAX_CHARS, "invalid_code"))
        .transpose()?;
    // A code is an identifier people type and read out: plain ASCII letters, digits, dash,
    // underscore and dot. No spaces, emoji, right-to-left text or look-alike letters (FUZZ-10).
    if code.as_deref().is_some_and(|code| {
        !code
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    }) {
        return Err(ApiError::Unprocessable("invalid_code"));
    }
    let name = clean(&body.name, NAME_MAX_CHARS, "invalid_name")?;
    let company = match (&body.company_id, &body.company_name) {
        (Some(id), None) => Company::Known(*id),
        (None, Some(name)) => Company::Named(super::companies::clean_name(name)?),
        _ => return Err(ApiError::Unprocessable("company_needed")),
    };
    crate::scope::check_dates(&[body.delivery_date])?;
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
    let person = match &body.client_person {
        None => None,
        Some(person) => {
            // The project does not exist yet: its creator will be on it (an artist joins what they
            // make), so the role's own rights decide here.
            require_in(&as_creator(&p, id), Cap::ClientInvite, id)?;
            let person = checked_person(&state.config.google_workspace_domain, person)?;
            // Counted whatever becomes of the project, as on the invitation route: in its own
            // transaction, so a refusal below does not give the attempt back.
            let allowed = with_user(&state.db, p.user_id, async |c| {
                db::invitations::reserve_request(c, now).await
            })
            .await?;
            if !allowed {
                return Err(ApiError::RateLimited);
            }
            Some(person)
        }
    };
    let today = today_ist(now);
    let (made, deliver) = with_user(&state.db, p.user_id, async |c| {
        let company = company_for(c, &p, &company, now).await?;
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
            company: ClientCompanyId(company.id),
            code: code.as_deref().unwrap_or_default(),
            name: &name,
            job_type: job.as_deref(),
            round_limit: rounds,
            round_mode: body.round_mode.unwrap_or_default().as_str(),
            feedback_send_mode: mode,
            now,
        };
        let code = match &code {
            Some(code) => {
                if !db::projects::insert(c, &new).await? {
                    return Err(ApiError::Conflict("code_taken"));
                }
                code.clone()
            }
            None => {
                let stem = db::projects::code_stem(&company.name, today);
                db::projects::insert_with_code(c, &new, &stem)
                    .await?
                    .ok_or(ApiError::Conflict("code_taken"))?
            }
        };
        // An artist (a role that reaches only its own projects) joins the project they made, so
        // they see it and the plan below is written on a project they reach.
        db::projects::join_created(c, id).await?;
        let mut warnings = Vec::new();
        match (body.delivery_date, &template) {
            (Some(delivery), template) => {
                let items = template.as_ref().map_or_else(Vec::new, |t| t.items.clone());
                warnings = dated_plan(c, id, items, today, delivery, now).await?;
            }
            (None, Some(t)) => {
                db::templates::apply_to_project(c, t.id, id, today).await?;
            }
            (None, None) => {}
        }
        if let Some(t) = &template {
            db::templates::mark_used(c, t.id, now).await?;
        }
        // UX 10.6: an artist (a role that reaches only its own projects) who makes a project does
        // its work: they are on every milestone from the start, not "Not assigned" three times.
        if p.studio_role
            .as_ref()
            .is_some_and(|r| r.scope == ProjectScope::Assigned)
        {
            for m in db::milestones::list_studio(c, id).await? {
                // A refusal here (it cannot be one: they just joined) leaves the row unassigned.
                let _ = db::milestones::set_assignees(c, m.id, &[p.user_id], today, p.user_id, now)
                    .await?;
            }
        }
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "project.created",
                target_type: "project",
                target_id: Some(id.as_uuid()),
                data: json!({
                    "code": code,
                    "template": body.template_id,
                    "delivery_date": body.delivery_date,
                }),
                at: now,
            },
        )
        .await?;
        let (invitation, deliver) = match &person {
            None => (None, None),
            Some(person) => {
                let (made, send) = invite_person(
                    c,
                    &as_creator(&p, id),
                    id,
                    ClientCompanyId(company.id),
                    person,
                    now,
                )
                .await?;
                (Some(made), send)
            }
        };
        let made = CreatedProject {
            id: id.as_uuid(),
            code,
            company_id: company.id,
            warnings,
            invitation,
            client_notified: deliver.is_some(),
        };
        Ok::<_, ApiError>((made, deliver))
    })
    .await?;
    if let Some((id, delivery, invite)) = deliver {
        super::invitations::deliver(&state, id, delivery, Some(invite));
    }
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// The principal as it stands once it has made `project`: a role that reaches only the projects
/// it is on is on this one (`db::projects::join_created`), with the role's own rights.
pub(crate) fn as_creator(p: &Principal, project: ProjectId) -> Principal {
    let mut mine = p.clone();
    if let Some(role) = &p.studio_role
        && role.scope == ProjectScope::Assigned
    {
        mine.memberships
            .entry(project)
            .or_insert_with(|| role.clone());
    }
    mine
}

/// The client company as the request names it.
enum Company<'a> {
    Known(Uuid),
    Named(&'a str),
}

async fn company_for(
    c: &mut PgConnection,
    p: &Principal,
    wanted: &Company<'_>,
    now: DateTime<Utc>,
) -> Result<db::companies::Company, ApiError> {
    use db::companies::{self as co, Fail};
    let fail = |e: Fail| match e {
        Fail::NameTaken => ApiError::Conflict("name_taken"),
        Fail::NotFound | Fail::InvalidName => ApiError::Unprocessable("unknown_company"),
        Fail::Db(d) => d.into(),
    };
    let name = match wanted {
        Company::Known(id) => {
            // Any company the person sees: a prospect (sales sees them) becomes a client now.
            let (company, _) = co::get(c, *id)
                .await?
                .ok_or(ApiError::Unprocessable("unknown_company"))?;
            became_client(c, p, &company, now, fail).await?;
            return Ok(company);
        }
        Company::Named(name) => name,
    };
    if let Some(known) = co::client_by_name(c, name).await? {
        return Ok(known);
    }
    let new = co::NewCompany {
        name: name.to_string(),
        as_client: true,
        ..Default::default()
    };
    let id = match co::create(c, &new, now).await {
        Ok(id) => id,
        // Made by someone else a moment ago: that one.
        Err(Fail::NameTaken) => {
            return co::client_by_name(c, name)
                .await?
                .ok_or(ApiError::Conflict("name_taken"));
        }
        Err(e) => return Err(fail(e)),
    };
    let (made, _) = co::get(c, id).await?.ok_or(ApiError::NotFound)?;
    record(
        c,
        AuditEntry {
            actor: Some(p.user_id),
            preview_of: p.preview_of,
            action: "company.created",
            target_type: "company",
            target_id: Some(made.id),
            data: json!({ "name": made.name, "client": true }),
            at: now,
        },
    )
    .await?;
    Ok(made)
}

/// A prospect given a project becomes a client (once), with an audit entry.
pub(crate) async fn became_client(
    c: &mut PgConnection,
    p: &Principal,
    company: &db::companies::Company,
    now: DateTime<Utc>,
    fail: impl Fn(db::companies::Fail) -> ApiError,
) -> Result<(), ApiError> {
    if company.is_client() {
        return Ok(());
    }
    if db::companies::mark_client(c, company.id, now)
        .await
        .map_err(fail)?
    {
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "company.became_client",
                target_type: "company",
                target_id: Some(company.id),
                data: json!({ "name": company.name, "source": "project" }),
                at: now,
            },
        )
        .await?;
    }
    Ok(())
}

/// The milestones of a new plan, dated backwards from the delivery; the warnings to show. The
/// dates are real (not placeholders): the Lead gave the delivery date, and the plan can be sent.
async fn dated_plan(
    c: &mut PgConnection,
    project: ProjectId,
    mut items: Vec<TemplateItem>,
    today: NaiveDate,
    delivery: NaiveDate,
    now: DateTime<Utc>,
) -> Result<Vec<String>, ApiError> {
    let calendar = db::calendar::get(c).await?;
    let holidays: Vec<NaiveDate> = calendar.holidays.iter().map(|(d, _)| *d).collect();
    let cal = Calendar {
        weekdays: &calendar.weekdays,
        holidays: &holidays,
    };
    let mut warnings = Vec::new();
    let dates = if items.is_empty() {
        items.push(TemplateItem {
            name: "Final delivery".to_string(),
            kind: MilestoneKind::Delivery,
            length_days: None,
        });
        if delivery < today {
            warnings.push("delivery_too_soon".to_string());
        }
        vec![(delivery, delivery)]
    } else {
        let kinds: Vec<(MilestoneKind, Option<i32>)> =
            items.iter().map(|i| (i.kind, i.length_days)).collect();
        let (dates, too_soon) = spread_plan(&kinds, today, delivery, &cal);
        if too_soon {
            warnings.push("delivery_too_soon".to_string());
        }
        dates
    };
    if !cal.is_working(delivery) {
        warnings.push("delivery_not_working_day".to_string());
    }
    for (item, (start, end)) in items.iter().zip(dates) {
        let input = MilestoneInput {
            name: &item.name,
            kind: item.kind,
            planned_start: start,
            planned_end: end,
        };
        match db::milestones::create(c, project, MilestoneId::new(), &input, now).await? {
            EditOutcome::Applied { .. } => {}
            EditOutcome::Refused(code) => return Err(ApiError::Unprocessable(code)),
            EditOutcome::NotFound => return Err(ApiError::NotFound),
        }
    }
    Ok(warnings)
}

/// The dates of a new plan's milestones (`(kind, length in working days)` each, in plan order),
/// worked back from the delivery over the studio's working days; and whether the time is too
/// short. Everything up to the delivery shares the time; a milestone listed after the delivery
/// happens on that day. The Create form's plan and the project draft's (`routes::project_draft`)
/// are dated the same way.
pub(crate) fn spread_plan(
    items: &[(MilestoneKind, Option<i32>)],
    today: NaiveDate,
    delivery: NaiveDate,
    cal: &Calendar<'_>,
) -> (Vec<(NaiveDate, NaiveDate)>, bool) {
    let upto = items
        .iter()
        .position(|(kind, _)| *kind == MilestoneKind::Delivery)
        .map_or(items.len(), |i| i + 1);
    let lengths: Vec<Option<i32>> = items[..upto].iter().map(|(_, l)| *l).collect();
    let spread = spread_back(&lengths, today, delivery, cal);
    let mut dates = spread.dates;
    dates.resize(items.len(), (delivery, delivery));
    (dates, spread.too_soon)
}

/// A client person whose name and contact are in order.
#[derive(Debug, Clone)]
pub(crate) struct Person {
    pub(crate) name: String,
    pub(crate) identifier: Identifier,
    pub(crate) phone: Option<String>,
    pub(crate) role: Option<RoleId>,
    pub(crate) send_now: bool,
}

/// The same checks as the invitation route, before anything is written.
pub(crate) fn checked_person(
    workspace_domain: &str,
    person: &ClientPerson,
) -> Result<Person, ApiError> {
    let name = super::invitations::display_name(&person.name)?;
    let identifier = super::invitations::invite_email(&person.contact)?;
    let phone = super::invitations::invite_phone(person.phone.as_deref())?;
    if let Identifier::Email(e) = &identifier
        && super::invitations::in_workspace_domain(e, workspace_domain)
    {
        return Err(ApiError::Unprocessable("workspace_address"));
    }
    Ok(Person {
        name,
        identifier,
        phone,
        role: person.role_id.map(RoleId),
        send_now: person.send_now,
    })
}

pub(crate) async fn invite_person(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    company: ClientCompanyId,
    person: &Person,
    now: DateTime<Utc>,
) -> Result<(CreatedInvitation, Option<super::invitations::ToDeliver>), ApiError> {
    use db::invitations::{self as inv, InviterSide, ProjectInvite, ProjectOutcome};
    let role = match person.role {
        Some(role) => role,
        None => inv::client_lead_role(c)
            .await?
            .ok_or(ApiError::Unprocessable("unknown_role"))?,
    };
    match inv::role_info(c, role).await? {
        None => return Err(ApiError::Unprocessable("unknown_role")),
        Some(r) if r.side != Side::Client => {
            return Err(ApiError::Unprocessable("role_side_mismatch"));
        }
        Some(_) => {}
    }
    let outcome = inv::create_project(
        c,
        super::invitations::actor_of(p),
        InviterSide::Studio,
        project,
        company,
        &ProjectInvite {
            display_name: &person.name,
            identifier: &person.identifier,
            phone: person.phone.as_deref(),
            role_id: role,
        },
        now,
    )
    .await?;
    let issued = match outcome {
        ProjectOutcome::Created(issued) => issued,
        // The whole project is refused: nothing is half made.
        ProjectOutcome::Concealed(reason) => {
            return Err(ApiError::Conflict(
                super::invitations::studio_conflict(reason).unwrap_or("already_invited"),
            ));
        }
    };
    let expires_at = instant(issued.expires_at);
    let send =
        person.send_now && inv::reserve_delivery(c, &issued.delivery.identifier, now).await?;
    let deliver = if send {
        let caps = inv::role_caps(c, role).await?;
        let invite = super::invitations::waiting_for(c, p, project, role, &caps)
            .await?
            .invite(&issued.delivery, Some(&person.name));
        Some((issued.id, issued.delivery, invite))
    } else {
        None
    };
    Ok((
        CreatedInvitation {
            expires_at,
            sent: send,
        },
        deliver,
    ))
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
    /// `project` or `milestone`: only while the project has no round (`422 round_mode_locked`).
    #[serde(default, deserialize_with = "crate::routes::milestones::not_null")]
    pub round_mode: Option<RoundMode>,
    /// Another client company, while nothing has reached a client (`422 company_fixed`).
    #[serde(default, deserialize_with = "crate::routes::milestones::not_null")]
    pub company_id: Option<Uuid>,
    /// A few words about the brief, for the studio only. An empty string clears it.
    #[serde(default, deserialize_with = "crate::routes::milestones::not_null")]
    pub brief_note: Option<String>,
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
    let brief_note = body
        .brief_note
        .as_deref()
        .map(|n| {
            let n = n.trim();
            if n.chars().count() > BRIEF_NOTE_MAX_CHARS {
                Err(ApiError::Unprocessable("invalid_brief_note"))
            } else {
                Ok((!n.is_empty()).then(|| n.to_owned()))
            }
        })
        .transpose()?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let patch = ProjectPatch {
            brief_note: brief_note.as_ref().map(|n| n.as_deref()),
            name: name.as_deref(),
            job_type: job.as_ref().map(|j| j.as_deref()),
            round_limit: rounds,
            feedback_send_mode: mode,
            round_mode: body.round_mode.map(RoundMode::as_str),
        };
        // 0125: the mode is fixed once a round exists (the trigger is the backstop).
        let mut mode_change = serde_json::Value::Null;
        if let Some(want) = body.round_mode {
            let before = db::rounds::round_mode(c, id).await?;
            if before != want {
                domain::review::may_change_round_mode(db::rounds::any_round(c, id).await?)
                    .map_err(ApiError::Unprocessable)?;
                mode_change = json!(want.as_str());
            }
        }
        // The company first: it takes the stronger row lock.
        let mut company_change = serde_json::Value::Null;
        if let Some(company) = body.company_id {
            let Some((known, _)) = db::companies::get(c, company).await? else {
                return Err(ApiError::Unprocessable("unknown_company"));
            };
            became_client(c, &p, &known, now, |e| match e {
                db::companies::Fail::NameTaken => ApiError::Conflict("name_taken"),
                db::companies::Fail::Db(d) => d.into(),
                _ => ApiError::Unprocessable("unknown_company"),
            })
            .await?;
            match db::projects::change_company(c, id, ClientCompanyId(company), now).await? {
                CompanyOutcome::Changed { from } => {
                    company_change = json!({ "before": from, "after": company });
                }
                CompanyOutcome::Same => {}
                CompanyOutcome::Fixed => return Err(ApiError::Unprocessable("company_fixed")),
                CompanyOutcome::NotFound => return Err(ApiError::NotFound),
            }
        }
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
                data: json!({ "round_limit": rounds, "round_mode": mode_change, "feedback_send_mode": mode, "renamed": name.is_some(), "company": company_change, "brief_note": brief_note.is_some() }),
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
// Never built: it only names the two shapes for the contract.
#[allow(clippy::large_enum_variant)]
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
        StepRounds,
        OnHold,
        ClientLate,
        HealthReasonView,
        HealthReasonCode,
        NoteView,
        Counters,
        CreateProject,
        ClientPerson,
        CreatedProject,
        CreatedInvitation,
        UpdateProject,
        ProjectListDoc,
        ProjectDetailDoc
    ))
)]
pub struct Doc;
