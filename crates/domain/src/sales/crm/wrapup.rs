//! The wrap-up after a call (design §8.2): what to save, by the rules.

use crate::sales::status::{NO_RESPONSE, SetStatus, may_auto_no_response};
use crate::sales::wrapup::WrapUp;

/// Most characters of a remark.
pub const REMARK_MAX_CHARS: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WrapUpError {
    /// A connected call needs a status.
    #[error("status_required")]
    StatusRequired,
    #[error("remark_too_long")]
    RemarkTooLong,
    /// "Later today" is for a call that connected.
    #[error("later_today_needs_a_connected_call")]
    LaterTodayNotConnected,
    /// "Later today" is a call-back: no other status goes with it.
    #[error("later_today_is_a_call_back")]
    LaterTodayOtherStatus,
}

impl WrapUpError {
    pub fn code(self) -> &'static str {
        match self {
            WrapUpError::StatusRequired => "status_required",
            WrapUpError::RemarkTooLong => "remark_too_long",
            WrapUpError::LaterTodayNotConnected => "later_today_needs_a_connected_call",
            WrapUpError::LaterTodayOtherStatus => "later_today_is_a_call_back",
        }
    }
}

/// What a wrap-up asks the database to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The status to set, if any (a sent status, or NR after an unanswered call).
    pub status: Option<SetStatus>,
    /// The remark, trimmed; `None` when empty.
    pub remark: Option<String>,
    /// "Later today": `status` is CB and the database fills in its follow-up.
    pub later_today: bool,
}

/// The status "Later today" sets: a call-back.
pub const CALL_BACK: &str = "CB";

/// Decide the status of a wrap-up. Connected: the status is required. Not connected: a sent
/// status (the "Call back on…" choice) is applied; otherwise NR when the person is at UNKNOWN,
/// NR, NC or FU, and nothing when they are further along.
pub fn plan(current_status: &str, w: &WrapUp) -> Result<Plan, WrapUpError> {
    let remark = w
        .remark
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(str::to_string);
    if remark
        .as_ref()
        .is_some_and(|r| r.chars().count() > REMARK_MAX_CHARS)
    {
        return Err(WrapUpError::RemarkTooLong);
    }
    if w.later_today {
        if !w.connected {
            return Err(WrapUpError::LaterTodayNotConnected);
        }
        if w.status.as_ref().is_some_and(|s| s.code != CALL_BACK) {
            return Err(WrapUpError::LaterTodayOtherStatus);
        }
        return Ok(Plan {
            status: Some(SetStatus {
                code: CALL_BACK.into(),
                ..Default::default()
            }),
            remark,
            later_today: true,
        });
    }
    let status = if w.connected {
        Some(w.status.clone().ok_or(WrapUpError::StatusRequired)?)
    } else if let Some(s) = &w.status {
        Some(s.clone())
    } else if may_auto_no_response(current_status) {
        Some(SetStatus {
            code: NO_RESPONSE.into(),
            ..Default::default()
        })
    } else {
        None
    };
    Ok(Plan {
        status,
        remark,
        later_today: false,
    })
}

/// The timeline line of a wrap-up: `"Call back. Liked the mixer film."` when connected, and
/// `"No response. No answer, attempt 2."` when not (`code` is the name of the status the person
/// has afterwards; entries written before 0090 have its key here).
pub fn summary_text(code: &str, connected: bool, remark: Option<&str>, attempt: i32) -> String {
    let remark = remark.map(str::trim).filter(|r| !r.is_empty());
    if connected {
        match remark {
            Some(r) => format!("{code}. {r}"),
            None => format!("{code}."),
        }
    } else {
        // No attempt number on a lead whose tries do not count (a qualified lead, sdr #1).
        let base = if attempt > 0 {
            format!("{code}. No answer, attempt {attempt}.")
        } else {
            format!("{code}. No answer.")
        };
        match remark {
            Some(r) => format!("{base} {r}"),
            None => base,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sales::wrapup::CallSource;

    fn w(connected: bool, status: Option<&str>, remark: Option<&str>) -> WrapUp {
        WrapUp {
            call_id: None,
            source: CallSource::Phone,
            connected,
            number_e164: None,
            status: status.map(|c| SetStatus {
                code: c.into(),
                ..Default::default()
            }),
            remark: remark.map(str::to_string),
            later_today: false,
            client_key: None,
        }
    }

    #[test]
    fn later_today_is_a_call_back_on_a_connected_call() {
        let mut later = w(true, None, Some("Busy, call later"));
        later.later_today = true;
        let p = plan("UNKNOWN", &later).unwrap();
        assert!(p.later_today);
        assert_eq!(p.status.unwrap().code, "CB");
        assert_eq!(p.remark.as_deref(), Some("Busy, call later"));
        // CB sent with it is fine; another status is not.
        let mut cb = w(true, Some("CB"), None);
        cb.later_today = true;
        assert_eq!(plan("UNKNOWN", &cb).unwrap().status.unwrap().code, "CB");
        let mut dc = w(true, Some("DC"), None);
        dc.later_today = true;
        assert_eq!(
            plan("UNKNOWN", &dc),
            Err(WrapUpError::LaterTodayOtherStatus)
        );
        // Not for a call that did not connect.
        let mut missed = w(false, None, None);
        missed.later_today = true;
        assert_eq!(
            plan("UNKNOWN", &missed),
            Err(WrapUpError::LaterTodayNotConnected)
        );
        assert_eq!(
            WrapUpError::LaterTodayNotConnected.code(),
            "later_today_needs_a_connected_call"
        );
    }

    #[test]
    fn connected_needs_a_status() {
        assert_eq!(
            plan("UNKNOWN", &w(true, None, None)),
            Err(WrapUpError::StatusRequired)
        );
        let p = plan("UNKNOWN", &w(true, Some("DC"), Some("  Good call "))).unwrap();
        assert_eq!(p.status.unwrap().code, "DC");
        assert_eq!(p.remark.as_deref(), Some("Good call"));
    }

    #[test]
    fn not_connected_defaults_to_nr_only_from_early_statuses() {
        for early in ["UNKNOWN", "NR", "FU"] {
            let p = plan(early, &w(false, None, None)).unwrap();
            assert_eq!(p.status.unwrap().code, "NR", "{early}");
        }
        for later in ["NC", "CB", "MS", "DC", "FP"] {
            assert_eq!(
                plan(later, &w(false, None, None)).unwrap().status,
                None,
                "{later}"
            );
        }
        // A sent status ("Call back on…") is applied instead.
        let p = plan("UNKNOWN", &w(false, Some("CB"), None)).unwrap();
        assert_eq!(p.status.unwrap().code, "CB");
    }

    #[test]
    fn a_very_long_remark_is_refused() {
        let long = "x".repeat(REMARK_MAX_CHARS + 1);
        assert_eq!(
            plan("UNKNOWN", &w(true, Some("DC"), Some(&long))),
            Err(WrapUpError::RemarkTooLong)
        );
    }

    #[test]
    fn summary_text() {
        assert_eq!(
            super::summary_text("CB", true, Some("Liked the film."), 0),
            "CB. Liked the film."
        );
        assert_eq!(super::summary_text("DC", true, None, 0), "DC.");
        assert_eq!(super::summary_text("DC", false, None, 0), "DC. No answer.");
        assert_eq!(
            super::summary_text("NR", false, None, 3),
            "NR. No answer, attempt 3."
        );
    }
}
