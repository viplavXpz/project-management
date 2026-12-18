//! My work (Plan 5 S4, D15, D16): the caller's own open work, grouped by due day (IST), and
//! the artist's own status buttons.
//!
//! - `GET /api/me/work`: any active studio user (a client gets the identical `404`). It only
//!   ever returns the caller's own rows: tasks assigned to them, and milestones without tasks
//!   assigned to them whole, not done, on non-archived projects. Groups Overdue, Today, This
//!   week, Later (all four always present, possibly empty); at most 500 items (`truncated`).
//! - `PUT /api/me/work/tasks/{tid}/status` and `PUT /api/me/work/milestones/{mid}/status`
//!   (`{status}`): only the item's assignee, holding `work.status_own` on the project; anyone
//!   else gets the identical `404`. The project page's rules apply unchanged (a split
//!   milestone's status comes from its tasks; Delivered needs a confirmed plan). A milestone
//!   is settable only when internal: review and delivery milestones are `422 status_not_here`,
//!   and so is Done on a task of one (gate S-1; `can_set_done` says so per item).
//! - Client fixes assigned to the caller (Plan 4's `db::assignments::fixes_for`) ride in each
//!   group's `fixes`, grouped by the version's feedback day, else the milestone's end (D17).
//!   Unrecorded logged comments never appear.
//! - Drafts a colleague asked the caller to check (`checks`, oldest first): they have no due day, so
//!   they stand beside the groups.
//! - Drafts that came back from QC and the client does not have (`drafts`): those the caller made
//!   or may share, so also a freelancer's draft for the artist who shares it.
//! - Work whose dates are a template's placeholder is listed under Later with `is_placeholder`
//!   ("Dates not set yet"), never Overdue (gate C-6).
//!   `422 has_tasks | plan_not_confirmed | milestone_done` as on the project page.
//!   A preview session is refused `403 preview_read_only` by the guard.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, put},
};
use chrono::{DateTime, NaiveDate, Utc};
use db::audit::{AuditEntry, record};
use db::my_work::{StatusOutcome, WorkRow};
use db::tx::{with_user, with_user_read_only};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, TaskId};
use domain::my_work::{WorkGroup, group_of, week_end};
use domain::planning::{MilestoneKind, WorkStatus, today_ist};
use domain::principal::{Principal, Side};
use domain::review::ReviewState;
use domain::schedule::{Calendar, ItemRef, Span};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, parse_id, require_in},
};

/// The most items one answer carries; beyond it `truncated` is true and Later is cut.
pub const MAX_ITEMS: i64 = 500;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/me/work", get(read))
        .route("/api/me/work/tasks/{tid}/status", put(set_task_status))
        .route(
            "/api/me/work/milestones/{mid}/status",
            put(set_milestone_status),
        )
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkItemKind {
    Task,
    Milestone,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkProject {
    pub id: ProjectId,
    pub code: String,
    pub name: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkMilestone {
    pub id: MilestoneId,
    pub name: String,
    pub kind: MilestoneKind,
}

/// Where an item leads: always its project; "Upload masters" for delivery work when the
/// caller may upload final files; the versions for client-review work.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkLinks {
    pub project: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub versions: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkItem {
    pub kind: WorkItemKind,
    /// The task's or the milestone's id.
    pub id: Uuid,
    pub project: WorkProject,
    pub milestone: WorkMilestone,
    pub name: String,
    pub status: WorkStatus,
    pub start: NaiveDate,
    pub end: NaiveDate,
    /// Working days from today (or the start, when later) to the end; 0 once overdue.
    pub working_days_left: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreed_date: Option<NaiveDate>,
    /// The caller holds `work.status_own` here and the item may be set from My work (a task,
    /// or an internal milestone without tasks).
    pub can_set_status: bool,
    /// Done may be chosen too (gate S-1): never for a task of a review or delivery milestone,
    /// whose last task would complete the milestone without the client's approval or the
    /// release (`422 status_not_here`). Not started and In progress stay settable.
    pub can_set_done: bool,
    /// The dates are a template's placeholder ("Dates not set yet", gate C-6): never Overdue,
    /// listed under Later.
    pub is_placeholder: bool,
    /// The client has the milestone's version since this day (IST): the work is not the
    /// person's to finish now, and never Overdue.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with_client_since: Option<NaiveDate>,
    /// The project is on hold: "On hold", listed under Later, never Overdue.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub on_hold: bool,
    /// The dates moved in the last 3 days: where they were.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<MovedFrom>,
    pub links: WorkLinks,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MovedFrom {
    pub start: NaiveDate,
    pub end: NaiveDate,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkGroupView {
    pub group: WorkGroupKey,
    pub items: Vec<WorkItem>,
    /// Client fixes assigned to the caller that are due in this group (Plan 5 D17).
    pub fixes: Vec<WorkFix>,
}

/// How the studio got the client's feedback when it logged it for them and recorded the round.
/// The card reads "From the client's call, 2 Dec", never a client's name.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkFixRecorded {
    /// `call | meeting | email | whatsapp | other`.
    pub via: String,
    pub agreed_on: NaiveDate,
}

/// A draft a colleague waits for the caller to check.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkCheck {
    pub request_id: Uuid,
    pub project: WorkProject,
    pub milestone_name: String,
    pub version_id: Uuid,
    /// The studio's number: "Film, Draft 2".
    pub draft: i32,
    /// Who asked (`"Studio"` without `people.view_artist_names`).
    pub asked_by: String,
    pub asked_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_at: Option<String>,
    /// `/projects/{p}/versions/{v}`.
    pub link: String,
}

/// A draft that needs work, or passed QC and is not shared.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkDraft {
    pub project: WorkProject,
    pub milestone: WorkMilestone,
    pub version_id: Uuid,
    /// The studio's number: "Film, Draft 2".
    pub draft: i32,
    /// `needs_work | passed`.
    pub state: domain::qc::QcState,
    /// Who checked (`"Studio"` without `people.view_artist_names`).
    pub checker: String,
    pub answered_at: Option<String>,
    /// The caller created it or uploaded a file to it.
    pub made_by_me: bool,
    /// The caller may share it with the client.
    pub may_share: bool,
    /// `/projects/{p}/versions/{v}`.
    pub link: String,
}

/// "In Draft 2, with Lena".
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkFixDraft {
    pub number: i32,
    /// The project's contact, who shares it (absent: the project has none).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with: Option<String>,
}

/// One client comment assigned to the caller: open, in progress or reopened. Carries what the
/// card shows and the link to the frame; no author (a client's name is not needed to fix it).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkFix {
    pub comment_id: Uuid,
    pub project: WorkProject,
    pub milestone_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<i32>,
    pub status: domain::review::CommentStatus,
    /// Marked done: made, waiting for the next version.
    pub done: bool,
    /// It came to you by itself, because you made the film it is on. Not said of one a person gave
    /// or passed on, nor of one that came as the milestone's only artist.
    pub auto: bool,
    /// The caller may pass it on: they hold it and may work on or give out comments here.
    pub can_pass_on: bool,
    /// Passed on by a colleague; `null` when a Lead gave it or it came by itself.
    #[schema(required = true)]
    pub handed_over: Option<crate::routes::comments::HandedOver>,
    /// The client people who disagree with it.
    pub disputed_by: Vec<String>,
    /// Files for it are in a draft that is not shared yet: not the artist's work to fix any more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_draft: Option<WorkFixDraft>,
    /// "Not yet" without words: show "no text".
    pub no_text: bool,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<u64>,
    pub is_pin: bool,
    /// A snapshot exists: `GET /api/projects/{project}/comments/{id}/snapshot` serves it.
    pub has_snapshot: bool,
    /// The day it is due: the version's feedback day, else the milestone's end.
    pub due: NaiveDate,
    /// Working days from today to the due day; 0 once overdue.
    pub working_days_left: u32,
    /// The due day is a template's placeholder: listed under Later, never Overdue.
    pub is_placeholder: bool,
    /// The project is on hold: "On hold", listed under Later, never Overdue.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub on_hold: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recorded: Option<WorkFixRecorded>,
    /// `/projects/{p}/versions/{v}?item={file}&comment={id}`.
    pub link: String,
}

#[derive(Debug, Clone, Copy, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkGroupKey {
    Overdue,
    Today,
    ThisWeek,
    Later,
}

impl From<WorkGroup> for WorkGroupKey {
    fn from(g: WorkGroup) -> Self {
        match g {
            WorkGroup::Overdue => WorkGroupKey::Overdue,
            WorkGroup::Today => WorkGroupKey::Today,
            WorkGroup::ThisWeek => WorkGroupKey::ThisWeek,
            WorkGroup::Later => WorkGroupKey::Later,
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkView {
    /// The studio's calendar day (IST). The web never computes "today" from the browser.
    pub today: NaiveDate,
    /// The Sunday that ends this week.
    pub week_end: NaiveDate,
    pub truncated: bool,
    /// Overdue, Today, This week, Later, in that order.
    pub groups: Vec<WorkGroupView>,
    /// What waits for the caller to check, oldest first.
    pub checks: Vec<WorkCheck>,
    /// The caller's drafts that came back from QC, oldest answer first.
    pub drafts: Vec<WorkDraft>,
}

impl WorkView {
    /// The number of things the page lists: every item and fix of every group, the checks and
    /// the drafts (`total` in web/src/lib/work/WorkList.svelte, before the person hides what is
    /// finished). The sidebar's My work count.
    pub fn total(&self) -> i64 {
        let n = self
            .groups
            .iter()
            .map(|g| g.items.len() + g.fixes.len())
            .sum::<usize>()
            + self.checks.len()
            + self.drafts.len();
        i64::try_from(n).unwrap_or(i64::MAX)
    }

    /// Work assigned now: an item or a fix in any group (`hasWork` in
    /// web/src/routes/(app)/+layout.svelte, which shows My work to a Lead Artist).
    pub fn has_work(&self) -> bool {
        self.groups
            .iter()
            .any(|g| !g.items.is_empty() || !g.fixes.is_empty())
    }
}

fn item(
    p: &domain::principal::Principal,
    cal: &Calendar<'_>,
    today: NaiveDate,
    with_client_since: Option<NaiveDate>,
    on_hold: bool,
    r: WorkRow,
) -> (WorkGroup, WorkItem) {
    let (kind, id) = match r.item {
        ItemRef::Task(t) => (WorkItemKind::Task, t.as_uuid()),
        ItemRef::Milestone(m) => (WorkItemKind::Milestone, m.as_uuid()),
    };
    let project = r.project_id;
    let left = if r.span.end < today {
        0
    } else {
        Span::new(r.span.start.max(today), r.span.end)
            .map(|s| cal.working_days(s))
            .unwrap_or(0)
    };
    let settable = can(p, Cap::WorkStatusOwn, Some(project))
        && (matches!(r.item, ItemRef::Task(_)) || r.milestone_kind == MilestoneKind::Internal);
    let finishable = settable && r.milestone_kind == MilestoneKind::Internal;
    let links = WorkLinks {
        project: format!("/projects/{project}"),
        delivery: (r.milestone_kind == MilestoneKind::Delivery
            && can(p, Cap::FinalUpload, Some(project)))
        .then(|| format!("/projects/{project}/delivery")),
        versions: (r.milestone_kind == MilestoneKind::Review)
            .then(|| format!("/projects/{project}/versions")),
    };
    (
        group_of(
            r.span.end,
            today,
            r.dates_placeholder || on_hold || (with_client_since.is_some() && r.span.end < today),
        ),
        WorkItem {
            kind,
            id,
            project: WorkProject {
                id: project,
                code: r.project_code,
                name: r.project_name,
            },
            milestone: WorkMilestone {
                id: r.milestone_id,
                name: r.milestone_name,
                kind: r.milestone_kind,
            },
            name: r.name,
            status: r.status,
            start: r.span.start,
            end: r.span.end,
            working_days_left: left,
            agreed_date: r.agreed_date,
            can_set_status: settable,
            can_set_done: finishable,
            is_placeholder: r.dates_placeholder,
            with_client_since,
            on_hold,
            moved_from: r.moved_from.map(|(start, end)| MovedFrom { start, end }),
            links,
        },
    )
}

fn fix(
    p: &domain::principal::Principal,
    cal: &Calendar<'_>,
    today: NaiveDate,
    due: NaiveDate,
    on_hold: bool,
    r: db::assignments::FixRow,
) -> WorkFix {
    let left = if due < today {
        0
    } else {
        Span::new(today, due)
            .map(|s| cal.working_days(s))
            .unwrap_or(0)
    };
    WorkFix {
        link: format!(
            "/projects/{}/versions/{}?item={}&comment={}",
            r.project_id.as_uuid(),
            r.version_id.as_uuid(),
            r.file_id,
            r.comment_id.as_uuid()
        ),
        comment_id: r.comment_id.as_uuid(),
        project: WorkProject {
            id: r.project_id,
            code: r.project_code,
            name: r.project_name,
        },
        milestone_name: r.milestone_name,
        number: r.number,
        status: r.status,
        done: r.done,
        auto: r.auto,
        can_pass_on: can(p, Cap::CommentAssign, Some(r.project_id))
            || can(p, Cap::CommentResolveOwn, Some(r.project_id)),
        handed_over: r.handed_over.map(|h| {
            let names = can(p, Cap::PeopleViewArtistNames, Some(r.project_id));
            crate::routes::comments::HandedOver::new(h, names)
        }),
        disputed_by: r.disputed_by,
        in_draft: r.in_draft.map(|number| WorkFixDraft {
            number,
            with: r.draft_with,
        }),
        no_text: r.body.is_empty(),
        body: r.body,
        frame: r.frame,
        is_pin: r.is_pin,
        has_snapshot: r.has_snapshot,
        due,
        working_days_left: left,
        is_placeholder: r.due_is_placeholder,
        on_hold,
        recorded: r.recorded.map(|x| WorkFixRecorded {
            via: x.via,
            agreed_on: x.agreed_on,
        }),
    }
}

fn check(p: &domain::principal::Principal, r: db::qc::CheckRow) -> WorkCheck {
    let project = ProjectId(r.project_id);
    WorkCheck {
        request_id: r.request_id,
        project: WorkProject {
            id: project,
            code: r.project_code,
            name: r.project_name,
        },
        milestone_name: r.milestone_name,
        version_id: r.version_id,
        draft: r.number,
        asked_by: if can(p, Cap::PeopleViewArtistNames, Some(project)) {
            r.asked_by
        } else {
            "Studio".to_string()
        },
        asked_at: instant(r.asked_at),
        look_at: r.look_at,
        link: format!("/projects/{project}/versions/{}", r.version_id),
    }
}

fn draft(
    p: &domain::principal::Principal,
    names: &HashMap<Uuid, String>,
    r: db::qc::DraftRow,
) -> Option<WorkDraft> {
    let project = ProjectId(r.project_id);
    let name = names
        .get(&r.qc.checker.as_uuid())
        .filter(|_| can(p, Cap::PeopleViewArtistNames, Some(project)));
    Some(WorkDraft {
        link: format!("/projects/{project}/versions/{}", r.version_id),
        project: WorkProject {
            id: project,
            code: r.project_code,
            name: r.project_name,
        },
        milestone: WorkMilestone {
            id: MilestoneId(r.milestone_id),
            name: r.milestone_name,
            kind: MilestoneKind::parse(&r.milestone_kind)?,
        },
        version_id: r.version_id,
        draft: r.number,
        state: r.qc.state,
        checker: name.cloned().unwrap_or_else(|| "Studio".to_string()),
        answered_at: r.qc.answered_at.map(instant),
        made_by_me: r.made_by_me,
        // A preview shares nothing (`may_share` of the version says the same).
        may_share: r.may_share && p.preview_of.is_none(),
    })
}

#[utoipa::path(
    get, path = "/api/me/work", tag = "my_work",
    security(("session" = [])),
    responses((status = 200, body = WorkView), (status = 404))
)]
pub(crate) async fn read(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<WorkView>, ApiError> {
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    let now = state.clock.now();
    let view = with_user_read_only(&state.db, p.user_id, async |c| load(c, &p, now).await).await?;
    Ok(Json(view))
}

/// The caller's My work at `now`, read in the caller's transaction `c`: the page's answer, and
/// what the sidebar counts (`GET /api/me/nav-counts`, [`WorkView::total`]).
pub(crate) async fn load(
    c: &mut PgConnection,
    p: &Principal,
    now: DateTime<Utc>,
) -> Result<WorkView, ApiError> {
    let today = today_ist(now);
    let (rows, truncated) = db::my_work::mine(c, p.user_id, MAX_ITEMS, now).await?;
    let calendar = db::calendar::get(c).await?;
    let mut fix_rows = db::assignments::fixes_for(c, p.user_id).await?;
    fix_rows.truncate(usize::try_from(MAX_ITEMS).unwrap_or(500));
    let mut projects: Vec<ProjectId> = rows.iter().map(|r| r.project_id).collect();
    projects.sort_unstable_by_key(|p| p.as_uuid());
    projects.dedup();
    // The milestones whose version the client has now, and since when.
    let held: HashMap<Uuid, NaiveDate> = db::review_state::for_projects(c, &projects, Side::Studio)
        .await?
        .into_values()
        .flatten()
        .filter(|r| r.state == ReviewState::WithClient)
        .filter_map(|r| Some((r.milestone_id.as_uuid(), r.with_client_since?)))
        .collect();
    let paused = db::delays::open_pauses(c, None).await?;
    let checks = db::qc::mine(c, p.user_id).await?;
    let drafts = db::qc::my_drafts(c, p.user_id).await?;
    let checkers: Vec<Uuid> = drafts.iter().map(|d| d.qc.checker.as_uuid()).collect();
    let checkers = db::tasks::display_names(c, &checkers).await?;
    let holidays: Vec<NaiveDate> = calendar.holidays.iter().map(|(d, _)| *d).collect();
    let cal = Calendar {
        weekdays: &calendar.weekdays,
        holidays: &holidays,
    };
    let mut groups: Vec<WorkGroupView> = WorkGroup::ALL
        .iter()
        .map(|g| WorkGroupView {
            group: (*g).into(),
            items: Vec::new(),
            fixes: Vec::new(),
        })
        .collect();
    // `mine` is sorted by end, start, project code: so each group already is.
    for row in rows {
        let (g, it) = item(
            p,
            &cal,
            today,
            held.get(&row.milestone_id.as_uuid()).copied(),
            paused.contains_key(&row.project_id.as_uuid()),
            row,
        );
        let at = WorkGroup::ALL.iter().position(|x| *x == g).unwrap_or(3);
        groups[at].items.push(it);
    }
    for row in fix_rows {
        let due = row.due.unwrap_or(today);
        let on_hold = paused.contains_key(&row.project_id.as_uuid());
        let g = group_of(due, today, row.due_is_placeholder || on_hold);
        let at = WorkGroup::ALL.iter().position(|x| *x == g).unwrap_or(3);
        groups[at]
            .fixes
            .push(fix(p, &cal, today, due, on_hold, row));
    }
    for g in &mut groups {
        g.fixes.sort_by_key(|f| (f.is_placeholder, f.due));
    }
    // Work without real dates comes last in Later (stable: otherwise as sorted).
    if let Some(later) = groups.last_mut() {
        later.items.sort_by_key(|i| i.is_placeholder);
    }
    Ok(WorkView {
        today,
        week_end: week_end(today),
        truncated,
        groups,
        checks: checks.into_iter().map(|r| check(p, r)).collect(),
        drafts: drafts
            .into_iter()
            .filter_map(|r| draft(p, &checkers, r))
            .collect(),
    })
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct WorkStatusBody {
    pub status: WorkStatus,
}

async fn set_status(
    state: AppState,
    p: domain::principal::Principal,
    target: ItemRef,
    body: Result<Json<WorkStatusBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        // Not the assignee, or no capability on this project: the identical 404.
        let project = db::my_work::is_assignee(c, target, p.user_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        require_in(&p, Cap::WorkStatusOwn, project)?;
        match db::my_work::set_status(c, target, p.user_id, body.status, now).await? {
            StatusOutcome::Applied => {}
            StatusOutcome::NotFound => return Err(ApiError::NotFound),
            StatusOutcome::Refused(code) => return Err(ApiError::Unprocessable(code)),
        }
        let (action, target_type, id) = match target {
            ItemRef::Task(t) => ("task.status", "task", t.as_uuid()),
            ItemRef::Milestone(m) => ("milestone.status", "milestone", m.as_uuid()),
        };
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action,
                target_type,
                target_id: Some(id),
                data: json!({ "project": project, "status": body.status, "source": "my_work" }),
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
    put, path = "/api/me/work/tasks/{tid}/status", tag = "my_work",
    security(("session" = [])),
    params(("tid" = uuid::Uuid, Path, description = "Task id")),
    request_body = WorkStatusBody,
    responses((status = 204), (status = 404), (status = 422))
)]
async fn set_task_status(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<WorkStatusBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let id: TaskId = parse_id(&raw)?;
    set_status(state, p, ItemRef::Task(id), body).await
}

#[utoipa::path(
    put, path = "/api/me/work/milestones/{mid}/status", tag = "my_work",
    security(("session" = [])),
    params(("mid" = uuid::Uuid, Path, description = "Milestone id")),
    request_body = WorkStatusBody,
    responses((status = 204), (status = 404), (status = 422))
)]
async fn set_milestone_status(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<WorkStatusBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let id: MilestoneId = parse_id(&raw)?;
    set_status(state, p, ItemRef::Milestone(id), body).await
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(read, set_task_status, set_milestone_status),
    components(schemas(
        WorkView,
        WorkGroupView,
        WorkGroupKey,
        WorkItem,
        WorkFix,
        WorkFixRecorded,
        WorkFixDraft,
        WorkCheck,
        WorkDraft,
        WorkItemKind,
        WorkProject,
        WorkMilestone,
        WorkLinks,
        WorkStatusBody
    ))
)]
pub struct Doc;
