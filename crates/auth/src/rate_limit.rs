//! Code-send limits and client IP resolution.
//!
//! The limits are enforced atomically by `app.auth_otp_reserve_send` (via
//! `db::otp::reserve_send`) at the injected clock's `now`. Over the limit the request still
//! gets the normal `202` and nothing is sent.

use std::net::{IpAddr, Ipv6Addr};

use chrono::Duration;

/// Code requests per identifier from one browser per [`browser_window`] (SEC-2 ruling: counted
/// per identifier and browser, so someone else's requests cannot use up the person's own).
pub const PER_BROWSER_MAX: i32 = 3;
/// Code requests per identifier across every browser per [`global_window`]: the looser ceiling
/// that still bounds how many codes one person can be sent. Reaching it alerts the Admins; a
/// known device (a browser the person signed in with before) is not limited by either.
pub const PER_IDENTIFIER_MAX: i32 = 10;
/// Code requests per client IP per [`ip_window`]. Deliberately generous: a client office or a
/// mobile carrier puts many reviewers behind one address, and a review-day morning must not lock
/// them out. The per-identifier limits are the real guard against abuse of one account.
pub const PER_IP_MAX: i32 = 60;

pub fn browser_window() -> Duration {
    Duration::minutes(15)
}

pub fn global_window() -> Duration {
    Duration::hours(1)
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

/// The address the per-IP limit counts under: an IPv4 address as is (an IPv4-mapped IPv6
/// address as its IPv4 address), an IPv6 address as its /64 network. One IPv6 subscriber
/// usually holds a whole /64, so counting single addresses would let one client rotate through
/// billions of them.
pub fn limit_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(v4) => IpAddr::V4(v4),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let s = v6.segments();
                IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
        },
    }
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
    fn ipv6_counts_per_64_and_ipv4_as_is() {
        let a: IpAddr = "2001:db8:1:2:aaaa::1".parse().unwrap();
        let b: IpAddr = "2001:db8:1:2:ffff:ffff:ffff:ffff".parse().unwrap();
        let other: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(limit_key(a), "2001:db8:1:2::".parse::<IpAddr>().unwrap());
        assert_eq!(limit_key(a), limit_key(b));
        assert_ne!(limit_key(a), limit_key(other));
        let v4: IpAddr = "203.0.113.9".parse().unwrap();
        assert_eq!(limit_key(v4), v4);
        let mapped: IpAddr = "::ffff:203.0.113.9".parse().unwrap();
        assert_eq!(limit_key(mapped), v4);
    }

    #[test]
    fn garbage_header_falls_back_to_peer() {
        let peer: IpAddr = "10.0.0.2".parse().unwrap();
        assert_eq!(client_ip(Some("nonsense"), Some(peer), true), Some(peer));
        assert_eq!(client_ip(None, None, true), None);
    }
}
