//! Assignment messages wait 30 seconds and say only what is still so (UX redesign S3, the Undo on
//! an assignment): giving someone work and taking it back within that time tells nobody, neither
//! the person who had it for a moment ("is yours", "is no longer yours") nor the one who never
//! really lost it.

use chrono::{DateTime, Duration, Utc};

/// How long an assignment message waits before anyone hears it.
pub const HOLD_SECS: i64 = 30;

/// How far back the changes of one thing are read to judge one of them. Changes each undone
/// within [`HOLD_SECS`] form a chain; nobody clicks Undo for longer than this without a pause.
pub const LOOK_BACK_MINUTES: i64 = 15;

/// One change of one thing for one person: given to them, or taken from them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Step {
    pub at: DateTime<Utc>,
    pub given: bool,
}

/// Which of `steps` (one person, one thing, oldest first) still stand: a change and its opposite
/// within [`HOLD_SECS`] cancel each other, pairwise from the first. Each step is judged by the
/// steps before it and the one that undoes it, so the answer for a step is the same 30 seconds
/// after it and ever after.
pub fn standing(steps: &[Step]) -> Vec<bool> {
    let mut stands = vec![true; steps.len()];
    let mut open: Option<usize> = None;
    for (i, step) in steps.iter().enumerate() {
        if let Some(j) = open
            && steps[j].given != step.given
            && step.at - steps[j].at <= Duration::seconds(HOLD_SECS)
        {
            stands[i] = false;
            stands[j] = false;
            open = None;
            continue;
        }
        open = Some(i);
    }
    stands
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(secs: i64, given: bool) -> Step {
        Step {
            at: Utc.with_ymd_and_hms(2026, 12, 1, 5, 0, 0).unwrap() + Duration::seconds(secs),
            given,
        }
    }

    #[test]
    fn a_change_and_its_undo_cancel() {
        assert_eq!(standing(&[at(0, true)]), [true]);
        assert_eq!(standing(&[at(0, true), at(10, false)]), [false, false]);
        assert_eq!(standing(&[at(0, false), at(30, true)]), [false, false]);
        assert_eq!(standing(&[at(0, true), at(31, false)]), [true, true]);
    }

    #[test]
    fn given_undone_and_given_again_is_said_once() {
        assert_eq!(
            standing(&[at(0, true), at(10, false), at(20, true)]),
            [false, false, true]
        );
        assert_eq!(
            standing(&[at(0, true), at(10, false), at(20, true), at(25, false)]),
            [false; 4]
        );
        // The same thing said twice is not an undo.
        assert_eq!(standing(&[at(0, true), at(5, true)]), [true, true]);
    }

    /// The judgement of a step does not change when later steps arrive after its 30 seconds.
    #[test]
    fn later_changes_never_rewrite_a_settled_one() {
        let steps: Vec<Step> = [0, 12, 40, 55, 90, 119, 151, 160]
            .iter()
            .enumerate()
            .map(|(i, s)| at(*s, i % 2 == 0))
            .collect();
        let all = standing(&steps);
        for (i, s) in steps.iter().enumerate() {
            let known: Vec<Step> = steps
                .iter()
                .copied()
                .filter(|x| x.at <= s.at + Duration::seconds(HOLD_SECS))
                .collect();
            assert_eq!(standing(&known)[i], all[i], "step {i}");
        }
    }
}
