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

/// What went wrong. Plan 8 uses the first four and its appended kinds; Plan 7 the next three.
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
    /// Plan 8 H7 (migration 0031, appended): the watchdog's kinds.
    SiteRecovered,
    DiskLow,
    BackupMissing,
    JobsDead,
    TlsExpiring,
    ArchiverFailing,
    NotifierStalled,
    /// The System page's "Send a test alert".
    OpsTest,
    /// AI helper (migration 0081, appended): the studio passed 80% of the month's allowance.
    AssistantBudget,
    /// Audit of 23 Dec, A14 (migration 0143, appended): a queue's oldest due item (a media or
    /// sales job, a notification) has waited too long.
    QueueStuck,
}

impl AlertKind {
    pub const ALL: [AlertKind; 18] = [
        AlertKind::SiteDown,
        AlertKind::DiskFull,
        AlertKind::BackupFailed,
        AlertKind::ManyDecisionsRecorded,
        AlertKind::EmailPaused,
        AlertKind::WhatsAppLimitNear,
        AlertKind::DeliveryFailing,
        AlertKind::ManySignInFailures,
        AlertKind::SiteRecovered,
        AlertKind::DiskLow,
        AlertKind::BackupMissing,
        AlertKind::JobsDead,
        AlertKind::TlsExpiring,
        AlertKind::ArchiverFailing,
        AlertKind::NotifierStalled,
        AlertKind::OpsTest,
        AlertKind::AssistantBudget,
        AlertKind::QueueStuck,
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
            AlertKind::SiteRecovered => "site_recovered",
            AlertKind::DiskLow => "disk_low",
            AlertKind::BackupMissing => "backup_missing",
            AlertKind::JobsDead => "jobs_dead",
            AlertKind::TlsExpiring => "tls_expiring",
            AlertKind::ArchiverFailing => "archiver_failing",
            AlertKind::NotifierStalled => "notifier_stalled",
            AlertKind::OpsTest => "ops_test",
            AlertKind::AssistantBudget => "assistant.budget",
            AlertKind::QueueStuck => "queue_stuck",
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

// ---------------------------------------------------------------------------------------------
// Plan 8 H7: the direct fallback (`ALERT_FALLBACK_EMAIL`)
// ---------------------------------------------------------------------------------------------

/// What [`raise_or_email`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RaiseOutcome {
    /// Filed for the notifier, which sends it to every Admin.
    Raised,
    /// The same dedupe key was raised in the last 6 hours.
    Deduped,
    /// The database could not take it: this many fallback emails went out directly.
    Emailed(usize),
}

/// Split `ALERT_FALLBACK_EMAIL` (comma or semicolon separated); anything without an `@` or with
/// a space is dropped.
pub fn parse_fallback_recipients(raw: &str) -> Vec<String> {
    raw.split([',', ';'])
        .map(str::trim)
        .filter(|a| a.contains('@') && !a.contains(char::is_whitespace))
        .map(str::to_string)
        .collect()
}

/// The subject of a fallback email.
pub fn fallback_subject(a: &AdminAlert) -> String {
    format!("[Xperienz] {}", a.title)
}

/// The text of a fallback email.
pub fn fallback_body(a: &AdminAlert) -> String {
    format!(
        "{}\n\n{}\n\nThis email was sent directly because the database could not take the alert.\n",
        a.title, a.detail
    )
}

/// Email `a` to every fallback address through `email` (SES). Returns how many were sent; a
/// failure is logged (never an address) and not retried here.
pub async fn email_fallback(
    email: &dyn providers::EmailSender,
    to: &[String],
    from: Option<&str>,
    a: &AdminAlert,
) -> usize {
    let mut sent = 0;
    for addr in to {
        let msg = providers::EmailMessage {
            to: addr.clone(),
            subject: fallback_subject(a),
            text: fallback_body(a),
            from: from.map(str::to_string),
            ..providers::EmailMessage::default()
        };
        match email.send(msg).await {
            Ok(_) => sent += 1,
            Err(e) => tracing::error!(error = %e, kind = a.kind.as_str(), "fallback email failed"),
        }
    }
    sent
}

/// The out-of-band entry point (`xp-notifier alert`): raise through the database; when that
/// fails and fallback addresses are set, email them directly. `Err` carries the database error
/// when there is no fallback (or it sent nothing).
pub async fn raise_or_email(
    db: &sqlx::PgPool,
    email: &dyn providers::EmailSender,
    fallback_to: &[String],
    from: Option<&str>,
    a: &AdminAlert,
    now: DateTime<Utc>,
) -> Result<RaiseOutcome, String> {
    let attempt = async {
        let mut conn = db.acquire().await?;
        raise(&mut conn, a, now).await
    }
    .await;
    match attempt {
        Ok(true) => Ok(RaiseOutcome::Raised),
        Ok(false) => Ok(RaiseOutcome::Deduped),
        Err(e) => {
            if fallback_to.is_empty() {
                return Err(format!("database: {e}"));
            }
            let n = email_fallback(email, fallback_to, from, a).await;
            if n == 0 {
                Err(format!(
                    "database: {e}; and no fallback email could be sent"
                ))
            } else {
                Ok(RaiseOutcome::Emailed(n))
            }
        }
    }
}
