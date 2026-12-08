//! The tools the helper's model may call. A **read** tool runs at once, as the signed-in person;
//! a **change** tool only proposes a line on a change card, which runs after the person confirms
//! it (design 5.3). The model is offered only the tools the person's rights allow.

use crate::capability::CapSet;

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
    /// The arguments, as a JSON schema.
    pub params: serde_json::Value,
}

/// The tools a person holding `caps` may be offered. Lane 2 fills the read tools, lane 3 the
/// change tools; each is offered only with the capabilities its route needs (the route checks
/// again when it runs).
pub fn catalogue(caps: &CapSet) -> Vec<ToolSpec> {
    let _ = caps;
    Vec::new()
}
