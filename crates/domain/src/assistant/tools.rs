//! The tools the helper's model may call. A **read** tool runs at once, as the signed-in person;
//! a **change** tool only proposes a line on a change card, which runs after the person confirms
//! it (design 5.3). The model is offered only the tools the person's rights allow.

use serde_json::json;

use crate::can::can;
use crate::capability::{Cap, CapSet};
use crate::principal::{Principal, ProjectScope};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    /// Reads, runs at once as the person.
    Read,
    /// Proposes a line on a change card; nothing changes before Confirm.
    Change,
}

/// One tool as the model sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub kind: ToolKind,
    /// What the tool does, in one or two sentences for the model.
    pub description: &'static str,
    /// The arguments, in Gemini's subset of JSON schema (`type`, `properties`, `required`,
    /// `description`, `enum`, `items` only). `None` for a tool that takes none: no
    /// `parameters` are sent for it.
    pub params: Option<serde_json::Value>,
}

/// The read tools' names (part of the contract with the web and the tests).
pub const LIST_PROJECTS: &str = "list_projects";
pub const PROJECT_OVERVIEW: &str = "project_overview";
pub const MY_WORK: &str = "my_work";
pub const SCHEDULE: &str = "schedule";
pub const PROJECT_COMMENTS: &str = "project_comments";
pub const PICK_GUIDE: &str = "pick_guide";
pub const LIST_TEMPLATES: &str = "list_templates";
pub const FIND_COMPANY: &str = "find_company";
pub const ASSIGNABLE_PEOPLE: &str = "assignable_people";
pub const CLIENT_ROLES: &str = "client_roles";

/// The change tools' names (part of the contract with the web and the tests). Each proposes one
/// line on a card; its arguments are the target route's path ids and request body
/// (`api::assistant::cards::request_of` maps them).
///
/// `create_project` is never offered (the owner's "draft only", 17 Dec 2026): a new project is
/// drafted (`draft_project`) and created by the person on the Create screen. The name stays for
/// the cards stored before, which still show and apply.
pub const CREATE_PROJECT: &str = "create_project";
pub const SET_MILESTONE_DATES: &str = "set_milestone_dates";
pub const ASSIGN_PEOPLE: &str = "assign_people";
pub const INVITE_CLIENT: &str = "invite_client";
pub const SEND_PLAN: &str = "send_plan";
pub const ASSIGN_COMMENTS: &str = "assign_comments";
pub const MOVE_DATES: &str = "move_dates";
pub const SET_MY_STATUS: &str = "set_my_status";
pub const ADD_MILESTONE: &str = "add_milestone";
pub const RENAME_MILESTONE: &str = "rename_milestone";
pub const REMOVE_MILESTONE: &str = "remove_milestone";
pub const APPLY_TEMPLATE: &str = "apply_template";
pub const SET_SHARING: &str = "set_sharing";
pub const UPDATE_PROJECT: &str = "update_project";

/// What a line of each tool gives the lines after it, as `"$N.<key>"`: `(tool, key)`. A new
/// milestone's id is its `milestone_id`; a new project's `project_id` only on cards stored before
/// `create_project` stopped being offered.
pub const RESULT_KEYS: &[(&str, &str)] = &[
    (CREATE_PROJECT, "project_id"),
    (ADD_MILESTONE, "milestone_id"),
];

/// The change tools that act on one milestone: it is named by `milestone_id` (an id, or
/// `"$N.milestone_id"` for the one line `N` adds) or by `milestone_name` (its name on the
/// project; the way to name a milestone of a project this card creates).
pub const MILESTONE_TOOLS: &[&str] = &[
    SET_MILESTONE_DATES,
    ASSIGN_PEOPLE,
    RENAME_MILESTONE,
    REMOVE_MILESTONE,
];

/// The arguments the server fills in from what the person sees when it makes the card, beyond
/// what the model is offered: the dates (and people) a date change expects, so a change made
/// meanwhile is refused at Confirm (`409`), and an invitation's role (the built-in Client lead,
/// as a new project's first client person gets).
pub fn filled_by_server(tool: &str) -> &'static [&'static str] {
    match tool {
        SET_MILESTONE_DATES | MOVE_DATES => &["expected"],
        INVITE_CLIENT => &["role_id"],
        _ => &[],
    }
}

fn read(
    name: &'static str,
    description: &'static str,
    params: Option<serde_json::Value>,
) -> ToolSpec {
    ToolSpec {
        name,
        kind: ToolKind::Read,
        description,
        params,
    }
}

fn change(name: &'static str, description: &'static str, params: serde_json::Value) -> ToolSpec {
    ToolSpec {
        name,
        kind: ToolKind::Change,
        description,
        params: Some(params),
    }
}

fn text(description: &str) -> serde_json::Value {
    json!({ "type": "string", "description": description })
}

fn day(description: &str) -> serde_json::Value {
    json!({ "type": "string", "description": format!("{description} YYYY-MM-DD.") })
}

fn project_id() -> serde_json::Value {
    json!({ "type": "string", "description": "The project's id (a UUID from list_projects or the page)." })
}

/// A project id that may also be an earlier line's new project.
fn target_project() -> serde_json::Value {
    text("The project's id (a UUID from list_projects or the page).")
}

/// The milestone a line acts on: by id, by an earlier line's new milestone, or by name.
fn milestone_id() -> serde_json::Value {
    text(
        "The milestone's id (from project_overview), or \"$N.milestone_id\" for the milestone that step N of this card adds. Give this or milestone_name.",
    )
}

fn milestone_name() -> serde_json::Value {
    text(
        "The milestone's name on the project, instead of milestone_id (one an earlier step of this card adds included).",
    )
}

fn kind() -> serde_json::Value {
    json!({
        "type": "string",
        "enum": ["internal", "review", "delivery"],
        "description": "internal: studio work the client does not see; review: the client reviews it; delivery: the final delivery (one per project)."
    })
}

fn rounds() -> serde_json::Value {
    json!({ "type": "integer", "description": "Feedback rounds allowed, 0 to 20." })
}

fn send_mode() -> serde_json::Value {
    json!({ "type": "string", "enum": ["any_member", "client_lead_only"], "description": "Who at the client may send feedback." })
}

/// The change tools a person holding `caps` may be offered, each with the capability its route
/// checks.
fn change_tools(caps: &CapSet, out: &mut Vec<ToolSpec>) {
    let has = |c: Cap| caps.contains(c);
    let sees_projects = has(Cap::ProjectView);
    if sees_projects && has(Cap::MilestoneEdit) {
        out.push(change(
            SET_MILESTONE_DATES,
            "Propose new planned dates for one milestone.",
            json!({
                "type": "object",
                "properties": {
                    "project_id": target_project(),
                    "milestone_id": milestone_id(),
                    "milestone_name": milestone_name(),
                    "planned_start": day("The new first day,"),
                    "planned_end": day("The new last day,")
                },
                "required": ["project_id"]
            }),
        ));
        out.push(change(
            ADD_MILESTONE,
            "Propose adding a milestone to a project's plan, with its dates. Later steps of the card name it as \"$N.milestone_id\".",
            json!({
                "type": "object",
                "properties": {
                    "project_id": target_project(),
                    "name": text("The milestone's name."),
                    "kind": kind(),
                    "planned_start": day("Its first day,"),
                    "planned_end": day("Its last day,")
                },
                "required": ["project_id", "name", "kind", "planned_start", "planned_end"]
            }),
        ));
        out.push(change(
            RENAME_MILESTONE,
            "Propose a new name, or a new kind, for one milestone.",
            json!({
                "type": "object",
                "properties": {
                    "project_id": target_project(),
                    "milestone_id": milestone_id(),
                    "milestone_name": milestone_name(),
                    "new_name": text("The new name."),
                    "kind": kind()
                },
                "required": ["project_id"]
            }),
        ));
        out.push(change(
            REMOVE_MILESTONE,
            "Propose removing one milestone, with its tasks, from a project's plan. A milestone with a date the client agreed cannot be removed.",
            json!({
                "type": "object",
                "properties": {
                    "project_id": target_project(),
                    "milestone_id": milestone_id(),
                    "milestone_name": milestone_name()
                },
                "required": ["project_id"]
            }),
        ));
        if has(Cap::ProjectCreate) {
            out.push(change(
                APPLY_TEMPLATE,
                "Propose starting an empty project's plan from a template (from list_templates). Only a project with no milestones yet.",
                json!({
                    "type": "object",
                    "properties": {
                        "project_id": target_project(),
                        "template_id": text("The template's id from list_templates.")
                    },
                    "required": ["project_id", "template_id"]
                }),
            ));
        }
    }
    if sees_projects && has(Cap::TaskAssign) {
        out.push(change(
            ASSIGN_PEOPLE,
            "Propose who works on one milestone: the full list of people after the change (an empty list takes everyone off).",
            json!({
                "type": "object",
                "properties": {
                    "project_id": target_project(),
                    "milestone_id": milestone_id(),
                    "milestone_name": milestone_name(),
                    "user_ids": { "type": "array", "items": { "type": "string" }, "description": "The studio people's ids (from assignable_people or project_overview)." }
                },
                "required": ["project_id", "user_ids"]
            }),
        ));
    }
    if sees_projects && has(Cap::ClientInvite) {
        out.push(change(
            INVITE_CLIENT,
            "Propose inviting a person at the client to a project. The invitation is sent as soon as this step runs. Only with an email address the person gave.",
            json!({
                "type": "object",
                "properties": {
                    "project_id": target_project(),
                    "display_name": text("Their name."),
                    "email": text("Their email address: they sign in with it."),
                    "phone": text("Their WhatsApp number, only when the person gave one: the invitation also goes there."),
                    "role_id": text("A client role's id from client_roles; Client lead if left out.")
                },
                "required": ["project_id", "display_name", "email"]
            }),
        ));
    }
    if sees_projects && has(Cap::PlanSend) {
        out.push(change(
            SEND_PLAN,
            "Propose sending the project's plan to the client to confirm. Only when the person asks for it.",
            json!({
                "type": "object",
                "properties": { "project_id": target_project() },
                "required": ["project_id"]
            }),
        ));
    }
    if sees_projects && has(Cap::VersionShare) {
        out.push(change(
            SET_SHARING,
            "Propose who shares review versions with the client (artists their own, or only those who share for the studio) and whether a colleague's QC comes first. Only on a project the person leads (they created it or are its client contact), unless their role reaches every project. What is left out stays as it is.",
            json!({
                "type": "object",
                "properties": {
                    "project_id": target_project(),
                    "share_by": { "type": "string", "enum": ["artist", "lead"], "description": "artist: artists share their own review versions; lead: only people who share for the studio do." },
                    "qc_required": { "type": "boolean", "description": "Sharing waits for a colleague's QC." }
                },
                "required": ["project_id"]
            }),
        ));
    }
    if sees_projects && has(Cap::ProjectEdit) {
        out.push(change(
            UPDATE_PROJECT,
            "Propose new project details: its name, kind of job, feedback rounds (and whether they are shared across the project or given to each review milestone) or who at the client sends feedback. What is left out stays as it is.",
            json!({
                "type": "object",
                "properties": {
                    "project_id": target_project(),
                    "name": text("The new name."),
                    "job_type": text("The kind of job, such as Product film."),
                    "round_limit": rounds(),
                    "round_mode": { "type": "string", "enum": ["project", "milestone"], "description": "project: the rounds are shared across the whole project; milestone: each review milestone gets them. Only while no round was sent." },
                    "feedback_send_mode": send_mode()
                },
                "required": ["project_id"]
            }),
        ));
    }
    if sees_projects && has(Cap::CommentAssign) {
        out.push(change(
            ASSIGN_COMMENTS,
            "Propose giving sent client comments to one studio person to fix.",
            json!({
                "type": "object",
                "properties": {
                    "project_id": project_id(),
                    "comment_ids": { "type": "array", "items": { "type": "string" }, "description": "The comments' ids (from project_comments), 1 to 200." },
                    "user_id": text("The studio person's id."),
                    "skip_disputed": { "type": "boolean", "description": "Leave out comments the client team disagrees on (the default)." }
                },
                "required": ["project_id", "comment_ids", "user_id"]
            }),
        ));
    }
    if sees_projects && has(Cap::ScheduleEdit) && (has(Cap::MilestoneEdit) || has(Cap::TaskEdit)) {
        out.push(change(
            MOVE_DATES,
            "Propose moving a milestone or a task of an existing project to new dates, as dragging it on the schedule does (a milestone's tasks move with it).",
            json!({
                "type": "object",
                "properties": {
                    "project_id": project_id(),
                    "item": {
                        "type": "object",
                        "properties": {
                            "kind": { "type": "string", "enum": ["milestone", "task"] },
                            "id": text("The milestone's or task's id.")
                        },
                        "required": ["kind", "id"]
                    },
                    "dates": {
                        "type": "object",
                        "properties": {
                            "start": day("The new first day,"),
                            "end": day("The new last day,")
                        },
                        "required": ["start", "end"]
                    }
                },
                "required": ["project_id", "item", "dates"]
            }),
        ));
    }
    if has(Cap::WorkStatusOwn) {
        out.push(change(
            SET_MY_STATUS,
            "Propose the status of one of the person's own tasks or milestones (from my_work). Give task_id or milestone_id.",
            json!({
                "type": "object",
                "properties": {
                    "task_id": text("The task's id."),
                    "milestone_id": text("The milestone's id."),
                    "status": { "type": "string", "enum": ["not_started", "in_progress", "done"] }
                },
                "required": ["status"]
            }),
        ));
    }
}

/// The tools a person holding `caps` (their studio role's) may be offered. Lane 2 fills the read
/// tools, lane 3 the change tools; each is offered only with the capabilities its route needs
/// (the route checks again when it runs).
pub fn catalogue(caps: &CapSet) -> Vec<ToolSpec> {
    let mut out = Vec::new();
    let sees_projects = caps.contains(Cap::ProjectView);
    if sees_projects {
        out.push(read(
            LIST_PROJECTS,
            "The projects the person can see, with each one's stage, health, plan state and delivery date.",
            None,
        ));
        out.push(read(
            PROJECT_OVERVIEW,
            "One project: its summary, its milestones with dates and people, who is on it, and its versions.",
            Some(json!({
                "type": "object",
                "properties": { "project_id": project_id() },
                "required": ["project_id"]
            })),
        ));
    }
    out.push(read(
        MY_WORK,
        "The person's own work: their milestones, tasks and client comments to fix, grouped by when they are due, and drafts waiting for their check.",
        None,
    ));
    if caps.contains(Cap::ScheduleViewAll) {
        out.push(read(
            SCHEDULE,
            "Who is booked on what between two days (both included), across the studio, and who is double-booked.",
            Some(json!({
                "type": "object",
                "properties": {
                    "from": { "type": "string", "description": "First day, YYYY-MM-DD." },
                    "to": { "type": "string", "description": "Last day, YYYY-MM-DD." }
                },
                "required": ["from", "to"]
            })),
        ));
    }
    if sees_projects
        && (caps.contains(Cap::VersionViewInternal) || caps.contains(Cap::VersionViewShared))
    {
        out.push(read(
            PROJECT_COMMENTS,
            "The comments on one version of a project (the latest version when no version_id is given).",
            Some(json!({
                "type": "object",
                "properties": {
                    "project_id": project_id(),
                    "version_id": { "type": "string", "description": "The version's id (a UUID from project_overview)." }
                },
                "required": ["project_id"]
            })),
        ));
    }
    if caps.contains(Cap::ProjectCreate) {
        out.push(read(
            LIST_TEMPLATES,
            "The studio's plan templates: each one's name, its milestones (name, kind, usual working days) and whether it is the last one used (the usual choice).",
            None,
        ));
        out.push(read(
            FIND_COMPANY,
            "Search the companies the person can see by name: existing clients, and prospects sales holds (a prospect becomes a client when a project is made for it). Up to 8 matches, each with its id and stage.",
            Some(json!({
                "type": "object",
                "properties": { "name": text("The company's name, or part of it.") },
                "required": ["name"]
            })),
        ));
    }
    if sees_projects && caps.contains(Cap::TaskAssign) {
        out.push(read(
            ASSIGNABLE_PEOPLE,
            "The studio people work can be given to, with their role and how busy they are (busy days of the next 5 working days, the first free day). Staff only, unless a name is given: freelancers are listed only when the person names one.",
            Some(json!({
                "type": "object",
                "properties": {
                    "project_id": text("The project's id, when it exists already (the same list as its people picker). Left out for a new project."),
                    "name": text("A name the person gave, or part of it: finds that person, freelancers included.")
                }
            })),
        ));
    }
    if sees_projects && caps.contains(Cap::ClientInvite) {
        out.push(read(
            CLIENT_ROLES,
            "The roles a person at the client can have (Client lead, reviewer, ...), with what each may do.",
            None,
        ));
    }
    out.push(read(
        PICK_GUIDE,
        "Offer one of the walk-throughs listed for this page, by its id. The person gets a Show me button that walks them through it on the screen.",
        Some(json!({
            "type": "object",
            "properties": { "id": { "type": "string", "description": "The walk-through's id." } },
            "required": ["id"]
        })),
    ));
    change_tools(caps, &mut out);
    out
}

/// The capabilities the helper offers tools by: the person's studio role, narrowed as on their
/// projects (audit 23 Dec, round 2, 3.6). `version.share` (who shares, and the project's sharing
/// switches) is the Lead's on a project a role reaches only by being on it (D1, D2): the helper
/// offers "Who shares" only to someone who holds it on at least one project, and the route checks
/// the project when the card runs.
pub fn offered_caps(p: &Principal) -> CapSet {
    let Some(role) = &p.studio_role else {
        return CapSet::default();
    };
    if role.scope == ProjectScope::All {
        return role.caps.clone();
    }
    role.caps
        .iter()
        .filter(|c| *c != Cap::VersionShare || p.memberships.keys().any(|id| can(p, *c, Some(*id))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use strum::IntoEnumIterator;

    fn names(caps: &[Cap]) -> Vec<&'static str> {
        let set: CapSet = caps.iter().copied().collect();
        catalogue(&set).into_iter().map(|t| t.name).collect()
    }

    /// 3.6: "Who shares" is offered by the rights on the person's projects, not by their role.
    #[test]
    fn sharing_is_offered_only_to_someone_who_leads_a_project() {
        use crate::ids::{ProjectId, RoleId, StudioId, UserId};
        use crate::principal::{RoleGrant, Side};
        let caps: CapSet = [Cap::ProjectView, Cap::VersionShare, Cap::VersionUpload]
            .into_iter()
            .collect();
        let grant = |caps: CapSet, scope| RoleGrant {
            role_id: RoleId::new(),
            caps,
            scope,
        };
        let person = |scope, on: Vec<CapSet>| Principal {
            user_id: UserId::new(),
            studio_id: StudioId::new(),
            side: Side::Studio,
            studio_role: Some(grant(caps.clone(), scope)),
            memberships: on
                .into_iter()
                .map(|c| (ProjectId(uuid::Uuid::now_v7()), grant(c, scope)))
                .collect(),
            preview_of: None,
            sales_role: None,
        };
        let without: CapSet = caps.iter().filter(|c| *c != Cap::VersionShare).collect();
        let offered = |p: &Principal| -> Vec<&'static str> {
            catalogue(&offered_caps(p))
                .into_iter()
                .map(|t| t.name)
                .collect()
        };
        // On a colleague's project only: not offered.
        let colleague = person(ProjectScope::Assigned, vec![without.clone()]);
        assert!(!offered(&colleague).contains(&SET_SHARING));
        assert!(offered_caps(&colleague).contains(Cap::VersionUpload));
        // On a project they lead: offered.
        let lead = person(ProjectScope::Assigned, vec![without, caps.clone()]);
        assert!(offered(&lead).contains(&SET_SHARING));
        // A role reaching every project is never narrowed.
        assert!(offered(&person(ProjectScope::All, vec![])).contains(&SET_SHARING));
    }

    #[test]
    fn schedule_needs_view_all_and_projects_need_project_view() {
        let artist = [
            Cap::ProjectView,
            Cap::VersionViewInternal,
            Cap::VersionViewShared,
            Cap::AssistantUse,
        ];
        assert_eq!(
            names(&artist),
            [
                LIST_PROJECTS,
                PROJECT_OVERVIEW,
                MY_WORK,
                PROJECT_COMMENTS,
                PICK_GUIDE
            ]
        );
        let mut lead = artist.to_vec();
        lead.push(Cap::ScheduleViewAll);
        assert!(names(&lead).contains(&SCHEDULE));
        assert_eq!(names(&[Cap::AssistantUse]), [MY_WORK, PICK_GUIDE]);
    }

    #[test]
    fn change_tools_follow_their_routes_capabilities() {
        let with = |extra: &[Cap]| {
            let mut caps = vec![Cap::ProjectView];
            caps.extend_from_slice(extra);
            names(&caps)
        };
        let pairs = [
            (Cap::MilestoneEdit, SET_MILESTONE_DATES),
            (Cap::TaskAssign, ASSIGN_PEOPLE),
            (Cap::ClientInvite, INVITE_CLIENT),
            (Cap::PlanSend, SEND_PLAN),
            (Cap::CommentAssign, ASSIGN_COMMENTS),
            (Cap::WorkStatusOwn, SET_MY_STATUS),
            (Cap::MilestoneEdit, ADD_MILESTONE),
            (Cap::MilestoneEdit, RENAME_MILESTONE),
            (Cap::MilestoneEdit, REMOVE_MILESTONE),
            (Cap::VersionShare, SET_SHARING),
            (Cap::ProjectEdit, UPDATE_PROJECT),
            // The reads behind them.
            (Cap::ProjectCreate, LIST_TEMPLATES),
            (Cap::ProjectCreate, FIND_COMPANY),
            (Cap::TaskAssign, ASSIGNABLE_PEOPLE),
            (Cap::ClientInvite, CLIENT_ROLES),
        ];
        for (cap, tool) in pairs {
            assert!(with(&[cap]).contains(&tool), "{tool} with {cap:?}");
            assert!(!with(&[]).contains(&tool), "{tool} without {cap:?}");
        }
        // A template goes on a project only with the list of templates to pick from.
        assert!(!with(&[Cap::MilestoneEdit]).contains(&APPLY_TEMPLATE));
        assert!(!with(&[Cap::ProjectCreate]).contains(&APPLY_TEMPLATE));
        assert!(with(&[Cap::MilestoneEdit, Cap::ProjectCreate]).contains(&APPLY_TEMPLATE));
        // A project's changes need its view too; one's own status does not.
        assert!(!names(&[Cap::PlanSend]).contains(&SEND_PLAN));
        // Draft only: a card never creates a project, whatever the rights.
        let every: CapSet = Cap::iter().collect();
        assert!(!catalogue(&every).iter().any(|t| t.name == CREATE_PROJECT));
        assert_eq!(
            names(&[Cap::WorkStatusOwn]),
            [MY_WORK, PICK_GUIDE, SET_MY_STATUS]
        );
        // The schedule's change needs the schedule and the item's own edit right.
        assert!(!with(&[Cap::ScheduleEdit]).contains(&MOVE_DATES));
        assert!(!with(&[Cap::TaskEdit]).contains(&MOVE_DATES));
        assert!(with(&[Cap::ScheduleEdit, Cap::TaskEdit]).contains(&MOVE_DATES));
        assert!(with(&[Cap::ScheduleEdit, Cap::MilestoneEdit]).contains(&MOVE_DATES));
    }

    #[test]
    fn required_arguments_are_offered_ones() {
        let every: CapSet = Cap::iter().collect();
        for t in catalogue(&every) {
            let Some(p) = &t.params else { continue };
            let props = p["properties"].as_object().unwrap();
            for r in p["required"].as_array().into_iter().flatten() {
                assert!(props.contains_key(r.as_str().unwrap()), "{}: {r}", t.name);
            }
            // The dates (and people) a change expects are the server's, never the model's.
            for key in filled_by_server(t.name) {
                assert_eq!(t.kind, ToolKind::Change, "{}", t.name);
                if *key == "expected" {
                    assert!(!props.contains_key(*key), "{}: {key}", t.name);
                }
            }
        }
    }

    /// Gemini takes only a subset of JSON schema.
    fn subset_only(v: &Value) -> Result<(), String> {
        let Some(obj) = v.as_object() else {
            return Err(format!("not an object: {v}"));
        };
        for (k, child) in obj {
            match k.as_str() {
                "type" | "description" | "required" | "enum" => {}
                "items" => subset_only(child)?,
                "properties" => {
                    for prop in child
                        .as_object()
                        .ok_or("properties is not an object")?
                        .values()
                    {
                        subset_only(prop)?;
                    }
                }
                other => return Err(format!("key {other} is not in Gemini's subset")),
            }
        }
        Ok(())
    }

    #[test]
    fn params_use_geminis_subset_and_none_is_empty() {
        let every: CapSet = Cap::iter().collect();
        let tools = catalogue(&every);
        assert_eq!(
            tools
                .iter()
                .filter(|t| t.kind == ToolKind::Change)
                .map(|t| t.name)
                .collect::<Vec<_>>(),
            [
                SET_MILESTONE_DATES,
                ADD_MILESTONE,
                RENAME_MILESTONE,
                REMOVE_MILESTONE,
                APPLY_TEMPLATE,
                ASSIGN_PEOPLE,
                INVITE_CLIENT,
                SEND_PLAN,
                SET_SHARING,
                UPDATE_PROJECT,
                ASSIGN_COMMENTS,
                MOVE_DATES,
                SET_MY_STATUS
            ]
        );
        // Each tool that acts on one milestone names it by id or by name.
        for t in tools.iter().filter(|t| MILESTONE_TOOLS.contains(&t.name)) {
            let props = t.params.as_ref().unwrap()["properties"].clone();
            assert!(props.get("milestone_id").is_some(), "{}", t.name);
            assert!(props.get("milestone_name").is_some(), "{}", t.name);
        }
        for t in &tools {
            match &t.params {
                Some(p) => {
                    subset_only(p).unwrap_or_else(|e| panic!("{}: {e}", t.name));
                    assert_eq!(p["type"], "object", "{}", t.name);
                    let props = p["properties"].as_object().unwrap();
                    assert!(
                        !props.is_empty(),
                        "{}: an empty schema is sent as none",
                        t.name
                    );
                }
                None => assert!(
                    [LIST_PROJECTS, MY_WORK, LIST_TEMPLATES, CLIENT_ROLES].contains(&t.name),
                    "{}",
                    t.name
                ),
            }
        }
    }
}
