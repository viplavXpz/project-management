//! Code-send limits and client IP resolution.
//!
//! The limits are enforced atomically by `app.auth_otp_reserve_send` (via
//! `db::otp::reserve_send`) at the injected clock's `now`. Over the limit the request still
//! gets the normal `202` and nothing is sent.

use std::net::IpAddr;

use chrono::Duration;

/// Code requests per identifier per [`identifier_window`].
pub const PER_IDENTIFIER_MAX: i32 = 3;
/// Code requests per client IP per [`ip_window`]. Deliberately generous: a client office or a
/// mobile carrier puts many reviewers behind one address, and a review-day morning must not lock
/// them out. The per-identifier limit is the real guard against abuse of one account.
pub const PER_IP_MAX: i32 = 60;

pub fn identifier_window() -> Duration {
    Duration::minutes(15)
}

pub fn ip_window() -> Duration {
    Duration::hours(1)
}

/// The client's IP address.
///
/// With `trust_proxy` (the API runs behind Caddy, which appends the address it saw to
/// `X-Forwarded-For`), the **rightmost** `X-Forwarded-For` entry is used: entries to its left
/// are supplied by the client and cannot be trusted. Without `trust_proxy` the header is ignored
/// and the TCP peer address is used.
pub fn client_ip(
    forwarded_for: Option<&str>,
    peer: Option<IpAddr>,
    trust_proxy: bool,
) -> Option<IpAddr> {
    if trust_proxy {
        let from_header = forwarded_for
            .and_then(|h| h.rsplit(',').next())
            .and_then(|last| last.trim().parse::<IpAddr>().ok());
        if from_header.is_some() {
            return from_header;
        }
    }
    peer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rightmost_forwarded_entry_when_trusted() {
        let peer: IpAddr = "10.0.0.2".parse().unwrap();
        let got = client_ip(Some("1.1.1.1, 203.0.113.9"), Some(peer), true);
        assert_eq!(got, Some("203.0.113.9".parse().unwrap()));
    }

    #[test]
    fn header_ignored_when_not_trusted() {
        let peer: IpAddr = "10.0.0.2".parse().unwrap();
        assert_eq!(client_ip(Some("1.1.1.1"), Some(peer), false), Some(peer));
    }

    #[test]
    fn garbage_header_falls_back_to_peer() {
        let peer: IpAddr = "10.0.0.2".parse().unwrap();
        assert_eq!(client_ip(Some("nonsense"), Some(peer), true), Some(peer));
        assert_eq!(client_ip(None, None, true), None);
    }
}
