//! The client's progress on one project (Plan 6).
//!
//! - `GET /api/projects/{id}/progress` (client only; `project.view`; read-only): S1 serves
//!   `needs_you`, what waits on the client from the one rule `domain::needs_you`, in the
//!   within-project order (D4), each item with `can_act` / `can_finish` **for the caller**
//!   (D3) and its link (D5). A studio caller, an unknown or an invisible project get the
//!   identical `404` (D1). A preview of a client person is a client principal: it gets that
//!   person's items and powers (D1), never draft counts (preview-as rule); writes stay
//!   `403 preview_read_only`.
//! - S3 adds where things stand: `next_from_us`, `latest_seen` (both from `domain::progress`),
//!   `withdrawn_finals` (never who withdrew), `recent_history` (the newest 5 as the history
//!   route reads them for a client; recorded entries carry how/when/note and never the
//!   recorder) and `history_more`.
//! - Lateness is never a field: reviews carry `due_on` only (D21).
//! - One read-only transaction per response (`statement_timeout` 5 s).

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use chrono::NaiveDate;
use db::tx::with_user_read_only;
use domain::capability::Cap;
use domain::needs_you::{Need, NeedDetail, NeedKind, needs, powers_of};
use domain::on_behalf::Channel;
use domain::planning::{ChangeKind, MilestoneKind, today_ist};
use domain::principal::Side;
use domain::progress::{ProgressStep, latest_seen, next_from_us, progress_steps};
use domain::review::ReviewState;
use serde::Serialize;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::history::{HistoryEntryClient, client_entry},
    scope::{parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/progress", get(progress))
}

/// One thing waiting on the client (D2-D6). Kind-specific keys are present only for their
/// kind; restricted keys are absent, never null.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct NeedItem {
    /// Stable while the thing waits (Plan 7's reminders key on it).
    pub key: String,
    pub kind: NeedKind,
    pub project_id: Uuid,
    pub project_name: String,
    /// The plan item: the project id; a date change: the request id; a review: the version id.
    pub subject_id: Uuid,
    /// The IST day it started waiting.
    pub since_on: NaiveDate,
    /// Reviews only: when feedback is due. Never a lateness count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_on: Option<NaiveDate>,
    /// The caller can do something about it here.
    pub can_act: bool,
    /// The caller can finish it here; otherwise a client lead does, or the studio records it.
    pub can_finish: bool,
    /// A date change while the plan waits: approving waits for the plan.
    pub blocked_by_plan: bool,
    /// Draft comments of the team waiting to be sent (people who can send only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drafts: Option<u32>,
    /// Where the item leads (D5); also Plan 7's message link.
    pub href: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_version: Option<i32>,
    /// The plan was confirmed before: this is an update to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_update: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_kind: Option<ChangeKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milestone_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
}

/// "Next from us" (D11): the first client-facing milestone the studio owes, in plan order.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NextFromUsView {
    pub milestone_name: String,
    pub kind: MilestoneKind,
    /// Absent when the date is not visible to the client yet: "date to be agreed".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_on: Option<NaiveDate>,
    pub agreed: bool,
}

/// How a decision was recorded for the client: how and the day agreed; never by whom.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SeenOnBehalf {
    pub via: Channel,
    pub agreed_on: NaiveDate,
}

/// "Latest seen" (D12): the review version shared most recently.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct LatestSeenView {
    pub version_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
    pub milestone_name: String,
    pub shared_on: NaiveDate,
    pub state: ReviewState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_on: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<SeenOnBehalf>,
}

/// A final the studio took back and has not released again (D13). Never says who.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WithdrawnFinalView {
    pub client_number: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub withdrawn_on: NaiveDate,
    pub reason: String,
}

/// The client's progress on one project. Plan 6 S2 adds the contact.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ClientProgress {
    /// The IST day the answer was computed for.
    pub today: NaiveDate,
    /// What waits on the client, in the within-project order (D4).
    pub needs_you: Vec<NeedItem>,
    /// The first milestone the studio owes (D11); absent when there is none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_from_us: Option<NextFromUsView>,
    /// The review version shared most recently (D12); absent before the first share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_seen: Option<LatestSeenView>,
    /// Finals taken back by the studio and not released again (D13), oldest first.
    pub withdrawn_finals: Vec<WithdrawnFinalView>,
    /// The newest history entries, at most `RECENT_HISTORY` (D14), as `GET …/history` reads.
    pub recent_history: Vec<HistoryEntryClient>,
    /// There are older entries: "See all history".
    pub history_more: bool,
    /// The progress line (D16, S4): every milestone the client sees in plan order, internal ones
    /// included, with the first one not done marked `current`.
    pub steps: Vec<ProgressStep>,
    /// The project's studio contact: a name and an email, never an id (Plan 6 S2; no WhatsApp).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contact: Option<ContactItem>,
}

/// What a client may see of the project's contact.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ContactItem {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

/// Where an item leads (D5): the plan and date changes on the project page, a review on its
/// version.
pub(crate) fn href(n: &Need) -> String {
    match &n.detail {
        NeedDetail::Plan { .. } => format!("/projects/{}#plan", n.project),
        NeedDetail::Change { .. } => format!("/projects/{}#change-{}", n.project, n.subject),
        NeedDetail::Review { version, .. } => format!("/projects/{}/versions/{version}", n.project),
    }
}

/// The API shape of an item. `preview`: a preview never receives draft counts.
pub(crate) fn need_item(n: Need, preview: bool) -> NeedItem {
    let href = href(&n);
    let mut item = NeedItem {
        key: n.key,
        kind: n.kind,
        project_id: n.project.as_uuid(),
        project_name: n.project_name,
        subject_id: n.subject,
        since_on: n.since_on,
        due_on: n.due_on,
        can_act: n.can_act,
        can_finish: n.can_finish,
        blocked_by_plan: n.blocked_by_plan,
        drafts: if preview { None } else { n.drafts },
        href,
        plan_version: None,
        plan_update: None,
        change_kind: None,
        milestone_name: None,
        from: None,
        to: None,
        version_id: None,
        client_number: None,
    };
    match n.detail {
        NeedDetail::Plan { version, update } => {
            item.plan_version = Some(version);
            item.plan_update = Some(update);
        }
        NeedDetail::Change {
            milestone_name,
            kind,
            from,
            to,
        } => {
            item.milestone_name = Some(milestone_name);
            item.change_kind = Some(kind);
            item.from = Some(from);
            item.to = to;
        }
        NeedDetail::Review {
            milestone_name,
            version,
            client_number,
        } => {
            item.milestone_name = Some(milestone_name);
            item.version_id = Some(version.as_uuid());
            item.client_number = client_number;
        }
    }
    item
}

/// How many history entries the project page shows before "See all history" (D14).
pub const RECENT_HISTORY: usize = db::client_progress::RECENT_HISTORY;

/// The read statement timeout of the client's progress and home (Plan 6 limits).
pub(crate) async fn read_timeout(c: &mut sqlx::PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("set local statement_timeout = '5s'")
        .execute(c)
        .await
        .map(|_| ())
}

#[utoipa::path(
    get, path = "/api/projects/{id}/progress", tag = "client",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = ClientProgress), (status = 404))
)]
async fn progress(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<ClientProgress>, ApiError> {
    let project = parse_project_id(&raw)?;
    if p.side != Side::Client {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::ProjectView, project)?;
    let today = today_ist(state.clock.now());
    let (found, contact) = with_user_read_only(&state.db, p.user_id, async |c| {
        read_timeout(c).await?;
        let Some(facts) = db::client_progress::needs_facts(c, project).await? else {
            return Ok::<_, sqlx::Error>((None, None));
        };
        let standing = db::client_progress::standing(c, project).await?;
        let milestones = db::milestones::list_client(c, project).await?;
        let contact = db::contact::for_client(c, project).await?;
        Ok((standing.map(|s| (facts, s, milestones)), contact))
    })
    .await?;
    let (facts, standing, milestones) = found.ok_or(ApiError::NotFound)?;
    let powers = powers_of(&p, project, facts.send_mode);
    let preview = p.preview_of.is_some();
    let next = next_from_us(&standing.lines).map(|n| NextFromUsView {
        milestone_name: n.milestone_name,
        kind: n.kind,
        due_on: n.due_on,
        agreed: n.agreed,
    });
    let seen = latest_seen(&standing.seen).map(|c| LatestSeenView {
        version_id: c.version.as_uuid(),
        client_number: c.client_number,
        milestone_name: c.milestone_name.clone(),
        shared_on: c.shared_on,
        state: c.state,
        approved_on: c.approved_on,
        on_behalf: c.recorded.map(|(via, agreed_on)| SeenOnBehalf { via, agreed_on }),
    });
    let withdrawn_finals = standing
        .withdrawn
        .into_iter()
        .map(|w| WithdrawnFinalView {
            client_number: w.client_number,
            label: w.label,
            withdrawn_on: today_ist(w.withdrawn_at),
            reason: w.reason,
        })
        .collect();
    let history_more = standing.recent.len() > RECENT_HISTORY;
    let recent_history = standing
        .recent
        .into_iter()
        .take(RECENT_HISTORY)
        .map(client_entry)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(ClientProgress {
        today,
        needs_you: needs(&facts, powers)
            .into_iter()
            .map(|n| need_item(n, preview))
            .collect(),
        next_from_us: next,
        latest_seen: seen,
        withdrawn_finals,
        recent_history,
        history_more,
        steps: progress_steps(milestones.iter().map(|m| (m.name.as_str(), m.status))),
        contact: contact.map(|c| ContactItem {
            name: c.name,
            email: c.email,
        }),
    }))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(progress),
    components(schemas(
        ClientProgress,
        NeedItem,
        NeedKind,
        NextFromUsView,
        LatestSeenView,
        SeenOnBehalf,
        WithdrawnFinalView,
        MilestoneKind,
        ReviewState,
        Channel,
        ContactItem,
        ProgressStep
    ))
)]
pub struct Doc;
