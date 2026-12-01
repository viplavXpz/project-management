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

/// A challenge id for a request that stores no challenge (over the send limits): drawn from the
/// same Postgres generator as real ids (`uuidv7()`), so it looks the same, and matches nothing.
pub async fn unstored_challenge_id<'e>(ex: impl PgExecutor<'e>) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar("select uuidv7()").fetch_one(ex).await
}

/// What a successfully verified challenge was for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedChallenge {
    pub studio_id: StudioId,
    pub identifier: String,
    pub channel: Channel,
}

/// `(outcome, studio_id, identifier, channel)` of `app.auth_verify_otp` with a cap.
type VerifyRow = (String, Option<Uuid>, Option<String>, Option<String>);

/// What one verification attempt came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyOutcome {
    /// The code and browser binding matched; the challenge is consumed.
    Verified(VerifiedChallenge),
    /// Unknown, consumed or expired challenge, or a wrong code (counted).
    Failed,
    /// The identifier already reached the daily ceiling of wrong codes; nothing was counted.
    TooManyAttempts,
}

/// The daily ceiling of [`verify`]: at most `max` wrong codes per identifier within `window`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureCap {
    pub max: i64,
    pub window: Duration,
}

/// One verification attempt at `now`. `Verified` (and the challenge consumed) only when the code
/// hash and the browser binding both match an unexpired, unconsumed challenge. Every attempt on
/// a live challenge counts; the `max_attempts`-th failure burns it. Once the challenge's
/// identifier has `cap.max` wrong codes within `cap.window` (across codes, decoys included),
/// every attempt is `TooManyAttempts` and changes nothing.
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
    cap: FailureCap,
) -> Result<VerifyOutcome, sqlx::Error> {
    let row: Option<VerifyRow> = sqlx::query_as(
        "select outcome, studio_id, identifier, channel          from app.auth_verify_otp($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(challenge_id)
    .bind(code_hash)
    .bind(browser_binding)
    .bind(now)
    .bind(max_attempts)
    .bind(i32::try_from(cap.max).unwrap_or(i32::MAX))
    .bind(cap.window)
    .fetch_optional(ex)
    .await?;
    Ok(match row {
        Some((outcome, _, _, _)) if outcome == "capped" => VerifyOutcome::TooManyAttempts,
        Some((_, Some(studio), Some(identifier), Some(channel))) => Channel::parse(&channel)
            .map(|channel| {
                VerifyOutcome::Verified(VerifiedChallenge {
                    studio_id: StudioId(studio),
                    identifier,
                    channel,
                })
            })
            .unwrap_or(VerifyOutcome::Failed),
        _ => VerifyOutcome::Failed,
    })
}
