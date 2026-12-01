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

/// A project as messages name it: clients read the name, the studio the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectLabel {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReminderWhat {
    /// "your feedback on {milestone} V{n}"
    Feedback { milestone: String, version: i32 },
    /// "confirming the plan"
    Plan,
    /// "the date change for {milestone}"
    DateChange { milestone: String },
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
    },
    DateChangeRequested {
        project: ProjectLabel,
        milestone: String,
        from: NaiveDate,
        to: NaiveDate,
        reason: String,
    },
    ExtraRoundDecided {
        project: ProjectLabel,
        milestone: String,
        approved: bool,
        reason: Option<String>,
    },
    RoundNotCounted {
        project: ProjectLabel,
        round: i32,
        limit: i32,
        /// Only when the client's round history already shows it.
        reason: Option<String>,
    },
    ReviewReopened {
        project: ProjectLabel,
        milestone: String,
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
    MilestoneDone {
        project: ProjectLabel,
        milestone: String,
    },
    Reminder {
        project: ProjectLabel,
        what: ReminderWhat,
        step: Step,
        due_on: NaiveDate,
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
    DateChangeAnswered {
        project: ProjectLabel,
        milestone: String,
        to: NaiveDate,
        approved: bool,
    },
    AssignedToYou {
        project: ProjectLabel,
        /// "change #4 on Lighting" or "Lighting (2–5 Dec)".
        item: String,
    },
    DatesChanged {
        project: ProjectLabel,
        name: String,
        start: NaiveDate,
        end: NaiveDate,
        client_approval: bool,
    },
    ClientLate {
        project: ProjectLabel,
        days: i64,
        evidence: String,
    },
    RecordedByColleague {
        project: ProjectLabel,
        entry: HistoryEntryId,
        recorder: String,
        decision: String,
        via: Via,
        agreed_on: NaiveDate,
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
            F::FinalsReleased { .. } => E::FinalsReleased,
            F::FinalsWithdrawn { .. } => E::FinalsWithdrawn,
            F::RecordedForYou { .. } => E::RecordedForYou,
            F::StudioNote { .. } => E::StudioNote,
            F::MilestoneDone { .. } => E::MilestoneDone,
            F::Reminder { .. } => E::Reminder,
            F::FeedbackArrived { .. } => E::FeedbackArrived,
            F::ClientApproved { .. } => E::ClientApproved,
            F::ExtraRoundRequested { .. } => E::ExtraRoundRequested,
            F::PlanConfirmed { .. } => E::PlanConfirmed,
            F::DateChangeAnswered { .. } => E::DateChangeAnswered,
            F::AssignedToYou { .. } => E::AssignedToYou,
            F::DatesChanged { .. } => E::DatesChanged,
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

/// The app path of a history entry (cross-plan ruling 2: Plan 6's page). Every link to a
/// recorded decision lands here.
pub fn history_entry_path(project: ProjectId, entry: HistoryEntryId) -> String {
    format!("/projects/{project}/history#entry-{entry}")
}

/// "Tue 2 Dec" (IST calendar date, D31).
pub fn day(d: NaiveDate) -> String {
    d.format("%a %-d %b").to_string()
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
        "Recorded on your behalf: {decision}, agreed {}, {}. Note from the studio: \"{note}\". If this isn't right, reply to the studio.",
        via_phrase(via),
        day(agreed_on)
    )
}

fn wa(template: &'static str, params: Vec<String>) -> Option<WaMessage> {
    Some(WaMessage {
        template,
        params: params.iter().map(|p| wa_param(p)).collect(),
    })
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
                "{}: {milestone} V{version} is ready for your review",
                project.name
            ),
            due_on.map_or_else(
                || "Please send your feedback.".to_string(),
                |d| format!("Please send your feedback by {}.", day(d)),
            ),
            wa(
                "xp_review_ready",
                vec![
                    first,
                    project.name.clone(),
                    format!("{milestone} V{version}"),
                    due_on.map_or_else(|| "soon".to_string(), day),
                ],
            ),
        ),
        F::PlanSent { project, updated } => (
            if *updated {
                format!(
                    "{}: an updated plan is ready for you to confirm",
                    project.name
                )
            } else {
                format!("{}: the plan is ready for you to confirm", project.name)
            },
            "Check the dates and confirm the plan.".to_string(),
            wa("xp_plan_ready", vec![first, project.name.clone()]),
        ),
        F::DateChangeRequested {
            project,
            milestone,
            from,
            to: new,
            reason,
        } => (
            format!(
                "{}: the studio asks to move {milestone} to {}",
                project.name,
                day(*new)
            ),
            format!(
                "Now {}. Reason: \"{reason}\". Approve or decline it in the portal.",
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
                .map_or_else(String::new, |r| format!("Reason: \"{r}\".")),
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
            reason,
        } => (
            format!(
                "{}: round {round} won't count toward your {limit} rounds",
                project.name
            ),
            reason
                .as_ref()
                .map_or_else(String::new, |r| format!("Reason: \"{r}\".")),
            None,
        ),
        F::ReviewReopened { project, milestone } => (
            format!(
                "{}: the studio reopened the review of {milestone}",
                project.name
            ),
            String::new(),
            None,
        ),
        F::FinalsReleased { project, label } => (
            format!("{}: your final files are ready to download", project.name),
            format!("{label}."),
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
            format!("{}: the studio took back {label}", project.name),
            format!("The studio took back {label}: {reason}."),
            wa(
                "xp_finals_withdrawn",
                vec![first, label.clone(), project.name.clone(), reason.clone()],
            ),
        ),
        F::RecordedForYou {
            project,
            decision,
            via,
            agreed_on,
            note,
            ..
        } => (
            format!("{}: recorded on your behalf", project.name),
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
        F::MilestoneDone { project, milestone } => (
            format!("{}: {milestone} is done", project.name),
            String::new(),
            None,
        ),
        F::Reminder {
            project,
            what,
            step,
            due_on,
        } => {
            let what = match what {
                ReminderWhat::Feedback { milestone, version } => {
                    format!("your feedback on {milestone} V{version}")
                }
                ReminderWhat::Plan => "confirming the plan".to_string(),
                ReminderWhat::DateChange { milestone } => {
                    format!("the date change for {milestone}")
                }
            };
            let (title, when) = match step {
                Step::DayBefore => (
                    format!("{}: {what} is due tomorrow", project.name),
                    "tomorrow".to_string(),
                ),
                Step::DueDay => (
                    format!("{}: {what} is due today", project.name),
                    "today".to_string(),
                ),
                Step::Overdue(_) => (
                    format!("{}: {what} was due {}", project.name, day(*due_on)),
                    day(*due_on),
                ),
            };
            (
                title,
                String::new(),
                wa("xp_reminder", vec![first, project.name.clone(), what, when]),
            )
        }
        F::FeedbackArrived {
            project,
            milestone,
            version,
            round,
            changes,
            client_name,
            recorded_by,
            over_limit,
        } => {
            let mut body = match recorded_by {
                Some(name) => format!("{changes} changes recorded for the client by {name}."),
                None => format!("{changes} changes from {client_name}."),
            };
            if *over_limit {
                body.push_str(" Over the limit: the client asks for an extra round.");
            }
            (
                format!(
                    "{}: round {round} arrived on {milestone} V{version}",
                    project.code
                ),
                body,
                wa(
                    "xp_feedback_arrived",
                    vec![
                        format!("{} {}", project.code, project.name),
                        round.to_string(),
                        format!("{milestone} V{version}"),
                        changes.to_string(),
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
                    project.code
                ),
                Some((k, total)) => format!(
                    "{}: the client approved {k} of {total} files in {milestone} V{version}",
                    project.code
                ),
            };
            if let Some(name) = recorded_by {
                title.push_str(&format!(" (recorded by {name})"));
            }
            let whatsapp = if items.is_none() {
                wa(
                    "xp_client_approved",
                    vec![
                        format!("{} {}", project.code, project.name),
                        format!("{milestone} V{version}"),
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
                project.code
            ),
            format!("Round {round} is over the limit of {limit}. Approve or decline it."),
            wa(
                "xp_extra_round_requested",
                vec![
                    format!("{} {}", project.code, project.name),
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
                    project.code
                ),
                None => format!("{}: {client_name} confirmed the plan", project.code),
            },
            String::new(),
            wa(
                "xp_plan_confirmed",
                vec![
                    format!("{} {}", project.code, project.name),
                    client_name.clone(),
                    day(*confirmed_on),
                ],
            ),
        ),
        F::DateChangeAnswered {
            project,
            milestone,
            to: date,
            approved,
        } => {
            let verb = if *approved { "approved" } else { "declined" };
            (
                format!(
                    "{}: the client {verb} moving {milestone} to {}",
                    project.code,
                    day(*date)
                ),
                String::new(),
                wa(
                    "xp_date_change_answered",
                    vec![
                        format!("{} {}", project.code, project.name),
                        verb.to_string(),
                        milestone.clone(),
                        day(*date),
                    ],
                ),
            )
        }
        F::AssignedToYou { project, item } => {
            let title = if batch_count > 1 {
                format!("{}: {batch_count} changes are yours", project.code)
            } else {
                format!("{}: {item} is yours", project.code)
            };
            let what = if batch_count > 1 {
                format!("{batch_count} items")
            } else {
                item.clone()
            };
            (
                title,
                String::new(),
                wa(
                    "xp_assigned",
                    vec![format!("{} {}", project.code, project.name), what],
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
                    project.code
                )
            } else {
                format!(
                    "{}: {name} now runs {}–{}",
                    project.code,
                    day(*start),
                    day(*end)
                )
            };
            if *client_approval {
                title.push_str(" (the client agreed the new date)");
            }
            (title, String::new(), None)
        }
        F::ClientLate {
            project,
            days,
            evidence,
        } => (
            format!("{}: client feedback arrived {days} days late", project.code),
            evidence.clone(),
            None,
        ),
        F::RecordedByColleague {
            recorder,
            decision,
            via,
            agreed_on,
            ..
        } => (
            format!(
                "{recorder} recorded the client's {decision} (agreed {}, {})",
                via_phrase(*via),
                day(*agreed_on)
            ),
            String::new(),
            None,
        ),
        F::WhatsAppReply {
            client_name,
            projects,
            text,
        } => (
            format!("WhatsApp from {client_name} ({})", projects.join(", ")),
            format!("\"{text}\""),
            None,
        ),
        F::DoubleBooked {
            person,
            from,
            to: until,
            items,
        } => (
            format!("{person} is double-booked {}–{}", day(*from), day(*until)),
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
            wa("xp_admin_alert", vec![title.clone(), detail.clone()]),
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
    let email_html = format!(
        "<p><strong>{}</strong></p><p>{}</p>",
        escape_html(&title),
        escape_html(&body)
    );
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
            "Recorded on your behalf: confirmation of the plan for Lumen film, agreed on a call, Mon 30 Nov. Note from the studio: \"Asha confirmed all dates\". If this isn't right, reply to the studio."
        );
        assert_eq!(c.title, "Lumen film: recorded on your behalf");
        let wa = c.whatsapp.unwrap();
        assert_eq!(wa.template, "xp_recorded_for_you");
        assert_eq!(wa.params.len(), templates::get(wa.template).unwrap().params);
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
        assert_eq!(c.title, "Lumen film: Lighting V3 is ready for your review");
        assert_eq!(c.body, "Please send your feedback by Tue 1 Dec.");
        let wa = c.whatsapp.unwrap();
        assert_eq!(
            wa.params,
            vec!["Asha", "Lumen film", "Lighting V3", "Tue 1 Dec"]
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
            },
            Side::Studio,
            "Lena",
            1,
        );
        assert_eq!(c.title, "LUM: round 2 arrived on Lighting V3");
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
            vec!["Backups failing", "line one"]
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
}
