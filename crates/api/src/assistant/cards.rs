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
//!   the tool's plain label, the warning [`NOT_PREPARED`] (with the reason in plain words where
//!   there is one: "the project name is longer than 120 characters") and `prepared: false`
//!   (never sent); the chat goes on.
//! - **Text** is the server's: plain words from the arguments and the names the person can see
//!   (read as them, under row-level security), dates as the portal's `rowDay` writes them. The
//!   model's words never reach a card, except the names it gives (a new project's, a client
//!   person's), tidied (trimmed, each run of spaces or control characters one space) and checked
//!   against the route's own limits; the tidied name is what the line sends. **Every term a line
//!   sends is in its words**, the usual ones left unsaid: a new project's code, job type, feedback
//!   rounds, who sends feedback, the first client person's role, and "a new client company" when
//!   no company of the studio has that name (any letter case, as the route matches);
//!   disputed comments when a line gives them out too.
//! - **References:** a path id may be `"$N.project_id"`, the project line `N` creates. It is
//!   stored as given and resolved when the line runs.
//! - **Warnings** come from [`super::warnings`], against the state each line will find: the
//!   state now, with the card's earlier lines applied (a plan an earlier line sends, a plan an
//!   earlier date change takes back, invitations an earlier line makes).
//! - A card expires [`LIFETIME_MINUTES`] after it is made (`state.clock`).
//! - **One open card per person:** a new card cancels the person's earlier open ones, so two
//!   overlapping cards can never both be confirmed.

use std::collections::HashMap;

use axum::http::Method;
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use db::tx::{with_user, with_user_read_only};
use domain::assistant::card::CardLine;
use domain::assistant::tools::{
    ASSIGN_COMMENTS, ASSIGN_PEOPLE, CREATE_PROJECT, INVITE_CLIENT, MOVE_DATES, RESULT_KEYS,
    SEND_PLAN, SET_MILESTONE_DATES, SET_MY_STATUS, ToolKind, ToolSpec,
};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, TaskId, TemplateId};
use domain::planning::{PlanStatus, WorkStatus, today_ist};
use domain::principal::{Principal, ProjectScope};
use domain::schedule::{ItemRef, Span};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::warnings::{self, Ctx, Milestone};
use crate::routes::assignments::AssignManyBody;
use crate::routes::invitations::ProjectBody;
use crate::routes::milestones::{AssigneesBody, UpdateMilestone};
use crate::routes::my_work::WorkStatusBody;
use crate::routes::projects::CreateProject;
use crate::routes::schedule::{ChangeBody, ChangeDates, ChangeItem, ScheduleItemKind};
use crate::{AppState, error::ApiError};

/// The helper's reply when it made a card.
pub const PREPARED: &str = "Here's what I'll do. Nothing changes until you confirm.";
/// The warning of a line the server could not prepare.
pub const NOT_PREPARED: &str = "This step couldn't be prepared";
/// Added to [`PREPARED`] when the model asked for more changes than a card holds.
pub const TOO_MANY_LINES: &str = "I could fit only the first 8 changes on this card.";
/// The most lines on one card.
pub const MAX_LINES: usize = 8;
/// How long a card can be confirmed.
pub const LIFETIME_MINUTES: i64 = 30;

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
/// (`$N.<key>`) until they are resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub method: Method,
    pub path: String,
    pub body: Option<Value>,
}

fn fits<T: DeserializeOwned>(body: &Map<String, Value>) -> Option<()> {
    serde_json::from_value::<T>(Value::Object(body.clone()))
        .ok()
        .map(|_| ())
}

/// The route request of a `tool` line with `args`, its body read as the route reads it; `None`
/// when the route would not take it.
pub fn request_of(tool: &str, args: &Value) -> Option<Request> {
    let mut body = args.as_object()?.clone();
    let mut id = |key: &str| PathId::parse(&body.remove(key)?).map(|p| p.segment());
    let (method, path) = match tool {
        CREATE_PROJECT => (Method::POST, "/api/projects".to_string()),
        SET_MILESTONE_DATES => {
            let (project, milestone) = (id("project_id")?, id("milestone_id")?);
            (
                Method::PATCH,
                format!("/api/projects/{project}/milestones/{milestone}"),
            )
        }
        ASSIGN_PEOPLE => {
            let (project, milestone) = (id("project_id")?, id("milestone_id")?);
            (
                Method::PUT,
                format!("/api/projects/{project}/milestones/{milestone}/assignees"),
            )
        }
        INVITE_CLIENT => (
            Method::POST,
            format!("/api/projects/{}/invitations", id("project_id")?),
        ),
        SEND_PLAN => (
            Method::POST,
            format!("/api/projects/{}/plan/send", id("project_id")?),
        ),
        ASSIGN_COMMENTS => (
            Method::POST,
            format!("/api/projects/{}/comments/assign", id("project_id")?),
        ),
        MOVE_DATES => (
            Method::POST,
            format!("/api/projects/{}/schedule/change", id("project_id")?),
        ),
        SET_MY_STATUS => match (id("task_id"), id("milestone_id")) {
            (Some(t), None) => (Method::PUT, format!("/api/me/work/tasks/{t}/status")),
            (None, Some(m)) => (Method::PUT, format!("/api/me/work/milestones/{m}/status")),
            _ => return None,
        },
        _ => return None,
    };
    match tool {
        CREATE_PROJECT => fits::<CreateProject>(&body)?,
        SET_MILESTONE_DATES => fits::<UpdateMilestone>(&body)?,
        ASSIGN_PEOPLE => fits::<AssigneesBody>(&body)?,
        INVITE_CLIENT => fits::<ProjectBody>(&body)?,
        ASSIGN_COMMENTS => fits::<AssignManyBody>(&body)?,
        MOVE_DATES => fits::<ChangeBody>(&body)?,
        SET_MY_STATUS => fits::<WorkStatusBody>(&body)?,
        SEND_PLAN if body.is_empty() => {}
        _ => return None,
    }
    let body = (tool != SEND_PLAN).then_some(Value::Object(body));
    Some(Request { method, path, body })
}

/// Only the arguments the tool offers the model.
fn offered_keys(spec: &ToolSpec, args: &Value) -> bool {
    let Some(args) = args.as_object() else {
        return false;
    };
    let props = spec
        .params
        .as_ref()
        .and_then(|p| p["properties"].as_object());
    args.keys()
        .all(|k| props.is_some_and(|props| props.contains_key(k)))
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
/// `routes::companies`).
const PROJECT_NAME_MAX: usize = 120;
const COMPANY_NAME_MAX: usize = 120;
const CODE_MAX: usize = 40;
const JOB_TYPE_MAX: usize = 60;
const ROUND_LIMIT_MAX: i32 = 20;
/// The feedback rounds a project gets when none are given.
const USUAL_ROUNDS: i32 = 3;

/// "1 feedback round (usual 3)".
fn rounds_text(n: i32) -> String {
    match n {
        0 => format!("no feedback rounds (usual {USUAL_ROUNDS})"),
        1 => format!("1 feedback round (usual {USUAL_ROUNDS})"),
        n => format!("{n} feedback rounds (usual {USUAL_ROUNDS})"),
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
}

/// One line, prepared.
struct Prepared {
    text: String,
    ctx: Ctx,
    /// The project it acts on (a [`Track`] key).
    project: Option<String>,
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
    fn refuse(&mut self, reason: String) -> Result<Option<Prepared>, ApiError> {
        self.reason = Some(reason);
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
        let row: Option<(String, String)> =
            sqlx::query_as("select name, plan_status from app.projects where id = $1")
                .bind(uuid)
                .fetch_optional(&mut *c)
                .await?;
        let Some((name, plan)) = row else {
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
            },
        );
        Ok(Some(key))
    }

    /// The project of a line's `project_id`, by its [`Track`] key and name.
    async fn project_arg(
        &mut self,
        c: &mut PgConnection,
        args: &Value,
        existing_only: bool,
    ) -> Result<Option<(String, String)>, ApiError> {
        let Some(id) = PathId::parse(&args["project_id"]) else {
            return Ok(None);
        };
        if existing_only && !matches!(id, PathId::Id(_)) {
            return Ok(None);
        }
        let Some(key) = self.project(c, &id).await? else {
            return Ok(None);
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

    fn ctx(&self, key: &str) -> Ctx {
        let p = &self.track.projects[key];
        Ctx {
            plan: Some(p.plan),
            unaccepted: p.unaccepted,
            may_invite: p.may_invite,
            ..Ctx::default()
        }
    }

    /// The names of studio people `ids`, in order; `None` when any is unknown to the person.
    async fn people(
        &self,
        c: &mut PgConnection,
        ids: &[Uuid],
    ) -> Result<Option<Vec<String>>, ApiError> {
        let rows: Vec<(Uuid, String)> = sqlx::query_as(
            "select id, display_name from app.users where id = any($1) and side = 'studio'",
        )
        .bind(ids)
        .fetch_all(&mut *c)
        .await?;
        Ok(ids
            .iter()
            .map(|id| rows.iter().find(|(u, _)| u == id).map(|(_, n)| n.clone()))
            .collect())
    }

    /// Prepare one line: its words and what its warning needs. `None`: it can't be prepared.
    /// Fills in what the server adds to `args`.
    async fn prepare(
        &mut self,
        c: &mut PgConnection,
        n: u16,
        tool: &str,
        args: &mut Value,
    ) -> Result<Option<Prepared>, ApiError> {
        let today = self.today;
        match tool {
            CREATE_PROJECT => {
                let Some(body) = parsed::<CreateProject>(args) else {
                    return Ok(None);
                };
                // Every term the line sends is in its words: the usual ones are left unsaid.
                let name = match name_arg(&body.name, "the project name", PROJECT_NAME_MAX) {
                    Ok(name) => name,
                    Err(why) => return self.refuse(why),
                };
                args["name"] = json!(name);
                let company = match (&body.company_id, &body.company_name) {
                    (Some(id), None) => {
                        sqlx::query_scalar::<_, String>(
                            "select name from app.client_companies where id = $1",
                        )
                        .bind(id)
                        .fetch_optional(&mut *c)
                        .await?
                    }
                    (None, Some(raw)) => {
                        let wanted =
                            match name_arg(raw, "the client company's name", COMPANY_NAME_MAX) {
                                Ok(name) => name,
                                Err(why) => return self.refuse(why),
                            };
                        args["company_name"] = json!(wanted);
                        // As the route matches it: any letter case, else a new company.
                        Some(match db::companies::by_name(c, &wanted).await? {
                            Some(known) => known.name,
                            None => format!("a new client company: {wanted}"),
                        })
                    }
                    _ => None,
                };
                let Some(company) = company else {
                    return Ok(None);
                };
                let mut text = format!("Create the project {name} for {company}");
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
                if let Some(t) = body.template_id {
                    let Some(template) = db::templates::get(c, TemplateId(t)).await? else {
                        return Ok(None);
                    };
                    text.push_str(&format!(", from the template {}", template.name));
                }
                if let Some(n) = body.round_limit {
                    if !(0..=ROUND_LIMIT_MAX).contains(&n) {
                        return self.refuse(format!(
                            "feedback rounds must be a number from 0 to {ROUND_LIMIT_MAX}"
                        ));
                    }
                    if n != USUAL_ROUNDS {
                        text.push_str(&format!(", {}", rounds_text(n)));
                    }
                }
                match body.feedback_send_mode.as_deref() {
                    None | Some("any_member") => {}
                    Some("client_lead_only") => text.push_str(", only client leads send feedback"),
                    Some(_) => {
                        return self.refuse(
                            "who sends feedback must be anyone at the client or only client leads"
                                .to_string(),
                        );
                    }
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
                        return self.refuse("the client person's name isn't a name".to_string());
                    };
                    let Some(contact) = trimmed(&person.contact) else {
                        return Ok(None);
                    };
                    if domain::text::has_hidden_or_control(&contact) {
                        return self.refuse(
                            "the client person's contact has hidden characters".to_string(),
                        );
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
                            return self.refuse("that client role doesn't exist".to_string());
                        };
                        text.push_str(&format!(", role {role}"));
                    }
                }
                self.track.projects.insert(
                    format!("${n}"),
                    ProjectState {
                        name,
                        plan: PlanStatus::Draft,
                        unaccepted: usize::from(body.client_person.is_some()),
                        may_invite: may_invite_on_new(self.p),
                    },
                );
                Ok(Some(Prepared {
                    text,
                    ctx: Ctx::default(),
                    project: None,
                }))
            }
            SET_MILESTONE_DATES => {
                let Some((key, project)) = self.project_arg(c, args, true).await? else {
                    return Ok(None);
                };
                let Some(mid) = parsed::<Uuid>(&args["milestone_id"]) else {
                    return Ok(None);
                };
                let start = parsed::<NaiveDate>(&args["planned_start"]);
                let end = parsed::<NaiveDate>(&args["planned_end"]);
                let Some(m) = self.milestone(c, &key, mid).await? else {
                    return Ok(None);
                };
                let what = match (start, end) {
                    (Some(s), Some(e)) => span_text(s, e, today),
                    (Some(s), None) => format!("start {}", row_day(s, today)),
                    (None, Some(e)) => format!("end {}", row_day(e, today)),
                    (None, None) => return Ok(None),
                };
                args["expected"] =
                    json!({ "planned_start": m.planned_start, "planned_end": m.planned_end });
                let mut ctx = self.ctx(&key);
                ctx.milestone = Some(Milestone {
                    id: m.id,
                    facts: m.facts(),
                    tasks: vec![],
                });
                self.track.spans.insert(
                    mid,
                    (
                        start.unwrap_or(m.planned_start),
                        end.unwrap_or(m.planned_end),
                    ),
                );
                Ok(Some(Prepared {
                    text: format!("Set {} ({project}) to {what}", m.name),
                    ctx,
                    project: Some(key),
                }))
            }
            ASSIGN_PEOPLE => {
                let Some((key, project)) = self.project_arg(c, args, true).await? else {
                    return Ok(None);
                };
                let (Some(mid), Some(ids)) = (
                    parsed::<Uuid>(&args["milestone_id"]),
                    parsed::<Vec<Uuid>>(&args["user_ids"]),
                ) else {
                    return Ok(None);
                };
                let Some(m) = self.milestone(c, &key, mid).await? else {
                    return Ok(None);
                };
                let mut distinct: Vec<Uuid> = Vec::new();
                for id in ids {
                    if !distinct.contains(&id) {
                        distinct.push(id);
                    }
                }
                let Some(names) = self.people(c, &distinct).await? else {
                    return Ok(None);
                };
                self.track.people.insert(mid, distinct);
                let text = if names.is_empty() {
                    format!("Take everyone off {} ({project})", m.name)
                } else {
                    format!("Put {} on {} ({project})", names_text(&names), m.name)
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
                        return Ok(None);
                    };
                    args["role_id"] = json!(role);
                }
                let Some((key, project)) = self.project_arg(c, args, false).await? else {
                    return Ok(None);
                };
                let Some(body) = body_of::<ProjectBody>(args, &["project_id"]) else {
                    return Ok(None);
                };
                let contact = match (body.email.as_deref(), body.phone.as_deref()) {
                    (Some(e), None) => trimmed(e),
                    (None, Some(ph)) => trimmed(ph),
                    _ => None,
                };
                let Some(contact) = contact else {
                    return Ok(None);
                };
                let name = match name_arg(
                    &body.display_name,
                    "the person's name",
                    domain::text::DISPLAY_NAME_MAX_CHARS,
                ) {
                    Ok(name) => name,
                    Err(why) => return self.refuse(why),
                };
                let Some(name) = domain::text::clean_display_name(&name) else {
                    return self.refuse("the person's name isn't a name".to_string());
                };
                args["display_name"] = json!(name);
                let role: Option<String> = sqlx::query_scalar(
                    "select name from app.roles where id = $1 and side = 'client'",
                )
                .bind(body.role_id.as_uuid())
                .fetch_optional(&mut *c)
                .await?;
                let Some(role) = role else {
                    return Ok(None);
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
            ASSIGN_COMMENTS => {
                let Some((key, project)) = self.project_arg(c, args, true).await? else {
                    return Ok(None);
                };
                let Some(body) = body_of::<AssignManyBody>(args, &["project_id"]) else {
                    return Ok(None);
                };
                let mut comments = body.comment_ids.clone();
                comments.sort_unstable();
                comments.dedup();
                let Some(names) = self.people(c, &[body.user_id]).await? else {
                    return Ok(None);
                };
                let count = match comments.len() {
                    0 => return Ok(None),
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
                    return Ok(None);
                };
                let item = match (
                    parsed::<Uuid>(&args["task_id"]),
                    parsed::<Uuid>(&args["milestone_id"]),
                ) {
                    (Some(t), None) => ItemRef::Task(TaskId(t)),
                    (None, Some(m)) => ItemRef::Milestone(MilestoneId(m)),
                    _ => return Ok(None),
                };
                // Only the person's own work: the route's identical 404 otherwise.
                let Some(project) = db::my_work::is_assignee(c, item, self.p.user_id).await? else {
                    return Ok(None);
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
                    return Ok(None);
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
            _ => Ok(None),
        }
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
            return Ok(None);
        };
        let Some(to) = Span::new(dates.start, dates.end) else {
            return Ok(None);
        };
        let when = span_text(to.start, to.end, today);
        let mut ctx = self.ctx(&key);
        let text = match item.kind {
            ScheduleItemKind::Milestone => {
                let Some(m) = self.milestone(c, &key, item.id).await? else {
                    return Ok(None);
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
                    return Ok(None);
                };
                let Some(m) = self.milestone(c, &key, t.milestone_id.as_uuid()).await? else {
                    return Ok(None);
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
        let unprepared = |tool: String, args: Value, reason: Option<String>| CardLine {
            n,
            text: label(&tool).to_string(),
            tool,
            args,
            warning: Some(match reason {
                Some(why) => format!("{NOT_PREPARED}: {why}"),
                None => NOT_PREPARED.to_string(),
            }),
            prepared: false,
        };
        let offered_change = offered
            .iter()
            .find(|t| t.name == tool && t.kind == ToolKind::Change);
        let Some(spec) = offered_change else {
            return Ok(unprepared(tool, args, None));
        };
        if !offered_keys(spec, &args) || !references_fit(&args, n, &self.track) {
            return Ok(unprepared(tool, args, None));
        }
        // A line that turns out unprepared leaves nothing behind for the lines after it.
        let before = self.track.clone();
        let mut filled = args.clone();
        let ready = self.prepare(c, n, &tool, &mut filled).await?;
        // The route must take the body as the card will send it.
        let Some(ready) = ready.filter(|_| request_of(&tool, &filled).is_some()) else {
            self.track = before;
            let reason = self.reason.take();
            return Ok(unprepared(tool, args, reason));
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

/// The arguments that are path ids, the only place a line may name an earlier one.
const PATH_IDS: [&str; 3] = ["project_id", "milestone_id", "task_id"];

/// Every `$N.<key>` in a line's path ids names an earlier line that gives `key`.
fn references_fit(args: &Value, n: u16, track: &Track) -> bool {
    let Some(args) = args.as_object() else {
        return false;
    };
    PATH_IDS
        .iter()
        .filter_map(|k| args.get(*k))
        .all(|v| match PathId::parse(v) {
            Some(PathId::Earlier { line, key }) => {
                line < n
                    && RESULT_KEYS.iter().any(|(_, k)| *k == key)
                    && track.projects.contains_key(&format!("${line}"))
            }
            // A malformed reference is not one the card resolves.
            _ => !v.as_str().is_some_and(|s| s.starts_with('$')),
        })
}

/// When a card made at `now` stops being confirmable.
pub fn expires_at(now: DateTime<Utc>) -> DateTime<Utc> {
    now + Duration::minutes(LIFETIME_MINUTES)
}

/// Make and store the card of one turn's change `calls` (in call order) for `p`. `offered` is the
/// person's catalogue.
pub async fn make(
    state: &AppState,
    p: &Principal,
    offered: &[ToolSpec],
    calls: Vec<(String, Value)>,
) -> Result<db::assistant::Card, ApiError> {
    let now = state.clock.now();
    let today = today_ist(now);
    let lines: Vec<CardLine> = with_user_read_only(&state.db, p.user_id, async |c| {
        let mut b = Builder {
            p,
            today,
            track: Track::default(),
            reason: None,
        };
        let mut lines = Vec::new();
        for (i, (tool, args)) in calls.into_iter().take(MAX_LINES).enumerate() {
            let n = u16::try_from(i + 1).unwrap_or(u16::MAX);
            lines.push(b.line(c, offered, n, tool, args).await?);
        }
        Ok::<_, ApiError>(lines)
    })
    .await?;
    let lines = serde_json::to_value(&lines).map_err(|_| ApiError::Internal("card lines"))?;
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
        track.projects.insert(
            "$1".into(),
            ProjectState {
                name: "Gamma".into(),
                plan: PlanStatus::Draft,
                unaccepted: 0,
                may_invite: true,
            },
        );
        let refers = |r: &str| json!({ "project_id": r });
        assert!(references_fit(&refers("$1.project_id"), 2, &track));
        assert!(!references_fit(&refers("$1.project_id"), 1, &track));
        assert!(!references_fit(&refers("$2.project_id"), 3, &track));
        assert!(!references_fit(&refers("$1.version_id"), 2, &track));
    }
}
