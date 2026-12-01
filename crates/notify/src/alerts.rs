//! Admin alerts: the one interface (cross-plan ruling 4). Any Rust code with a database
//! connection (the API as `xp_app`, the worker as `xp_worker`, the notifier as `xp_notifier`)
//! raises an alert with [`raise`]; the notifier sends it to every holder of `alerts.receive`
//! (Admins) in-app, by email and on WhatsApp (`xp_admin_alert`), at once: alerts ignore quiet
//! hours and mutes (owner answer); a WhatsApp opt-out still falls back to email.
//!
//! Out of band (cron, the backup container): `xp-notifier alert --kind <k> --title <t>
//! --detail <d>` (S1). Plan 8 adds only the direct-email fallback (`ALERT_FALLBACK_EMAIL`) for
//! when the database or the notifier is down, and new kinds by appending to [`AlertKind`] and to
//! `app.notify_alert_kinds()` (its own migration).

use chrono::{DateTime, Utc};
use domain::ids::StudioId;
use sqlx::PgConnection;

/// What went wrong. Plan 8 uses the first four; Plan 7 the last three.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AlertKind {
    SiteDown,
    DiskFull,
    BackupFailed,
    ManyDecisionsRecorded,
    EmailPaused,
    WhatsAppLimitNear,
    DeliveryFailing,
    /// Plan 8 (gate S-1/P-2): one person's email or phone got the day's number of wrong
    /// sign-in codes across browsers (appended at the Plan 7 x 8 merge).
    ManySignInFailures,
}

impl AlertKind {
    pub const ALL: [AlertKind; 8] = [
        AlertKind::SiteDown,
        AlertKind::DiskFull,
        AlertKind::BackupFailed,
        AlertKind::ManyDecisionsRecorded,
        AlertKind::EmailPaused,
        AlertKind::WhatsAppLimitNear,
        AlertKind::DeliveryFailing,
        AlertKind::ManySignInFailures,
    ];

    /// The stored name (`app.notify_alert_kinds()`), also the CLI's `--kind`.
    pub fn as_str(self) -> &'static str {
        match self {
            AlertKind::SiteDown => "site_down",
            AlertKind::DiskFull => "disk_full",
            AlertKind::BackupFailed => "backup_failed",
            AlertKind::ManyDecisionsRecorded => "many_decisions_recorded",
            AlertKind::EmailPaused => "email_paused",
            AlertKind::WhatsAppLimitNear => "whatsapp_limit_near",
            AlertKind::DeliveryFailing => "delivery_failing",
            AlertKind::ManySignInFailures => "many_sign_in_failures",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
}

/// One alert. `title` (≤ 200 characters) and `detail` (≤ 1,000) are what Admins read: no
/// secrets, addresses or message text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminAlert {
    pub kind: AlertKind,
    /// The same key within 6 hours is dropped (e.g. `"backup:nightly"`, `"disk:/var"`).
    pub dedupe_key: String,
    pub title: String,
    pub detail: String,
}

/// How long an alert with the same dedupe key is dropped.
pub const DEDUPE_HOURS: i64 = 6;

/// Raise `a` in the only studio. `Ok(false)` when an alert with the same dedupe key was raised
/// in the 6 hours before `now`. The row is written in `conn`'s transaction (when it has one),
/// so an alert about a change commits or rolls back with it.
pub async fn raise(
    conn: &mut PgConnection,
    a: &AdminAlert,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    raise_in(conn, None, a, now).await
}

/// [`raise`] in a given studio (`None` = the only one; it fails when there are several).
pub async fn raise_in(
    conn: &mut PgConnection,
    studio: Option<StudioId>,
    a: &AdminAlert,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.notify_raise_alert($1, $2, $3, $4, $5, $6)")
        .bind(studio.map(|s| s.as_uuid()))
        .bind(a.kind.as_str())
        .bind(&a.dedupe_key)
        .bind(&a.title)
        .bind(&a.detail)
        .bind(now)
        .fetch_one(conn)
        .await
}
