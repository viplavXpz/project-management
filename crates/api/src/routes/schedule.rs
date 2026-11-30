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

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use chrono::NaiveDate;
use db::schedule::{AgreedHow, PendingChange, Window, WindowOutcome};
use db::tx::with_user_read_only;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, TaskId, UserId};
use domain::on_behalf::Channel;
use domain::planning::{ChangeKind, MilestoneKind, PlanStatus, WorkStatus, today_ist};
use domain::principal::Principal;
use domain::schedule::{
    Booking, BookingSource, Calendar, ItemRef, Span, check_window, counts_as_booking,
    overbookings_within,
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{check_date, instant, require},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/schedule", get(read))
}

/// The window to read: both days inclusive, at most 400 days.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ScheduleQuery {
    /// First day, `YYYY-MM-DD`.
    pub from: Option<String>,
    /// Last day, `YYYY-MM-DD`.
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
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
}

fn parse_day(raw: Option<&str>) -> Result<NaiveDate, ApiError> {
    let raw = raw.ok_or(ApiError::Unprocessable("bad_window"))?;
    NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d").map_err(|_| ApiError::Unprocessable("bad_window"))
}

/// Whether the caller may see studio people's names. The people of the schedule are
/// studio-wide, so the capability held on any project the caller reaches is enough: a role
/// reaching every project holds it for any id; an Assigned-scope role on one of its projects.
fn names_visible(p: &Principal) -> bool {
    can(p, Cap::PeopleViewArtistNames, Some(ProjectId(Uuid::nil())))
        || p
            .memberships
            .keys()
            .any(|id| can(p, Cap::PeopleViewArtistNames, Some(*id)))
}

/// Every booking in the window (D8): open tasks with an assignee, and open milestones without
/// tasks for each whole assignee; template dates and client-review windows never count.
pub fn bookings(w: &Window) -> Vec<Booking> {
    let mut out = Vec::new();
    for t in &w.tasks {
        if let Some(person) = t.assignee
            && counts_as_booking(BookingSource::Task, t.status, t.dates_placeholder)
        {
            out.push(Booking {
                person,
                item: ItemRef::Task(t.id),
                span: t.span,
            });
        }
    }
    for m in &w.milestones {
        if m.task_count == 0
            && counts_as_booking(
                BookingSource::WholeMilestone(m.kind),
                m.status,
                m.dates_placeholder,
            )
        {
            for person in &m.assignees {
                out.push(Booking {
                    person: *person,
                    item: ItemRef::Milestone(m.id),
                    span: m.span,
                });
            }
        }
    }
    out
}

fn view(p: &Principal, span: Span, today: NaiveDate, w: Window) -> ScheduleView {
    let can_edit = can(p, Cap::ScheduleEdit, None);
    let names = names_visible(p);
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
    }
}

#[utoipa::path(
    get, path = "/api/schedule", tag = "schedule",
    security(("session" = [])),
    params(ScheduleQuery),
    responses((status = 200, body = ScheduleView), (status = 404), (status = 422))
)]
async fn read(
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
        db::schedule::window(c, span).await
    })
    .await
    .inspect_err(|e| {
        tracing::error!(error = %e, days = span.days(), from = %span.start, "schedule window read failed");
    })?;
    match outcome {
        WindowOutcome::TooLarge => Err(ApiError::Unprocessable("schedule_too_large")),
        WindowOutcome::Rows(w) => Ok(Json(view(&p, span, today, w))),
    }
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(read),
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
        ScheduleOverbooked
    ))
)]
pub struct Doc;
