//! "Needs you" (Plan 6 D2-D4): what waits on the client, who can act on it, and the order.
//!
//! One rule for the client's project page ("Your action"), the client home ("Needs you") and
//! Plan 7's reminders. Pure: the caller loads the live facts (`db::client_progress`) and passes
//! them in, so every decision here is unit-tested.
//!
//! - An item exists only while its source lists it: a sent plan, a pending date-change request,
//!   a review version waiting on the client. It ends through the client's own decision, a
//!   decision the studio records for them, a withdrawn request or an unshared version. There
//!   is no stored "done" flag.
//! - An archived project has no items.
//! - Keys are stable while the thing waits (Plan 7 contract): `confirm_plan:{project}:{version}`,
//!   `decide_date_change:{request}`, `review:{version}`. A review a Lead **reopened** after its
//!   version started waiting is a new item (gate C-1): `review:{version}:{reopen_epoch}`, where
//!   `reopen_epoch` is the reopen instant in Unix seconds; it waits since the reopen day (IST)
//!   and a due day older than that day is dropped. A review never reopened keeps
//!   `review:{version}`. Plan 7 reminders dedupe on these keys.
//! - Each item says whether the caller can open its link (`can_open`, gate C-2) and whether some
//!   active client member can finish it (`client_lead_present`, gate P-2).

use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::can::can;
use crate::capability::Cap;
use crate::ids::{DateChangeId, MilestoneId, ProjectId, VersionId};
use crate::notify::remind::{default_due, effective_due};
use crate::planning::{ChangeKind, PlanStatus, today_ist};
use crate::principal::{Principal, Side};
use crate::review::{ReviewState, SendMode, client_powers};
use crate::schedule::Calendar;

/// What an item asks of the client.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum NeedKind {
    ConfirmPlan,
    DecideDateChange,
    Review,
}

impl NeedKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NeedKind::ConfirmPlan => "confirm_plan",
            NeedKind::DecideDateChange => "decide_date_change",
            NeedKind::Review => "review",
        }
    }

    /// The within-project rank (D4): the plan first (it blocks approving date changes), then
    /// date changes, then reviews.
    fn rank(self) -> u8 {
        match self {
            NeedKind::ConfirmPlan => 0,
            NeedKind::DecideDateChange => 1,
            NeedKind::Review => 2,
        }
    }
}

/// A plan the client was sent and has not confirmed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanWaiting {
    /// The snapshot version the client confirms.
    pub version: i32,
    /// The IST day it was sent.
    pub sent_on: NaiveDate,
    /// When the client's confirmation is due ([`client_due_on`]).
    pub due_on: NaiveDate,
    /// A plan was confirmed before: this is an update to it.
    pub update: bool,
}

/// A pending date-change request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangeWaiting {
    pub request: DateChangeId,
    pub milestone_name: String,
    pub kind: ChangeKind,
    pub from: NaiveDate,
    /// Moves only.
    pub to: Option<NaiveDate>,
    pub requested_at: DateTime<Utc>,
    /// The IST day of `requested_at`.
    pub requested_on: NaiveDate,
    /// When the client's decision is due ([`client_due_on`]).
    pub due_on: NaiveDate,
}

/// A review version waiting on the client's feedback or approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewWaiting {
    pub milestone: MilestoneId,
    pub milestone_name: String,
    pub position: i32,
    pub version: VersionId,
    pub client_number: Option<i32>,
    /// The IST day the version started waiting (first shared).
    pub since_on: NaiveDate,
    /// When the client's feedback is due (D20). The client is never told it is late.
    pub due_on: Option<NaiveDate>,
    /// Draft comments of the client's team on the version.
    pub drafts: u32,
    /// When a Lead reopened the review, if that happened after this version started waiting
    /// (gate C-1): the item is then a new one (see the module docs for the key).
    pub reopened_at: Option<DateTime<Utc>>,
}

/// Everything that waits on the client in one project, from live state only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedsFacts {
    pub project: ProjectId,
    pub project_name: String,
    pub archived: bool,
    pub send_mode: SendMode,
    pub plan: Option<PlanWaiting>,
    pub changes: Vec<ChangeWaiting>,
    pub reviews: Vec<ReviewWaiting>,
    /// Every capability some **active** client member of the project holds through their
    /// project role (gate P-2): whether anyone at the client can finish an item.
    pub member_caps: Vec<Cap>,
    /// The project is paused (0126): what waits stays listed, and nothing of it is due.
    pub on_hold: bool,
}

/// Whether the project's plan waits for the client: the project's plan is Sent and the newest
/// snapshot the client has is the sent one (a Draft or Confirmed plan asks nothing).
pub fn plan_waits(project_plan: PlanStatus, snapshot_status: &str) -> bool {
    project_plan == PlanStatus::Sent && snapshot_status == PlanStatus::Sent.as_str()
}

/// Whether a date-change request waits for the client: only a pending one (approved, declined,
/// recorded and withdrawn requests ask nothing).
pub fn change_waits(status: &str) -> bool {
    status == "pending"
}

/// The version a review waits on: the milestone's current review version while its state is
/// `with_client` (with the studio, an extra round pending, approved or not shared ask nothing
/// of the client).
pub fn review_waits(state: ReviewState, current: Option<VersionId>) -> Option<VersionId> {
    if state == ReviewState::WithClient {
        current
    } else {
        None
    }
}

/// What the caller can do about this project's items (D3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NeedPowers {
    pub confirm_plan: bool,
    pub decide_change: bool,
    pub comment: bool,
    pub send: bool,
    pub approve: bool,
    /// May view shared versions (`version.view_shared`): a review item's link opens (C-2).
    pub open_review: bool,
}

/// The caller's powers on `project`, from their capabilities through [`can`]. Studio people
/// have none (the studio records decisions through its own flows). Unlike
/// `review::client_powers`, a preview is **not** blanked: an Admin previewing a client person
/// sees exactly that person's items and powers (D1); every write stays refused by the API.
pub fn powers_of(p: &Principal, project: ProjectId, mode: SendMode) -> NeedPowers {
    if p.side != Side::Client {
        return NeedPowers::default();
    }
    // The person's own view: `can` refuses every mutating capability inside a preview, so ask
    // it about the person, not the preview session.
    let mut person = p.clone();
    person.preview_of = None;
    let has = |cap| can(&person, cap, Some(project));
    // SPEC-14: who may comment, send and approve is the review's one rule.
    let review = client_powers(&person, project, mode);
    NeedPowers {
        confirm_plan: has(Cap::PlanConfirm),
        decide_change: has(Cap::DateChangeDecide),
        comment: review.comment,
        send: review.send,
        approve: review.approve,
        open_review: has(Cap::VersionViewShared),
    }
}

/// The kind-specific part of an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NeedDetail {
    Plan {
        version: i32,
        update: bool,
    },
    Change {
        milestone_name: String,
        kind: ChangeKind,
        from: NaiveDate,
        to: Option<NaiveDate>,
    },
    Review {
        milestone_name: String,
        version: VersionId,
        client_number: Option<i32>,
    },
}

/// One thing waiting on the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Need {
    /// Stable while the thing waits; gone when it is done or recorded.
    pub key: String,
    pub kind: NeedKind,
    pub project: ProjectId,
    pub project_name: String,
    /// The plan: the project id; a date change: the request id; a review: the version id.
    pub subject: Uuid,
    /// The IST day it started waiting.
    pub since_on: NaiveDate,
    /// When it is due ([`client_due_on`], SPEC-3): a review's feedback day; a sent plan or a
    /// date-change request two working days after it was sent.
    pub due_on: Option<NaiveDate>,
    /// The caller can do something about it here.
    pub can_act: bool,
    /// The caller can finish it here (Plan 7 reminds only people who can).
    pub can_finish: bool,
    /// A date change while the plan waits: approving it waits for the plan (declining does not).
    pub blocked_by_plan: bool,
    /// Draft comments waiting to be sent: only for people who can send.
    pub drafts: Option<u32>,
    /// The caller can open where the item leads (C-2): a review needs `version.view_shared`;
    /// the plan and date changes are on the project page.
    pub can_open: bool,
    /// Some active client member can finish it (P-2, [`required_caps`]); when not, the studio
    /// waits to hear from the client's team.
    pub client_lead_present: bool,
    /// The project is on hold (0126): no due day, no rush.
    pub on_hold: bool,
    pub detail: NeedDetail,
}

impl Need {
    /// The day it is most urgent by (D4): the due day, or else the day it started waiting.
    pub fn urgency_on(&self) -> NaiveDate {
        self.due_on.unwrap_or(self.since_on)
    }
}

/// The items of one project for a caller with `powers`, in the within-project order (D4): the
/// plan first, then date changes by when they were asked, then reviews by due day (none last),
/// then plan position. Empty for an archived project.
pub fn needs(f: &NeedsFacts, powers: NeedPowers) -> Vec<Need> {
    if f.archived {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(1 + f.changes.len() + f.reviews.len());
    let present = |kind| {
        required_caps(kind, f.send_mode)
            .iter()
            .any(|c| f.member_caps.contains(c))
    };
    if let Some(plan) = &f.plan {
        out.push(Need {
            key: format!("confirm_plan:{}:{}", f.project, plan.version),
            kind: NeedKind::ConfirmPlan,
            project: f.project,
            project_name: f.project_name.clone(),
            subject: f.project.as_uuid(),
            since_on: plan.sent_on,
            due_on: Some(plan.due_on),
            can_act: powers.confirm_plan,
            can_finish: powers.confirm_plan,
            blocked_by_plan: false,
            drafts: None,
            can_open: true,
            client_lead_present: present(NeedKind::ConfirmPlan),
            on_hold: f.on_hold,
            detail: NeedDetail::Plan {
                version: plan.version,
                update: plan.update,
            },
        });
    }
    let mut changes: Vec<&ChangeWaiting> = f.changes.iter().collect();
    changes.sort_by_key(|c| (c.requested_at, c.request));
    for c in changes {
        out.push(Need {
            key: format!("decide_date_change:{}", c.request),
            kind: NeedKind::DecideDateChange,
            project: f.project,
            project_name: f.project_name.clone(),
            subject: c.request.as_uuid(),
            since_on: c.requested_on,
            due_on: Some(c.due_on),
            can_act: powers.decide_change,
            can_finish: powers.decide_change,
            blocked_by_plan: f.plan.is_some(),
            drafts: None,
            can_open: true,
            client_lead_present: present(NeedKind::DecideDateChange),
            on_hold: f.on_hold,
            detail: NeedDetail::Change {
                milestone_name: c.milestone_name.clone(),
                kind: c.kind,
                from: c.from,
                to: c.to,
            },
        });
    }
    let mut reviews: Vec<&ReviewWaiting> = f.reviews.iter().collect();
    // Due day first, none last; then plan position.
    reviews.sort_by_key(|r| (r.due_on.is_none(), r.due_on, r.position, r.version));
    for r in reviews {
        // C-1: a reopened review is a new item from the reopen day.
        let (key, since_on, due_on) = match r.reopened_at {
            Some(at) => {
                let day = today_ist(at);
                (
                    format!("review:{}:{}", r.version, at.timestamp()),
                    day,
                    r.due_on.filter(|due| *due >= day),
                )
            }
            None => (format!("review:{}", r.version), r.since_on, r.due_on),
        };
        out.push(Need {
            key,
            kind: NeedKind::Review,
            project: f.project,
            project_name: f.project_name.clone(),
            subject: r.version.as_uuid(),
            since_on,
            due_on,
            can_act: powers.comment || powers.send || powers.approve,
            can_finish: powers.send || powers.approve,
            blocked_by_plan: false,
            drafts: powers.send.then_some(r.drafts),
            can_open: powers.open_review,
            client_lead_present: present(NeedKind::Review),
            on_hold: f.on_hold,
            detail: NeedDetail::Review {
                milestone_name: r.milestone_name.clone(),
                version: r.version,
                client_number: r.client_number,
            },
        });
    }
    if f.on_hold {
        // The clock stopped: nothing is due, and nothing is late.
        for n in &mut out {
            n.due_on = None;
        }
    }
    out
}

/// SPEC-3 (coordinator ruling): the one due-day rule of what waits on the client, used by
/// Needs-you, the project page and Projects home (`turn_due_on`), the digest and the reminders.
/// A review is due on its feedback day (`versions.feedback_due_on`, D20); a sent plan and a
/// date-change request (and a review without a feedback day) are due
/// [`crate::notify::remind::DEFAULT_DUE_WORKING_DAYS`] working days after the IST day they
/// started waiting, on the studio's live calendar. A feedback day that is not a working day is
/// the next working day for every reader (NOTIFY-11).
pub fn client_due_on(
    kind: NeedKind,
    since_on: NaiveDate,
    feedback_due: Option<NaiveDate>,
    cal: &Calendar,
) -> NaiveDate {
    match (kind, feedback_due) {
        (NeedKind::Review, Some(due)) => effective_due(due, cal),
        _ => default_due(since_on, cal),
    }
}

/// When a review the client holds is due: [`client_due_on`], counting a reopen. A review a Lead
/// reopened (`reopened_at`, only when after the version was put in front of the client, gate
/// C-1) waits since the reopen day and an older feedback day is dropped.
pub fn review_due_on(
    opened_on: NaiveDate,
    feedback_due: Option<NaiveDate>,
    reopened_at: Option<DateTime<Utc>>,
    cal: &Calendar,
) -> NaiveDate {
    match reopened_at.map(today_ist) {
        Some(day) => client_due_on(
            NeedKind::Review,
            day,
            feedback_due.filter(|due| *due >= day),
            cal,
        ),
        None => client_due_on(NeedKind::Review, opened_on, feedback_due, cal),
    }
}

/// The order across projects (D4, the home): by [`Need::urgency_on`], then project name (and
/// id, for two projects of one name), then the within-project order of [`needs`]. Pass the
/// concatenated output of [`needs`]: the within-project order is kept by kind and the
/// (stable) order it already has.
pub fn sort_needs(items: &mut [Need]) {
    items.sort_by(|a, b| {
        a.urgency_on()
            .cmp(&b.urgency_on())
            .then_with(|| a.project_name.cmp(&b.project_name))
            .then_with(|| a.project.cmp(&b.project))
            .then_with(|| a.kind.rank().cmp(&b.kind.rank()))
    });
}

/// Who can **finish** an item of `kind` on a project in `mode`: Plan 7 reminds the active
/// client members holding any of these (when there are none, the studio records it and no
/// client reminder is sent).
pub fn required_caps(kind: NeedKind, mode: SendMode) -> &'static [Cap] {
    match (kind, mode) {
        (NeedKind::ConfirmPlan, _) => &[Cap::PlanConfirm],
        (NeedKind::DecideDateChange, _) => &[Cap::DateChangeDecide],
        (NeedKind::Review, SendMode::ClientLeadOnly) => &[Cap::VersionApprove, Cap::FeedbackSend],
        (NeedKind::Review, SendMode::AnyMember) => {
            &[Cap::VersionApprove, Cap::FeedbackSend, Cap::CommentCreate]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{RoleId, StudioId, UserId};
    use crate::principal::{ProjectScope, RoleGrant};
    use chrono::TimeZone;
    use std::collections::HashMap;

    fn d(month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, month, day).unwrap()
    }

    fn at(month: u32, day: u32, hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, month, day, hour, 0, 0).unwrap()
    }

    fn change(month: u32, day: u32, hour: u32) -> ChangeWaiting {
        ChangeWaiting {
            request: DateChangeId::new(),
            milestone_name: "Final delivery".into(),
            kind: ChangeKind::Move,
            from: d(12, 15),
            to: Some(d(12, 22)),
            requested_at: at(month, day, hour),
            requested_on: d(month, day),
            due_on: d(month, day) + chrono::Duration::days(2),
        }
    }

    fn review(position: i32, due: Option<NaiveDate>) -> ReviewWaiting {
        ReviewWaiting {
            milestone: MilestoneId::new(),
            milestone_name: format!("Review {position}"),
            position,
            version: VersionId::new(),
            client_number: Some(2),
            since_on: d(12, 1),
            due_on: due,
            drafts: 3,
            reopened_at: None,
        }
    }

    fn facts(name: &str) -> NeedsFacts {
        NeedsFacts {
            project: ProjectId::new(),
            project_name: name.into(),
            archived: false,
            send_mode: SendMode::AnyMember,
            plan: None,
            changes: Vec::new(),
            reviews: Vec::new(),
            member_caps: Vec::new(),
            on_hold: false,
        }
    }

    fn all() -> NeedPowers {
        NeedPowers {
            confirm_plan: true,
            decide_change: true,
            comment: true,
            send: true,
            approve: true,
            open_review: true,
        }
    }

    #[test]
    fn on_hold_everything_stays_listed_and_nothing_is_due() {
        let mut f = facts("Lumen film");
        f.plan = Some(plan());
        assert!(needs(&f, all())[0].due_on.is_some());
        f.on_hold = true;
        let n = needs(&f, all());
        assert_eq!(n.len(), 1);
        assert!(n[0].on_hold && n[0].due_on.is_none());
    }

    fn plan() -> PlanWaiting {
        PlanWaiting {
            version: 2,
            sent_on: d(12, 1),
            due_on: d(12, 3),
            update: true,
        }
    }

    #[test]
    fn plan_sent_is_an_item_confirmed_is_not() {
        assert!(plan_waits(PlanStatus::Sent, "sent"));
        assert!(!plan_waits(PlanStatus::Confirmed, "confirmed"));
        assert!(
            !plan_waits(PlanStatus::Draft, "sent"),
            "a reopened plan asks nothing"
        );
        assert!(!plan_waits(PlanStatus::Sent, "confirmed"));
        let mut f = facts("Alpha");
        assert!(needs(&f, all()).is_empty());
        f.plan = Some(plan());
        let items = needs(&f, all());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, NeedKind::ConfirmPlan);
        assert_eq!(items[0].subject, f.project.as_uuid());
        assert_eq!(items[0].since_on, d(12, 1));
        // SPEC-3: the plan's due day (two working days after it was sent).
        assert_eq!(items[0].due_on, Some(d(12, 3)));
        assert_eq!(
            items[0].detail,
            NeedDetail::Plan {
                version: 2,
                update: true
            }
        );
    }

    #[test]
    fn pending_changes_only() {
        assert!(change_waits("pending"));
        for s in ["approved", "declined", "withdrawn"] {
            assert!(!change_waits(s), "{s}");
        }
        let mut f = facts("Alpha");
        let c = change(12, 1, 9);
        f.changes.push(c.clone());
        let items = needs(&f, all());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, NeedKind::DecideDateChange);
        assert_eq!(items[0].subject, c.request.as_uuid());
        assert_eq!(items[0].since_on, d(12, 1));
        assert_eq!(items[0].due_on, Some(c.due_on));
    }

    #[test]
    fn review_items_only_with_client_and_shared() {
        let v = VersionId::new();
        assert_eq!(review_waits(ReviewState::WithClient, Some(v)), Some(v));
        assert_eq!(review_waits(ReviewState::WithClient, None), None);
        for s in [
            ReviewState::NotShared,
            ReviewState::WithStudio,
            ReviewState::ExtraPending,
            ReviewState::Approved,
        ] {
            assert_eq!(review_waits(s, Some(v)), None, "{s:?}");
        }
        let mut f = facts("Alpha");
        let r = review(1, Some(d(12, 3)));
        f.reviews.push(r.clone());
        let items = needs(&f, all());
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, NeedKind::Review);
        assert_eq!(items[0].subject, r.version.as_uuid());
        assert_eq!(items[0].due_on, Some(d(12, 3)));
    }

    #[test]
    fn archived_has_no_items() {
        let mut f = facts("Delta");
        f.plan = Some(plan());
        f.changes.push(change(12, 1, 9));
        f.reviews.push(review(1, None));
        assert_eq!(needs(&f, all()).len(), 3);
        f.archived = true;
        assert!(needs(&f, all()).is_empty());
    }

    fn grant(caps: &[Cap]) -> RoleGrant {
        RoleGrant {
            role_id: RoleId::new(),
            caps: caps.iter().copied().collect(),
            scope: ProjectScope::Assigned,
        }
    }

    fn client(project: ProjectId, caps: &[Cap]) -> Principal {
        Principal {
            user_id: UserId::new(),
            studio_id: StudioId::new(),
            side: Side::Client,
            studio_role: None,
            memberships: HashMap::from([(project, grant(caps))]),
            preview_of: None,
            sales_role: None,
        }
    }

    const LEAD: &[Cap] = &[
        Cap::ProjectView,
        Cap::VersionViewShared,
        Cap::CommentCreate,
        Cap::FeedbackSend,
        Cap::VersionApprove,
        Cap::PlanConfirm,
        Cap::DateChangeDecide,
        Cap::ExtraRoundRequest,
    ];
    const REVIEWER: &[Cap] = &[Cap::ProjectView, Cap::VersionViewShared, Cap::CommentCreate];

    /// `(can_act, can_finish)` per kind, in the order plan, change, review.
    fn table(p: &Principal, project: ProjectId, mode: SendMode) -> Vec<(bool, bool)> {
        let mut f = facts("Alpha");
        f.project = project;
        f.send_mode = mode;
        f.plan = Some(plan());
        f.changes.push(change(12, 1, 9));
        f.reviews.push(review(1, None));
        needs(&f, powers_of(p, project, mode))
            .iter()
            .map(|n| (n.can_act, n.can_finish))
            .collect()
    }

    #[test]
    fn powers_table() {
        let project = ProjectId::new();
        let lead = client(project, LEAD);
        let reviewer = client(project, REVIEWER);
        let none = client(project, &[Cap::ProjectView]);
        for mode in [SendMode::AnyMember, SendMode::ClientLeadOnly] {
            assert_eq!(
                table(&lead, project, mode),
                vec![(true, true), (true, true), (true, true)],
                "lead {mode:?}"
            );
            assert_eq!(
                table(&none, project, mode),
                vec![(false, false), (false, false), (false, false)],
                "none {mode:?}"
            );
        }
        // A reviewer comments; in any_member mode a commenter can also send (D2/D3, Plan 4).
        assert_eq!(
            table(&reviewer, project, SendMode::AnyMember),
            vec![(false, false), (false, false), (true, true)]
        );
        assert_eq!(
            table(&reviewer, project, SendMode::ClientLeadOnly),
            vec![(false, false), (false, false), (true, false)]
        );
        // Powers are per project: the lead of one project is nobody on another.
        let other = ProjectId::new();
        assert_eq!(
            powers_of(&lead, other, SendMode::AnyMember),
            NeedPowers::default()
        );
        // Studio people have no client powers, even holding comment.create.
        let mut studio = client(project, LEAD);
        studio.side = Side::Studio;
        studio.studio_role = Some(RoleGrant {
            scope: ProjectScope::All,
            ..grant(&[Cap::ProjectView, Cap::CommentCreate])
        });
        assert_eq!(
            powers_of(&studio, project, SendMode::AnyMember),
            NeedPowers::default()
        );
    }

    #[test]
    fn preview_is_not_blanked() {
        let project = ProjectId::new();
        let mut lead = client(project, LEAD);
        let own = powers_of(&lead, project, SendMode::AnyMember);
        lead.preview_of = Some(UserId::new());
        assert_eq!(powers_of(&lead, project, SendMode::AnyMember), own);
        assert!(own.confirm_plan && own.approve);
    }

    #[test]
    fn drafts_only_for_senders() {
        let mut f = facts("Alpha");
        f.reviews.push(review(1, None));
        let sender = needs(&f, all());
        assert_eq!(sender[0].drafts, Some(3));
        let commenter = needs(
            &f,
            NeedPowers {
                comment: true,
                ..NeedPowers::default()
            },
        );
        assert_eq!(commenter[0].drafts, None);
        let approver = needs(
            &f,
            NeedPowers {
                approve: true,
                ..NeedPowers::default()
            },
        );
        assert_eq!(approver[0].drafts, None);
    }

    #[test]
    fn date_change_blocked_while_plan_sent() {
        let mut f = facts("Alpha");
        f.changes.push(change(12, 1, 9));
        assert!(!needs(&f, all())[0].blocked_by_plan);
        f.plan = Some(plan());
        let items = needs(&f, all());
        assert!(!items[0].blocked_by_plan, "the plan itself is not blocked");
        assert!(items[1].blocked_by_plan);
    }

    #[test]
    fn order_within_project() {
        let mut f = facts("Alpha");
        let late_change = change(12, 2, 9);
        let early_change = change(11, 28, 9);
        let undated = review(0, None);
        let due_later = review(1, Some(d(12, 9)));
        let due_sooner = review(5, Some(d(12, 3)));
        let same_due_first = review(2, Some(d(12, 9)));
        f.changes = vec![late_change.clone(), early_change.clone()];
        f.reviews = vec![
            undated.clone(),
            due_later.clone(),
            due_sooner.clone(),
            same_due_first.clone(),
        ];
        f.plan = Some(plan());
        let keys: Vec<String> = needs(&f, all()).into_iter().map(|n| n.key).collect();
        assert_eq!(
            keys,
            vec![
                format!("confirm_plan:{}:2", f.project),
                format!("decide_date_change:{}", early_change.request),
                format!("decide_date_change:{}", late_change.request),
                format!("review:{}", due_sooner.version),
                format!("review:{}", due_later.version),
                format!("review:{}", same_due_first.version),
                format!("review:{}", undated.version),
            ]
        );
    }

    #[test]
    fn sort_needs_across_projects() {
        let mut a = facts("Alpha");
        let mut b = facts("Beta");
        let mut c = facts("Charlie");
        // By due day (SPEC-3). Alpha: plan sent 1 Dec (due 3 Dec), review due 9 Dec.
        a.plan = Some(plan());
        a.reviews.push(review(1, Some(d(12, 9))));
        // Beta: a change asked 28 Nov (due 30 Nov).
        b.changes.push(change(11, 28, 9));
        // Charlie: plan sent 1 Dec too (ties with Alpha's plan: name decides), review due 2 Dec
        // (before both plans).
        c.plan = Some(plan());
        c.reviews.push(review(1, Some(d(12, 2))));
        let mut items: Vec<Need> = [&c, &b, &a].iter().flat_map(|f| needs(f, all())).collect();
        sort_needs(&mut items);
        let got: Vec<(&str, NeedKind)> = items
            .iter()
            .map(|n| (n.project_name.as_str(), n.kind))
            .collect();
        assert_eq!(
            got,
            vec![
                ("Beta", NeedKind::DecideDateChange),
                ("Charlie", NeedKind::Review),
                ("Alpha", NeedKind::ConfirmPlan),
                ("Charlie", NeedKind::ConfirmPlan),
                ("Alpha", NeedKind::Review),
            ]
        );
        // Within one project and one day, the within-project order holds.
        let mut f = facts("Alpha");
        f.plan = Some(plan());
        f.changes.push(change(12, 1, 9));
        f.changes.push(change(12, 1, 8));
        let expected: Vec<String> = needs(&f, all()).into_iter().map(|n| n.key).collect();
        let mut items = needs(&f, all());
        items.reverse();
        // Reversed input: the plan still leads; changes of one day keep their input order.
        sort_needs(&mut items);
        assert_eq!(items[0].key, expected[0]);
    }

    #[test]
    fn required_caps_by_kind_and_mode() {
        for mode in [SendMode::AnyMember, SendMode::ClientLeadOnly] {
            assert_eq!(
                required_caps(NeedKind::ConfirmPlan, mode),
                &[Cap::PlanConfirm]
            );
            assert_eq!(
                required_caps(NeedKind::DecideDateChange, mode),
                &[Cap::DateChangeDecide]
            );
        }
        assert_eq!(
            required_caps(NeedKind::Review, SendMode::ClientLeadOnly),
            &[Cap::VersionApprove, Cap::FeedbackSend]
        );
        assert_eq!(
            required_caps(NeedKind::Review, SendMode::AnyMember),
            &[Cap::VersionApprove, Cap::FeedbackSend, Cap::CommentCreate]
        );
        // Whoever holds one of them can finish the item (the two rules agree).
        let project = ProjectId::new();
        for mode in [SendMode::AnyMember, SendMode::ClientLeadOnly] {
            for kind in [
                NeedKind::ConfirmPlan,
                NeedKind::DecideDateChange,
                NeedKind::Review,
            ] {
                for &cap in required_caps(kind, mode) {
                    let p = client(project, &[Cap::ProjectView, cap]);
                    let mut f = facts("Alpha");
                    f.project = project;
                    f.send_mode = mode;
                    match kind {
                        NeedKind::ConfirmPlan => f.plan = Some(plan()),
                        NeedKind::DecideDateChange => f.changes.push(change(12, 1, 9)),
                        NeedKind::Review => f.reviews.push(review(1, None)),
                    }
                    let items = needs(&f, powers_of(&p, project, mode));
                    assert!(items[0].can_finish, "{kind:?} {mode:?} {cap:?}");
                }
            }
        }
    }

    /// C-1 (gate ruling): a reopened review is a new item for Plan 7: its key carries the reopen
    /// instant, it waits since the reopen day (IST), and a due day older than that is dropped.
    #[test]
    fn reopened_review_is_a_new_item() {
        let mut f = facts("Alpha");
        let mut r = review(1, Some(d(12, 3)));
        f.reviews.push(r.clone());
        let plain = needs(&f, all());
        assert_eq!(
            plain[0].key,
            format!("review:{}", r.version),
            "never reopened"
        );
        assert_eq!(plain[0].since_on, d(12, 1));
        // Reopened at 20:00 UTC on 5 Dec = 01:30 IST on 6 Dec.
        let at = Utc.with_ymd_and_hms(2026, 12, 5, 20, 0, 0).unwrap();
        r.reopened_at = Some(at);
        f.reviews = vec![r.clone()];
        let item = &needs(&f, all())[0];
        assert_eq!(item.key, format!("review:{}:{}", r.version, at.timestamp()));
        assert_eq!(item.since_on, d(12, 6), "the reopen day in IST");
        assert_eq!(item.due_on, None, "a due day before the reopen is dropped");
        // A due day on or after the reopen day stays.
        for due in [d(12, 6), d(12, 9)] {
            r.due_on = Some(due);
            f.reviews = vec![r.clone()];
            assert_eq!(needs(&f, all())[0].due_on, Some(due));
        }
        // The key does not depend on the caller either.
        assert_eq!(
            needs(&f, NeedPowers::default())[0].key,
            needs(&f, all())[0].key
        );
    }

    /// C-2: a review item opens only for people who may view shared versions; the plan and
    /// date changes live on the project page, which every caller here can open.
    #[test]
    fn can_open_follows_view_shared() {
        let mut f = facts("Alpha");
        f.plan = Some(plan());
        f.changes.push(change(12, 1, 9));
        f.reviews.push(review(1, None));
        let opens =
            |p: NeedPowers| -> Vec<bool> { needs(&f, p).iter().map(|n| n.can_open).collect() };
        assert_eq!(opens(all()), vec![true, true, true]);
        assert_eq!(opens(NeedPowers::default()), vec![true, true, false]);
        let project = ProjectId::new();
        let blind = client(project, &[Cap::ProjectView, Cap::FeedbackSend]);
        assert!(!powers_of(&blind, project, SendMode::AnyMember).open_review);
        assert!(powers_of(&client(project, LEAD), project, SendMode::AnyMember).open_review);
        // A preview opens what the person opens.
        let mut preview = client(project, REVIEWER);
        preview.preview_of = Some(UserId::new());
        assert!(powers_of(&preview, project, SendMode::AnyMember).open_review);
    }

    /// P-2: whether some active client member can finish the item (`required_caps`).
    #[test]
    fn client_lead_present_per_item() {
        let mut f = facts("Alpha");
        f.plan = Some(plan());
        f.changes.push(change(12, 1, 9));
        f.reviews.push(review(1, None));
        let present = |f: &NeedsFacts| -> Vec<bool> {
            needs(f, NeedPowers::default())
                .iter()
                .map(|n| n.client_lead_present)
                .collect()
        };
        assert_eq!(
            present(&f),
            vec![false, false, false],
            "nobody at the client"
        );
        f.member_caps = vec![Cap::PlanConfirm];
        assert_eq!(present(&f), vec![true, false, false]);
        f.member_caps = vec![Cap::ProjectView, Cap::CommentCreate];
        f.send_mode = SendMode::AnyMember;
        assert_eq!(present(&f), vec![false, false, true], "any member sends");
        f.send_mode = SendMode::ClientLeadOnly;
        assert_eq!(
            present(&f),
            vec![false, false, false],
            "a commenter cannot send"
        );
        f.member_caps = LEAD.to_vec();
        assert_eq!(present(&f), vec![true, true, true]);
    }

    #[test]
    fn keys_are_stable() {
        let mut f = facts("Alpha");
        f.plan = Some(plan());
        f.changes.push(change(12, 1, 9));
        f.reviews.push(review(1, Some(d(12, 3))));
        let first: Vec<String> = needs(&f, all()).into_iter().map(|n| n.key).collect();
        let again: Vec<String> = needs(&f.clone(), NeedPowers::default())
            .into_iter()
            .map(|n| n.key)
            .collect();
        assert_eq!(first, again, "keys do not depend on the caller");
        assert!(first[0].starts_with("confirm_plan:"));
        assert!(first[1].starts_with("decide_date_change:"));
        assert!(first[2].starts_with("review:"));
        // A new plan version is a new item.
        f.plan = Some(PlanWaiting {
            version: 3,
            ..plan()
        });
        assert_ne!(needs(&f, all())[0].key, first[0]);
    }

    /// SPEC-3: one due-day rule. A plan or date change is due two working days after it was
    /// sent (the reminders' rule), a review on its feedback day; Needs-you carries that day.
    #[test]
    fn needs_you_due_matches_reminders() {
        use chrono::Weekday;
        let mon_fri = [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
        ];
        let holidays = [d(12, 2)];
        let cal = Calendar {
            weekdays: &mon_fri,
            holidays: &holidays,
        };
        // Sent Tue 1 Dec, Wed 2 a holiday: due Fri 4 (as the reminders count it).
        for kind in [NeedKind::ConfirmPlan, NeedKind::DecideDateChange] {
            assert_eq!(client_due_on(kind, d(12, 1), None, &cal), d(12, 4));
            assert_eq!(
                client_due_on(kind, d(12, 1), None, &cal),
                crate::notify::remind::default_due(d(12, 1), &cal)
            );
            // A feedback day belongs to reviews only.
            assert_eq!(
                client_due_on(kind, d(12, 1), Some(d(12, 9)), &cal),
                d(12, 4)
            );
        }
        // Sent Thu 3: Fri 4, then Mon 7.
        assert_eq!(
            client_due_on(NeedKind::ConfirmPlan, d(12, 3), None, &cal),
            d(12, 7)
        );
        assert_eq!(
            client_due_on(NeedKind::Review, d(12, 1), Some(d(12, 9)), &cal),
            d(12, 9)
        );
        assert_eq!(
            client_due_on(NeedKind::Review, d(12, 1), None, &cal),
            d(12, 4)
        );
        // A feedback day on a day off is the next working day, as the reminders count it.
        assert_eq!(
            client_due_on(NeedKind::Review, d(12, 1), Some(d(12, 5)), &cal),
            d(12, 7)
        );
        // Reopened Mon 7 Dec: the older feedback day is dropped, a later one stays.
        for (due, want) in [(d(12, 4), d(12, 9)), (d(12, 11), d(12, 11))] {
            assert_eq!(
                review_due_on(d(12, 1), Some(due), Some(at(12, 7, 5)), &cal),
                want
            );
        }

        let mut f = facts("Kestrel");
        f.plan = Some(plan());
        f.changes = vec![change(12, 1, 6)];
        let items = needs(&f, all());
        assert_eq!(items[0].kind, NeedKind::ConfirmPlan);
        assert_eq!(items[0].due_on, Some(d(12, 3)));
        assert_eq!(items[1].kind, NeedKind::DecideDateChange);
        assert_eq!(items[1].due_on, Some(d(12, 3)));
    }

    /// SPEC-14: Needs-you's comment, send and approve powers are the review's own rule
    /// (`review::client_powers`), for every capability mix and send mode.
    #[test]
    fn needs_powers_follow_the_review_rule() {
        let caps = [
            Cap::ProjectView,
            Cap::CommentCreate,
            Cap::FeedbackSend,
            Cap::VersionApprove,
            Cap::ExtraRoundRequest,
        ];
        let project = ProjectId::new();
        for mask in 0u32..(1 << caps.len()) {
            let held: Vec<Cap> = caps
                .iter()
                .enumerate()
                .filter(|(i, _)| mask & (1 << i) != 0)
                .map(|(_, c)| *c)
                .collect();
            let p = client(project, &held);
            for mode in [SendMode::AnyMember, SendMode::ClientLeadOnly] {
                let n = powers_of(&p, project, mode);
                let r = client_powers(&p, project, mode);
                assert_eq!(
                    (n.comment, n.send, n.approve),
                    (r.comment, r.send, r.approve)
                );
            }
        }
    }
}
