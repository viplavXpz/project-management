//! The studio home and the project page's data (UX redesign S2). Studio only: a client, a client
//! preview and an unknown or invisible project get the identical `404`.
//!
//! - `GET /api/home/studio`: `needs_you`, `waiting`, `running` (`db::studio_home`, the source of
//!   the daily summary too). One row per thing to do, never per project; a "needs you" row only
//!   when the caller may do what it asks. Rows are data: the page words them.
//! - `GET /api/projects/{id}/overview` (`project.view`): the same rows for one project, its
//!   summary and its milestones with people (`people.view_artist_names`), newest version and
//!   comment counts (`version.view_internal`), review state and pending date change.
//!
//! One read-only transaction each, with a fixed number of statements.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use chrono::NaiveDate;
use db::studio_home::MilestoneExtras;
use db::tx::with_user_read_only;
use domain::can::can;
use domain::capability::Cap;
use domain::planning::{ChangeKind, MilestoneKind, WorkStatus, today_ist};
use domain::principal::Side;
use domain::review::ReviewState;
use domain::studio_home::{
    BookedWork, HealthReasonCode, HealthReasonView, HomeAction, InvitedPerson, NewDateSuggestion,
    NextDate, QcLine, RunningProject, StudioItem, StudioItemKind,
};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::client_progress::read_timeout,
    routes::projects::{ProjectSummaryStudio, studio_view},
    scope::{instant, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/home/studio", get(home))
        .route("/api/projects/{id}/overview", get(overview))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct StudioHomeView {
    /// The IST day the answer was computed for.
    pub today: NaiveDate,
    /// What the caller can do now: by what blocks others most, then the oldest first.
    pub needs_you: Vec<StudioItem>,
    /// What waits on clients, due first.
    pub waiting: Vec<StudioItem>,
    /// Every project that is not archived: late, at risk, on track, delivered; then by next date.
    pub running: Vec<RunningProject>,
    /// UX 6.1: the caller's own shares still in their hold, soonest first: each can be undone
    /// (`DELETE …/versions/{version_id}/share`) until `due_at`.
    pub sharing: Vec<ShareHold>,
    /// UX 10.5: the caller's role reaches every project of the studio (not only the ones they are
    /// on), so "Running" is the whole studio's.
    pub sees_all: bool,
}

/// A share the caller asked for that has not gone to the client yet.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ShareHold {
    pub project_id: Uuid,
    pub project_name: String,
    pub milestone_id: Uuid,
    pub milestone_name: String,
    pub version_id: Uuid,
    /// The studio's number ("Draft 2").
    pub number: i32,
    /// The number the client will read, when it was shared before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
    pub due_at: String,
}

#[utoipa::path(
    get, path = "/api/home/studio", tag = "studio home",
    security(("session" = [])),
    responses((status = 200, body = StudioHomeView), (status = 401, description = "signed_out"), (status = 404, description = "client callers"))
)]
async fn home(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<StudioHomeView>, ApiError> {
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    let now = state.clock.now();
    let (h, holds) = with_user_read_only(&state.db, p.user_id, async |c| {
        read_timeout(c).await?;
        let h = db::studio_home::load(c, &p, None, now).await?;
        // A preview shows nothing of the Admin's own shares.
        let holds = if p.preview_of.is_some() {
            Vec::new()
        } else {
            db::share_queue::mine_waiting(c).await?
        };
        Ok::<_, sqlx::Error>((h, holds))
    })
    .await?;
    Ok(Json(StudioHomeView {
        today: today_ist(now),
        needs_you: h.needs_you,
        waiting: h.waiting,
        running: h.running,
        sees_all: p
            .studio_role
            .as_ref()
            .is_some_and(|r| r.scope == domain::principal::ProjectScope::All),
        sharing: holds
            .into_iter()
            .map(|s| ShareHold {
                project_id: s.project_id,
                project_name: s.project_name,
                milestone_id: s.milestone_id,
                milestone_name: s.milestone_name,
                version_id: s.version_id,
                number: s.number,
                client_number: s.client_number,
                due_at: instant(s.due_at),
            })
            .collect(),
    }))
}

/// Someone who works on a milestone.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OverviewPerson {
    pub user_id: Uuid,
    pub name: String,
    /// Given the whole milestone (`PUT …/assignees` replaces these); otherwise only tasks of it.
    pub whole: bool,
}

/// The newest version of a milestone, shared or not.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OverviewVersion {
    pub id: Uuid,
    pub number: i32,
    /// Absent until it was first given to the client.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
    /// A final delivery version.
    pub is_final: bool,
    /// The client has it now (shared, or released).
    pub with_client: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub given_on: Option<NaiveDate>,
    pub files: i64,
    pub files_ready: i64,
    /// UX 6.1: shared and still in its hold (it can be undone until then): when it goes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share_due_at: Option<String>,
    /// That share was asked by the caller, or the caller holds `version.share`: they may undo it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub share_undo: bool,
}

/// Where the client's review of a milestone stands: that of its latest **shared** version.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OverviewReview {
    pub state: ReviewState,
    pub version_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with_client_since: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback_due_on: Option<NaiveDate>,
    /// While the client holds it and the feedback is late.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_overdue_days: Option<i64>,
    /// The number of the last round sent on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_round: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_on: Option<NaiveDate>,
}

/// The client's sent comments on a milestone, over all its versions.
#[derive(Debug, Default, Serialize, utoipa::ToSchema)]
pub struct OverviewComments {
    /// Still to be worked on (open, in progress, reopened).
    pub open: i64,
    /// Of those, given to nobody.
    pub unassigned: i64,
    /// Made, waiting for the next version.
    pub done: i64,
}

/// A date change waiting for the client.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OverviewChange {
    pub request_id: Uuid,
    pub kind: ChangeKind,
    pub from: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<NaiveDate>,
    pub reason: String,
    pub requested_on: NaiveDate,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct OverviewMilestone {
    pub id: Uuid,
    pub position: i32,
    pub name: String,
    pub kind: MilestoneKind,
    pub status: WorkStatus,
    pub planned_start: NaiveDate,
    pub planned_end: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreed_date: Option<NaiveDate>,
    pub dates_placeholder: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    /// Days past its due day (agreed, else planned end): not done, not held by the client, dates
    /// set by a person.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overdue_days: Option<i64>,
    /// Only for callers who may see artist names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub people: Option<Vec<OverviewPerson>>,
    /// Only for callers who may see internal versions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_version: Option<OverviewVersion>,
    /// Absent until a version was shared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<OverviewReview>,
    /// Client-facing milestones, for callers who may see internal versions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comments: Option<OverviewComments>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending_change: Option<OverviewChange>,
}

/// Everything the studio's project page shows at rest.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectOverview {
    pub today: NaiveDate,
    /// As `GET /api/projects/{id}`, with the reason behind the health.
    pub project: ProjectSummaryStudio,
    /// "Now": the rows of the studio home for this project. Empty when it is archived.
    pub needs_you: Vec<StudioItem>,
    pub waiting: Vec<StudioItem>,
    /// In plan order.
    pub milestones: Vec<OverviewMilestone>,
    /// UX 10.9: who leads the project (the client's contact at the studio, else whoever made it),
    /// for callers who may see artist names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lead: Option<ProjectLead>,
}

/// The person who leads a project.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectLead {
    pub user_id: Uuid,
    pub name: String,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/overview", tag = "studio home",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = ProjectOverview), (status = 401, description = "signed_out"), (status = 404))
)]
async fn overview(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<ProjectOverview>, ApiError> {
    let project = parse_project_id(&raw)?;
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::ProjectView, project)?;
    let now = state.clock.now();
    let today = today_ist(now);
    let see_names = can(&p, Cap::PeopleViewArtistNames, Some(project));
    let see_internal = can(&p, Cap::VersionViewInternal, Some(project));
    let see_shared = see_internal || can(&p, Cap::VersionViewShared, Some(project));
    let found = with_user_read_only(&state.db, p.user_id, async |c| {
        read_timeout(c).await?;
        let Some(row) = db::projects::get_studio(c, project).await? else {
            return Ok::<_, sqlx::Error>(None);
        };
        let home = db::studio_home::load(c, &p, Some(project), now).await?;
        let note = db::notes::current(c, project).await?;
        let milestones = db::milestones::list_studio(c, project).await?;
        let extras = db::studio_home::milestone_extras(c, project).await?;
        let changes = db::date_changes::list(c, project).await?;
        let holds = db::share_queue::pending_of(c, project).await?;
        let lead = if see_names {
            db::project_people::lead_of(c, project).await?
        } else {
            None
        };
        Ok(Some((
            row, home, note, milestones, extras, changes, holds, lead,
        )))
    })
    .await?;
    let (row, mut home, note, milestones, extras, changes, holds, lead) =
        found.ok_or(ApiError::NotFound)?;
    let may_undo_any = can(&p, Cap::VersionShare, Some(project));
    let facts = home
        .facts
        .remove(&project.as_uuid())
        .unwrap_or_else(db::projects::PlanFacts::empty);
    let reviews = home.reviews.remove(&project.as_uuid()).unwrap_or_default();
    let MilestoneExtras {
        mut comments,
        mut latest,
        mut people,
    } = extras;
    let mut pending: HashMap<Uuid, OverviewChange> = changes
        .into_iter()
        .filter(|c| c.status == "pending")
        .filter_map(|c| {
            Some((
                c.milestone_id?.as_uuid(),
                OverviewChange {
                    request_id: c.id.as_uuid(),
                    kind: c.kind,
                    from: c.from_date,
                    to: c.to_date,
                    reason: c.reason,
                    requested_on: today_ist(c.requested_at),
                },
            ))
        })
        .collect();

    let milestones = milestones
        .into_iter()
        .map(|m| {
            let id = m.id.as_uuid();
            let review = reviews
                .iter()
                .find(|r| r.milestone_id == m.id && see_shared)
                .and_then(|r| {
                    Some(OverviewReview {
                        state: r.state,
                        version_id: r.current_version?.as_uuid(),
                        client_number: r.client_number,
                        with_client_since: r.with_client_since,
                        feedback_due_on: r.due_shown(),
                        client_overdue_days: r.client_overdue_days(today),
                        last_round: r.last_round,
                        approved_on: r.approved_on,
                    })
                });
            let held = facts
                .client_reviews
                .iter()
                .any(|r| r.position == m.position);
            let overdue_days = (m.status != WorkStatus::Done
                && !m.dates_placeholder
                && !held
                && facts.on_hold.is_none())
            .then(|| (today - m.agreed_date.unwrap_or(m.planned_end)).num_days())
            .filter(|d| *d > 0);
            OverviewMilestone {
                id,
                position: m.position,
                name: m.name,
                kind: m.kind,
                status: m.status,
                planned_start: m.planned_start,
                planned_end: m.planned_end,
                agreed_date: m.agreed_date,
                dates_placeholder: m.dates_placeholder,
                completed_at: m.completed_at.map(instant),
                overdue_days,
                people: see_names.then(|| {
                    people
                        .remove(&id)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|w| OverviewPerson {
                            user_id: w.user.as_uuid(),
                            name: w.name,
                            whole: w.whole,
                        })
                        .collect()
                }),
                latest_version: latest.remove(&id).filter(|_| see_internal).map(|v| {
                    let hold = holds.get(&v.id);
                    OverviewVersion {
                        share_due_at: hold.map(|h| instant(h.due_at)),
                        share_undo: hold
                            .is_some_and(|h| may_undo_any || h.asked_by == p.user_id.as_uuid()),
                        id: v.id,
                        number: v.number,
                        client_number: v.client_number,
                        is_final: v.is_final,
                        with_client: v.with_client,
                        given_on: v.given_at.map(today_ist),
                        files: v.files,
                        files_ready: v.files_ready,
                    }
                }),
                review,
                comments: (see_internal && m.kind.client_facing()).then(|| {
                    let c = comments.remove(&id).unwrap_or_default();
                    OverviewComments {
                        open: c.open,
                        unassigned: c.unassigned,
                        done: c.done,
                    }
                }),
                pending_change: pending.remove(&id),
            }
        })
        .collect();
    Ok(Json(ProjectOverview {
        today,
        project: studio_view(row, &facts, note.as_ref(), today),
        needs_you: home.needs_you,
        waiting: home.waiting,
        milestones,
        lead: lead.map(|(id, name)| ProjectLead {
            user_id: id.as_uuid(),
            name,
        }),
    }))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(home, overview),
    components(schemas(
        StudioHomeView,
        ShareHold,
        ProjectLead,
        StudioItem,
        StudioItemKind,
        HomeAction,
        InvitedPerson,
        BookedWork,
        NewDateSuggestion,
        QcLine,
        RunningProject,
        NextDate,
        HealthReasonView,
        HealthReasonCode,
        ProjectOverview,
        OverviewMilestone,
        OverviewPerson,
        OverviewVersion,
        OverviewReview,
        OverviewComments,
        OverviewChange
    ))
)]
pub struct Doc;
