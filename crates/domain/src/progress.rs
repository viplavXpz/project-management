//! Where things stand for the client (Plan 6 D11, D12): "Next from us" and "Latest seen"; and
//! the progress line (D16, S4: [`progress_steps`]).
//!
//! Pure: the caller (`db::client_progress::standing`) loads the client's milestones and review
//! states through the existing loaders and passes them in. Dates are exactly what the client
//! may see (`list_client` already withholds a draft plan's dates): nothing here adds one.

use chrono::NaiveDate;
use serde::Serialize;

use crate::ids::{MilestoneId, VersionId};
use crate::on_behalf::Channel;
use crate::planning::{MilestoneKind, WorkStatus};
use crate::review::ReviewState;

/// One milestone as the client reads the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MilestoneLine {
    pub id: MilestoneId,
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
    pub milestone: MilestoneId,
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

/// Where one step stands for the client, in the client's words. Worked out from the review when
/// there is one ("With you" rather than "In progress").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TimelineState {
    NotStarted,
    InProgress,
    /// A version waits for the client's feedback or approval.
    WithYou,
    /// The client sent feedback; the studio works on it or answers an extra round.
    WithStudio,
    Approved,
    Done,
}

/// The state of a step from its milestone and the review of its latest shared version.
pub fn timeline_state(
    kind: MilestoneKind,
    status: WorkStatus,
    review: Option<ReviewState>,
) -> TimelineState {
    match (review, status) {
        (Some(ReviewState::Approved), _) if kind == MilestoneKind::Review => {
            TimelineState::Approved
        }
        (_, WorkStatus::Done) => TimelineState::Done,
        (Some(ReviewState::WithClient), _) => TimelineState::WithYou,
        (Some(ReviewState::WithStudio | ReviewState::ExtraPending), _) => TimelineState::WithStudio,
        // The delivery's own last look was approved: the files are still to come.
        (Some(ReviewState::Approved), _) | (_, WorkStatus::InProgress) => TimelineState::InProgress,
        (_, WorkStatus::NotStarted) => TimelineState::NotStarted,
    }
}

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

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    fn line(name: &str, kind: MilestoneKind, status: WorkStatus, position: i32) -> MilestoneLine {
        MilestoneLine {
            id: MilestoneId::new(),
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
        let mut review = line(
            "Layout review",
            MilestoneKind::Review,
            WorkStatus::InProgress,
            1,
        );
        review.with_client = true;
        let lines = vec![
            line(
                "Modelling",
                MilestoneKind::Internal,
                WorkStatus::InProgress,
                0,
            ),
            line("Look review", MilestoneKind::Review, WorkStatus::Done, 0),
            review,
            line(
                "Final delivery",
                MilestoneKind::Delivery,
                WorkStatus::NotStarted,
                2,
            ),
        ];
        let next = next_from_us(&lines).unwrap();
        assert_eq!(next.milestone_name, "Final delivery");
        assert_eq!(next.kind, MilestoneKind::Delivery);
    }

    #[test]
    fn next_includes_with_studio() {
        // Feedback was sent: the review is not with the client, so the studio's turn.
        let lines = vec![
            line(
                "Hero film",
                MilestoneKind::Review,
                WorkStatus::InProgress,
                0,
            ),
            line(
                "Final delivery",
                MilestoneKind::Delivery,
                WorkStatus::NotStarted,
                1,
            ),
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
            line(
                "Modelling",
                MilestoneKind::Internal,
                WorkStatus::NotStarted,
                1,
            ),
        ];
        assert_eq!(next_from_us(&lines), None);
        assert_eq!(next_from_us(&[]), None);
    }

    #[test]
    fn next_hidden_dates_stay_hidden() {
        let mut l = line(
            "Layout review",
            MilestoneKind::Review,
            WorkStatus::NotStarted,
            0,
        );
        l.due_on = None;
        let next = next_from_us(&[l]).unwrap();
        assert_eq!(next.due_on, None);
        assert!(!next.agreed);
    }

    #[test]
    fn next_carries_the_agreed_flag() {
        let mut l = line(
            "Layout review",
            MilestoneKind::Review,
            WorkStatus::NotStarted,
            0,
        );
        l.agreed = true;
        assert!(next_from_us(&[l]).unwrap().agreed);
    }

    fn seen(name: &str, position: i32, shared: u32) -> SeenCandidate {
        SeenCandidate {
            milestone: MilestoneId::new(),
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

    use WorkStatus::{Done, InProgress, NotStarted};

    #[test]
    fn a_step_says_what_its_review_says() {
        use MilestoneKind::{Delivery, Internal, Review};
        use ReviewState as R;
        use TimelineState as T;
        for (kind, status, review, want) in [
            (Review, NotStarted, None, T::NotStarted),
            (Review, NotStarted, Some(R::WithClient), T::WithYou),
            (Review, InProgress, Some(R::WithStudio), T::WithStudio),
            (Review, InProgress, Some(R::ExtraPending), T::WithStudio),
            (Review, Done, Some(R::Approved), T::Approved),
            (Review, Done, None, T::Done),
            (Internal, InProgress, None, T::InProgress),
            (Delivery, InProgress, Some(R::Approved), T::InProgress),
            (Delivery, Done, Some(R::Approved), T::Done),
        ] {
            assert_eq!(
                timeline_state(kind, status, review),
                want,
                "{kind:?} {status:?} {review:?}"
            );
        }
    }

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
