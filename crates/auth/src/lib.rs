//! Authentication primitives: Google Workspace sign-in ([`google`]), one-time codes ([`otp`]), the known-device cookie ([`known_device`]), session tokens ([`session`]) and send
//! limits / client IP resolution ([`rate_limit`]).
//!
//! Nothing in this crate logs. Secret-bearing types ([`otp::OtpCode`], [`otp::BindToken`],
//! [`session::SessionToken`]) have redacting `Debug` impls and no `Display`, so they cannot leak
//! into a tracing field by accident.

pub mod google;
pub mod known_device;
pub mod otp;
pub mod rate_limit;
pub mod session;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// The operating system's CSPRNG failed.
#[derive(Debug, thiserror::Error)]
#[error("secure random number generator unavailable")]
pub struct RandomError;

/// `N` bytes from the operating system CSPRNG.
pub(crate) fn random_bytes<const N: usize>() -> Result<[u8; N], RandomError> {
    let mut buf = [0u8; N];
    getrandom::fill(&mut buf).map_err(|_| RandomError)?;
    Ok(buf)
}

pub(crate) fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub(crate) fn encode_32(bytes: &[u8; 32]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Decode a base64url (no padding) string of exactly 32 bytes.
pub(crate) fn decode_32(s: &str) -> Option<[u8; 32]> {
    // 32 bytes encode to 43 characters; reject anything else before decoding.
    if s.len() != 43 {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(s).ok()?;
    bytes.try_into().ok()
}
