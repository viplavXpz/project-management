//! One-click unsubscribe (RFC 8058; S1-R8). S1 signs the link it puts in every notification
//! email: `token = base64url(HMAC-SHA256(key, "{user}:{category}:{channel}"))`. The check
//! recomputes it, so a token only ever stops what it was made for.
//!
//! Tokens carry no expiry (the plan's 60-day expiry would break links in old emails, and
//! stopping a category is harmless to replay). The mute is applied by `app.notify_unsubscribe`
//! (0029: it says why it refused, [`Unsubscribed`]).

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::ids::UserId;
use domain::notify::catalogue::{Category, Channel};
use hmac::{Hmac, Mac};
use sha2::Sha256;
use sqlx::PgConnection;

pub use crate::links::unsubscribe_token as token;

/// Whether `token` is the signature of (user, category, channel) under `key`
/// (constant-time), and the pair is one a person can mute by email: never an admin alert.
pub fn check(
    key: &[u8; 32],
    user: UserId,
    category: Category,
    channel: Channel,
    token: &str,
) -> bool {
    if category == Category::AdminAlerts || !category.channels().contains(&channel) {
        return false;
    }
    let Ok(given) = URL_SAFE_NO_PAD.decode(token.trim()) else {
        return false;
    };
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("any key length");
    mac.update(format!("{user}:{}:{}", category.as_str(), channel.as_str()).as_bytes());
    mac.verify_slice(&given).is_ok()
}

/// What a one-click unsubscribe did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unsubscribed {
    /// Muted (or it already was).
    Done,
    /// An unknown or inactive person, or a category that cannot be stopped (alerts).
    NotFound,
    /// "Recorded for you" whose other channel cannot reach the person now (it is off, or
    /// there is no working address or number): the settings page's rule (P-7).
    LastChannel,
}

/// Mute `category` on `channel` for `user` (`app.notify_unsubscribe`, `xp_app`).
pub async fn apply(
    conn: &mut PgConnection,
    user: UserId,
    category: Category,
    channel: Channel,
) -> Result<Unsubscribed, sqlx::Error> {
    let answer: String = sqlx::query_scalar("select app.notify_unsubscribe($1, $2, $3)")
        .bind(user.as_uuid())
        .bind(category.as_str())
        .bind(channel.as_str())
        .fetch_one(conn)
        .await?;
    Ok(match answer.as_str() {
        "ok" => Unsubscribed::Done,
        "last_channel" => Unsubscribed::LastChannel,
        _ => Unsubscribed::NotFound,
    })
}
