//! Send feedback, approve, record feedback and approval, rounds and not counted (Plan 4 B2).
//!
//! - `GET /api/projects/{id}/versions/{vid}/round` (`version.view_shared`): what the review's
//!   action bar needs. Clients ([`RoundPanelClient`]): their powers (D2, D3, D6), the next round,
//!   the sendable drafts and "looks good" checks of the batch (empty in a preview: the API never
//!   returns draft marks to a preview), whether an extra round waits, and the approval. The
//!   studio ([`RoundPanelStudio`]): the next round, `may_record`, the logged worksheet and the
//!   checkable comments, `client_started` (D24 signal: no count, no content),
//!   `nobody_can_send` / `nobody_can_approve` (D40, information only), the pending extra-round
//!   request and the approval with its record.
//!   Late comments (UX redesign S1, owner answer 1): `joins_round` is the round the next send of
//!   comments joins, `null` when it makes a new one; `unsent` counts the sendable drafts by
//!   author; `ready` is the "I'm done" button.
//! - `POST …/versions/{vid}/ready` (`comment.create`, client): tell the client leads the caller is
//!   done commenting. `200 {told, leads}`; `told: false` when they were told by the caller in the
//!   last 12 hours; `422 no_client_lead | not_current_review | review_approved |
//!   project_archived`. Nothing about it reaches the studio.
//! - `POST …/versions/{vid}/send-feedback {drafts, verdicts, approve_items, joins_round?}` (client,
//!   `review::client_powers`): `200 {round_id?, number?, extra, rounds_used, milestone_done}`;
//!   `409 {error: "batch_changed", drafts, verdicts}`; `409 {error: "round_changed", joins_round,
//!   round_next}` when `joins_round` was sent and the comments would no longer join that round;
//!   `422 nothing_to_send | cannot_send |
//!   extra_round_needs_lead | cannot_approve | item_not_in_version | not_current_review |
//!   send_comments_first (comments and the approval that would complete the review in one send) |
//!   review_approved | project_archived`. A send without drafts is not a round (D4): no
//!   `round_id`/`number`.
//! - `POST …/versions/{vid}/approve` (`version.approve`): `200 {milestone_done}`;
//!   `422 pending_comments | review_approved | not_current_review | project_archived`.
//! - `POST …/versions/{vid}/record-feedback {logged, verdicts: [{comment_id, verified}],
//!   checkable, approve_items, agreed}` (`client_decision.record`, D38): `200` as a send;
//!   `409 {error: "batch_changed", logged, verdicts}`; an answer without logged comments (checks
//!   or item approvals only) is recorded without a round (fix round A, P-2) (`checkable` is the list of addressed
//!   comments the dialog showed; `verdicts` in the 409 is the current one); `422
//!   nothing_to_record | not_addressed | item_not_in_version | not_current_review |
//!   review_approved | project_archived` and the agreement codes.
//! - `POST …/versions/{vid}/record-approval {agreed}` (`client_decision.record`, D39):
//!   `200 {milestone_done, client_started}`; `409 already_recorded`; `422 review_approved |
//!   not_current_review | project_archived` and the agreement codes.
//! - `GET /api/projects/{id}/rounds` (`project.view`): [`RoundClient`] (the sender's name only
//!   for client senders; a recorded round reads "the studio on your behalf" with how, when and
//!   the note) / [`RoundStudio`] (adds the recorder).
//! - `POST /api/projects/{id}/rounds/{rid}/not-counted {reason}` (`round.mark_not_counted`):
//!   `204`; `422 already_not_counted | note_required | note_too_long`.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::NaiveDate;
use db::rounds::{ApproveOutcome, RecordInput, RoundRow, SendInput, SendOutcome};
use db::tx::with_user;
use domain::approval::ApprovalStatus;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{CommentId, MilestoneId, ProjectId, RoundId, UserId, VersionId, VersionItemId};
use domain::planning::today_ist;
use domain::principal::Side;
use domain::review::{
    ClientPowers, ReviewState, RoundMode, SendKind, SendMode, client_powers, review_state,
};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::history::{
        ActorRef, AgreementBody, ApprovalHow, OnBehalfClient, OnBehalfStudio, StudioNames,
        agreement, approval_how,
    },
    scope::{instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/versions/{vid}/round", get(panel))
        .route("/api/projects/{id}/versions/{vid}/ready", post(ready))
        .route(
            "/api/projects/{id}/versions/{vid}/approval-check",
            get(approval_check),
        )
        .route(
            "/api/projects/{id}/versions/{vid}/send-feedback",
            post(send_feedback),
        )
        .route("/api/projects/{id}/versions/{vid}/approve", post(approve))
        .route(
            "/api/projects/{id}/versions/{vid}/record-feedback",
            post(record_feedback),
        )
        .route(
            "/api/projects/{id}/versions/{vid}/record-approval",
            post(record_approval),
        )
        .route("/api/projects/{id}/rounds", get(list))
        .route(
            "/api/projects/{id}/rounds/{rid}/not-counted",
            post(not_counted),
        )
}

fn ids(raw_project: &str, raw_version: &str) -> Result<(ProjectId, VersionId), ApiError> {
    Ok((parse_project_id(raw_project)?, parse_id(raw_version)?))
}

fn uuids(ids: &[CommentId]) -> Vec<Uuid> {
    ids.iter().map(|i| i.as_uuid()).collect()
}

// ---------------------------------------------------------------------------------------------
// The panel
// ---------------------------------------------------------------------------------------------

/// The next round as people read it before sending: "Round 2 of 3", or an extra round.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RoundNext {
    pub number: u32,
    pub limit: u32,
    /// The next send becomes an extra-round request (D6; every send with a limit of 0).
    pub extra: bool,
    /// The step the count is on, when each review step has its own rounds (0125): "round 2 of 2
    /// on Look". `None` when the rounds are shared across the project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<String>,
}

/// The approval of the version's review, when complete.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ApprovedClient {
    pub on: NaiveDate,
    /// CLIENT-2: the reader approved it themselves (not another client person, not the
    /// studio on their behalf).
    pub by_you: bool,
    /// The client person who approved it, when it was not the reader and not recorded.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_name: Option<String>,
    /// Set when the studio recorded the approval on the client's behalf.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<OnBehalfClient>,
    /// How it was given, in one field: what the bar, the step row and the history all say.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub how: Option<ApprovalHow>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ApprovedStudio {
    pub on: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<OnBehalfStudio>,
}

/// Unsent comments of one person (the sendable ones: held-back drafts are not counted).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct UnsentByAuthor {
    pub name: String,
    pub mine: bool,
    pub count: u32,
    /// They said "I'm done" and wrote nothing since: their comments start ticked.
    pub done: bool,
    /// Their sendable drafts (a part of `drafts`).
    pub drafts: Vec<Uuid>,
}

/// "I'm done, tell Riya".
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ReadyPanel {
    /// The client leads who would be told (never the reader). Empty: no button.
    pub leads: Vec<String>,
    /// When the reader last told them about this version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub told_at: Option<String>,
    /// The reader is done: they said so and wrote nothing unsent since.
    pub done: bool,
    /// The colleagues who are done.
    pub done_people: Vec<String>,
    /// The reader may say so now (comments still go to this version, and not done already).
    pub may_tell: bool,
}

/// The review action bar as a client reads it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RoundPanelClient {
    pub state: ReviewState,
    /// The milestone's current review version (only it takes feedback).
    pub is_current: bool,
    pub archived: bool,
    pub powers: ClientPowers,
    /// The next new round.
    pub round_next: RoundNext,
    /// The round a send of comments joins now, so it uses no new one (`null`: it makes the round
    /// in `round_next`). Send it back as `joins_round` with the send.
    pub joins_round: Option<i32>,
    /// Who wrote the sendable drafts: the reader first, then by name.
    pub unsent: Vec<UnsentByAuthor>,
    pub ready: ReadyPanel,
    /// The sendable drafts of the batch (held-back ones excluded), in creation order.
    pub drafts: Vec<Uuid>,
    /// Addressed comments checked "looks good" (unsent).
    pub verdicts: Vec<Uuid>,
    /// Addressed comments of this version, to check (D16).
    pub addressed_total: u32,
    /// Earlier comments of this milestone the studio has not addressed yet (still `open` or
    /// `in_progress`): "8 of 9 changes made" is `addressed_total` of `addressed_total + carried_open`.
    pub carried_open: u32,
    /// CLIENT-3: those comments, so the reader sees which change is not made yet (and on which
    /// version it was written).
    pub carried_open_comments: Vec<CarriedOpen>,
    /// CLIENT-9: sent comments of this milestone the studio has not addressed (open or in
    /// progress, this version's included). Approving leaves them unmade: the dialog warns.
    pub unaddressed_sent: u32,
    /// Items of this version whose file is already approved (carried over): no approve box.
    pub approved_items: Vec<Uuid>,
    pub extra_pending: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved: Option<ApprovedClient>,
}

/// A sent comment of an earlier version the studio has not addressed yet (CLIENT-3).
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct CarriedOpen {
    pub comment_id: Uuid,
    /// The comment's number on its milestone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<i32>,
    /// The version it was written on (the client's number) and its id, for a link.
    pub version_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_client_number: Option<i32>,
}

/// The review action bar as the studio reads it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RoundPanelStudio {
    pub state: ReviewState,
    pub is_current: bool,
    pub archived: bool,
    pub round_next: RoundNext,
    /// The caller holds `client_decision.record` on the project.
    pub may_record: bool,
    /// Logged comments not recorded yet, in creation order (D38).
    pub logged: Vec<Uuid>,
    /// Addressed comments of this version still unchecked (a recorded "looks good" applies to
    /// them).
    pub checkable: Vec<Uuid>,
    /// Items of this version whose file is already approved (carried over): no approve box.
    pub approved_items: Vec<Uuid>,
    /// The client sent or approved something on this version in the portal (D24 signal).
    pub client_started: bool,
    /// Nobody at the client can send feedback in the portal (D40: information only).
    pub nobody_can_send: bool,
    /// Nobody at the client can approve in the portal (D40: information only).
    pub nobody_can_approve: bool,
    pub extra_pending: bool,
    /// The pending extra-round request of this version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved: Option<ApprovedStudio>,
}

/// Documentation-only: the studio or the client shape, by audience.
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum RoundPanelDoc {
    Studio(RoundPanelStudio),
    Client(RoundPanelClient),
}

/// The next round of a send on `version` (its step's when each review step has its own rounds),
/// or of the project when `version` is `None`.
pub(crate) async fn round_next(
    c: &mut PgConnection,
    project: ProjectId,
    version: Option<VersionId>,
) -> Result<RoundNext, sqlx::Error> {
    let step: Option<(Uuid, String)> = match version {
        None => None,
        Some(v) => {
            sqlx::query_as(
                "select m.id, m.name from app.versions v \
                 join app.milestones m on m.id = v.milestone_id where v.id = $1",
            )
            .bind(v.as_uuid())
            .fetch_optional(&mut *c)
            .await?
        }
    };
    let per_step = db::rounds::round_mode(c, project).await? == RoundMode::Milestone;
    let on = step.as_ref().filter(|_| per_step);
    let (number, limit, kind) =
        db::rounds::next_round(c, project, on.map(|(m, _)| MilestoneId(*m))).await?;
    Ok(RoundNext {
        number,
        limit,
        extra: kind == SendKind::Extra,
        step: on.map(|(_, name)| name.clone()),
    })
}

/// Whether some client member could act with `cap` in the portal (active, not deactivated);
/// for sending, any commenter counts in "Anyone at the client" mode (D2).
pub(crate) async fn client_holder(
    c: &mut PgConnection,
    project: ProjectId,
    caps: &[&str],
) -> Result<bool, sqlx::Error> {
    let caps: Vec<String> = caps.iter().map(|s| s.to_string()).collect();
    sqlx::query_scalar(
        "select exists (select 1 from app.project_members pm \
                        join app.users u on u.id = pm.user_id \
                        join app.role_capabilities rc on rc.role_id = pm.role_id \
                        where pm.project_id = $1 and pm.role_id is not null \
                          and pm.status = 'active' and u.status <> 'deactivated' \
                          and rc.cap_key = any($2))",
    )
    .bind(project.as_uuid())
    .bind(&caps)
    .fetch_one(c)
    .await
}

/// The approval that completed a review: its day, who gave it and its record.
type Approval = (NaiveDate, UserId, Option<db::on_behalf::OnBehalfRow>);

/// The day the review was approved, by whom and the approval's record, when complete: the
/// latest approval of the version's items.
async fn approval_of(
    c: &mut PgConnection,
    version: VersionId,
) -> Result<Option<Approval>, sqlx::Error> {
    let rows = db::approvals::for_version(c, version).await?;
    Ok(rows
        .into_iter()
        .max_by_key(|a| a.approved_at)
        .map(|a| (today_ist(a.approved_at), a.approved_by, a.on_behalf)))
}

/// The sendable drafts by author (client context).
async fn unsent_by_author(
    c: &mut PgConnection,
    drafts: &[Uuid],
    done: &[(UserId, String)],
    me: UserId,
) -> Result<Vec<UnsentByAuthor>, sqlx::Error> {
    if drafts.is_empty() {
        return Ok(Vec::new());
    }
    let rows: Vec<(Uuid, Option<String>, Vec<Uuid>)> = sqlx::query_as(
        "select c.author_id, u.display_name, array_agg(c.id order by c.created_at, c.id) from app.comments c \
         left join app.users u on u.id = c.author_id where c.id = any($1) \
         group by c.author_id, u.display_name \
         order by c.author_id = $2 desc, lower(u.display_name) nulls last, c.author_id",
    )
    .bind(drafts)
    .bind(me.as_uuid())
    .fetch_all(c)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(author, name, drafts)| UnsentByAuthor {
            name: name.unwrap_or_else(|| db::comments::FORMER_MEMBER.to_string()),
            mine: author == me.as_uuid(),
            count: u32::try_from(drafts.len()).unwrap_or(u32::MAX),
            done: done.iter().any(|(id, _)| id.as_uuid() == author),
            drafts,
        })
        .collect())
}

#[utoipa::path(
    get, path = "/api/projects/{id}/versions/{vid}/round", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    responses((status = 200, body = RoundPanelDoc), (status = 404))
)]
async fn panel(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_v)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw, &raw_v)?;
    require_in(&p, Cap::VersionViewShared, project)?;
    with_user(&state.db, p.user_id, async |c| {
        let belongs: bool = sqlx::query_scalar(
            "select exists (select 1 from app.versions where id = $1 and project_id = $2 \
             and deleted_at is null)",
        )
        .bind(version.as_uuid())
        .bind(project.as_uuid())
        .fetch_one(&mut *c)
        .await?;
        let facts = db::review_core::review_facts(c, version).await?;
        let (true, Some(facts)) = (belongs, facts) else {
            return Err(ApiError::NotFound);
        };
        let next = round_next(c, project, Some(version)).await?;
        let approved = if facts.complete {
            approval_of(c, version).await?
        } else {
            None
        };
        let approved_items: Vec<Uuid> = sqlx::query_scalar(
            "select vi.id from app.version_items vi              where vi.version_id = $1 and exists (                  select 1 from app.approvals a                  where a.slot_id = vi.slot_id and a.file_id = vi.file_id)              order by vi.position",
        )
        .bind(version.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        let addressed: Vec<Uuid> = sqlx::query_scalar(
            "select id from app.comments where addressed_in_version_id = $1 \
             and side = 'client' and status = 'addressed' order by id",
        )
        .bind(version.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        match p.side {
            Side::Client => {
                let mode = db::rounds::send_mode(c, project)
                    .await?
                    .ok_or(ApiError::NotFound)?;
                let powers = client_powers(&p, project, mode);
                // In a preview `user_id` is the previewed person (`preview_of` the Admin).
                let reader = p.user_id;
                // A preview never receives draft marks (Global Constraints, preview-as).
                let (drafts, verdicts) = if p.preview_of.is_some() {
                    (Vec::new(), Vec::new())
                } else {
                    db::rounds::client_batch(c, version).await?
                };
                let how = match &approved {
                    Some(_) => approval_how(c, project, version, reader).await?,
                    None => None,
                };
                let open_here = domain::review::client_may_comment(&facts).is_ok();
                // M1: drafts that can no longer be sent are not offered (the list says `not_sent`).
                let (drafts, verdicts) = if open_here {
                    (drafts, verdicts)
                } else {
                    (Vec::new(), Vec::new())
                };
                let done_people = if p.preview_of.is_some() {
                    Vec::new()
                } else {
                    db::ready::done_people(c, version).await?
                };
                let draft_ids: Vec<Uuid> = drafts.iter().map(|(id, _)| id.as_uuid()).collect();
                let unsent = unsent_by_author(c, &draft_ids, &done_people, p.user_id).await?;
                let joins_round = if open_here && !facts.extra_pending {
                    db::rounds::joinable_round(c, version)
                        .await?
                        .map(|r| r.number)
                } else {
                    None
                };
                let told_at = db::ready::last_told(c, version, p.user_id).await?;
                let leads: Vec<String> = db::ready::leads(c, project)
                    .await?
                    .into_iter()
                    .map(|(_, name)| name)
                    .collect();
                let ready = if p.preview_of.is_some() {
                    // A preview reads nothing of what the client people tell each other.
                    ReadyPanel {
                        leads,
                        told_at: None,
                        done: false,
                        done_people: Vec::new(),
                        may_tell: false,
                    }
                } else {
                    let done = done_people.iter().any(|(id, _)| *id == reader);
                    ReadyPanel {
                        may_tell: open_here && powers.comment && !leads.is_empty() && !done,
                        done,
                        done_people: done_people
                            .into_iter()
                            .filter(|(id, _)| *id != reader)
                            .map(|(_, name)| name)
                            .collect(),
                        leads,
                        told_at: told_at.map(instant),
                    }
                };
                let carried: Vec<(Uuid, Option<i32>, Uuid, Option<i32>)> = sqlx::query_as(
                    "select c.id, c.number, cv.id, cv.client_number from app.comments c \
                     join app.versions cv on cv.id = c.version_id \
                     join app.versions tv on tv.id = $1 \
                     where c.milestone_id = tv.milestone_id and cv.number < tv.number \
                       and c.side = 'client' and c.status in ('open', 'in_progress') \
                       and c.deleted_at is null \
                     order by c.number nulls last, c.id",
                )
                .bind(version.as_uuid())
                .fetch_all(&mut *c)
                .await?;
                let unaddressed_sent: i64 = sqlx::query_scalar(
                    "select count(*) from app.comments c \
                     join app.versions tv on tv.id = $1 \
                     where c.milestone_id = tv.milestone_id and c.side = 'client' \
                       and c.status in ('open', 'in_progress') \
                       and c.deleted_at is null",
                )
                .bind(version.as_uuid())
                .fetch_one(&mut *c)
                .await?;
                let approver = match &approved {
                    Some((_, by, None)) if *by != reader => {
                        sqlx::query_scalar::<_, String>(
                            "select display_name from app.users where id = $1",
                        )
                        .bind(by.as_uuid())
                        .fetch_optional(&mut *c)
                        .await?
                    }
                    _ => None,
                };
                Ok(Json(RoundPanelClient {
                    state: review_state(&facts),
                    is_current: facts.is_current,
                    archived: facts.archived,
                    powers,
                    round_next: next,
                    joins_round,
                    unsent,
                    ready,
                    drafts: drafts.into_iter().map(|(id, _)| id.as_uuid()).collect(),
                    verdicts: uuids(&verdicts),
                    addressed_total: u32::try_from(addressed.len()).unwrap_or(u32::MAX),
                    carried_open: u32::try_from(carried.len()).unwrap_or(u32::MAX),
                    carried_open_comments: carried
                        .into_iter()
                        .map(|(comment_id, number, version_id, version_client_number)| {
                            CarriedOpen {
                                comment_id,
                                number,
                                version_id,
                                version_client_number,
                            }
                        })
                        .collect(),
                    unaddressed_sent: u32::try_from(unaddressed_sent).unwrap_or(u32::MAX),
                    approved_items,
                    extra_pending: facts.extra_pending,
                    approved: approved.map(|(on, by, r)| ApprovedClient {
                        on,
                        by_you: r.is_none() && by == reader,
                        by_name: approver,
                        on_behalf: r.map(|r| OnBehalfClient {
                            via: r.via,
                            agreed_on: r.agreed_on,
                            note: r.note,
                        }),
                        how,
                    }),
                })
                .into_response())
            }
            Side::Studio => {
                let (logged, checkable) = db::rounds::logged_batch(c, version).await?;
                let mode = db::rounds::send_mode(c, project)
                    .await?
                    .ok_or(ApiError::NotFound)?;
                let send_caps: &[&str] = match mode {
                    SendMode::AnyMember => &["feedback.send", "comment.create"],
                    SendMode::ClientLeadOnly => &["feedback.send"],
                };
                let nobody_can_send = !client_holder(c, project, send_caps).await?;
                let nobody_can_approve = !client_holder(c, project, &["version.approve"]).await?;
                let request_id: Option<Uuid> = sqlx::query_scalar(
                    "select q.id from app.approval_requests q join app.rounds r on r.id = q.round_id \
                     where r.version_id = $1 and q.status = 'pending' order by q.requested_at limit 1",
                )
                .bind(version.as_uuid())
                .fetch_optional(&mut *c)
                .await?;
                let recorders = approved
                    .as_ref()
                    .and_then(|(_, _, r)| r.as_ref().map(|r| r.recorded_by));
                let names = StudioNames::load(c, &p, project, recorders).await?;
                Ok(Json(RoundPanelStudio {
                    state: review_state(&facts),
                    is_current: facts.is_current,
                    archived: facts.archived,
                    round_next: next,
                    may_record: can(&p, Cap::ClientDecisionRecord, Some(project)),
                    logged: logged.into_iter().map(|(id, _)| id.as_uuid()).collect(),
                    checkable: uuids(&checkable),
                    approved_items,
                    client_started: db::rounds::client_started(c, version).await?,
                    nobody_can_send,
                    nobody_can_approve,
                    extra_pending: facts.extra_pending,
                    request_id,
                    approved: approved.map(|(on, _, r)| ApprovedStudio {
                        on,
                        on_behalf: r.map(|r| {
                            names.on_behalf(r.via, r.agreed_on, r.note, r.recorded_by, r.recorded_at)
                        }),
                    }),
                })
                .into_response())
            }
        }
    })
    .await
}

// ---------------------------------------------------------------------------------------------
// Send, approve, record
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SendBody {
    /// The ids of the drafts the dialog showed (D9), all of them: the check against a batch that
    /// changed meanwhile.
    #[serde(default)]
    pub drafts: Vec<Uuid>,
    /// The ones to send. The others stay unsent drafts. Absent: all of `drafts`.
    #[serde(default)]
    pub chosen: Option<Vec<Uuid>>,
    /// The ids of the "looks good" checks the dialog showed.
    #[serde(default)]
    pub verdicts: Vec<Uuid>,
    /// Items approved with this send (`version.approve`).
    #[serde(default)]
    pub approve_items: Vec<Uuid>,
    /// The panel's `joins_round` the dialog showed: when the studio started meanwhile and the
    /// comments would use a new round, nothing is sent (`409 round_changed`). Absent: send
    /// either way.
    #[serde(default)]
    pub joins_round: Option<i32>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SentAnswer {
    /// Absent for a send without comments (not a round, D4).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<i32>,
    pub extra: bool,
    /// The comments were added to round `number`; no new round was made.
    pub joined: bool,
    pub rounds_used: u32,
    pub milestone_done: bool,
}

/// `409 round_changed`: the comments no longer join the round the dialog named. Nothing was sent.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RoundChanged {
    /// Always `round_changed`.
    pub error: String,
    pub joins_round: Option<i32>,
    pub round_next: RoundNext,
}

/// `409 batch_changed` with the current lists (D9).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BatchChanged {
    /// Always `batch_changed`.
    pub error: String,
    /// Client sends: the sendable drafts now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drafts: Option<Vec<Uuid>>,
    /// Recorded rounds: the logged comments now.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logged: Option<Vec<Uuid>>,
    /// The checks now (client sends) or the checkable addressed comments (recorded rounds).
    pub verdicts: Vec<Uuid>,
}

/// The rounds a send on `version` is counted among: the project's when they are shared, its
/// step's when each review step has its own (0125).
pub(crate) async fn rounds_used_on(
    c: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
) -> Result<u32, sqlx::Error> {
    let step = if db::rounds::round_mode(c, project).await? == RoundMode::Milestone {
        sqlx::query_scalar::<_, Uuid>("select milestone_id from app.versions where id = $1")
            .bind(version.as_uuid())
            .fetch_optional(&mut *c)
            .await?
            .map(MilestoneId)
    } else {
        None
    };
    Ok(db::rounds::counts(c, project, step).await?.0)
}

/// A send's outcome as the answer (the db wrote nothing on anything but `Sent`).
async fn sent_answer(
    c: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    o: SendOutcome,
    recorded: bool,
) -> Result<Response, ApiError> {
    match o {
        SendOutcome::Sent {
            round,
            number,
            extra,
            joined,
            milestone_done,
        } => {
            let used = rounds_used_on(c, project, version).await?;
            Ok(Json(SentAnswer {
                round_id: round.map(|r| r.as_uuid()),
                number,
                extra,
                joined,
                rounds_used: used,
                milestone_done,
            })
            .into_response())
        }
        SendOutcome::RoundChanged { joins } => Ok((
            StatusCode::CONFLICT,
            Json(RoundChanged {
                error: "round_changed".into(),
                joins_round: joins,
                round_next: round_next(c, project, Some(version)).await?,
            }),
        )
            .into_response()),
        SendOutcome::BatchChanged { drafts, verdicts } => {
            let (drafts, logged) = if recorded {
                (None, Some(uuids(&drafts)))
            } else {
                (Some(uuids(&drafts)), None)
            };
            Ok((
                StatusCode::CONFLICT,
                Json(BatchChanged {
                    error: "batch_changed".into(),
                    drafts,
                    logged,
                    verdicts: uuids(&verdicts),
                }),
            )
                .into_response())
        }
        SendOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        SendOutcome::NotFound => Err(ApiError::NotFound),
    }
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/send-feedback", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body = SendBody,
    responses((status = 200, body = SentAnswer), (status = 400), (status = 404),
              (status = 409, body = BatchChanged, description = "batch_changed, or round_changed (RoundChanged)"),
              (status = 422))
)]
async fn send_feedback(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_v)): Path<(String, String)>,
    body: Result<Json<SendBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw, &raw_v)?;
    if p.side != Side::Client {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::VersionViewShared, project)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let input = SendInput {
        version,
        expected_drafts: body.drafts.into_iter().map(CommentId).collect(),
        expected_verdicts: body.verdicts.into_iter().map(CommentId).collect(),
        approve_items: body.approve_items.into_iter().map(VersionItemId).collect(),
        chosen: body
            .chosen
            .map(|ids| ids.into_iter().map(CommentId).collect()),
        expected_join: body.joins_round,
    };
    with_user(&state.db, p.user_id, async |c| {
        let mode = db::rounds::send_mode(c, project)
            .await?
            .ok_or(ApiError::NotFound)?;
        let powers = client_powers(&p, project, mode);
        let o = db::rounds::send(c, project, p.user_id, powers, &input, now).await?;
        sent_answer(c, project, version, o, false).await
    })
    .await
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReadyAnswer {
    /// `false`: the caller told them in the last 12 hours, so no new message went.
    pub told: bool,
    /// The client leads.
    pub leads: Vec<String>,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/ready", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    responses((status = 200, body = ReadyAnswer), (status = 404), (status = 422))
)]
async fn ready(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_v)): Path<(String, String)>,
) -> Result<Json<ReadyAnswer>, ApiError> {
    let (project, version) = ids(&raw, &raw_v)?;
    if p.side != Side::Client {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::VersionViewShared, project)?;
    require_in(&p, Cap::CommentCreate, project)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let told = crate::routes::media::outcome(db::ready::tell(c, project, version, now).await?)?;
        let leads = db::ready::leads(c, project).await?;
        Ok(Json(ReadyAnswer {
            told,
            leads: leads.into_iter().map(|(_, name)| name).collect(),
        }))
    })
    .await
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ApprovedAnswer {
    pub milestone_done: bool,
}

/// D7 (owner decision, 16 Dec 2026): approve with the team's unsent comments as notes.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ApproveBody {
    /// Every unsent comment the dialog showed: they go to the studio as notes with the approval,
    /// using no new feedback round. Absent or empty: a plain approval (refused while drafts wait).
    #[serde(default)]
    pub notes: Vec<Uuid>,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/approve", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body(content = Option<ApproveBody>, description = "Optional: approve with notes (D7)"),
    responses((status = 200, body = ApprovedAnswer), (status = 400), (status = 404), (status = 422))
)]
async fn approve(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_v)): Path<(String, String)>,
    body: Result<Json<ApproveBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw, &raw_v)?;
    require_in(&p, Cap::VersionApprove, project)?;
    // No body (the plain Approve) is a plain approval.
    let notes: Vec<CommentId> = match body {
        Ok(Json(b)) => b.notes.into_iter().map(CommentId).collect(),
        Err(JsonRejection::MissingJsonContentType(_)) => Vec::new(),
        Err(e) => return Err(ApiError::bad_json(e)),
    };
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let outcome = if notes.is_empty() {
            db::rounds::approve_version(c, project, p.user_id, version, now).await?
        } else {
            let mode = db::rounds::send_mode(c, project)
                .await?
                .ok_or(ApiError::NotFound)?;
            let powers = client_powers(&p, project, mode);
            db::rounds::approve_with_notes(c, project, p.user_id, powers, version, &notes, now)
                .await?
        };
        match outcome {
            ApproveOutcome::Approved { milestone_done } => {
                Ok(Json(ApprovedAnswer { milestone_done }).into_response())
            }
            ApproveOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
            ApproveOutcome::NotFound => Err(ApiError::NotFound),
        }
    })
    .await
}

/// A check recorded for the client.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct RecordedVerdict {
    pub comment_id: Uuid,
    /// `true`: "looks good" (D16). `false` records nothing; "still needs work" is a logged
    /// comment that reopens the original.
    pub verified: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct RecordFeedbackBody {
    /// The logged comments the dialog showed (D9).
    #[serde(default)]
    pub logged: Vec<Uuid>,
    #[serde(default)]
    pub verdicts: Vec<RecordedVerdict>,
    /// The checkable addressed comments the dialog listed.
    #[serde(default)]
    pub checkable: Vec<Uuid>,
    #[serde(default)]
    pub approve_items: Vec<Uuid>,
    pub agreed: AgreementBody,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/record-feedback", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body = RecordFeedbackBody,
    responses((status = 200, body = SentAnswer), (status = 400), (status = 404),
              (status = 409, body = BatchChanged), (status = 422))
)]
async fn record_feedback(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_v)): Path<(String, String)>,
    body: Result<Json<RecordFeedbackBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw, &raw_v)?;
    require_in(&p, Cap::ClientDecisionRecord, project)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let input = RecordInput {
        version,
        expected_logged: body.logged.into_iter().map(CommentId).collect(),
        verdicts: body
            .verdicts
            .iter()
            .map(|v| (CommentId(v.comment_id), v.verified))
            .collect(),
        expected_verdicts: body.checkable.into_iter().map(CommentId).collect(),
        approve_items: body.approve_items.into_iter().map(VersionItemId).collect(),
    };
    with_user(&state.db, p.user_id, async |c| {
        let agreed = agreement(c, project, &body.agreed, now).await?;
        let o = db::rounds::record_feedback(c, project, p.user_id, &agreed, &input, now).await?;
        sent_answer(c, project, version, o, true).await
    })
    .await
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct RecordApprovalBody {
    pub agreed: AgreementBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct NotSent {
    pub name: String,
    pub count: i64,
}

/// What recording an approval leaves behind.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ApprovalCheck {
    pub not_sent: Vec<NotSent>,
}

pub(crate) async fn not_sent(
    c: &mut PgConnection,
    version: VersionId,
) -> Result<Vec<NotSent>, sqlx::Error> {
    Ok(db::rounds::client_unsent(c, version)
        .await?
        .into_iter()
        .map(|(name, count)| NotSent { name, count })
        .collect())
}

#[utoipa::path(
    get, path = "/api/projects/{id}/versions/{vid}/approval-check", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    responses((status = 200, body = ApprovalCheck), (status = 404))
)]
async fn approval_check(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_v)): Path<(String, String)>,
) -> Result<Json<ApprovalCheck>, ApiError> {
    let (project, version) = ids(&raw, &raw_v)?;
    require_in(&p, Cap::ClientDecisionRecord, project)?;
    with_user(&state.db, p.user_id, async |c| {
        db::versions::get_studio(c, project, version)
            .await?
            .ok_or(ApiError::NotFound)?;
        Ok(Json(ApprovalCheck {
            not_sent: not_sent(c, version).await?,
        }))
    })
    .await
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RecordedApprovalAnswer {
    pub milestone_done: bool,
    /// Unsent client comments that will not be sent now, by author: a name and a count, never
    /// their text (critique M1).
    pub not_sent: Vec<NotSent>,
    /// The client had sent or approved something on this version in the portal. Client drafts
    /// are invisible to the studio, so they never count here.
    pub client_started: bool,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/record-approval", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body = RecordApprovalBody,
    responses((status = 200, body = RecordedApprovalAnswer), (status = 400), (status = 404),
              (status = 409), (status = 422))
)]
async fn record_approval(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_v)): Path<(String, String)>,
    body: Result<Json<RecordApprovalBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw, &raw_v)?;
    require_in(&p, Cap::ClientDecisionRecord, project)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        let agreed = agreement(c, project, &body.agreed, now).await?;
        match db::rounds::record_approval(c, project, p.user_id, &agreed, version, now).await? {
            (ApproveOutcome::Approved { milestone_done }, started) => {
                Ok(Json(RecordedApprovalAnswer {
                    milestone_done,
                    not_sent: not_sent(c, version).await?,
                    client_started: started,
                })
                .into_response())
            }
            (ApproveOutcome::Refused(code), _) => Err(ApiError::Unprocessable(code)),
            (ApproveOutcome::NotFound, _) => Err(ApiError::NotFound),
        }
    })
    .await
}

// ---------------------------------------------------------------------------------------------
// Rounds
// ---------------------------------------------------------------------------------------------

/// Who sent a round, as the client reads it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(tag = "side", rename_all = "snake_case")]
pub enum RoundSenderClient {
    /// A client person, by name.
    Client { name: String },
    /// The studio on the client's behalf (D41): `on_behalf` says how and when.
    Studio,
}

/// A round as client users read it: never who recorded it, never studio ids.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RoundClient {
    pub id: Uuid,
    pub number: i32,
    pub milestone_id: Uuid,
    pub milestone_name: String,
    pub version_id: Uuid,
    pub version_client_number: i32,
    pub extra: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_status: Option<ApprovalStatus>,
    pub counted: bool,
    /// Only for a declined extra round: "Extra round not accepted: {note}". Any other "not
    /// counted" reason is the studio's own and never sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_counted_reason: Option<String>,
    pub sent_by: RoundSenderClient,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<OnBehalfClient>,
    pub sent_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback_due_on: Option<NaiveDate>,
    pub arrived_on: NaiveDate,
    pub comment_count: i32,
    pub approved_count: i32,
}

/// A round as studio users read it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RoundStudio {
    pub id: Uuid,
    pub number: i32,
    pub milestone_id: Uuid,
    pub milestone_name: String,
    pub version_id: Uuid,
    pub version_number: i32,
    pub version_client_number: i32,
    pub extra: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_status: Option<ApprovalStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra_request_id: Option<Uuid>,
    pub counted: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_counted_reason: Option<String>,
    /// `client` or `studio` (recorded for the client).
    pub sent_by_side: String,
    /// Client senders by name; a recorder by name with `people.view_artist_names`, otherwise
    /// "Studio" with no id.
    pub sent_by: ActorRef,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<OnBehalfStudio>,
    pub sent_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback_due_on: Option<NaiveDate>,
    pub arrived_on: NaiveDate,
    pub comment_count: i32,
    pub approved_count: i32,
}

#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum RoundsDoc {
    Studio(Vec<RoundStudio>),
    Client(Vec<RoundClient>),
}

fn client_round(r: RoundRow) -> RoundClient {
    // S-2 (fix round A): a Lead's "not counted" reason is the studio's own; the client reads a
    // reason only for its declined extra round (the decline note it was told).
    let declined = r.extra && r.extra_status == Some(ApprovalStatus::Declined);
    RoundClient {
        id: r.id.as_uuid(),
        number: r.number,
        milestone_id: r.milestone_id.as_uuid(),
        milestone_name: r.milestone_name,
        version_id: r.version_id.as_uuid(),
        version_client_number: r.version_client_number,
        extra: r.extra,
        extra_status: r.extra_status,
        counted: r.counted,
        not_counted_reason: if declined { r.not_counted_reason } else { None },
        sent_by: match r.sent_by_side {
            Side::Client => RoundSenderClient::Client {
                name: r.sent_by_name,
            },
            Side::Studio => RoundSenderClient::Studio,
        },
        on_behalf: r.on_behalf.map(|o| OnBehalfClient {
            via: o.via,
            agreed_on: o.agreed_on,
            note: o.note,
        }),
        sent_at: instant(r.sent_at),
        feedback_due_on: r.feedback_due_on,
        arrived_on: r.arrived_on,
        comment_count: r.comment_count,
        approved_count: r.approved_count,
    }
}

pub(crate) fn studio_round(r: RoundRow, names: &StudioNames) -> RoundStudio {
    let sent_by = match r.sent_by_side {
        Side::Client => ActorRef::named(r.sent_by, r.sent_by_name.clone()),
        Side::Studio => names.person(r.sent_by),
    };
    RoundStudio {
        id: r.id.as_uuid(),
        number: r.number,
        milestone_id: r.milestone_id.as_uuid(),
        milestone_name: r.milestone_name,
        version_id: r.version_id.as_uuid(),
        version_number: r.version_number,
        version_client_number: r.version_client_number,
        extra: r.extra,
        extra_status: r.extra_status,
        extra_request_id: r.extra_request_id.map(|q| q.as_uuid()),
        counted: r.counted,
        not_counted_reason: r.not_counted_reason,
        sent_by_side: match r.sent_by_side {
            Side::Client => "client",
            Side::Studio => "studio",
        }
        .into(),
        sent_by,
        on_behalf: r
            .on_behalf
            .map(|o| names.on_behalf(o.via, o.agreed_on, o.note, o.recorded_by, o.recorded_at)),
        sent_at: instant(r.sent_at),
        feedback_due_on: r.feedback_due_on,
        arrived_on: r.arrived_on,
        comment_count: r.comment_count,
        approved_count: r.approved_count,
    }
}

#[utoipa::path(
    get, path = "/api/projects/{id}/rounds", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = RoundsDoc), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::ProjectView, project)?;
    with_user(&state.db, p.user_id, async |c| {
        let visible: bool =
            sqlx::query_scalar("select exists (select 1 from app.projects where id = $1)")
                .bind(project.as_uuid())
                .fetch_one(&mut *c)
                .await?;
        if !visible {
            return Err(ApiError::NotFound);
        }
        let rows = db::rounds::list(c, project).await?;
        Ok(match p.side {
            Side::Client => {
                Json(rows.into_iter().map(client_round).collect::<Vec<_>>()).into_response()
            }
            Side::Studio => {
                let studio_people: Vec<UserId> = rows
                    .iter()
                    .filter(|r| r.sent_by_side == Side::Studio)
                    .map(|r| r.sent_by)
                    .chain(
                        rows.iter()
                            .filter_map(|r| r.on_behalf.as_ref().map(|o| o.recorded_by)),
                    )
                    .collect();
                let names = StudioNames::load(c, &p, project, studio_people).await?;
                Json(
                    rows.into_iter()
                        .map(|r| studio_round(r, &names))
                        .collect::<Vec<_>>(),
                )
                .into_response()
            }
        })
    })
    .await
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct NotCountedBody {
    /// 1–500 characters.
    pub reason: String,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/rounds/{rid}/not-counted", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("rid" = uuid::Uuid, Path, description = "Round id")),
    request_body = NotCountedBody,
    responses((status = 204), (status = 400), (status = 404), (status = 422))
)]
async fn not_counted(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_r)): Path<(String, String)>,
    body: Result<Json<NotCountedBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    let round: RoundId = parse_id(&raw_r)?;
    require_in(&p, Cap::RoundMarkNotCounted, project)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        crate::routes::media::outcome(
            db::rounds::mark_not_counted(c, project, round, &body.reason, p.user_id, now).await?,
        )
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        panel,
        ready,
        approval_check,
        send_feedback,
        approve,
        record_feedback,
        record_approval,
        list,
        not_counted
    ),
    components(schemas(
        RoundNext,
        ApprovedClient,
        CarriedOpen,
        ApprovedStudio,
        RoundPanelClient,
        RoundPanelStudio,
        RoundPanelDoc,
        SendBody,
        SentAnswer,
        RoundChanged,
        UnsentByAuthor,
        ReadyPanel,
        ReadyAnswer,
        NotSent,
        ApprovalCheck,
        BatchChanged,
        ApprovedAnswer,
        ApproveBody,
        RecordedVerdict,
        RecordFeedbackBody,
        RecordApprovalBody,
        RecordedApprovalAnswer,
        RoundSenderClient,
        RoundClient,
        RoundStudio,
        RoundsDoc,
        NotCountedBody,
    ))
)]
pub struct Doc;
