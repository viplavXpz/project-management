//! Sales statuses and the rules of design §6.2. The list itself is data
//! (`app.sales_statuses`, editable by the sales lead); the rules key off its flags.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Lane {
    Working,
    Meeting,
    Closed,
}

impl Lane {
    pub fn as_str(self) -> &'static str {
        match self {
            Lane::Working => "working",
            Lane::Meeting => "meeting",
            Lane::Closed => "closed",
        }
    }

    pub fn parse(s: &str) -> Option<Lane> {
        match s {
            "working" => Some(Lane::Working),
            "meeting" => Some(Lane::Meeting),
            "closed" => Some(Lane::Closed),
            _ => None,
        }
    }
}

/// One row of `app.sales_statuses`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct StatusDef {
    pub code: String,
    pub label: String,
    pub lane: Lane,
    pub needs_follow_up: bool,
    pub quick_button: bool,
    pub hidden: bool,
    pub position: i32,
}

/// A status change asked for by a person (or by the tool for its few mechanical ones).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SetStatus {
    pub code: String,
    #[serde(default)]
    pub follow_up_on: Option<NaiveDate>,
    #[serde(default)]
    pub follow_up_time: Option<NaiveTime>,
    #[serde(default)]
    pub meeting_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub meeting_remarks: Option<String>,
    #[serde(default)]
    pub lost_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StatusError {
    #[error("unknown_status")]
    UnknownStatus,
    #[error("follow_up_date_required")]
    FollowUpDateRequired,
    #[error("meeting_time_required")]
    MeetingTimeRequired,
    /// Company onboarded is reached by onboarding the company, not by a status change.
    #[error("onboard_instead")]
    OnboardInstead,
}

impl StatusError {
    /// The API error code.
    pub fn code(self) -> &'static str {
        match self {
            StatusError::UnknownStatus => "unknown_status",
            StatusError::FollowUpDateRequired => "follow_up_date_required",
            StatusError::MeetingTimeRequired => "meeting_time_required",
            StatusError::OnboardInstead => "onboard_instead",
        }
    }
}

/// The status onboarding sets (design §11).
pub const ONBOARDED: &str = "CO";

/// May a plain status change (the person page, the wrap-up card, closing parked leads) go from
/// `from` to `to`? Not to Company onboarded: only onboarding makes the client, the draft project
/// and the notice, and a plain change would skip all three (review finding P4). Saving CO again
/// for someone already at CO is fine: after onboarding from the wrap-up card, the card saves
/// the call at CO.
pub fn plain_change(from: &str, to: &str) -> Result<(), StatusError> {
    if to == ONBOARDED && from != ONBOARDED {
        Err(StatusError::OnboardInstead)
    } else {
        Ok(())
    }
}

/// The person's fields to write for a status change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusWrite {
    pub code: String,
    pub lane: Lane,
    /// Written as is (`None` clears).
    pub follow_up_on: Option<NaiveDate>,
    pub follow_up_time: Option<NaiveTime>,
    /// Written only when `Some` (an earlier meeting stays on record otherwise).
    pub meeting_at: Option<DateTime<Utc>>,
    pub meeting_remarks: Option<String>,
    /// Written only when `Some`; cleared when the lane is not closed.
    pub lost_reason: Option<String>,
    /// Reset the retry state (tries 0, no retry date, not parked). True for every change except
    /// NR, which the unanswered-call path sets and which must keep counting attempts (§9.1).
    pub reset_retry: bool,
}

/// The code the tool sets after an unanswered call.
pub const NO_RESPONSE: &str = "NR";

/// Rules of design §6.2: a follow-up date is kept only when `needs_follow_up` (and is then
/// required); a meeting-lane status needs `meeting_at`; a closed lane clears follow-up and retry.
pub fn apply_status(def: &StatusDef, req: &SetStatus) -> Result<StatusWrite, StatusError> {
    if def.code != req.code {
        return Err(StatusError::UnknownStatus);
    }
    let (follow_up_on, follow_up_time) = if def.needs_follow_up {
        let Some(day) = req.follow_up_on else {
            return Err(StatusError::FollowUpDateRequired);
        };
        (Some(day), req.follow_up_time)
    } else {
        (None, None)
    };
    if def.lane == Lane::Meeting && req.meeting_at.is_none() {
        return Err(StatusError::MeetingTimeRequired);
    }
    let closed = def.lane == Lane::Closed;
    Ok(StatusWrite {
        code: def.code.clone(),
        lane: def.lane,
        follow_up_on: if closed { None } else { follow_up_on },
        follow_up_time: if closed { None } else { follow_up_time },
        meeting_at: req.meeting_at,
        meeting_remarks: req
            .meeting_remarks
            .as_ref()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()),
        lost_reason: if closed {
            req.lost_reason
                .as_ref()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        } else {
            None
        },
        reset_retry: closed || def.code != NO_RESPONSE,
    })
}

/// May the tool set NR after an unanswered call? Only when the person is not further along:
/// at UNKNOWN, NR, NC or FU.
pub fn may_auto_no_response(current: &str) -> bool {
    matches!(current, "UNKNOWN" | "NR" | "NC" | "FU")
}

/// What a status key that no longer exists reads as (never the raw key).
pub const REMOVED_LABEL: &str = "a removed status";

/// A status as people see it: its shown code and its name, by key (`app.sales_statuses.code`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatusNames {
    names: std::collections::HashMap<String, (String, String)>,
}

impl StatusNames {
    /// From (key, shown code, name) triples.
    pub fn new(rows: impl IntoIterator<Item = (String, String, String)>) -> Self {
        StatusNames {
            names: rows
                .into_iter()
                .map(|(key, code, label)| (key, (code, label)))
                .collect(),
        }
    }

    /// The shown code of `key`; the key itself when the status is gone.
    pub fn code(&self, key: &str) -> String {
        self.names
            .get(key)
            .map_or_else(|| key.to_string(), |(c, _)| c.clone())
    }

    /// The name of `key`; [`REMOVED_LABEL`] when the status is gone.
    pub fn label(&self, key: &str) -> String {
        self.names
            .get(key)
            .map_or_else(|| REMOVED_LABEL.to_string(), |(_, l)| l.clone())
    }

    /// Is `key` a status of the studio?
    pub fn has(&self, key: &str) -> bool {
        self.names.contains_key(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn def(code: &str, lane: Lane, needs_follow_up: bool) -> StatusDef {
        StatusDef {
            code: code.into(),
            label: code.into(),
            lane,
            needs_follow_up,
            quick_button: false,
            hidden: false,
            position: 0,
        }
    }

    fn day(d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap()
    }

    #[test]
    fn follow_up_kept_only_for_follow_up_statuses() {
        let req = SetStatus {
            code: "CB".into(),
            follow_up_on: Some(day(10)),
            follow_up_time: NaiveTime::from_hms_opt(15, 30, 0),
            ..Default::default()
        };
        let w = apply_status(&def("CB", Lane::Working, true), &req).unwrap();
        assert_eq!(w.follow_up_on, Some(day(10)));
        assert_eq!(w.follow_up_time, NaiveTime::from_hms_opt(15, 30, 0));
        assert!(w.reset_retry);

        let req = SetStatus {
            code: "NI".into(),
            follow_up_on: Some(day(10)),
            ..Default::default()
        };
        let w = apply_status(&def("NI", Lane::Closed, false), &req).unwrap();
        assert_eq!(w.follow_up_on, None);
        assert_eq!(w.follow_up_time, None);
    }

    #[test]
    fn cb_without_a_date_is_refused() {
        let req = SetStatus {
            code: "CB".into(),
            ..Default::default()
        };
        assert_eq!(
            apply_status(&def("CB", Lane::Working, true), &req),
            Err(StatusError::FollowUpDateRequired)
        );
    }

    #[test]
    fn ms_needs_a_meeting_time() {
        let ms = def("MS", Lane::Meeting, false);
        let req = SetStatus {
            code: "MS".into(),
            ..Default::default()
        };
        assert_eq!(
            apply_status(&ms, &req),
            Err(StatusError::MeetingTimeRequired)
        );
        let at = DateTime::parse_from_rfc3339("2026-12-10T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let req = SetStatus {
            code: "MS".into(),
            meeting_at: Some(at),
            meeting_remarks: Some("  Demo of the mixer film ".into()),
            ..Default::default()
        };
        let w = apply_status(&ms, &req).unwrap();
        assert_eq!(w.meeting_at, Some(at));
        assert_eq!(w.meeting_remarks.as_deref(), Some("Demo of the mixer film"));
    }

    #[test]
    fn closed_lane_clears_follow_up_and_retry() {
        let req = SetStatus {
            code: "NI".into(),
            follow_up_on: Some(day(12)),
            lost_reason: Some("Budget".into()),
            ..Default::default()
        };
        let w = apply_status(&def("NI", Lane::Closed, false), &req).unwrap();
        assert_eq!(w.lane, Lane::Closed);
        assert_eq!((w.follow_up_on, w.follow_up_time), (None, None));
        assert!(w.reset_retry);
        assert_eq!(w.lost_reason.as_deref(), Some("Budget"));
        // A working status drops a stray lost reason.
        let req = SetStatus {
            code: "DC".into(),
            lost_reason: Some("Budget".into()),
            ..Default::default()
        };
        let w = apply_status(&def("DC", Lane::Working, false), &req).unwrap();
        assert_eq!(w.lost_reason, None);
    }

    #[test]
    fn nr_keeps_counting_tries() {
        let req = SetStatus {
            code: "NR".into(),
            ..Default::default()
        };
        let w = apply_status(&def("NR", Lane::Working, false), &req).unwrap();
        assert!(!w.reset_retry);
    }

    #[test]
    fn a_mismatched_definition_is_unknown() {
        let req = SetStatus {
            code: "XX".into(),
            ..Default::default()
        };
        assert_eq!(
            apply_status(&def("CB", Lane::Working, true), &req),
            Err(StatusError::UnknownStatus)
        );
    }

    #[test]
    fn auto_no_response_only_from_early_statuses() {
        for c in ["UNKNOWN", "NR", "NC", "FU"] {
            assert!(may_auto_no_response(c), "{c}");
        }
        for c in ["CB", "MS", "DC", "CO", "NI", "FP", "MB"] {
            assert!(!may_auto_no_response(c), "{c}");
        }
    }

    #[test]
    fn company_onboarded_only_by_onboarding() {
        for from in ["DC", "MS", "UNKNOWN", "NI"] {
            assert_eq!(
                plain_change(from, "CO"),
                Err(StatusError::OnboardInstead),
                "{from}"
            );
        }
        assert_eq!(plain_change("CO", "CO"), Ok(()));
        assert_eq!(plain_change("CO", "NI"), Ok(()));
        assert_eq!(plain_change("DC", "MS"), Ok(()));
        assert_eq!(StatusError::OnboardInstead.code(), "onboard_instead");
    }

    #[test]
    fn names_give_the_code_and_label_and_never_a_raw_key_for_a_removed_one() {
        let n = StatusNames::new([("UNKNOWN".into(), "UNK".into(), "Unknown".into())]);
        assert_eq!(n.code("UNKNOWN"), "UNK");
        assert_eq!(n.label("UNKNOWN"), "Unknown");
        assert!(n.has("UNKNOWN") && !n.has("GONE"));
        assert_eq!(n.label("GONE"), REMOVED_LABEL);
        assert_eq!(n.code("GONE"), "GONE");
    }
}
