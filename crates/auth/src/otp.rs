//! One-time sign-in codes.
//!
//! - A code is 6 decimal digits drawn uniformly from the OS CSPRNG (rejection sampling).
//! - It is stored only as `HMAC-SHA256(OTP_HMAC_SECRET, "xp-otp-v1" || binding || code)`, where
//!   `binding` is the SHA-256 of the requesting browser's `xp_otp_bind` cookie. Including the
//!   binding makes the stored hash unique per challenge and useless without that browser.
//! - The comparison of hashes happens inside `app.auth_verify_otp` (Postgres `bytea` equality).
//!   That comparison is over keyed MAC outputs: an attacker cannot choose MAC bytes without the
//!   server secret, so its timing reveals nothing usable. No hash is compared in Rust.

use chrono::Duration;
use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::{RandomError, decode_32, encode_32, random_bytes, sha256};

/// Digits in a code.
pub const CODE_LEN: usize = 6;
/// Verification attempts per challenge; the last failed one burns the challenge.
pub const MAX_VERIFY_ATTEMPTS: i32 = 5;
/// Lifetime of the `xp_otp_bind` cookie, in seconds (15 minutes).
pub const BIND_COOKIE_MAX_AGE_SECS: i64 = 15 * 60;
/// Name of the browser-binding cookie.
pub const BIND_COOKIE: &str = "xp_otp_bind";

/// How long a code is valid (10 minutes).
pub fn code_ttl() -> Duration {
    Duration::minutes(10)
}

/// A freshly generated code. `Debug` is redacted and there is no `Display`: the only way to
/// read it is [`OtpCode::expose`], used when composing the message to the user.
#[derive(Clone, PartialEq, Eq)]
pub struct OtpCode(String);

impl std::fmt::Debug for OtpCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("OtpCode(<redacted>)")
    }
}

impl OtpCode {
    /// The digits, for the outgoing message only. Never log them.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

/// A uniformly random 6-digit code from the OS CSPRNG.
pub fn generate_code() -> Result<OtpCode, RandomError> {
    // 4_294_000_000 is the largest multiple of 10^6 not above u32::MAX: values at or above it
    // are rejected so every code is equally likely.
    const LIMIT: u32 = 4_294_000_000;
    loop {
        let n = u32::from_le_bytes(random_bytes::<4>()?);
        if n < LIMIT {
            return Ok(OtpCode(format!("{:06}", n % 1_000_000)));
        }
    }
}

/// Whether `s` has the shape of a code (exactly 6 ASCII digits).
pub fn is_well_formed(s: &str) -> bool {
    s.len() == CODE_LEN && s.bytes().all(|b| b.is_ascii_digit())
}

/// The random value of the `xp_otp_bind` cookie (32 bytes). `Debug` is redacted.
#[derive(Clone, PartialEq, Eq)]
pub struct BindToken([u8; 32]);

impl std::fmt::Debug for BindToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("BindToken(<redacted>)")
    }
}

impl BindToken {
    pub fn generate() -> Result<BindToken, RandomError> {
        Ok(BindToken(random_bytes()?))
    }

    /// Parse a cookie value (base64url, no padding, exactly 32 bytes).
    pub fn decode(cookie_value: &str) -> Option<BindToken> {
        decode_32(cookie_value).map(BindToken)
    }

    /// The cookie value.
    pub fn encode(&self) -> String {
        encode_32(&self.0)
    }

    /// What the database stores and compares (`otp_challenges.browser_binding`).
    pub fn binding_hash(&self) -> [u8; 32] {
        sha256(&self.0)
    }
}

/// The server secret is unusable as an HMAC key.
#[derive(Debug, thiserror::Error)]
#[error("invalid OTP HMAC key")]
pub struct KeyError;

/// `HMAC-SHA256(secret, "xp-otp-v1" || binding_hash || code)`.
pub fn code_hash(secret: &[u8], binding_hash: &[u8; 32], code: &str) -> Result<[u8; 32], KeyError> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).map_err(|_| KeyError)?;
    mac.update(b"xp-otp-v1");
    mac.update(binding_hash);
    mac.update(code.as_bytes());
    Ok(mac.finalize().into_bytes().into())
}

/// A random 32-byte value stored as the `code_hash` of a decoy challenge. It is not the output
/// of any code, so no submitted code can ever match it.
pub fn decoy_code_hash() -> Result<[u8; 32], RandomError> {
    random_bytes::<32>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_six_digits_and_vary() {
        let codes: std::collections::BTreeSet<String> = (0..200)
            .map(|_| generate_code().unwrap().expose().to_string())
            .collect();
        assert!(codes.iter().all(|c| is_well_formed(c)));
        assert!(codes.len() > 190, "codes repeat too often: {}", codes.len());
    }

    #[test]
    fn code_debug_is_redacted() {
        let c = generate_code().unwrap();
        assert!(!format!("{c:?}").contains(c.expose()));
        let b = BindToken::generate().unwrap();
        assert!(!format!("{b:?}").contains(&b.encode()));
    }

    #[test]
    fn well_formed_rejects_other_shapes() {
        for s in ["12345", "1234567", "12a456", " 123456", "١٢٣٤٥٦"] {
            assert!(!is_well_formed(s), "{s}");
        }
        assert!(is_well_formed("012345"));
    }

    #[test]
    fn code_hash_is_keyed_and_bound() {
        let b1 = BindToken::generate().unwrap().binding_hash();
        let b2 = BindToken::generate().unwrap().binding_hash();
        let h = code_hash(b"secret-one", &b1, "123456").unwrap();
        assert_eq!(h, code_hash(b"secret-one", &b1, "123456").unwrap());
        assert_ne!(h, code_hash(b"secret-two", &b1, "123456").unwrap());
        assert_ne!(h, code_hash(b"secret-one", &b2, "123456").unwrap());
        assert_ne!(h, code_hash(b"secret-one", &b1, "123457").unwrap());
    }

    #[test]
    fn bind_token_round_trips() {
        let b = BindToken::generate().unwrap();
        assert_eq!(BindToken::decode(&b.encode()), Some(b.clone()));
        assert_eq!(BindToken::decode("short"), None);
        assert_ne!(b.binding_hash().to_vec(), b.encode().into_bytes());
    }
}
