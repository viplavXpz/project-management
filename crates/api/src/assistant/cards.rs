//! Change cards (design 5.2, 5.3): the model's change calls of one turn become one card, stored
//! by the server for the person who asked, in call order. Nothing is applied here; Confirm
//! (Task 3.2) runs each line through its real route.
//!
//! - **Arguments** are the target route's path ids and request body ([`request_of`]), checked
//!   against the route's own body type. The server adds what the page itself would send from
//!   what the person sees now (`tools::filled_by_server`): the dates and people a date change
//!   expects, and an invitation's role.
//! - **A call that can't be a line** (an argument the tool does not take, a body the route would
//!   refuse to read, something the person cannot see or that is not there) becomes a line with
//!   the tool's plain label, the warning [`NOT_PREPARED`] **always with the reason in plain
//!   words** ("the project name is longer than 120 characters", "a new project needs its client
//!   company") and `prepared: false` (never sent); the chat goes on, and the model is shown the
//!   reasons once to put them right (`routes::assistant::chat`).
//! - **Text** is the server's: plain words from the arguments and the names the person can see
//!   (read as them, under row-level security), dates as the portal's `rowDay` writes them. The
//!   model's words never reach a card, except the names it gives (a new project's, a milestone's,
//!   a client person's), tidied (trimmed, each run of spaces or control characters one space) and
//!   checked against the route's own limits; the tidied name is what the line sends. **Every term
//!   a line sends is in its words**, the usual ones left unsaid: a new project's code, job type,
//!   feedback rounds, who sends feedback, the first client person's role, and "a new client
//!   company" when no company the person sees has that name (any letter case); disputed comments
//!   when a line gives them out too. What the server **assumes** for a new project (the
//!   last-used template, as the New project form picks it; 3 feedback rounds) is said as
//!   "Assumed: …".
//! - **One company:** a company named by name is matched, as the person sees them, against the
//!   clients and the prospects sales holds; a match is sent by its id, so the route uses that
//!   record (a prospect becomes a client) and never makes a second company of the same name.
//! - **References:** a path id may be `"$N.project_id"` (the project line `N` creates) or
//!   `"$N.milestone_id"` (the milestone line `N` adds); a milestone of a project the card creates
//!   is named by `milestone_name`. They are stored as given and resolved when the line runs
//!   (`super::apply`).
//! - **Warnings** come from [`super::warnings`], against the state each line will find: the
//!   state now, with the card's earlier lines applied (a plan an earlier line sends, a plan an
//!   earlier date change takes back, invitations an earlier line makes).
//! - A card holds at most [`MAX_LINES`] lines, enough for a whole project (create it, date and
//!   staff each milestone, invite the client, set sharing, send the plan), and expires
//!   [`LIFETIME_MINUTES`] after it is made (`state.clock`).
//! - **One open card per person:** a new card cancels the person's earlier open ones, so two
//!   overlapping cards can never both be confirmed.

use std::collections::HashMap;

use axum::http::Method;
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use db::tx::{with_user, with_user_read_only};
use domain::assistant::card::CardLine;
use domain::assistant::tools::{
    ADD_MILESTONE, APPLY_TEMPLATE, ASSIGN_COMMENTS, ASSIGN_PEOPLE, CREATE_PROJECT, INVITE_CLIENT,
    MOVE_DATES, REMOVE_MILESTONE, RENAME_MILESTONE, RESULT_KEYS, SEND_PLAN, SET_MILESTONE_DATES,
    SET_MY_STATUS, SET_SHARING, ToolKind, ToolSpec, UPDATE_PROJECT,
};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, TaskId, TemplateId};
use domain::planning::{MilestoneKind, PlanStatus, WorkStatus, today_ist};
use domain::principal::{Principal, ProjectScope};
use domain::schedule::{ItemRef, Span};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::warnings::{self, Ctx, Milestone};
use crate::routes::assignments::AssignManyBody;
use crate::routes::invitations::ProjectBody;
use crate::routes::milestones::{AssigneesBody, CreateMilestone, UpdateMilestone};
use crate::routes::my_work::WorkStatusBody;
use crate::routes::projects::{CreateProject, UpdateProject};
use crate::routes::schedule::{ChangeBody, ChangeDates, ChangeItem, ScheduleItemKind};
use crate::routes::sharing::SharingBody;
use crate::{AppState, error::ApiError};

/// The helper's reply when it made a card.
pub const PREPARED: &str = "Here's what I'll do. Nothing changes until you confirm.";
/// The warning of a line the server could not prepare (always followed by its reason).
pub const NOT_PREPARED: &str = "This step couldn't be prepared";
/// Added to [`PREPARED`] when the model asked for more changes than a card holds.
pub const TOO_MANY_LINES: &str = "I could fit only the first 25 changes on this card.";
/// The most lines on one card: a whole project (create it, date and staff each milestone, invite
/// the client, set sharing, send the plan) fits.
pub const MAX_LINES: usize = 25;
/// How long a card can be confirmed.
pub const LIFETIME_MINUTES: i64 = 30;
/// A contact that is not in the person's own words.
const NOT_TYPED: &str = "that email address or phone number isn't one the person typed: use only \
                         what they wrote, or ask them for it";
/// A line whose value the route would not read, with no plainer reason.
const UNREADABLE: &str = "one of its values isn't one the page would send (dates are YYYY-MM-DD, \
                          ids come from what the helper read)";

/// The words of a line the server could not prepare.
pub fn label(tool: &str) -> &'static str {
    match tool {
        CREATE_PROJECT => "Create a project",
        SET_MILESTONE_DATES => "Set a milestone's dates",
        ASSIGN_PEOPLE => "Put people on a milestone",
        INVITE_CLIENT => "Invite a client person",
        SEND_PLAN => "Send the plan",
        ASSIGN_COMMENTS => "Give client comments to someone",
        MOVE_DATES => "Move dates",
        SET_MY_STATUS => "Set the status of my work",
        ADD_MILESTONE => "Add a milestone",
        RENAME_MILESTONE => "Rename a milestone",
        REMOVE_MILESTONE => "Remove a milestone",
        APPLY_TEMPLATE => "Start a plan from a template",
        SET_SHARING => "Set sharing and QC",
        UPDATE_PROJECT => "Change project details",
        _ => "A change",
    }
}

// ---------------------------------------------------------------------------------------------
// From a line to its route
// ---------------------------------------------------------------------------------------------

/// A path id of a line: an id, or what an earlier line gives (`"$N.<key>"`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathId {
    Id(Uuid),
    Earlier { line: u16, key: String },
}

impl PathId {
    pub fn parse(v: &Value) -> Option<PathId> {
        let s = v.as_str()?;
        if let Some(rest) = s.strip_prefix('$') {
            let (line, key) = rest.split_once('.')?;
            let line: u16 = line.parse().ok().filter(|n| *n >= 1)?;
            let ok = !key.is_empty() && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
            return ok.then(|| PathId::Earlier {
                line,
                key: key.to_string(),
            });
        }
        s.parse().ok().map(PathId::Id)
    }

    fn segment(&self) -> String {
        match self {
            PathId::Id(id) => id.to_string(),
            PathId::Earlier { line, key } => format!("${line}.{key}"),
        }
    }
}

/// A line's request to its route. Path ids that name an earlier line stay as given
/// (`$N.<key>`), and a milestone named by name is `{milestone_name}`, until they are resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub method: Method,
    pub path: String,
    pub body: Option<Value>,
}

/// Where a milestone named by name stands in a path until the line runs.
pub const BY_NAME: &str = "{milestone_name}";

fn fits<T: DeserializeOwned>(body: &Map<String, Value>) -> Option<()> {
    serde_json::from_value::<T>(Value::Object(body.clone()))
        .ok()
        .map(|_| ())
}

fn take_id(body: &mut Map<String, Value>, key: &str) -> Option<String> {
    PathId::parse(&body.remove(key)?).map(|p| p.segment())
}

/// A line's milestone: its id (or an earlier line's), or its name until the line runs.
fn take_milestone(body: &mut Map<String, Value>) -> Option<String> {
    if body.contains_key("milestone_id") {
        return take_id(body, "milestone_id");
    }
    let name = body.remove("milestone_name")?;
    name.as_str()
        .is_some_and(|n| !n.trim().is_empty())
        .then(|| BY_NAME.to_string())
}

/// The route request of a `tool` line with `args`, its body read as the route reads it; `None`
/// when the route would not take it.
pub fn request_of(tool: &str, args: &Value) -> Option<Request> {
    let mut body = args.as_object()?.clone();
    let b = &mut body;
    let (method, path) = match tool {
        CREATE_PROJECT => (Method::POST, "/api/projects".to_string()),
        SET_MILESTONE_DATES | RENAME_MILESTONE => {
            let (project, milestone) = (take_id(b, "project_id")?, take_milestone(b)?);
            (
                Method::PATCH,
                format!("/api/projects/{project}/milestones/{milestone}"),
            )
        }
        REMOVE_MILESTONE => {
            let (project, milestone) = (take_id(b, "project_id")?, take_milestone(b)?);
            // The page's own consent travels in the query of a delete.
            let consent = match b.remove("accept_access_ends") {
                None | Some(Value::Bool(false)) => "",
                Some(Value::Bool(true)) => "?accept_access_ends=true",
                Some(_) => return None,
            };
            (
                Method::DELETE,
                format!("/api/projects/{project}/milestones/{milestone}{consent}"),
            )
        }
        ASSIGN_PEOPLE => {
            let (project, milestone) = (take_id(b, "project_id")?, take_milestone(b)?);
            (
                Method::PUT,
                format!("/api/projects/{project}/milestones/{milestone}/assignees"),
            )
        }
        ADD_MILESTONE => (
            Method::POST,
            format!("/api/projects/{}/milestones", take_id(b, "project_id")?),
        ),
        APPLY_TEMPLATE => {
            let project = take_id(b, "project_id")?;
            let template: Uuid = b.remove("template_id")?.as_str()?.parse().ok()?;
            (
                Method::POST,
                format!("/api/projects/{project}/templates/{template}/apply"),
            )
        }
        SET_SHARING => (
            Method::PUT,
            format!("/api/projects/{}/sharing", take_id(b, "project_id")?),
        ),
        UPDATE_PROJECT => (
            Method::PATCH,
            format!("/api/projects/{}", take_id(b, "project_id")?),
        ),
        INVITE_CLIENT => (
            Method::POST,
            format!("/api/projects/{}/invitations", take_id(b, "project_id")?),
        ),
        SEND_PLAN => (
            Method::POST,
            format!("/api/projects/{}/plan/send", take_id(b, "project_id")?),
        ),
        ASSIGN_COMMENTS => (
            Method::POST,
            format!(
                "/api/projects/{}/comments/assign",
                take_id(b, "project_id")?
            ),
        ),
        MOVE_DATES => (
            Method::POST,
            format!(
                "/api/projects/{}/schedule/change",
                take_id(b, "project_id")?
            ),
        ),
        SET_MY_STATUS => match (take_id(b, "task_id"), take_id(b, "milestone_id")) {
            (Some(t), None) => (Method::PUT, format!("/api/me/work/tasks/{t}/status")),
            (None, Some(m)) => (Method::PUT, format!("/api/me/work/milestones/{m}/status")),
            _ => return None,
        },
        _ => return None,
    };
    match tool {
        CREATE_PROJECT => fits::<CreateProject>(&body)?,
        SET_MILESTONE_DATES | RENAME_MILESTONE => fits::<UpdateMilestone>(&body)?,
        ADD_MILESTONE => fits::<CreateMilestone>(&body)?,
        ASSIGN_PEOPLE => fits::<AssigneesBody>(&body)?,
        INVITE_CLIENT => fits::<ProjectBody>(&body)?,
        ASSIGN_COMMENTS => fits::<AssignManyBody>(&body)?,
        MOVE_DATES => fits::<ChangeBody>(&body)?,
        SET_MY_STATUS => fits::<WorkStatusBody>(&body)?,
        SET_SHARING => fits::<SharingBody>(&body)?,
        UPDATE_PROJECT => fits::<UpdateProject>(&body)?,
        SEND_PLAN | REMOVE_MILESTONE | APPLY_TEMPLATE if body.is_empty() => {}
        _ => return None,
    }
    let body = match tool {
        SEND_PLAN | REMOVE_MILESTONE => None,
        _ => Some(Value::Object(body)),
    };
    Some(Request { method, path, body })
}

/// The arguments the tool does not offer the model (none: all are its own).
fn unoffered_keys(spec: &ToolSpec, args: &Value) -> Result<(), String> {
    let Some(args) = args.as_object() else {
        return Err("its arguments aren't a list of values".to_string());
    };
    let props = spec
        .params
        .as_ref()
        .and_then(|p| p["properties"].as_object());
    let extra: Vec<&str> = args
        .keys()
        .filter(|k| !props.is_some_and(|props| props.contains_key(*k)))
        .map(String::as_str)
        .collect();
    match extra.as_slice() {
        [] => Ok(()),
        // The key is the model's word: only a plain identifier is repeated back.
        [one] if one.len() <= 40 && one.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') => {
            Err(format!("this step doesn't take \"{one}\""))
        }
        _ => Err("this step was given values it doesn't take".to_string()),
    }
}

// ---------------------------------------------------------------------------------------------
// Words
// ---------------------------------------------------------------------------------------------

/// A day as the portal's `rowDay` writes it: "Tue 15 Dec", with the year when it is not this
/// year's.
pub fn row_day(day: NaiveDate, today: NaiveDate) -> String {
    let text = day.format("%a %-d %b").to_string();
    if day.year() == today.year() {
        text
    } else {
        format!("{text} {}", day.year())
    }
}

fn span_text(start: NaiveDate, end: NaiveDate, today: NaiveDate) -> String {
    if start == end {
        row_day(start, today)
    } else {
        format!("{} – {}", row_day(start, today), row_day(end, today))
    }
}

/// "A", "A and B", "A, B and C".
fn names_text(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn status_text(s: WorkStatus) -> &'static str {
    match s {
        WorkStatus::NotStarted => "not started",
        WorkStatus::InProgress => "in progress",
        WorkStatus::Done => "done",
    }
}

fn kind_text(k: MilestoneKind) -> &'static str {
    match k {
        MilestoneKind::Internal => "internal",
        MilestoneKind::Review => "client review",
        MilestoneKind::Delivery => "final delivery",
    }
}

fn trimmed(s: &str) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// Text from the model as a line shows it and sends it: trimmed, each run of whitespace or
/// control characters (a newline, a tab) one space.
fn tidy(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut gap = false;
    for ch in raw.chars() {
        if ch.is_whitespace() || ch.is_control() {
            gap = true;
            continue;
        }
        if gap && !out.is_empty() {
            out.push(' ');
        }
        gap = false;
        out.push(ch);
    }
    out
}

/// Two names are one when they read the same, any letter case and spacing.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    tidy(a).to_lowercase() == tidy(b).to_lowercase()
}

/// A name from the model, [`tidy`], checked as the route checks it (one line, no hidden
/// characters, at most `max` characters). `Err`: why the line can't be prepared, in plain words
/// about `what` ("the project name").
fn name_arg(raw: &str, what: &str, max: usize) -> Result<String, String> {
    let name = tidy(raw);
    if name.is_empty() {
        return Err(format!("{what} is empty"));
    }
    if domain::text::has_hidden_or_control(&name) {
        return Err(format!("{what} has hidden characters"));
    }
    if name.chars().count() > max {
        return Err(format!("{what} is longer than {max} characters"));
    }
    Ok(name)
}

/// The route's limits on what a new project's line sends (`routes::projects`,
/// `routes::companies`, `routes::milestones`).
const PROJECT_NAME_MAX: usize = 120;
const COMPANY_NAME_MAX: usize = 120;
const MILESTONE_NAME_MAX: usize = 120;
const CODE_MAX: usize = 40;
const JOB_TYPE_MAX: usize = 60;
const ROUND_LIMIT_MAX: i32 = 20;
/// The feedback rounds a project gets when none are given.
const USUAL_ROUNDS: i32 = crate::draft::USUAL.round_limit;

/// "1 feedback round (usual 3)".
fn rounds_text(n: i32) -> String {
    match n {
        0 => format!("no feedback rounds (usual {USUAL_ROUNDS})"),
        1 => format!("1 feedback round (usual {USUAL_ROUNDS})"),
        n => format!("{n} feedback rounds (usual {USUAL_ROUNDS})"),
    }
}

/// The sharing settings in the project menu's words.
fn sharing_text(share_by: &str, qc: bool) -> String {
    let who = if share_by == "lead" {
        "the Lead Artist shares with the client"
    } else {
        "the artist shares with the client"
    };
    let qc = if qc {
        "QC by a colleague required"
    } else {
        "QC by a colleague optional"
    };
    format!("{who}; {qc}")
}

fn rounds_ok(n: i32) -> Result<(), String> {
    if (0..=ROUND_LIMIT_MAX).contains(&n) {
        Ok(())
    } else {
        Err(format!(
            "feedback rounds must be a number from 0 to {ROUND_LIMIT_MAX}"
        ))
    }
}

fn send_mode_text(mode: Option<&str>) -> Result<Option<&'static str>, String> {
    match mode {
        None | Some("any_member") => Ok(None),
        Some("client_lead_only") => Ok(Some("only client leads send feedback")),
        Some(_) => {
            Err("who sends feedback must be anyone at the client or only client leads".to_string())
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Making a card
// ---------------------------------------------------------------------------------------------

/// A project as the card's lines find it.
#[derive(Debug, Clone)]
struct ProjectState {
    name: String,
    plan: PlanStatus,
    /// People invited who have not signed in.
    unaccepted: usize,
    /// `client.invite` on it (sending the plan re-sends invitations only then).
    may_invite: bool,
    /// The card creates it (`$N`).
    new: bool,
    /// The milestones it will have that the database does not know yet: all of a new
    /// project's (its template, or Final delivery), and those the card's lines add.
    planned: Vec<(String, MilestoneKind)>,
    /// Its sharing settings (`share_by`, `qc_required`), once known.
    sharing: Option<(String, bool)>,
}

/// What the card's earlier lines leave behind, for the lines after them.
#[derive(Debug, Clone, Default)]
struct Track {
    /// By id, or `$N` for the project line `N` creates.
    projects: HashMap<String, ProjectState>,
    /// Milestones' planned spans.
    spans: HashMap<Uuid, (NaiveDate, NaiveDate)>,
    /// Milestones' people.
    people: HashMap<Uuid, Vec<Uuid>>,
    /// Tasks' planned spans.
    task_spans: HashMap<Uuid, (NaiveDate, NaiveDate)>,
    /// What each prepared line gives the lines after it (`tools::RESULT_KEYS`): its key, and the
    /// project it is on.
    gives: HashMap<u16, (&'static str, String)>,
    /// The milestone each `add_milestone` line adds: its name.
    added: HashMap<u16, String>,
}

/// One line, prepared.
struct Prepared {
    text: String,
    ctx: Ctx,
    /// The project it acts on (a [`Track`] key).
    project: Option<String>,
}

/// The milestone a line acts on.
enum Target {
    /// One the person sees, as the card's earlier lines leave it.
    Known(Box<db::milestones::MilestoneRow>),
    /// One a line of this card makes (a new project's, or an added one): by name.
    Planned(String),
}

impl Target {
    fn name(&self) -> &str {
        match self {
            Target::Known(m) => &m.name,
            Target::Planned(n) => n,
        }
    }
}

/// Who counts as "not signed in yet" when the plan is sent (`invitations::unaccepted`).
const UNACCEPTED: &str = "select count(*) from app.invitations i \
     join app.users u on u.id = i.user_id and u.status <> 'deactivated' \
     join app.project_members pm on pm.project_id = i.project_id and pm.user_id = i.user_id \
          and pm.status = 'invited' \
     where i.project_id = $1 and i.side = 'client' \
       and i.accepted_at is null and i.revoked_at is null";

struct Builder<'a> {
    p: &'a Principal,
    /// The person's own words in the conversation: a contact not in them was made up.
    said: &'a str,
    today: NaiveDate,
    track: Track,
    /// Why the line being prepared can't be, when there are plain words for it.
    reason: Option<String>,
}

/// A project the person is about to create: `client.invite` on it is theirs if their role holds
/// it for every project.
fn may_invite_on_new(p: &Principal) -> bool {
    p.preview_of.is_none()
        && p.studio_role
            .as_ref()
            .is_some_and(|r| r.caps.contains(Cap::ClientInvite) && r.scope == ProjectScope::All)
}

fn parsed<T: DeserializeOwned>(v: &Value) -> Option<T> {
    serde_json::from_value(v.clone()).ok()
}

/// A date argument: absent, or a day. `Err`: it is there but not a day.
fn date_arg(v: &Value, what: &str) -> Result<Option<NaiveDate>, String> {
    match v {
        Value::Null => Ok(None),
        v => parsed::<NaiveDate>(v)
            .map(Some)
            .ok_or_else(|| format!("{what} isn't a day (YYYY-MM-DD)")),
    }
}

/// A line's request body (its arguments less the path ids), as the route reads it.
fn body_of<T: DeserializeOwned>(args: &Value, path_ids: &[&str]) -> Option<T> {
    let mut body = args.as_object()?.clone();
    for key in path_ids {
        body.remove(*key);
    }
    serde_json::from_value(Value::Object(body)).ok()
}

impl Builder<'_> {
    /// The line can't be prepared, for this reason.
    fn refuse<T>(&mut self, reason: impl Into<String>) -> Result<Option<T>, ApiError> {
        self.reason = Some(reason.into());
        Ok(None)
    }

    /// The project `id` names, as the person sees it; `None` when they cannot.
    async fn project(
        &mut self,
        c: &mut PgConnection,
        id: &PathId,
    ) -> Result<Option<String>, ApiError> {
        let key = match id {
            PathId::Id(u) => u.to_string(),
            PathId::Earlier { line, key } => {
                if key != "project_id" {
                    return Ok(None);
                }
                format!("${line}")
            }
        };
        if self.track.projects.contains_key(&key) {
            return Ok(Some(key));
        }
        let PathId::Id(uuid) = id else {
            return Ok(None);
        };
        let row: Option<(String, String, String, bool)> = sqlx::query_as(
            "select name, plan_status, share_by, qc_required from app.projects where id = $1",
        )
        .bind(uuid)
        .fetch_optional(&mut *c)
        .await?;
        let Some((name, plan, share_by, qc)) = row else {
            return Ok(None);
        };
        let unaccepted: i64 = sqlx::query_scalar(UNACCEPTED)
            .bind(uuid)
            .fetch_one(&mut *c)
            .await?;
        self.track.projects.insert(
            key.clone(),
            ProjectState {
                name,
                plan: PlanStatus::parse(&plan).unwrap_or(PlanStatus::Draft),
                unaccepted: usize::try_from(unaccepted).unwrap_or(0),
                may_invite: can(self.p, Cap::ClientInvite, Some(ProjectId(*uuid))),
                new: false,
                planned: Vec::new(),
                sharing: Some((share_by, qc)),
            },
        );
        Ok(Some(key))
    }

    /// The project of a line's `project_id`, by its [`Track`] key and name. `existing_only`: a
    /// project the card creates is refused (the route needs ids the card cannot know yet).
    async fn project_arg(
        &mut self,
        c: &mut PgConnection,
        args: &Value,
        existing_only: bool,
    ) -> Result<Option<(String, String)>, ApiError> {
        let Some(id) = PathId::parse(&args["project_id"]) else {
            return self.refuse(
                "say which project: its id, or \"$N.project_id\" for one this card creates",
            );
        };
        if existing_only && !matches!(id, PathId::Id(_)) {
            return self.refuse("this step works only on a project that exists already");
        }
        let Some(key) = self.project(c, &id).await? else {
            return self.refuse(match id {
                PathId::Id(_) => "that project isn't one you can see",
                PathId::Earlier { .. } => "the step it names doesn't create a project",
            });
        };
        let name = self.track.projects[&key].name.clone();
        Ok(Some((key, name)))
    }

    /// Milestone `id` of project `key`, with the span earlier lines leave it.
    async fn milestone(
        &self,
        c: &mut PgConnection,
        key: &str,
        id: Uuid,
    ) -> Result<Option<db::milestones::MilestoneRow>, ApiError> {
        let Some(mut row) = db::milestones::get(c, MilestoneId(id)).await? else {
            return Ok(None);
        };
        if row.project_id.as_uuid().to_string() != key {
            return Ok(None);
        }
        if let Some((start, end)) = self.track.spans.get(&id) {
            (row.planned_start, row.planned_end) = (*start, *end);
        }
        Ok(Some(row))
    }

    /// The milestone a line names on project `key` (`milestone_id`, an earlier line's
    /// `"$N.milestone_id"`, or `milestone_name`). A name on a project that exists is resolved
    /// to its id here (it is what the line sends); a name on a project the card creates stays a
    /// name until the line runs.
    async fn milestone_arg(
        &mut self,
        c: &mut PgConnection,
        key: &str,
        project: &str,
        args: &mut Value,
    ) -> Result<Option<Target>, ApiError> {
        let by_id = args.get("milestone_id").filter(|v| !v.is_null()).cloned();
        if by_id.is_some() {
            // An id says it all; a name beside it is not sent.
            if let Some(o) = args.as_object_mut() {
                o.remove("milestone_name");
            }
        }
        match by_id.as_ref().map(PathId::parse) {
            Some(Some(PathId::Id(id))) => {
                if key.starts_with('$') {
                    return self.refuse(format!(
                        "{project} is made by this card: name its milestone by milestone_name"
                    ));
                }
                return match self.milestone(c, key, id).await? {
                    Some(m) => Ok(Some(Target::Known(Box::new(m)))),
                    None => self.refuse(format!(
                        "that milestone isn't on {project}, or you can't see it"
                    )),
                };
            }
            Some(Some(PathId::Earlier { line, key: k })) => {
                let added = self.track.added.get(&line).cloned();
                let on_this = self
                    .track
                    .gives
                    .get(&line)
                    .is_some_and(|(given, p)| *given == "milestone_id" && p == key);
                return match added {
                    Some(name) if k == "milestone_id" && on_this => Ok(Some(Target::Planned(name))),
                    _ => self.refuse(format!("step {line} doesn't add a milestone to {project}")),
                };
            }
            Some(None) => {
                return self
                    .refuse("say which milestone: its id, \"$N.milestone_id\", or its name");
            }
            None => {}
        }
        let Some(raw) = args
            .get("milestone_name")
            .and_then(Value::as_str)
            .and_then(trimmed)
        else {
            return self.refuse("say which milestone: its id or its name");
        };
        let wanted = tidy(&raw);
        let same: Vec<String> = self.track.projects[key]
            .planned
            .iter()
            .filter(|(n, _)| same_name(n, &wanted))
            .map(|(n, _)| n.clone())
            .collect();
        if same.len() > 1 {
            // Two of the plan's milestones share the name: which one is meant is a question.
            return self.refuse(format!(
                "{project} will have {} milestones called {wanted}: say which, or ask the person",
                same.len()
            ));
        }
        let planned = same.into_iter().next();
        if self.track.projects[key].new {
            return match planned {
                Some(name) => {
                    args["milestone_name"] = json!(name);
                    Ok(Some(Target::Planned(name)))
                }
                None => {
                    let will: Vec<String> = self.track.projects[key]
                        .planned
                        .iter()
                        .map(|(n, _)| n.clone())
                        .collect();
                    self.refuse(if will.is_empty() {
                        format!(
                            "{project} will have no milestone called {wanted}: it starts with none"
                        )
                    } else {
                        format!(
                            "{project} will have no milestone called {wanted} (it will have {})",
                            names_text(&will)
                        )
                    })
                }
            };
        }
        let pid: Uuid = key.parse().map_err(|_| ApiError::Internal("card key"))?;
        let rows: Vec<_> = db::milestones::list_studio(c, ProjectId(pid))
            .await?
            .into_iter()
            .filter(|m| same_name(&m.name, &wanted))
            .collect();
        match rows.as_slice() {
            [one] => {
                if let Some(o) = args.as_object_mut() {
                    o.remove("milestone_name");
                    o.insert("milestone_id".into(), json!(one.id.as_uuid()));
                }
                match self.milestone(c, key, one.id.as_uuid()).await? {
                    Some(m) => Ok(Some(Target::Known(Box::new(m)))),
                    None => self.refuse(format!("{project} has no milestone called {wanted}")),
                }
            }
            [] => match planned {
                // Added by an earlier line of this card: found by its name when it runs.
                Some(name) => {
                    args["milestone_name"] = json!(name);
                    Ok(Some(Target::Planned(name)))
                }
                None => self.refuse(format!("{project} has no milestone called {wanted}")),
            },
            _ => self.refuse(format!(
                "{project} has more than one milestone called {wanted}: use its id from project_overview"
            )),
        }
    }

    fn ctx(&self, key: &str) -> Ctx {
        let p = &self.track.projects[key];
        Ctx {
            plan: Some(p.plan),
            unaccepted: p.unaccepted,
            may_invite: p.may_invite,
            ..Ctx::default()
        }
    }

    /// The names of studio people `ids`, in order, a freelancer marked; `None` when any is
    /// unknown to the person.
    async fn people(
        &self,
        c: &mut PgConnection,
        ids: &[Uuid],
    ) -> Result<Option<Vec<String>>, ApiError> {
        let rows: Vec<(Uuid, String, bool)> = sqlx::query_as(
            "select u.id, u.display_name, coalesce(m.is_freelancer, false) from app.users u \
             left join app.studio_memberships m on m.user_id = u.id \
             where u.id = any($1) and u.side = 'studio'",
        )
        .bind(ids)
        .fetch_all(&mut *c)
        .await?;
        Ok(ids
            .iter()
            .map(|id| {
                rows.iter()
                    .find(|(u, ..)| u == id)
                    .map(|(_, n, freelancer)| {
                        if *freelancer {
                            format!("{n} (freelancer)")
                        } else {
                            n.clone()
                        }
                    })
            })
            .collect())
    }

    /// Prepare one line: its words and what its warning needs. `None`: it can't be prepared
    /// (`self.reason` says why). Fills in what the server adds to `args`.
    async fn prepare(
        &mut self,
        c: &mut PgConnection,
        n: u16,
        tool: &str,
        args: &mut Value,
    ) -> Result<Option<Prepared>, ApiError> {
        let today = self.today;
        match tool {
            CREATE_PROJECT => self.prepare_create(c, n, args).await,
            SET_MILESTONE_DATES => {
                let Some((key, project)) = self.project_arg(c, args, false).await? else {
                    return Ok(None);
                };
                let start = match date_arg(&args["planned_start"], "the first day") {
                    Ok(d) => d,
                    Err(why) => return self.refuse(why),
                };
                let end = match date_arg(&args["planned_end"], "the last day") {
                    Ok(d) => d,
                    Err(why) => return self.refuse(why),
                };
                if start.zip(end).is_some_and(|(s, e)| s > e) {
                    return self.refuse("the first day is after the last day");
                }
                let Some(target) = self.milestone_arg(c, &key, &project, args).await? else {
                    return Ok(None);
                };
                let what = match (start, end) {
                    (Some(s), Some(e)) => span_text(s, e, today),
                    (Some(s), None) => format!("start {}", row_day(s, today)),
                    (None, Some(e)) => format!("end {}", row_day(e, today)),
                    (None, None) => return self.refuse("give a first day, a last day, or both"),
                };
                let mut ctx = self.ctx(&key);
                if let Target::Known(m) = &target {
                    let (s, e) = (
                        start.unwrap_or(m.planned_start),
                        end.unwrap_or(m.planned_end),
                    );
                    if s > e {
                        return self.refuse(format!(
                            "{} would end before it starts ({})",
                            m.name,
                            span_text(m.planned_start, m.planned_end, today)
                        ));
                    }
                    args["expected"] =
                        json!({ "planned_start": m.planned_start, "planned_end": m.planned_end });
                    ctx.milestone = Some(Milestone {
                        id: m.id,
                        facts: m.facts(),
                        tasks: vec![],
                    });
                    self.track.spans.insert(m.id.as_uuid(), (s, e));
                }
                Ok(Some(Prepared {
                    text: format!("Set {} ({project}) to {what}", target.name()),
                    ctx,
                    project: Some(key),
                }))
            }
            ADD_MILESTONE => {
                let Some((key, project)) = self.project_arg(c, args, false).await? else {
                    return Ok(None);
                };
                let raw = args["name"].as_str().unwrap_or_default().to_string();
                let name = match name_arg(&raw, "the milestone's name", MILESTONE_NAME_MAX) {
                    Ok(name) => name,
                    Err(why) => return self.refuse(why),
                };
                let Some(kind) = parsed::<MilestoneKind>(&args["kind"]) else {
                    return self.refuse("its kind must be internal, review or delivery");
                };
                let (start, end) = match (
                    date_arg(&args["planned_start"], "its first day"),
                    date_arg(&args["planned_end"], "its last day"),
                ) {
                    (Ok(Some(s)), Ok(Some(e))) => (s, e),
                    (Err(why), _) | (_, Err(why)) => return self.refuse(why),
                    _ => return self.refuse("a new milestone needs its first and last day"),
                };
                if start > end {
                    return self.refuse("the first day is after the last day");
                }
                if kind == MilestoneKind::Delivery && self.has_delivery(c, &key).await? {
                    return self.refuse(format!("{project} already has a final delivery"));
                }
                args["name"] = json!(name);
                if let Some(p) = self.track.projects.get_mut(&key) {
                    p.planned.push((name.clone(), kind));
                }
                self.track.added.insert(n, name.clone());
                self.track.gives.insert(n, ("milestone_id", key.clone()));
                Ok(Some(Prepared {
                    text: format!(
                        "Add the milestone {name} ({}, {}) to {project}",
                        kind_text(kind),
                        span_text(start, end, today)
                    ),
                    ctx: self.ctx(&key),
                    project: Some(key),
                }))
            }
            RENAME_MILESTONE => {
                let Some((key, project)) = self.project_arg(c, args, false).await? else {
                    return Ok(None);
                };
                let new_name = match args.get("new_name").filter(|v| !v.is_null()) {
                    None => None,
                    Some(v) => match name_arg(
                        v.as_str().unwrap_or_default(),
                        "the new name",
                        MILESTONE_NAME_MAX,
                    ) {
                        Ok(name) => Some(name),
                        Err(why) => return self.refuse(why),
                    },
                };
                let kind = match args.get("kind").filter(|v| !v.is_null()) {
                    None => None,
                    Some(v) => match parsed::<MilestoneKind>(v) {
                        Some(k) => Some(k),
                        None => {
                            return self.refuse("its kind must be internal, review or delivery");
                        }
                    },
                };
                if new_name.is_none() && kind.is_none() {
                    return self.refuse("give a new name, a new kind, or both");
                }
                let Some(target) = self.milestone_arg(c, &key, &project, args).await? else {
                    return Ok(None);
                };
                if let (Target::Known(m), Some(MilestoneKind::Internal)) = (&target, kind)
                    && m.agreed_date.is_some()
                {
                    return self.refuse(format!(
                        "the client agreed {}'s date, so it stays one they see",
                        m.name
                    ));
                }
                // The route's own body: `name` and `kind`.
                if let Some(o) = args.as_object_mut() {
                    o.remove("new_name");
                    match &new_name {
                        Some(name) => {
                            o.insert("name".into(), json!(name));
                        }
                        None => {
                            o.remove("name");
                        }
                    }
                }
                let old = target.name().to_string();
                if let Some(p) = self.track.projects.get_mut(&key)
                    && let Some(row) = p.planned.iter_mut().find(|(nm, _)| same_name(nm, &old))
                {
                    if let Some(name) = &new_name {
                        row.0 = name.clone();
                    }
                    if let Some(k) = kind {
                        row.1 = k;
                    }
                }
                let text = match (&new_name, kind) {
                    (Some(name), None) => format!("Rename {old} ({project}) to {name}"),
                    (None, Some(k)) => format!("Make {old} ({project}) {}", kind_article(k)),
                    (Some(name), Some(k)) => {
                        format!("Rename {old} ({project}) to {name}, {}", kind_article(k))
                    }
                    (None, None) => unreachable!("refused above"),
                };
                Ok(Some(Prepared {
                    text,
                    ctx: self.ctx(&key),
                    project: Some(key),
                }))
            }
            REMOVE_MILESTONE => {
                let Some((key, project)) = self.project_arg(c, args, false).await? else {
                    return Ok(None);
                };
                let Some(target) = self.milestone_arg(c, &key, &project, args).await? else {
                    return Ok(None);
                };
                if let Target::Known(m) = &target
                    && m.agreed_date.is_some()
                {
                    return self.refuse(format!(
                        "the client agreed {}'s date: removing it needs their agreement (a date change request on the project page)",
                        m.name
                    ));
                }
                let name = target.name().to_string();
                if let Some(p) = self.track.projects.get_mut(&key) {
                    p.planned.retain(|(nm, _)| !same_name(nm, &name));
                }
                Ok(Some(Prepared {
                    text: format!("Remove {name} from {project}'s plan"),
                    ctx: self.ctx(&key),
                    project: Some(key),
                }))
            }
            APPLY_TEMPLATE => {
                let Some((key, project)) = self.project_arg(c, args, false).await? else {
                    return Ok(None);
                };
                let Some(tid) = parsed::<Uuid>(&args["template_id"]) else {
                    return self.refuse("say which template: its id from list_templates");
                };
                let Some(template) = db::templates::get(c, TemplateId(tid)).await? else {
                    return self.refuse("there's no template with that id (see list_templates)");
                };
                let state = &self.track.projects[&key];
                let existing = if state.new {
                    0
                } else {
                    let pid: Uuid = key.parse().map_err(|_| ApiError::Internal("card key"))?;
                    db::milestones::list_studio(c, ProjectId(pid)).await?.len()
                };
                if existing + state.planned.len() > 0 {
                    return self.refuse(format!(
                        "{project} already has milestones: a template starts only an empty plan"
                    ));
                }
                let names: Vec<String> = template.items.iter().map(|i| i.name.clone()).collect();
                if let Some(p) = self.track.projects.get_mut(&key) {
                    p.planned
                        .extend(template.items.iter().map(|i| (i.name.clone(), i.kind)));
                }
                Ok(Some(Prepared {
                    text: format!(
                        "Start {project}'s plan from the template {}: {} (dates still to set)",
                        template.name,
                        names_text(&names)
                    ),
                    ctx: self.ctx(&key),
                    project: Some(key),
                }))
            }
            ASSIGN_PEOPLE => {
                let Some((key, project)) = self.project_arg(c, args, false).await? else {
                    return Ok(None);
                };
                let Some(ids) = parsed::<Vec<Uuid>>(&args["user_ids"]) else {
                    return self.refuse("the people must be ids from assignable_people");
                };
                let Some(target) = self.milestone_arg(c, &key, &project, args).await? else {
                    return Ok(None);
                };
                let mut distinct: Vec<Uuid> = Vec::new();
                for id in ids {
                    if !distinct.contains(&id) {
                        distinct.push(id);
                    }
                }
                let Some(names) = self.people(c, &distinct).await? else {
                    return self.refuse(
                        "one of those people isn't someone you can put on work (see assignable_people)",
                    );
                };
                if let Target::Known(m) = &target {
                    self.track.people.insert(m.id.as_uuid(), distinct);
                }
                let text = if names.is_empty() {
                    format!("Take everyone off {} ({project})", target.name())
                } else {
                    format!(
                        "Put {} on {} ({project})",
                        names_text(&names),
                        target.name()
                    )
                };
                Ok(Some(Prepared {
                    ctx: self.ctx(&key),
                    text,
                    project: Some(key),
                }))
            }
            INVITE_CLIENT => {
                if args.get("role_id").is_none() {
                    let Some(role) = db::invitations::client_lead_role(c).await? else {
                        return self.refuse("the studio has no Client lead role");
                    };
                    args["role_id"] = json!(role);
                }
                let Some((key, project)) = self.project_arg(c, args, false).await? else {
                    return Ok(None);
                };
                let Some(body) = body_of::<ProjectBody>(args, &["project_id"]) else {
                    return self.refuse(UNREADABLE);
                };
                let contact = match (body.email.as_deref(), body.phone.as_deref()) {
                    (Some(e), None) => trimmed(e),
                    (None, Some(ph)) => trimmed(ph),
                    _ => None,
                };
                let Some(contact) = contact else {
                    return self.refuse(
                        "an invitation needs the email address or the phone number the person gave, one of them",
                    );
                };
                if !crate::draft::resolve::typed(&contact, self.said) {
                    return self.refuse(NOT_TYPED);
                }
                let name = match name_arg(
                    &body.display_name,
                    "the person's name",
                    domain::text::DISPLAY_NAME_MAX_CHARS,
                ) {
                    Ok(name) => name,
                    Err(why) => return self.refuse(why),
                };
                let Some(name) = domain::text::clean_display_name(&name) else {
                    return self.refuse("the person's name isn't a name");
                };
                args["display_name"] = json!(name);
                let role: Option<String> = sqlx::query_scalar(
                    "select name from app.roles where id = $1 and side = 'client'",
                )
                .bind(body.role_id.as_uuid())
                .fetch_optional(&mut *c)
                .await?;
                let Some(role) = role else {
                    return self.refuse("that client role doesn't exist (see client_roles)");
                };
                let ctx = self.ctx(&key);
                if let Some(p) = self.track.projects.get_mut(&key) {
                    p.unaccepted += 1;
                }
                Ok(Some(Prepared {
                    text: format!("Invite {name} ({contact}) to {project} as {role}"),
                    ctx,
                    project: Some(key),
                }))
            }
            SEND_PLAN => {
                let Some((key, project)) = self.project_arg(c, args, false).await? else {
                    return Ok(None);
                };
                let ctx = self.ctx(&key);
                if let Some(p) = self.track.projects.get_mut(&key) {
                    p.plan = PlanStatus::Sent;
                }
                Ok(Some(Prepared {
                    text: format!("Send {project}'s plan to the client"),
                    ctx,
                    project: Some(key),
                }))
            }
            SET_SHARING => {
                let Some((key, project)) = self.project_arg(c, args, false).await? else {
                    return Ok(None);
                };
                let share_by = match args.get("share_by").filter(|v| !v.is_null()) {
                    None => None,
                    Some(v) => match v.as_str() {
                        Some(s @ ("artist" | "lead")) => Some(s.to_string()),
                        _ => {
                            return self.refuse("who shares must be the artist or the Lead Artist");
                        }
                    },
                };
                let qc = match args.get("qc_required").filter(|v| !v.is_null()) {
                    None => None,
                    Some(Value::Bool(b)) => Some(*b),
                    Some(_) => return self.refuse("QC must be required or not"),
                };
                if share_by.is_none() && qc.is_none() {
                    return self
                        .refuse("say who shares with the client, whether QC comes first, or both");
                }
                // What is left out stays as it is: the route takes both, so both are sent.
                let (was_by, was_qc) = self.track.projects[&key]
                    .sharing
                    .clone()
                    .unwrap_or_else(|| ("artist".to_string(), false));
                let (by, qc) = (share_by.unwrap_or(was_by), qc.unwrap_or(was_qc));
                args["share_by"] = json!(by);
                args["qc_required"] = json!(qc);
                if let Some(p) = self.track.projects.get_mut(&key) {
                    p.sharing = Some((by.clone(), qc));
                }
                Ok(Some(Prepared {
                    text: format!("Set sharing on {project}: {}", sharing_text(&by, qc)),
                    ctx: self.ctx(&key),
                    project: Some(key),
                }))
            }
            UPDATE_PROJECT => self.prepare_update(c, args).await,
            ASSIGN_COMMENTS => {
                let Some((key, project)) = self.project_arg(c, args, true).await? else {
                    return Ok(None);
                };
                let Some(body) = body_of::<AssignManyBody>(args, &["project_id"]) else {
                    return self.refuse(UNREADABLE);
                };
                let mut comments = body.comment_ids.clone();
                comments.sort_unstable();
                comments.dedup();
                let Some(names) = self.people(c, &[body.user_id]).await? else {
                    return self.refuse("that person isn't someone you can give work to");
                };
                let count = match comments.len() {
                    0 => return self.refuse("say which comments: their ids from project_comments"),
                    1 => "1 client comment".to_string(),
                    n => format!("{n} client comments"),
                };
                // Leaving out disputed comments is the usual; including them is said.
                let mut text = format!("Give {count} on {project} to {}", names[0]);
                if !body.skip_disputed {
                    text.push_str(", including ones the client team disagrees on");
                }
                Ok(Some(Prepared {
                    text,
                    ctx: self.ctx(&key),
                    project: Some(key),
                }))
            }
            MOVE_DATES => self.prepare_move(c, args).await,
            SET_MY_STATUS => {
                let Some(body) = body_of::<WorkStatusBody>(args, &["task_id", "milestone_id"])
                else {
                    return self.refuse("the status must be not started, in progress or done");
                };
                let item = match (
                    parsed::<Uuid>(&args["task_id"]),
                    parsed::<Uuid>(&args["milestone_id"]),
                ) {
                    (Some(t), None) => ItemRef::Task(TaskId(t)),
                    (None, Some(m)) => ItemRef::Milestone(MilestoneId(m)),
                    _ => return self.refuse("say which of your tasks or milestones, one of them"),
                };
                // Only the person's own work: the route's identical 404 otherwise.
                let Some(project) = db::my_work::is_assignee(c, item, self.p.user_id).await? else {
                    return self.refuse("that isn't one of your tasks or milestones");
                };
                let name: Option<String> = match item {
                    ItemRef::Task(t) => db::tasks::get(c, t).await?.map(|t| t.name),
                    ItemRef::Milestone(m) => db::milestones::get(c, m).await?.map(|m| m.name),
                };
                let project_name: Option<String> =
                    sqlx::query_scalar("select name from app.projects where id = $1")
                        .bind(project.as_uuid())
                        .fetch_optional(&mut *c)
                        .await?;
                let (Some(name), Some(project_name)) = (name, project_name) else {
                    return self.refuse("that isn't one of your tasks or milestones");
                };
                Ok(Some(Prepared {
                    text: format!(
                        "Mark {name} ({project_name}) as {}",
                        status_text(body.status)
                    ),
                    ctx: Ctx::default(),
                    project: None,
                }))
            }
            _ => self.refuse("this isn't something the helper can do"),
        }
    }

    /// Whether project `key` has (or will have, by this card) a final delivery.
    async fn has_delivery(&self, c: &mut PgConnection, key: &str) -> Result<bool, ApiError> {
        let state = &self.track.projects[key];
        if state
            .planned
            .iter()
            .any(|(_, k)| *k == MilestoneKind::Delivery)
        {
            return Ok(true);
        }
        if state.new {
            return Ok(false);
        }
        let pid: Uuid = key.parse().map_err(|_| ApiError::Internal("card key"))?;
        Ok(db::milestones::list_studio(c, ProjectId(pid))
            .await?
            .iter()
            .any(|m| m.kind == MilestoneKind::Delivery))
    }

    /// `create_project`: the company as one record, the template assumed as the form assumes it.
    async fn prepare_create(
        &mut self,
        c: &mut PgConnection,
        n: u16,
        args: &mut Value,
    ) -> Result<Option<Prepared>, ApiError> {
        // `empty_plan` is the helper's own word: the route reads "no template" as no id.
        let empty_plan = match args.as_object_mut().and_then(|o| o.remove("empty_plan")) {
            None | Some(Value::Null) | Some(Value::Bool(false)) => false,
            Some(Value::Bool(true)) => true,
            Some(_) => return self.refuse("empty_plan must be true or false"),
        };
        let Some(body) = parsed::<CreateProject>(args) else {
            return self.refuse(UNREADABLE);
        };
        // Every term the line sends is in its words: the usual ones are left unsaid.
        let name = match name_arg(&body.name, "the project name", PROJECT_NAME_MAX) {
            Ok(name) => name,
            Err(why) => return self.refuse(why),
        };
        args["name"] = json!(name);
        let company = match (&body.company_id, &body.company_name) {
            (Some(id), _) => match db::companies::get(c, *id).await? {
                Some((known, _)) => known,
                None => {
                    return self.refuse("that company isn't one you can see (see find_company)");
                }
            },
            (None, Some(raw)) => {
                let wanted = match name_arg(raw, "the client company's name", COMPANY_NAME_MAX) {
                    Ok(name) => name,
                    Err(why) => return self.refuse(why),
                };
                // One company record: a client or a prospect the person sees by that name is
                // that company, sent by its id.
                match crate::draft::company_named(c, &wanted).await? {
                    crate::draft::Named::One(known) => *known,
                    crate::draft::Named::Several(all) => {
                        // Making a prospect a client cannot be undone: never a guess.
                        return self.refuse(format!(
                            "{} companies are called {wanted}: find them with find_company and \
                             give the one meant by its id, or ask the person which",
                            all.len()
                        ));
                    }
                    crate::draft::Named::None => {
                        args["company_name"] = json!(wanted);
                        return self
                            .create_rest(c, n, args, &body, name, None, empty_plan)
                            .await;
                    }
                }
            }
            (None, None) => {
                return self
                    .refuse("a new project needs its client company: ask which company it is for");
            }
        };
        if let Some(o) = args.as_object_mut() {
            o.remove("company_name");
            o.insert("company_id".into(), json!(company.id));
        }
        self.create_rest(c, n, args, &body, name, Some(company), empty_plan)
            .await
    }

    /// The rest of `create_project`, once its company is known (`None`: a new one by the name in
    /// `args`).
    #[allow(clippy::too_many_arguments)]
    async fn create_rest(
        &mut self,
        c: &mut PgConnection,
        n: u16,
        args: &mut Value,
        body: &CreateProject,
        name: String,
        company: Option<db::companies::Company>,
        empty_plan: bool,
    ) -> Result<Option<Prepared>, ApiError> {
        let today = self.today;
        let company_text = match &company {
            Some(co) if co.is_client() => co.name.clone(),
            Some(co) => format!("{} (a prospect in sales: it becomes a client)", co.name),
            None => format!(
                "a new client company: {}",
                args["company_name"].as_str().unwrap_or_default()
            ),
        };
        let mut text = format!("Create the project {name} for {company_text}");
        let mut assumed: Vec<String> = Vec::new();
        if let Some(raw) = &body.code {
            let code = raw.trim();
            let fits = !code.is_empty()
                && code.chars().count() <= CODE_MAX
                && code
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
            if !fits {
                return self.refuse(format!(
                    "a project code has only letters, digits, dashes, underscores and \
                     dots, up to {CODE_MAX}"
                ));
            }
            args["code"] = json!(code);
            text.push_str(&format!(", code {code}"));
        }
        if let Some(raw) = &body.job_type {
            let job = tidy(raw);
            if !job.is_empty() {
                let job = match name_arg(&job, "the job type", JOB_TYPE_MAX) {
                    Ok(job) => job,
                    Err(why) => return self.refuse(why),
                };
                text.push_str(&format!(", job type {job}"));
            }
            args["job_type"] = json!(job);
        }
        if let Some(day) = body.delivery_date {
            text.push_str(&format!(", delivering {}", row_day(day, today)));
        }
        // The plan's template: the one named; none when asked for an empty plan; else the
        // studio's usual one, as the New project form picks it (said as assumed).
        let template = match (body.template_id, empty_plan) {
            (Some(_), true) => {
                return self.refuse("give a template or ask for an empty plan, not both");
            }
            (Some(t), false) => match db::templates::get(c, TemplateId(t)).await? {
                Some(t) => {
                    text.push_str(&format!(", from the template {}", t.name));
                    Some(t)
                }
                None => {
                    return self.refuse("there's no template with that id (see list_templates)");
                }
            },
            (None, true) => {
                text.push_str(", with no template");
                None
            }
            (None, false) => {
                let all = db::templates::list(c).await?;
                match crate::draft::usual_of(&all) {
                    Some(t) => {
                        let why = if t.last_used_at.is_some() {
                            "the last one used"
                        } else {
                            "the studio's first"
                        };
                        assumed.push(format!("the template {} ({why})", t.name));
                        args["template_id"] = json!(t.id.as_uuid());
                        let id = t.id;
                        db::templates::get(c, id).await?
                    }
                    None => None,
                }
            }
        };
        match body.round_limit {
            Some(n) => {
                if let Err(why) = rounds_ok(n) {
                    return self.refuse(why);
                }
                if n != USUAL_ROUNDS {
                    text.push_str(&format!(", {}", rounds_text(n)));
                }
            }
            None => assumed.push(format!("{USUAL_ROUNDS} feedback rounds")),
        }
        match send_mode_text(body.feedback_send_mode.as_deref()) {
            Ok(Some(words)) => text.push_str(&format!(", {words}")),
            Ok(None) => {}
            Err(why) => return self.refuse(why),
        }
        if let Some(person) = &body.client_person {
            let who = match name_arg(
                &person.name,
                "the client person's name",
                domain::text::DISPLAY_NAME_MAX_CHARS,
            ) {
                Ok(who) => who,
                Err(why) => return self.refuse(why),
            };
            let Some(who) = domain::text::clean_display_name(&who) else {
                return self.refuse("the client person's name isn't a name");
            };
            let Some(contact) = trimmed(&person.contact) else {
                return self.refuse(
                    "the client person needs the email address or phone number the person gave",
                );
            };
            if domain::text::has_hidden_or_control(&contact) {
                return self.refuse("the client person's contact has hidden characters");
            }
            if !crate::draft::resolve::typed(&contact, self.said) {
                return self.refuse(NOT_TYPED);
            }
            args["client_person"]["name"] = json!(who);
            args["client_person"]["contact"] = json!(contact);
            text.push_str(&format!(
                ", with {who} ({contact}) as the first client person"
            ));
            if let Some(role) = person.role_id {
                let role: Option<String> = sqlx::query_scalar(
                    "select name from app.roles where id = $1 and side = 'client'",
                )
                .bind(role)
                .fetch_optional(&mut *c)
                .await?;
                let Some(role) = role else {
                    return self.refuse("that client role doesn't exist (see client_roles)");
                };
                text.push_str(&format!(", role {role}"));
            }
        }
        // UX 10.6: an artist who makes a project is put on every milestone of it.
        if self
            .p
            .studio_role
            .as_ref()
            .is_some_and(|r| r.scope == ProjectScope::Assigned)
        {
            text.push_str(", with you on every milestone");
        }
        if !assumed.is_empty() {
            text.push_str(&format!(". Assumed: {}", names_text(&assumed)));
        }
        // The plan as the draft builds it (`draft::plan_of`): the template's rows, and a Final
        // delivery when none of them is the delivery. Without a template the route makes that
        // Final delivery itself; a template's plan gets it from a line the server adds at the
        // end of the card (`prepare`), so until then it is not one the lines can name.
        let planned: Vec<(String, MilestoneKind)> = crate::draft::plan_of(
            template
                .iter()
                .flat_map(|t| t.items.iter().map(|i| (i.name.clone(), i.kind))),
            body.delivery_date,
        )
        .into_iter()
        .filter(|(_, _, added)| template.is_none() || !added)
        .map(|(n, k, _)| (n, k))
        .collect();
        self.track.projects.insert(
            format!("${n}"),
            ProjectState {
                name,
                plan: PlanStatus::Draft,
                unaccepted: usize::from(body.client_person.is_some()),
                may_invite: may_invite_on_new(self.p),
                new: true,
                planned,
                sharing: Some(("artist".to_string(), false)),
            },
        );
        self.track.gives.insert(n, ("project_id", format!("${n}")));
        Ok(Some(Prepared {
            text,
            ctx: Ctx::default(),
            project: None,
        }))
    }

    /// `update_project`: name, job type, feedback rounds, who sends feedback.
    async fn prepare_update(
        &mut self,
        c: &mut PgConnection,
        args: &mut Value,
    ) -> Result<Option<Prepared>, ApiError> {
        let Some((key, project)) = self.project_arg(c, args, false).await? else {
            return Ok(None);
        };
        let Some(body) = body_of::<UpdateProject>(args, &["project_id"]) else {
            return self.refuse(UNREADABLE);
        };
        let mut parts: Vec<String> = Vec::new();
        let mut renamed = None;
        if let Some(raw) = &body.name {
            let name = match name_arg(raw, "the project name", PROJECT_NAME_MAX) {
                Ok(name) => name,
                Err(why) => return self.refuse(why),
            };
            args["name"] = json!(name);
            parts.push(format!("rename it {name}"));
            renamed = Some(name);
        }
        if let Some(raw) = &body.job_type {
            let job = tidy(raw);
            if job.is_empty() {
                parts.push("clear its job type".to_string());
            } else {
                let job = match name_arg(&job, "the job type", JOB_TYPE_MAX) {
                    Ok(job) => job,
                    Err(why) => return self.refuse(why),
                };
                parts.push(format!("job type {job}"));
            }
            args["job_type"] = json!(job);
        }
        if let Some(n) = body.round_limit {
            if let Err(why) = rounds_ok(n) {
                return self.refuse(why);
            }
            parts.push(rounds_text(n));
        }
        match body.feedback_send_mode.as_deref() {
            None => {}
            Some("any_member") => parts.push("anyone at the client sends feedback".to_string()),
            mode => match send_mode_text(mode) {
                Ok(Some(words)) => parts.push(words.to_string()),
                Ok(None) => {}
                Err(why) => return self.refuse(why),
            },
        }
        if parts.is_empty() {
            return self.refuse(
                "say what to change: its name, job type, feedback rounds or who sends feedback",
            );
        }
        if let Some(name) = renamed
            && let Some(p) = self.track.projects.get_mut(&key)
        {
            p.name = name;
        }
        Ok(Some(Prepared {
            text: format!("Change {project}: {}", names_text(&parts)),
            ctx: self.ctx(&key),
            project: Some(key),
        }))
    }

    /// `move_dates`: a milestone or a task to new dates, as a schedule drag.
    async fn prepare_move(
        &mut self,
        c: &mut PgConnection,
        args: &mut Value,
    ) -> Result<Option<Prepared>, ApiError> {
        let today = self.today;
        let Some((key, project)) = self.project_arg(c, args, true).await? else {
            return Ok(None);
        };
        let (Some(item), Some(dates)) = (
            parsed::<ChangeItem>(&args["item"]),
            parsed::<ChangeDates>(&args["dates"]),
        ) else {
            return self.refuse(
                "say what moves (a milestone or a task, by id) and its new first and last day",
            );
        };
        let Some(to) = Span::new(dates.start, dates.end) else {
            return self.refuse("the first day is after the last day");
        };
        let when = span_text(to.start, to.end, today);
        let mut ctx = self.ctx(&key);
        let text = match item.kind {
            ScheduleItemKind::Milestone => {
                let Some(m) = self.milestone(c, &key, item.id).await? else {
                    return self.refuse(format!(
                        "that milestone isn't on {project}, or you can't see it"
                    ));
                };
                let people =
                    match self.track.people.get(&item.id) {
                        Some(p) => p.clone(),
                        None => sqlx::query_scalar(
                            "select user_id from app.milestone_assignees where milestone_id = $1",
                        )
                        .bind(item.id)
                        .fetch_all(&mut *c)
                        .await?,
                    };
                let tasks = db::tasks::list(c, m.id)
                    .await?
                    .into_iter()
                    .map(|t| match self.track.task_spans.get(&t.id.as_uuid()) {
                        Some((s, e)) => Span { start: *s, end: *e },
                        None => Span {
                            start: t.planned_start,
                            end: t.planned_end,
                        },
                    })
                    .collect();
                args["expected"] = json!({
                    "start": m.planned_start, "end": m.planned_end, "assignees": people
                });
                ctx.milestone = Some(Milestone {
                    id: m.id,
                    facts: m.facts(),
                    tasks,
                });
                self.track.spans.insert(item.id, (to.start, to.end));
                format!("Move {} ({project}) to {when}", m.name)
            }
            ScheduleItemKind::Task => {
                let Some(t) = db::tasks::get(c, TaskId(item.id)).await? else {
                    return self
                        .refuse(format!("that task isn't on {project}, or you can't see it"));
                };
                let Some(m) = self.milestone(c, &key, t.milestone_id.as_uuid()).await? else {
                    return self
                        .refuse(format!("that task isn't on {project}, or you can't see it"));
                };
                let (start, end) = self
                    .track
                    .task_spans
                    .get(&item.id)
                    .copied()
                    .unwrap_or((t.planned_start, t.planned_end));
                let assignees: Vec<Uuid> = t
                    .assignee_user_id
                    .map(|u| u.as_uuid())
                    .into_iter()
                    .collect();
                args["expected"] = json!({ "start": start, "end": end, "assignees": assignees });
                ctx.milestone = Some(Milestone {
                    id: m.id,
                    facts: m.facts(),
                    tasks: vec![],
                });
                ctx.task_status = Some(t.status);
                self.track.task_spans.insert(item.id, (to.start, to.end));
                // A task outside its milestone grows it.
                self.track.spans.insert(
                    m.id.as_uuid(),
                    (m.planned_start.min(to.start), m.planned_end.max(to.end)),
                );
                format!("Move the task {} ({}, {project}) to {when}", t.name, m.name)
            }
        };
        Ok(Some(Prepared {
            text,
            ctx,
            project: Some(key),
        }))
    }

    /// One call as a line of the card, `n` from 1.
    async fn line(
        &mut self,
        c: &mut PgConnection,
        offered: &[ToolSpec],
        n: u16,
        tool: String,
        args: Value,
    ) -> Result<CardLine, ApiError> {
        self.reason = None;
        let unprepared = |tool: String, args: Value, why: String| CardLine {
            n,
            text: label(&tool).to_string(),
            tool,
            args,
            warning: Some(format!("{NOT_PREPARED}: {why}")),
            prepared: false,
        };
        let offered_change = offered
            .iter()
            .find(|t| t.name == tool && t.kind == ToolKind::Change);
        let Some(spec) = offered_change else {
            let why = if offered.iter().any(|t| t.name == tool) {
                "that only reads, it changes nothing".to_string()
            } else {
                "it isn't something the helper can do for you".to_string()
            };
            return Ok(unprepared(tool, args, why));
        };
        if let Err(why) = unoffered_keys(spec, &args) {
            return Ok(unprepared(tool, args, why));
        }
        if let Err(why) = references_fit(&args, n, &self.track) {
            return Ok(unprepared(tool, args, why));
        }
        // A line that turns out unprepared leaves nothing behind for the lines after it.
        let before = self.track.clone();
        let mut filled = args.clone();
        let ready = self.prepare(c, n, &tool, &mut filled).await?;
        // The route must take the body as the card will send it.
        let readable = request_of(&tool, &filled).is_some();
        let Some(ready) = ready.filter(|_| readable) else {
            self.track = before;
            let why = self.reason.take().unwrap_or_else(|| UNREADABLE.to_string());
            return Ok(unprepared(tool, args, why));
        };
        let mut line = CardLine {
            n,
            tool,
            args: filled,
            text: ready.text,
            warning: None,
            prepared: true,
        };
        line.warning = warnings::for_line(&line, &ready.ctx);
        if warnings::takes_plan_back(&line, &ready.ctx)
            && let Some(key) = &ready.project
            && let Some(p) = self.track.projects.get_mut(key)
        {
            p.plan = PlanStatus::Draft;
        }
        Ok(line)
    }
}

/// "a client review milestone", "an internal milestone".
fn kind_article(k: MilestoneKind) -> String {
    match k {
        MilestoneKind::Internal => "an internal milestone".to_string(),
        k => format!("a {} milestone", kind_text(k)),
    }
}

/// The arguments that are path ids, the only place a line may name an earlier one.
pub const PATH_IDS: [&str; 3] = ["project_id", "milestone_id", "task_id"];

/// Every `$N.<key>` in a line's path ids names an earlier, prepared line that gives `key`.
/// `Err`: why not, in plain words.
fn references_fit(args: &Value, n: u16, track: &Track) -> Result<(), String> {
    let Some(args) = args.as_object() else {
        return Err("its arguments aren't a list of values".to_string());
    };
    for k in PATH_IDS {
        let Some(v) = args.get(k) else { continue };
        match PathId::parse(v) {
            Some(PathId::Earlier { line, key }) => {
                if line >= n {
                    return Err(format!(
                        "it names step {line}, which doesn't come before it"
                    ));
                }
                if !RESULT_KEYS.iter().any(|(_, k)| *k == key) {
                    return Err(format!("step {line} gives no {key}"));
                }
                match track.gives.get(&line) {
                    Some((given, _)) if *given == key => {}
                    Some(_) => return Err(format!("step {line} gives no {key}")),
                    None => {
                        return Err(format!("it needs step {line}, which couldn't be prepared"));
                    }
                }
            }
            // A malformed reference is not one the card resolves.
            _ if v.as_str().is_some_and(|s| s.starts_with('$')) => {
                return Err(format!(
                    "\"$N.{k}\" must name an earlier step by its number"
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

/// When a card made at `now` stops being confirmable.
pub fn expires_at(now: DateTime<Utc>) -> DateTime<Utc> {
    now + Duration::minutes(LIFETIME_MINUTES)
}

/// The lines of one turn's change `calls` (in call order) for `p`, prepared but not stored.
/// `offered` is the person's catalogue; `said` their own words in the conversation (an email or
/// number not in them is refused). At most [`MAX_LINES`].
pub async fn prepare(
    state: &AppState,
    p: &Principal,
    offered: &[ToolSpec],
    said: &str,
    calls: Vec<(String, Value)>,
) -> Result<Vec<CardLine>, ApiError> {
    let now = state.clock.now();
    let today = today_ist(now);
    with_user_read_only(&state.db, p.user_id, async |c| {
        let mut b = Builder {
            p,
            said,
            today,
            track: Track::default(),
            reason: None,
        };
        let mut lines = Vec::new();
        for (i, (tool, args)) in calls.into_iter().take(MAX_LINES).enumerate() {
            let n = u16::try_from(i + 1).unwrap_or(u16::MAX);
            lines.push(b.line(c, offered, n, tool, args).await?);
        }
        // A new project's plan always ends in its delivery, as a draft's does: a template with
        // no delivery milestone gets a Final delivery on the delivery date, by a line the server
        // adds at the end of the card (after the model's own, so their step numbers stay).
        let may_add = offered
            .iter()
            .any(|t| t.name == ADD_MILESTONE && t.kind == ToolKind::Change);
        let creates: Vec<(u16, Value)> = lines
            .iter()
            .filter(|l| l.prepared && l.tool == CREATE_PROJECT)
            .filter(|l| l.args.get("template_id").is_some_and(Value::is_string))
            .filter_map(|l| Some((l.n, l.args.get("delivery_date")?.clone())))
            .collect();
        for (n, day) in creates {
            if !may_add || lines.len() >= MAX_LINES || b.has_delivery(c, &format!("${n}")).await? {
                continue;
            }
            let next = u16::try_from(lines.len() + 1).unwrap_or(u16::MAX);
            let args = json!({
                "project_id": format!("${n}.project_id"),
                "name": crate::draft::FINAL_DELIVERY,
                "kind": "delivery",
                "planned_start": day,
                "planned_end": day,
            });
            lines.push(
                b.line(c, offered, next, ADD_MILESTONE.to_string(), args)
                    .await?,
            );
        }
        Ok::<_, ApiError>(lines)
    })
    .await
}

/// Why a prepared line was not, in its own words (`None`: it was prepared).
pub fn not_prepared_reason(line: &CardLine) -> Option<String> {
    if line.prepared {
        return None;
    }
    let warning = line.warning.as_deref().unwrap_or(NOT_PREPARED);
    Some(
        warning
            .strip_prefix(NOT_PREPARED)
            .map(|r| r.trim_start_matches(':').trim())
            .filter(|r| !r.is_empty())
            .unwrap_or(UNREADABLE)
            .to_string(),
    )
}

/// Store `lines` as the person's one open card.
pub async fn store(
    state: &AppState,
    p: &Principal,
    lines: &[CardLine],
) -> Result<db::assistant::Card, ApiError> {
    let now = state.clock.now();
    let lines = serde_json::to_value(lines).map_err(|_| ApiError::Internal("card lines"))?;
    let card = db::assistant::Card {
        id: Uuid::now_v7(),
        lines,
        state: "open".to_string(),
        created_at: now,
        expires_at: expires_at(now),
        outcomes: None,
    };
    with_user(&state.db, p.user_id, async |c| {
        db::assistant::cancel_open_cards(c).await?;
        db::assistant::insert_card(
            c,
            p.studio_id,
            p.user_id,
            card.id,
            &card.lines,
            card.created_at,
            card.expires_at,
        )
        .await
    })
    .await?;
    Ok(card)
}

/// Make and store the card of one turn's change `calls` (in call order) for `p`. `offered` is the
/// person's catalogue.
pub async fn make(
    state: &AppState,
    p: &Principal,
    offered: &[ToolSpec],
    said: &str,
    calls: Vec<(String, Value)>,
) -> Result<db::assistant::Card, ApiError> {
    let lines = prepare(state, p, offered, said, calls).await?;
    store(state, p, &lines).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn days_read_as_the_portal_writes_them() {
        let today = d(2026, 12, 8);
        assert_eq!(row_day(d(2026, 12, 15), today), "Tue 15 Dec");
        assert_eq!(row_day(d(2027, 1, 5), today), "Tue 5 Jan 2027");
        assert_eq!(
            span_text(d(2026, 12, 1), d(2026, 12, 1), today),
            "Tue 1 Dec"
        );
        assert_eq!(
            span_text(d(2026, 12, 1), d(2026, 12, 4), today),
            "Tue 1 Dec – Fri 4 Dec"
        );
        assert_eq!(
            names_text(&["A".into(), "B".into(), "C".into()]),
            "A, B and C"
        );
    }

    #[test]
    fn a_line_maps_to_its_route() {
        let p = Uuid::now_v7();
        let m = Uuid::now_v7();
        let r = request_of(
            SET_MILESTONE_DATES,
            &json!({ "project_id": p, "milestone_id": m, "planned_end": "2026-12-09" }),
        )
        .unwrap();
        assert_eq!(r.method, Method::PATCH);
        assert_eq!(r.path, format!("/api/projects/{p}/milestones/{m}"));
        assert_eq!(r.body, Some(json!({ "planned_end": "2026-12-09" })));

        let r = request_of(SEND_PLAN, &json!({ "project_id": "$1.project_id" })).unwrap();
        assert_eq!(r.path, "/api/projects/$1.project_id/plan/send");
        assert_eq!(r.body, None);

        let r = request_of(SET_MY_STATUS, &json!({ "task_id": m, "status": "done" })).unwrap();
        assert_eq!(r.path, format!("/api/me/work/tasks/{m}/status"));
        assert_eq!(r.body, Some(json!({ "status": "done" })));

        // The new tools, on their routes.
        let r = request_of(
            ADD_MILESTONE,
            &json!({ "project_id": "$1.project_id", "name": "Lighting", "kind": "internal",
                     "planned_start": "2026-12-09", "planned_end": "2026-12-10" }),
        )
        .unwrap();
        assert_eq!(
            (r.method, r.path.as_str()),
            (Method::POST, "/api/projects/$1.project_id/milestones")
        );
        let r = request_of(
            ASSIGN_PEOPLE,
            &json!({ "project_id": "$1.project_id", "milestone_name": "Modelling", "user_ids": [] }),
        )
        .unwrap();
        assert_eq!(
            r.path,
            format!("/api/projects/$1.project_id/milestones/{BY_NAME}/assignees")
        );
        assert_eq!(r.body, Some(json!({ "user_ids": [] })));
        let r = request_of(
            REMOVE_MILESTONE,
            &json!({ "project_id": p, "milestone_id": m, "accept_access_ends": true }),
        )
        .unwrap();
        assert_eq!(r.method, Method::DELETE);
        assert_eq!(
            r.path,
            format!("/api/projects/{p}/milestones/{m}?accept_access_ends=true")
        );
        assert_eq!(r.body, None);
        let t = Uuid::now_v7();
        let r = request_of(
            APPLY_TEMPLATE,
            &json!({ "project_id": p, "template_id": t }),
        )
        .unwrap();
        assert_eq!(r.path, format!("/api/projects/{p}/templates/{t}/apply"));
        assert_eq!(r.body, Some(json!({})));
        let r = request_of(
            SET_SHARING,
            &json!({ "project_id": p, "share_by": "lead", "qc_required": true }),
        )
        .unwrap();
        assert_eq!(
            (r.method, r.path),
            (Method::PUT, format!("/api/projects/{p}/sharing"))
        );
        let r = request_of(
            UPDATE_PROJECT,
            &json!({ "project_id": p, "round_limit": 2 }),
        )
        .unwrap();
        assert_eq!(
            (r.method, r.path),
            (Method::PATCH, format!("/api/projects/{p}"))
        );
        let r = request_of(
            RENAME_MILESTONE,
            &json!({ "project_id": p, "milestone_id": m, "name": "Blocking" }),
        )
        .unwrap();
        assert_eq!(r.body, Some(json!({ "name": "Blocking" })));

        // What the route would not read.
        for (tool, args) in [
            (
                SET_MILESTONE_DATES,
                json!({ "project_id": p, "milestone_id": m, "planned_end": "soon" }),
            ),
            (SEND_PLAN, json!({ "project_id": "Alpha" })),
            (SEND_PLAN, json!({ "project_id": p, "note": "x" })),
            (
                SET_MY_STATUS,
                json!({ "task_id": m, "milestone_id": m, "status": "done" }),
            ),
            (
                MOVE_DATES,
                json!({ "project_id": p, "item": { "kind": "milestone", "id": m } }),
            ),
            (CREATE_PROJECT, json!({ "company_name": "K" })),
            ("delete_project", json!({ "project_id": p })),
            (ASSIGN_PEOPLE, json!({ "project_id": p, "user_ids": [] })),
            (SET_SHARING, json!({ "project_id": p, "share_by": "lead" })),
            (
                REMOVE_MILESTONE,
                json!({ "project_id": p, "milestone_id": m, "accept_access_ends": "yes" }),
            ),
            (
                APPLY_TEMPLATE,
                json!({ "project_id": p, "template_id": "$1.x" }),
            ),
        ] {
            assert_eq!(request_of(tool, &args), None, "{tool} {args}");
        }
    }

    #[test]
    fn references_name_earlier_lines() {
        assert_eq!(
            PathId::parse(&json!("$2.project_id")),
            Some(PathId::Earlier {
                line: 2,
                key: "project_id".into()
            })
        );
        for bad in ["$0.project_id", "$x.project_id", "$1.", "$1", "nope"] {
            assert_eq!(PathId::parse(&json!(bad)), None, "{bad}");
        }
        let mut track = Track::default();
        track.gives.insert(1, ("project_id", "$1".into()));
        track.gives.insert(2, ("milestone_id", "$1".into()));
        let refers = |r: &str| json!({ "project_id": r });
        assert!(references_fit(&refers("$1.project_id"), 2, &track).is_ok());
        assert!(references_fit(&refers("$1.project_id"), 1, &track).is_err());
        assert_eq!(
            references_fit(&refers("$3.project_id"), 4, &track),
            Err("it needs step 3, which couldn't be prepared".into())
        );
        assert!(references_fit(&refers("$1.version_id"), 2, &track).is_err());
        assert!(
            references_fit(
                &json!({ "project_id": "$1.project_id", "milestone_id": "$2.milestone_id" }),
                3,
                &track
            )
            .is_ok()
        );
        assert_eq!(
            references_fit(&json!({ "milestone_id": "$1.milestone_id" }), 3, &track),
            Err("step 1 gives no milestone_id".into())
        );
    }

    #[test]
    fn the_too_many_sentence_names_the_limit() {
        assert!(TOO_MANY_LINES.contains(&MAX_LINES.to_string()));
    }

    #[test]
    fn a_reason_is_read_back_from_the_warning() {
        let line = CardLine {
            n: 1,
            tool: CREATE_PROJECT.into(),
            args: json!({}),
            text: "Create a project".into(),
            warning: Some(format!("{NOT_PREPARED}: the project name is empty")),
            prepared: false,
        };
        assert_eq!(
            not_prepared_reason(&line).as_deref(),
            Some("the project name is empty")
        );
    }
}
