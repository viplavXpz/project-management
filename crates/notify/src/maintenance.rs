//! Retention (D27): live hints 24 h; outbox rows and provider webhook events 30 days; sends
//! and notices 90 days. A send's composed payload is already cleared when it ends; this also
//! clears any left behind.

use chrono::{DateTime, Duration, Utc};
use domain::ids::StudioId;
use serde::Serialize;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::alerts::{AdminAlert, AlertKind, raise_in};

pub const LIVE_HOURS: i64 = 24;
pub const OUTBOX_DAYS: i64 = 30;
pub const PROVIDER_EVENT_DAYS: i64 = 30;
pub const SEND_DAYS: i64 = 90;
pub const NOTICE_DAYS: i64 = 90;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct MaintenanceReport {
    pub live_pruned: i64,
    pub outbox_deleted: u64,
    pub sends_deleted: u64,
    pub notices_deleted: u64,
    pub provider_events_deleted: u64,
    pub payloads_cleared: u64,
}

pub async fn tick(db: &PgPool, now: DateTime<Utc>) -> Result<MaintenanceReport, sqlx::Error> {
    let live_pruned: i32 = sqlx::query_scalar("select app.live_prune($1)")
        .bind(now - Duration::hours(LIVE_HOURS))
        .fetch_one(db)
        .await?;
    let sends_deleted = sqlx::query(
        "delete from app.notify_sends where created_at < $1 \
           and status in ('sent', 'delivered', 'failed', 'cancelled', 'skipped')",
    )
    .bind(now - Duration::days(SEND_DAYS))
    .execute(db)
    .await?
    .rows_affected();
    let notices_deleted = sqlx::query("delete from app.notifications where created_at < $1")
        .bind(now - Duration::days(NOTICE_DAYS))
        .execute(db)
        .await?
        .rows_affected();
    let outbox_deleted = sqlx::query(
        "delete from app.notify_outbox where status = 'done' and coalesce(done_at, created_at) < $1",
    )
    .bind(now - Duration::days(OUTBOX_DAYS))
    .execute(db)
    .await?
    .rows_affected();
    let provider_events_deleted =
        sqlx::query("delete from app.notify_provider_events where created_at < $1")
            .bind(now - Duration::days(PROVIDER_EVENT_DAYS))
            .execute(db)
            .await?
            .rows_affected();
    let payloads_cleared = sqlx::query(
        "update app.notify_sends set payload = null \
         where payload is not null and status in ('sent', 'delivered', 'failed', 'cancelled', 'skipped')",
    )
    .execute(db)
    .await?
    .rows_affected();
    Ok(MaintenanceReport {
        live_pruned: i64::from(live_pruned),
        outbox_deleted,
        sends_deleted,
        notices_deleted,
        provider_events_deleted,
        payloads_cleared,
    })
}

// ---- The email rate guard (D15, S3) ----------------------------------------------------

/// Notification email is paused when, over the last 30 days (and at least this many sends),
/// the bounce rate reaches 5% or the complaint rate 0.25%: half of SES's own 10% and 0.5%.
pub const GUARD_MIN_SENDS: i64 = 200;
/// 5%, as a ratio.
pub const BOUNCE_LIMIT: f64 = 0.05;
/// 0.25%, as a ratio.
pub const COMPLAINT_LIMIT: f64 = 0.0025;
pub const GUARD_DAYS: i64 = 30;

type Instant = DateTime<Utc>;

/// Notification email over a window.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct EmailHealth {
    pub sends: i64,
    pub bounces: i64,
    pub complaints: i64,
    pub bounce_rate: f64,
    pub complaint_rate: f64,
}

impl EmailHealth {
    pub fn new(sends: i64, bounces: i64, complaints: i64) -> Self {
        let rate = |n: i64| {
            if sends > 0 {
                n as f64 / sends as f64
            } else {
                0.0
            }
        };
        EmailHealth {
            sends,
            bounces,
            complaints,
            bounce_rate: rate(bounces),
            complaint_rate: rate(complaints),
        }
    }

    /// Whether the guard pauses email: enough sends, and a rate at or over its limit.
    pub fn over_limit(&self) -> bool {
        self.sends >= GUARD_MIN_SENDS
            && (self.bounce_rate >= BOUNCE_LIMIT || self.complaint_rate >= COMPLAINT_LIMIT)
    }
}

/// Notification email sent since `since`: sends (sent, delivered or failed after leaving),
/// permanent bounces (sends SES bounced) and complaints (people who complained, from their
/// suppression). Reads only what `xp_app` may read too, so the admin page shows the same
/// numbers the guard acts on.
pub async fn email_health(
    conn: &mut PgConnection,
    studio: StudioId,
    since: DateTime<Utc>,
) -> Result<EmailHealth, sqlx::Error> {
    let (sends, bounces): (i64, i64) = sqlx::query_as(
        "select count(*), count(*) filter (where last_error = 'bounce')          from app.notify_sends          where studio_id = $1 and channel = 'email' and sent_at >= $2            and status in ('sent', 'delivered', 'failed')",
    )
    .bind(studio.as_uuid())
    .bind(since)
    .fetch_one(&mut *conn)
    .await?;
    let complaints: i64 = sqlx::query_scalar(
        "select count(*) from app.notify_profiles          where studio_id = $1 and email_suppressed_reason = 'complaint' and email_suppressed_at >= $2",
    )
    .bind(studio.as_uuid())
    .bind(since)
    .fetch_one(conn)
    .await?;
    Ok(EmailHealth::new(sends, bounces, complaints))
}

/// Pause notification email in any studio over its limit, and raise one admin alert (which
/// reaches Admins in-app and on WhatsApp: the email is skipped, being paused). After an Admin
/// resumes, the guard counts from the resume, so it does not pause again at once on the old
/// bounces. Returns the number of studios paused now. Sign-in codes are not affected: they
/// never go through the notifier.
pub async fn email_guard(db: &PgPool, now: DateTime<Utc>) -> Result<u32, sqlx::Error> {
    let studios: Vec<Uuid> = sqlx::query_scalar("select id from app.studios")
        .fetch_all(db)
        .await?;
    let mut paused_now = 0;
    for id in studios {
        let studio = StudioId(id);
        let mut tx = db.begin().await?;
        // Two notifiers checking at once: one decides, the other then sees the pause (C-9).
        sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!("notify_email_guard:{id}"))
            .execute(&mut *tx)
            .await?;
        let state: Option<(Option<Instant>, Option<Instant>)> = sqlx::query_as(
            "select paused_at, resumed_at from app.notify_channel_state              where studio_id = $1 and channel = 'email' for update",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        let (paused_at, resumed_at) = state.unwrap_or((None, None));
        if paused_at.is_some() && resumed_at.is_none_or(|r| r < paused_at.unwrap_or(r)) {
            continue; // already paused
        }
        let since = (now - Duration::days(GUARD_DAYS))
            .max(resumed_at.unwrap_or(now - Duration::days(GUARD_DAYS)));
        let health = email_health(&mut tx, studio, since).await?;
        if !health.over_limit() {
            continue;
        }
        let reason = if health.bounce_rate >= BOUNCE_LIMIT {
            format!(
                "{} of {} emails bounced in {} days ({:.1}%)",
                health.bounces,
                health.sends,
                GUARD_DAYS,
                health.bounce_rate * 100.0
            )
        } else {
            format!(
                "{} complaints on {} emails in {} days ({:.2}%)",
                health.complaints,
                health.sends,
                GUARD_DAYS,
                health.complaint_rate * 100.0
            )
        };
        sqlx::query(
            "insert into app.notify_channel_state (studio_id, channel, paused_at, paused_reason, updated_at)              values ($1, 'email', $2, $3, now())              on conflict (studio_id, channel) do update                set paused_at = excluded.paused_at, paused_reason = excluded.paused_reason, updated_at = now()",
        )
        .bind(id)
        .bind(now)
        .bind(&reason)
        .execute(&mut *tx)
        .await?;
        raise_in(
            &mut tx,
            Some(studio),
            &AdminAlert {
                kind: AlertKind::EmailPaused,
                dedupe_key: format!("email_paused:{}", now.timestamp()),
                title: "Notification email is paused".into(),
                detail: format!(
                    "{reason}. Sign-in codes are not affected. Check the addresses that bounced, then resume notification email on the Notifications admin page."
                ),
            },
            now,
        )
        .await?;
        tx.commit().await?;
        paused_now += 1;
    }
    Ok(paused_now)
}
