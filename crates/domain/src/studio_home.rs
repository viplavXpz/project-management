//! The studio's list of things to do (UX redesign, spec 5 "Studio home").
//!
//! One row per **thing**, never per project: a project can need the studio twice and wait on its
//! client at the same time, which the single [`crate::planning::turn`] cannot say. The items are
//! built once, in `db::studio_home`, and read by the studio home, the project page and the daily
//! summary, so the three cannot disagree. What an item says is data; each reader words it.
//!
//! Studio only: nothing here ever goes to a client.

use chrono::NaiveDate;
use serde::Serialize;
use uuid::Uuid;

use crate::needs_you::NeedKind;
use crate::notify::remind::effective_due;
use crate::planning::{ChangeKind, Health, MilestoneFacts, MilestoneKind, Stage, WorkStatus};
use crate::schedule::Calendar;
use crate::urgency::Urgency;

/// What a row is about. The last three wait on the client; the others need the studio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StudioItemKind {
    /// An agreed date passed and the work is still the studio's.
    LateWork,
    /// The client said something in the plan does not work (slice S3 fills these).
    PlanQuestion,
    /// The client asked for a round past the limit: say yes or no.
    ExtraRound,
    /// Sent client comments nobody is working on.
    UnassignedFeedback,
    /// A version whose files are ready and that the client has not been given.
    VersionReadyToShare,
    /// UX 10.5: a client review starts soon (or has started) and nobody is on it.
    NobodyOnIt,
    /// The client answered late and nobody decided what that does to the dates.
    ClientLate,
    /// The plan, or a change to it, was not sent to the client.
    PlanNotSent,
    /// Something waits for the client and nobody who can answer it has signed in yet.
    ClientNotSignedIn,
    DoubleBooking,
    /// Delivered, and still in the list of running projects.
    DeliveredArchive,
    /// The client has a plan to confirm.
    ConfirmPlan,
    /// The client has a date change to answer.
    DecideDateChange,
    /// The client has a version to look at.
    Review,
}

impl From<NeedKind> for StudioItemKind {
    fn from(k: NeedKind) -> Self {
        match k {
            NeedKind::ConfirmPlan => StudioItemKind::ConfirmPlan,
            NeedKind::DecideDateChange => StudioItemKind::DecideDateChange,
            NeedKind::Review => StudioItemKind::Review,
        }
    }
}

/// What the caller can do about a row: only what their capabilities allow. The first one is the
/// row's button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HomeAction {
    /// Tell the client in one sentence why it is late: `PUT …/note`.
    WriteReason,
    /// Answer the client's question about the plan (slice S3).
    AnswerPlanQuestion,
    /// `PUT …/comments/{cid}/assignee` for each of `comment_ids`.
    AssignComments,
    /// `POST …/versions/{version_id}/share`.
    ShareVersion,
    /// `POST …/versions/{version_id}/release`.
    ReleaseFinal,
    /// `POST …/requests/{request_id}/decide`.
    DecideExtraRound,
    /// `POST …/plan/send`.
    SendPlan,
    /// A date-change request, prefilled from `new_date`.
    AskNewDate,
    /// "Move dates?": the delay banner on the project page (0127), where one press moves them.
    MoveDates,
    /// `POST …/delay-flags/{flag_id}/settle`: the dates stay as they are (`milestone.edit`: the
    /// team keeps them, B19).
    SettleDelay,
    /// Copy a ready message; it sends nothing.
    CopyMessage,
    /// `POST /api/admin/invitations/{invitation_id}/resend`.
    ResendInvitation,
    /// The schedule's change of the booked work.
    FixDoubleBooking,
    /// `POST …/archive`.
    ArchiveProject,
    /// "Client said…": record the client's answer.
    RecordAnswer,
    /// UX 10.5: give the milestone to someone (its panel on the project page).
    AssignPeople,
}

/// A client person who was invited and has not signed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct InvitedPerson {
    pub user_id: Uuid,
    pub name: String,
    pub invitation_id: Uuid,
    pub invited_on: NaiveDate,
    /// The invitation ran out: it has to be sent again.
    pub expired: bool,
}

/// How many booked things a double-booking row names.
pub const MAX_BOOKED: usize = 5;

/// One of the things a person is booked on at the same time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct BookedWork {
    pub project_id: Uuid,
    pub project_name: String,
    pub milestone_id: Uuid,
    /// Absent when the whole milestone is booked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_id: Option<Uuid>,
    /// The task's name, or the milestone's.
    pub name: String,
}

/// The prefilled date change after a client delay: the next agreed date still ahead of the work,
/// moved by as many days as the client was late (and on to a working day).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct NewDateSuggestion {
    pub milestone_id: Uuid,
    pub milestone_name: String,
    pub agreed_date: NaiveDate,
    pub suggested_date: NaiveDate,
}

/// Where QC stands on a version the Lead may share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct QcLine {
    pub passed: bool,
    /// Who passed it, with `people.view_artist_names`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
}

/// One row of the studio's lists. Keys that do not belong to its kind are absent, never null.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct StudioItem {
    /// Stable while the thing waits (list key). Waiting rows have the client item's own key.
    pub key: String,
    pub kind: StudioItemKind,
    /// Absent for a double-booking, which names its projects in `booked`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_company_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milestone_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milestone_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_id: Option<Uuid>,
    /// The studio's own number of the version ("V3").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_number: Option<i32>,
    /// The number the client reads ("Version 2"); absent until it is first shared.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
    /// `version_ready_to_share` of a version the studio took back from the client.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub taken_back: Option<bool>,
    /// `version_ready_to_share` of a review version: where QC stands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub qc: Option<QcLine>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round_number: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flag_id: Option<Uuid>,
    /// `unassigned_feedback`: the comments, in number order. Their count is the list's length.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment_ids: Option<Vec<Uuid>>,
    /// `extra_round`: how many comments the round holds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment_count: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_version: Option<i32>,
    /// The plan was confirmed before: this is a change to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_update: Option<bool>,
    /// `plan_not_sent`: client-facing milestones still on template dates (sending is refused).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dates_to_set: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub change_kind: Option<ChangeKind>,
    /// A date change: the agreed date; a double-booking: its first day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<NaiveDate>,
    /// A date change: the date asked for; a double-booking: its last day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<NaiveDate>,
    /// `late_work`: the client has been given a reason (a studio note posted on or after the agreed
    /// day).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_told: Option<bool>,
    /// `late_work`: that note, as the client reads it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_reason: Option<String>,
    /// `client_not_signed_in`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invited: Option<Vec<InvitedPerson>>,
    /// `double_booking`: who, and their name for callers who may see artist names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub person_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub person_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub booked: Option<Vec<BookedWork>>,
    /// How many things in all: `booked` holds the first [`MAX_BOOKED`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub booked_count: Option<u32>,
    /// Waiting rows: somebody at the client can answer it in the portal. `false`: only the studio
    /// can record it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_can_answer: Option<bool>,
    /// Waiting rows nobody active can answer: the invited people (their names) who could once
    /// they signed in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waiting_for: Option<Vec<String>>,
    /// Waiting rows: approving this date change has to wait for the plan.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocked_by_plan: Option<bool>,
    /// The IST day it started waiting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since_on: Option<NaiveDate>,
    /// The day it is (or was) due.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_on: Option<NaiveDate>,
    /// Waiting rows: the bar of `due_on` in working days (`crate::urgency`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub urgency: Option<Urgency>,
    /// `client_late`: the day the answer came.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arrived_on: Option<NaiveDate>,
    /// Days past `due_on`: until today, or until `arrived_on`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overdue_days: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new_date: Option<NewDateSuggestion>,
    /// `plan_question`: which one, who at the client asked, and their words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked_by_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    pub actions: Vec<HomeAction>,
}

impl StudioItem {
    pub fn new(kind: StudioItemKind, key: String) -> Self {
        StudioItem {
            key,
            kind,
            project_id: None,
            project_name: None,
            client_company_name: None,
            milestone_id: None,
            milestone_name: None,
            version_id: None,
            version_number: None,
            client_number: None,
            taken_back: None,
            qc: None,
            round_number: None,
            request_id: None,
            flag_id: None,
            comment_ids: None,
            comment_count: None,
            plan_version: None,
            plan_update: None,
            dates_to_set: None,
            change_kind: None,
            from: None,
            to: None,
            client_told: None,
            client_reason: None,
            invited: None,
            person_id: None,
            person_name: None,
            booked: None,
            booked_count: None,
            client_can_answer: None,
            waiting_for: None,
            blocked_by_plan: None,
            since_on: None,
            due_on: None,
            urgency: None,
            arrived_on: None,
            overdue_days: None,
            new_date: None,
            question_id: None,
            asked_by_name: None,
            question: None,
            actions: Vec::new(),
        }
    }

    /// Set who a double-booking is about, when the reader may see artist names.
    pub fn with_person_name(mut self, name: Option<String>) -> Self {
        self.person_name = name;
        self
    }

    /// Set the due day and how late it is on `today`.
    pub fn due(mut self, due: Option<NaiveDate>, today: NaiveDate) -> Self {
        self.due_on = due;
        self.overdue_days = due.map(|d| (today - d).num_days()).filter(|n| *n > 0);
        self
    }
}

/// The code of a [`crate::planning::HealthReason`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum HealthReasonCode {
    /// A client-facing milestone passed its due day (Late).
    MilestoneLate,
    /// A date change is not answered yet (At risk).
    DateChangeWaiting,
    /// The plan puts the next version after the agreed date (At risk).
    VersionAfterAgreed,
    /// A milestone passed its planned end, which nobody was promised (At risk).
    MilestoneOverrun,
}

/// Why a project is late or at risk, as data. Studio only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct HealthReasonView {
    pub code: HealthReasonCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milestone_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub milestone_name: Option<String>,
    /// The day that passed (`milestone_late`, `milestone_overrun`), or the agreed date
    /// (`version_after_agreed`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_on: Option<NaiveDate>,
    /// `milestone_late`: the day was agreed with the client.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub overdue_days: Option<i64>,
    /// `version_after_agreed`: when the plan has the version ready.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_on: Option<NaiveDate>,
    /// `date_change_waiting`: the date asked for (absent when a removal is asked for).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asked_date: Option<NaiveDate>,
}

/// A project's next date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct NextDate {
    pub milestone_id: Uuid,
    pub milestone_name: String,
    pub kind: MilestoneKind,
    pub due_on: NaiveDate,
    pub agreed: bool,
}

/// One project under "Running".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct RunningProject {
    pub project_id: Uuid,
    pub name: String,
    pub client_company_name: String,
    pub stage: Stage,
    pub health: Health,
    /// Present exactly when `health` is not `on_track`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health_reason: Option<HealthReasonView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<NextDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_date: Option<NaiveDate>,
    /// The project is paused (0126): said instead of its health.
    pub on_hold: bool,
}

/// How much a "needs you" row costs by waiting, on `today`: late first (the longest late first),
/// then due today, then by the day it is due, then what has no day (the oldest first); archiving
/// something delivered comes last. A client's own late answer is not the studio's lateness, so
/// it has no day here. A double-booking is due on its first day.
fn cost(i: &StudioItem, today: NaiveDate) -> (u8, Option<NaiveDate>, Option<NaiveDate>) {
    let day = match i.kind {
        StudioItemKind::DeliveredArchive => return (4, i.since_on, None),
        StudioItemKind::ClientLate => None,
        StudioItemKind::DoubleBooking => i.from.map(|f| f.max(today)),
        _ => i.due_on,
    };
    match day {
        Some(d) if d < today => (0, Some(d), i.since_on),
        Some(d) if d == today => (1, Some(d), i.since_on),
        Some(d) => (2, Some(d), i.since_on),
        None => (3, i.since_on, None),
    }
}

/// "Needs you" order: what costs most first ([`cost`]), never by kind; kind, name and key only
/// break ties.
pub fn sort_needs_you(items: &mut [StudioItem], today: NaiveDate) {
    items.sort_by(|a, b| {
        (cost(a, today), a.kind, &a.project_name, &a.key).cmp(&(
            cost(b, today),
            b.kind,
            &b.project_name,
            &b.key,
        ))
    });
}

/// "Waiting on clients" order: due first. Pass the concatenated output of `needs_you::needs`: a
/// project's items due on one day keep their order (the plan first).
pub fn sort_waiting(items: &mut [StudioItem]) {
    items.sort_by(|a, b| {
        (a.due_on.is_none(), a.due_on, &a.project_name, a.project_id).cmp(&(
            b.due_on.is_none(),
            b.due_on,
            &b.project_name,
            b.project_id,
        ))
    });
}

/// "Running" order: late, at risk, on track, delivered; then the next date; then the name.
pub fn sort_running(rows: &mut [RunningProject]) {
    let rank = |r: &RunningProject| match (r.stage, r.health) {
        (Stage::Delivered, _) => 3,
        (_, Health::Late) => 0,
        (_, Health::AtRisk) => 1,
        (_, Health::OnTrack) => 2,
    };
    let next = |r: &RunningProject| r.next.as_ref().map(|n| n.due_on);
    rows.sort_by(|a, b| {
        (rank(a), next(a).is_none(), next(a), &a.name, a.project_id).cmp(&(
            rank(b),
            next(b).is_none(),
            next(b),
            &b.name,
            b.project_id,
        ))
    });
}

/// Which milestone a client delay of `days` on the milestone at `position` pushes, and to which
/// day: the first one from there on that is not done and has an agreed date. Never a day that has
/// passed: a date already missed moves to the next working day at the earliest.
pub fn pushed_by_delay(
    milestones: &[MilestoneFacts],
    position: i32,
    days: i64,
    today: NaiveDate,
    cal: &Calendar,
) -> Option<(i32, NaiveDate, NaiveDate)> {
    milestones
        .iter()
        .filter(|m| m.position >= position && m.status != WorkStatus::Done)
        .filter_map(|m| m.agreed_date.map(|agreed| (m.position, agreed)))
        .min()
        .map(|(p, agreed)| {
            let moved =
                (agreed + chrono::Duration::days(days)).max(today + chrono::Duration::days(1));
            (p, agreed, effective_due(moved, cal))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Weekday;

    fn d(day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
    }

    #[test]
    fn due_counts_days_only_once_past() {
        let item = |due| {
            StudioItem::new(StudioItemKind::Review, "k".into())
                .due(due, d(8))
                .overdue_days
        };
        assert_eq!(item(Some(d(6))), Some(2));
        assert_eq!(item(Some(d(8))), None);
        assert_eq!(item(None), None);
    }

    #[test]
    fn needs_you_is_by_cost_not_kind() {
        use StudioItemKind as K;
        let item = |kind, since: Option<u32>, due: Option<u32>, key: &str| StudioItem {
            since_on: since.map(d),
            due_on: due.map(d),
            ..StudioItem::new(kind, key.into())
        };
        let mut items = vec![
            item(K::DeliveredArchive, Some(1), None, "archive"),
            item(K::ExtraRound, Some(5), Some(20), "extra"),
            item(K::PlanNotSent, Some(1), None, "plan"),
            item(K::ClientLate, Some(6), Some(2), "their delay"),
            item(K::VersionReadyToShare, Some(7), Some(8), "today"),
            item(K::UnassignedFeedback, Some(7), Some(7), "one day late"),
            item(K::LateWork, None, Some(3), "five days late"),
            StudioItem {
                from: Some(d(9)),
                ..item(K::DoubleBooking, Some(9), None, "tomorrow")
            },
        ];
        sort_needs_you(&mut items, d(8));
        let keys: Vec<&str> = items.iter().map(|i| i.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "five days late",
                "one day late",
                "today",
                "tomorrow",
                "extra",
                "plan",
                "their delay",
                "archive"
            ]
        );
    }

    #[test]
    fn a_delay_pushes_the_next_open_agreed_date_to_a_working_day() {
        let m = |position, status, agreed| MilestoneFacts {
            position,
            kind: MilestoneKind::Review,
            status,
            planned_start: d(1),
            planned_end: d(2),
            agreed_date: agreed,
            dates_placeholder: false,
        };
        let ms = [
            m(0, WorkStatus::NotStarted, Some(d(3))),
            m(1, WorkStatus::Done, Some(d(4))),
            m(2, WorkStatus::NotStarted, None),
            m(3, WorkStatus::NotStarted, Some(d(11))),
        ];
        let weekdays = [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
        ];
        let cal = Calendar {
            weekdays: &weekdays,
            holidays: &[],
        };
        // Fri 11 + 2 days is a Sunday: Monday 14.
        assert_eq!(
            pushed_by_delay(&ms, 1, 2, d(8), &cal),
            Some((3, d(11), d(14)))
        );
        // Asked for after the date has gone: tomorrow, not a day in the past.
        assert_eq!(
            pushed_by_delay(&ms, 1, 2, d(16), &cal),
            Some((3, d(11), d(17)))
        );
        assert_eq!(pushed_by_delay(&ms, 4, 2, d(8), &cal), None);
    }
}
