//! The known-device cookie (SEC-1/SEC-2 ruling).
//!
//! A browser that signs in successfully with a code receives `xp_known_device`, valid for 90
//! days: `v1.<user id>.<issued at, unix seconds>.<mac>`, where `mac` is
//! `HMAC-SHA256(OTP_HMAC_SECRET, "xp-known-device-v1" || user id || "." || issued at)` in
//! base64url. It carries no secret of its own and grants nothing by itself: the sign-in code is
//! still required. It only lets the person's own browser skip the cross-browser throttles (wrong
//! codes and code requests) that someone guessing from other browsers can run up.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::otp::KeyError;

/// Name of the cookie.
pub const COOKIE: &str = "xp_known_device";
/// Lifetime of the cookie, in seconds (90 days).
pub const MAX_AGE_SECS: i64 = 90 * 24 * 60 * 60;

fn lifetime() -> Duration {
    Duration::seconds(MAX_AGE_SECS)
}

fn mac(secret: &[u8], user: &str, issued: i64) -> Result<Hmac<Sha256>, KeyError> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).map_err(|_| KeyError)?;
    mac.update(b"xp-known-device-v1");
    mac.update(user.as_bytes());
    mac.update(b".");
    mac.update(issued.to_string().as_bytes());
    Ok(mac)
}

/// Whether `s` is a plausible user id (a UUID's text): it must not contain the separator.
fn is_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// The cookie value for `user` (a UUID's text) issued at `now`.
pub fn issue(secret: &[u8], user: &str, now: DateTime<Utc>) -> Result<String, KeyError> {
    if !is_id(user) {
        return Err(KeyError);
    }
    let issued = now.timestamp();
    let tag = mac(secret, user, issued)?.finalize().into_bytes();
    Ok(format!(
        "v1.{user}.{issued}.{}",
        URL_SAFE_NO_PAD.encode(tag)
    ))
}

/// The user a cookie value names, when its MAC checks out and it was issued within the last 90
/// days (and not in the future) at `now`.
pub fn verify(secret: &[u8], value: &str, now: DateTime<Utc>) -> Option<String> {
    let mut parts = value.split('.');
    let (Some("v1"), Some(user), Some(issued), Some(tag), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return None;
    };
    if !is_id(user) {
        return None;
    }
    let issued: i64 = issued.parse().ok()?;
    let at = DateTime::<Utc>::from_timestamp(issued, 0)?;
    if at > now + Duration::minutes(5) || now - at > lifetime() {
        return None;
    }
    let tag = URL_SAFE_NO_PAD.decode(tag).ok()?;
    mac(secret, user, issued).ok()?.verify_slice(&tag).ok()?;
    Some(user.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const USER: &str = "0190f5a2-7c3e-7a10-8000-000000000001";

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 2, 9, 0, 0).unwrap()
    }

    #[test]
    fn round_trips_within_ninety_days() {
        let v = issue(b"secret-one", USER, t0()).unwrap();
        assert_eq!(verify(b"secret-one", &v, t0()).as_deref(), Some(USER));
        assert_eq!(
            verify(b"secret-one", &v, t0() + Duration::days(89)).as_deref(),
            Some(USER)
        );
        assert_eq!(verify(b"secret-one", &v, t0() + Duration::days(91)), None);
    }

    #[test]
    fn rejects_other_keys_and_tampering() {
        let v = issue(b"secret-one", USER, t0()).unwrap();
        assert_eq!(verify(b"secret-two", &v, t0()), None);
        let other = v.replace(USER, "0190f5a2-7c3e-7a10-8000-000000000002");
        assert_eq!(verify(b"secret-one", &other, t0()), None);
        let issued = t0().timestamp().to_string();
        let later = v.replace(&issued, &(t0().timestamp() + 1).to_string());
        assert_eq!(verify(b"secret-one", &later, t0()), None);
        for junk in ["", "v1", "v2.a.1.x", &format!("{v}.extra"), "v1..1.AAAA"] {
            assert_eq!(verify(b"secret-one", junk, t0()), None, "{junk}");
        }
    }

    #[test]
    fn rejects_future_issue_and_bad_ids() {
        let v = issue(b"k", USER, t0() + Duration::hours(1)).unwrap();
        assert_eq!(verify(b"k", &v, t0()), None);
        assert!(issue(b"k", "a.b", t0()).is_err());
    }
}
