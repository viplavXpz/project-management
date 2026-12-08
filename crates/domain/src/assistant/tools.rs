//! The tools the helper's model may call. A **read** tool runs at once, as the signed-in person;
//! a **change** tool only proposes a line on a change card, which runs after the person confirms
//! it (design 5.3). The model is offered only the tools the person's rights allow.

use serde_json::json;

use crate::capability::{Cap, CapSet};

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

/// The change tools' names (part of the contract with the web and the tests). Each proposes one
/// line on a card; its arguments are the target route's path ids and request body
/// (`api::assistant::cards::request_of` maps them).
pub const CREATE_PROJECT: &str = "create_project";
pub const SET_MILESTONE_DATES: &str = "set_milestone_dates";
pub const ASSIGN_PEOPLE: &str = "assign_people";
pub const INVITE_CLIENT: &str = "invite_client";
pub const SEND_PLAN: &str = "send_plan";
pub const ASSIGN_COMMENTS: &str = "assign_comments";
pub const MOVE_DATES: &str = "move_dates";
pub const SET_MY_STATUS: &str = "set_my_status";

/// What a line of each tool gives the lines after it, as `"$N.<key>"`: `(tool, key)`. A new
/// project's id is its `project_id`.
pub const RESULT_KEYS: &[(&str, &str)] = &[(CREATE_PROJECT, "project_id")];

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
    text(
        "The project's id (a UUID from list_projects or the page), or \"$N.project_id\" for the project that step N of this card creates.",
    )
}

/// The change tools a person holding `caps` may be offered, each with the capability its route
/// checks.
fn change_tools(caps: &CapSet, out: &mut Vec<ToolSpec>) {
    let has = |c: Cap| caps.contains(c);
    let sees_projects = has(Cap::ProjectView);
    if has(Cap::ProjectCreate) {
        out.push(change(
            CREATE_PROJECT,
            "Propose a new project. Its milestones are spread back from the delivery date over working days (from the template when one is given); a first client person may be added.",
            json!({
                "type": "object",
                "properties": {
                    "company_id": text("The client company's id. Give this or company_name, not both."),
                    "company_name": text("The client company's name; a new company is made if the studio has none by this name."),
                    "name": text("The project's name."),
                    "code": text("A short code such as KEST-26-1; left out, one is made."),
                    "job_type": text("The kind of job, such as Product film."),
                    "round_limit": { "type": "integer", "description": "Feedback rounds allowed; 3 if left out." },
                    "feedback_send_mode": { "type": "string", "enum": ["any_member", "client_lead_only"], "description": "Who at the client may send feedback." },
                    "template_id": text("A saved milestone list's id."),
                    "delivery_date": day("The day the client gets the final files,"),
                    "client_person": {
                        "type": "object",
                        "description": "The first person at the client, invited with the project.",
                        "properties": {
                            "name": text("Their name."),
                            "contact": text("Their email address or phone number."),
                            "role_id": text("A client role's id; Client lead if left out."),
                            "send_now": { "type": "boolean", "description": "Send the invitation now; otherwise it goes with the plan." }
                        },
                        "required": ["name", "contact"]
                    }
                },
                "required": ["name"]
            }),
        ));
    }
    if sees_projects && has(Cap::MilestoneEdit) {
        out.push(change(
            SET_MILESTONE_DATES,
            "Propose new planned dates for one milestone.",
            json!({
                "type": "object",
                "properties": {
                    "project_id": project_id(),
                    "milestone_id": text("The milestone's id (from project_overview)."),
                    "planned_start": day("The new first day,"),
                    "planned_end": day("The new last day,")
                },
                "required": ["project_id", "milestone_id"]
            }),
        ));
    }
    if sees_projects && has(Cap::TaskAssign) {
        out.push(change(
            ASSIGN_PEOPLE,
            "Propose who works on one milestone: the full list of people after the change (an empty list takes everyone off).",
            json!({
                "type": "object",
                "properties": {
                    "project_id": project_id(),
                    "milestone_id": text("The milestone's id (from project_overview)."),
                    "user_ids": { "type": "array", "items": { "type": "string" }, "description": "The studio people's ids (from project_overview)." }
                },
                "required": ["project_id", "milestone_id", "user_ids"]
            }),
        ));
    }
    if sees_projects && has(Cap::ClientInvite) {
        out.push(change(
            INVITE_CLIENT,
            "Propose inviting a person at the client to a project. The invitation is sent as soon as this step runs.",
            json!({
                "type": "object",
                "properties": {
                    "project_id": target_project(),
                    "display_name": text("Their name."),
                    "email": text("Their email address. Give this or phone."),
                    "phone": text("Their phone number. Give this or email."),
                    "role_id": text("A client role's id; Client lead if left out.")
                },
                "required": ["project_id", "display_name"]
            }),
        ));
    }
    if sees_projects && has(Cap::PlanSend) {
        out.push(change(
            SEND_PLAN,
            "Propose sending the project's plan to the client to confirm.",
            json!({
                "type": "object",
                "properties": { "project_id": target_project() },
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
            "Propose moving a milestone or a task to new dates, as dragging it on the schedule does (a milestone's tasks move with it).",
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use strum::IntoEnumIterator;

    fn names(caps: &[Cap]) -> Vec<&'static str> {
        let set: CapSet = caps.iter().copied().collect();
        catalogue(&set).into_iter().map(|t| t.name).collect()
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
            (Cap::ProjectCreate, CREATE_PROJECT),
            (Cap::MilestoneEdit, SET_MILESTONE_DATES),
            (Cap::TaskAssign, ASSIGN_PEOPLE),
            (Cap::ClientInvite, INVITE_CLIENT),
            (Cap::PlanSend, SEND_PLAN),
            (Cap::CommentAssign, ASSIGN_COMMENTS),
            (Cap::WorkStatusOwn, SET_MY_STATUS),
        ];
        for (cap, tool) in pairs {
            assert!(with(&[cap]).contains(&tool), "{tool} with {cap:?}");
            assert!(!with(&[]).contains(&tool), "{tool} without {cap:?}");
        }
        // A project's changes need its view too; one's own status and a new project do not.
        assert!(!names(&[Cap::PlanSend]).contains(&SEND_PLAN));
        assert!(names(&[Cap::ProjectCreate]).contains(&CREATE_PROJECT));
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
                CREATE_PROJECT,
                SET_MILESTONE_DATES,
                ASSIGN_PEOPLE,
                INVITE_CLIENT,
                SEND_PLAN,
                ASSIGN_COMMENTS,
                MOVE_DATES,
                SET_MY_STATUS
            ]
        );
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
                None => assert!([LIST_PROJECTS, MY_WORK].contains(&t.name), "{}", t.name),
            }
        }
    }
}
