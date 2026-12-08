//! The customer-care window (design §8.4): free text only within 24 hours of the person's last
//! incoming message; outside it an approved template is required. Also who may be sent to at
//! all (an opted-out or do-not-contact person, or one with no main number, never).

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

/// How long a person's message keeps the window open.
pub const WINDOW: Duration = Duration::hours(24);

/// Whether free text may be sent now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Window {
    /// Free text may be sent for `minutes_left` more minutes (rounded down; at least 1).
    Open { minutes_left: i64 },
    /// Only an approved template may be sent.
    TemplateRequired,
}

/// The window given the person's newest incoming message. It closes exactly 24 hours after
/// that message; a message dated in the future (clock drift) counts as just now.
pub fn window(last_inbound: Option<DateTime<Utc>>, now: DateTime<Utc>) -> Window {
    let Some(last) = last_inbound else {
        return Window::TemplateRequired;
    };
    let last = last.min(now);
    let left = last + WINDOW - now;
    if left <= Duration::zero() {
        Window::TemplateRequired
    } else {
        Window::Open {
            minutes_left: left.num_minutes().max(1),
        }
    }
}

/// Why a send is refused before anything goes to Meta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendBlock {
    DoNotContact,
    OptedOut,
    NoMainNumber,
    /// Free text outside the window.
    TemplateRequired,
}

impl SendBlock {
    /// The `code` of the API's `409`.
    pub fn code(self) -> &'static str {
        match self {
            SendBlock::DoNotContact => "do_not_contact",
            SendBlock::OptedOut => "opted_out",
            SendBlock::NoMainNumber => "no_main_number",
            SendBlock::TemplateRequired => "template_required",
        }
    }
}

/// May a message go to this person? The first closed gate answers (do not contact, opted out,
/// no main number); then free text needs an open window.
pub fn check_send(
    do_not_contact: bool,
    whatsapp_opt_out: bool,
    has_main_number: bool,
    window: Window,
    is_template: bool,
) -> Result<(), SendBlock> {
    if do_not_contact {
        return Err(SendBlock::DoNotContact);
    }
    if whatsapp_opt_out {
        return Err(SendBlock::OptedOut);
    }
    if !has_main_number {
        return Err(SendBlock::NoMainNumber);
    }
    if !is_template && window == Window::TemplateRequired {
        return Err(SendBlock::TemplateRequired);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 9, 9, h, m, 0).unwrap()
    }

    #[test]
    fn no_incoming_message_means_a_template() {
        assert_eq!(window(None, at(12, 0)), Window::TemplateRequired);
    }

    #[test]
    fn open_inside_24_hours_and_closed_at_exactly_24() {
        let last = at(1, 0);
        assert_eq!(
            window(Some(last), at(12, 0)),
            Window::Open {
                minutes_left: 13 * 60
            }
        );
        assert_eq!(
            window(
                Some(last),
                last + Duration::hours(24) - Duration::seconds(30)
            ),
            Window::Open { minutes_left: 1 }
        );
        assert_eq!(
            window(Some(last), last + Duration::hours(24)),
            Window::TemplateRequired
        );
        assert_eq!(
            window(Some(last), last + Duration::hours(30)),
            Window::TemplateRequired
        );
    }

    #[test]
    fn a_message_from_the_future_counts_as_now() {
        assert_eq!(
            window(Some(at(13, 0)), at(12, 0)),
            Window::Open {
                minutes_left: 24 * 60
            }
        );
    }

    #[test]
    fn the_first_closed_gate_answers() {
        let open = Window::Open { minutes_left: 60 };
        let closed = Window::TemplateRequired;
        assert_eq!(
            check_send(true, true, false, closed, false),
            Err(SendBlock::DoNotContact)
        );
        assert_eq!(
            check_send(false, true, false, closed, true),
            Err(SendBlock::OptedOut)
        );
        assert_eq!(
            check_send(false, false, false, open, false),
            Err(SendBlock::NoMainNumber)
        );
        assert_eq!(
            check_send(false, false, true, closed, false),
            Err(SendBlock::TemplateRequired)
        );
        assert_eq!(check_send(false, false, true, closed, true), Ok(()));
        assert_eq!(check_send(false, false, true, open, false), Ok(()));
        assert_eq!(check_send(false, false, true, open, true), Ok(()));
    }

    #[test]
    fn the_window_serialises_with_a_state() {
        assert_eq!(
            serde_json::to_string(&Window::Open { minutes_left: 5 }).unwrap(),
            r#"{"state":"open","minutes_left":5}"#
        );
        assert_eq!(
            serde_json::to_string(&Window::TemplateRequired).unwrap(),
            r#"{"state":"template_required"}"#
        );
    }
}
