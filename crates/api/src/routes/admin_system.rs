//! The Admin "System" page (Plan 8 H7, D16).
//!
//! - `GET /api/admin/system`: `settings.manage`. What the watchdog last saw (one line per check,
//!   ok or a problem since when), the disks, the backups (nightly dump, base backup, restore
//!   drill), the WAL archive, whether the watchdog itself is alive, and the latest Admin alerts.
//!   Read through `xp_app`'s narrow definer functions (`app.ops_system_*`): the application
//!   role has no right on the ops tables.
//! - `POST /api/admin/system/test-alert`: `settings.manage`. Raises a test alert through Plan 7's
//!   `notify::alerts::raise` (the one alert interface, cross-plan ruling 4): the notifier sends
//!   it to every Admin by email and WhatsApp within moments, so the API never needs the alert
//!   channels' credentials. Three per hour per person; audited `ops.test_alert`.

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Duration, Utc};
use db::audit::{AuditEntry, record};
use db::tx::with_user;
use domain::capability::Cap;
use serde::Serialize;
use serde_json::json;
use uuid::Uuid;

use crate::{
    AppState,
    abuse::{AdminAlertDraft, Plan7Alerts, RaiseAlert},
    error::ApiError,
    extract::Authed,
    routes::admin_notify::RecentAlertView,
    scope::{instant, require},
};

/// Test alerts one person may send per hour.
pub const TEST_ALERTS_PER_HOUR: i64 = 3;
/// The watchdog is "late" when its own check is older than this.
pub const WATCHDOG_LATE_MINUTES: i64 = 5;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/system", get(overview))
        .route("/api/admin/system/test-alert", post(test_alert))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SystemCheckView {
    /// `site`, `disk`, `backups`, `archive`, `jobs`, `tls`, `notifier`, `database`, `watchdog`.
    pub kind: String,
    pub ok: bool,
    /// When `ok` last changed.
    pub since: String,
    pub checked_at: String,
    /// One short line, no personal data.
    pub detail: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DiskView {
    /// `docker`, `scratch:video`, `scratch:general`.
    pub name: String,
    pub free_bytes: i64,
    pub total_bytes: i64,
    /// Share of the disk that is free, 0 to 100.
    pub free_percent: f64,
    pub at: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BackupView {
    /// `dump`, `base` or `drill`.
    pub kind: String,
    pub last_at: Option<String>,
    pub last_ok: Option<bool>,
    pub last_ok_at: Option<String>,
    pub last_bytes: Option<i64>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ArchiveView {
    /// WAL archiving is switched on in Postgres.
    pub enabled: bool,
    pub archived_count: i64,
    pub failed_count: i64,
    pub last_archived_at: Option<String>,
    pub last_failed_at: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WatchdogView {
    /// The watchdog checked in within the last five minutes.
    pub alive: bool,
    pub last_seen: Option<String>,
}

/// Meta's WhatsApp webhook (round 2, 5.11): replies and STOP reach the portal only through it,
/// and without the app secret every one is refused, in silence.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WhatsAppWebhookView {
    /// WhatsApp sends for real (Meta), so its webhook matters.
    pub live: bool,
    /// `WHATSAPP_APP_SECRET` is set (without it every webhook is refused).
    pub secret_set: bool,
    /// When the latest WhatsApp reply from a lead arrived; none yet: null.
    pub last_received: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SystemView {
    pub watchdog: WatchdogView,
    pub checks: Vec<SystemCheckView>,
    pub disks: Vec<DiskView>,
    pub backups: Vec<BackupView>,
    pub archive: Option<ArchiveView>,
    /// This is a production build: missing backups and archiving that is off are worth saying.
    /// A test or development build (feature `test-endpoints`) never has either.
    pub backups_expected: bool,
    /// The 20 latest Admin alerts, newest first.
    pub recent_alerts: Vec<RecentAlertView>,
    /// Test alerts left this hour for the person asking.
    pub test_alerts_left: i64,
    pub whatsapp_webhook: WhatsAppWebhookView,
}

#[utoipa::path(
    get, path = "/api/admin/system", tag = "admin",
    security(("session" = [])),
    responses((status = 200, body = SystemView), (status = 404))
)]
async fn overview(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<SystemView>, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        let checks = db::ops::system_checks(c).await?;
        let disks = db::ops::system_disk(c).await?;
        let backups = db::ops::system_backups(c).await?;
        let archive = db::ops::system_archiver(c).await?;
        let alerts: Vec<(String, String, String, DateTime<Utc>)> =
            sqlx::query_as("select kind, title, detail, at from app.notify_recent_alerts(20)")
                .fetch_all(&mut *c)
                .await?;
        let sent = db::ops::test_alerts_since(c, p.user_id, now - Duration::hours(1)).await?;
        Ok::<_, ApiError>((checks, disks, backups, archive, alerts, sent))
    })
    .await?;
    let (checks, disks, backups, archive, alerts, sent) = view;
    // The latest reply a webhook brought (the sales side keeps them; system context, as the
    // webhook itself writes them).
    let last_received: Option<DateTime<Utc>> =
        db::sales::with_system(&state.db, p.studio_id, async |c| {
            sqlx::query_scalar(
                "select max(created_at) from app.sales_wa_messages where direction = 'in'",
            )
            .fetch_one(c)
            .await
        })
        .await?;
    let config = &state.config;
    let seen = checks
        .iter()
        .find(|c| c.kind == "watchdog")
        .map(|c| c.checked_at);
    Ok(Json(SystemView {
        watchdog: WatchdogView {
            alive: seen.is_some_and(|t| now - t <= Duration::minutes(WATCHDOG_LATE_MINUTES)),
            last_seen: seen.map(instant),
        },
        checks: checks
            .into_iter()
            .map(|c| SystemCheckView {
                kind: c.kind,
                ok: c.ok,
                since: instant(c.since),
                checked_at: instant(c.checked_at),
                detail: c.detail,
            })
            .collect(),
        disks: disks
            .into_iter()
            .map(|d| DiskView {
                free_percent: (d.free_bytes as f64 * 1000.0 / d.total_bytes.max(1) as f64).round()
                    / 10.0,
                name: d.name,
                free_bytes: d.free_bytes,
                total_bytes: d.total_bytes,
                at: instant(d.at),
            })
            .collect(),
        backups: backups
            .into_iter()
            .map(|b| BackupView {
                kind: b.kind,
                last_at: b.last_at.map(instant),
                last_ok: b.last_ok,
                last_ok_at: b.last_ok_at.map(instant),
                last_bytes: b.last_bytes,
            })
            .collect(),
        archive: archive.map(|a| ArchiveView {
            enabled: a.enabled,
            archived_count: a.archived_count,
            failed_count: a.failed_count,
            last_archived_at: a.last_archived_at.map(instant),
            last_failed_at: a.last_failed_at.map(instant),
        }),
        backups_expected: !cfg!(feature = "test-endpoints"),
        recent_alerts: alerts
            .into_iter()
            .map(|(kind, title, detail, at)| RecentAlertView {
                kind,
                title,
                detail: (!detail.is_empty()).then_some(detail),
                at: instant(at),
            })
            .collect(),
        test_alerts_left: (TEST_ALERTS_PER_HOUR - sent).max(0),
        whatsapp_webhook: WhatsAppWebhookView {
            live: config.whatsapp_provider == crate::config::WhatsAppProvider::Meta
                || config.notify_whatsapp_on,
            secret_set: !config.whatsapp_app_secret.is_empty(),
            last_received: last_received.map(instant),
        },
    }))
}

#[utoipa::path(
    post, path = "/api/admin/system/test-alert", tag = "admin",
    security(("session" = [])),
    responses((status = 204), (status = 404), (status = 429))
)]
async fn test_alert(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Response, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let now = state.clock.now();
    let studio = p.studio_id;
    with_user(&state.db, p.user_id, async |c| {
        if db::ops::test_alerts_since(c, p.user_id, now - Duration::hours(1)).await?
            >= TEST_ALERTS_PER_HOUR
        {
            return Err(ApiError::RateLimited);
        }
        // Audited first, in the same transaction: the limit counts these entries.
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "ops.test_alert",
                target_type: "studio",
                target_id: Some(studio.as_uuid()),
                data: json!({}),
                at: now,
            },
        )
        .await?;
        let draft = AdminAlertDraft {
            kind: "OpsTest",
            dedupe_key: format!("ops_test:{}", Uuid::now_v7()),
            count: 1,
            title: "Test alert from the System page".to_string(),
            detail: format!(
                "If you can read this, alerts reach you. Nothing is wrong. {}/settings/health/system",
                state.config.app_origin.trim_end_matches('/')
            ),
        };
        Plan7Alerts.raise(c, &draft, now).await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(overview, test_alert),
    components(schemas(
        SystemView,
        SystemCheckView,
        DiskView,
        BackupView,
        ArchiveView,
        WatchdogView,
        WhatsAppWebhookView
    ))
)]
pub struct Doc;
