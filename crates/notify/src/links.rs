//! Where messages lead. Every notice, email and WhatsApp button goes through `/n/{id}` (D20);
//! the notice stores the app path it opens. Unsubscribe links are signed so the API (S3) can
//! act on them without a session.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::ids::{NoticeId, ProjectId, UserId};
use domain::notify::catalogue::{Category, Channel, EventKey};
use domain::notify::wording::{EventFacts, history_entry_path};
use domain::principal::Side;
use hmac::{Hmac, Mac};
use sha2::Sha256;
use uuid::Uuid;

/// Where an administrative alert opens: the notifications part of the Health page.
pub const ADMIN_ALERT_PAGE: &str = "/settings/health/notifications";

/// The landing path of an event when the facts carry no ids to be more precise (the fan-out
/// stores a precise path when it knows one, e.g. [`version_page`]).
pub fn target(event: EventKey, _facts: &EventFacts, _side: Side) -> String {
    use EventKey as E;
    match event {
        E::AssignedToYou | E::DatesChanged => "/my-work".into(),
        E::DoubleBooked => "/schedule".into(),
        E::AdminAlert => ADMIN_ALERT_PAGE.into(),
        E::Test => "/settings/notifications".into(),
        _ => "/".into(),
    }
}

/// A project's page.
pub fn project_page(project: ProjectId) -> String {
    format!("/projects/{project}")
}

/// The plan on a project's page (`#plan`): the client's plan to confirm, the studio's plan.
pub fn plan_section(project: ProjectId) -> String {
    format!("/projects/{project}#plan")
}

/// One date-change request on a project's page (`#change-{request}`).
pub fn date_change_section(project: ProjectId, request: Uuid) -> String {
    format!("/projects/{project}#change-{request}")
}

/// The finals the studio took back, on a project's page (`#finals-withdrawn`).
pub fn finals_withdrawn_section(project: ProjectId) -> String {
    format!("/projects/{project}#finals-withdrawn")
}

/// One item (task or milestone) on My work (`#item-{id}`).
pub fn my_work_item(item: Uuid) -> String {
    format!("/my-work#item-{item}")
}

/// A project's Delivery page (released finals).
pub fn delivery_page(project: ProjectId) -> String {
    format!("/projects/{project}/delivery")
}

/// A version's review page (both sides use the same path; each sees its own view).
pub fn version_page(project: ProjectId, version: Uuid) -> String {
    format!("/projects/{project}/versions/{version}")
}

/// A recorded decision's history entry (cross-plan ruling 2: Plan 6's path).
pub fn history_entry(project: ProjectId, entry: domain::ids::HistoryEntryId) -> String {
    history_entry_path(project, entry)
}

/// `{origin}/n/{id}`: the link in emails and the WhatsApp button's target.
pub fn notice_url(origin: &str, notice: NoticeId) -> String {
    format!("{}/n/{notice}", origin.trim_end_matches('/'))
}

/// The page that lists everything a message about several things names (NOTIFY-8): its name after
/// `/n/` (a WhatsApp button can only add that; the web app's `/n/[id]` knows these) and its path.
/// A day's reminders open the home page, whose Needs you lists all that waits; assigned work
/// opens My work.
pub fn list_page(event: EventKey) -> Option<(&'static str, &'static str)> {
    match event {
        EventKey::Reminder => Some(("home", "/")),
        EventKey::AssignedToYou | EventKey::DatesChanged => Some(("my-work", "/my-work")),
        _ => None,
    }
}

/// The settings page link in every email.
pub fn settings_url(origin: &str) -> String {
    format!("{}/settings/notifications", origin.trim_end_matches('/'))
}

/// The signature of a one-click unsubscribe for (user, category, channel):
/// base64url(HMAC-SHA256(key, "{user}:{category}:{channel}")). S3 verifies it.
pub fn unsubscribe_token(
    key: &[u8; 32],
    user: UserId,
    category: Category,
    channel: Channel,
) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    mac.update(format!("{user}:{}:{}", category.as_str(), channel.as_str()).as_bytes());
    URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes())
}

/// The RFC 8058 one-click unsubscribe URL for an email (`List-Unsubscribe`; S3 answers it).
pub fn unsubscribe_url(
    origin: &str,
    key: &[u8; 32],
    user: UserId,
    category: Category,
    channel: Channel,
) -> String {
    format!(
        "{}/api/notify/unsubscribe?u={user}&c={}&ch={}&t={}",
        origin.trim_end_matches('/'),
        category.as_str(),
        channel.as_str(),
        unsubscribe_token(key, user, category, channel)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links() {
        let n = NoticeId(Uuid::nil());
        assert_eq!(
            notice_url("http://localhost:5173/", n),
            "http://localhost:5173/n/00000000-0000-0000-0000-000000000000"
        );
        let key = [7u8; 32];
        let u = UserId(Uuid::from_u128(5));
        let t = unsubscribe_token(&key, u, Category::Reviews, Channel::Email);
        assert_eq!(
            t,
            unsubscribe_token(&key, u, Category::Reviews, Channel::Email)
        );
        assert_ne!(
            t,
            unsubscribe_token(&key, u, Category::Reviews, Channel::WhatsApp)
        );
        assert_ne!(
            t,
            unsubscribe_token(&[8u8; 32], u, Category::Reviews, Channel::Email)
        );
        assert!(
            unsubscribe_url("https://p.x", &key, u, Category::Reviews, Channel::Email)
                .starts_with("https://p.x/api/notify/unsubscribe?u=")
        );
        assert_eq!(
            target(EventKey::AdminAlert, &EventFacts::Test, Side::Studio),
            "/settings/health/notifications"
        );
    }

    /// Every page address the notifier writes: none may point at the old Admin or Sales
    /// settings addresses (UX redesign A4).
    #[test]
    fn no_link_points_at_a_retired_address() {
        use strum::IntoEnumIterator;
        let mut all: Vec<String> = Vec::new();
        for event in EventKey::iter() {
            all.push(target(event, &EventFacts::Test, Side::Studio));
            all.push(target(event, &EventFacts::Test, Side::Client));
            if let Some((_, path)) = list_page(event) {
                all.push(path.to_string());
            }
        }
        all.push(ADMIN_ALERT_PAGE.to_string());
        all.push(settings_url("https://p.x"));
        let p = ProjectId(Uuid::nil());
        all.push(project_page(p));
        all.push(plan_section(p));
        all.push(date_change_section(p, Uuid::nil()));
        all.push(finals_withdrawn_section(p));
        all.push(my_work_item(Uuid::nil()));
        all.push(delivery_page(p));
        all.push(version_page(p, Uuid::nil()));
        for link in &all {
            assert!(
                !link.starts_with("/admin") && !link.starts_with("/sales/settings"),
                "retired address: {link}"
            );
            assert!(
                !link.contains("://p.x/admin") && !link.contains("://p.x/sales/settings"),
                "retired address: {link}"
            );
        }
        assert_eq!(
            target(EventKey::AdminAlert, &EventFacts::Test, Side::Studio),
            "/settings/health/notifications"
        );
        assert_eq!(ADMIN_ALERT_PAGE, "/settings/health/notifications");
    }

    /// No source of the notifier holds a page literal at the retired addresses.
    #[test]
    fn sources_hold_no_retired_page_literal() {
        for (name, src) in [
            ("facts.rs", include_str!("facts.rs")),
            ("digest.rs", include_str!("digest.rs")),
            ("clashes.rs", include_str!("clashes.rs")),
            (
                "links.rs",
                include_str!("links.rs")
                    .split("#[cfg(test)]")
                    .next()
                    .unwrap(),
            ),
        ] {
            for (n, line) in src.lines().enumerate() {
                assert!(
                    !line.contains("\"/admin") && !line.contains("\"/sales/settings"),
                    "{name}:{}: retired page literal",
                    n + 1
                );
            }
        }
    }
}
