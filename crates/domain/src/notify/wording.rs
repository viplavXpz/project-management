//! The wording of every event (D2, D31). Client-facing text uses only client-safe values (the
//! facts below that the client already sees); studio-facing text may name studio people.
//!
//! F defines the types and a plain first wording per event (titles from the catalogue); S1
//! completes `ReviewReady`, `FeedbackArrived` and `Test`, S2 the rest (email HTML layout,
//! counted forms), S4 reminders and the digest. WhatsApp parameters are always cleaned with
//! [`wa_param`].

use chrono::NaiveDate;
use uuid::Uuid;

use crate::ids::{HistoryEntryId, ProjectId};
use crate::notify::catalogue::{EventKey, spec};
use crate::notify::params::wa_param;
use crate::notify::remind::Step;
use crate::on_behalf::{Channel as Via, via_phrase};
use crate::principal::Side;

/// What a recipient reads, per channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Composed {
    /// In-app title (also the email subject unless `email_subject` differs).
    pub title: String,
    pub body: String,
    pub email_subject: String,
    pub email_text: String,
    pub email_html: String,
    /// `None` when the event has no WhatsApp template.
    pub whatsapp: Option<WaMessage>,
}

/// A WhatsApp template send; the engine adds the button suffix (the notice id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaMessage {
    pub template: &'static str,
    pub params: Vec<String>,
}

/// A project as messages name it: by its name, for everyone (the code is made by the portal and
/// hidden since the redesign; owner answer 7, 2 Dec 2026).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectLabel {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReminderWhat {
    /// "your feedback on {milestone}, Version {n}"
    Feedback { milestone: String, version: i32 },
    /// "confirming the plan"
    Plan,
    /// "the date change for {milestone}"
    DateChange { milestone: String },
}

/// Why a QC request, or a pass, ended without an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QcEnd {
    /// The files changed before the checker answered.
    Changed,
    /// The files changed after the checker passed them.
    ChangedAfterPass,
    /// Shared, deleted, or the project was archived.
    Gone,
    CheckerLeft {
        checker: String,
    },
}

/// The values each event's wording names, one variant per [`EventKey`]. Loaded fresh at
/// fan-out (crate `notify`, `facts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventFacts {
    ReviewReady {
        project: ProjectLabel,
        milestone: String,
        /// The client's version number ("V3").
        version: i32,
        due_on: Option<NaiveDate>,
    },
    PlanSent {
        project: ProjectLabel,
        /// An update of a plan sent before.
        updated: bool,
        /// When the client is asked to confirm by (QA-10: two working days after sending).
        due_on: Option<NaiveDate>,
        /// The client-facing milestones of the sent plan and their dates, in plan order (the
        /// email says them, so "fine" is said knowingly). Never an internal milestone.
        dates: Vec<(String, NaiveDate)>,
    },
    DateChangeRequested {
        project: ProjectLabel,
        milestone: String,
        from: NaiveDate,
        to: NaiveDate,
        reason: String,
        /// When an answer is wanted by.
        due_on: Option<NaiveDate>,
        /// The other steps of the same ask (0127: the studio is late on several agreed dates):
        /// name, now, asked. One message for the whole ask.
        more: Vec<(String, NaiveDate, NaiveDate)>,
    },
    ExtraRoundDecided {
        project: ProjectLabel,
        milestone: String,
        approved: bool,
        reason: Option<String>,
    },
    RoundNotCounted {
        project: ProjectLabel,
        /// The project's count, or the step's own count when rounds are counted per step (0125).
        round: i32,
        limit: i32,
        /// The step the limit belongs to, when rounds are counted per step.
        step: Option<String>,
        /// Only when the client's round history already shows it.
        reason: Option<String>,
    },
    ReviewReopened {
        project: ProjectLabel,
        milestone: String,
    },
    /// The studio moved the open dates after the client's late answer (0128).
    DatesMoved {
        project: ProjectLabel,
        /// The step whose answer was late.
        milestone: String,
        due_on: NaiveDate,
        /// `None`: moved while the answer was still awaited.
        arrived_on: Option<NaiveDate>,
        /// The studio moved its own late step (dates nobody agreed yet): never the client's doing.
        studio: bool,
        days: i64,
        /// The client-facing steps: name, before, after.
        moves: Vec<(String, NaiveDate, NaiveDate)>,
    },
    ProjectPaused {
        project: ProjectLabel,
        paused_on: NaiveDate,
        reason: Option<String>,
    },
    ProjectResumed {
        project: ProjectLabel,
        days: i64,
        /// The days that moved in what the client reads. Empty: their plan stays as it was.
        moves: Vec<(String, NaiveDate, NaiveDate)>,
        /// The client was sent a plan before: only then are its dates worth a word.
        has_plan: bool,
        /// With no move: the reviews still with the client, whose feedback day moved all the same
        /// (the client's clock stood still): step, the day now.
        feedback: Vec<(String, NaiveDate)>,
    },
    FinalsReleased {
        project: ProjectLabel,
        label: String,
    },
    FinalsWithdrawn {
        project: ProjectLabel,
        label: String,
        reason: String,
    },
    RecordedForYou {
        project: ProjectLabel,
        entry: HistoryEntryId,
        /// The history kind recorded (named in the subject: "plan confirmation recorded ...").
        kind: String,
        /// The `{decision}` phrase of the recorded kind.
        decision: String,
        via: Via,
        agreed_on: NaiveDate,
        note: String,
    },
    StudioNote {
        project: ProjectLabel,
        note_id: Uuid,
        note: String,
    },
    Reminder {
        project: ProjectLabel,
        what: ReminderWhat,
        step: Step,
        /// The day reminders treat as due (a non-working due day already moved to the next
        /// working day).
        due_on: NaiveDate,
        /// Nobody at the client can finish it: every client member is told, and the text says a
        /// client lead or the studio must act (owner answer, 2 Dec 2026).
        cannot_act: bool,
        /// The IST day the message is for, and the recipient's own calendar day then. The
        /// wording is worked out from the due day and these, never from the scan's step, so a
        /// message held or caught up later still says the truth (NOTIFY-1, 2, 16).
        today: NaiveDate,
        local_today: NaiveDate,
        /// The studio's calendar as it is when the message is made: the late days are counted
        /// on it by `urgency()`, the same count as the bar.
        weekdays: Vec<chrono::Weekday>,
        holidays: Vec<NaiveDate>,
        /// The delivery date the client agreed to (never a planned one).
        delivery_on: Option<NaiveDate>,
        /// The first name of the project's contact, when the client may see it.
        contact: Option<String>,
        /// The evening-before due-day reminder of a client behind IST (D15): worded in their
        /// own day (`ReminderTiming::your_time`).
        your_time: bool,
    },
    /// A client colleague is done commenting; only the client leads read it.
    ClientReady {
        project: ProjectLabel,
        milestone: String,
        version: i32,
        who: String,
    },
    FeedbackArrived {
        project: ProjectLabel,
        milestone: String,
        version: i32,
        round: i32,
        changes: u32,
        client_name: String,
        /// The studio person who recorded the round for the client.
        recorded_by: Option<String>,
        over_limit: bool,
        /// The comments joined a round that had arrived already (owner answer 1).
        added: bool,
        /// Who has the comments, when every one of them has somebody (nothing to give out).
        went_to: Vec<String>,
    },
    ClientApproved {
        project: ProjectLabel,
        milestone: String,
        version: i32,
        /// `(approved, total)` for an approval of some files; `None` for the whole version.
        items: Option<(u32, u32)>,
        recorded_by: Option<String>,
    },
    ExtraRoundRequested {
        project: ProjectLabel,
        milestone: String,
        round: i32,
        limit: i32,
    },
    PlanConfirmed {
        project: ProjectLabel,
        client_name: String,
        confirmed_on: NaiveDate,
        recorded_by: Option<String>,
    },
    PlanQuestion {
        project: ProjectLabel,
        client_name: String,
        /// What the client wrote (links in it are made inert).
        text: String,
    },
    DateChangeAnswered {
        project: ProjectLabel,
        milestone: String,
        to: NaiveDate,
        approved: bool,
        /// The client's note with the answer (QA-10).
        note: Option<String>,
        /// Every step of an ask answered with one press (0127): name, before, asked. Empty for
        /// one request.
        steps: Vec<(String, NaiveDate, NaiveDate)>,
    },
    AssignedToYou {
        project: ProjectLabel,
        /// "change #4 on Lighting" or "Lighting".
        item: String,
        /// The dates of assigned work ("Lighting is yours (2–5 Dec)"); none for a comment.
        span: Option<(NaiveDate, NaiveDate)>,
        /// [`passed_on`] of each hand-over it came with; empty for work given by a Lead.
        notes: Vec<String>,
    },
    DatesChanged {
        project: ProjectLabel,
        name: String,
        start: NaiveDate,
        end: NaiveDate,
        client_approval: bool,
    },
    /// The work was given to someone else: the previous person is told in the app only.
    NoLongerYours {
        project: ProjectLabel,
        item: String,
    },
    /// Comments passed on to a colleague.
    HandedOver {
        project: ProjectLabel,
        milestone: String,
        comments: u32,
        by: String,
        to: String,
        reason: Option<String>,
    },
    /// An artist shared a version with the client.
    ArtistShared {
        project: ProjectLabel,
        milestone: String,
        version: i32,
        company: String,
        by: String,
        /// Who passed QC on it.
        qc_by: Option<String>,
    },
    /// A share that was refused when its time came.
    ShareFailed {
        project: ProjectLabel,
        milestone: String,
        draft: i32,
        company: String,
        /// The API code of the refusal.
        code: String,
        /// Who pressed, when the message goes to somebody else.
        by: Option<String>,
    },
    /// `asked_by` asks the recipient to check "Film, Draft 2".
    QcRequested {
        project: ProjectLabel,
        draft: String,
        asked_by: String,
        look_at: Option<String>,
    },
    QcAnswered {
        project: ProjectLabel,
        draft: String,
        checker: String,
        passed: bool,
    },
    QcEnded {
        project: ProjectLabel,
        draft: String,
        why: QcEnd,
    },
    /// A freelancer's access ends at the end of `ends_on` (IST).
    AccessEnding {
        ends_on: NaiveDate,
    },
    ClientLate {
        project: ProjectLabel,
        days: i64,
        evidence: String,
    },
    /// The daily scan's warning (studio): `due_tomorrow`, `studio_late`, `client_late` or
    /// `plan_late`, about `milestone` (empty for a plan), due on `due_on`.
    LateWarning {
        project: ProjectLabel,
        kind: String,
        milestone: String,
        due_on: NaiveDate,
    },
    RecordedByColleague {
        project: ProjectLabel,
        entry: HistoryEntryId,
        recorder: String,
        decision: String,
        via: Via,
        agreed_on: NaiveDate,
        /// The note the client reads (studio people may read it too).
        note: String,
    },
    WhatsAppReply {
        client_name: String,
        projects: Vec<String>,
        text: String,
    },
    DoubleBooked {
        person: String,
        from: NaiveDate,
        to: NaiveDate,
        items: Vec<String>,
    },
    Digest {
        date: NaiveDate,
        /// The composed sections (S4).
        text: String,
    },
    AdminAlert {
        title: String,
        detail: String,
    },
    Test,
}

impl EventFacts {
    pub fn key(&self) -> EventKey {
        use EventFacts as F;
        use EventKey as E;
        match self {
            F::ReviewReady { .. } => E::ReviewReady,
            F::PlanSent { .. } => E::PlanSent,
            F::DateChangeRequested { .. } => E::DateChangeRequested,
            F::ExtraRoundDecided { .. } => E::ExtraRoundDecided,
            F::RoundNotCounted { .. } => E::RoundNotCounted,
            F::ReviewReopened { .. } => E::ReviewReopened,
            F::DatesMoved { .. } => E::DatesMoved,
            F::ProjectPaused { .. } => E::ProjectPaused,
            F::ProjectResumed { .. } => E::ProjectResumed,
            F::LateWarning { .. } => E::LateWarning,
            F::FinalsReleased { .. } => E::FinalsReleased,
            F::FinalsWithdrawn { .. } => E::FinalsWithdrawn,
            F::RecordedForYou { .. } => E::RecordedForYou,
            F::StudioNote { .. } => E::StudioNote,
            F::Reminder { .. } => E::Reminder,
            F::ClientReady { .. } => E::ClientReady,
            F::FeedbackArrived { .. } => E::FeedbackArrived,
            F::ClientApproved { .. } => E::ClientApproved,
            F::ExtraRoundRequested { .. } => E::ExtraRoundRequested,
            F::PlanConfirmed { .. } => E::PlanConfirmed,
            F::PlanQuestion { .. } => E::PlanQuestion,
            F::DateChangeAnswered { .. } => E::DateChangeAnswered,
            F::AssignedToYou { .. } => E::AssignedToYou,
            F::DatesChanged { .. } => E::DatesChanged,
            F::NoLongerYours { .. } => E::NoLongerYours,
            F::HandedOver { .. } => E::HandedOver,
            F::ArtistShared { .. } => E::ArtistShared,
            F::ShareFailed { .. } => E::ShareFailed,
            F::QcRequested { .. } => E::QcRequested,
            F::QcAnswered { .. } => E::QcAnswered,
            F::QcEnded { .. } => E::QcEnded,
            F::AccessEnding { .. } => E::AccessEnding,
            F::ClientLate { .. } => E::ClientLate,
            F::RecordedByColleague { .. } => E::RecordedByColleague,
            F::WhatsAppReply { .. } => E::WhatsAppReply,
            F::DoubleBooked { .. } => E::DoubleBooked,
            F::Digest { .. } => E::Digest,
            F::AdminAlert { .. } => E::AdminAlert,
            F::Test => E::Test,
        }
    }
}

impl EventFacts {
    /// The project the message is about (named in the email footer), when it has one.
    pub fn project(&self) -> Option<&ProjectLabel> {
        use EventFacts as F;
        match self {
            F::ReviewReady { project, .. }
            | F::PlanSent { project, .. }
            | F::DateChangeRequested { project, .. }
            | F::ExtraRoundDecided { project, .. }
            | F::RoundNotCounted { project, .. }
            | F::ReviewReopened { project, .. }
            | F::DatesMoved { project, .. }
            | F::ProjectPaused { project, .. }
            | F::ProjectResumed { project, .. }
            | F::LateWarning { project, .. }
            | F::FinalsReleased { project, .. }
            | F::FinalsWithdrawn { project, .. }
            | F::RecordedForYou { project, .. }
            | F::StudioNote { project, .. }
            | F::Reminder { project, .. }
            | F::ClientReady { project, .. }
            | F::FeedbackArrived { project, .. }
            | F::ClientApproved { project, .. }
            | F::ExtraRoundRequested { project, .. }
            | F::PlanConfirmed { project, .. }
            | F::PlanQuestion { project, .. }
            | F::DateChangeAnswered { project, .. }
            | F::AssignedToYou { project, .. }
            | F::DatesChanged { project, .. }
            | F::NoLongerYours { project, .. }
            | F::HandedOver { project, .. }
            | F::ArtistShared { project, .. }
            | F::ShareFailed { project, .. }
            | F::QcRequested { project, .. }
            | F::QcAnswered { project, .. }
            | F::QcEnded { project, .. }
            | F::ClientLate { project, .. }
            | F::RecordedByColleague { project, .. } => Some(project),
            F::WhatsAppReply { .. }
            | F::AccessEnding { .. }
            | F::DoubleBooked { .. }
            | F::Digest { .. }
            | F::AdminAlert { .. }
            | F::Test => None,
        }
    }
}

/// The app path of a history entry (cross-plan ruling 2: Plan 6's page). Every link to a
/// recorded decision lands here.
pub fn history_entry_path(project: ProjectId, entry: HistoryEntryId) -> String {
    format!("/projects/{project}/history#entry-{entry}")
}

/// "Tue 2 Dec" (IST calendar date, D31).
pub fn day(d: NaiveDate) -> String {
    d.format("%a %-d %b").to_string()
}

/// "2–5 Dec", "30 Nov–3 Dec" or "Tue 2 Dec" for a single day (IST calendar dates).
pub fn range(a: NaiveDate, b: NaiveDate) -> String {
    use chrono::Datelike;
    if a == b {
        day(a)
    } else if (a.year(), a.month()) == (b.year(), b.month()) {
        format!("{}–{}", a.format("%-d"), b.format("%-d %b"))
    } else {
        format!("{}–{}", a.format("%-d %b"), b.format("%-d %b"))
    }
}

/// Why a share was refused when its time came, in words. `to_lead`: not read by who pressed.
fn share_refused(code: &str, to_lead: bool) -> &'static str {
    match code {
        "not_allowed" if to_lead => "They can no longer share on this project.",
        "not_allowed" => "You can no longer share on this project. Ask the Lead Artist.",
        "client_drafting" if to_lead => "The client is still writing on the version they have.",
        "client_drafting" => {
            "The client is still writing on the version they have. Try again later, or ask the Lead Artist."
        }
        // Also what rollback.sh and restore.sh end it with.
        "not_in_time" => "It was not sent in time. Share it again.",
        "qc_required" => "This project needs QC before sharing.",
        "project_archived" => "The project was archived.",
        "review_approved" => "The client approved this review in the meantime.",
        "upload_unfinished" => "A file is still on its way to it.",
        "files_not_ready" => "One of its files is not ready.",
        "empty_version" => "It has no files.",
        _ => "Something changed in the meantime. Check the version and share it again.",
    }
}

/// The history kinds a studio can record for the client (the honest check of migration 0023):
/// each has a `{decision}` phrase, so a recordable decision can never go unannounced.
pub const RECORDABLE_KINDS: &[&str] = &[
    "plan_confirmed",
    "date_change_approved",
    "date_change_declined",
    "feedback_sent",
    "items_approved",
    "version_approved",
    "extra_round_requested",
    "changes_checked",
];

fn fact_str<'a>(facts: &'a serde_json::Value, key: &str) -> Option<&'a str> {
    facts.get(key).and_then(serde_json::Value::as_str)
}

fn fact_num(facts: &serde_json::Value, key: &str) -> Option<i64> {
    facts.get(key).and_then(serde_json::Value::as_i64)
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What a reminder is about: "your feedback on Lighting V3". When nobody at the client can
/// finish it, the sentence says who must ("... (a client lead or the studio has to act on it)").
pub fn reminder_what_text(what: &ReminderWhat, cannot_act: bool) -> String {
    let (mine, theirs) = match what {
        ReminderWhat::Feedback { milestone, version } => (
            format!("your feedback on {milestone}, Version {version}"),
            format!("feedback on {milestone}, Version {version}"),
        ),
        ReminderWhat::Plan => ("confirming the plan".to_string(), "the plan".to_string()),
        ReminderWhat::DateChange { milestone } => (
            format!("the date change for {milestone}"),
            format!("the date change for {milestone}"),
        ),
    };
    if cannot_act {
        format!("{theirs} (a client lead or the studio has to act on it)")
    } else {
        mine
    }
}

/// The sentence under a reminder's title.
pub fn reminder_body(what: &ReminderWhat, cannot_act: bool) -> String {
    if cannot_act {
        return "Nobody on your side can do this in the portal yet. Please ask a client lead, or the studio, to do it.".to_string();
    }
    match what {
        ReminderWhat::Feedback { .. } => "Please approve it, or send your changes, in the portal.",
        ReminderWhat::Plan => "Please check the dates and confirm them in the portal.",
        ReminderWhat::DateChange { .. } => "Please answer Yes or No to the new date in the portal.",
    }
    .to_string()
}

/// When a reminder's item is due, in words that stay true whenever they are read: "due today"
/// and "due tomorrow" only when the due day really is today or tomorrow for the person (their
/// own calendar day is the studio's), the date otherwise, "was due {date}" once past.
pub fn due_when(due: NaiveDate, today: NaiveDate, local_today: NaiveDate) -> String {
    if due < today {
        return format!("was due {}", day(due));
    }
    if local_today == today {
        if due == today {
            return "due today".to_string();
        }
        if due == today + chrono::Duration::days(1) {
            return "due tomorrow".to_string();
        }
    }
    format!("due {}", day(due))
}

/// The time every client turn ends at, said the same on every screen and message (the web's
/// `IST_DEADLINE`).
pub const IST_DEADLINE: &str = "18:00 IST";

/// What a reminder says about its due day on the day it is read.
#[derive(Debug, Clone, Copy)]
pub struct ReminderTiming<'a> {
    pub due: NaiveDate,
    /// The IST day the message is for, and the recipient's own calendar day then.
    pub today: NaiveDate,
    pub local_today: NaiveDate,
    /// The studio's calendar now: late days are `urgency().late` on it.
    pub cal: &'a crate::schedule::Calendar<'a>,
    /// The project contact's first name, when the client may see it.
    pub contact: Option<&'a str>,
    /// The delivery date the client agreed to; only then does a sentence name it.
    pub delivery_on: Option<NaiveDate>,
    /// It is read after 18:00 IST on `today` (a message held for a client behind IST, or caught up
    /// late): "today by 18:00 IST" would already be untrue on the last day (audit D15).
    pub after_deadline: bool,
    /// The evening-before due-day reminder of a client behind IST (D15): their last day is their
    /// own calendar day, so it is named as theirs and no IST hour is said (round 2, 4.2).
    pub your_time: bool,
}

/// Whether `at` is past the day's deadline, 18:00 IST.
pub fn past_ist_deadline(at: chrono::DateTime<chrono::Utc>) -> bool {
    at.with_timezone(&crate::clock::studio_tz()).time()
        >= chrono::NaiveTime::from_hms_opt(18, 0, 0).expect("valid time")
}

/// A reminder's title, its WhatsApp "when" (`{{4}}` of `xp_reminder`) and its sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderText {
    pub title: String,
    pub when: String,
    pub body: String,
    /// Working days past the due day (0 before and on the last day).
    pub late: u32,
    /// The same fact as one clause among several things in one message.
    pub among: String,
}

/// What to do, as the title says it: "review Lighting", "confirm the plan", "answer the date
/// change for Lighting". Nobody at the client can finish it: the text says who must.
pub fn reminder_action(what: &ReminderWhat, cannot_act: bool) -> String {
    let action = match what {
        ReminderWhat::Feedback { milestone, .. } => format!("review {milestone}"),
        ReminderWhat::Plan => "confirm the plan".to_string(),
        ReminderWhat::DateChange { milestone } => format!("answer the date change for {milestone}"),
    };
    if cannot_act {
        format!("{action} (a client lead or the studio has to act on it)")
    } else {
        action
    }
}

/// The ask of a reminder's sentence before its day: "Please send your feedback".
pub fn reminder_ask(what: &ReminderWhat) -> &'static str {
    match what {
        ReminderWhat::Feedback { .. } => "Please approve it, or send your changes",
        ReminderWhat::Plan => "Please check the dates and confirm them",
        ReminderWhat::DateChange { .. } => "Please answer Yes or No to the new date",
    }
}

/// The words of a reminder, worked out from the due day and the day it is read, never from the
/// scan's step, so a message held or caught up later still says the truth (NOTIFY-1, 2, 16).
/// Before the day: when it is due; on the last day: until 18:00 IST; after it: how many working
/// days late, and, with an agreed delivery date, that the delivery may move (nothing moves by
/// itself). `nobody` is the sentence for a reminder nobody at the client can finish.
pub fn reminder_text(
    project: &str,
    action: &str,
    ask: &str,
    nobody: Option<&str>,
    t: &ReminderTiming<'_>,
) -> ReminderText {
    let due = day(t.due);
    // Worded in the client's own day (D15): never late before their due day is over.
    let mine = t.your_time && t.local_today <= t.due;
    // The one count: the bar's (`urgency`), on the calendar of the day of sending.
    let late = if mine {
        0
    } else {
        i64::from(crate::urgency::urgency(t.due, t.due, t.today, None, t.cal).late)
    };
    let helper = t.contact.map_or_else(
        || "The studio can help if something is in the way.".to_string(),
        |name| format!("{name} can help if something is in the way."),
    );
    let (title, when, body) = if mine {
        // D15, round 2 (4.2): the evening before, a client behind IST reads of their own last
        // day, never of an IST hour that falls in their early morning.
        your_day(t, action, ask, nobody, &due)
    } else if t.due < t.today && late > 0 {
        let days = plural(late, "working day", "working days");
        let mut body =
            vec![nobody.map_or_else(|| format!("Your answer was due {due}."), str::to_string)];
        if let Some(on) = t.delivery_on {
            body.push(format!("Your delivery of {} may move by {days}.", day(on)));
        }
        body.push(helper);
        let mut when = format!("{days} late");
        if t.delivery_on.is_some() {
            when.push_str(", your delivery may move");
        }
        (
            format!("{} late: {action}", plural(late, "day", "days")),
            when,
            body,
        )
    } else if t.due == t.today && t.after_deadline {
        // The last day, read after 18:00 IST (a client behind IST, whose answer today is still on
        // time in their own day): never a deadline that has passed, never "late".
        let mut ask_now = "We need your answer today".to_string();
        if let Some(on) = t.delivery_on {
            ask_now.push_str(&format!(", so that your delivery stays on {}", day(on)));
        }
        ask_now.push('.');
        (
            format!("Last day today: {action}"),
            "last day, today".to_string(),
            vec![nobody.map_or(ask_now, str::to_string)],
        )
    } else if t.due < t.today || (t.due == t.today && t.local_today == t.today) {
        // The due day itself, or a day after it with no working day between (a Sunday).
        let mut ask_now = format!("We need your answer today by {IST_DEADLINE}");
        if let Some(on) = t.delivery_on {
            ask_now.push_str(&format!(", so that your delivery stays on {}", day(on)));
        }
        ask_now.push('.');
        (
            format!("Last day: {action} by {IST_DEADLINE}"),
            format!("last day, until {IST_DEADLINE}"),
            vec![nobody.map_or(ask_now, str::to_string)],
        )
    } else {
        let lead = if t.local_today == t.today && t.due == t.today + chrono::Duration::days(1) {
            "Tomorrow".to_string()
        } else {
            format!("Due {due}")
        };
        (
            format!("{lead}: {action} by {IST_DEADLINE}"),
            due_when(t.due, t.today, t.local_today),
            vec![nobody.map_or_else(
                || format!("{ask} by {due}, {IST_DEADLINE}."),
                str::to_string,
            )],
        )
    };
    // As one clause among several things: the most urgent one, in plain words.
    let among = if mine && t.local_today < t.due {
        format!("the next has its {}", your_last_day(t, &due))
    } else if mine {
        "the most urgent has its last day today".to_string()
    } else if late > 0 && t.due < t.today {
        let move_part = if t.delivery_on.is_some() {
            ", your delivery may move"
        } else {
            ""
        };
        format!(
            "the most urgent is {} late{move_part}",
            plural(late, "working day", "working days")
        )
    } else if t.due == t.today && t.after_deadline {
        "the most urgent has its last day today".to_string()
    } else if t.due < t.today || (t.due == t.today && t.local_today == t.today) {
        format!("the most urgent has its last day today, until {IST_DEADLINE}")
    } else {
        format!("the next is {}", due_when(t.due, t.today, t.local_today))
    };
    ReminderText {
        title,
        when,
        body: format!("{project}: {}", body.join(" ")),
        late: u32::try_from(late).unwrap_or(0),
        among,
    }
}

/// "last day tomorrow, Thu 24 Dec (your time)": the due day as the client's own day.
fn your_last_day(t: &ReminderTiming<'_>, due: &str) -> String {
    if t.local_today + chrono::Duration::days(1) == t.due {
        format!("last day tomorrow, {due} (your time)")
    } else {
        format!("last day {due} (your time)")
    }
}

/// The title, "when" and sentence of a reminder worded in the client's own day (`your_time`):
/// before it, the day as theirs with no IST hour; on it, "today".
fn your_day(
    t: &ReminderTiming<'_>,
    action: &str,
    ask: &str,
    nobody: Option<&str>,
    due: &str,
) -> (String, String, Vec<String>) {
    if t.local_today < t.due {
        let when = your_last_day(t, due);
        let mut title = when.clone();
        if let Some(first) = title.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        (
            format!("{title}: {action}"),
            when,
            vec![nobody.map_or_else(
                || format!("{ask} by the end of {due}, your time."),
                str::to_string,
            )],
        )
    } else {
        let mut ask_now = "We need your answer today".to_string();
        if let Some(on) = t.delivery_on {
            ask_now.push_str(&format!(", so that your delivery stays on {}", day(on)));
        }
        ask_now.push('.');
        (
            format!("Last day today: {action}"),
            "last day, today".to_string(),
            vec![nobody.map_or(ask_now, str::to_string)],
        )
    }
}

/// A reminder's title and its "when" ("{project}: {what} is due today", "due today"), as rows
/// from before the working-day words had them.
pub fn reminder_line(
    project: &str,
    what: &str,
    due: NaiveDate,
    today: NaiveDate,
    local_today: NaiveDate,
) -> (String, String) {
    let when = due_when(due, today, local_today);
    let verb = if when.starts_with("was") { "" } else { "is " };
    (format!("{project}: {what} {verb}{when}"), when)
}

/// Whether a mail client or chat may turn `word` into a link: a scheme (`https://x`,
/// `mailto:x`), `www.`, a bare domain or an address (`evil.com`, `a@b.io`), or an IPv4 address.
fn linkable(word: &str) -> bool {
    let chars: Vec<char> = word.chars().collect();
    let dot = |c: char| matches!(c, '.' | '\u{3002}' | '\u{FF0E}' | '\u{FF61}');
    if word.contains("://") || word.contains('@') {
        return true;
    }
    // `mailto:`, `tel:`, `javascript:`, ... directly followed by something.
    if let Some((scheme, rest)) = word.split_once(':')
        && scheme
            .trim_start_matches(|c: char| !c.is_alphanumeric())
            .len()
            >= 3
        && scheme
            .trim_start_matches(|c: char| !c.is_alphanumeric())
            .chars()
            .all(|c| c.is_ascii_alphabetic())
        && !rest.is_empty()
    {
        return true;
    }
    let mut numeric_dots = 0;
    for (i, &c) in chars.iter().enumerate() {
        if !dot(c) || i == 0 || !chars[i - 1].is_alphanumeric() {
            continue;
        }
        let after: Vec<char> = chars[i + 1..]
            .iter()
            .copied()
            .take_while(|c| c.is_alphanumeric() || *c == '-')
            .collect();
        if after.len() >= 2 && after.iter().any(|c| c.is_alphabetic()) {
            return true;
        }
        if !after.is_empty() && after.iter().all(char::is_ascii_digit) {
            numeric_dots += 1;
        }
    }
    numeric_dots >= 3
}

/// A client's WhatsApp text forwarded to the studio, with its links made inert (SEC-10,
/// XSEC-13): `http` reads `hxxp`, and the dots, `@` and `scheme:` of anything a mail client or
/// chat could make clickable are bracketed, so no studio person follows one without thinking.
pub fn defang_links(text: &str) -> String {
    let defang = |word: &str| -> String {
        if !linkable(word) {
            return word.to_string();
        }
        let mut w = String::with_capacity(word.len() + 8);
        for c in word.chars() {
            match c {
                '.' | '\u{3002}' | '\u{FF0E}' | '\u{FF61}' => w.push_str("[.]"),
                '@' => w.push_str("[@]"),
                c => w.push(c),
            }
        }
        // ASCII case folding keeps every byte position.
        let lower = w.to_ascii_lowercase();
        if let Some(at) = lower.find("http")
            && lower[at..].contains("://")
        {
            w.replace_range(at..at + 4, "hxxp");
            if lower[at..].starts_with("https") {
                w.replace_range(at + 4..at + 5, "s");
            }
        } else if let Some(at) = w.find(':') {
            w.replace_range(at..=at, "[:]");
        }
        w
    };
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    for c in text.chars() {
        if c.is_whitespace() {
            out.push_str(&defang(&word));
            word.clear();
            out.push(c);
        } else {
            word.push(c);
        }
    }
    out.push_str(&defang(&word));
    out
}

/// What the new holder reads of a hand-over: "Arjun passed this on to you: “Out on Friday”".
pub fn passed_on(by: &str, reason: Option<&str>) -> String {
    match reason {
        Some(r) => format!("{by} passed this on to you: “{}”", defang_links(r)),
        None => format!("{by} passed this on to you."),
    }
}

/// The `{decision}` phrase of a recorded history kind, from the history row's client-safe
/// `facts`. `to_client` selects the client's own voice ("your check of the changes"); the
/// studio reads "check of the changes". `None` for a kind that is not a recordable decision.
pub fn decision_phrase(
    kind: &str,
    project: &str,
    facts: &serde_json::Value,
    to_client: bool,
) -> Option<String> {
    let milestone = fact_str(facts, "milestone_name").unwrap_or("the review");
    let version =
        fact_num(facts, "version_client_number").map_or_else(String::new, |v| format!(" V{v}"));
    let date = fact_str(facts, "to")
        .and_then(|d| d.parse::<NaiveDate>().ok())
        .map_or_else(String::new, |d| format!(" to {}", day(d)));
    Some(match kind {
        "plan_confirmed" => format!("confirmation of the plan for {project}"),
        "date_change_approved" => format!("approval of moving {milestone} in {project}{date}"),
        "date_change_declined" => format!("decline of moving {milestone} in {project}{date}"),
        "feedback_sent" => {
            let round = fact_num(facts, "round").map_or_else(String::new, |n| format!(" {n}"));
            let changes = fact_num(facts, "comments").unwrap_or(0);
            format!(
                "round{round} of feedback on {milestone}{version} in {project} ({})",
                plural(changes, "change", "changes")
            )
        }
        "items_approved" => {
            let k = fact_num(facts, "items_approved").unwrap_or(0);
            format!(
                "approval of {} of {milestone}{version} in {project}",
                plural(k, "file", "files")
            )
        }
        "version_approved" => format!("approval of {milestone}{version} in {project}"),
        "extra_round_requested" => {
            format!("a request for an extra round on {milestone} in {project}")
        }
        "changes_checked" => format!(
            "{} of the changes in {milestone}{version} of {project}",
            if to_client { "your check" } else { "check" }
        ),
        _ => return None,
    })
}

/// "Hero film to Tue 19 Jan and Delivery to Wed 27 Jan".
fn moving(steps: &[(String, NaiveDate, NaiveDate)]) -> String {
    let each: Vec<String> = steps
        .iter()
        .map(|(name, _, to)| format!("{name} to {}", day(*to)))
        .collect();
    match each.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// [`decision_phrase`] for several dates answered with one press (0127): one phrase names them
/// all.
pub fn group_decision_phrase(
    approved: bool,
    project: &str,
    steps: &[(String, NaiveDate, NaiveDate)],
) -> String {
    format!(
        "{} of moving {} in {project}",
        if approved { "approval" } else { "decline" },
        moving(steps)
    )
}

/// HTML-escape a fact for the email body.
pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// The sentence a client reads for a recorded decision (30 Nov notes; never the recorder).
pub fn recorded_sentence(decision: &str, via: Via, agreed_on: NaiveDate, note: &str) -> String {
    format!(
        "Added by the studio: {decision}, agreed {}, {}. Note from the studio: \"{note}\". If this isn't right, reply to the studio.",
        via_phrase(via),
        day(agreed_on)
    )
}

/// "by Fri 4 Dec", or "in the portal" when no day is asked.
/// "3 working days".
fn working_days(n: i64) -> String {
    if n == 1 {
        "1 working day".to_string()
    } else {
        format!("{n} working days")
    }
}

/// "\nHero film: Wed 20 Jan (was Fri 15 Jan)", one line per step.
fn moved_lines(moves: &[(String, NaiveDate, NaiveDate)]) -> String {
    moves
        .iter()
        .map(|(name, from, to)| format!("\n{name}: {} (was {})", day(*to), day(*from)))
        .collect()
}

fn answer_by(due: Option<NaiveDate>) -> String {
    due.map_or_else(|| "in the portal".to_string(), |d| format!("by {}", day(d)))
}

fn wa(template: &'static str, params: Vec<String>) -> Option<WaMessage> {
    Some(WaMessage {
        template,
        params: params.iter().map(|p| wa_param(p)).collect(),
    })
}

/// The `scheme://host` of a URL.
fn origin_of(url: &str) -> Option<&str> {
    let scheme_end = url.find("://")? + 3;
    let host_end = url[scheme_end..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |i| scheme_end + i);
    Some(&url[..host_end])
}

/// A URL is linked only when it is on the portal's own origin (`own`, from the URL the
/// notifier built for the button): a project or person named after another site stays text
/// (S-11).
fn on_origin(url: &str, own: Option<&str>) -> bool {
    own.is_some_and(|o| {
        origin_of(url) == Some(o)
            && url
                .get(o.len()..)
                .is_some_and(|r| r.is_empty() || r.starts_with('/'))
    })
}

/// A short noun for the kind of decision recorded ("plan confirmation added by the studio").
pub fn kind_label(kind: &str) -> &'static str {
    match kind {
        "plan_confirmed" => "plan confirmation",
        "date_change_approved" => "date change approval",
        "date_change_declined" => "date change decline",
        "feedback_sent" => "round of feedback",
        "items_approved" => "file approval",
        "version_approved" => "version approval",
        "extra_round_requested" => "extra round request",
        "changes_checked" => "check of the changes",
        _ => "decision",
    }
}

/// Drop trailing full stops and spaces so a sentence built around the text never ends "..".
pub fn sentence(s: &str) -> String {
    s.trim().trim_end_matches(['.', ' ']).to_string()
}

/// The headings of the digest's sections; [`email_html`] draws a body that starts with one of
/// them as headings and lists, each project a link (P-1).
pub const DIGEST_HEADINGS: [&str; 7] = [
    "Needs you",
    "Waiting on the client",
    "Late",
    "At risk",
    "Due this week",
    "Decisions recorded since the last summary",
    "Double-booked",
];

pub const CHANGE_LABEL: &str = "Change what you get";
pub const STOP_LABEL: &str = "Stop these emails";

fn is_link(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://"))
        && !url
            .chars()
            .any(|c| c.is_whitespace() || c == '"' || c == '<' || c == '>')
}

const LINK_STYLE: &str = "color:#6b6560";

/// One digest row: `text (url)` becomes a link on the text when `url` is a link the notifier
/// built (`.../projects/<id>` or `.../schedule` at the end of the line, on the portal's own
/// origin); anything else stays text.
fn digest_item(row: &str, own: Option<&str>) -> String {
    if let Some(open) = row.rfind(" (")
        && let Some(url) = row[open + 2..].strip_suffix(')')
        && is_link(url)
        && on_origin(url, own)
        && (url.contains("/projects/") || url.ends_with("/schedule"))
    {
        return format!(
            "<li style=\"margin:0 0 6px\"><a href=\"{}\" style=\"{LINK_STYLE}\">{}</a></li>",
            escape_html(url),
            escape_html(&row[..open])
        );
    }
    format!("<li style=\"margin:0 0 6px\">{}</li>", escape_html(row))
}

/// The body of an email as HTML. A digest (its first line is a section heading) becomes a
/// heading and a list per section; any other text is one escaped paragraph.
fn body_html(body: &str, own: Option<&str>) -> String {
    const P: &str = "margin:0 0 16px;font-size:15px;line-height:1.6;color:#3d3a36";
    let first = body.lines().next().unwrap_or_default();
    if !DIGEST_HEADINGS.contains(&first) {
        // One paragraph per line, so a body written in several lines keeps its breaks.
        return body
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| format!("<p style=\"{P}\">{}</p>", escape_html(l.trim())))
            .collect();
    }
    let mut out = String::new();
    let mut open = false;
    for line in body.lines() {
        if DIGEST_HEADINGS.contains(&line) {
            if open {
                out.push_str("</ul>");
            }
            out.push_str(&format!(
                "<h2 style=\"font-size:13px;letter-spacing:.06em;text-transform:uppercase;color:#c25a17;margin:24px 0 8px\">{}</h2><ul style=\"padding-left:20px;margin:0 0 8px;font-size:14px;line-height:1.5;color:#3d3a36\">",
                escape_html(line)
            ));
            open = true;
        } else if let Some(row) = line.strip_prefix("- ") {
            if open {
                out.push_str(&digest_item(row, own));
            }
        } else if !line.trim().is_empty() {
            if open {
                out.push_str("</ul>");
                open = false;
            }
            out.push_str(&format!("<p style=\"{P}\">{}</p>", escape_html(line)));
        }
    }
    if open {
        out.push_str("</ul>");
    }
    out
}

/// The footer with link words. `footer` is the text the notifier builds: "{why}. Change what
/// you get: {url} · Stop these emails: {url}". Only those two trailing URLs become links;
/// anything earlier (a project name is user text) is escaped and never linked (S-11).
fn footer_html(footer: &str, own: Option<&str>) -> String {
    let stop_marker = format!(" \u{b7} {STOP_LABEL}: ");
    let change_marker = format!(" {CHANGE_LABEL}: ");
    let mut rest = footer;
    let mut stop = None;
    if let Some(i) = rest.rfind(&stop_marker) {
        let url = &rest[i + stop_marker.len()..];
        if is_link(url) && on_origin(url, own) {
            stop = Some(url);
            rest = &rest[..i];
        }
    }
    let mut change = None;
    if let Some(i) = rest.rfind(&change_marker) {
        let url = &rest[i + change_marker.len()..];
        if is_link(url) && on_origin(url, own) {
            change = Some(url);
            rest = &rest[..i];
        }
    }
    let mut out = escape_html(rest);
    let link = |label: &str, url: &str| {
        format!(
            "<a href=\"{}\" style=\"{LINK_STYLE}\">{label}</a>",
            escape_html(url)
        )
    };
    if let Some(url) = change {
        out.push(' ');
        out.push_str(&link(CHANGE_LABEL, url));
    }
    if let Some(url) = stop {
        out.push_str(" \u{b7} ");
        out.push_str(&link(STOP_LABEL, url));
    }
    out
}

/// The line under every email: who sends it and where the studio is.
pub const BRAND_LINE: &str = "Xperienz \u{b7} Bengaluru, India \u{b7} xperie.nz";

/// Fonts: Inter where the reader has it (the studio's site uses it), else the system's own.
const FONT: &str = "font-family:Inter,-apple-system,'Segoe UI',Roboto,Helvetica,Arial,sans-serif";
const ACCENT: &str = "#E26F26";

/// The text the inbox shows next to the subject: the body's first words, hidden in the email.
/// A link written out after a row ("(https://…)") is left out: the preview is for reading.
fn preheader(body: &str) -> String {
    let flat: String = body
        .split_whitespace()
        .filter(|w| !(w.starts_with("(http://") || w.starts_with("(https://")))
        .collect::<Vec<_>>()
        .join(" ");
    let cut: String = flat.chars().take(140).collect();
    // The padding keeps the inbox from filling the preview with the email's later text.
    format!(
        "<div style=\"display:none;max-height:0;overflow:hidden;mso-hide:all\">{}{}</div>",
        escape_html(&cut),
        "&#847;&zwnj;&nbsp;".repeat(40)
    )
}

/// The page every email shares: a light 600px column, the logo and name on top, a white card,
/// and the footer. Built with tables and inline styles, which every mail app draws the same; the
/// colour scheme is fixed to light, because mail apps recolour dark emails unpredictably.
/// `origin` is the portal's own (for the logo); without it the name stands alone.
fn email_page(origin: Option<&str>, preview: &str, card: &str, footer: &str) -> String {
    let logo = origin.map_or_else(String::new, |o| {
        format!(
            "<td style=\"padding-right:10px\"><img src=\"{}/brand/logo.png\" width=\"30\" height=\"32\" alt=\"\" style=\"display:block;border:0\"></td>",
            escape_html(o)
        )
    });
    let mut out = format!(
        "<!doctype html><html lang=\"en\" xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\"><head>\
<meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<meta name=\"color-scheme\" content=\"light\"><meta name=\"supported-color-schemes\" content=\"light\">\
<title>Xperienz</title></head>\
<body style=\"margin:0;padding:0;background:#f3f1ee;-webkit-text-size-adjust:100%\">{}\
<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"background:#f3f1ee\"><tr><td align=\"center\" style=\"padding:32px 12px\">\
<table role=\"presentation\" width=\"600\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"width:100%;max-width:600px;{FONT};color:#1a1a1a\">\
<tr><td style=\"padding:0 4px 16px\"><table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\"><tr>{logo}\
<td style=\"{FONT};font-size:17px;font-weight:bold;letter-spacing:.02em;color:#1a1a1a\">Xperienz</td></tr></table></td></tr>\
<tr><td style=\"background:#ffffff;border:1px solid #e4e0da;border-radius:12px;padding:36px 32px 32px\">{card}</td></tr>",
        preheader(preview)
    );
    out.push_str("<tr><td style=\"padding:20px 8px 0;text-align:center;font-size:12px;line-height:1.6;color:#8a847d\">");
    if !footer.is_empty() {
        out.push_str(footer);
        out.push_str("<br>");
    }
    out.push_str(BRAND_LINE);
    out.push_str("</td></tr></table></td></tr></table></body></html>");
    out
}

/// The main button: a table cell for most mail apps and a VML shape for Outlook on Windows,
/// then the link written out for when neither works.
fn button(label: &str, url: &str) -> String {
    let (label, url) = (escape_html(label), escape_html(url));
    format!(
        "<table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"margin:8px 0 0\"><tr><td>\
<!--[if mso]><v:roundrect xmlns:v=\"urn:schemas-microsoft-com:vml\" href=\"{url}\" style=\"height:48px;v-text-anchor:middle;width:220px\" arcsize=\"17%\" stroke=\"f\" fillcolor=\"{ACCENT}\"><center style=\"color:#ffffff;font-family:Arial,sans-serif;font-size:15px;font-weight:bold\">{label}</center></v:roundrect><![endif]-->\
<!--[if !mso]><!--><a href=\"{url}\" style=\"display:inline-block;background:{ACCENT};color:#ffffff;text-decoration:none;padding:14px 28px;border-radius:8px;font-size:15px;font-weight:bold;line-height:20px\">{label}</a><!--<![endif]-->\
</td></tr></table>\
<p style=\"margin:20px 0 0;font-size:13px;line-height:1.5;color:#6b6560\">If the button does not work, copy this link: <a href=\"{url}\" style=\"color:#c25a17;word-break:break-all\">{url}</a></p>"
    )
}

/// Key facts (dates, a round) as a small two-column box.
fn facts_html(facts: &[(String, String)]) -> String {
    if facts.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "<table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"background:#f7f5f2;border-radius:8px;margin:0 0 24px\">",
    );
    for (label, value) in facts {
        out.push_str(&format!(
            "<tr><td style=\"padding:10px 18px;font-size:13px;color:#6b6560;width:40%\">{}</td><td style=\"padding:10px 18px;font-size:14px;font-weight:bold;color:#1a1a1a\">{}</td></tr>",
            escape_html(label),
            escape_html(value)
        ));
    }
    out.push_str("</table>");
    out
}

/// The one email layout. Every value is HTML-escaped. An empty `url` leaves the button out; an
/// empty `footer` leaves the "why you get this" line out. The notifier builds the footer ("You
/// get this because you're on {Project}. Change what you get: {settings} · Stop these emails:
/// {one-click}"); the two links show as words, not URLs.
pub fn email_html(title: &str, body: &str, button_label: &str, url: &str, footer: &str) -> String {
    email_html_facts(title, body, &[], button_label, url, footer)
}

/// [`email_html`] with key facts in a small box under the body.
pub fn email_html_facts(
    title: &str,
    body: &str,
    facts: &[(String, String)],
    button_label: &str,
    url: &str,
    footer: &str,
) -> String {
    email_html_card(title, body, facts, button_label, url, footer, None)
}

/// The sign-off under a client email (UX review 11.6): the studio person the client sees for
/// the project (the contact, else whoever started it, else an Admin), so every client email
/// comes from a named person.
pub fn sign_off(name: &str) -> String {
    format!("{name}, Xperienz")
}

/// [`email_html`] signed by the project's studio person (client emails, UX review 11.6).
pub fn email_html_signed(
    title: &str,
    body: &str,
    button_label: &str,
    url: &str,
    footer: &str,
    signer: Option<&str>,
) -> String {
    email_html_card(title, body, &[], button_label, url, footer, signer)
}

fn email_html_card(
    title: &str,
    body: &str,
    facts: &[(String, String)],
    button_label: &str,
    url: &str,
    footer: &str,
    signer: Option<&str>,
) -> String {
    let own = origin_of(url);
    let mut card = format!(
        "<h1 style=\"margin:0 0 16px;font-size:22px;line-height:1.3;font-weight:bold;color:#1a1a1a\">{}</h1>",
        escape_html(title)
    );
    if !body.is_empty() {
        card.push_str(&body_html(body, own));
    }
    card.push_str(&facts_html(facts));
    if !url.is_empty() {
        card.push_str(&button(button_label, url));
    }
    if let Some(name) = signer.map(str::trim).filter(|n| !n.is_empty()) {
        card.push_str(&format!(
            "<p style=\"margin:24px 0 0;font-size:15px;line-height:1.6;color:#3d3a36\">{}</p>",
            escape_html(&sign_off(name))
        ));
    }
    let footer = if footer.is_empty() {
        String::new()
    } else {
        footer_html(footer, own)
    };
    let preview = if body.is_empty() { title } else { body };
    email_page(own, preview, &card, &footer)
}

/// The sign-in code email: the code large, how long it works, and no links at all (a code
/// email that links anywhere teaches people to click links in such emails).
pub fn sign_in_code_html(origin: &str, code: &str) -> String {
    let shown = escape_html(code);
    let card = format!(
        "<h1 style=\"margin:0 0 12px;font-size:22px;line-height:1.3;font-weight:bold;color:#1a1a1a\">Your sign-in code</h1>\
<p style=\"margin:0 0 24px;font-size:15px;line-height:1.6;color:#3d3a36\">Enter this code on the Xperienz sign-in page.</p>\
<table role=\"presentation\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\" style=\"margin:0 0 24px\"><tr><td style=\"background:#f7f5f2;border:1px solid #e4e0da;border-radius:8px;padding:16px 28px;font-family:'Courier New',Courier,monospace;font-size:32px;font-weight:bold;letter-spacing:8px;color:#1a1a1a\">{shown}</td></tr></table>\
<p style=\"margin:0;font-size:13px;line-height:1.5;color:#6b6560\">It works for 10 minutes. If you didn't ask for it, you can ignore this email: nobody can sign in without the code.</p>"
    );
    let preview = format!("{code} is your Xperienz sign-in code. It works for 10 minutes.");
    email_page(origin_of(origin), &preview, &card, "")
}

/// Compose `f` for one recipient on side `to`. `batch_count > 1` selects the counted form of a
/// batched event (D10).
pub fn compose(f: &EventFacts, to: Side, recipient_first_name: &str, batch_count: u32) -> Composed {
    use EventFacts as F;
    let first = recipient_first_name.to_string();
    let (title, body, whatsapp): (String, String, Option<WaMessage>) = match f {
        F::ReviewReady {
            project,
            milestone,
            version,
            due_on,
        } => (
            format!(
                "{}: {milestone}, Version {version} is ready for you",
                project.name
            ),
            format!(
                "Have a look, then approve it or send your changes{}.\nIf you approve it, we move on to the next step. If you send changes, we make them and show you a new version; sending uses one of your feedback rounds.",
                due_on.map_or_else(String::new, |d| format!(" by {}", day(d)))
            ),
            wa(
                "xp_review_ready",
                vec![
                    first,
                    project.name.clone(),
                    format!("{milestone}, Version {version}"),
                    due_on.map_or_else(
                        || "as soon as you can".to_string(),
                        |d| format!("by {}", day(d)),
                    ),
                ],
            ),
        ),
        F::PlanSent {
            project,
            updated,
            due_on,
            dates,
        } => (
            if *updated {
                format!(
                    "{}: an updated plan is ready for you to confirm",
                    project.name
                )
            } else {
                format!("{}: the plan is ready for you to confirm", project.name)
            },
            {
                let mut body = due_on.map_or_else(
                    || "Check the dates and confirm them.".to_string(),
                    |d| format!("Check the dates and confirm them by {}.", day(d)),
                );
                if !dates.is_empty() {
                    let lines: Vec<String> = dates
                        .iter()
                        .map(|(name, d)| format!("{name}: {}", day(*d)))
                        .collect();
                    body.push_str(&format!(" The plan: {}.", lines.join("; ")));
                }
                body.push_str("\nOnce you confirm, we keep to these dates and ask you before changing any.");
                body
            },
            wa(
                "xp_plan_ready",
                vec![first, project.name.clone(), answer_by(*due_on)],
            ),
        ),
        F::DateChangeRequested {
            project,
            milestone,
            from,
            to: new,
            reason,
            due_on,
            more,
        } if !more.is_empty() => (
            format!("{}: a new date for {milestone}", project.name),
            {
                let mut all = vec![(milestone.clone(), *from, *new)];
                all.extend(more.iter().cloned());
                format!(
                    "{}. We'd like to move {milestone} to {}, and the steps after it with it.{}\nPlease approve the new dates {}, or tell us if they don't work for you. If you say no, the dates stay as they are.",
                    sentence(reason),
                    day(*new),
                    moved_lines(&all),
                    answer_by(*due_on)
                )
            },
            wa(
                "xp_date_change_request",
                vec![
                    first,
                    milestone.clone(),
                    project.name.clone(),
                    day(*from),
                    day(*new),
                    reason.clone(),
                    answer_by(*due_on),
                ],
            ),
        ),
        F::DateChangeRequested {
            project,
            milestone,
            from,
            to: new,
            reason,
            due_on,
            ..
        } => (
            format!(
                "{}: the studio asks to move {milestone} to {}",
                project.name,
                day(*new)
            ),
            format!(
                "It is planned for {} now. Reason: \"{}\". Answer Yes or No {}.\nIf you say no, {milestone} stays on {}.",
                day(*from),
                sentence(reason),
                answer_by(*due_on),
                day(*from)
            ),
            wa(
                "xp_date_change_request",
                vec![
                    first,
                    milestone.clone(),
                    project.name.clone(),
                    day(*from),
                    day(*new),
                    reason.clone(),
                    answer_by(*due_on),
                ],
            ),
        ),
        F::ExtraRoundDecided {
            project,
            milestone,
            approved,
            reason,
        } => (
            if *approved {
                format!(
                    "{}: your extra round on {milestone} is approved",
                    project.name
                )
            } else {
                format!(
                    "{}: the studio declined the extra round on {milestone}",
                    project.name
                )
            },
            reason
                .as_ref()
                .map_or_else(String::new, |r| format!("Reason: \"{}\".", sentence(r))),
            wa(
                "xp_extra_round_decided",
                vec![
                    first,
                    milestone.clone(),
                    project.name.clone(),
                    if *approved { "approved" } else { "declined" }.to_string(),
                ],
            ),
        ),
        F::RoundNotCounted {
            project,
            round,
            limit,
            step,
            reason,
        } => (
            match step {
                None => format!(
                    "{}: round {round} won't count toward your {}",
                    project.name,
                    plural(i64::from(*limit), "round", "rounds")
                ),
                Some(step) => format!(
                    "{}: round {round} on {step} won't count toward your {}",
                    project.name,
                    plural(i64::from(*limit), "round", "rounds")
                ),
            },
            reason
                .as_ref()
                .map_or_else(String::new, |r| format!("Reason: \"{}\".", sentence(r))),
            None,
        ),
        F::ReviewReopened { project, milestone } => (
            format!(
                "{}: the studio reopened the review of {milestone}",
                project.name
            ),
            "You can look at it again, then approve it or send your changes.".to_string(),
            None,
        ),
        F::DatesMoved {
            project,
            milestone,
            due_on,
            arrived_on,
            studio,
            days,
            moves,
        } => (
            format!("New dates for {}", project.name),
            {
                let n = working_days(*days);
                let mut body = match arrived_on {
                    _ if *studio => format!(
                        "We have updated the plan: {milestone} and the steps after it move by {n}."
                    ),
                    Some(arrived) => format!(
                        "Thanks for your feedback on {milestone}. It reached us on {}, after the planned {}, so we have moved the remaining dates by {n} to give the team the full time.",
                        day(*arrived),
                        day(*due_on)
                    ),
                    None => format!(
                        "We are waiting for your feedback on {milestone}, planned for {}. To keep the work on track we have moved the remaining dates by {n}.",
                        day(*due_on)
                    ),
                };
                body.push_str(&moved_lines(moves));
                body.push_str("\nReply to this email if these dates don't work for you.");
                body
            },
            None,
        ),
        F::ProjectPaused {
            project,
            paused_on,
            reason,
        } => (
            format!("{} is on hold", project.name),
            format!(
                "We've put {} on hold from {}.{}\nWhile it's on hold you won't get reminders. We'll let you know when we pick it up again, and which dates change.",
                project.name,
                day(*paused_on),
                reason
                    .as_deref()
                    .map(str::trim)
                    .filter(|r| !r.is_empty())
                    .map_or_else(String::new, |r| format!(" {}.", sentence(r)))
            ),
            None,
        ),
        F::ProjectResumed {
            project,
            days,
            moves,
            has_plan,
            feedback,
        } => (
            format!("{} is back on", project.name),
            {
                // No "today": quiet hours or a long outage may hold the message overnight.
                let mut body = format!("We've picked {} up again.", project.name);
                if *days > 0 {
                    body.push_str(&format!(" It was on hold for {}", working_days(*days)));
                    if !moves.is_empty() {
                        body.push_str(&format!(
                            ", so the dates have moved by the same.{}",
                            moved_lines(moves)
                        ));
                    } else {
                        body.push('.');
                    }
                }
                if moves.is_empty() {
                    if *has_plan {
                        body.push_str(" The dates in your plan stay as they were.");
                    }
                    for (step, due) in feedback {
                        body.push_str(&format!(
                            "\nYour feedback on {step} is now due {}.",
                            day(*due)
                        ));
                    }
                }
                body
            },
            None,
        ),
        F::LateWarning {
            project,
            kind,
            milestone,
            due_on,
        } => match kind.as_str() {
            "due_tomorrow" => (
                format!("{}: {milestone} is due tomorrow", project.name),
                "Nothing is with the client for it yet.".to_string(),
                None,
            ),
            "client_late" => (
                format!(
                    "{}: the client's feedback on {milestone} is late",
                    project.name
                ),
                format!(
                    "It was due {}. Dates will be suggested when it arrives.",
                    day(*due_on)
                ),
                None,
            ),
            "plan_late" => (
                format!("{}: the client hasn't confirmed the plan", project.name),
                format!(
                    "It was due {}. Edit the dates and send the plan again if needed.",
                    day(*due_on)
                ),
                None,
            ),
            _ => (
                format!("{}: {milestone} is late", project.name),
                format!(
                    "It was due {}. Open the project to move the dates or keep them.",
                    day(*due_on)
                ),
                None,
            ),
        },
        F::FinalsReleased { project, label } => (
            format!("{}: your final files are ready to download", project.name),
            format!(
                "{}.\nThey are under Files in your project: press Download beside each file.",
                sentence(label)
            ),
            wa(
                "xp_finals_ready",
                vec![first, project.name.clone(), label.clone()],
            ),
        ),
        F::FinalsWithdrawn {
            project,
            label,
            reason,
        } => (
            format!("{}: {label} was replaced", project.name),
            format!(
                "We took {label} back to replace it: {}.\nThe Files tab in your project shows the files to use; we tell you when the new ones are ready.",
                sentence(reason)
            ),
            wa(
                "xp_finals_withdrawn",
                vec![first, label.clone(), project.name.clone(), reason.clone()],
            ),
        ),
        F::RecordedForYou {
            project,
            kind,
            decision,
            via,
            agreed_on,
            note,
            ..
        } => (
            format!(
                "{}: {} added by the studio",
                project.name,
                kind_label(kind)
            ),
            recorded_sentence(decision, *via, *agreed_on, note),
            wa(
                "xp_recorded_for_you",
                vec![
                    decision.clone(),
                    via_phrase(*via).to_string(),
                    day(*agreed_on),
                    note.clone(),
                ],
            ),
        ),
        F::StudioNote { project, note, .. } => (
            format!("{}: a note from the studio", project.name),
            format!("\"{note}\""),
            wa(
                "xp_studio_note",
                vec![first, project.name.clone(), note.clone()],
            ),
        ),
        F::Reminder {
            project,
            what,
            due_on,
            cannot_act,
            today,
            local_today,
            weekdays,
            holidays,
            delivery_on,
            contact,
            your_time,
            ..
        } => {
            let what_text = reminder_what_text(what, *cannot_act);
            let nobody = cannot_act.then(|| reminder_body(what, true));
            let calendar = crate::schedule::Calendar {
                weekdays,
                holidays,
            };
            let text = reminder_text(
                &project.name,
                &reminder_action(what, *cannot_act),
                reminder_ask(what),
                nobody.as_deref(),
                &ReminderTiming {
                    due: *due_on,
                    today: *today,
                    local_today: *local_today,
                    after_deadline: false,
                    your_time: *your_time,
                    cal: &calendar,
                    delivery_on: *delivery_on,
                    contact: contact.as_deref(),
                },
            );
            let (title, body, when) = (text.title, text.body, text.when);
            (
                title,
                body,
                wa(
                    "xp_reminder",
                    vec![first, project.name.clone(), what_text, when],
                ),
            )
        }
        F::ClientReady {
            project,
            milestone,
            version,
            who,
        } => (
            format!(
                "{}: {who} is done commenting on {milestone} V{version}",
                project.name
            ),
            "Read the comments and send them to the studio when you are ready.".to_string(),
            wa(
                "xp_client_ready",
                vec![
                    first,
                    who.clone(),
                    format!("{milestone} V{version}"),
                    project.name.clone(),
                ],
            ),
        ),
        F::FeedbackArrived {
            project,
            milestone,
            version,
            round,
            changes,
            client_name,
            recorded_by,
            over_limit,
            added,
            went_to,
        } => {
            let count = changes;
            let changes = if *added {
                plural(i64::from(*changes), "more change", "more changes")
            } else {
                plural(i64::from(*changes), "change", "changes")
            };
            let mut body = match recorded_by {
                Some(name) => format!("{changes} recorded for the client by {name}."),
                None => format!("{changes} from {client_name}."),
            };
            if *over_limit {
                body.push_str(" Over the limit: the client asks for an extra round.");
            }
            if !went_to.is_empty() {
                let it = if *count == 1 { "It" } else { "They" };
                body.push_str(&format!(" {it} went to {}.", went_to.join(", ")));
            }
            (
                if *added {
                    format!(
                        "{}: comments were added to round {round} on {milestone} V{version}",
                        project.name
                    )
                } else {
                    format!(
                        "{}: round {round} arrived on {milestone} V{version}",
                        project.name
                    )
                },
                body,
                wa(
                    "xp_feedback_arrived",
                    vec![
                        project.name.clone(),
                        round.to_string(),
                        format!("{milestone} V{version}"),
                        changes,
                    ],
                ),
            )
        }
        F::ClientApproved {
            project,
            milestone,
            version,
            items,
            recorded_by,
        } => {
            let mut title = match items {
                None => format!(
                    "{}: the client approved {milestone} V{version}",
                    project.name
                ),
                Some((k, total)) => format!(
                    "{}: the client approved {k} of {total} files in {milestone} V{version}",
                    project.name
                ),
            };
            if let Some(name) = recorded_by {
                title.push_str(&format!(" (recorded by {name})"));
            }
            let whatsapp = if items.is_none() {
                wa(
                    "xp_client_approved",
                    vec![
                        first,
                        format!("{milestone} V{version}"),
                        project.name.clone(),
                    ],
                )
            } else {
                None
            };
            (title, String::new(), whatsapp)
        }
        F::ExtraRoundRequested {
            project,
            milestone,
            round,
            limit,
        } => (
            format!(
                "{}: the client asks for an extra round on {milestone}",
                project.name
            ),
            format!("Round {round} is over the limit of {limit}. Approve or decline it."),
            wa(
                "xp_extra_round_requested",
                vec![
                    project.name.clone(),
                    round.to_string(),
                    milestone.clone(),
                    limit.to_string(),
                ],
            ),
        ),
        F::PlanConfirmed {
            project,
            client_name,
            confirmed_on,
            recorded_by,
        } => (
            match recorded_by {
                Some(name) => format!(
                    "{}: the client's confirmation was recorded by {name}",
                    project.name
                ),
                None => format!("{}: {client_name} confirmed the plan", project.name),
            },
            String::new(),
            wa(
                "xp_plan_confirmed",
                vec![
                    project.name.clone(),
                    // QA-10: a confirmation recorded for the client says so.
                    match recorded_by {
                        Some(name) => format!("the client (recorded by {name})"),
                        None => client_name.clone(),
                    },
                    day(*confirmed_on),
                ],
            ),
        ),
        F::PlanQuestion {
            project,
            client_name,
            text,
        } => (
            format!("{}: {client_name} has a question about the plan", project.name),
            format!(
                "\"{}\" The plan stays as it was sent until you change it.",
                defang_links(text)
            ),
            None,
        ),
        F::DateChangeAnswered {
            project,
            milestone,
            to: date,
            approved,
            note,
            steps,
        } => {
            let verb = if *approved { "approved" } else { "declined" };
            let note = note
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .map_or_else(String::new, |n| format!("Note: \"{n}\""));
            let mut lines: Vec<String> = steps
                .iter()
                .map(|(name, from, to)| {
                    if *approved {
                        format!("{name}: {} (was {})", day(*to), day(*from))
                    } else {
                        format!("{name} stays on {} (asked: {})", day(*from), day(*to))
                    }
                })
                .collect();
            if !note.is_empty() {
                lines.push(note);
            }
            // "agreed to move {Hero film to Tue 19 Jan and Delivery} to {Wed 27 Jan}".
            let (what, until) = match steps.last() {
                Some((_, _, last)) => {
                    let until = day(*last);
                    let all = moving(steps);
                    let what = all
                        .strip_suffix(&format!(" to {until}"))
                        .unwrap_or(&all)
                        .to_string();
                    (what, until)
                }
                None => (milestone.clone(), day(*date)),
            };
            (
                if steps.is_empty() {
                    format!("{}: the client {verb} moving {what} to {until}", project.name)
                } else {
                    format!("{}: the client {verb} the new dates", project.name)
                },
                lines.join("\n"),
                wa(
                    if *approved {
                        "xp_date_change_approved"
                    } else {
                        "xp_date_change_declined"
                    },
                    vec![project.name.clone(), what, until],
                ),
            )
        }
        F::AssignedToYou {
            project,
            item,
            span,
            notes,
        } => {
            let title = if batch_count > 1 {
                format!("{}: {batch_count} changes are yours", project.name)
            } else if let Some((from, to)) = span {
                format!("{}: {item} is yours ({})", project.name, range(*from, *to))
            } else {
                format!("{}: {item} is yours", project.name)
            };
            let what = if batch_count > 1 {
                format!("{batch_count} items")
            } else {
                item.clone()
            };
            (
                title,
                notes.join("\n"),
                // The template has no room for a reason: it is in the app and the email.
                wa(
                    "xp_assigned",
                    vec![project.name.clone(), what],
                ),
            )
        }
        F::DatesChanged {
            project,
            name,
            start,
            end,
            client_approval,
        } => {
            let mut title = if batch_count > 1 {
                format!(
                    "{}: {batch_count} of your items have new dates",
                    project.name
                )
            } else {
                format!("{}: {name} now runs {}", project.name, range(*start, *end))
            };
            if *client_approval {
                title.push_str(" (the client agreed the new date)");
            }
            (title, String::new(), None)
        }
        F::NoLongerYours { project, item } => (
            format!("{}: {item} is no longer yours", project.name),
            "It was given to someone else, so you can leave it.".to_string(),
            None,
        ),
        F::HandedOver {
            project,
            milestone,
            comments,
            by,
            to,
            reason,
        } => (
            format!(
                "{} on {} went to {to}",
                plural(i64::from(*comments), "comment", "comments"),
                project.name
            ),
            {
                let them = if *comments == 1 { "it" } else { "them" };
                let why = reason
                    .as_ref()
                    .map_or_else(|| ".".to_string(), |r| format!(": “{}”", defang_links(r)));
                format!("{milestone}. {by} passed {them} on{why}")
            },
            None,
        ),
        F::ArtistShared {
            project,
            milestone,
            version,
            company,
            by,
            qc_by,
        } => (
            match qc_by {
                Some(checker) => format!(
                    "{by} shared {milestone}, Version {version} with {company}, QC passed by {checker}"
                ),
                None => format!(
                    "{by} shared {milestone}, Version {version} with {company}, without QC"
                ),
            },
            project.name.clone(),
            None,
        ),
        F::ShareFailed {
            project,
            milestone,
            draft,
            company,
            code,
            by,
        } => {
            let pressed = match by {
                Some(by) => format!("{by} pressed share. "),
                None => String::new(),
            };
            (
                format!(
                    "{}: {milestone}, Draft {draft} was not shared with {company}",
                    project.name
                ),
                format!(
                    "{pressed}{} The client saw nothing of it.",
                    share_refused(code, by.is_some())
                ),
                None,
            )
        }
        F::QcRequested {
            project,
            draft,
            asked_by,
            look_at,
        } => (
            format!("{}: {asked_by} asks you to check {draft}", project.name),
            look_at
                .as_ref()
                .map(|t| format!("Look at: {t}"))
                .unwrap_or_default(),
            wa(
                "xp_qc_request",
                vec![
                    recipient_first_name.to_string(),
                    asked_by.clone(),
                    draft.clone(),
                    project.name.clone(),
                ],
            ),
        ),
        F::QcAnswered {
            project,
            draft,
            checker,
            passed,
        } => {
            let answer = if *passed {
                format!("passed by {checker}")
            } else {
                format!("needs work, says {checker}")
            };
            (
                format!("{}: {draft} {answer}", project.name),
                if *passed {
                    String::new()
                } else {
                    "The comments are on the version. Only the studio sees them.".to_string()
                },
                wa(
                    "xp_qc_answer",
                    vec![
                        recipient_first_name.to_string(),
                        draft.clone(),
                        project.name.clone(),
                        answer,
                    ],
                ),
            )
        }
        F::QcEnded {
            project,
            draft,
            why,
        } => {
            let (title, body) = match why {
                QcEnd::ChangedAfterPass => (
                    format!("{draft} changed after you passed it"),
                    "It counts as not checked again. Nothing to do for you until somebody asks.",
                ),
                QcEnd::Changed => (
                    format!("{draft} no longer waits for your check"),
                    "Its files changed. You hear again if somebody asks.",
                ),
                QcEnd::Gone => (
                    format!("{draft} no longer waits for your check"),
                    "It was shared, deleted or its project was archived. Nothing to do for you.",
                ),
                QcEnd::CheckerLeft { checker } => (
                    format!("{checker} can no longer check {draft}"),
                    "You can ask somebody else.",
                ),
            };
            (
                format!("{}: {title}", project.name),
                body.to_string(),
                None,
            )
        }
        F::AccessEnding { ends_on } => (
            format!("Your access to the portal ends on {}", day(*ends_on)),
            "You can sign in until the end of that day, India time. If you need longer, ask the person at the studio you work with."
                .to_string(),
            None,
        ),
        F::ClientLate {
            project,
            days,
            evidence,
        } => (
            format!(
                "{}: client feedback arrived {} late",
                project.name,
                plural(*days, "day", "days")
            ),
            format!("{evidence}\nMove dates? The project page shows what would move."),
            None,
        ),
        F::RecordedByColleague {
            project,
            recorder,
            decision,
            via,
            agreed_on,
            note,
            ..
        } => (
            format!("{}: {recorder} recorded {decision}", project.name),
            format!(
                "Agreed {}, {}. Note: \"{note}\"",
                via_phrase(*via),
                day(*agreed_on)
            ),
            None,
        ),
        F::WhatsAppReply {
            client_name,
            projects,
            text,
        } => (
            if projects.is_empty() {
                format!("WhatsApp from {client_name}")
            } else {
                format!("WhatsApp from {client_name} ({})", projects.join(", "))
            },
            format!("\"{}\"", defang_links(text)),
            None,
        ),
        F::DoubleBooked {
            person,
            from,
            to: until,
            items,
        } => (
            format!("{person} is double-booked {}", range(*from, *until)),
            items.join("; "),
            None,
        ),
        F::Digest { date, text } => (
            format!("Studio summary, {}", day(*date)),
            text.clone(),
            None,
        ),
        F::AdminAlert { title, detail } => (
            format!("Portal alert: {title}"),
            detail.clone(),
            wa("xp_admin_alert", vec![first, title.clone(), detail.clone()]),
        ),
        F::Test => (
            "Test message from the Xperienz portal".to_string(),
            "If you can read this, messages reach you here.".to_string(),
            wa("xp_test", vec![first]),
        ),
    };
    debug_assert!(
        spec(f.key()).audience.is_none_or(|a| a == to),
        "composing {:?} for the wrong side",
        f.key()
    );
    let email_text = if body.is_empty() {
        title.clone()
    } else {
        format!("{title}\n\n{body}")
    };
    let email_html = email_html(&title, &body, "", "", "");
    let whatsapp = if spec(f.key()).whatsapp.is_some() {
        whatsapp
    } else {
        None
    };
    Composed {
        email_subject: title.clone(),
        title,
        body,
        email_text,
        email_html,
        whatsapp,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify::templates;

    fn lumen() -> ProjectLabel {
        ProjectLabel {
            code: "LUM".into(),
            name: "Lumen film".into(),
        }
    }

    #[test]
    fn recorded_for_you_sentence_is_exact_and_names_no_one() {
        let c = compose(
            &EventFacts::RecordedForYou {
                project: lumen(),
                entry: HistoryEntryId::new(),
                kind: "plan_confirmed".into(),
                decision: "confirmation of the plan for Lumen film".into(),
                via: Via::Call,
                agreed_on: NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
                note: "Asha confirmed all dates".into(),
            },
            Side::Client,
            "Asha",
            1,
        );
        assert_eq!(
            c.body,
            "Added by the studio: confirmation of the plan for Lumen film, agreed on a call, Mon 30 Nov. Note from the studio: \"Asha confirmed all dates\". If this isn't right, reply to the studio."
        );
        assert_eq!(c.title, "Lumen film: plan confirmation added by the studio");
        let wa = c.whatsapp.unwrap();
        assert_eq!(wa.template, "xp_recorded_for_you");
        assert_eq!(wa.params.len(), templates::get(wa.template).unwrap().params);
    }

    fn d(m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, m, day).unwrap()
    }

    #[test]
    fn ranges_read_short() {
        assert_eq!(range(d(12, 2), d(12, 5)), "2–5 Dec");
        assert_eq!(range(d(11, 30), d(12, 3)), "30 Nov–3 Dec");
        assert_eq!(range(d(12, 2), d(12, 2)), "Wed 2 Dec");
    }

    #[test]
    fn every_recordable_kind_has_a_phrase_and_unknown_kinds_have_none() {
        let facts = serde_json::json!({
            "milestone_name": "Lighting", "version_client_number": 3, "round": 2,
            "comments": 9, "items_approved": 4, "to": "2026-12-14",
        });
        let want = [
            ("plan_confirmed", "confirmation of the plan for Lumen film"),
            (
                "date_change_approved",
                "approval of moving Lighting in Lumen film to Mon 14 Dec",
            ),
            (
                "date_change_declined",
                "decline of moving Lighting in Lumen film to Mon 14 Dec",
            ),
            (
                "feedback_sent",
                "round 2 of feedback on Lighting V3 in Lumen film (9 changes)",
            ),
            (
                "items_approved",
                "approval of 4 files of Lighting V3 in Lumen film",
            ),
            ("version_approved", "approval of Lighting V3 in Lumen film"),
            (
                "extra_round_requested",
                "a request for an extra round on Lighting in Lumen film",
            ),
            (
                "changes_checked",
                "your check of the changes in Lighting V3 of Lumen film",
            ),
        ];
        assert_eq!(want.len(), RECORDABLE_KINDS.len());
        for (kind, phrase) in want {
            assert!(RECORDABLE_KINDS.contains(&kind), "{kind}");
            assert_eq!(
                decision_phrase(kind, "Lumen film", &facts, true).as_deref(),
                Some(phrase)
            );
        }
        assert_eq!(
            decision_phrase("changes_checked", "Lumen film", &facts, false).as_deref(),
            Some("check of the changes in Lighting V3 of Lumen film")
        );
        assert_eq!(decision_phrase("finals_released", "x", &facts, true), None);
    }

    #[test]
    fn colleague_notice_names_the_recorder_for_the_studio_only() {
        let c = compose(
            &EventFacts::RecordedByColleague {
                project: lumen(),
                entry: HistoryEntryId::new(),
                recorder: "Lena".into(),
                decision: "confirmation of the plan for Lumen film".into(),
                via: Via::Call,
                agreed_on: d(11, 30),
                note: "Asha confirmed".into(),
            },
            Side::Studio,
            "Ada",
            1,
        );
        assert_eq!(
            c.title,
            "Lumen film: Lena recorded confirmation of the plan for Lumen film"
        );
        assert_eq!(
            c.body,
            "Agreed on a call, Mon 30 Nov. Note: \"Asha confirmed\""
        );
    }

    #[test]
    fn email_layout_escapes_and_links() {
        let h = email_html(
            "<b>t</b>",
            "<script>x</script>",
            "Open",
            "https://p.x/n/1?a=1&b=2",
            "Why. Change what you get: https://p.x/settings",
        );
        assert!(!h.contains("<script>") && !h.contains("<b>t"));
        assert!(h.contains("&lt;script&gt;"));
        assert!(h.contains("href=\"https://p.x/n/1?a=1&amp;b=2\""));
        assert!(h.contains("#E26F26"));
        assert!(h.contains(
            "<a href=\"https://p.x/settings\" style=\"color:#6b6560\">Change what you get</a>"
        ));
        assert!(!email_html("t", "", "", "", "").contains("<a "));
    }

    #[test]
    fn footer_links_only_the_portals_own_urls() {
        // S-11: a project named after another site stays text; the notifier's links work.
        let h = email_html(
            "t",
            "",
            "Open",
            "https://p.x/n/1",
            "You get this because you're on https://evil.example/login. Change what you get: https://p.x/settings",
        );
        assert!(!h.contains("href=\"https://evil.example"), "{h}");
        assert!(h.contains("<a href=\"https://p.x/settings\""));
    }

    #[test]
    fn qc_reads_as_colleagues_talk() {
        let draft = || "Film, Draft 2".to_string();
        let c = compose(
            &EventFacts::QcRequested {
                project: lumen(),
                draft: draft(),
                asked_by: "Arjun Mehta".into(),
                look_at: Some("The label in shot 3".into()),
            },
            Side::Studio,
            "Meera",
            1,
        );
        assert_eq!(
            c.title,
            "Lumen film: Arjun Mehta asks you to check Film, Draft 2"
        );
        assert_eq!(c.body, "Look at: The label in shot 3");
        let w = c.whatsapp.unwrap();
        assert_eq!(
            w.params,
            ["Meera", "Arjun Mehta", "Film, Draft 2", "Lumen film"]
        );
        for (passed, says) in [
            (true, "passed by Meera Nair"),
            (false, "needs work, says Meera Nair"),
        ] {
            let c = compose(
                &EventFacts::QcAnswered {
                    project: lumen(),
                    draft: draft(),
                    checker: "Meera Nair".into(),
                    passed,
                },
                Side::Studio,
                "Arjun",
                1,
            );
            assert_eq!(c.title, format!("Lumen film: Film, Draft 2 {says}"));
            let w = c.whatsapp.unwrap();
            assert_eq!(w.params, ["Arjun", "Film, Draft 2", "Lumen film", says]);
            assert_eq!(w.params.len(), templates::get(w.template).unwrap().params);
        }
        for (why, title) in [
            (
                QcEnd::ChangedAfterPass,
                "Film, Draft 2 changed after you passed it",
            ),
            (
                QcEnd::Changed,
                "Film, Draft 2 no longer waits for your check",
            ),
            (QcEnd::Gone, "Film, Draft 2 no longer waits for your check"),
            (
                QcEnd::CheckerLeft {
                    checker: "Meera Nair".into(),
                },
                "Meera Nair can no longer check Film, Draft 2",
            ),
        ] {
            let f = EventFacts::QcEnded {
                project: lumen(),
                draft: draft(),
                why,
            };
            let c = compose(&f, Side::Studio, "Meera", 1);
            assert_eq!(c.title, format!("Lumen film: {title}"));
            assert!(c.whatsapp.is_none());
        }
    }

    #[test]
    fn assigned_work_reads_with_its_dates() {
        let c = compose(
            &EventFacts::AssignedToYou {
                project: lumen(),
                item: "Hero shot".into(),
                span: Some((d(12, 2), d(12, 5))),
                notes: vec![],
            },
            Side::Studio,
            "Arjun",
            1,
        );
        assert_eq!(c.title, "Lumen film: Hero shot is yours (2–5 Dec)");
        let c = compose(
            &EventFacts::AssignedToYou {
                project: lumen(),
                item: "Hero shot".into(),
                span: Some((d(12, 2), d(12, 5))),
                notes: vec![],
            },
            Side::Studio,
            "Arjun",
            3,
        );
        assert_eq!(c.title, "Lumen film: 3 changes are yours");
    }

    fn compose_client(f: &EventFacts) -> Composed {
        compose(f, Side::Client, "Asha", 1)
    }

    #[test]
    fn plurals_and_full_stops_read_right() {
        let c = compose(
            &EventFacts::FeedbackArrived {
                project: lumen(),
                milestone: "Lighting".into(),
                version: 3,
                round: 1,
                changes: 1,
                client_name: "Asha".into(),
                recorded_by: None,
                over_limit: false,
                added: false,
                went_to: vec![],
            },
            Side::Studio,
            "Lena",
            1,
        );
        assert_eq!(c.body, "1 change from Asha.");
        assert_eq!(c.whatsapp.unwrap().params[3], "1 change");
        let c = compose(
            &EventFacts::FeedbackArrived {
                project: lumen(),
                milestone: "Lighting".into(),
                version: 3,
                round: 1,
                changes: 2,
                client_name: "Asha".into(),
                recorded_by: None,
                over_limit: false,
                added: true,
                went_to: vec![],
            },
            Side::Studio,
            "Lena",
            1,
        );
        assert_eq!(
            c.title,
            "Lumen film: comments were added to round 1 on Lighting V3"
        );
        assert_eq!(c.body, "2 more changes from Asha.");
        let c = compose_client(&EventFacts::ClientReady {
            project: lumen(),
            milestone: "Lighting".into(),
            version: 3,
            who: "Dev".into(),
        });
        assert_eq!(c.title, "Lumen film: Dev is done commenting on Lighting V3");
        assert_eq!(
            c.whatsapp.unwrap().params,
            vec!["Asha", "Dev", "Lighting V3", "Lumen film"]
        );
        let c = compose_client(&EventFacts::RoundNotCounted {
            project: lumen(),
            round: 2,
            limit: 1,
            step: None,
            reason: Some("Typo fixes.".into()),
        });
        assert_eq!(
            c.title,
            "Lumen film: round 2 won't count toward your 1 round"
        );
        assert_eq!(c.body, "Reason: \"Typo fixes\".");
        // Rounds counted on each step: the step's own count, its limit and its name.
        let c = compose_client(&EventFacts::RoundNotCounted {
            project: lumen(),
            round: 2,
            limit: 2,
            step: Some("Hero film".into()),
            reason: None,
        });
        assert_eq!(
            c.title,
            "Lumen film: round 2 on Hero film won't count toward your 2 rounds"
        );
        let c = compose(
            &EventFacts::ClientLate {
                project: lumen(),
                days: 1,
                evidence: "Due Mon 1 Dec.".into(),
            },
            Side::Studio,
            "Lena",
            1,
        );
        assert_eq!(c.title, "Lumen film: client feedback arrived 1 day late");
        assert_eq!(
            c.body,
            "Due Mon 1 Dec.\nMove dates? The project page shows what would move."
        );
        let c = compose_client(&EventFacts::FinalsWithdrawn {
            project: lumen(),
            label: "Final 1".into(),
            reason: "A frame was missing.".into(),
        });
        // UX review 11.6: the portal's words and what happens next.
        assert_eq!(
            c.body,
            "We took Final 1 back to replace it: A frame was missing.\nThe Files tab in your project shows the files to use; we tell you when the new ones are ready."
        );
        assert!(!c.body.contains(".."));
        let c = compose_client(&EventFacts::FinalsReleased {
            project: lumen(),
            label: "Final 1.".into(),
        });
        // UX review 11.6: what happens next, in the portal's words; still no double stop.
        assert_eq!(
            c.body,
            "Final 1.\nThey are under Files in your project: press Download beside each file."
        );
        assert!(!c.body.contains(".."));
    }

    #[test]
    fn review_ready_without_a_date_never_says_by_soon() {
        let c = compose_client(&EventFacts::ReviewReady {
            project: lumen(),
            milestone: "Lighting".into(),
            version: 3,
            due_on: None,
        });
        let wa = c.whatsapp.unwrap();
        assert_eq!(wa.params[3], "as soon as you can");
        let with = compose_client(&EventFacts::ReviewReady {
            project: lumen(),
            milestone: "Lighting".into(),
            version: 3,
            due_on: Some(d(12, 2)),
        });
        assert_eq!(with.whatsapp.unwrap().params[3], "by Wed 2 Dec");
    }

    #[test]
    fn delays_are_told_plainly_without_blame() {
        let j = |day: u32| NaiveDate::from_ymd_opt(2027, 1, day).unwrap();
        let moves = vec![
            ("Hero film".to_string(), j(15), j(20)),
            ("Delivery".to_string(), j(22), j(27)),
        ];
        let c = compose_client(&EventFacts::DatesMoved {
            project: lumen(),
            milestone: "Look".into(),
            due_on: j(4),
            arrived_on: Some(j(7)),
            studio: false,
            days: 3,
            moves: moves.clone(),
        });
        assert_eq!(c.title, "New dates for Lumen film");
        assert!(c.body.starts_with("Thanks for your feedback on Look. It reached us on Thu 7 Jan, after the planned Mon 4 Jan, so we have moved the remaining dates by 3 working days"), "{}", c.body);
        assert!(
            c.body.contains("\nHero film: Wed 20 Jan (was Fri 15 Jan)"),
            "{}",
            c.body
        );
        assert!(!c.body.contains("late"), "no blame: {}", c.body);
        assert!(c.whatsapp.is_none());
        let c = compose_client(&EventFacts::ProjectPaused {
            project: lumen(),
            paused_on: j(11),
            reason: Some("Waiting for the new packaging artwork.".into()),
        });
        assert_eq!(c.title, "Lumen film is on hold");
        assert!(c.body.starts_with("We've put Lumen film on hold from Mon 11 Jan. Waiting for the new packaging artwork.\n"), "{}", c.body);
        let c = compose_client(&EventFacts::ProjectResumed {
            project: lumen(),
            days: 10,
            moves: moves.clone(),
            has_plan: true,
            feedback: vec![],
        });
        assert_eq!(c.title, "Lumen film is back on");
        assert_eq!(
            c.body,
            "We've picked Lumen film up again. It was on hold for 10 working days, so the dates have moved by the same.\nHero film: Wed 20 Jan (was Fri 15 Jan)\nDelivery: Wed 27 Jan (was Fri 22 Jan)"
        );
        // Dates kept: the plan stays, and a feedback day that moved says so.
        let kept = |days, has_plan, feedback| {
            compose_client(&EventFacts::ProjectResumed {
                project: lumen(),
                days,
                moves: vec![],
                has_plan,
                feedback,
            })
            .body
        };
        assert_eq!(
            kept(10, true, vec![("Look".into(), j(20))]),
            "We've picked Lumen film up again. It was on hold for 10 working days. The dates in your plan stay as they were.\nYour feedback on Look is now due Wed 20 Jan."
        );
        assert_eq!(
            kept(0, true, vec![]),
            "We've picked Lumen film up again. The dates in your plan stay as they were."
        );
        assert_eq!(kept(0, false, vec![]), "We've picked Lumen film up again.");
        // One answer for several dates is one message, for the client and for the studio.
        assert_eq!(
            group_decision_phrase(true, "Lumen film", &moves),
            "approval of moving Hero film to Wed 20 Jan and Delivery to Wed 27 Jan in Lumen film"
        );
        let answered = |approved, note: Option<&str>| {
            compose(
                &EventFacts::DateChangeAnswered {
                    project: lumen(),
                    milestone: "Hero film".into(),
                    to: j(20),
                    approved,
                    note: note.map(str::to_string),
                    steps: moves.clone(),
                },
                Side::Studio,
                "Lena",
                1,
            )
        };
        let a = answered(true, Some("Fine by us"));
        assert_eq!(a.title, "Lumen film: the client approved the new dates");
        assert_eq!(
            a.body,
            "Hero film: Wed 20 Jan (was Fri 15 Jan)\nDelivery: Wed 27 Jan (was Fri 22 Jan)\nNote: \"Fine by us\""
        );
        assert_eq!(
            a.whatsapp.unwrap().params,
            vec![
                "Lumen film",
                "Hero film to Wed 20 Jan and Delivery",
                "Wed 27 Jan"
            ]
        );
        assert_eq!(
            answered(false, None).body,
            "Hero film stays on Fri 15 Jan (asked: Wed 20 Jan)\nDelivery stays on Fri 22 Jan (asked: Wed 27 Jan)"
        );
        // The studio is late: one tactful message for the whole ask.
        let c = compose_client(&EventFacts::DateChangeRequested {
            project: lumen(),
            milestone: "Hero film".into(),
            from: j(15),
            to: j(19),
            reason: "We need a little more time on Hero film to get it right.".into(),
            due_on: None,
            more: vec![("Delivery".into(), j(22), j(27))],
        });
        assert_eq!(c.title, "Lumen film: a new date for Hero film");
        assert!(
            c.body.contains("\nDelivery: Wed 27 Jan (was Fri 22 Jan)"),
            "{}",
            c.body
        );
        let w = compose(
            &EventFacts::LateWarning {
                project: lumen(),
                kind: "due_tomorrow".into(),
                milestone: "Hero film".into(),
                due_on: j(15),
            },
            Side::Studio,
            "Lena",
            1,
        );
        assert_eq!(w.title, "Lumen film: Hero film is due tomorrow");
    }

    #[test]
    fn date_change_request_says_what_is_planned_now() {
        let c = compose_client(&EventFacts::DateChangeRequested {
            project: lumen(),
            milestone: "Lighting".into(),
            from: d(12, 12),
            to: d(12, 15),
            reason: "Late pack shots.".into(),
            due_on: None,
            more: vec![],
        });
        // UX review 11.6: the portal's Yes or No, and what a No means.
        assert_eq!(
            c.body,
            "It is planned for Sat 12 Dec now. Reason: \"Late pack shots\". Answer Yes or No in the portal.\nIf you say no, Lighting stays on Sat 12 Dec."
        );
    }

    #[test]
    fn recorded_subject_names_the_kind_and_the_colleague_notice_is_short() {
        let c = compose_client(&EventFacts::RecordedForYou {
            project: lumen(),
            entry: HistoryEntryId::new(),
            kind: "plan_confirmed".into(),
            decision: "confirmation of the plan for Lumen film".into(),
            via: Via::Call,
            agreed_on: d(11, 30),
            note: "Asha confirmed".into(),
        });
        assert_eq!(c.title, "Lumen film: plan confirmation added by the studio");
        let c = compose(
            &EventFacts::RecordedByColleague {
                project: lumen(),
                entry: HistoryEntryId::new(),
                recorder: "Lena".into(),
                decision: "confirmation of the plan for Lumen film".into(),
                via: Via::Call,
                agreed_on: d(11, 30),
                note: "Asha confirmed".into(),
            },
            Side::Studio,
            "Ada",
            1,
        );
        assert_eq!(
            c.title,
            "Lumen film: Lena recorded confirmation of the plan for Lumen film"
        );
        assert_eq!(
            c.body,
            "Agreed on a call, Mon 30 Nov. Note: \"Asha confirmed\""
        );
    }

    #[test]
    fn forwarded_links_are_defanged() {
        assert_eq!(
            defang_links("see https://evil.example.com/x?a=1 and www.other.org now"),
            "see hxxps://evil[.]example[.]com/x?a=1 and www[.]other[.]org now"
        );
        assert_eq!(
            defang_links("no links, just 3.5 days"),
            "no links, just 3.5 days"
        );
        assert_eq!(defang_links("a\nHTTP://X.IO"), "a\nhxxp://X[.]IO");
        // XSEC-13: what a mail client links on its own, and lookalike dots.
        for (text, inert) in [
            ("go to evil.com, now", "go to evil[.]com, now"),
            ("(https://evil.io)", "(hxxps://evil[.]io)"),
            ("mail a.b@evil.io", "mail a[.]b[@]evil[.]io"),
            ("mailto:a@evil.io", "mailto[:]a[@]evil[.]io"),
            ("tel:+919812345678", "tel[:]+919812345678"),
            ("evil\u{3002}com/x", "evil[.]com/x"),
            ("10.0.0.7/login\tevil.co", "10[.]0[.]0[.]7/login\tevil[.]co"),
            ("ftp://evil.io", "ftp[:]//evil[.]io"),
        ] {
            assert_eq!(defang_links(text), inert, "{text}");
        }
        for plain in [
            "Call at 14:30. Thanks.",
            "V1.2 is 3.5 s long",
            "e.g. the lobby",
            "Note: ok",
        ] {
            assert_eq!(defang_links(plain), plain);
        }
    }

    #[test]
    fn due_wording_follows_the_dates_not_the_step() {
        // NOTIFY-1: a Friday reminder for a Monday due day says the date, not "tomorrow".
        assert_eq!(due_when(d(12, 7), d(12, 4), d(12, 4)), "due Mon 7 Dec");
        assert_eq!(due_when(d(12, 7), d(12, 6), d(12, 6)), "due tomorrow");
        assert_eq!(due_when(d(12, 7), d(12, 7), d(12, 7)), "due today");
        // NOTIFY-2: a message read after its day says it was due.
        assert_eq!(due_when(d(12, 3), d(12, 4), d(12, 4)), "was due Thu 3 Dec");
        // NOTIFY-16: the studio day has begun, the person's has not: the date, not "today".
        assert_eq!(due_when(d(12, 3), d(12, 3), d(12, 2)), "due Thu 3 Dec");
        let (title, when) = reminder_line(
            "Lumen film",
            "confirming the plan",
            d(12, 1),
            d(12, 4),
            d(12, 4),
        );
        assert_eq!(title, "Lumen film: confirming the plan was due Tue 1 Dec");
        assert_eq!(when, "was due Tue 1 Dec");
        // Owner answer: when nobody at the client can finish it, the text names who must.
        let what = reminder_what_text(&ReminderWhat::Plan, true);
        assert!(what.contains("a client lead or the studio has to act"));
        assert!(!what.contains("your"));
    }

    const MON_SAT: [chrono::Weekday; 6] = {
        use chrono::Weekday::*;
        [Mon, Tue, Wed, Thu, Fri, Sat]
    };

    /// The studio's calendar in these tests: Monday to Saturday, no holidays.
    fn studio() -> crate::schedule::Calendar<'static> {
        crate::schedule::Calendar {
            weekdays: &MON_SAT,
            holidays: &[],
        }
    }

    fn hero(today: NaiveDate, delivery: Option<NaiveDate>) -> (Composed, ReminderText) {
        let what = ReminderWhat::Feedback {
            milestone: "Hero film".into(),
            version: 1,
        };
        let c = compose_client(&EventFacts::Reminder {
            project: lumen(),
            what: what.clone(),
            step: Step::DueDay,
            due_on: d(12, 7),
            cannot_act: false,
            today,
            local_today: today,
            weekdays: MON_SAT.to_vec(),
            holidays: vec![],
            delivery_on: delivery,
            contact: None,
            your_time: false,
        });
        let t = reminder_text(
            "Lumen film",
            &reminder_action(&what, false),
            reminder_ask(&what),
            None,
            &ReminderTiming {
                due: d(12, 7),
                today,
                local_today: today,
                after_deadline: false,
                your_time: false,
                cal: &studio(),
                delivery_on: delivery,
                contact: None,
            },
        );
        (c, t)
    }

    /// The words' late count is the bar's (`urgency().late`) on the calendar as it is when the
    /// message is made, also when a holiday was added after the reminder was written.
    #[test]
    fn the_late_words_equal_the_bars_count_on_the_live_calendar() {
        use crate::schedule::Calendar;
        use chrono::Weekday::*;
        let week = [Mon, Tue, Wed, Thu, Fri, Sat];
        // A holiday added after the reminder was written is in the later lists: the calendar is
        // the one of the day of sending, so the count follows it.
        let holiday_lists: [Vec<NaiveDate>; 3] =
            [vec![], vec![d(12, 9)], vec![d(12, 9), d(12, 14)]];
        for holidays in &holiday_lists {
            let cal = Calendar {
                weekdays: &week,
                holidays,
            };
            for due in 1..=14 {
                for today in 1..=28 {
                    let (due, today) = (d(12, due), d(12, today));
                    let live = crate::urgency::urgency(due, due, today, None, &cal).late;
                    let t = reminder_text(
                        "P",
                        "review X",
                        "Please",
                        None,
                        &ReminderTiming {
                            due,
                            today,
                            local_today: today,
                            after_deadline: false,
                            your_time: false,
                            cal: &cal,
                            delivery_on: None,
                            contact: None,
                        },
                    );
                    assert_eq!(t.late, live, "{due} {today} {holidays:?}");
                    // The title says the same number (singular or plural), only when late.
                    let words: u32 = t
                        .title
                        .split_once(" day")
                        .and_then(|(n, _)| n.parse().ok())
                        .unwrap_or(0);
                    assert_eq!(words, live, "{due} {today} {holidays:?}");
                }
            }
        }
    }

    /// D15: on the last day, read after 18:00 IST (a client behind IST), the message asks for the
    /// answer today in their own day: no deadline that has passed, nothing "late".
    #[test]
    fn the_last_day_after_the_ist_deadline_names_no_passed_time() {
        let cal = studio();
        let text = reminder_text(
            "P",
            "review X",
            "Please",
            None,
            &ReminderTiming {
                due: d(12, 9),
                today: d(12, 9),
                local_today: d(12, 9),
                after_deadline: true,
                your_time: false,
                cal: &cal,
                delivery_on: None,
                contact: None,
            },
        );
        assert_eq!(text.title, "Last day today: review X");
        assert_eq!(text.body, "P: We need your answer today.");
        assert_eq!(text.late, 0);
        assert!(!text.among.contains("18:00") && !text.among.contains("late"));
        let ist = crate::clock::studio_tz();
        let at = |h| {
            chrono::TimeZone::with_ymd_and_hms(&ist, 2026, 12, 9, h, 0, 0)
                .unwrap()
                .with_timezone(&chrono::Utc)
        };
        assert!(!past_ist_deadline(at(17)));
        assert!(past_ist_deadline(at(19)));
    }

    /// D15, round 2 (4.2): the evening-before reminder of a client behind IST names their own last
    /// day, never "18:00 IST" (07:30 in New York); read on that day itself, "today", never late.
    #[test]
    fn the_evening_before_names_the_clients_own_last_day() {
        let cal = studio();
        let at = |due, today, local_today| {
            reminder_text(
                "P",
                "review X",
                "Please approve it, or send your changes",
                None,
                &ReminderTiming {
                    due,
                    today,
                    local_today,
                    after_deadline: false,
                    your_time: true,
                    cal: &cal,
                    delivery_on: Some(d(12, 30)),
                    contact: None,
                },
            )
        };
        // Wed 23 Dec, 18:00 in New York: Thu 24 Dec, 04:30 in IST.
        let t = at(d(12, 24), d(12, 24), d(12, 23));
        assert_eq!(
            t.title,
            "Last day tomorrow, Thu 24 Dec (your time): review X"
        );
        assert_eq!(t.when, "last day tomorrow, Thu 24 Dec (your time)");
        assert_eq!(
            t.body,
            "P: Please approve it, or send your changes by the end of Thu 24 Dec, your time."
        );
        assert_eq!(
            t.among,
            "the next has its last day tomorrow, Thu 24 Dec (your time)"
        );
        assert!(!format!("{t:?}").contains("IST"), "{t:?}");
        assert_eq!(t.late, 0);
        // London at 18:00 is still Wed 23 Dec in IST too: the same words.
        assert_eq!(at(d(12, 24), d(12, 23), d(12, 23)).title, t.title);
        // The eve of a Monday is a Sunday, not a working day: still their "tomorrow".
        assert_eq!(
            at(d(12, 28), d(12, 28), d(12, 27)).title,
            "Last day tomorrow, Mon 28 Dec (your time): review X"
        );
        // Read on their due day (held, or sent again): today, and not late, though IST is past it.
        let t = at(d(12, 24), d(12, 25), d(12, 24));
        assert_eq!(t.title, "Last day today: review X");
        assert_eq!(
            t.body,
            "P: We need your answer today, so that your delivery stays on Wed 30 Dec."
        );
        assert_eq!(t.late, 0);
        // Without the mark, the same evening still reads the IST hour (everyone else's words).
        let ist = reminder_text(
            "P",
            "review X",
            "Please",
            None,
            &ReminderTiming {
                due: d(12, 24),
                today: d(12, 23),
                local_today: d(12, 23),
                after_deadline: false,
                your_time: false,
                cal: &cal,
                delivery_on: None,
                contact: None,
            },
        );
        assert_eq!(ist.title, "Tomorrow: review X by 18:00 IST");
    }

    #[test]
    fn the_late_sentence_names_the_contact_the_client_may_see() {
        let cal = studio();
        let timing = |contact| ReminderTiming {
            due: d(12, 7),
            today: d(12, 9),
            local_today: d(12, 9),
            after_deadline: false,
            your_time: false,
            cal: &cal,
            delivery_on: None,
            contact,
        };
        let with = reminder_text("P", "review X", "Please", None, &timing(Some("Lena")));
        assert!(
            with.body
                .ends_with("Lena can help if something is in the way."),
            "{}",
            with.body
        );
        let without = reminder_text("P", "review X", "Please", None, &timing(None));
        assert!(
            without
                .body
                .ends_with("The studio can help if something is in the way.")
        );
    }

    #[test]
    fn among_several_things_the_most_urgent_is_named_in_plain_words() {
        let at = |due: NaiveDate, today, delivery| {
            reminder_text(
                "P",
                "review X",
                "Please",
                None,
                &ReminderTiming {
                    due,
                    today,
                    local_today: today,
                    after_deadline: false,
                    your_time: false,
                    cal: &studio(),
                    delivery_on: delivery,
                    contact: None,
                },
            )
            .among
        };
        assert_eq!(
            at(d(12, 7), d(12, 9), Some(d(12, 22))),
            "the most urgent is 2 working days late, your delivery may move"
        );
        assert_eq!(
            at(d(12, 7), d(12, 9), None),
            "the most urgent is 2 working days late"
        );
        assert_eq!(
            at(d(12, 9), d(12, 9), None),
            "the most urgent has its last day today, until 18:00 IST"
        );
        assert_eq!(at(d(12, 9), d(12, 7), None), "the next is due Wed 9 Dec");
    }

    /// The Rust and the web say the same time (`IST_DEADLINE` in `web/src/lib/format.ts`).
    #[test]
    fn the_deadline_time_is_the_same_in_rust_and_the_web() {
        let web = include_str!("../../../../web/src/lib/format.ts");
        assert!(
            web.contains(&format!("export const IST_DEADLINE = '{IST_DEADLINE}';")),
            "web/src/lib/format.ts says another time than {IST_DEADLINE}"
        );
    }

    #[test]
    fn the_day_before_says_when_and_the_time() {
        // Saturday 5 Dec for a Monday due day (Sunday is not a working day): the date, not "tomorrow".
        let (c, t) = hero(d(12, 5), Some(d(12, 22)));
        assert_eq!(c.title, "Due Mon 7 Dec: review Hero film by 18:00 IST");
        assert_eq!(t.when, "due Mon 7 Dec");
        // UX review 11.6: approving is an answer too.
        assert_eq!(
            c.body,
            "Lumen film: Please approve it, or send your changes by Mon 7 Dec, 18:00 IST."
        );
        let (c, _) = hero(d(12, 6), None);
        assert_eq!(c.title, "Tomorrow: review Hero film by 18:00 IST");
    }

    #[test]
    fn the_last_day_says_until_when_and_what_it_protects() {
        let (c, t) = hero(d(12, 7), Some(d(12, 22)));
        assert_eq!(c.title, "Last day: review Hero film by 18:00 IST");
        assert_eq!(t.when, "last day, until 18:00 IST");
        assert_eq!(
            c.body,
            "Lumen film: We need your answer today by 18:00 IST, so that your delivery stays on Tue 22 Dec."
        );
        let (c, _) = hero(d(12, 7), None);
        assert_eq!(
            c.body,
            "Lumen film: We need your answer today by 18:00 IST."
        );
    }

    #[test]
    fn late_counts_working_days_on_the_day_of_sending() {
        let (c, t) = hero(d(12, 9), Some(d(12, 22)));
        assert_eq!(c.title, "2 days late: review Hero film");
        assert_eq!(t.when, "2 working days late, your delivery may move");
        assert_eq!(
            c.body,
            "Lumen film: Your answer was due Mon 7 Dec. Your delivery of Tue 22 Dec may move by 2 working days. The studio can help if something is in the way."
        );
        // Without an agreed delivery date the sentence is left out.
        let (c, t) = hero(d(12, 9), None);
        assert_eq!(t.when, "2 working days late");
        assert!(!c.body.contains("delivery"));
        // One working day, in the singular.
        let (c, t) = hero(d(12, 8), Some(d(12, 22)));
        assert_eq!(c.title, "1 day late: review Hero film");
        assert_eq!(t.when, "1 working day late, your delivery may move");
        assert!(c.body.contains("may move by 1 working day."));
        // A message read later says more: Saturday counts, Sunday does not.
        assert_eq!(
            hero(d(12, 13), None).0.title,
            "5 days late: review Hero film"
        );
        assert_eq!(
            hero(d(12, 14), None).0.title,
            "6 days late: review Hero film"
        );
    }

    #[test]
    fn a_day_after_the_due_day_with_no_working_day_between_is_still_the_last_day() {
        // Due Saturday 5 Dec, read on Sunday 6 Dec: nothing was worked since, so not late.
        let t = reminder_text(
            "Lumen film",
            "review Hero film",
            "Please send your feedback",
            None,
            &ReminderTiming {
                due: d(12, 5),
                today: d(12, 6),
                local_today: d(12, 6),
                after_deadline: false,
                your_time: false,
                cal: &studio(),
                delivery_on: None,
                contact: None,
            },
        );
        assert_eq!(t.title, "Last day: review Hero film by 18:00 IST");
    }

    #[test]
    fn nobody_who_can_finish_it_is_told_who_must_in_every_state() {
        let what = ReminderWhat::Plan;
        let nobody = reminder_body(&what, true);
        for today in [d(12, 5), d(12, 7), d(12, 9)] {
            let t = reminder_text(
                "Lumen film",
                &reminder_action(&what, true),
                reminder_ask(&what),
                Some(&nobody),
                &ReminderTiming {
                    due: d(12, 7),
                    today,
                    local_today: today,
                    after_deadline: false,
                    your_time: false,
                    cal: &studio(),
                    delivery_on: None,
                    contact: None,
                },
            );
            assert!(t.title.contains("a client lead or the studio has to act"));
            assert!(t.body.contains("Nobody on your side can do this"), "{t:?}");
        }
    }

    #[test]
    fn reminders_carry_a_sentence_and_date_change_answers_split() {
        let c = compose_client(&EventFacts::Reminder {
            project: lumen(),
            what: ReminderWhat::Feedback {
                milestone: "Lighting".into(),
                version: 3,
            },
            step: Step::DueDay,
            due_on: d(12, 2),
            cannot_act: false,
            today: d(12, 2),
            local_today: d(12, 2),
            weekdays: MON_SAT.to_vec(),
            holidays: vec![],
            delivery_on: None,
            contact: None,
            your_time: false,
        });
        assert_eq!(
            c.body,
            "Lumen film: We need your answer today by 18:00 IST."
        );
        for (approved, template) in [
            (true, "xp_date_change_approved"),
            (false, "xp_date_change_declined"),
        ] {
            let c = compose(
                &EventFacts::DateChangeAnswered {
                    project: lumen(),
                    milestone: "Lighting".into(),
                    to: d(12, 15),
                    approved,
                    note: None,
                    steps: vec![],
                },
                Side::Studio,
                "Lena",
                1,
            );
            let wa = c.whatsapp.unwrap();
            assert_eq!(wa.template, template);
            assert_eq!(wa.params.len(), templates::get(template).unwrap().params);
        }
    }

    #[test]
    fn digest_is_real_html_with_linked_projects() {
        let text = "Waiting on the client\n- KES: feedback on Lighting V3 (https://p.x/projects/aaaaaaaa-0000-0000-0000-000000000001)\n- and 2 more\n\nAt risk\n- KES: <b>late</b> (https://p.x/projects/aaaaaaaa-0000-0000-0000-000000000001)";
        let h = email_html(
            "Studio summary",
            text,
            "Open in the portal",
            "https://p.x/",
            "",
        );
        assert!(h.contains("<h2"), "{h}");
        assert_eq!(h.matches("<ul").count(), 2, "{h}");
        assert!(
            h.contains("<a href=\"https://p.x/projects/aaaaaaaa-0000-0000-0000-000000000001\"")
        );
        assert!(h.contains("KES: feedback on Lighting V3</a>"));
        assert!(h.contains("&lt;b&gt;late&lt;/b&gt;") && !h.contains("<b>"));
        assert!(h.contains(">and 2 more</li>"));
        // S-11: a row whose link is not on the portal's own origin stays text.
        let other = email_html(
            "Studio summary",
            "At risk\n- KES: x (https://evil.x/projects/1)",
            "Open in the portal",
            "https://p.x/",
            "",
        );
        assert!(!other.contains("href=\"https://evil.x"), "{other}");
        // A note that merely looks like a list stays a paragraph.
        let note = email_html(
            "t",
            "Hello\n- a (https://evil.x/projects/1)",
            "",
            "https://p.x/",
            "",
        );
        assert!(!note.contains("<li>") && !note.contains("evil.x/projects/1\""));
    }

    #[test]
    fn footer_uses_link_words_and_links_only_the_notifiers_urls() {
        let h = email_html(
            "t",
            "b",
            "Open",
            "https://p.x/n/1",
            "You get this because you're on https://evil.x. Change what you get: https://p.x/settings/notifications \u{b7} Stop these emails: https://p.x/api/notify/unsubscribe?a=1&b=2",
        );
        assert!(h.contains("<a href=\"https://p.x/settings/notifications\" style=\"color:#6b6560\">Change what you get</a>"));
        assert!(h.contains(">Stop these emails</a>"));
        assert!(h.contains("href=\"https://p.x/api/notify/unsubscribe?a=1&amp;b=2\""));
        assert!(!h.contains("href=\"https://evil.x"));
        assert!(!h.contains("settings/notifications</a>"));
    }

    #[test]
    fn history_links_use_plan_6_path() {
        let p = ProjectId(Uuid::nil());
        let e = HistoryEntryId(Uuid::from_u128(1));
        assert_eq!(
            history_entry_path(p, e),
            "/projects/00000000-0000-0000-0000-000000000000/history#entry-00000000-0000-0000-0000-000000000001"
        );
    }

    #[test]
    fn tracer_wording_and_param_counts() {
        let c = compose(
            &EventFacts::ReviewReady {
                project: lumen(),
                milestone: "Lighting".into(),
                version: 3,
                due_on: NaiveDate::from_ymd_opt(2026, 12, 1),
            },
            Side::Client,
            "Asha",
            1,
        );
        // UX review 11.6: "Version 3", as the portal says it.
        assert_eq!(c.title, "Lumen film: Lighting, Version 3 is ready for you");
        assert_eq!(
            c.body,
            "Have a look, then approve it or send your changes by Tue 1 Dec.\nIf you approve it, we move on to the next step. If you send changes, we make them and show you a new version; sending uses one of your feedback rounds."
        );
        let wa = c.whatsapp.unwrap();
        assert_eq!(
            wa.params,
            vec!["Asha", "Lumen film", "Lighting, Version 3", "by Tue 1 Dec"]
        );
        let c = compose(
            &EventFacts::FeedbackArrived {
                project: lumen(),
                milestone: "Lighting".into(),
                version: 3,
                round: 2,
                changes: 9,
                client_name: "Asha".into(),
                recorded_by: None,
                over_limit: false,
                added: false,
                went_to: vec![],
            },
            Side::Studio,
            "Lena",
            1,
        );
        assert_eq!(c.title, "Lumen film: round 2 arrived on Lighting V3");
        assert_eq!(c.whatsapp.unwrap().params.len(), 4);
        let c = compose(
            &EventFacts::AdminAlert {
                title: "Backups failing".into(),
                detail: "line\none".into(),
            },
            Side::Studio,
            "Lena",
            1,
        );
        assert_eq!(
            c.whatsapp.unwrap().params,
            vec!["Lena", "Backups failing", "line one"]
        );
        assert!(
            compose(&EventFacts::Test, Side::Client, "Asha", 1)
                .whatsapp
                .is_some()
        );
        let html = compose(
            &EventFacts::AdminAlert {
                title: "<script>".into(),
                detail: String::new(),
            },
            Side::Studio,
            "x",
            1,
        )
        .email_html;
        assert!(!html.contains("<script>"));
    }

    #[test]
    fn layout_has_logo_preheader_paragraphs_and_brand_line() {
        let h = email_html(
            "Title",
            "First line of the body.\nSecond <line>.",
            "Open",
            "https://p.x/n/1",
            "",
        );
        assert!(h.contains("src=\"https://p.x/brand/logo.png\""), "{h}");
        // The preview line the inbox shows, hidden in the email itself.
        assert!(h.contains("display:none"));
        assert!(h.contains(">First line of the body. Second &lt;line&gt;."));
        // One paragraph per line, escaped.
        assert!(h.contains(">First line of the body.</p>"));
        assert!(h.contains(">Second &lt;line&gt;.</p>"));
        // A button Outlook on Windows also draws, and the link written out.
        assert!(h.contains("<!--[if mso]>") && h.contains("v:roundrect"));
        assert!(h.contains("If the button does not work, copy this link:"));
        assert!(h.contains(BRAND_LINE));
        assert!(h.contains("<meta name=\"color-scheme\" content=\"light\">"));
    }

    #[test]
    fn preview_line_leaves_out_written_links() {
        // A summary writes each row's address after it; the inbox preview shows the words only.
        let h = email_html(
            "Studio summary",
            "Needs you
- KES: Delivery is late (https://p.x/projects/aaaaaaaa-0000-0000-0000-000000000001)
- KES: plan (https://p.x/projects/aaaaaaaa-0000-0000-0000-000000000002)",
            "",
            "https://p.x",
            "",
        );
        assert!(
            h.contains(">Needs you - KES: Delivery is late - KES: plan&#847;"),
            "{h}"
        );
        assert!(!h.contains("(http"), "{h}");
    }

    #[test]
    fn layout_without_a_link_names_the_brand_in_text() {
        let h = email_html("t", "b", "", "", "");
        assert!(!h.contains("<img") && !h.contains("<a "), "{h}");
        assert!(h.contains(">Xperienz</td>"));
    }

    #[test]
    fn facts_show_as_a_small_table_and_are_escaped() {
        let h = email_html_facts(
            "t",
            "b",
            &[
                ("First draft".into(), "Tue 8 Dec".into()),
                ("<i>x</i>".into(), "y".into()),
            ],
            "Open",
            "https://p.x/projects/1",
            "",
        );
        assert!(
            h.contains(">First draft</td>") && h.contains(">Tue 8 Dec</td>"),
            "{h}"
        );
        assert!(h.contains("&lt;i&gt;x&lt;/i&gt;") && !h.contains("<i>"));
        assert!(!email_html("t", "b", "Open", "https://p.x/n/1", "").contains(">First draft<"));
    }

    #[test]
    fn sign_in_code_email_shows_the_code_large_and_has_no_links() {
        let h = sign_in_code_html("https://p.x", "482913");
        assert!(h.contains(">482913</td>"), "{h}");
        assert!(h.contains("src=\"https://p.x/brand/logo.png\""));
        assert!(h.contains("10 minutes"));
        assert!(!h.contains("<a "));
        assert!(h.contains(">482913 is your Xperienz sign-in code."));
    }
}
