//! A person's notification data for Plan 8's personal-data export and erasure (contract C7-3).
//! Both run as `xp_app` inside the acting Admin's context (`db::privacy`), through definer
//! functions that require `users.manage` in the person's studio. No message text leaves the
//! database and none is logged.

use chrono::{DateTime, Utc};
use domain::ids::UserId;
use serde_json::Value;
use sqlx::PgConnection;

use crate::privacy::ConnFuture;

/// The `notifications` section of the export: preferences, the time zone, the WhatsApp state
/// and consent history, email suppression, the last 90 days of deliveries and the in-app
/// notices, each as metadata only (never a title, body or payload).
pub fn export_person(c: &mut PgConnection, user: UserId) -> ConnFuture<'_, (&'static str, Value)> {
    Box::pin(async move {
        let v: Value = sqlx::query_scalar("select app.notify_person_data($1)")
            .bind(user.as_uuid())
            .fetch_one(&mut *c)
            .await?;
        Ok(("notifications", v))
    })
}

/// Forget an erased person's notification data, before the anonymisation (the phone is still
/// readable): preferences, deliveries, notices, the profile and their inbound WhatsApp replies
/// go; an opted-out number leaves only its SHA-256 (`app.notify_whatsapp_tombstones`) so it is
/// never messaged again. The append-only consent record stays (it holds no contact value).
pub fn forget_person(c: &mut PgConnection, user: UserId, now: DateTime<Utc>) -> ConnFuture<'_, ()> {
    Box::pin(async move {
        sqlx::query("select app.notify_forget_person($1, $2)")
            .bind(user.as_uuid())
            .bind(now)
            .execute(&mut *c)
            .await?;
        Ok(())
    })
}
