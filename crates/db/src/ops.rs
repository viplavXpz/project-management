//! Operations reads (Plan 8). H4: the burst query (D9). H7 adds recipients, alerts and the
//! rest of the watchdog's reads here.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

/// One recorder who wrote at least the threshold of on-behalf records within the window.
/// Studio-internal: a studio name, a count, instants and project codes; never a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Burst {
    pub studio: StudioId,
    pub recorded_by: UserId,
    pub name: String,
    pub n: i32,
    pub first_at: DateTime<Utc>,
    pub last_at: DateTime<Utc>,
    /// Project codes, sorted.
    pub projects: Vec<String>,
}

type BurstRow = (
    Uuid,
    Uuid,
    String,
    i32,
    DateTime<Utc>,
    DateTime<Utc>,
    Vec<String>,
);

/// Recorders with at least `threshold` records in `(now - window, now]` (`app.ops_record_bursts`).
/// Needs a role allowed to execute it: the owner, or `xp_ops` once H7 grants it; `xp_app`
/// cannot.
pub async fn record_bursts(
    conn: &mut PgConnection,
    window: chrono::Duration,
    threshold: i32,
    now: DateTime<Utc>,
) -> Result<Vec<Burst>, sqlx::Error> {
    let rows: Vec<BurstRow> = sqlx::query_as(
        "select studio_id, recorded_by, name, n, first_at, last_at, projects \
         from app.ops_record_bursts(make_interval(secs => $1), $2, $3)",
    )
    .bind(window.num_milliseconds() as f64 / 1000.0)
    .bind(threshold)
    .bind(now)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(studio, by, name, n, first_at, last_at, projects)| Burst {
            studio: StudioId(studio),
            recorded_by: UserId(by),
            name,
            n,
            first_at,
            last_at,
            projects,
        })
        .collect())
}

// ---------------------------------------------------------------------------------------------
// H7: the watchdog's reads and writes (role `xp_ops`), the worker's disk report, and the System
// page's reads (`xp_app`). Migration 0031.
// ---------------------------------------------------------------------------------------------

use sqlx::FromRow;

/// The last result of one check (`app.ops_checks`).
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct CheckRow {
    pub kind: String,
    pub ok: bool,
    /// When `ok` last changed.
    pub since: DateTime<Utc>,
    pub checked_at: DateTime<Utc>,
    pub detail: String,
}

/// Record the result of a check; `since` moves only when `ok` changes.
pub async fn report_check(
    conn: &mut PgConnection,
    kind: &str,
    ok: bool,
    detail: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("select app.ops_check_report($1, $2, $3, $4)")
        .bind(kind)
        .bind(ok)
        .bind(detail)
        .bind(now)
        .execute(conn)
        .await
        .map(|_| ())
}

/// A disk's free and total bytes (`app.ops_disk_latest`).
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct DiskSample {
    pub name: String,
    pub at: DateTime<Utc>,
    pub free_bytes: i64,
    pub total_bytes: i64,
}

/// Report a disk (`docker`, `scratch:<pool>`). The watchdog and the worker may call it.
pub async fn report_disk(
    conn: &mut PgConnection,
    name: &str,
    free_bytes: i64,
    total_bytes: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("select app.ops_disk_report($1, $2, $3)")
        .bind(name)
        .bind(free_bytes)
        .bind(total_bytes)
        .execute(conn)
        .await
        .map(|_| ())
}

/// When a check first reported (`None` before its first report).
pub async fn check_since(
    conn: &mut PgConnection,
    kind: &str,
) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    sqlx::query_scalar("select app.ops_check_since($1)")
        .bind(kind)
        .fetch_one(conn)
        .await
}

/// The newest sample of each disk from the last two hours (the watchdog).
pub async fn disk_latest(conn: &mut PgConnection) -> Result<Vec<DiskSample>, sqlx::Error> {
    sqlx::query_as(
        "select name, at, free_bytes, total_bytes from app.ops_disk_latest() order by name",
    )
    .fetch_all(conn)
    .await
}

/// Dead-letter jobs changed since `since`: how many, and the newest change.
pub async fn dead_jobs(
    conn: &mut PgConnection,
    since: DateTime<Utc>,
) -> Result<(i64, Option<DateTime<Utc>>), sqlx::Error> {
    sqlx::query_as("select n, newest from app.ops_dead_jobs($1)")
        .bind(since)
        .fetch_one(conn)
        .await
}

/// Sales jobs (`app.sales_jobs`) that went dead since `since`: how many, and the newest.
pub async fn dead_sales_jobs(
    conn: &mut PgConnection,
    since: DateTime<Utc>,
) -> Result<(i64, Option<DateTime<Utc>>), sqlx::Error> {
    sqlx::query_as("select n, newest from app.ops_dead_sales_jobs($1)")
        .bind(since)
        .fetch_one(conn)
        .await
}

/// What waits in one queue (`media_jobs`, `sales_jobs`, `notify_outbox`, `notify_sends`): how
/// many items are due and not picked up, and since when the oldest waits.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct QueueAge {
    pub queue: String,
    pub waiting: i64,
    pub oldest: Option<DateTime<Utc>>,
}

/// Every queue's [`QueueAge`] at `now` (one row each, also when nothing waits).
pub async fn queue_ages(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<Vec<QueueAge>, sqlx::Error> {
    sqlx::query_as("select queue, waiting, oldest from app.ops_queue_ages($1) order by queue")
        .bind(now)
        .fetch_all(conn)
        .await
}

/// The WAL archiver's state (`pg_stat_archiver`).
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct Archiver {
    /// `archive_mode` is on.
    pub enabled: bool,
    pub archived_count: i64,
    pub failed_count: i64,
    pub last_archived_at: Option<DateTime<Utc>>,
    pub last_failed_at: Option<DateTime<Utc>>,
}

pub async fn archiver(conn: &mut PgConnection) -> Result<Archiver, sqlx::Error> {
    sqlx::query_as(
        "select enabled, archived_count, failed_count, last_archived_at, last_failed_at \
         from app.ops_archiver()",
    )
    .fetch_one(conn)
    .await
}

/// The newest backup outcome of one kind (`dump`, `base`, `drill`) and the newest good one.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct BackupKind {
    pub kind: String,
    pub last_at: Option<DateTime<Utc>>,
    pub last_ok: Option<bool>,
    pub last_ok_at: Option<DateTime<Utc>>,
    pub last_bytes: Option<i64>,
}

/// `app.ops_backup_status()` (H8), for the watchdog.
pub async fn backup_status(conn: &mut PgConnection) -> Result<Vec<BackupKind>, sqlx::Error> {
    sqlx::query_as(
        "select kind, last_at, last_ok, last_ok_at, last_bytes from app.ops_backup_status() order by kind",
    )
    .fetch_all(conn)
    .await
}

/// An Admin alert the notifier has not sent yet.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct StuckAlert {
    pub id: Uuid,
    pub kind: String,
    pub title: String,
    pub at: DateTime<Utc>,
}

/// Alerts raised at least `older` before `now` that still wait for the notifier.
pub async fn stuck_alerts(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
    older: chrono::Duration,
) -> Result<Vec<StuckAlert>, sqlx::Error> {
    sqlx::query_as(
        "select id, kind, title, at from app.ops_stuck_alerts($1, make_interval(secs => $2))",
    )
    .bind(now)
    .bind(older.num_milliseconds() as f64 / 1000.0)
    .fetch_all(conn)
    .await
}

/// One person's sign-in lockout (H6): the person, the IST day, the count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInAlertRow {
    pub user_id: UserId,
    pub day: chrono::NaiveDate,
    pub failures: i32,
    pub at: DateTime<Utc>,
}

pub async fn sign_in_alerts_since(
    conn: &mut PgConnection,
    since: DateTime<Utc>,
) -> Result<Vec<SignInAlertRow>, sqlx::Error> {
    let rows: Vec<(Uuid, chrono::NaiveDate, i32, DateTime<Utc>)> =
        sqlx::query_as("select user_id, day, failures, at from app.ops_sign_in_alerts_since($1)")
            .bind(since)
            .fetch_all(conn)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(user_id, day, failures, at)| SignInAlertRow {
            user_id: UserId(user_id),
            day,
            failures,
            at,
        })
        .collect())
}

/// The System page's reads (`xp_app`, a studio person's context; the API checks
/// `settings.manage`). Empty for anyone else.
pub async fn system_checks(conn: &mut PgConnection) -> Result<Vec<CheckRow>, sqlx::Error> {
    sqlx::query_as("select kind, ok, since, checked_at, detail from app.ops_system_checks()")
        .fetch_all(conn)
        .await
}

pub async fn system_disk(conn: &mut PgConnection) -> Result<Vec<DiskSample>, sqlx::Error> {
    sqlx::query_as("select name, at, free_bytes, total_bytes from app.ops_system_disk()")
        .fetch_all(conn)
        .await
}

pub async fn system_backups(conn: &mut PgConnection) -> Result<Vec<BackupKind>, sqlx::Error> {
    sqlx::query_as(
        "select kind, last_at, last_ok, last_ok_at, last_bytes from app.ops_system_backups()",
    )
    .fetch_all(conn)
    .await
}

pub async fn system_archiver(conn: &mut PgConnection) -> Result<Option<Archiver>, sqlx::Error> {
    sqlx::query_as(
        "select enabled, archived_count, failed_count, last_archived_at, last_failed_at \
         from app.ops_system_archiver()",
    )
    .fetch_optional(conn)
    .await
}

/// How many test alerts (`ops.test_alert`) `user` sent after `since` (the System page's
/// limit). Studio context: audit rows are studio-read.
pub async fn test_alerts_since(
    conn: &mut PgConnection,
    user: UserId,
    since: DateTime<Utc>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.audit_events \
         where actor_user_id = $1 and action = 'ops.test_alert' and at > $2",
    )
    .bind(user.as_uuid())
    .bind(since)
    .fetch_one(conn)
    .await
}
