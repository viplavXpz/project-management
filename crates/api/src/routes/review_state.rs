//! Review state per milestone, reopen review (SD2).
//!
//! - `GET /api/projects/{id}/review` (`project.view` + `version.view_shared`): one entry per
//!   review or Delivery milestone (D18-D23). The client shape adds the caller's `powers`, the
//!   next round and its drafts per milestone (never for a preview); the studio shape adds
//!   `nobody_can_send` / `nobody_can_approve` (information only, D40), per milestone the
//!   logged feedback not recorded yet, `client_started` (one bit, D24), `client_overdue_days`
//!   and the reopen reason. Restricted keys are absent, not null.
//! - `POST /api/projects/{id}/milestones/{mid}/review/reopen {reason}` (`version.share`):
//!   `204`; `422 review_not_complete | note_required | note_too_long | project_archived`;
//!   `403 preview_read_only`.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, NaiveDate, Utc};
use db::review_state::MilestoneReview;
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::MilestoneId;
use domain::planning::{MilestoneKind, WorkStatus, today_ist};
use domain::principal::Side;
use domain::review::{ClientPowers, ReviewState, SendMode, client_powers};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::history::{ApprovalHow, OnBehalfClient, OnBehalfStudio, StudioNames, approval_how},
    routes::media::outcome,
    routes::rounds::{RoundNext, client_holder, round_next},
    scope::{instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/review", get(review))
        .route(
            "/api/projects/{id}/milestones/{mid}/review/reopen",
            post(reopen),
        )
}

/// One milestone's review as studio users read it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MilestoneReviewStudio {
    pub milestone_id: Uuid,
    pub milestone_name: String,
    pub milestone_kind: MilestoneKind,
    pub milestone_status: WorkStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
    pub state: ReviewState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with_client_since: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback_due_on: Option<NaiveDate>,
    /// While the client holds it and its feedback is late (studio only, D21).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_overdue_days: Option<i64>,
    pub items_total: u32,
    pub items_approved: u32,
    pub addressed_total: u32,
    pub addressed_checked: u32,
    /// The number of the last round sent on the current version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_round: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_on: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_on_behalf: Option<OnBehalfStudio>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reopened_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reopen_reason: Option<String>,
    /// Reopened and not approved again yet: the review is the client's again (C-6, P-8).
    pub reopened: bool,
    /// Logged client feedback on the current version not recorded yet (D38).
    pub logged_count: u32,
    /// The client has started on the current version (D24: one bit, no count or content).
    pub client_started: bool,
    /// The pending extra-round request of the current version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_request_id: Option<Uuid>,
}

/// One milestone's review as client users read it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MilestoneReviewClient {
    pub milestone_id: Uuid,
    pub milestone_name: String,
    pub milestone_kind: MilestoneKind,
    pub milestone_status: WorkStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
    pub state: ReviewState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with_client_since: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback_due_on: Option<NaiveDate>,
    pub items_total: u32,
    pub items_approved: u32,
    pub addressed_total: u32,
    pub addressed_checked: u32,
    /// Draft comments of the client's team on the current version (0 in a preview).
    pub drafts: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_round: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_on: Option<NaiveDate>,
    /// Set when the studio recorded the approval on the client's behalf.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_on_behalf: Option<OnBehalfClient>,
    /// How the approval was given, when approved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_how: Option<ApprovalHow>,
    /// Reopened by the studio and not approved again yet (C-6, P-8): the client may comment
    /// again. With when and why (the reason the project history shows too).
    pub reopened: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reopened_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reopen_reason: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReviewStateStudio {
    pub milestones: Vec<MilestoneReviewStudio>,
    pub round_next: RoundNext,
    /// Nobody at the client can send feedback in the portal: log what they tell you (D40).
    pub nobody_can_send: bool,
    /// Nobody at the client can approve in the portal: record their approval (D40).
    pub nobody_can_approve: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReviewStateClient {
    pub milestones: Vec<MilestoneReviewClient>,
    pub powers: ClientPowers,
    pub round_next: RoundNext,
}

/// The response is `ReviewStateStudio` for studio users and `ReviewStateClient` for clients.
#[derive(utoipa::ToSchema)]
#[allow(dead_code)]
pub enum ReviewStateDoc {
    Studio(ReviewStateStudio),
    Client(ReviewStateClient),
}

#[utoipa::path(
    get, path = "/api/projects/{id}/review", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = ReviewStateDoc), (status = 404))
)]
async fn review(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::ProjectView, project)?;
    require_in(&p, Cap::VersionViewShared, project)?;
    let today = today_ist(state.clock.now());
    with_user(&state.db, p.user_id, async |c| {
        let Some(mode) = db::rounds::send_mode(c, project).await? else {
            return Err(ApiError::NotFound);
        };
        // Project-wide: with rounds on each review step (0125) the per-version panel
        // (`GET …/versions/{vid}/round`) says the step's next round; this is the shared count.
        let next = round_next(c, project, None).await?;
        let reviews = db::review_state::for_project(c, project, p.side).await?;
        match p.side {
            Side::Client => {
                let preview = p.preview_of.is_some();
                let mut milestones = Vec::with_capacity(reviews.len());
                for r in reviews {
                    let how = match (r.state, r.current_version) {
                        (ReviewState::Approved, Some(v)) => {
                            approval_how(c, project, v, p.user_id).await?
                        }
                        _ => None,
                    };
                    milestones.push(client_entry(r, how, preview));
                }
                Ok(Json(ReviewStateClient {
                    milestones,
                    powers: client_powers(&p, project, mode),
                    round_next: next,
                })
                .into_response())
            }
            Side::Studio => {
                let send_caps: &[&str] = match mode {
                    SendMode::AnyMember => &["feedback.send", "comment.create"],
                    SendMode::ClientLeadOnly => &["feedback.send"],
                };
                let nobody_can_send = !client_holder(c, project, send_caps).await?;
                let nobody_can_approve = !client_holder(c, project, &["version.approve"]).await?;
                let recorders = reviews
                    .iter()
                    .filter_map(|r| r.approved_on_behalf.as_ref().map(|o| o.recorded_by))
                    .collect::<Vec<_>>();
                let names = StudioNames::load(c, &p, project, recorders).await?;
                let mut milestones = Vec::with_capacity(reviews.len());
                for r in reviews {
                    let (logged, started, request): (i64, bool, Option<Uuid>) =
                        match r.current_version {
                            Some(v) => sqlx::query_as(
                                "select (select count(*) from app.comments where version_id = $1 \
                                         and status = 'logged' and deleted_at is null), \
                                        app.client_review_started($1), \
                                        (select q.id from app.approval_requests q \
                                         join app.rounds r on r.id = q.round_id \
                                         where r.version_id = $1 and q.status = 'pending' \
                                         order by q.requested_at limit 1)",
                            )
                            .bind(v.as_uuid())
                            .fetch_one(&mut *c)
                            .await?,
                            None => (0, false, None),
                        };
                    milestones.push(studio_entry(r, &names, logged, started, request, today));
                }
                Ok(Json(ReviewStateStudio {
                    milestones,
                    round_next: next,
                    nobody_can_send,
                    nobody_can_approve,
                })
                .into_response())
            }
        }
    })
    .await
}

fn studio_entry(
    r: MilestoneReview,
    names: &StudioNames,
    logged: i64,
    client_started: bool,
    extra_request_id: Option<Uuid>,
    today: NaiveDate,
) -> MilestoneReviewStudio {
    let (overdue, due) = (r.client_overdue_days(today), r.due_shown());
    MilestoneReviewStudio {
        milestone_id: r.milestone_id.as_uuid(),
        milestone_name: r.milestone_name,
        milestone_kind: r.milestone_kind,
        milestone_status: r.milestone_status,
        current_version: r.current_version.map(|v| v.as_uuid()),
        client_number: r.client_number,
        state: r.state,
        with_client_since: r.with_client_since,
        feedback_due_on: due,
        client_overdue_days: overdue,
        items_total: r.items_total,
        items_approved: r.items_approved,
        addressed_total: r.addressed_total,
        addressed_checked: r.addressed_checked,
        last_round: r.last_round,
        approved_on: r.approved_on,
        approved_on_behalf: r
            .approved_on_behalf
            .map(|o| names.on_behalf(o.via, o.agreed_on, o.note, o.recorded_by, o.recorded_at)),
        reopened_at: r.reopened_at.map(|at: DateTime<Utc>| instant(at)),
        reopen_reason: r.reopen_reason,
        reopened: r.reopened,
        logged_count: u32::try_from(logged).unwrap_or(u32::MAX),
        client_started,
        extra_request_id,
    }
}

fn client_entry(
    r: MilestoneReview,
    how: Option<ApprovalHow>,
    preview: bool,
) -> MilestoneReviewClient {
    let due = r.due_shown();
    MilestoneReviewClient {
        milestone_id: r.milestone_id.as_uuid(),
        milestone_name: r.milestone_name,
        milestone_kind: r.milestone_kind,
        milestone_status: r.milestone_status,
        current_version: r.current_version.map(|v| v.as_uuid()),
        client_number: r.client_number,
        state: r.state,
        with_client_since: r.with_client_since,
        feedback_due_on: due,
        items_total: r.items_total,
        items_approved: r.items_approved,
        addressed_total: r.addressed_total,
        addressed_checked: r.addressed_checked,
        // A preview never receives draft information (Global Constraints, preview-as).
        drafts: if preview { 0 } else { r.drafts },
        last_round: r.last_round,
        approved_on: r.approved_on,
        approved_on_behalf: r.approved_on_behalf.map(|o| OnBehalfClient {
            via: o.via,
            agreed_on: o.agreed_on,
            note: o.note,
        }),
        approved_how: how,
        reopened: r.reopened,
        reopened_at: r.reopened_at.map(|at: DateTime<Utc>| instant(at)),
        reopen_reason: r.reopen_reason,
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ReopenReviewBody {
    /// Why the review is reopened (1–500 characters after trimming). The client reads it in
    /// the project history.
    pub reason: String,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/milestones/{mid}/review/reopen", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("mid" = uuid::Uuid, Path, description = "Milestone id")),
    request_body = ReopenReviewBody,
    responses((status = 204), (status = 400), (status = 403), (status = 404),
              (status = 422, description = "review_not_complete, note_required, note_too_long, project_archived"))
)]
async fn reopen(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_m)): Path<(String, String)>,
    body: Result<Json<ReopenReviewBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::VersionShare, project)?;
    let milestone: MilestoneId = parse_id(&raw_m)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        let belongs: bool = sqlx::query_scalar(
            "select exists (select 1 from app.milestones where id = $1 and project_id = $2)",
        )
        .bind(milestone.as_uuid())
        .bind(project.as_uuid())
        .fetch_one(&mut *c)
        .await?;
        if !belongs {
            return Err(ApiError::NotFound);
        }
        outcome(db::milestones::reopen_review(c, milestone, &body.reason, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(review, reopen),
    components(schemas(
        MilestoneReviewStudio,
        MilestoneReviewClient,
        ReviewStateStudio,
        ReviewStateClient,
        ReviewStateDoc,
        ReopenReviewBody
    ))
)]
pub struct Doc;
