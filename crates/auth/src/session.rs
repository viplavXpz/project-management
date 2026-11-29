//! Opaque server-side session tokens.
//!
//! The cookie carries 32 random bytes (base64url, no padding); the database stores only their
//! SHA-256, so a database leak yields no usable cookie. Revocation is deleting the row.

use chrono::Duration;

use crate::{RandomError, decode_32, encode_32, random_bytes, sha256};

/// Session cookie `Max-Age` in seconds (30 days).
pub const SESSION_MAX_AGE_SECS: i64 = 30 * 24 * 60 * 60;

/// Session lifetime (30 days from sign-in).
pub fn session_ttl() -> Duration {
    Duration::seconds(SESSION_MAX_AGE_SECS)
}

/// A preview-as session lives one hour from the moment it starts and is never extended
/// (spec §3: read-only, audited, short-lived).
pub fn preview_ttl() -> Duration {
    Duration::hours(1)
}

/// `last_seen_at` is bumped at most this often.
pub fn touch_interval() -> Duration {
    Duration::minutes(5)
}

/// A session token. `Debug` is redacted and there is no `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionToken([u8; 32]);

impl std::fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SessionToken(<redacted>)")
    }
}

impl SessionToken {
    pub fn generate() -> Result<SessionToken, RandomError> {
        Ok(SessionToken(random_bytes()?))
    }

    /// Parse a cookie value; `None` unless it is base64url of exactly 32 bytes.
    pub fn decode(cookie_value: &str) -> Option<SessionToken> {
        decode_32(cookie_value).map(SessionToken)
    }

    /// The cookie value.
    pub fn encode(&self) -> String {
        encode_32(&self.0)
    }

    /// What the database stores (`sessions.token_hash`).
    pub fn hash(&self) -> [u8; 32] {
        sha256(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_round_trips_and_hash_differs() {
        let t = SessionToken::generate().unwrap();
        let s = t.encode();
        assert_eq!(s.len(), 43);
        assert_eq!(SessionToken::decode(&s), Some(t.clone()));
        assert_ne!(t.hash(), t.0);
        assert!(!format!("{t:?}").contains(&s));
    }

    #[test]
    fn decode_rejects_wrong_lengths_and_alphabet() {
        assert_eq!(SessionToken::decode(""), None);
        assert_eq!(SessionToken::decode("garbage"), None);
        assert_eq!(SessionToken::decode(&"A".repeat(44)), None);
        assert_eq!(SessionToken::decode(&format!("{}+", "A".repeat(42))), None);
    }
}
