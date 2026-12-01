//! The client's progress line (Plan 6 D16).
//!
//! S4 adds [`progress_steps`]: one step per milestone in plan order (internal ones included, spec
//! §6), with the current one marked. S3 adds Next from us and Latest seen to this module.

use serde::Serialize;

use crate::planning::WorkStatus;

/// One milestone on the progress line. `current` marks the first milestone that is not done;
/// when everything is done none is current.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct ProgressStep {
    pub name: String,
    pub status: WorkStatus,
    pub current: bool,
}

/// The progress line of a project from its milestones (name and status, in plan order). The
/// caller passes every milestone the client sees, internal ones included.
pub fn progress_steps<'a>(
    lines: impl IntoIterator<Item = (&'a str, WorkStatus)>,
) -> Vec<ProgressStep> {
    let mut found = false;
    lines
        .into_iter()
        .map(|(name, status)| {
            let current = !found && status != WorkStatus::Done;
            found |= current;
            ProgressStep {
                name: name.to_string(),
                status,
                current,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use WorkStatus::{Done, InProgress, NotStarted};

    #[test]
    fn steps_mark_first_not_done() {
        let steps = progress_steps([
            ("Brief", Done),
            ("Lighting", InProgress),
            ("Layout", NotStarted),
            ("Delivery", NotStarted),
        ]);
        let current: Vec<&str> = steps
            .iter()
            .filter(|s| s.current)
            .map(|s| s.name.as_str())
            .collect();
        assert_eq!(current, vec!["Lighting"]);
        assert_eq!(steps.len(), 4);
        assert_eq!(steps[0].status, Done);
        // A later in-progress step does not take the mark: the first not-done one has it.
        let steps = progress_steps([("A", NotStarted), ("B", InProgress)]);
        assert_eq!(
            steps.iter().map(|s| s.current).collect::<Vec<_>>(),
            vec![true, false]
        );
    }

    #[test]
    fn steps_all_done_none_current() {
        let steps = progress_steps([("A", Done), ("B", Done)]);
        assert!(steps.iter().all(|s| !s.current));
        assert!(progress_steps(std::iter::empty()).is_empty());
    }
}
