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

fn project_id() -> serde_json::Value {
    json!({ "type": "string", "description": "The project's id (a UUID from list_projects or the page)." })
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
        assert!(tools.iter().all(|t| t.kind == ToolKind::Read));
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
