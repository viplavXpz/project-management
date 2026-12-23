//! The client's email rules (owner's decisions, 23 Dec 2026, plan "sales rules" D).
//!
//! - **Missing** means no email, or an email that bounced. An opted-out email counts as present:
//!   the client gave it, we only do not write to it. [`missing`] here and
//!   `app.sales_email_missing` in SQL (migration 0138) are the one definition.
//! - **Mail brochure (MB) and Meeting scheduled (MS) need an email**: every path where a rep sets
//!   one of them refuses a lead whose email is missing ([`require`]). Imports, Settings removing
//!   or re-laning a status, closing parked leads and the tool's own statuses are not checked: their
//!   leads join the reminder instead.
//! - **The reminder**: a rep's open leads at one of [`REMINDED`] with the email missing, unless the
//!   rep said the client won't share one.

use super::status::StatusError;

/// The statuses that need the client's email (by key: a re-code keeps the rule).
pub const NEEDS_EMAIL: [&str; 2] = ["MB", "MS"];

/// Does setting `code` need the client's email?
pub fn needs_email(code: &str) -> bool {
    NEEDS_EMAIL.contains(&code)
}

/// The statuses whose leads are reminded of a missing email: call back, future prospect,
/// discovery call done, and MB or MS that came in without one (an import, older data).
pub const REMINDED: [&str; 5] = ["CB", "MB", "MS", "DC", "FP"];

/// Is a lead at `code` reminded of a missing email?
pub fn reminded(code: &str) -> bool {
    REMINDED.contains(&code)
}

/// Is the client's email missing: none, blank, or bounced? An opted-out email is present.
pub fn missing(email: Option<&str>, bounced: bool) -> bool {
    bounced || email.map(str::trim).is_none_or(str::is_empty)
}

/// Setting `code` on a lead with this email: refused with [`StatusError::EmailRequired`] when the
/// status needs an email and it is missing.
pub fn require(code: &str, email: Option<&str>, bounced: bool) -> Result<(), StatusError> {
    if needs_email(code) && missing(email, bounced) {
        Err(StatusError::EmailRequired)
    } else {
        Ok(())
    }
}

/// The sentence of [`StatusError::EmailRequired`].
pub const EMAIL_REQUIRED: &str =
    "Add the client's email first: Mail brochure and Meeting scheduled need it.";

/// The sentence of [`StatusError::InvalidEmail`].
pub const INVALID_EMAIL: &str = "Type a full email address, like name@company.com.";

/// The history line of "Client won't share an email".
pub const WONT_SHARE: &str = "Client won't share an email";

/// The most leads the reminder lists at once (the total is said beside it).
pub const REMINDER_LIMIT: i64 = 20;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_is_none_blank_or_bounced() {
        assert!(missing(None, false));
        assert!(missing(Some(""), false));
        assert!(missing(Some("   "), false));
        assert!(missing(Some("anita@brightleaf.in"), true));
        assert!(!missing(Some("anita@brightleaf.in"), false));
    }

    #[test]
    fn only_mb_and_ms_need_an_email() {
        for c in NEEDS_EMAIL {
            assert!(needs_email(c), "{c}");
        }
        for c in [
            "CB", "FP", "DC", "NR", "NI", "FU", "UNKNOWN", "CO", "mb", "ms",
        ] {
            assert!(!needs_email(c), "{c}");
        }
    }

    #[test]
    fn mb_and_ms_are_refused_without_an_email() {
        for c in ["MB", "MS"] {
            assert_eq!(require(c, None, false), Err(StatusError::EmailRequired));
            assert_eq!(
                require(c, Some(" "), false),
                Err(StatusError::EmailRequired)
            );
            assert_eq!(
                require(c, Some("a@b.in"), true),
                Err(StatusError::EmailRequired),
                "a bounced email is missing"
            );
            assert_eq!(require(c, Some("a@b.in"), false), Ok(()));
        }
        // Any other status is never refused for the email.
        for c in ["CB", "FP", "DC", "NI"] {
            assert_eq!(require(c, None, true), Ok(()));
        }
        assert_eq!(StatusError::EmailRequired.code(), "email_required");
        assert_eq!(StatusError::InvalidEmail.code(), "invalid_email");
    }

    #[test]
    fn the_reminder_covers_cb_fp_dc_and_mb_ms() {
        for c in ["CB", "FP", "DC", "MB", "MS"] {
            assert!(reminded(c), "{c}");
        }
        for c in ["NR", "FU", "UNKNOWN", "NI", "CO", "NC", "RE", "NNF"] {
            assert!(!reminded(c), "{c}");
        }
        // Every status that needs an email is reminded of one.
        assert!(NEEDS_EMAIL.iter().all(|c| reminded(c)));
    }
}
