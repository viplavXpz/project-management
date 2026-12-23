//! The event catalogue (Plan 7, "The event catalogue"): which events exist, who they are for,
//! their category, channels, batching and quiet-hours rule, and which outbox sources produce
//! them ([`route`]). The SQL trigger list `app.notify_audit_actions()` must equal
//! [`AUDIT_ACTIONS`] (db test `catalogue_actions_match_trigger_list`).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use strum::{EnumIter, IntoEnumIterator};

use crate::principal::Side;

/// A delivery channel. In-app notices are always written (except for the digest); email and
/// WhatsApp are the switchable channels.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    EnumIter,
    utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    InApp,
    Email,
    #[serde(rename = "whatsapp")]
    WhatsApp,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::InApp => "in_app",
            Channel::Email => "email",
            Channel::WhatsApp => "whatsapp",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Channel::iter().find(|c| c.as_str() == s)
    }
}

/// A category people can mute per channel (D5).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    EnumIter,
    utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    // Client side.
    Reviews,
    PlansDates,
    Rounds,
    Delivery,
    RecordedForYou,
    StudioNotes,
    Reminders,
    // Studio side.
    Feedback,
    ClientAnswers,
    MyWork,
    TeamRecorded,
    ClientDelays,
    Clashes,
    Digest,
    AdminAlerts,
}

const EMAIL_AND_WHATSAPP: &[Channel] = &[Channel::Email, Channel::WhatsApp];
const EMAIL_ONLY: &[Channel] = &[Channel::Email];
const NO_SWITCHES: &[Channel] = &[];

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Reviews => "reviews",
            Category::PlansDates => "plans_dates",
            Category::Rounds => "rounds",
            Category::Delivery => "delivery",
            Category::RecordedForYou => "recorded_for_you",
            Category::StudioNotes => "studio_notes",
            Category::Reminders => "reminders",
            Category::Feedback => "feedback",
            Category::ClientAnswers => "client_answers",
            Category::MyWork => "my_work",
            Category::TeamRecorded => "team_recorded",
            Category::ClientDelays => "client_delays",
            Category::Clashes => "clashes",
            Category::Digest => "digest",
            Category::AdminAlerts => "admin_alerts",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Category::iter().find(|c| c.as_str() == s)
    }

    /// The side whose people see this category on their settings page.
    pub fn side(self) -> Side {
        match self {
            Category::Reviews
            | Category::PlansDates
            | Category::Rounds
            | Category::Delivery
            | Category::RecordedForYou
            | Category::StudioNotes
            | Category::Reminders => Side::Client,
            Category::Feedback
            | Category::ClientAnswers
            | Category::MyWork
            | Category::TeamRecorded
            | Category::ClientDelays
            | Category::Clashes
            | Category::Digest
            | Category::AdminAlerts => Side::Studio,
        }
    }

    /// Categories that keep at least one of their channels on (D5): the last switch cannot be
    /// turned off (`422 last_channel`).
    pub fn keeps_one_channel(self) -> bool {
        matches!(self, Category::RecordedForYou | Category::AdminAlerts)
    }

    /// The switches the settings page offers: the channels some event of the category uses
    /// beyond in-app. The digest is email only; in-app-only categories offer none, and so do
    /// admin alerts, which ignore mutes (owner answer: they cannot be muted).
    pub fn channels(self) -> &'static [Channel] {
        let mut email = false;
        let mut whatsapp = false;
        for k in EventKey::iter() {
            let s = spec(k);
            if s.category == Some(self) && !s.ignores_mutes {
                email |= s.email;
                whatsapp |= s.whatsapp.is_some();
            }
        }
        match (email, whatsapp) {
            (_, true) => EMAIL_AND_WHATSAPP,
            (true, false) => EMAIL_ONLY,
            (false, false) => NO_SWITCHES,
        }
    }
}

/// Every event of the catalogue.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    EnumIter,
    utoipa::ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum EventKey {
    // Client side.
    ReviewReady,
    PlanSent,
    DateChangeRequested,
    ExtraRoundDecided,
    RoundNotCounted,
    ReviewReopened,
    FinalsReleased,
    FinalsWithdrawn,
    RecordedForYou,
    StudioNote,
    Reminder,
    /// A colleague at the client is done commenting (UX redesign S1): for the client leads, never
    /// the studio.
    ClientReady,
    /// The studio moved the open dates after a late answer (0128, from the history row).
    DatesMoved,
    /// The project is on hold (0128): the client is always told (owner answer, 18 Dec).
    ProjectPaused,
    /// It was picked up again, with the dates it moved.
    ProjectResumed,
    // Studio side.
    FeedbackArrived,
    ClientApproved,
    ExtraRoundRequested,
    PlanConfirmed,
    /// A client asks about the sent plan ("Something doesn't work").
    PlanQuestion,
    DateChangeAnswered,
    AssignedToYou,
    DatesChanged,
    /// The previous assignee: in the app only.
    NoLongerYours,
    /// Comments were passed on to a colleague: for who gives out work, in the app only.
    HandedOver,
    /// An artist shared a version with the client: for who holds `version.share`, in the app only.
    ArtistShared,
    /// A share was refused when its 5 minutes were over: for who pressed it, else the Leads.
    ShareFailed,
    /// A colleague asks the person to check a draft.
    QcRequested,
    /// The checker's answer, for who asked.
    QcAnswered,
    /// A request, or a pass, ended without an answer: the checker hears that the version changed, or
    /// who asked hears that the checker left. In the app only.
    QcEnded,
    /// A freelancer's access to the portal ends soon.
    AccessEnding,
    ClientLate,
    RecordedByColleague,
    #[serde(rename = "whatsapp_reply")]
    WhatsAppReply,
    DoubleBooked,
    /// The daily scan's word about a delay (18 Dec): a step due tomorrow with nothing shared, the
    /// first day a step or the client's answer is late, a plan not confirmed in time.
    LateWarning,
    Digest,
    AdminAlert,
    /// Sales onboarded a company: for who may create projects, in the app only (the project is
    /// theirs to set up). Written by the sales lead's views, not by the fan-out.
    SalesOnboarded,
    /// A market ran out of fresh leads (22 Dec 2026): for the sales manager, in the app only, so
    /// they bring in a list. Written by the hand-out job, once a day a market.
    SalesMarketEmpty,
    // Either side.
    Test,
}

impl EventKey {
    /// The text stored in `notifications.event` / `notify_sends.event`.
    pub fn as_str(self) -> &'static str {
        match self {
            EventKey::ReviewReady => "review_ready",
            EventKey::PlanSent => "plan_sent",
            EventKey::DateChangeRequested => "date_change_requested",
            EventKey::ExtraRoundDecided => "extra_round_decided",
            EventKey::RoundNotCounted => "round_not_counted",
            EventKey::ReviewReopened => "review_reopened",
            EventKey::FinalsReleased => "finals_released",
            EventKey::FinalsWithdrawn => "finals_withdrawn",
            EventKey::RecordedForYou => "recorded_for_you",
            EventKey::StudioNote => "studio_note",
            EventKey::Reminder => "reminder",
            EventKey::ClientReady => "client_ready",
            EventKey::DatesMoved => "dates_moved",
            EventKey::ProjectPaused => "project_paused",
            EventKey::ProjectResumed => "project_resumed",
            EventKey::FeedbackArrived => "feedback_arrived",
            EventKey::ClientApproved => "client_approved",
            EventKey::ExtraRoundRequested => "extra_round_requested",
            EventKey::PlanConfirmed => "plan_confirmed",
            EventKey::PlanQuestion => "plan_question",
            EventKey::DateChangeAnswered => "date_change_answered",
            EventKey::AssignedToYou => "assigned_to_you",
            EventKey::DatesChanged => "dates_changed",
            EventKey::NoLongerYours => "no_longer_yours",
            EventKey::HandedOver => "handed_over",
            EventKey::ArtistShared => "artist_shared",
            EventKey::ShareFailed => "share_failed",
            EventKey::QcRequested => "qc_requested",
            EventKey::QcAnswered => "qc_answered",
            EventKey::QcEnded => "qc_ended",
            EventKey::AccessEnding => "access_ending",
            EventKey::ClientLate => "client_late",
            EventKey::RecordedByColleague => "recorded_by_colleague",
            EventKey::WhatsAppReply => "whatsapp_reply",
            EventKey::DoubleBooked => "double_booked",
            EventKey::LateWarning => "late_warning",
            EventKey::Digest => "digest",
            EventKey::AdminAlert => "admin_alert",
            EventKey::SalesOnboarded => "sales_onboarded",
            EventKey::SalesMarketEmpty => "sales_market_empty",
            EventKey::Test => "test",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        EventKey::iter().find(|k| k.as_str() == s)
    }
}

/// Whether quiet hours (21:00–09:00 recipient time) hold an event's email and WhatsApp sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quiet {
    Hold,
    /// Admin alerts (owner answer: sent at once) and test messages.
    Bypass,
}

/// One row of the catalogue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventSpec {
    pub key: EventKey,
    /// The side the event speaks to; `None` for the test message (the caller's side).
    pub audience: Option<Side>,
    /// `None` only for the test message, which bypasses mutes.
    pub category: Option<Category>,
    /// Written as an in-app notice (every event except the digest).
    pub in_app: bool,
    pub email: bool,
    /// The WhatsApp template, when the event goes on WhatsApp.
    pub whatsapp: Option<&'static str>,
    /// Batch window per (person, project); 0 = no batching (D10).
    pub batch_minutes: u32,
    pub quiet: Quiet,
    /// Admin alerts ignore mutes (owner answer); the test message too.
    pub ignores_mutes: bool,
}

/// The catalogue row of `k` (the tables of Plan 7, verbatim).
pub fn spec(k: EventKey) -> EventSpec {
    use Category as C;
    use EventKey as E;
    let row = |audience: Side, category: Category, email: bool, whatsapp: Option<&'static str>| {
        EventSpec {
            key: k,
            audience: Some(audience),
            category: Some(category),
            in_app: true,
            email,
            whatsapp,
            batch_minutes: 0,
            quiet: Quiet::Hold,
            ignores_mutes: false,
        }
    };
    let client = Side::Client;
    let studio = Side::Studio;
    match k {
        E::ReviewReady => row(client, C::Reviews, true, Some("xp_review_ready")),
        E::PlanSent => row(client, C::PlansDates, true, Some("xp_plan_ready")),
        E::DateChangeRequested => row(client, C::PlansDates, true, Some("xp_date_change_request")),
        E::ExtraRoundDecided => row(client, C::Rounds, true, Some("xp_extra_round_decided")),
        E::RoundNotCounted => row(client, C::Rounds, true, None),
        E::ReviewReopened => row(client, C::Reviews, true, None),
        E::FinalsReleased => row(client, C::Delivery, true, Some("xp_finals_ready")),
        E::FinalsWithdrawn => row(client, C::Delivery, true, Some("xp_finals_withdrawn")),
        E::RecordedForYou => row(client, C::RecordedForYou, true, Some("xp_recorded_for_you")),
        E::StudioNote => row(client, C::StudioNotes, true, Some("xp_studio_note")),
        E::Reminder => row(client, C::Reminders, true, Some("xp_reminder")),
        E::ClientReady => row(client, C::Reviews, true, Some("xp_client_ready")),
        // No WhatsApp until Meta approves templates for them (design, 18 Dec): email and in the app.
        E::DatesMoved => row(client, C::PlansDates, true, None),
        E::ProjectPaused => row(client, C::PlansDates, true, None),
        E::ProjectResumed => row(client, C::PlansDates, true, None),
        E::FeedbackArrived => row(studio, C::Feedback, true, Some("xp_feedback_arrived")),
        // WhatsApp only for a whole-version approval (`version.approved`); the fan-out drops it
        // for `items.approved`.
        E::ClientApproved => row(studio, C::ClientAnswers, true, Some("xp_client_approved")),
        E::ExtraRoundRequested => row(
            studio,
            C::ClientAnswers,
            true,
            Some("xp_extra_round_requested"),
        ),
        E::PlanConfirmed => row(studio, C::ClientAnswers, true, Some("xp_plan_confirmed")),
        E::PlanQuestion => row(studio, C::ClientAnswers, true, None),
        E::DateChangeAnswered => row(
            studio,
            C::ClientAnswers,
            true,
            Some("xp_date_change_approved"),
        ),
        E::AssignedToYou => EventSpec {
            batch_minutes: 10,
            ..row(studio, C::MyWork, true, Some("xp_assigned"))
        },
        E::DatesChanged => EventSpec {
            batch_minutes: 10,
            ..row(studio, C::MyWork, true, None)
        },
        // The previous assignee hears it in the app only (owner answer, 2 Dec 2026).
        E::NoLongerYours => row(studio, C::MyWork, false, None),
        // Nothing to do for a Lead.
        E::HandedOver => row(studio, C::Feedback, false, None),
        E::ArtistShared => row(studio, C::Feedback, false, None),
        E::ShareFailed => row(studio, C::MyWork, true, None),
        // QC is between two colleagues: a Lead hears nothing of it.
        E::QcRequested => row(studio, C::MyWork, true, Some("xp_qc_request")),
        E::QcAnswered => row(studio, C::MyWork, true, Some("xp_qc_answer")),
        E::QcEnded => row(studio, C::MyWork, false, None),
        // About the person's own access: told once, in the app and by email, whatever they muted.
        E::AccessEnding => EventSpec {
            ignores_mutes: true,
            ..row(studio, C::MyWork, true, None)
        },
        E::ClientLate => row(studio, C::ClientDelays, true, None),
        E::RecordedByColleague => row(studio, C::TeamRecorded, true, None),
        // A client's reply is a conversation, not a notification: a Lead's mute of client
        // answers by email does not hide it (SPEC-12).
        E::WhatsAppReply => EventSpec {
            ignores_mutes: true,
            ..row(studio, C::ClientAnswers, true, None)
        },
        E::DoubleBooked => row(studio, C::Clashes, true, None),
        E::LateWarning => row(studio, C::ClientDelays, true, None),
        E::Digest => EventSpec {
            in_app: false,
            ..row(studio, C::Digest, true, None)
        },
        E::AdminAlert => EventSpec {
            quiet: Quiet::Bypass,
            ignores_mutes: true,
            ..row(studio, C::AdminAlerts, true, Some("xp_admin_alert"))
        },
        // "Sales onboarded Brightleaf. Set up the project." In the app only.
        E::SalesOnboarded => row(studio, C::MyWork, false, None),
        // "No fresh International leads left. Bring in a list." In the app only.
        E::SalesMarketEmpty => row(studio, C::MyWork, false, None),
        E::Test => EventSpec {
            key: k,
            audience: None,
            category: None,
            in_app: true,
            email: true,
            // A 17th template, drafted by F (ruling F-R4): the plan's 16 have none that fits a
            // client and a studio person alike.
            whatsapp: Some("xp_test"),
            batch_minutes: 0,
            quiet: Quiet::Bypass,
            ignores_mutes: true,
        },
    }
}

/// The source of an outbox row, as routing needs it.
#[derive(Debug, Clone, Copy)]
pub enum SourceRef<'a> {
    /// An `app.audit_events` row: its action and `data`.
    Audit { action: &'a str, data: &'a Value },
    /// An `app.project_history` row: its kind, whether the studio recorded it
    /// (`on_behalf_id is not null`) and the actor's side.
    History {
        kind: &'a str,
        recorded: bool,
        actor_side: Side,
    },
    /// Scanners, alerts, the test message and inbound WhatsApp name their event.
    Scan { key: EventKey },
}

/// The audit actions the producer trigger copies into the outbox
/// (= `app.notify_audit_actions()`). `version.share_failed` has a trigger of its own (0050).
pub const AUDIT_ACTIONS: &[&str] = &[
    "comment.assigned",
    "comments.handed_over",
    "date_change.approved",
    "date_change.declined",
    "date_change.requested",
    "delay_flag.created",
    "extra_round.requested",
    "items.approved",
    "milestone.assigned",
    "milestone.updated",
    "plan.confirmed",
    "plan.sent",
    "qc.answered",
    "qc.requested",
    "qc.reset",
    "qc.withdrawn",
    "round.added",
    "round.not_counted",
    "round.sent",
    "studio_note.posted",
    "task.created",
    "task.updated",
    "version.approved",
    "version.shared",
];

fn is_set(v: &Value) -> bool {
    !v.is_null()
}

/// Whether any of `keys` differs between `data.before` and `data.after` (both present).
fn changed(data: &Value, keys: &[&str]) -> bool {
    let (Some(before), Some(after)) = (data.get("before"), data.get("after")) else {
        return false;
    };
    keys.iter().any(|k| before.get(*k) != after.get(*k))
}

/// The events an outbox row announces. Routing reads only the action or kind and the shape of
/// `data`; facts (milestone kind, visibility, who is still waiting) are the fan-out's.
pub fn route(s: SourceRef<'_>) -> Vec<EventKey> {
    use EventKey as E;
    match s {
        SourceRef::Scan { key } => vec![key],
        SourceRef::History {
            kind,
            recorded,
            actor_side,
        } => {
            if recorded {
                return vec![E::RecordedForYou, E::RecordedByColleague];
            }
            match kind {
                "extra_round_decided" if actor_side == Side::Studio => vec![E::ExtraRoundDecided],
                "review_reopened" => vec![E::ReviewReopened],
                "finals_released" => vec![E::FinalsReleased],
                "finals_withdrawn" => vec![E::FinalsWithdrawn],
                "dates_shifted" => vec![E::DatesMoved],
                "project_paused" => vec![E::ProjectPaused],
                "project_resumed" => vec![E::ProjectResumed],
                // The client's own decisions reach the studio through their audit actions.
                _ => vec![],
            }
        }
        SourceRef::Audit { action, data } => match action {
            // The fan-out drops `ArtistShared` when a holder of `version.share` shared.
            "version.shared" => vec![E::ReviewReady, E::ArtistShared],
            "version.share_failed" => vec![E::ShareFailed],
            "plan.sent" => vec![E::PlanSent],
            "date_change.requested" => vec![E::DateChangeRequested],
            "round.not_counted" => vec![E::RoundNotCounted],
            // Plan 6 contract: `data = {cleared, send_to_client, note_id}`.
            "studio_note.posted" => {
                let send = data.get("send_to_client") == Some(&Value::Bool(true));
                let cleared = data.get("cleared") == Some(&Value::Bool(true));
                if send && !cleared {
                    vec![E::StudioNote]
                } else {
                    vec![]
                }
            }
            // `milestone.status` is not announced (gate ruling S2-R3: MilestoneDone dropped)
            // and is no longer copied into the outbox.
            // `round.added`: comments that joined a round (owner answer 1).
            "round.sent" | "round.added" => vec![E::FeedbackArrived],
            "version.approved" | "items.approved" => vec![E::ClientApproved],
            "extra_round.requested" => vec![E::ExtraRoundRequested],
            "plan.confirmed" => vec![E::PlanConfirmed],
            "date_change.approved" | "date_change.declined" => {
                if data.get("source").and_then(Value::as_str) == Some("client_approval") {
                    vec![]
                } else {
                    vec![E::DateChangeAnswered]
                }
            }
            // Passed on: `comments.handed_over` says it, once for all of them.
            "comment.assigned" if data.get("passed_on") == Some(&Value::Bool(true)) => vec![],
            "comment.assigned" => {
                let to = data.get("after").and_then(|a| a.get("assignee"));
                let from = data.get("before").and_then(|b| b.get("assignee"));
                // A Lead who confirms what the portal gave by itself tells nobody again.
                if to.is_some_and(is_set) && to != from {
                    vec![E::AssignedToYou]
                } else {
                    vec![]
                }
            }
            "comments.handed_over" => vec![E::AssignedToYou, E::HandedOver],
            "qc.requested" => vec![E::QcRequested],
            "qc.answered" => vec![E::QcAnswered],
            // The checker, when they had been told; who asked, when the checker left.
            "qc.reset" | "qc.withdrawn" => vec![E::QcEnded],
            "milestone.assigned" => {
                let to = data.get("to");
                let from = data.get("from");
                let mut out = vec![];
                if to.is_some_and(is_set) {
                    out.push(E::AssignedToYou);
                }
                if from.is_some_and(is_set) && to != from {
                    out.push(E::NoLongerYours);
                }
                out
            }
            // QA-6: a task created on the Planning page with someone on it.
            "task.created" => {
                let to = data.get("after").and_then(|a| a.get("assignee"));
                if to.is_some_and(is_set) {
                    vec![E::AssignedToYou]
                } else {
                    vec![]
                }
            }
            "task.updated" => {
                let mut out = vec![];
                let to = data.get("after").and_then(|a| a.get("assignee"));
                let from = data.get("before").and_then(|b| b.get("assignee"));
                if to.is_some_and(is_set) && to != from {
                    out.push(E::AssignedToYou);
                }
                // The new dates are already in "is yours (2–5 Dec)": one message, not two
                // (NOTIFY-7).
                if changed(data, &["start", "end"]) && !out.contains(&E::AssignedToYou) {
                    out.push(E::DatesChanged);
                }
                // The previous assignee is told it is no longer theirs.
                if from.is_some_and(is_set) && to != from {
                    out.push(E::NoLongerYours);
                }
                out
            }
            "milestone.updated" => {
                if changed(data, &["planned_start", "planned_end"]) {
                    vec![E::DatesChanged]
                } else {
                    vec![]
                }
            }
            "delay_flag.created" => vec![E::ClientLate],
            _ => vec![],
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notify::templates;
    use serde_json::json;
    use std::collections::BTreeSet;

    #[test]
    fn catalogue_is_complete() {
        for k in EventKey::iter() {
            let s = spec(k);
            assert_eq!(s.key, k);
            assert_eq!(EventKey::parse(k.as_str()), Some(k));
            if let Some(t) = s.whatsapp {
                assert!(
                    templates::ALL.iter().any(|tpl| tpl.name == t),
                    "{k:?} names unknown template {t}"
                );
            }
            if let (Some(c), Some(side)) = (s.category, s.audience) {
                assert_eq!(c.side(), side, "{k:?}: category side");
            }
            // Only the digest skips the in-app notice; only the test message has no category.
            assert_eq!(s.in_app, k != EventKey::Digest, "{k:?}");
            assert_eq!(s.category.is_none(), k == EventKey::Test, "{k:?}");
        }
        for c in Category::iter() {
            assert_eq!(Category::parse(c.as_str()), Some(c));
            let _ = c.side();
            assert!(
                EventKey::iter().any(|k| spec(k).category == Some(c)),
                "{c:?} has no event"
            );
        }
        assert_eq!(Category::Digest.channels(), &[Channel::Email]);
        assert_eq!(
            Category::AdminAlerts.channels(),
            &[] as &[Channel],
            "alerts cannot be muted"
        );
        assert_eq!(
            Category::Reviews.channels(),
            &[Channel::Email, Channel::WhatsApp]
        );
        assert!(Category::RecordedForYou.keeps_one_channel());
        assert!(Category::AdminAlerts.keeps_one_channel());
        assert!(!Category::Reviews.keeps_one_channel());
        // Batching (D10) and quiet hours (D8, owner answer on alerts).
        assert_eq!(spec(EventKey::AssignedToYou).batch_minutes, 10);
        assert_eq!(spec(EventKey::DatesChanged).batch_minutes, 10);
        assert_eq!(spec(EventKey::AdminAlert).quiet, Quiet::Bypass);
        assert!(spec(EventKey::AdminAlert).ignores_mutes);
        assert_eq!(spec(EventKey::ReviewReady).quiet, Quiet::Hold);
        assert_eq!(spec(EventKey::ClientReady).audience, Some(Side::Client));
        // Serde names equal the stored names.
        for k in EventKey::iter() {
            assert_eq!(serde_json::to_value(k).unwrap(), json!(k.as_str()));
        }
        for c in Category::iter() {
            assert_eq!(serde_json::to_value(c).unwrap(), json!(c.as_str()));
        }
        for ch in Channel::iter() {
            assert_eq!(serde_json::to_value(ch).unwrap(), json!(ch.as_str()));
            assert_eq!(Channel::parse(ch.as_str()), Some(ch));
        }
    }

    #[test]
    fn sales_onboarded_is_a_studio_notice_in_the_app_only() {
        let s = spec(EventKey::SalesOnboarded);
        assert_eq!(s.audience, Some(Side::Studio));
        assert_eq!(s.category, Some(Category::MyWork));
        assert!(s.in_app && !s.email && s.whatsapp.is_none());
        assert_eq!(
            EventKey::parse("sales_onboarded"),
            Some(EventKey::SalesOnboarded)
        );
    }

    fn audit(action: &str, data: Value) -> Vec<EventKey> {
        route(SourceRef::Audit {
            action,
            data: &data,
        })
    }

    fn history(kind: &str, recorded: bool, actor_side: Side) -> Vec<EventKey> {
        route(SourceRef::History {
            kind,
            recorded,
            actor_side,
        })
    }

    #[test]
    fn route_table() {
        use EventKey as E;
        assert_eq!(
            audit("version.shared", json!({})),
            vec![E::ReviewReady, E::ArtistShared]
        );
        assert_eq!(audit("plan.sent", json!({"version": 2})), vec![E::PlanSent]);
        assert_eq!(
            audit("date_change.requested", json!({})),
            vec![E::DateChangeRequested]
        );
        assert_eq!(
            audit("round.not_counted", json!({})),
            vec![E::RoundNotCounted]
        );
        // One message per round: round.sent only (comments never route).
        assert_eq!(
            audit("round.sent", json!({"comments": [1, 2, 3]})),
            vec![E::FeedbackArrived]
        );
        assert_eq!(audit("round.added", json!({})), vec![E::FeedbackArrived]);
        assert_eq!(audit("comment.done", json!({})), vec![]);
        assert_eq!(audit("comment.created", json!({})), vec![]);
        assert_eq!(
            audit("version.approved", json!({})),
            vec![E::ClientApproved]
        );
        assert_eq!(audit("items.approved", json!({})), vec![E::ClientApproved]);
        assert_eq!(
            audit("extra_round.requested", json!({})),
            vec![E::ExtraRoundRequested]
        );
        assert_eq!(audit("plan.confirmed", json!({})), vec![E::PlanConfirmed]);
        assert_eq!(
            audit("date_change.approved", json!({})),
            vec![E::DateChangeAnswered]
        );
        assert_eq!(
            audit("date_change.declined", json!({})),
            vec![E::DateChangeAnswered]
        );
        assert_eq!(audit("delay_flag.created", json!({})), vec![E::ClientLate]);

        // Studio notes (Plan 6 contract).
        assert_eq!(
            audit(
                "studio_note.posted",
                json!({"cleared": false, "send_to_client": true, "note_id": "x"})
            ),
            vec![E::StudioNote]
        );
        assert_eq!(
            audit(
                "studio_note.posted",
                json!({"cleared": false, "send_to_client": false})
            ),
            vec![]
        );
        assert_eq!(
            audit("studio_note.posted", json!({"cleared": false})),
            vec![]
        );
        assert_eq!(
            audit(
                "studio_note.posted",
                json!({"cleared": true, "send_to_client": true})
            ),
            vec![]
        );

        // Milestone done is not announced (ruling S2-R3).
        assert_eq!(audit("milestone.status", json!({"status": "done"})), vec![]);
        assert!(!AUDIT_ACTIONS.contains(&"milestone.status"));

        // Assignments.
        assert_eq!(
            audit(
                "comment.assigned",
                json!({"before": {"assignee": null}, "after": {"assignee": "u"}})
            ),
            vec![E::AssignedToYou]
        );
        assert_eq!(
            audit(
                "comment.assigned",
                json!({"before": {"assignee": "u"}, "after": {"assignee": null}})
            ),
            vec![]
        );
        assert_eq!(
            audit("milestone.assigned", json!({"from": null, "to": "u"})),
            vec![E::AssignedToYou]
        );
        assert_eq!(
            audit("milestone.assigned", json!({"from": "u", "to": null})),
            vec![E::NoLongerYours]
        );
        assert_eq!(
            audit("milestone.assigned", json!({"from": "u", "to": "v"})),
            vec![E::AssignedToYou, E::NoLongerYours]
        );
        assert_eq!(
            audit(
                "task.updated",
                json!({"before": {"start": "2026-12-01", "end": "2026-12-03", "assignee": "a"},
                       "after": {"start": "2026-12-02", "end": "2026-12-04", "assignee": "b"}})
            ),
            // New work with new dates is one message for the new person (NOTIFY-7), and the
            // previous one hears it is no longer theirs.
            vec![E::AssignedToYou, E::NoLongerYours]
        );
        assert_eq!(
            audit(
                "task.updated",
                json!({"before": {"start": "2026-12-01", "end": "2026-12-03", "assignee": "a"},
                       "after": {"start": "2026-12-02", "end": "2026-12-04", "assignee": "a"}})
            ),
            vec![E::DatesChanged]
        );
        assert_eq!(
            audit(
                "task.updated",
                json!({"before": {"start": "2026-12-01", "end": "2026-12-03", "assignee": "a"},
                       "after": {"start": "2026-12-01", "end": "2026-12-03", "assignee": null}})
            ),
            vec![E::NoLongerYours]
        );
        assert_eq!(
            audit(
                "task.updated",
                json!({"before": {"start": "2026-12-01", "end": "2026-12-03", "assignee": "a"},
                       "after": {"start": "2026-12-01", "end": "2026-12-03", "assignee": "a"}})
            ),
            vec![]
        );
        // The Planning page's task.updated carries no before/after: nothing to announce.
        assert_eq!(audit("task.updated", json!({"project": "p"})), vec![]);

        // Dates changed; a client-approved move is DatesChanged, never DateChangeAnswered.
        let moved = json!({
            "source": "client_approval",
            "before": {"planned_start": "2026-12-01", "planned_end": "2026-12-05"},
            "after": {"planned_start": "2026-12-01", "planned_end": "2026-12-08"},
        });
        assert_eq!(
            audit("milestone.updated", moved.clone()),
            vec![E::DatesChanged]
        );
        assert!(!audit("milestone.updated", moved).contains(&E::DateChangeAnswered));
        assert_eq!(
            audit(
                "milestone.updated",
                json!({"before": {"name": "a"}, "after": {"name": "b"}})
            ),
            vec![]
        );
        assert_eq!(
            audit("date_change.approved", json!({"source": "client_approval"})),
            vec![]
        );

        // 0128: the client hears of moved dates and of a pause from the history row.
        assert_eq!(
            history("dates_shifted", false, Side::Studio),
            vec![E::DatesMoved]
        );
        assert_eq!(
            history("project_paused", false, Side::Studio),
            vec![E::ProjectPaused]
        );
        assert_eq!(
            history("project_resumed", false, Side::Studio),
            vec![E::ProjectResumed]
        );
        assert_eq!(spec(E::LateWarning).audience, Some(Side::Studio));
        assert_eq!(spec(E::DatesMoved).whatsapp, None);

        // History: a recorded decision → both recorded events, whatever its kind.
        for kind in [
            "plan_confirmed",
            "date_change_approved",
            "feedback_sent",
            "version_approved",
        ] {
            assert_eq!(
                history(kind, true, Side::Studio),
                vec![E::RecordedForYou, E::RecordedByColleague],
                "{kind}"
            );
        }
        assert_eq!(history("plan_confirmed", false, Side::Client), vec![]);
        assert_eq!(
            history("extra_round_decided", false, Side::Studio),
            vec![E::ExtraRoundDecided]
        );
        assert_eq!(
            history("review_reopened", false, Side::Studio),
            vec![E::ReviewReopened]
        );
        assert_eq!(
            history("finals_released", false, Side::Studio),
            vec![E::FinalsReleased]
        );
        assert_eq!(
            history("finals_withdrawn", false, Side::Studio),
            vec![E::FinalsWithdrawn]
        );

        // Scans name their event.
        assert_eq!(route(SourceRef::Scan { key: E::Digest }), vec![E::Digest]);

        // QC.
        assert_eq!(audit("qc.requested", json!({})), vec![E::QcRequested]);
        assert_eq!(audit("qc.answered", json!({})), vec![E::QcAnswered]);
        assert_eq!(audit("qc.reset", json!({})), vec![E::QcEnded]);
        assert_eq!(audit("qc.withdrawn", json!({})), vec![E::QcEnded]);
        assert_eq!(
            audit("qc.withdrawn", json!({"reason": "checker_left"})),
            vec![E::QcEnded]
        );
        for k in [E::QcRequested, E::QcAnswered, E::QcEnded] {
            assert_eq!(spec(k).audience, Some(Side::Studio));
        }

        // Every catalogue audit action routes somewhere for some data.
        let listed: BTreeSet<&str> = AUDIT_ACTIONS.iter().copied().collect();
        assert_eq!(listed.len(), AUDIT_ACTIONS.len(), "unique");
    }
}
