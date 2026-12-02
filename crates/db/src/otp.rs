//! One-time-code challenges and the send log (SECURITY DEFINER functions; `xp_app` has no
//! table access). Hashing is the caller's (`auth::otp`); only hashes reach the database.

use chrono::{DateTime, Duration, Utc};
use domain::ids::{StudioId, UserId};
use sqlx::PgExecutor;
use uuid::Uuid;

/// Send limits checked atomically by [`reserve_send`] (SEC-2 ruling): per identifier and
/// browser, under a looser ceiling per identifier across browsers, and per client IP. A known
/// device (a browser the person signed in with before) skips both identifier limits and has the
/// ceiling to itself (`global_max` per device); the IP limit applies to everyone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendLimits {
    pub browser_window: Duration,
    pub browser_max: i32,
    pub global_window: Duration,
    pub global_max: i32,
    pub ip_window: Duration,
    pub ip_max: i32,
}

/// What a verified known-device cookie names (XSEC-5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownDevice {
    pub user: UserId,
    /// Random per sign-in: throttles of the device count against it.
    pub device: Uuid,
    /// The person's `known_device_gen` when the cookie was made; an older one is unknown.
    pub generation: i32,
}

/// The generation a new known-device cookie of `user` carries.
pub async fn known_device_generation<'e>(
    ex: impl PgExecutor<'e>,
    user: UserId,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("select coalesce(app.auth_known_device_gen($1), 0)")
        .bind(user.as_uuid())
        .fetch_one(ex)
        .await
}

/// What [`reserve_send`] decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendReservation {
    /// Within the limits: a send is recorded and the caller may send.
    pub allowed: bool,
    /// The per-identifier ceiling refused a person's email or phone for the first time this IST
    /// day: the caller raises the Admin alert.
    pub alert: Option<UserId>,
}

/// Check the send limits at `now` and, when within them, record a send from the browser
/// `binding` (the hash of its bind cookie). `known` is what a verified known-device cookie
/// names; when `identifier` is theirs only the device's own ceiling applies. `ip` is a
/// textual IP address; `None` skips the per-IP limit.
#[allow(clippy::too_many_arguments)]
pub async fn reserve_send<'e>(
    ex: impl PgExecutor<'e>,
    studio: StudioId,
    identifier: &str,
    ip: Option<&str>,
    binding: &[u8],
    known: Option<KnownDevice>,
    now: DateTime<Utc>,
    limits: SendLimits,
) -> Result<SendReservation, sqlx::Error> {
    let (allowed, alert): (bool, Option<Uuid>) = sqlx::query_as(
        "select allowed, alert_user from app.auth_otp_reserve_send(         $1, $2, $3::inet, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
    )
    .bind(studio.as_uuid())
    .bind(identifier)
    .bind(ip)
    .bind(now)
    .bind(binding)
    .bind(known.map(|k| k.user.as_uuid()))
    .bind(known.map(|k| k.device))
    .bind(known.map(|k| k.generation))
    .bind(limits.browser_window)
    .bind(limits.browser_max)
    .bind(limits.global_window)
    .bind(limits.global_max)
    .bind(limits.ip_window)
    .bind(limits.ip_max)
    .fetch_one(ex)
    .await?;
    Ok(SendReservation {
        allowed,
        alert: alert.map(UserId),
    })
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

/// `(outcome, studio_id, identifier, channel, alert_user, retry_after)` of
/// `app.auth_verify_otp` with the throttles.
type VerifyRow = (
    String,
    Option<Uuid>,
    Option<String>,
    Option<String>,
    Option<Uuid>,
    Option<i32>,
);

/// What one verification attempt came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyOutcome {
    /// The code and browser binding matched; the challenge is consumed.
    Verified(VerifiedChallenge),
    /// Unknown, consumed or expired challenge, or a wrong code (counted).
    Failed,
    /// A wrong code (counted) that brought the identifier, across every browser, to
    /// [`FailureCap::stop_after`] for the first time this IST day: browsers the person never
    /// signed in with are now refused for the day. The identifier is `user`'s email or phone; the
    /// caller raises the Admin alert. `failures` counts every browser's.
    FailedAlert { user: UserId, failures: i64 },
    /// Refused without counting: this browser has [`FailureCap::max`] wrong codes for the
    /// identifier within the window, or (a browser that is not a known device) the identifier
    /// has [`FailureCap::stop_after`] across browsers.
    TooManyAttempts,
    /// Refused without counting: past [`FailureCap::slow_after`] wrong codes across browsers, a
    /// browser that is not a known device must wait this many seconds after the last failure.
    Wait { retry_after_secs: i64 },
}

/// The sign-in throttles of [`verify`] (SEC-1 ruling), all over the rolling `window`:
/// - `max` wrong codes per identifier from one browser refuse that browser (gate S-1/C-5);
/// - from `slow_after` wrong codes per identifier across browsers, a browser that is not a known
///   device waits after each failure (15 s doubling, at most 15 minutes);
/// - from `stop_after` such browsers are refused, and the Admins are alerted once per day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureCap {
    pub max: i64,
    pub window: Duration,
    pub slow_after: i64,
    pub stop_after: i64,
}

fn as_i32(n: i64) -> i32 {
    i32::try_from(n).unwrap_or(i32::MAX)
}

/// One verification attempt at `now`. `Verified` (and the challenge consumed) only when the code
/// hash and the browser binding both match an unexpired, unconsumed challenge and no throttle of
/// `cap` refuses. Every counted attempt on a live challenge counts; the `max_attempts`-th
/// failure burns it. `known` is what a verified known-device cookie names: when the
/// challenge's identifier is theirs, the cross-browser throttles do not apply and `cap.max` also
/// counts per device.
///
/// Run it on the pool (autocommit), never inside a transaction that may roll back, or the
/// attempt count is lost.
#[allow(clippy::too_many_arguments)]
pub async fn verify<'e>(
    ex: impl PgExecutor<'e>,
    challenge_id: Uuid,
    code_hash: &[u8],
    browser_binding: &[u8],
    known: Option<KnownDevice>,
    now: DateTime<Utc>,
    max_attempts: i32,
    cap: FailureCap,
) -> Result<VerifyOutcome, sqlx::Error> {
    let row: Option<VerifyRow> = sqlx::query_as(
        "select outcome, studio_id, identifier, channel, alert_user, retry_after          from app.auth_verify_otp($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(challenge_id)
    .bind(code_hash)
    .bind(browser_binding)
    .bind(now)
    .bind(max_attempts)
    .bind(as_i32(cap.max))
    .bind(cap.window)
    .bind(known.map(|k| k.user.as_uuid()))
    .bind(as_i32(cap.slow_after))
    .bind(as_i32(cap.stop_after))
    .bind(known.map(|k| k.device))
    .bind(known.map(|k| k.generation))
    .fetch_optional(ex)
    .await?;
    Ok(match row {
        Some((outcome, ..)) if outcome == "capped" => VerifyOutcome::TooManyAttempts,
        Some((outcome, _, _, _, _, retry)) if outcome == "wait" => VerifyOutcome::Wait {
            retry_after_secs: i64::from(retry.unwrap_or(1).max(1)),
        },
        Some((outcome, _, _, _, Some(user), _)) if outcome == "failed" => {
            VerifyOutcome::FailedAlert {
                user: UserId(user),
                failures: cap.stop_after,
            }
        }
        Some((outcome, _, _, _, None, _)) if outcome == "failed" => VerifyOutcome::Failed,
        Some((outcome, Some(studio), Some(identifier), Some(channel), _, _)) if outcome == "ok" => {
            Channel::parse(&channel)
                .map(|channel| {
                    VerifyOutcome::Verified(VerifiedChallenge {
                        studio_id: StudioId(studio),
                        identifier,
                        channel,
                    })
                })
                .unwrap_or(VerifyOutcome::Failed)
        }
        _ => VerifyOutcome::Failed,
    })
}
