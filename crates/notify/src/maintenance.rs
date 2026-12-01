//! Retention (D27): live hints 24 h; outbox rows and provider webhook events 30 days; sends
//! and notices 90 days. A send's composed payload is already cleared when it ends; this also
//! clears any left behind.

use chrono::{DateTime, Duration, Utc};
use serde::Serialize;
use sqlx::PgPool;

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
