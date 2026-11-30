//! The one approval primitive (spec §11, Plan 4 D7): the state machine of a request the other
//! side decides, which side decides each kind, when a decision needs a note, and who may decide
//! (the client in the portal, or the studio recording the client's decision, Plan 3B).
//!
//! Date-change requests (decided by the client) and extra-round requests (decided by the
//! studio) both go through these functions; a later "priced change" kind joins here.

use crate::capability::Cap;
use crate::planning::{ChangeKind, text_enum};
use crate::principal::Side;

text_enum!(ApprovalStatus {
    Pending = "pending",
    Approved = "approved",
    Declined = "declined",
    Withdrawn = "withdrawn",
});
text_enum!(
    /// What a request asks for. The date kinds live in `date_change_requests`; extra rounds in
    /// `approval_requests`; `app.open_requests` shows both.
    RequestKind {
        DateMove = "date_move",
        MilestoneRemove = "milestone_remove",
        MakeInternal = "make_internal",
        ExtraRound = "extra_round",
    }
);
text_enum!(Decision { Approve = "approve", Decline = "decline" });

impl From<ChangeKind> for RequestKind {
    fn from(k: ChangeKind) -> Self {
        match k {
            ChangeKind::Move => RequestKind::DateMove,
            ChangeKind::Remove => RequestKind::MilestoneRemove,
            ChangeKind::MakeInternal => RequestKind::MakeInternal,
        }
    }
}

/// The side whose decision it is: the client for date changes, the studio for extra rounds.
pub fn decider_side(k: RequestKind) -> Side {
    match k {
        RequestKind::ExtraRound => Side::Studio,
        _ => Side::Client,
    }
}

/// The capability the deciding side needs (the studio's recorded date decisions need
/// `client_decision.record` instead, checked by the caller).
pub fn decider_cap(k: RequestKind) -> Cap {
    match k {
        RequestKind::ExtraRound => Cap::ExtraRoundDecide,
        _ => Cap::DateChangeDecide,
    }
}

/// D6: declining an extra round needs a reason (the client reads it).
pub fn note_required(k: RequestKind, d: Decision) -> bool {
    k == RequestKind::ExtraRound && d == Decision::Decline
}

/// Decide a request: `already_decided` unless it is pending; `note_required` when the kind
/// needs a reason and none (or a blank one) was given. The note's length is checked by the
/// caller (`review::validate_note`).
pub fn decide(
    status: ApprovalStatus,
    k: RequestKind,
    d: Decision,
    note: Option<&str>,
) -> Result<ApprovalStatus, &'static str> {
    if status != ApprovalStatus::Pending {
        return Err("already_decided");
    }
    if note_required(k, d) && note.is_none_or(|n| n.trim().is_empty()) {
        return Err("note_required");
    }
    Ok(match d {
        Decision::Approve => ApprovalStatus::Approved,
        Decision::Decline => ApprovalStatus::Declined,
    })
}

/// Who may decide (Plan 3B D7): a date kind is decided by a client without a record, or by the
/// studio with one (the client's decision recorded on their behalf); an extra round is the
/// studio's own decision, never recorded. Otherwise `client_decision_unrecorded`.
pub fn decider_ok(k: RequestKind, actor: Side, recorded: bool) -> Result<(), &'static str> {
    let ok = match (decider_side(k), actor) {
        (Side::Client, Side::Client) => !recorded,
        (Side::Client, Side::Studio) => recorded,
        (Side::Studio, Side::Studio) => !recorded,
        (Side::Studio, Side::Client) => false,
    };
    if ok {
        Ok(())
    } else {
        Err("client_decision_unrecorded")
    }
}

/// The asking side takes a pending request back.
pub fn withdraw(status: ApprovalStatus) -> Result<ApprovalStatus, &'static str> {
    if status == ApprovalStatus::Pending {
        Ok(ApprovalStatus::Withdrawn)
    } else {
        Err("already_decided")
    }
}

#[cfg(test)]
mod tests;
