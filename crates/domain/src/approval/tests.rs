//! Tests of the approval primitive (Plan 4 F2).

use super::*;

const STATUSES: [ApprovalStatus; 4] = [
    ApprovalStatus::Pending,
    ApprovalStatus::Approved,
    ApprovalStatus::Declined,
    ApprovalStatus::Withdrawn,
];
const KINDS: [RequestKind; 4] = [
    RequestKind::DateMove,
    RequestKind::MilestoneRemove,
    RequestKind::MakeInternal,
    RequestKind::ExtraRound,
];

#[test]
fn state_machine_table() {
    for kind in KINDS {
        for status in STATUSES {
            for d in [Decision::Approve, Decision::Decline] {
                let got = decide(status, kind, d, Some("Out of budget"));
                if status == ApprovalStatus::Pending {
                    let to = match d {
                        Decision::Approve => ApprovalStatus::Approved,
                        Decision::Decline => ApprovalStatus::Declined,
                    };
                    assert_eq!(got, Ok(to), "{kind:?} {status:?} {d:?}");
                } else {
                    assert_eq!(got, Err("already_decided"), "{kind:?} {status:?} {d:?}");
                }
            }
            let w = withdraw(status);
            if status == ApprovalStatus::Pending {
                assert_eq!(w, Ok(ApprovalStatus::Withdrawn));
            } else {
                assert_eq!(w, Err("already_decided"));
            }
        }
    }
    // D6: declining an extra round needs a reason; a blank one is none.
    for note in [None, Some(""), Some("   ")] {
        assert_eq!(
            decide(
                ApprovalStatus::Pending,
                RequestKind::ExtraRound,
                Decision::Decline,
                note
            ),
            Err("note_required")
        );
    }
    // Approving an extra round, or declining a date change, needs none.
    assert_eq!(
        decide(
            ApprovalStatus::Pending,
            RequestKind::ExtraRound,
            Decision::Approve,
            None
        ),
        Ok(ApprovalStatus::Approved)
    );
    assert_eq!(
        decide(
            ApprovalStatus::Pending,
            RequestKind::DateMove,
            Decision::Decline,
            None
        ),
        Ok(ApprovalStatus::Declined)
    );
    assert!(note_required(RequestKind::ExtraRound, Decision::Decline));
    assert!(!note_required(RequestKind::ExtraRound, Decision::Approve));
    for k in &KINDS[..3] {
        assert!(!note_required(*k, Decision::Decline));
    }
}

#[test]
fn decider_sides_and_caps() {
    for k in &KINDS[..3] {
        assert_eq!(decider_side(*k), Side::Client);
        assert_eq!(decider_cap(*k), Cap::DateChangeDecide);
    }
    assert_eq!(decider_side(RequestKind::ExtraRound), Side::Studio);
    assert_eq!(decider_cap(RequestKind::ExtraRound), Cap::ExtraRoundDecide);
    assert_eq!(RequestKind::from(ChangeKind::Move), RequestKind::DateMove);
    assert_eq!(
        RequestKind::from(ChangeKind::Remove),
        RequestKind::MilestoneRemove
    );
    assert_eq!(
        RequestKind::from(ChangeKind::MakeInternal),
        RequestKind::MakeInternal
    );
    for k in KINDS {
        assert_eq!(RequestKind::parse(k.as_str()), Some(k));
    }
    for s in STATUSES {
        assert_eq!(ApprovalStatus::parse(s.as_str()), Some(s));
    }
    assert_eq!(Decision::parse("decline"), Some(Decision::Decline));
}

#[test]
fn decider_ok_table() {
    for k in &KINDS[..3] {
        // The client decides in the portal, or the studio records the client's decision.
        assert_eq!(decider_ok(*k, Side::Client, false), Ok(()));
        assert_eq!(decider_ok(*k, Side::Studio, true), Ok(()));
        assert_eq!(
            decider_ok(*k, Side::Studio, false),
            Err("client_decision_unrecorded")
        );
        assert_eq!(
            decider_ok(*k, Side::Client, true),
            Err("client_decision_unrecorded")
        );
    }
    // An extra round is the studio's own decision.
    assert_eq!(
        decider_ok(RequestKind::ExtraRound, Side::Studio, false),
        Ok(())
    );
    assert_eq!(
        decider_ok(RequestKind::ExtraRound, Side::Studio, true),
        Err("client_decision_unrecorded")
    );
    assert_eq!(
        decider_ok(RequestKind::ExtraRound, Side::Client, false),
        Err("client_decision_unrecorded")
    );
}
