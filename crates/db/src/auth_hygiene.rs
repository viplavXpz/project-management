//! Sign-in hygiene (Plan 8 H6, the README launch blockers): the purge of old sign-in rows and
//! the daily ceiling on wrong codes.
//!
//! Both run through owner-owned definer functions (`app.auth_purge`, executable by the worker
//! role only; `app.otp_failures_today`, used inside the capped `app.auth_verify_otp`).

use chrono::{DateTime, Duration, Utc};
use domain::ids::StudioId;
use sqlx::{PgConnection, PgPool};

/// Wrong codes allowed per identifier and browser per [`failure_window`], across codes. The next
/// attempt from that browser is refused (`422 too_many_attempts`), even with a fresh, right
/// code; another browser is not (gate S-1/C-5). The same number across every browser raises
/// one Admin alert per person and IST day (`app.ops_sign_in_alerts`).
pub const FAILED_GUESSES_PER_DAY: i64 = 20;

/// The rolling window of [`FAILED_GUESSES_PER_DAY`].
pub fn failure_window() -> Duration {
    Duration::hours(24)
}

/// How many rows each purge deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PurgeCounts {
    pub challenges: u64,
    pub send_log: u64,
    pub sessions: u64,
    pub invite_log: u64,
}

impl PurgeCounts {
    pub fn total(&self) -> u64 {
        self.challenges + self.send_log + self.sessions + self.invite_log
    }
}

/// Delete, at `now`: code challenges expired more than 24 h ago, send-log rows older than 48 h,
/// sessions expired more than 30 days ago and invitation-throttle rows older than 7 days.
/// `pool` acts as the worker role (`xp_worker`).
pub async fn purge(pool: &PgPool, now: DateTime<Utc>) -> Result<PurgeCounts, sqlx::Error> {
    let (challenges, send_log, sessions, invite_log): (i64, i64, i64, i64) =
        sqlx::query_as("select challenges, send_log, sessions, invite_log from app.auth_purge($1)")
            .bind(now)
            .fetch_one(pool)
            .await?;
    let n = |v: i64| u64::try_from(v).unwrap_or(0);
    Ok(PurgeCounts {
        challenges: n(challenges),
        send_log: n(send_log),
        sessions: n(sessions),
        invite_log: n(invite_log),
    })
}

/// Wrong codes for `identifier` within [`failure_window`] before `now`, decoy challenges
/// included: from the browser `binding` (the hash of its bind cookie), or from every browser
/// when `None`. The function is not granted to the runtime roles: call it as the owner
/// (operations, tests); the API's verification applies the ceiling itself.
pub async fn failures_today(
    conn: &mut PgConnection,
    studio: StudioId,
    identifier: &str,
    now: DateTime<Utc>,
    binding: Option<&[u8]>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("select app.otp_failures_today($1, $2, $3, $4, $5)")
        .bind(studio.as_uuid())
        .bind(identifier)
        .bind(now)
        .bind(failure_window())
        .bind(binding)
        .fetch_one(conn)
        .await
}

/// Clear `user`'s sign-in lock (gate P-2): forget the wrong codes on their email and phone, in
/// every browser. Returns how many code challenges had failures. Runs in the acting Admin's
/// context (`db::tx::with_user`); the database refuses anyone without `users.manage` and a
/// person outside the studio (`insufficient_privilege`). The caller audits it.
pub async fn clear_sign_in_lock(
    conn: &mut PgConnection,
    user: domain::ids::UserId,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("select app.auth_clear_sign_in_lock($1)")
        .bind(user.as_uuid())
        .fetch_one(conn)
        .await
}
