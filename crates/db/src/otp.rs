//! One-time-code challenges and the send log (SECURITY DEFINER functions; `xp_app` has no
//! table access). Hashing is the caller's (`auth::otp`); only hashes reach the database.

use chrono::{DateTime, Duration, Utc};
use domain::ids::StudioId;
use sqlx::PgExecutor;
use uuid::Uuid;

/// Send limits checked atomically by [`reserve_send`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendLimits {
    pub identifier_window: Duration,
    pub identifier_max: i32,
    pub ip_window: Duration,
    pub ip_max: i32,
}

/// Check the send limits at `now` and, when within them, record a send. Returns whether the
/// caller may send. `ip` is a textual IP address; `None` skips the per-IP limit.
pub async fn reserve_send<'e>(
    ex: impl PgExecutor<'e>,
    studio: StudioId,
    identifier: &str,
    ip: Option<&str>,
    now: DateTime<Utc>,
    limits: SendLimits,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.auth_otp_reserve_send($1, $2, $3::inet, $4, $5, $6, $7, $8)")
        .bind(studio.as_uuid())
        .bind(identifier)
        .bind(ip)
        .bind(now)
        .bind(limits.identifier_window)
        .bind(limits.identifier_max)
        .bind(limits.ip_window)
        .bind(limits.ip_max)
        .fetch_one(ex)
        .await
}

/// OTP delivery channel (`otp_challenges.channel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Email,
    WhatsApp,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Email => "email",
            Channel::WhatsApp => "whatsapp",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "email" => Some(Channel::Email),
            "whatsapp" => Some(Channel::WhatsApp),
            _ => None,
        }
    }
}

/// Store a challenge; returns its id.
pub async fn create_challenge<'e>(
    ex: impl PgExecutor<'e>,
    studio: StudioId,
    identifier: &str,
    channel: Channel,
    code_hash: &[u8],
    browser_binding: &[u8],
    expires_at: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar("select app.auth_create_otp_challenge($1, $2, $3, $4, $5, $6)")
        .bind(studio.as_uuid())
        .bind(identifier)
        .bind(channel.as_str())
        .bind(code_hash)
        .bind(browser_binding)
        .bind(expires_at)
        .fetch_one(ex)
        .await
}

/// What a successfully verified challenge was for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedChallenge {
    pub studio_id: StudioId,
    pub identifier: String,
    pub channel: Channel,
}

/// One verification attempt at `now`. `Some` (and the challenge consumed) only when the code
/// hash and the browser binding both match an unexpired, unconsumed challenge. Every attempt on
/// a live challenge counts; the `max_attempts`-th failure burns it.
///
/// Run it on the pool (autocommit), never inside a transaction that may roll back, or the
/// attempt count is lost.
pub async fn verify<'e>(
    ex: impl PgExecutor<'e>,
    challenge_id: Uuid,
    code_hash: &[u8],
    browser_binding: &[u8],
    now: DateTime<Utc>,
    max_attempts: i32,
) -> Result<Option<VerifiedChallenge>, sqlx::Error> {
    let row: Option<(Uuid, String, String)> = sqlx::query_as(
        "select studio_id, identifier, channel from app.auth_verify_otp($1, $2, $3, $4, $5)",
    )
    .bind(challenge_id)
    .bind(code_hash)
    .bind(browser_binding)
    .bind(now)
    .bind(max_attempts)
    .fetch_optional(ex)
    .await?;
    Ok(row.and_then(|(studio, identifier, channel)| {
        Some(VerifiedChallenge {
            studio_id: StudioId(studio),
            identifier,
            channel: Channel::parse(&channel)?,
        })
    }))
}
