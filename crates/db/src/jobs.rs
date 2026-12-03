//! The durable job queue (`app.jobs`, migration 0016).
//!
//! - [`enqueue`] (request side as `xp_app` inside `with_user`, or the worker for maintenance
//!   kinds): idempotent per `(studio, idempotency_key)`.
//! - [`claim`] / [`heartbeat`] / [`lock_fenced`] / [`succeed`] / [`fail`] / [`release`] /
//!   [`defer`] / [`reap_expired`]: the worker (`xp_worker`). Every write after a claim needs the
//!   claim's `lease_token` while the job is still `running` (fencing); a write with a stale
//!   token changes nothing and reports it.
//! - [`list_for_admin`] / [`replay`]: the admin jobs page (`xp_app`, capability checked in code).
//!
//! All times come from the caller's injected clock.

use std::time::Duration;

use chrono::{DateTime, Utc};
use domain::ids::{JobId, StudioId};
use domain::media::{FailureClass, JobKind, backoff};
use serde_json::Value;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

/// Most bytes of failure detail kept in `last_error` (after the code).
pub const MAX_ERROR_DETAIL: usize = 2048;
/// Most bytes of the failure code.
const MAX_ERROR_CODE: usize = 64;

/// A job to enqueue.
#[derive(Debug, Clone)]
pub struct NewJob<'a> {
    pub kind: JobKind,
    pub payload: Value,
    /// Unique per studio, e.g. `process:{file_id}:1`. A repeat returns the existing job.
    pub idempotency_key: &'a str,
    /// Lower runs first (default 100).
    pub priority: i16,
    pub run_after: DateTime<Utc>,
}

/// A job the caller now holds a lease on.
#[derive(Debug, Clone)]
pub struct Claimed {
    pub id: JobId,
    pub kind: JobKind,
    pub payload: Value,
    /// The number of this run among the counted ones (1 for the first).
    pub attempt: i32,
    pub lease_token: Uuid,
}

/// What [`fail`] did with the job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobOutcome {
    /// Transient failure: queued again, due at `run_after`.
    Retrying { run_after: DateTime<Utc> },
    /// Permanent failure: stopped, shown to the studio.
    Failed,
    /// Transient failure on the last allowed attempt: in the dead letter.
    Dead,
    /// The token no longer holds the lease (reaped or finished): nothing was written.
    LeaseLost,
}

/// A job as the admin list shows it.
#[derive(Debug, Clone)]
pub struct JobRow {
    pub id: JobId,
    pub kind: JobKind,
    pub status: String,
    pub priority: i16,
    pub attempts: i32,
    pub max_attempts: i32,
    pub run_after: DateTime<Utc>,
    pub last_error: Option<String>,
    pub payload: Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

fn kind_from_db(key: &str) -> Result<JobKind, sqlx::Error> {
    JobKind::from_key(key)
        .ok_or_else(|| sqlx::Error::Decode(format!("unknown job kind {key:?}").into()))
}

fn add(now: DateTime<Utc>, by: Duration) -> Result<DateTime<Utc>, sqlx::Error> {
    chrono::Duration::from_std(by)
        .ok()
        .and_then(|d| now.checked_add_signed(d))
        .ok_or_else(|| sqlx::Error::Protocol("duration out of range".into()))
}

/// Enqueue `job` in `studio`; on an existing `(studio, idempotency_key)` return that job's id
/// and change nothing.
///
/// As `xp_app` (inside `with_user`) only the five pipeline kinds in the context user's own
/// studio are accepted; as `xp_worker` only maintenance kinds. Anything else is refused by
/// row-level security (SQLSTATE `42501`).
pub async fn enqueue(
    conn: &mut PgConnection,
    studio: StudioId,
    job: &NewJob<'_>,
    now: DateTime<Utc>,
) -> Result<JobId, sqlx::Error> {
    let id = JobId::new();
    let max_attempts = i32::try_from(job.kind.max_attempts()).unwrap_or(i32::MAX);
    if is_pipeline(job.kind) {
        // Request side: through the definer function, so clients (who cannot read jobs) get
        // the existing id on a repeat; it refuses without a context user in `studio`.
        let got: Option<Uuid> =
            sqlx::query_scalar("select app.job_enqueue($1, $2, $3, $4, $5, $6, $7, $8, $9)")
                .bind(id.as_uuid())
                .bind(studio.as_uuid())
                .bind(job.kind.key())
                .bind(&job.payload)
                .bind(job.idempotency_key)
                .bind(job.priority)
                .bind(job.run_after)
                .bind(max_attempts)
                .bind(now)
                .fetch_one(&mut *conn)
                .await?;
        return got.map(JobId).ok_or(sqlx::Error::RowNotFound);
    }
    // Maintenance kinds: the worker inserts directly (row-level security admits only these
    // kinds for xp_worker and none for xp_app).
    let inserted = sqlx::query(
        "insert into app.jobs \
         (id, studio_id, kind, payload, idempotency_key, priority, status, run_after, \
          attempts, max_attempts, created_at, updated_at) \
         values ($1, $2, $3, $4, $5, $6, 'queued', $7, 0, $8, $9, $9) \
         on conflict (studio_id, idempotency_key) do nothing",
    )
    .bind(id.as_uuid())
    .bind(studio.as_uuid())
    .bind(job.kind.key())
    .bind(&job.payload)
    .bind(job.idempotency_key)
    .bind(job.priority)
    .bind(job.run_after)
    .bind(max_attempts)
    .bind(now)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if inserted == 1 {
        return Ok(id);
    }
    let existing: Uuid =
        sqlx::query_scalar("select id from app.jobs where studio_id = $1 and idempotency_key = $2")
            .bind(studio.as_uuid())
            .bind(job.idempotency_key)
            .fetch_one(&mut *conn)
            .await?;
    Ok(JobId(existing))
}

/// The per-file processing kinds the request side enqueues (everything else is maintenance,
/// enqueued by the worker).
fn is_pipeline(kind: JobKind) -> bool {
    matches!(
        kind,
        JobKind::ProcessVideo
            | JobKind::ProcessImage
            | JobKind::ProcessModel
            | JobKind::ProcessFinal
            | JobKind::ProcessBrief
    )
}

/// Priority points a due job gains per hour of waiting (lower runs first), so a long queue of
/// quick jobs cannot starve a slow one for ever (small-server: one general worker, one job at a
/// time).
pub const AGEING_POINTS_PER_HOUR: i32 = 10;

/// SQL for the ageing priority of a job: `priority` less [`AGEING_POINTS_PER_HOUR`] for every
/// hour since it was due at `run_after`, as of `now` (a SQL expression such as `$1` or `now()`).
/// The claim order and the "waiting in line" count both use it, so they agree.
pub fn aged_priority_sql(priority: &str, run_after: &str, now: &str) -> String {
    format!(
        "({priority}::float8 - {AGEING_POINTS_PER_HOUR}.0 * \
         greatest(extract(epoch from ({now} - {run_after})), 0) / 3600.0)"
    )
}

/// Claim the next due job of one of `kinds` (lowest aged priority value, then earliest
/// `run_after`), skipping jobs other claimers hold locked. Takes a fresh lease for `lease`.
pub async fn claim(
    pool: &PgPool,
    kinds: &[JobKind],
    owner: &str,
    lease: Duration,
    now: DateTime<Utc>,
) -> Result<Option<Claimed>, sqlx::Error> {
    if kinds.is_empty() {
        return Ok(None);
    }
    let keys: Vec<&str> = kinds.iter().map(|k| k.key()).collect();
    let expires = add(now, lease)?;
    // Still one indexed query (`jobs_claim_idx` finds the due queued rows; the queue is short):
    // the order is the priority less its ageing ([`aged_priority_sql`] with `$1` as now).
    let aged = aged_priority_sql("priority", "run_after", "$1");
    let row: Option<(Uuid, String, Value, i32, Uuid)> = sqlx::query_as(&format!(
        "with next as ( \
             select id from app.jobs \
             where status = 'queued' and run_after <= $1 and kind = any($2) \
             order by {aged}, run_after, id \
             limit 1 \
             for update skip locked \
         ) \
         update app.jobs j \
         set status = 'running', lease_token = gen_random_uuid(), lease_owner = left($3, 200), \
             lease_expires_at = $4, finished_at = null, updated_at = $1 \
         from next where j.id = next.id \
         returning j.id, j.kind, j.payload, j.attempts + 1, j.lease_token"
    ))
    .bind(now)
    .bind(&keys)
    .bind(owner)
    .bind(expires)
    .fetch_optional(pool)
    .await?;
    row.map(|(id, kind, payload, attempt, lease_token)| {
        Ok(Claimed {
            id: JobId(id),
            kind: kind_from_db(&kind)?,
            payload,
            attempt,
            lease_token,
        })
    })
    .transpose()
}

/// Extend the lease to `now + lease`. `false` means the lease is lost: stop working.
pub async fn heartbeat(
    pool: &PgPool,
    id: JobId,
    token: Uuid,
    lease: Duration,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let expires = add(now, lease)?;
    let n = sqlx::query(
        "update app.jobs set lease_expires_at = $3, updated_at = $4 \
         where id = $1 and lease_token = $2 and status = 'running'",
    )
    .bind(id.as_uuid())
    .bind(token)
    .bind(expires)
    .bind(now)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n == 1)
}

/// Inside the worker's result transaction, before any result is written (Concurrency rule 5):
/// lock the job row and check that `token` still holds the lease. `false`: roll back and
/// queue the new objects for garbage collection.
pub async fn lock_fenced(
    conn: &mut PgConnection,
    id: JobId,
    token: Uuid,
) -> Result<bool, sqlx::Error> {
    let row: Option<i32> = sqlx::query_scalar(
        "select 1 from app.jobs where id = $1 and lease_token = $2 and status = 'running' \
         for update",
    )
    .bind(id.as_uuid())
    .bind(token)
    .fetch_optional(conn)
    .await?;
    Ok(row.is_some())
}

/// Mark the job succeeded (normally in the same transaction as [`lock_fenced`]).
pub async fn succeed(
    conn: &mut PgConnection,
    id: JobId,
    token: Uuid,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let n = sqlx::query(
        "update app.jobs \
         set status = 'succeeded', lease_token = null, lease_owner = null, \
             lease_expires_at = null, finished_at = $3, updated_at = $3 \
         where id = $1 and lease_token = $2 and status = 'running'",
    )
    .bind(id.as_uuid())
    .bind(token)
    .bind(now)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(n == 1)
}

/// Record a failed run. Transient: back off (`jitter` in 0..1) and retry, or go `dead` after
/// the kind's last attempt. Permanent: `failed` at once. The run counts as an attempt.
#[allow(clippy::too_many_arguments)]
pub async fn fail(
    pool: &PgPool,
    id: JobId,
    token: Uuid,
    code: &str,
    detail: &str,
    class: FailureClass,
    now: DateTime<Utc>,
    jitter: f64,
) -> Result<JobOutcome, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let row: Option<(i32, i32, String, Option<String>)> = sqlx::query_as(
        "select attempts, max_attempts, kind, payload->>'file_id' from app.jobs \
         where id = $1 and lease_token = $2 and status = 'running' for update",
    )
    .bind(id.as_uuid())
    .bind(token)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((attempts, max_attempts, kind, file_id)) = row else {
        return Ok(JobOutcome::LeaseLost);
    };
    let attempts = attempts.saturating_add(1);
    let outcome = match class {
        FailureClass::Permanent => JobOutcome::Failed,
        FailureClass::Transient if attempts >= max_attempts => JobOutcome::Dead,
        FailureClass::Transient => {
            let delay = backoff(u32::try_from(attempts).unwrap_or(u32::MAX), jitter);
            JobOutcome::Retrying {
                run_after: add(now, delay)?,
            }
        }
    };
    let (status, run_after, finished_at) = match outcome {
        JobOutcome::Retrying { run_after } => ("queued", Some(run_after), None),
        JobOutcome::Failed => ("failed", None, Some(now)),
        JobOutcome::Dead | JobOutcome::LeaseLost => ("dead", None, Some(now)),
    };
    sqlx::query(
        "update app.jobs \
         set status = $2, attempts = $3, run_after = coalesce($4, run_after), \
             last_error = $5, lease_token = null, lease_owner = null, lease_expires_at = null, \
             finished_at = $6, updated_at = $7 \
         where id = $1",
    )
    .bind(id.as_uuid())
    .bind(status)
    .bind(attempts)
    .bind(run_after)
    .bind(error_text(code, detail))
    .bind(finished_at)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    // MEDIA-8: a 3D poster that could not be made is shown on the file, not only in the job list.
    if kind == JobKind::RenderModelPoster.key()
        && matches!(outcome, JobOutcome::Failed | JobOutcome::Dead)
        && let Some(file) = file_id.and_then(|f| f.parse::<Uuid>().ok())
    {
        sqlx::query(
            "update app.files \
             set flags = array(select distinct x from unnest(flags || 'poster_failed'::text) x \
                               order by x) \
             where id = $1 and not ('poster_failed' = any(flags))",
        )
        .bind(file)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(outcome)
}

/// Which of `ids` are running with a lease that has not expired (RACE-4: a scratch
/// reservation whose job is not among them has no owner any more).
pub async fn live_leases(
    pool: &PgPool,
    ids: &[Uuid],
    now: DateTime<Utc>,
) -> Result<std::collections::HashSet<Uuid>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(Default::default());
    }
    let live: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.jobs          where id = any($1) and status = 'running' and lease_expires_at > $2",
    )
    .bind(ids)
    .bind(now)
    .fetch_all(pool)
    .await?;
    Ok(live.into_iter().collect())
}

/// Graceful shutdown: give the job back (`queued`, due now) without counting the attempt.
/// A stale token changes nothing.
pub async fn release(
    pool: &PgPool,
    id: JobId,
    token: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    requeue_uncounted(pool, id, token, now, now).await
}

/// Not enough scratch space: put the job back, due in `by`, without counting the attempt.
pub async fn defer(
    pool: &PgPool,
    id: JobId,
    token: Uuid,
    by: Duration,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let due = add(now, by)?;
    requeue_uncounted(pool, id, token, due, now).await
}

async fn requeue_uncounted(
    pool: &PgPool,
    id: JobId,
    token: Uuid,
    run_after: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.jobs \
         set status = 'queued', run_after = $3, lease_token = null, lease_owner = null, \
             lease_expires_at = null, updated_at = $4 \
         where id = $1 and lease_token = $2 and status = 'running'",
    )
    .bind(id.as_uuid())
    .bind(token)
    .bind(run_after)
    .bind(now)
    .execute(pool)
    .await?;
    Ok(())
}

/// Requeue every `running` job whose lease ended before `now` (the attempt counts; on the last
/// allowed attempt the job goes `dead`). Rows a committing worker holds locked are skipped.
/// Returns how many jobs were reaped.
pub async fn reap_expired(pool: &PgPool, now: DateTime<Utc>) -> Result<u64, sqlx::Error> {
    let n = sqlx::query(
        "update app.jobs j \
         set attempts = j.attempts + 1, \
             status = case when j.attempts + 1 >= j.max_attempts then 'dead' else 'queued' end, \
             run_after = $1, \
             last_error = 'lease_expired: the worker stopped renewing its lease', \
             lease_token = null, lease_owner = null, lease_expires_at = null, \
             finished_at = case when j.attempts + 1 >= j.max_attempts then $1 end, \
             updated_at = $1 \
         where j.id in ( \
             select id from app.jobs \
             where status = 'running' and lease_expires_at < $1 \
             for update skip locked)",
    )
    .bind(now)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n)
}

/// Jobs of the caller's studio with one of `status`, most recently changed first. Runs under
/// the caller's RLS context (studio users only; the capability is checked by the route).
pub async fn list_for_admin(
    conn: &mut PgConnection,
    status: &[&str],
    limit: i64,
) -> Result<Vec<JobRow>, sqlx::Error> {
    type Row = (
        Uuid,
        String,
        String,
        i16,
        i32,
        i32,
        DateTime<Utc>,
        Option<String>,
        Value,
        DateTime<Utc>,
        DateTime<Utc>,
        Option<DateTime<Utc>>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "select id, kind, status, priority, attempts, max_attempts, run_after, last_error, \
                payload, created_at, updated_at, finished_at \
         from app.jobs where status = any($1) \
         order by updated_at desc, id desc limit $2",
    )
    .bind(status)
    .bind(limit.clamp(0, 500))
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(JobRow {
                id: JobId(r.0),
                kind: kind_from_db(&r.1)?,
                status: r.2,
                priority: r.3,
                attempts: r.4,
                max_attempts: r.5,
                run_after: r.6,
                last_error: r.7,
                payload: r.8,
                created_at: r.9,
                updated_at: r.10,
                finished_at: r.11,
            })
        })
        .collect()
}

/// Put a `dead` or `failed` job back in the queue with its attempts reset. `false` when the
/// job is not visible to the caller or not in one of those states. The previous `last_error`
/// is kept for the record until the next run overwrites it.
pub async fn replay(
    conn: &mut PgConnection,
    id: JobId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let n = sqlx::query(
        "update app.jobs set status = 'queued', attempts = 0, run_after = $2, updated_at = $2 \
         where id = $1 and status in ('dead', 'failed')",
    )
    .bind(id.as_uuid())
    .bind(now)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(n == 1)
}

/// `code: detail` for `last_error`: the code cut to 64 bytes, the detail scrubbed of signed-URL
/// query strings and cut to [`MAX_ERROR_DETAIL`] bytes.
pub(crate) fn error_text(code: &str, detail: &str) -> String {
    let code = truncate(code.trim(), MAX_ERROR_CODE);
    let detail = scrub(detail);
    let detail = truncate(detail.trim(), MAX_ERROR_DETAIL);
    if detail.is_empty() {
        code.to_string()
    } else {
        format!("{code}: {detail}")
    }
}

fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Replace the query string of every whitespace-separated token that carries an AWS SigV4
/// parameter (`X-Amz-…`, any case), and any bare such token, so no signature or credential is
/// ever stored.
fn scrub(detail: &str) -> String {
    let mut out = String::with_capacity(detail.len());
    let mut rest = detail;
    while !rest.is_empty() {
        let ws = rest
            .find(|c: char| !c.is_whitespace())
            .unwrap_or(rest.len());
        out.push_str(&rest[..ws]);
        rest = &rest[ws..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let token = &rest[..end];
        if token.to_ascii_lowercase().contains("x-amz-") {
            match token.find('?') {
                Some(q) => {
                    out.push_str(&token[..q]);
                    out.push_str("?[redacted]");
                }
                None => out.push_str("[redacted]"),
            }
        } else {
            out.push_str(token);
        }
        rest = &rest[end..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrub_removes_signed_query_strings() {
        let s = scrub(
            "GET https://b2.example/k?X-Amz-Algorithm=A&X-Amz-Signature=deadbeef failed (503)",
        );
        assert_eq!(s, "GET https://b2.example/k?[redacted] failed (503)");
        assert_eq!(scrub("token x-amz-credential=KEY/2026"), "token [redacted]");
        assert_eq!(scrub("plain  text\nkept"), "plain  text\nkept");
    }

    #[test]
    fn error_text_caps_lengths_on_char_boundaries() {
        let long = "é".repeat(5000);
        let t = error_text("processing_failed", &long);
        assert!(t.starts_with("processing_failed: "));
        assert!(t.len() <= "processing_failed: ".len() + MAX_ERROR_DETAIL);
        assert_eq!(error_text("corrupt", "  "), "corrupt");
        assert_eq!(error_text(&"c".repeat(100), "").len(), MAX_ERROR_CODE);
    }
}
