//! The known-device cookie (SEC-1/SEC-2 ruling).
//!
//! A browser that signs in successfully with a code receives `xp_known_device`, valid for 90
//! days: `v2.<user id>.<device id>.<generation>.<issued at, unix seconds>.<mac>`, where `mac` is
//! `HMAC-SHA256(OTP_HMAC_SECRET, "xp-known-device-v2" || the parts before it, joined by ".")` in
//! base64url. The device id is random per sign-in: wrong codes and code requests count against it
//! (XSEC-5), so a copied cookie is no unlimited pass. The generation is the person's
//! (`users.known_device_gen`): the database refuses an older one. It carries no secret of its own and grants nothing by itself: the sign-in code is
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

/// What a cookie names. `user` and `device` are UUIDs' texts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownDevice {
    pub user: String,
    pub device: String,
    pub generation: i32,
}

fn mac(secret: &[u8], d: &KnownDevice, issued: i64) -> Result<Hmac<Sha256>, KeyError> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).map_err(|_| KeyError)?;
    mac.update(b"xp-known-device-v2");
    mac.update(format!("{}.{}.{}.{issued}", d.user, d.device, d.generation).as_bytes());
    Ok(mac)
}

/// Whether `s` is a plausible id (a UUID's text): it must not contain the separator.
fn is_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 36 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
}

/// The cookie value for `d` issued at `now`.
pub fn issue(secret: &[u8], d: &KnownDevice, now: DateTime<Utc>) -> Result<String, KeyError> {
    if !is_id(&d.user) || !is_id(&d.device) {
        return Err(KeyError);
    }
    let issued = now.timestamp();
    let tag = mac(secret, d, issued)?.finalize().into_bytes();
    Ok(format!(
        "v2.{}.{}.{}.{issued}.{}",
        d.user,
        d.device,
        d.generation,
        URL_SAFE_NO_PAD.encode(tag)
    ))
}

/// What a cookie value names, when its MAC checks out and it was issued within the last 90
/// days (and not in the future) at `now`.
pub fn verify(secret: &[u8], value: &str, now: DateTime<Utc>) -> Option<KnownDevice> {
    let mut parts = value.split('.');
    let (Some("v2"), Some(user), Some(device), Some(generation), Some(issued), Some(tag), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return None;
    };
    if !is_id(user) || !is_id(device) {
        return None;
    }
    let d = KnownDevice {
        user: user.to_string(),
        device: device.to_string(),
        generation: generation.parse().ok()?,
    };
    let issued: i64 = issued.parse().ok()?;
    let at = DateTime::<Utc>::from_timestamp(issued, 0)?;
    if at > now + Duration::minutes(5) || now - at > lifetime() {
        return None;
    }
    let tag = URL_SAFE_NO_PAD.decode(tag).ok()?;
    mac(secret, &d, issued).ok()?.verify_slice(&tag).ok()?;
    Some(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    const USER: &str = "0190f5a2-7c3e-7a10-8000-000000000001";

    fn dev() -> KnownDevice {
        KnownDevice {
            user: USER.into(),
            device: "0190f5a2-7c3e-4a10-8000-0000000000aa".into(),
            generation: 3,
        }
    }

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 2, 9, 0, 0).unwrap()
    }

    #[test]
    fn round_trips_within_ninety_days() {
        let v = issue(b"secret-one", &dev(), t0()).unwrap();
        assert_eq!(verify(b"secret-one", &v, t0()), Some(dev()));
        assert_eq!(
            verify(b"secret-one", &v, t0() + Duration::days(89)),
            Some(dev())
        );
        assert_eq!(verify(b"secret-one", &v, t0() + Duration::days(91)), None);
    }

    #[test]
    fn rejects_other_keys_and_tampering() {
        let v = issue(b"secret-one", &dev(), t0()).unwrap();
        assert_eq!(verify(b"secret-two", &v, t0()), None);
        let other = v.replace(USER, "0190f5a2-7c3e-7a10-8000-000000000002");
        assert_eq!(verify(b"secret-one", &other, t0()), None);
        let issued = t0().timestamp().to_string();
        let later = v.replace(&issued, &(t0().timestamp() + 1).to_string());
        assert_eq!(verify(b"secret-one", &later, t0()), None);
        // The device and the generation are inside the MAC.
        for (from, to) in [("0000aa.", "0000ab."), (".3.", ".4.")] {
            let changed = v.replace(from, to);
            assert_ne!(changed, v);
            assert_eq!(verify(b"secret-one", &changed, t0()), None);
        }
        for junk in [
            "",
            "v1",
            "v2.a.b.1.1.x",
            &format!("{v}.extra"),
            "v2...1.1.AAAA",
        ] {
            assert_eq!(verify(b"secret-one", junk, t0()), None, "{junk}");
        }
    }

    #[test]
    fn rejects_future_issue_and_bad_ids() {
        let v = issue(b"k", &dev(), t0() + Duration::hours(1)).unwrap();
        assert_eq!(verify(b"k", &v, t0()), None);
        for bad in [("a.b", USER), (USER, "a.b")] {
            let d = KnownDevice {
                user: bad.0.into(),
                device: bad.1.into(),
                generation: 0,
            };
            assert!(issue(b"k", &d, t0()).is_err());
        }
    }
}
