//! The studio schedule (Plan 5).
//!
//! - `GET /api/schedule?from=YYYY-MM-DD&to=YYYY-MM-DD` (`schedule.view_all`, studio-global;
//!   everyone else, clients included, gets the identical `404`): every milestone and task whose
//!   planned dates overlap the window, on non-archived projects the caller can see (row-level
//!   security still applies: an Assigned-scope viewer sees only their projects), with the
//!   people, the projects, the studio calendar of the window, "today" (IST, from the server's
//!   clock) and the double-booked intervals. One read-only transaction.
//!   `422 bad_window | window_too_large | invalid_date | schedule_too_large`.
//! - Names of people only with `people.view_artist_names` (otherwise `name` is `null`).
//! - `can_edit` is `schedule.edit`; a bar is `editable` when the caller also holds the
//!   project's capability for that change (`milestone.edit`, `task.edit`) and it is not done.
//!   A task's `can_stretch` says it may also be dragged outside its milestone (that grows the
//!   milestone: `milestone.edit` too); without it such a drop is `422 needs_milestone_edit`.

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection},
    routing::{get, post},
};
use chrono::NaiveDate;
use db::schedule::{AgreedHow, PendingChange, Window, WindowOutcome};
use db::schedule_change::{
    AssigneeChange, ChangeInput, ChangeOutcome, CrossingChoice, Expected, Item, Warning,
};
use db::tx::{with_user, with_user_read_only};
use domain::can::{can, sees_artist_names};
use domain::capability::Cap;
use domain::ids::{DateChangeId, MilestoneId, ProjectId, TaskId, UserId};
use domain::on_behalf::Channel;
use domain::planning::{ChangeKind, MilestoneKind, PlanStatus, WorkStatus, today_ist};
use domain::principal::Principal;
use domain::schedule::{
    Booking, Calendar, Consent, ItemRef, Span, check_window, overbookings_within,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::history::{AgreementBody, agreement},
    scope::{check_date, instant, parse_project_id, require, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/schedule", get(read))
        .route("/api/projects/{id}/schedule/change", post(change))
}

/// The window to read: both days inclusive, at most 400 days.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ScheduleQuery {
    /// First day, `YYYY-MM-DD`. Required (`422 bad_window` without it).
    #[param(required = true)]
    pub from: Option<String>,
    /// Last day, `YYYY-MM-DD`. Required (`422 bad_window` without it).
    #[param(required = true)]
    pub to: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ScheduleHoliday {
    pub date: NaiveDate,
    pub name: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SchedulePerson {
    pub id: UserId,
    /// `null` without `people.view_artist_names`.
    pub name: Option<String>,
    pub is_freelancer: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_ends_on: Option<NaiveDate>,
    /// Their role gives out work (an Admin or a Lead): the web offers artists before them.
    pub manages: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ScheduleProject {
    pub id: ProjectId,
    pub code: String,
    pub name: String,
    pub plan_status: PlanStatus,
}

/// How a client date was agreed: `recorded` when the studio recorded it for the client (with
/// the channel), otherwise the client agreed in the portal. `on` is the day agreed (IST).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ScheduleAgreedHow {
    pub recorded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub via: Option<Channel>,
    pub on: NaiveDate,
}

impl From<AgreedHow> for ScheduleAgreedHow {
    fn from(a: AgreedHow) -> Self {
        ScheduleAgreedHow {
            recorded: a.recorded,
            via: a.via,
            on: a.on,
        }
    }
}

/// A change waiting for the client on this milestone.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SchedulePendingChange {
    pub kind: ChangeKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to_date: Option<NaiveDate>,
    pub requested_at: String,
}

impl From<PendingChange> for SchedulePendingChange {
    fn from(p: PendingChange) -> Self {
        SchedulePendingChange {
            kind: p.kind,
            to_date: p.to_date,
            requested_at: instant(p.requested_at),
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ScheduleMilestone {
    pub id: MilestoneId,
    pub project_id: ProjectId,
    pub name: String,
    pub kind: MilestoneKind,
    pub status: WorkStatus,
    pub start: NaiveDate,
    pub end: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreed_date: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreed_how: Option<ScheduleAgreedHow>,
    pub dates_placeholder: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_change: Option<SchedulePendingChange>,
    /// Whole-milestone assignees.
    pub assignees: Vec<UserId>,
    pub task_count: i32,
    pub editable: bool,
    /// May also be given to someone else here (`task.assign`; a milestone with tasks is
    /// assigned per task).
    pub can_assign: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ScheduleTask {
    pub id: TaskId,
    pub milestone_id: MilestoneId,
    pub project_id: ProjectId,
    pub name: String,
    pub status: WorkStatus,
    pub start: NaiveDate,
    pub end: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignee: Option<UserId>,
    pub editable: bool,
    /// `task.assign` and `task.edit` on the project (gate S-6: as on the project page).
    pub can_assign: bool,
    /// Editable, and may also grow its milestone when dragged outside it (`milestone.edit`,
    /// gate C-2). Without it the web keeps the drop inside the milestone or explains why not.
    pub can_stretch: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScheduleItemKind {
    Milestone,
    Task,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ScheduleItemRef {
    pub kind: ScheduleItemKind,
    pub id: Uuid,
}

impl From<ItemRef> for ScheduleItemRef {
    fn from(i: ItemRef) -> Self {
        match i {
            ItemRef::Milestone(id) => ScheduleItemRef {
                kind: ScheduleItemKind::Milestone,
                id: id.as_uuid(),
            },
            ItemRef::Task(id) => ScheduleItemRef {
                kind: ScheduleItemKind::Task,
                id: id.as_uuid(),
            },
        }
    }
}

/// One person double-booked from `start` to `end` (both working days, inside the window).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ScheduleOverbooked {
    pub person: UserId,
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub items: Vec<ScheduleItemRef>,
}

/// A person is busy on a project the caller cannot see: the days only (an artist reads the whole
/// studio's schedule but reaches only their own projects).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ScheduleBusy {
    pub person: UserId,
    pub start: NaiveDate,
    pub end: NaiveDate,
}

/// The schedule of one window, as studio people with `schedule.view_all` read it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ScheduleView {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The studio's calendar day (IST). The web never computes "today" from the browser.
    pub today: NaiveDate,
    /// Working weekdays, ISO numbers (1 = Monday ... 7 = Sunday).
    pub weekdays: Vec<u8>,
    /// Holidays inside the window.
    pub holidays: Vec<ScheduleHoliday>,
    /// `schedule.edit`.
    pub can_edit: bool,
    /// `people.view_artist_names`: without it every `name` is `null`.
    pub names_visible: bool,
    pub people: Vec<SchedulePerson>,
    pub projects: Vec<ScheduleProject>,
    pub milestones: Vec<ScheduleMilestone>,
    pub tasks: Vec<ScheduleTask>,
    pub overbooked: Vec<ScheduleOverbooked>,
    /// When people are busy on projects this caller cannot see (no project data). Empty for a role
    /// that reaches every project.
    pub busy: Vec<ScheduleBusy>,
}

fn parse_day(raw: Option<&str>) -> Result<NaiveDate, ApiError> {
    let raw = raw.ok_or(ApiError::Unprocessable("bad_window"))?;
    NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| ApiError::Unprocessable("bad_window"))
}

/// Every booking in the window (D8); the rule lives in [`db::schedule::bookings`], which the
/// schedule's change path uses for its warnings too.
pub fn bookings(w: &Window) -> Vec<Booking> {
    db::schedule::bookings(w)
}

fn view(
    p: &Principal,
    span: Span,
    today: NaiveDate,
    w: Window,
    busy: Vec<(UserId, NaiveDate, NaiveDate)>,
) -> ScheduleView {
    let can_edit = can(p, Cap::ScheduleEdit, None);
    let names = sees_artist_names(p);
    let holiday_days: Vec<NaiveDate> = w.holidays.iter().map(|(d, _)| *d).collect();
    let cal = Calendar {
        weekdays: &w.weekdays,
        holidays: &holiday_days,
    };
    let overbooked = overbookings_within(&bookings(&w), &cal, span)
        .into_iter()
        .map(|o| ScheduleOverbooked {
            person: o.person,
            start: o.span.start,
            end: o.span.end,
            items: o.items.into_iter().map(Into::into).collect(),
        })
        .collect();
    ScheduleView {
        from: span.start,
        to: span.end,
        today,
        weekdays: w
            .weekdays
            .iter()
            .map(|d| u8::try_from(d.number_from_monday()).unwrap_or(1))
            .collect(),
        holidays: w
            .holidays
            .into_iter()
            .map(|(date, name)| ScheduleHoliday { date, name })
            .collect(),
        can_edit,
        names_visible: names,
        people: w
            .people
            .into_iter()
            .map(|person| SchedulePerson {
                id: person.id,
                name: names.then_some(person.name),
                is_freelancer: person.is_freelancer,
                access_ends_on: person.access_ends_on,
                manages: person.manages,
            })
            .collect(),
        projects: w
            .projects
            .into_iter()
            .map(|pr| ScheduleProject {
                id: pr.id,
                code: pr.code,
                name: pr.name,
                plan_status: pr.plan_status,
            })
            .collect(),
        milestones: w
            .milestones
            .into_iter()
            .map(|m| ScheduleMilestone {
                editable: can_edit
                    && m.status != WorkStatus::Done
                    && can(p, Cap::MilestoneEdit, Some(m.project_id)),
                can_assign: can_edit
                    && m.status != WorkStatus::Done
                    && m.task_count == 0
                    && can(p, Cap::TaskAssign, Some(m.project_id)),
                id: m.id,
                project_id: m.project_id,
                name: m.name,
                kind: m.kind,
                status: m.status,
                start: m.span.start,
                end: m.span.end,
                agreed_date: m.agreed_date,
                agreed_how: m.agreed_how.map(Into::into),
                dates_placeholder: m.dates_placeholder,
                pending_change: m.pending_change.map(Into::into),
                assignees: m.assignees,
                task_count: m.task_count,
            })
            .collect(),
        tasks: w
            .tasks
            .into_iter()
            .map(|t| ScheduleTask {
                editable: can_edit
                    && t.status != WorkStatus::Done
                    && can(p, Cap::TaskEdit, Some(t.project_id)),
                can_assign: can_edit
                    && t.status != WorkStatus::Done
                    && can(p, Cap::TaskAssign, Some(t.project_id))
                    && can(p, Cap::TaskEdit, Some(t.project_id)),
                can_stretch: can_edit
                    && t.status != WorkStatus::Done
                    && can(p, Cap::TaskEdit, Some(t.project_id))
                    && can(p, Cap::MilestoneEdit, Some(t.project_id)),
                id: t.id,
                milestone_id: t.milestone_id,
                project_id: t.project_id,
                name: t.name,
                status: t.status,
                start: t.span.start,
                end: t.span.end,
                assignee: t.assignee,
            })
            .collect(),
        overbooked,
        busy: busy
            .into_iter()
            .map(|(person, start, end)| ScheduleBusy { person, start, end })
            .collect(),
    }
}

#[utoipa::path(
    get, path = "/api/schedule", tag = "schedule",
    security(("session" = [])),
    params(ScheduleQuery),
    responses((status = 200, body = ScheduleView), (status = 404), (status = 422))
)]
pub(crate) async fn read(
    State(state): State<AppState>,
    Authed(p): Authed,
    Query(q): Query<ScheduleQuery>,
) -> Result<Json<ScheduleView>, ApiError> {
    require(&p, Cap::ScheduleViewAll)?;
    let from = check_date(parse_day(q.from.as_deref())?)?;
    let to = check_date(parse_day(q.to.as_deref())?)?;
    let span = check_window(from, to).map_err(ApiError::Unprocessable)?;
    let today = today_ist(state.clock.now());
    let outcome = with_user_read_only(&state.db, p.user_id, async |c| {
        let outcome = db::schedule::window(c, span).await?;
        let busy = match &outcome {
            WindowOutcome::Rows(_) => db::schedule::busy_elsewhere(c, span).await?,
            WindowOutcome::TooLarge => Vec::new(),
        };
        Ok::<_, sqlx::Error>((outcome, busy))
    })
    .await
    .inspect_err(|e| {
        tracing::error!(error = %e, days = span.days(), from = %span.start, "schedule window read failed");
    })?;
    let (outcome, busy) = outcome;
    match outcome {
        WindowOutcome::TooLarge => Err(ApiError::Unprocessable("schedule_too_large")),
        WindowOutcome::Rows(w) => Ok(Json(view(&p, span, today, w, busy))),
    }
}

// --- POST /api/projects/{id}/schedule/change (S2) ------------------------------------------

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ChangeItem {
    pub kind: ScheduleItemKind,
    pub id: Uuid,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ChangeDates {
    pub start: NaiveDate,
    pub end: NaiveDate,
}

/// One assignee replaced, added (`from` null) or removed (`to` null).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ChangeAssignee {
    pub from: Option<Uuid>,
    pub to: Option<Uuid>,
}

/// What the person saw, so a stale change is a `409`.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ChangeExpected {
    pub start: NaiveDate,
    pub end: NaiveDate,
    pub assignees: Vec<Uuid>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ChangeBody {
    pub item: ChangeItem,
    pub dates: Option<ChangeDates>,
    pub assignee: Option<ChangeAssignee>,
    pub expected: ChangeExpected,
    /// Consents already given (`withdraws_sent_plan`, `extends_milestone`, `removes_access`).
    #[serde(default)]
    pub accept: Vec<Consent>,
    /// The person's choice when the change passes a client date (D5). Absent: the answer is
    /// `needs_consent` with the crossing, and nothing is written.
    #[serde(default)]
    pub crossing: Option<CrossingBody>,
}

/// "Ask the client" (`date_change.request`) or "They already agreed: record it"
/// (`date_change.request` and `client_decision.record`). There is no other mode.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum CrossingBody {
    /// Raise a move request to the wanted date; the client sees `reason` (1-500 characters).
    Ask { reason: String },
    /// Record that the client agreed, and move the bar with it, in one transaction.
    Record {
        agreed: AgreementBody,
        /// What the client reads in their history; the agreement's note when absent.
        #[serde(default)]
        reason: Option<String>,
    },
}

const REASON_MAX_CHARS: usize = 500;

/// The date-change reason rule (`422 invalid_reason`), as `POST .../date-changes` has it.
fn reason(raw: &str) -> Result<String, ApiError> {
    let reason = raw.trim();
    if reason.is_empty()
        || crate::scope::bad_multiline(reason)
        || reason.chars().count() > REASON_MAX_CHARS
    {
        return Err(ApiError::Unprocessable("invalid_reason"));
    }
    Ok(reason.to_string())
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReleasedPerson {
    pub id: UserId,
    /// `null` without `people.view_artist_names`.
    pub name: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ScheduleWarning {
    DoubleBooked {
        person: UserId,
        start: NaiveDate,
        end: NaiveDate,
        with: Vec<ScheduleItemRef>,
    },
    NonWorkingDay {
        date: NaiveDate,
        holiday: Option<String>,
    },
    PastAccessEnd {
        person: UserId,
        ends_on: NaiveDate,
    },
}

impl From<Warning> for ScheduleWarning {
    fn from(w: Warning) -> Self {
        match w {
            Warning::DoubleBooked { person, span, with } => ScheduleWarning::DoubleBooked {
                person,
                start: span.start,
                end: span.end,
                with: with.into_iter().map(Into::into).collect(),
            },
            Warning::NonWorkingDay { date, holiday } => {
                ScheduleWarning::NonWorkingDay { date, holiday }
            }
            Warning::PastAccessEnd { person, ends_on } => {
                ScheduleWarning::PastAccessEnd { person, ends_on }
            }
        }
    }
}

/// An agreed client date in the way (D5). `blocked` is `plan_sent` or `request_pending`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ChangeCrossing {
    pub milestone: MilestoneId,
    pub milestone_name: String,
    pub agreed: NaiveDate,
    pub wanted: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked: Option<String>,
    /// The dragged task's name, when a task was dragged (it lives in `milestone`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_name: Option<String>,
    /// Where the dragged item lands if the client agrees to an "Ask the client" request: a
    /// milestone gets exactly this span (a shift carries its tasks); a task gets it and its
    /// milestone stretches to cover it.
    pub wanted_span: ChangeSpan,
    /// `date_change.request` on the project.
    pub can_request: bool,
    /// `date_change.request` and `client_decision.record` on the project.
    pub can_record: bool,
}

/// A span in an answer.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ChangeSpan {
    pub start: NaiveDate,
    pub end: NaiveDate,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ChangeAnswer {
    Applied {
        plan_status: PlanStatus,
        shifted_tasks: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        grown_milestone: Option<ChangeSpan>,
        released: Vec<ReleasedPerson>,
        /// "Ask the client": the move request raised; the dates did not change.
        #[serde(skip_serializing_if = "Option::is_none")]
        requested: Option<DateChangeId>,
        /// "They already agreed": the request recorded as approved for the client.
        #[serde(skip_serializing_if = "Option::is_none")]
        recorded: Option<DateChangeId>,
        warnings: Vec<ScheduleWarning>,
    },
    /// Nothing was written. With a crossing, `needs` are the consents recording the client's
    /// agreement would also need (the web sends them with the record choice).
    NeedsConsent {
        needs: Vec<Consent>,
        #[serde(skip_serializing_if = "Option::is_none")]
        crossing: Option<ChangeCrossing>,
        /// With `removes_access` in `needs`: the person whose access to the project would end
        /// (their last work there). `name` is `null` without `people.view_artist_names`.
        #[serde(skip_serializing_if = "Option::is_none")]
        removes_access: Option<ReleasedPerson>,
        warnings: Vec<ScheduleWarning>,
    },
}

/// D1: the per-project rights a change needs besides `schedule.edit`: `milestone.edit` for a
/// milestone's dates, `task.edit` for a task's, `task.assign` for any assignee change, and
/// `task.edit` too for a task's assignee (gate S-6, as the project page asks). The one place to
/// change if the rule changes. Anything missing is the uniform `404`. (A task that grows its
/// milestone also needs `milestone.edit`; the db layer checks that from the plan and refuses
/// `422 needs_milestone_edit`.)
pub fn require_change_caps(
    p: &Principal,
    project: ProjectId,
    kind: ScheduleItemKind,
    dates: bool,
    assignee: bool,
) -> Result<(), ApiError> {
    require(p, Cap::ScheduleEdit)?;
    if dates {
        require_in(
            p,
            match kind {
                ScheduleItemKind::Milestone => Cap::MilestoneEdit,
                ScheduleItemKind::Task => Cap::TaskEdit,
            },
            project,
        )?;
    }
    if assignee {
        require_in(p, Cap::TaskAssign, project)?;
        if kind == ScheduleItemKind::Task {
            require_in(p, Cap::TaskEdit, project)?;
        }
    }
    Ok(())
}

const MAX_EXPECTED_ASSIGNEES: usize = 50;

#[utoipa::path(
    post, path = "/api/projects/{id}/schedule/change", tag = "schedule",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = ChangeBody,
    responses(
        (status = 200, body = ChangeAnswer),
        (status = 404),
        (status = 409, description = "schedule_changed"),
        (status = 422)
    )
)]
async fn change(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw_project): Path<String>,
    body: Result<Json<ChangeBody>, JsonRejection>,
) -> Result<Json<ChangeAnswer>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require(&p, Cap::ScheduleEdit)?;
    crate::abuse::schedule_change(p.user_id)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    require_change_caps(
        &p,
        project,
        body.item.kind,
        body.dates.is_some(),
        body.assignee.is_some(),
    )?;
    if body.expected.assignees.len() > MAX_EXPECTED_ASSIGNEES || body.accept.len() > 8 {
        return Err(ApiError::InvalidRequest);
    }
    // S3: each choice needs its own rights on the project (the uniform 404 otherwise).
    match &body.crossing {
        Some(CrossingBody::Ask { .. }) => require_in(&p, Cap::DateChangeRequest, project)?,
        Some(CrossingBody::Record { .. }) => {
            require_in(&p, Cap::DateChangeRequest, project)?;
            require_in(&p, Cap::ClientDecisionRecord, project)?;
            // Records a client decision without `record` in its path: the record limit (H4).
            if crate::abuse::over_record_limit(&state, p.user_id).await? {
                return Err(ApiError::RateLimited);
            }
        }
        None => {}
    }
    let ask_reason = match &body.crossing {
        Some(CrossingBody::Ask { reason: r }) => Some(reason(r)?),
        _ => None,
    };
    let record_reason = match &body.crossing {
        Some(CrossingBody::Record {
            reason: Some(r), ..
        }) => Some(reason(r)?),
        _ => None,
    };
    let dates = match &body.dates {
        Some(dd) => Some(
            Span::new(check_date(dd.start)?, check_date(dd.end)?)
                .ok_or(ApiError::Unprocessable("bad_dates"))?,
        ),
        None => None,
    };
    let seen = Span::new(
        check_date(body.expected.start)?,
        check_date(body.expected.end)?,
    )
    .ok_or(ApiError::Unprocessable("bad_dates"))?;
    let item = match body.item.kind {
        ScheduleItemKind::Milestone => Item::Milestone(MilestoneId(body.item.id)),
        ScheduleItemKind::Task => Item::Task(TaskId(body.item.id)),
    };
    let input = ChangeInput {
        item,
        dates,
        assignee: body.assignee.as_ref().map(|a| AssigneeChange {
            from: a.from.map(UserId),
            to: a.to.map(UserId),
        }),
        expected: Expected {
            span: seen,
            assignees: body
                .expected
                .assignees
                .iter()
                .copied()
                .map(UserId)
                .collect(),
        },
        accept: body.accept.clone(),
        may_extend_milestone: can(&p, Cap::MilestoneEdit, Some(project)),
        crossing: ask_reason.map(|reason| CrossingChoice::Ask { reason }),
    };
    let now = state.clock.now();
    let today = today_ist(now);
    let see_names = sees_artist_names(&p);
    let (outcome, names) = with_user(&state.db, p.user_id, async |c| {
        // The agreement is validated inside the transaction (it needs the project's creation
        // day), before anything is written.
        let mut input = input;
        if let Some(CrossingBody::Record { agreed, .. }) = &body.crossing {
            input.crossing = Some(CrossingChoice::Record {
                agreement: agreement(c, project, agreed, now).await?,
                reason: record_reason.clone(),
            });
        }
        let out = db::schedule_change::change(c, project, &input, p.user_id, today, now).await?;
        // Only an application or a consent question leaves the transaction with Ok: the other
        // answers write nothing, and the error rolls the transaction back to keep it so.
        let released: Vec<Uuid> = match &out {
            ChangeOutcome::Applied { released, .. } => {
                released.iter().map(|u| u.as_uuid()).collect()
            }
            ChangeOutcome::NeedsConsent { removes_access, .. } => {
                removes_access.iter().map(|u| u.as_uuid()).collect()
            }
            ChangeOutcome::Changed => return Err(ApiError::Conflict("schedule_changed")),
            ChangeOutcome::NotFound => return Err(ApiError::NotFound),
            ChangeOutcome::Refused(code) => return Err(ApiError::Unprocessable(code)),
        };
        let names = if see_names && !released.is_empty() {
            db::tasks::display_names(c, &released).await?
        } else {
            Default::default()
        };
        Ok::<_, ApiError>((out, names))
    })
    .await?;
    let answer = match outcome {
        ChangeOutcome::Applied {
            plan_status,
            shifted_tasks,
            grown_milestone,
            released,
            requested,
            recorded,
            warnings,
        } => ChangeAnswer::Applied {
            plan_status,
            shifted_tasks,
            grown_milestone: grown_milestone.map(|s| ChangeSpan {
                start: s.start,
                end: s.end,
            }),
            released: released
                .into_iter()
                .map(|id| ReleasedPerson {
                    name: names.get(&id.as_uuid()).cloned(),
                    id,
                })
                .collect(),
            requested,
            recorded,
            warnings: warnings.into_iter().map(Into::into).collect(),
        },
        ChangeOutcome::NeedsConsent {
            needs,
            crossing,
            removes_access,
            warnings,
        } => ChangeAnswer::NeedsConsent {
            needs,
            removes_access: removes_access.map(|id| ReleasedPerson {
                name: names.get(&id.as_uuid()).cloned(),
                id,
            }),
            crossing: crossing.map(|c| ChangeCrossing {
                milestone: c.milestone,
                milestone_name: c.milestone_name,
                agreed: c.agreed,
                wanted: c.wanted,
                blocked: c.blocked.map(str::to_string),
                task_name: c.task.map(|(_, name)| name),
                wanted_span: ChangeSpan {
                    start: c.wanted_span.start,
                    end: c.wanted_span.end,
                },
                can_request: can(&p, Cap::DateChangeRequest, Some(project)),
                can_record: can(&p, Cap::DateChangeRequest, Some(project))
                    && can(&p, Cap::ClientDecisionRecord, Some(project)),
            }),
            warnings: warnings.into_iter().map(Into::into).collect(),
        },
        ChangeOutcome::Changed | ChangeOutcome::NotFound | ChangeOutcome::Refused(_) => {
            return Err(ApiError::Internal("schedule change outcome"));
        }
    };
    Ok(Json(answer))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(read, change),
    components(schemas(
        ScheduleView,
        ScheduleHoliday,
        SchedulePerson,
        ScheduleProject,
        ScheduleAgreedHow,
        SchedulePendingChange,
        ScheduleMilestone,
        ScheduleTask,
        ScheduleItemKind,
        ScheduleItemRef,
        ScheduleOverbooked,
        ChangeItem,
        ChangeDates,
        ChangeAssignee,
        ChangeExpected,
        ChangeBody,
        CrossingBody,
        ReleasedPerson,
        ScheduleWarning,
        ChangeCrossing,
        ChangeSpan,
        ChangeAnswer,
        Consent
    ))
)]
pub struct Doc;
