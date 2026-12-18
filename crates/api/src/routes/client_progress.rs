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
//! - UX redesign S2 adds `your_turn` (the first need the caller can do something about),
//!   `timeline` (one row per step, with its latest shared version) and `files_ready`.
//! - `due_on` is the due day (SPEC-3: a plan or date change two working days after it was sent, a
//!   review its feedback day). `urgency` is the same day as a count of working days
//!   (`domain::urgency`): day, total, left or late, and the agreed delivery date when there is one.
//! - One read-only transaction per response (`statement_timeout` 5 s).

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use chrono::NaiveDate;
use db::client_progress::Colleague;
use db::tx::with_user_read_only;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::UserId;
use domain::media::MediaKind;
use domain::needs_you::{Need, NeedDetail, NeedKind, needs, powers_of, required_caps};
use domain::on_behalf::Channel;
use domain::planning::{ChangeKind, MilestoneKind, today_ist};
use domain::principal::{Principal, Side};
use domain::progress::{
    ProgressStep, TimelineState, latest_seen, next_from_us, progress_steps, timeline_state,
};
use domain::review::{ReviewState, SendMode};
use domain::schedule::Calendar;
use domain::urgency::{Urgency, urgency};
use serde::Serialize;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::history::{ApprovalHow, HistoryEntryClient, approval_how, client_entry},
    scope::{parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/progress", get(progress))
}

/// One thing waiting on the client (D2-D6). Kind-specific keys are present only for their
/// kind; restricted keys are absent, never null.
///
/// Keys (Plan 7 contract): `confirm_plan:{project}:{version}`, `decide_date_change:{request}`,
/// `review:{version}`, and `review:{version}:{reopen_epoch}` for a review a Lead reopened
/// (Unix seconds of the reopen; gate C-1).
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
    /// When it is due (SPEC-3: a review's feedback day; a plan or date change two working days
    /// after it was sent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_on: Option<NaiveDate>,
    /// The project is on hold: no due day, "no rush while it is on hold".
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub on_hold: bool,
    /// The bar: where `due_on` stands in working days. Present with `due_on`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub urgency: Option<Urgency>,
    /// The caller can do something about it here.
    pub can_act: bool,
    /// The caller can finish it here; otherwise a client lead does, or the studio records it.
    pub can_finish: bool,
    /// A date change while the plan waits: approving waits for the plan.
    pub blocked_by_plan: bool,
    /// Draft comments of the team waiting to be sent (people who can send only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drafts: Option<u32>,
    /// Where the item leads (D5); also Plan 7's message link. Always present; whether the
    /// caller may follow it is `can_open`.
    pub href: String,
    /// The caller can open `href` (gate C-2): `false` for a review when the person lacks
    /// `version.view_shared` (the version page would be a 404). The page then shows the item
    /// without a link. Plan and date-change items are always `true`.
    pub can_open: bool,
    /// Some active client member can finish the item (gate P-2). `false`: nobody at the client
    /// can, so the page says the studio is waiting to hear from the team rather than "Waiting for
    /// your client lead".
    pub client_lead_present: bool,
    /// The caller cannot finish it: the colleagues who can, by name (active members only). Absent
    /// when the caller can, or when nobody at the client can.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[schema(required = false)]
    pub waits_for: Vec<String>,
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
    /// How the approval was given, when approved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_how: Option<ApprovalHow>,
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

/// The latest version of a step the client was given.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct TimelineVersion {
    pub version_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
    pub shared_on: NaiveDate,
    pub state: ReviewState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approved_on: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_behalf: Option<SeenOnBehalf>,
}

/// One step of the project, as the client reads the plan.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct TimelineRow {
    pub milestone_id: Uuid,
    pub name: String,
    pub kind: MilestoneKind,
    pub state: TimelineState,
    /// Absent when the client is shown no date (internal steps, a plan never sent).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_on: Option<NaiveDate>,
    /// The client agreed to `due_on`.
    pub agreed: bool,
    /// Absent before the first share, and for who may not open versions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<TimelineVersion>,
}

/// A released file. Download: `POST /api/projects/{id}/files/{file_id}/download`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReadyFile {
    pub file_id: Uuid,
    /// The item's name, never the file's own.
    pub name: String,
    pub media_kind: MediaKind,
    pub size_bytes: i64,
}

/// The final files the client can download now.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FilesReady {
    /// The day of the latest release.
    pub released_on: NaiveDate,
    /// Newest release first.
    pub files: Vec<ReadyFile>,
}

/// The client's progress on one project. Plan 6 S2 adds the contact.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ClientProgress {
    /// The IST day the answer was computed for.
    pub today: NaiveDate,
    /// What waits on the client, in the within-project order (D4).
    pub needs_you: Vec<NeedItem>,
    /// "Your turn": the first item of `needs_you` the caller can do something about and that does
    /// not wait for another one. Absent when it is nobody's turn, or a colleague's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub your_turn: Option<NeedItem>,
    /// Every step the client sees, in plan order.
    pub timeline: Vec<TimelineRow>,
    /// Present when final files are released and the caller may download them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files_ready: Option<FilesReady>,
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

/// The colleagues who can finish `n` when the caller cannot.
fn waits_for(n: &Need, mode: SendMode, me: UserId, colleagues: &[Colleague]) -> Vec<String> {
    if n.can_finish {
        return Vec::new();
    }
    let caps = required_caps(n.kind, mode);
    colleagues
        .iter()
        .filter(|c| c.user != me && caps.iter().any(|k| c.caps.contains(k)))
        .map(|c| c.name.clone())
        .collect()
}

/// What the bar needs besides the item: the day, the studio's calendar and the delivery date the
/// client agreed to (never a planned one).
pub(crate) struct BarCtx<'a> {
    pub today: NaiveDate,
    pub cal: Calendar<'a>,
    pub delivery: Option<NaiveDate>,
}

/// The agreed delivery date among a project's client-visible milestones.
pub(crate) fn agreed_delivery<I>(rows: I) -> Option<NaiveDate>
where
    I: IntoIterator<Item = (MilestoneKind, bool, Option<NaiveDate>)>,
{
    rows.into_iter()
        .find(|(kind, agreed, _)| *kind == MilestoneKind::Delivery && *agreed)
        .and_then(|(_, _, due)| due)
}

/// The API shape of an item for `p`. A preview never receives draft counts. `colleagues`: the
/// project's client people (`colleagues_many`).
pub(crate) fn need_item(
    n: Need,
    p: &Principal,
    mode: SendMode,
    colleagues: &[Colleague],
    bar: &BarCtx<'_>,
) -> NeedItem {
    let preview = p.preview_of.is_some();
    let waits_for = waits_for(&n, mode, p.user_id, colleagues);
    let href = href(&n);
    let mut item = NeedItem {
        key: n.key,
        kind: n.kind,
        project_id: n.project.as_uuid(),
        project_name: n.project_name,
        subject_id: n.subject,
        since_on: n.since_on,
        due_on: n.due_on,
        on_hold: n.on_hold,
        urgency: n
            .due_on
            .map(|due| urgency(n.since_on, due, bar.today, bar.delivery, &bar.cal)),
        can_act: n.can_act,
        can_finish: n.can_finish,
        blocked_by_plan: n.blocked_by_plan,
        drafts: if preview { None } else { n.drafts },
        href,
        can_open: n.can_open,
        client_lead_present: n.client_lead_present,
        waits_for,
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
    // C-7: the project, its review states and its milestones are read once for the whole page.
    let (found, contact, how, recorder, colleagues, working) =
        with_user_read_only(&state.db, p.user_id, async |c| {
            read_timeout(c).await?;
            let Some(page) = db::client_progress::project_page(c, project).await? else {
                return Ok::<_, sqlx::Error>((
                    None,
                    None,
                    None,
                    None,
                    Vec::new(),
                    (Vec::new(), Vec::new()),
                ));
            };
            let contact = db::contact::for_client(c, project).await?;
            let approved = latest_seen(&page.1.seen)
                .filter(|s| s.state == ReviewState::Approved)
                .map(|s| s.version);
            let how = match approved {
                Some(v) => approval_how(c, project, v, p.user_id).await?,
                None => None,
            };
            let recorder = db::contact::recording_contacts(c, &[project])
                .await?
                .remove(&project.as_uuid());
            let colleagues = db::client_progress::colleagues_many(c, &[project])
                .await?
                .remove(&project.as_uuid())
                .unwrap_or_default();
            let working = db::client_progress::studio_working_days(c, project).await?;
            Ok((Some(page), contact, how, recorder, colleagues, working))
        })
        .await?;
    let (facts, standing) = found.ok_or(ApiError::NotFound)?;
    let steps = progress_steps(standing.lines.iter().map(|m| (m.name.as_str(), m.status)));
    let powers = powers_of(&p, project, facts.send_mode);
    let bar = BarCtx {
        today,
        cal: Calendar {
            weekdays: &working.0,
            holidays: &working.1,
        },
        delivery: agreed_delivery(standing.lines.iter().map(|l| (l.kind, l.agreed, l.due_on))),
    };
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
        on_behalf: c
            .recorded
            .map(|(via, agreed_on)| SeenOnBehalf { via, agreed_on }),
        approved_how: how,
    });
    let see_versions = powers.open_review;
    let timeline = standing
        .lines
        .iter()
        .map(|l| {
            let seen = standing.seen.iter().find(|s| s.milestone == l.id);
            TimelineRow {
                milestone_id: l.id.as_uuid(),
                name: l.name.clone(),
                kind: l.kind,
                state: timeline_state(l.kind, l.status, seen.map(|s| s.state)),
                due_on: l.due_on,
                agreed: l.agreed,
                version: seen.filter(|_| see_versions).map(|s| TimelineVersion {
                    version_id: s.version.as_uuid(),
                    client_number: s.client_number,
                    shared_on: s.shared_on,
                    state: s.state,
                    approved_on: s.approved_on,
                    on_behalf: s
                        .recorded
                        .map(|(via, agreed_on)| SeenOnBehalf { via, agreed_on }),
                }),
            }
        })
        .collect();
    let files_ready = standing
        .finals
        .last()
        .map(|f| today_ist(f.released_at))
        .filter(|_| can(&p, Cap::FinalDownload, Some(project)))
        .map(|released_on| FilesReady {
            released_on,
            files: standing
                .finals
                .iter()
                .rev()
                .flat_map(|f| &f.items)
                .map(|i| ReadyFile {
                    file_id: i.file_id.as_uuid(),
                    name: i.slot_name.clone(),
                    media_kind: i.media_kind,
                    size_bytes: i.size_bytes,
                })
                .collect(),
        });
    let waiting = needs(&facts, powers);
    let your_turn = waiting
        .iter()
        .find(|n| n.can_act && n.can_open && !n.blocked_by_plan)
        .cloned()
        .map(|n| need_item(n, &p, facts.send_mode, &colleagues, &bar));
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
        .map(|r| client_entry(r, recorder.as_ref(), p.user_id))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Json(ClientProgress {
        today,
        needs_you: waiting
            .into_iter()
            .map(|n| need_item(n, &p, facts.send_mode, &colleagues, &bar))
            .collect(),
        your_turn,
        timeline,
        files_ready,
        next_from_us: next,
        latest_seen: seen,
        withdrawn_finals,
        recent_history,
        history_more,
        steps,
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
        ProgressStep,
        TimelineRow,
        TimelineState,
        TimelineVersion,
        FilesReady,
        ReadyFile
    ))
)]
pub struct Doc;
