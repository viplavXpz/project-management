//! The client's progress on one project (Plan 6).
//!
//! - `GET /api/projects/{id}/progress` (client only; `project.view`; read-only): S1 serves
//!   `needs_you`, what waits on the client from the one rule `domain::needs_you`, in the
//!   within-project order (D4), each item with `can_act` / `can_finish` **for the caller**
//!   (D3) and its link (D5). A studio caller, an unknown or an invisible project get the
//!   identical `404` (D1). A preview of a client person is a client principal: it gets that
//!   person's items and powers (D1), never draft counts (preview-as rule); writes stay
//!   `403 preview_read_only`.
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
use domain::planning::{ChangeKind, today_ist};
use domain::principal::Side;
use domain::progress::{ProgressStep, progress_steps};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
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

/// The client's progress on one project. Plan 6 S2 and S3 add their fields.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ClientProgress {
    /// The IST day the answer was computed for.
    pub today: NaiveDate,
    /// What waits on the client, in the within-project order (D4).
    pub needs_you: Vec<NeedItem>,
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
    let (facts, milestones, contact) = with_user_read_only(&state.db, p.user_id, async |c| {
        read_timeout(c).await?;
        let Some(facts) = db::client_progress::needs_facts(c, project).await? else {
            return Ok::<_, sqlx::Error>(None);
        };
        let milestones = db::milestones::list_client(c, project).await?;
        let contact = db::contact::for_client(c, project).await?;
        Ok(Some((facts, milestones, contact)))
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    let powers = powers_of(&p, project, facts.send_mode);
    let preview = p.preview_of.is_some();
    Ok(Json(ClientProgress {
        today,
        needs_you: needs(&facts, powers)
            .into_iter()
            .map(|n| need_item(n, preview))
            .collect(),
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
    components(schemas(ClientProgress, NeedItem, NeedKind, ProgressStep, ContactItem))
)]
pub struct Doc;
