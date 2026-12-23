//! Abuse limits (Plan 8 H4, D7–D9).
//!
//! - **Recording for the client** ([`record_limit`], one layer inside the session context): every
//!   `POST` with a path segment starting with `record` ([`is_record_route`]) is refused `429
//!   {"error":"rate_limited","limit":"record"}` **before its handler runs** once the recorder
//!   has [`RECORD_LIMIT_PER_HOUR`] on-behalf records in the last [`record_limit_window`], across
//!   every project. The count is `app.on_behalf_records` itself (no new table), read in a short
//!   read-only transaction. A preview session never gets here: the session context refuses its
//!   writes first. Under concurrency two requests passing at 29 may both write (accepted: the
//!   limit is a brake, the burst alert is the signal). A schedule change that records the
//!   client's agreement (`crossing: record`) has no `record` in its path, so its handler asks
//!   [`over_record_limit`] itself.
//! - **Schedule changes** ([`Buckets`], scope [`Scope::ScheduleChange`]): an in-memory token
//!   bucket per user, 10 per second with a burst of 20 (Plan 5 contract). The API is one
//!   process, so in memory is correct; a restart refills every bucket (accepted).
//! - **History exports** ([`export_limit`]): 20 per user per rolling hour, CSV and PDF together,
//!   counted from the audit entries `history.exported` the exports already write.
//! - **Personal-data exports and erasures** ([`privacy_limit`]): 10 per Admin per rolling hour,
//!   counted from the privacy ledger (`app.privacy_requests`, kinds `export` and `erasure`; a
//!   single-note redaction is refused at the limit too, but not counted).
//! - **Bursts** ([`raise_bursts`]): recorders with [`BURST_THRESHOLD`] or more records in
//!   [`burst_window`] are raised as the Admin alert `ManyDecisionsRecorded` through
//!   [`RaiseAlert`]: [`Plan7Alerts`] (Plan 7's `notify::alerts::raise`, ruling 4); [`LogOnly`]
//!   stays for tests and tools without the notification tables.
//! - **Wrong sign-in codes** ([`sign_in_alert`]): the code verification raises
//!   `ManySignInFailures` when a person's email or phone reaches the daily number of wrong codes
//!   across browsers (gate S-1/P-2; the database records it once per person and IST day).
//!
//! Every refusal is `429 {"error":"rate_limited","limit": <which>}` with `Retry-After`; the
//! web words each `limit` on its own (`web/src/lib/admin/errors.ts`).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration as StdDuration, Instant};

use axum::{
    Json,
    extract::{MatchedPath, Request, State},
    http::{HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Duration, Utc};
use db::ops::Burst;
use db::tx::with_user_read_only;
use domain::ids::UserId;
use serde_json::json;
use sqlx::PgConnection;

use crate::{AppState, error::ApiError, preview_guard::SessionCtx};

/// Records one person may write for clients in [`record_limit_window`] (D7).
pub const RECORD_LIMIT_PER_HOUR: i64 = 30;
/// History exports (CSV and PDF together) per person per hour (D8).
pub const EXPORT_LIMIT_PER_HOUR: i64 = 20;
/// Personal-data exports and erasures per Admin per hour (D8, H5-R9).
pub const PRIVACY_LIMIT_PER_HOUR: i64 = 10;
/// Schedule changes: tokens refilled per second, and the most a bucket holds (Plan 5 contract).
pub const SCHEDULE_CHANGE_PER_SECOND: f64 = 10.0;
pub const SCHEDULE_CHANGE_BURST: f64 = 20.0;
/// A recorder with this many records within [`burst_window`] raises the burst alert (D9).
pub const BURST_THRESHOLD: i32 = 10;
/// Plan 7's `AlertKind::ManyDecisionsRecorded`, by name ([`Plan7Alerts`] maps it).
pub const MANY_DECISIONS_RECORDED: &str = "ManyDecisionsRecorded";

/// The rolling window of the record limit: one hour.
pub fn record_limit_window() -> Duration {
    Duration::hours(1)
}

/// The rolling window of the burst alert: 15 minutes.
pub fn burst_window() -> Duration {
    Duration::minutes(15)
}

/// Which limit refused a request (the `limit` field of the 429 body).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    Record,
    ScheduleChange,
    Export,
    Privacy,
}

impl Limit {
    pub fn as_str(self) -> &'static str {
        match self {
            Limit::Record => "record",
            Limit::ScheduleChange => "schedule",
            Limit::Export => "export",
            Limit::Privacy => "privacy",
        }
    }

    /// A polite `Retry-After`, in seconds.
    fn retry_after(self) -> u32 {
        match self {
            Limit::ScheduleChange => 1,
            Limit::Record | Limit::Export | Limit::Privacy => 600,
        }
    }
}

/// `429 {"error":"rate_limited","limit": …}` with `Retry-After`.
pub fn limited(limit: Limit) -> Response {
    let mut res = (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({ "error": "rate_limited", "limit": limit.as_str() })),
    )
        .into_response();
    res.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from(limit.retry_after()));
    res
}

// ---------------------------------------------------------------------------------------------
// Recording for the client (D7)
// ---------------------------------------------------------------------------------------------

/// A `POST` with a path segment starting with `record` (`record-confirmation`,
/// `record-decision`, `date-changes/record`, `record-feedback`, `record-approval`, and any route
/// a later plan names the same way).
pub fn is_record_route(method: &Method, path: &str) -> bool {
    method == Method::POST && path.split('/').any(is_record_segment)
}

/// `record` or `record-…` (`/record`, `/record-feedback`); not `recording` (a sales call's
/// recording is a read, not a record someone writes on another's behalf).
pub fn is_record_segment(seg: &str) -> bool {
    seg == "record" || seg.starts_with("record-")
}

/// Whether `user` has already written [`RECORD_LIMIT_PER_HOUR`] records in the window ending
/// at the API clock's now.
pub async fn over_record_limit(state: &AppState, user: UserId) -> Result<bool, ApiError> {
    let since = state.clock.now() - record_limit_window();
    let n = with_user_read_only(&state.db, user, async |c| {
        db::on_behalf::recorded_since(c, user, since).await
    })
    .await?;
    Ok(n >= RECORD_LIMIT_PER_HOUR)
}

/// The record limit layer: inside the session context (the session is known, a preview's
/// write is already refused), before every handler.
pub async fn record_limit(State(state): State<AppState>, req: Request, next: Next) -> Response {
    let path = req
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| req.uri().path().to_string(), |m| m.as_str().to_string());
    if !is_record_route(req.method(), &path) {
        return next.run(req).await;
    }
    // No session: the handler answers 401. A preview: refused before this layer (defensive).
    let Some(SessionCtx(session)) = req.extensions().get::<SessionCtx>().cloned() else {
        return next.run(req).await;
    };
    if session.preview_target.is_some() {
        return ApiError::PreviewReadOnly.into_response();
    }
    match over_record_limit(&state, session.user_id).await {
        Ok(true) => limited(Limit::Record),
        Ok(false) => next.run(req).await,
        Err(e) => e.into_response(),
    }
}

// ---------------------------------------------------------------------------------------------
// Schedule changes: the token bucket (D8)
// ---------------------------------------------------------------------------------------------

/// What a bucket limits. Exports and privacy actions are counted from the database instead
/// (ruling H4-R2), so only the schedule change needs an in-memory bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    ScheduleChange,
}

impl Scope {
    fn rate_per_second(self) -> f64 {
        match self {
            Scope::ScheduleChange => SCHEDULE_CHANGE_PER_SECOND,
        }
    }

    fn capacity(self) -> f64 {
        match self {
            Scope::ScheduleChange => SCHEDULE_CHANGE_BURST,
        }
    }
}

/// Token buckets per (scope, user), in memory.
#[derive(Debug, Default)]
pub struct Buckets {
    inner: Mutex<HashMap<(Scope, UserId), (f64, Instant)>>,
}

/// Buckets idle this long are full again and are dropped from the map.
const IDLE_DROP: StdDuration = StdDuration::from_secs(60);

impl Buckets {
    pub fn new() -> Self {
        Self::default()
    }

    /// Take one token for `user` at `now`; `false` when the bucket is empty. A `now` earlier than
    /// the bucket's last refill refills nothing.
    pub fn take(&self, scope: Scope, user: UserId, now: Instant) -> bool {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > 10_000 {
            map.retain(|_, (_, at)| now.saturating_duration_since(*at) < IDLE_DROP);
        }
        let (tokens, at) = map.entry((scope, user)).or_insert((scope.capacity(), now));
        let elapsed = now.saturating_duration_since(*at).as_secs_f64();
        *tokens = (*tokens + elapsed * scope.rate_per_second()).min(scope.capacity());
        if now > *at {
            *at = now;
        }
        if *tokens >= 1.0 {
            *tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// The API process's buckets.
pub fn buckets() -> &'static Buckets {
    static BUCKETS: LazyLock<Buckets> = LazyLock::new(Buckets::new);
    &BUCKETS
}

/// One schedule change for `user`, or `429 rate_limited`.
pub fn schedule_change(user: UserId) -> Result<(), ApiError> {
    if buckets().take(Scope::ScheduleChange, user, Instant::now()) {
        Ok(())
    } else {
        Err(ApiError::RateLimited)
    }
}

// ---------------------------------------------------------------------------------------------
// Exports and personal-data actions (D8)
// ---------------------------------------------------------------------------------------------

/// `Some(429)` when `user` has made [`EXPORT_LIMIT_PER_HOUR`] history exports in the last hour.
/// Call after the capability gate (an outsider still gets the 404, a preview the 403).
pub async fn export_limit(state: &AppState, user: UserId) -> Result<Option<Response>, ApiError> {
    let since = state.clock.now() - Duration::hours(1);
    let n = with_user_read_only(&state.db, user, async |c| {
        db::exports::exported_since(c, user, since).await
    })
    .await?;
    Ok((n >= EXPORT_LIMIT_PER_HOUR).then(|| limited(Limit::Export)))
}

/// `Some(429)` when the Admin `user` has made [`PRIVACY_LIMIT_PER_HOUR`] personal-data exports
/// and erasures in the last hour. Call after the capability check.
pub async fn privacy_limit(state: &AppState, user: UserId) -> Result<Option<Response>, ApiError> {
    let since = state.clock.now() - Duration::hours(1);
    let n = with_user_read_only(&state.db, user, async |c| {
        db::privacy::requests_since(c, user, since).await
    })
    .await?;
    Ok((n >= PRIVACY_LIMIT_PER_HOUR).then(|| limited(Limit::Privacy)))
}

// ---------------------------------------------------------------------------------------------
// The burst alert (D9)
// ---------------------------------------------------------------------------------------------

/// An Admin alert, shaped as Plan 7's `notify::alerts::AdminAlert` (kind by name here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminAlertDraft {
    pub kind: &'static str,
    /// One alert per recorder per hour: `record_burst:{user}:{YYYY-MM-DDTHH}` (UTC hour of `now`).
    pub dedupe_key: String,
    /// How many (records, wrong codes): the only figure [`LogOnly`] writes besides the key.
    pub count: i64,
    pub title: String,
    pub detail: String,
}

/// The alert for one burst. Counts, project codes, the recorder's studio name and a link that
/// opens the audit log filtered to their recordings; never a note.
pub fn burst_alert(b: &Burst, app_origin: &str, now: DateTime<Utc>) -> AdminAlertDraft {
    let minutes = burst_window().num_minutes();
    let from = b
        .first_at
        .with_timezone(&domain::clock::studio_tz())
        .date_naive();
    let link = format!(
        "{}/settings/audit?recorded=1&actor={}&from={}",
        app_origin.trim_end_matches('/'),
        b.recorded_by,
        from.format("%Y-%m-%d")
    );
    let decisions = if b.n == 1 { "decision" } else { "decisions" };
    AdminAlertDraft {
        kind: MANY_DECISIONS_RECORDED,
        count: i64::from(b.n),
        dedupe_key: format!(
            "record_burst:{}:{}",
            b.recorded_by,
            now.format("%Y-%m-%dT%H")
        ),
        title: "Many client decisions recorded quickly".to_string(),
        detail: format!(
            "{} recorded {} client {decisions} in {minutes} minutes ({}). Check them in the audit log: {link}",
            b.name,
            b.n,
            b.projects.join(", ")
        ),
    }
}

/// Raises an Admin alert.
///
/// Cross-plan ruling 4: Plan 7's `notify::alerts::raise` is the one way to alert Admins, and
/// [`Plan7Alerts`] is its implementation (the API's sign-in lockout, the watchdog's bursts and
/// checks). [`LogOnly`] is only the fallback when raising itself fails.
pub trait RaiseAlert: Send + Sync {
    /// `Ok(true)` when the alert was raised, `Ok(false)` when it was a duplicate.
    fn raise<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        alert: &'a AdminAlertDraft,
        now: DateTime<Utc>,
    ) -> RaiseFuture<'a>;
}

/// What [`RaiseAlert::raise`] returns (a boxed future keeps the trait usable as `dyn`).
pub type RaiseFuture<'a> = Pin<Box<dyn Future<Output = Result<bool, sqlx::Error>> + Send + 'a>>;

/// The last resort when an alert cannot be raised (an unknown kind): a warning in the log with the dedupe key and the count only
/// ([`log_fields`]); the title and the detail may carry a person's name, so neither reaches the
/// log (gate S-9).
#[derive(Debug, Default, Clone, Copy)]
pub struct LogOnly;

/// What [`LogOnly`] writes: `(dedupe_key, count)`. Never the title or the detail.
pub fn log_fields(alert: &AdminAlertDraft) -> (&str, i64) {
    (alert.dedupe_key.as_str(), alert.count)
}

impl RaiseAlert for LogOnly {
    fn raise<'a>(
        &'a self,
        _conn: &'a mut PgConnection,
        alert: &'a AdminAlertDraft,
        _now: DateTime<Utc>,
    ) -> RaiseFuture<'a> {
        let (dedupe_key, count) = log_fields(alert);
        tracing::warn!(dedupe_key, count, "admin alert could not be raised");
        Box::pin(async { Ok(true) })
    }
}

/// The alert kind of [`sign_in_alert`] (`AlertKind::ManySignInFailures`).
pub const MANY_SIGN_IN_FAILURES: &str = "ManySignInFailures";

/// Plan 7's alert kind for a draft's kind name (`None` for a name it does not know).
pub fn plan7_kind(name: &str) -> Option<notify::alerts::AlertKind> {
    use notify::alerts::AlertKind;
    match name {
        MANY_DECISIONS_RECORDED => Some(AlertKind::ManyDecisionsRecorded),
        MANY_SIGN_IN_FAILURES => Some(AlertKind::ManySignInFailures),
        // Plan 8 H7: the watchdog's kinds (`watchdog::checks`) and the System page's test.
        "SiteDown" => Some(AlertKind::SiteDown),
        "SiteRecovered" => Some(AlertKind::SiteRecovered),
        "DiskLow" => Some(AlertKind::DiskLow),
        "DiskFull" => Some(AlertKind::DiskFull),
        "BackupFailed" => Some(AlertKind::BackupFailed),
        "BackupMissing" => Some(AlertKind::BackupMissing),
        "JobsDead" => Some(AlertKind::JobsDead),
        "TlsExpiring" => Some(AlertKind::TlsExpiring),
        "ArchiverFailing" => Some(AlertKind::ArchiverFailing),
        "NotifierStalled" => Some(AlertKind::NotifierStalled),
        // Audit of 23 Dec (A14): a queue's oldest due item waits too long.
        "QueueStuck" => Some(AlertKind::QueueStuck),
        "OpsTest" => Some(AlertKind::OpsTest),
        // AI helper: the month's allowance is 80% used.
        "AssistantBudget" => Some(AlertKind::AssistantBudget),
        _ => None,
    }
}

/// The real sink (cross-plan ruling 4): Plan 7's `notify::alerts::raise`, which files an
/// `alert` outbox row the notifier sends to every `alerts.receive` holder at once (in-app,
/// email, WhatsApp), dropping a repeated `dedupe_key` within 6 hours. The row is written in
/// `conn`'s transaction when it has one.
#[derive(Debug, Default, Clone, Copy)]
pub struct Plan7Alerts;

impl RaiseAlert for Plan7Alerts {
    fn raise<'a>(
        &'a self,
        conn: &'a mut PgConnection,
        alert: &'a AdminAlertDraft,
        now: DateTime<Utc>,
    ) -> RaiseFuture<'a> {
        Box::pin(async move {
            let Some(kind) = plan7_kind(alert.kind) else {
                // A kind Plan 7 does not know cannot be stored: say so in the log (key and
                // count only, as LogOnly) rather than lose it silently.
                return LogOnly.raise(conn, alert, now).await;
            };
            let a = notify::alerts::AdminAlert {
                kind,
                dedupe_key: alert.dedupe_key.clone(),
                title: alert.title.clone(),
                detail: alert.detail.clone(),
            };
            notify::alerts::raise(conn, &a, now).await
        })
    }
}

/// The Admin alert for a person whose email or phone got `failures` wrong sign-in codes today,
/// across browsers (SEC-1): browsers they never signed in with are stopped for the rest of the
/// day. A browser they signed in with before still can; the link opens their page, where "Clear
/// sign-in lock" is. One per person and IST day (`sign_in_failures:{user}:{day}`, shared with
/// [`sign_in_send_alert`]); no name, no contact (the Admin opens the person from the link).
pub fn sign_in_alert(
    user: UserId,
    failures: i64,
    app_origin: &str,
    now: DateTime<Utc>,
) -> AdminAlertDraft {
    let day = now.with_timezone(&domain::clock::studio_tz()).date_naive();
    AdminAlertDraft {
        kind: MANY_SIGN_IN_FAILURES,
        dedupe_key: format!("sign_in_failures:{user}:{}", day.format("%Y-%m-%d")),
        count: failures,
        title: "Many wrong sign-in codes for one person".to_string(),
        detail: format!(
            "Someone entered {failures} wrong sign-in codes for one person's email or phone today,              so new browsers cannot sign in with it until tomorrow. A browser they signed in with              before still can. If they are locked out, use \"Clear sign-in lock\" on their page:              {}/settings/people/{user}/data",
            app_origin.trim_end_matches('/')
        ),
    }
}

/// The Admin alert for a person whose email or phone reached the hourly ceiling of sign-in code
/// requests across browsers (SEC-2): new browsers get no code for up to an hour. Same dedupe key
/// and kind as [`sign_in_alert`] (one alert per person and IST day).
pub fn sign_in_send_alert(
    user: UserId,
    requests: i64,
    app_origin: &str,
    now: DateTime<Utc>,
) -> AdminAlertDraft {
    let day = now.with_timezone(&domain::clock::studio_tz()).date_naive();
    AdminAlertDraft {
        kind: MANY_SIGN_IN_FAILURES,
        dedupe_key: format!("sign_in_failures:{user}:{}", day.format("%Y-%m-%d")),
        count: requests,
        title: "Sign-in codes held back for one person".to_string(),
        detail: format!(
            "Sign-in codes were asked for one person's email or phone {requests} times within an              hour, from several browsers, so new browsers get no code for now. A browser they              signed in with before still gets one. If they cannot sign in, use \"Clear sign-in              lock\" on their page: {}/settings/people/{user}/data",
            app_origin.trim_end_matches('/')
        ),
    }
}

/// Find the bursts at `now` and raise one alert each. Needs a connection allowed to run
/// `app.ops_record_bursts` (the owner, or `xp_ops` once H7 grants it). Returns how many alerts
/// were raised (duplicates not counted).
pub async fn raise_bursts(
    conn: &mut PgConnection,
    sink: &dyn RaiseAlert,
    app_origin: &str,
    now: DateTime<Utc>,
) -> Result<usize, sqlx::Error> {
    let rows = db::ops::record_bursts(conn, burst_window(), BURST_THRESHOLD, now).await?;
    let mut raised = 0;
    for b in &rows {
        if sink
            .raise(conn, &burst_alert(b, app_origin, now), now)
            .await?
        {
            raised += 1;
        }
    }
    Ok(raised)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_only_writes_the_key_and_count_never_names() {
        let alert = AdminAlertDraft {
            kind: MANY_DECISIONS_RECORDED,
            dedupe_key: "record_burst:0190:2026-12-02T06".to_string(),
            count: 12,
            title: "Lena Fischer recorded many".to_string(),
            detail: "Lena Fischer recorded 12 client decisions (LUM)".to_string(),
        };
        let (key, count) = log_fields(&alert);
        assert_eq!((key, count), ("record_burst:0190:2026-12-02T06", 12));
        assert!(!format!("{key} {count}").contains("Lena"));
    }

    #[test]
    fn sign_in_alert_has_no_contact_and_one_key_per_day() {
        let user = UserId::new();
        let t = chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 2, 20, 0, 0).unwrap();
        let a = sign_in_alert(user, 20, "https://portal.example.com/", t);
        // 20:00 UTC is 01:30 IST the next day.
        assert_eq!(a.dedupe_key, format!("sign_in_failures:{user}:2026-12-03"));
        assert_eq!(a.count, 20);
        assert!(!a.detail.contains('@'));
        assert!(a.detail.contains(&format!(
            "https://portal.example.com/settings/people/{user}/data"
        )));
    }

    #[test]
    fn record_routes_are_posts_with_a_record_segment() {
        for p in [
            "/api/projects/{id}/plan/record-confirmation",
            "/api/date-changes/{id}/record-decision",
            "/api/projects/{id}/date-changes/record",
            "/api/projects/{id}/versions/{vid}/record-feedback",
            "/api/projects/{id}/versions/{vid}/record-approval",
        ] {
            assert!(is_record_route(&Method::POST, p), "{p}");
            assert!(!is_record_route(&Method::GET, p), "{p}");
        }
        for p in [
            "/api/projects/{id}/plan/send",
            "/api/projects/{id}/history",
            "/api/projects/{id}/schedule/change",
            "/api/projects/{id}/prerecord",
        ] {
            assert!(!is_record_route(&Method::POST, p), "{p}");
        }
    }

    #[test]
    fn schedule_bucket_bursts_then_refills() {
        let b = Buckets::new();
        let u = UserId::new();
        let t = Instant::now();
        for i in 0..20 {
            assert!(b.take(Scope::ScheduleChange, u, t), "call {i}");
        }
        assert!(!b.take(Scope::ScheduleChange, u, t), "the 21st quick call");
        // Another user has their own bucket.
        assert!(b.take(Scope::ScheduleChange, UserId::new(), t));
        // 100 ms refills one token; one second refills ten.
        assert!(b.take(Scope::ScheduleChange, u, t + StdDuration::from_millis(100)));
        assert!(!b.take(Scope::ScheduleChange, u, t + StdDuration::from_millis(100)));
        let later = t + StdDuration::from_millis(1100);
        for i in 0..10 {
            assert!(b.take(Scope::ScheduleChange, u, later), "refilled {i}");
        }
        assert!(!b.take(Scope::ScheduleChange, u, later));
        // An earlier instant refills nothing.
        assert!(!b.take(Scope::ScheduleChange, u, t));
    }

    #[test]
    fn burst_alert_text_and_link() {
        let at = |h, m| {
            chrono::TimeZone::with_ymd_and_hms(&Utc, 2026, 12, 2, h, m, 0)
                .single()
                .unwrap()
        };
        let b = Burst {
            studio: domain::ids::StudioId::new(),
            recorded_by: UserId::new(),
            name: "Lena".into(),
            n: 12,
            first_at: at(18, 40), // 00:10 IST on 3 Dec
            last_at: at(18, 52),
            projects: vec!["LUM".into(), "NOV".into()],
        };
        let a = burst_alert(&b, "https://portal.example.com/", at(18, 53));
        assert_eq!(a.kind, "ManyDecisionsRecorded");
        assert_eq!(
            a.detail,
            format!(
                "Lena recorded 12 client decisions in 15 minutes (LUM, NOV). Check them in the audit log: https://portal.example.com/settings/audit?recorded=1&actor={}&from=2026-12-03",
                b.recorded_by
            )
        );
        assert_eq!(
            a.dedupe_key,
            format!("record_burst:{}:2026-12-02T18", b.recorded_by)
        );
        // The same hour dedupes; the next hour may alert again.
        assert_eq!(burst_alert(&b, "x", at(18, 59)).dedupe_key, a.dedupe_key);
        assert_ne!(burst_alert(&b, "x", at(19, 0)).dedupe_key, a.dedupe_key);
    }
}
