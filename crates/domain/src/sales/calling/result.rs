//! A call's outcome, read from the provider's own record of the call (design §8.1). Ported from
//! the old CRM's `call-status.ts` (`patchFromCallRecord`, `buildCallResult`).
//!
//! Exotel's record (`GET /v1/Accounts/<sid>/Calls/<CallSid>.json?details=true`) gives `Status`,
//! `Duration`, `Details.ConversationDuration` (talk seconds), the two legs' statuses and
//! `StartTime`/`EndTime` in India time with no zone.

use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use serde::{Deserialize, Serialize};

/// What the provider says about one call (the provider-neutral view of its record).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCall {
    /// The provider's status, as it gives it (`completed`, `no-answer`, `busy`, `failed`,
    /// `canceled`, `in-progress`, `ringing`, `queued`); empty when it has no record yet.
    pub status: String,
    pub duration_s: Option<i32>,
    /// Talk time; `None` when the record does not carry it (yet).
    pub talk_s: Option<i32>,
    /// The first leg (the rep's browser on an outgoing call).
    pub leg1_status: Option<String>,
    /// The second leg (the customer on an outgoing call); `None` when it was never dialled.
    pub leg2_status: Option<String>,
    /// Start and end as the provider writes them (Exotel: India time, no zone).
    pub start: Option<String>,
    pub end: Option<String>,
    pub recording_url: Option<String>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub direction: Option<String>,
}

/// How a call ended (the `result` of `app.sales_calls`, less `missed`, which only an incoming
/// call that reached nobody gets).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallOutcome {
    Answered,
    NoAnswer,
    Busy,
    Declined,
    Failed,
}

impl CallOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            CallOutcome::Answered => "answered",
            CallOutcome::NoAnswer => "no_answer",
            CallOutcome::Busy => "busy",
            CallOutcome::Declined => "declined",
            CallOutcome::Failed => "failed",
        }
    }

    /// The customer was reached and talked.
    pub fn connected(self) -> bool {
        self == CallOutcome::Answered
    }
}

/// The final outcome, or `None` while the call is not over (or its talk time is not in yet: a
/// `completed` record without talk time does not say whether the customer talked).
pub fn result_from(details: &ProviderCall) -> Option<CallOutcome> {
    let leg2 = details
        .leg2_status
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase());
    match status(details).as_str() {
        "completed" => match details.talk_s {
            None => None,
            Some(t) if t > 0 => Some(CallOutcome::Answered),
            Some(_) => Some(CallOutcome::NoAnswer),
        },
        "no-answer" | "no_answer" => Some(CallOutcome::NoAnswer),
        "busy" => Some(CallOutcome::Busy),
        // The rep hung up while the customer's phone was ringing: the customer did not answer.
        "failed" | "canceled" | "cancelled" if leg2.as_deref() == Some("canceled") => {
            Some(CallOutcome::NoAnswer)
        }
        "failed" | "canceled" | "cancelled" => Some(CallOutcome::Failed),
        _ => None,
    }
}

/// The provider still has the call going (ringing, queued or talking).
pub fn is_live(details: &ProviderCall) -> bool {
    matches!(
        status(details).as_str(),
        "in-progress" | "in_progress" | "ringing" | "queued"
    )
}

/// When the customer picked up: the end of the call minus the talk time, only when they talked.
pub fn answered_at(details: &ProviderCall) -> Option<DateTime<Utc>> {
    let talk = details.talk_s.filter(|t| *t > 0)?;
    Some(ended_at(details)? - chrono::Duration::seconds(i64::from(talk)))
}

/// When the call ended, from the record's end time (India time when it carries no zone).
pub fn ended_at(details: &ProviderCall) -> Option<DateTime<Utc>> {
    india_time(details.end.as_deref()?)
}

fn status(details: &ProviderCall) -> String {
    details.status.trim().to_ascii_lowercase()
}

fn india_time(raw: &str) -> Option<DateTime<Utc>> {
    let raw = raw.trim();
    let head = raw.get(..19)?;
    let naive = NaiveDateTime::parse_from_str(&head.replace('T', " "), "%Y-%m-%d %H:%M:%S").ok()?;
    chrono::FixedOffset::east_opt(5 * 3600 + 30 * 60)?
        .from_local_datetime(&naive)
        .single()
        .map(|t| t.with_timezone(&Utc))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(status: &str, duration: i32, talk: Option<i32>, end: Option<&str>) -> ProviderCall {
        ProviderCall {
            status: status.into(),
            duration_s: Some(duration),
            talk_s: talk,
            end: end.map(str::to_string),
            ..Default::default()
        }
    }

    fn legs(mut r: ProviderCall, leg1: Option<&str>, leg2: Option<&str>) -> ProviderCall {
        r.leg1_status = leg1.map(str::to_string);
        r.leg2_status = leg2.map(str::to_string);
        r
    }

    // Real Exotel records (?details=true), 30 Nov 2026, from the old CRM's call-result.test.ts.
    #[test]
    fn completed_with_talk_is_answered_and_picked_up_at_end_minus_talk() {
        let r = legs(
            rec("completed", 29, Some(14), Some("2026-11-30 14:03:42")),
            Some("completed"),
            Some("completed"),
        );
        assert_eq!(result_from(&r), Some(CallOutcome::Answered));
        assert!(CallOutcome::Answered.connected());
        let picked = Utc.with_ymd_and_hms(2026, 11, 30, 8, 33, 28).unwrap();
        assert_eq!(answered_at(&r), Some(picked));
        let ended = Utc.with_ymd_and_hms(2026, 11, 30, 8, 33, 42).unwrap();
        assert_eq!(ended_at(&r), Some(ended));
    }

    #[test]
    fn completed_with_zero_talk_is_no_answer() {
        let r = rec("completed", 5, Some(0), Some("2026-11-30 14:03:42"));
        assert_eq!(result_from(&r), Some(CallOutcome::NoAnswer));
        assert_eq!(answered_at(&r), None);
    }

    #[test]
    fn completed_without_talk_time_yet_is_not_final() {
        let r = rec("completed", 20, None, None);
        assert_eq!(result_from(&r), None);
        assert!(!is_live(&r));
    }

    #[test]
    fn busy_and_no_answer_map_and_are_not_connected() {
        let busy = legs(
            rec("busy", 26, Some(0), Some("2026-11-30 14:00:58")),
            Some("completed"),
            Some("busy"),
        );
        assert_eq!(result_from(&busy), Some(CallOutcome::Busy));
        assert_eq!(answered_at(&busy), None);
        let none = legs(
            rec("no-answer", 1, Some(0), Some("2026-11-30 13:52:26")),
            Some("no-answer"),
            None,
        );
        assert_eq!(result_from(&none), Some(CallOutcome::NoAnswer));
        assert_eq!(
            result_from(&rec("no_answer", 1, None, None)),
            Some(CallOutcome::NoAnswer)
        );
        assert!(!CallOutcome::Busy.connected() && !CallOutcome::NoAnswer.connected());
    }

    #[test]
    fn rep_hanging_up_while_the_customer_rings_is_no_answer() {
        // Exotel: failed, Leg2 canceled (the old CRM's CANCELED).
        let r = legs(
            rec("failed", 18, Some(0), Some("2026-11-30 19:09:36")),
            Some("completed"),
            Some("canceled"),
        );
        assert_eq!(result_from(&r), Some(CallOutcome::NoAnswer));
    }

    #[test]
    fn plain_failed_and_canceled_stay_failed() {
        let r = legs(rec("failed", 2, Some(0), None), Some("failed"), None);
        assert_eq!(result_from(&r), Some(CallOutcome::Failed));
        assert_eq!(
            result_from(&rec("cancelled", 0, None, None)),
            Some(CallOutcome::Failed)
        );
    }

    #[test]
    fn live_statuses_are_not_final() {
        for s in ["in-progress", "ringing", "queued", "In-Progress"] {
            let r = rec(s, 0, None, None);
            assert_eq!(result_from(&r), None, "{s}");
            assert!(is_live(&r), "{s}");
        }
        let nothing = ProviderCall::default();
        assert_eq!(result_from(&nothing), None);
        assert!(!is_live(&nothing));
    }

    #[test]
    fn times_without_a_zone_are_india_time_and_garbage_is_ignored() {
        let base = rec("completed", 20, Some(10), None);
        assert_eq!(answered_at(&base), None);
        let bad = rec("completed", 20, Some(10), Some("garbage"));
        assert_eq!(answered_at(&bad), None);
        assert_eq!(result_from(&bad), Some(CallOutcome::Answered));
        let iso = rec("completed", 20, Some(10), Some("2026-11-30T14:03:42"));
        assert_eq!(
            ended_at(&iso),
            Some(Utc.with_ymd_and_hms(2026, 11, 30, 8, 33, 42).unwrap())
        );
    }

    #[test]
    fn outcomes_name_the_call_results() {
        assert_eq!(CallOutcome::NoAnswer.as_str(), "no_answer");
        assert_eq!(CallOutcome::Answered.as_str(), "answered");
    }
}
