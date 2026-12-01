//! Where things stand for the client (Plan 6 D11, D12): "Next from us" and "Latest seen".
//!
//! Pure: the caller (`db::client_progress::standing`) loads the client's milestones and review
//! states through the existing loaders and passes them in. Dates are exactly what the client
//! may see (`list_client` already withholds a draft plan's dates): nothing here adds one.

use chrono::NaiveDate;

use crate::ids::VersionId;
use crate::on_behalf::Channel;
use crate::planning::{MilestoneKind, WorkStatus};
use crate::review::ReviewState;

/// One milestone as the client reads the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneLine {
    pub name: String,
    pub kind: MilestoneKind,
    pub status: WorkStatus,
    pub position: i32,
    /// The due day as `list_client` shows it (agreed, else planned); `None` when hidden.
    pub due_on: Option<NaiveDate>,
    pub agreed: bool,
    /// The milestone's review is with the client right now.
    pub with_client: bool,
}

/// The next thing the studio owes the client (D11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NextFromUs {
    pub milestone_name: String,
    pub kind: MilestoneKind,
    pub due_on: Option<NaiveDate>,
    pub agreed: bool,
}

/// The first client-facing milestone, in plan order, that is not done and not with the client.
/// A milestone with the studio (feedback sent) is the studio's to do, so it counts.
pub fn next_from_us(lines: &[MilestoneLine]) -> Option<NextFromUs> {
    lines
        .iter()
        .filter(|l| l.kind.client_facing() && l.status != WorkStatus::Done && !l.with_client)
        .min_by_key(|l| l.position)
        .map(|l| NextFromUs {
            milestone_name: l.name.clone(),
            kind: l.kind,
            due_on: l.due_on,
            agreed: l.agreed,
        })
}

/// A review milestone's current shared version (D12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenCandidate {
    pub milestone_name: String,
    pub position: i32,
    pub version: VersionId,
    pub client_number: Option<i32>,
    /// The IST day the version was shared.
    pub shared_on: NaiveDate,
    pub state: ReviewState,
    pub approved_on: Option<NaiveDate>,
    /// Approved by the studio for the client: how and the day agreed.
    pub recorded: Option<(Channel, NaiveDate)>,
}

/// The candidate shared most recently; ties go to the later position.
pub fn latest_seen(c: &[SeenCandidate]) -> Option<&SeenCandidate> {
    c.iter().max_by_key(|s| (s.shared_on, s.position))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    fn line(name: &str, kind: MilestoneKind, status: WorkStatus, position: i32) -> MilestoneLine {
        MilestoneLine {
            name: name.to_string(),
            kind,
            status,
            position,
            due_on: Some(day(12)),
            agreed: false,
            with_client: false,
        }
    }

    #[test]
    fn next_skips_with_client_and_done() {
        let mut review = line("Layout review", MilestoneKind::Review, WorkStatus::InProgress, 1);
        review.with_client = true;
        let lines = vec![
            line("Modelling", MilestoneKind::Internal, WorkStatus::InProgress, 0),
            line("Look review", MilestoneKind::Review, WorkStatus::Done, 0),
            review,
            line("Final delivery", MilestoneKind::Delivery, WorkStatus::NotStarted, 2),
        ];
        let next = next_from_us(&lines).unwrap();
        assert_eq!(next.milestone_name, "Final delivery");
        assert_eq!(next.kind, MilestoneKind::Delivery);
    }

    #[test]
    fn next_includes_with_studio() {
        // Feedback was sent: the review is not with the client, so the studio's turn.
        let lines = vec![
            line("Hero film", MilestoneKind::Review, WorkStatus::InProgress, 0),
            line("Final delivery", MilestoneKind::Delivery, WorkStatus::NotStarted, 1),
        ];
        assert_eq!(next_from_us(&lines).unwrap().milestone_name, "Hero film");
    }

    #[test]
    fn next_in_plan_order_not_slice_order() {
        let lines = vec![
            line("B", MilestoneKind::Review, WorkStatus::NotStarted, 3),
            line("A", MilestoneKind::Review, WorkStatus::NotStarted, 1),
        ];
        assert_eq!(next_from_us(&lines).unwrap().milestone_name, "A");
    }

    #[test]
    fn next_none_when_all_done() {
        let lines = vec![
            line("Look review", MilestoneKind::Review, WorkStatus::Done, 0),
            line("Modelling", MilestoneKind::Internal, WorkStatus::NotStarted, 1),
        ];
        assert_eq!(next_from_us(&lines), None);
        assert_eq!(next_from_us(&[]), None);
    }

    #[test]
    fn next_hidden_dates_stay_hidden() {
        let mut l = line("Layout review", MilestoneKind::Review, WorkStatus::NotStarted, 0);
        l.due_on = None;
        let next = next_from_us(&[l]).unwrap();
        assert_eq!(next.due_on, None);
        assert!(!next.agreed);
    }

    #[test]
    fn next_carries_the_agreed_flag() {
        let mut l = line("Layout review", MilestoneKind::Review, WorkStatus::NotStarted, 0);
        l.agreed = true;
        assert!(next_from_us(&[l]).unwrap().agreed);
    }

    fn seen(name: &str, position: i32, shared: u32) -> SeenCandidate {
        SeenCandidate {
            milestone_name: name.to_string(),
            position,
            version: VersionId::new(),
            client_number: Some(1),
            shared_on: day(shared),
            state: ReviewState::WithClient,
            approved_on: None,
            recorded: None,
        }
    }

    #[test]
    fn latest_seen_by_share_day_then_position() {
        let c = vec![seen("A", 0, 3), seen("B", 1, 1), seen("C", 2, 3)];
        assert_eq!(latest_seen(&c).unwrap().milestone_name, "C");
        let c = vec![seen("A", 5, 2), seen("B", 1, 4)];
        assert_eq!(latest_seen(&c).unwrap().milestone_name, "B");
        assert!(latest_seen(&[]).is_none());
    }
}
