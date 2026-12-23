//! The sales job table (contract C4; runner in `api::sales_jobs`). Its own table, never the
//! media queue: see the foundation plan's rulings.

use chrono::{DateTime, Utc};
use domain::ids::StudioId;
use sqlx::PgConnection;
use uuid::Uuid;

/// Enqueue `kind` (`<lane>.<name>`) once per `idempotency_key` in the context's studio
/// (`studio` must be it). Returns whether a job was added: a key already used leaves the
/// existing job as it is and answers `false`.
pub async fn enqueue(
    conn: &mut PgConnection,
    studio: StudioId,
    kind: &str,
    payload: &serde_json::Value,
    idempotency_key: &str,
    run_after: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let context: Option<uuid::Uuid> = sqlx::query_scalar("select app.sales_studio_id()")
        .fetch_one(&mut *conn)
        .await?;
    if context != Some(studio.as_uuid()) {
        return Err(sqlx::Error::Protocol(
            "sales job enqueued outside its studio's context".into(),
        ));
    }
    sqlx::query_scalar("select app.sales_job_enqueue($1, $2, $3, $4)")
        .bind(kind)
        .bind(payload)
        .bind(idempotency_key)
        .bind(run_after)
        .fetch_one(conn)
        .await
}

/// As [`enqueue`], but adds nothing (and answers `false`) while a job of the same `kind` and
/// `payload` is queued or running: a recurring job that is still waiting or running is not
/// queued a second time (the mailbox check; audit of 23 Dec, A15).
pub async fn enqueue_unless_pending(
    conn: &mut PgConnection,
    studio: StudioId,
    kind: &str,
    payload: &serde_json::Value,
    idempotency_key: &str,
    run_after: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let context: Option<uuid::Uuid> = sqlx::query_scalar("select app.sales_studio_id()")
        .fetch_one(&mut *conn)
        .await?;
    if context != Some(studio.as_uuid()) {
        return Err(sqlx::Error::Protocol(
            "sales job enqueued outside its studio's context".into(),
        ));
    }
    sqlx::query_scalar("select app.sales_job_enqueue_unless_pending($1, $2, $3, $4)")
        .bind(kind)
        .bind(payload)
        .bind(idempotency_key)
        .bind(run_after)
        .fetch_one(conn)
        .await
}

/// Delete finished jobs: succeeded before `succeeded_before`, dead before `dead_before`.
pub async fn purge(
    conn: &mut PgConnection,
    succeeded_before: DateTime<Utc>,
    dead_before: DateTime<Utc>,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("select app.sales_job_purge($1, $2)")
        .bind(succeeded_before)
        .bind(dead_before)
        .fetch_one(conn)
        .await
}

/// A job handed to the runner.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ClaimedJob {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub kind: String,
    pub payload: serde_json::Value,
    /// Finished attempts before this run.
    pub attempts: i32,
    pub max_attempts: i32,
    pub lease_token: Uuid,
}

/// Claim one due job (or one whose lease expired), leased for `lease_secs`.
pub async fn claim(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
    lease_secs: i32,
) -> Result<Option<ClaimedJob>, sqlx::Error> {
    sqlx::query_as(
        "select id, studio_id, kind, payload, attempts, max_attempts, lease_token \
         from app.sales_job_claim($1, $2)",
    )
    .bind(now)
    .bind(lease_secs)
    .fetch_optional(conn)
    .await
}

/// Which jobs a claim may take: only `kinds` (`only`), or every kind but those.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lane<'a> {
    pub kinds: &'a [&'a str],
    pub only: bool,
}

/// [`claim`] within a lane.
pub async fn claim_lane(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
    lease_secs: i32,
    lane: Lane<'_>,
) -> Result<Option<ClaimedJob>, sqlx::Error> {
    sqlx::query_as(
        "select id, studio_id, kind, payload, attempts, max_attempts, lease_token \
         from app.sales_job_claim_lane($1, $2, $3, $4)",
    )
    .bind(now)
    .bind(lease_secs)
    .bind(lane.kinds)
    .bind(lane.only)
    .fetch_optional(conn)
    .await
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Succeeded,
    /// Try again at the given time (or go dead once out of attempts).
    Retry {
        error: String,
        at: DateTime<Utc>,
    },
    Dead {
        error: String,
    },
}

/// Finish a claimed job, fenced by its lease token. Returns the job's new status (`succeeded`,
/// `queued`, `dead`), or `None` when the lease was lost to another runner.
pub async fn finish(
    conn: &mut PgConnection,
    job: &ClaimedJob,
    outcome: &Outcome,
    now: DateTime<Utc>,
) -> Result<Option<String>, sqlx::Error> {
    let (name, error, at) = match outcome {
        Outcome::Succeeded => ("succeeded", None, None),
        Outcome::Retry { error, at } => ("retry", Some(error.as_str()), Some(*at)),
        Outcome::Dead { error } => ("dead", Some(error.as_str()), None),
    };
    sqlx::query_scalar("select app.sales_job_finish($1, $2, $3, $4, $5, $6)")
        .bind(job.id)
        .bind(job.lease_token)
        .bind(name)
        .bind(error)
        .bind(at)
        .bind(now)
        .fetch_one(conn)
        .await
}

/// What a job handler is given (`api::sales_jobs::Handler`).
#[derive(Debug, Clone, PartialEq)]
pub struct JobCtx {
    pub id: Uuid,
    /// `<lane>.<name>`.
    pub kind: String,
    pub studio: StudioId,
    pub payload: serde_json::Value,
    /// 1 for the first run.
    pub attempt: i32,
    /// The runner's clock when the job was claimed.
    pub now: DateTime<Utc>,
}
