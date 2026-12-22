//! The sales job runner (foundation Task 3): a small pool inside the API process over
//! `app.sales_jobs`, never the media queue. Each lane registers its handlers, and its recurring
//! jobs, in its own file (`day`, `calls`, `whatsapp`, `google`, `imports`, `apollo`, `lead`, `reminders`); kinds are
//! `<lane>.<name>`.
//!
//! - [`run`] loops for the life of the process with [`CONCURRENCY`] slots: a slot is filled as
//!   soon as it frees (a slow job never holds up the other slot), woken early by
//!   `pg_notify('sales_jobs')`, otherwise looking every 2 s.
//! - A job runs at most 5 minutes; a panic (even before its future starts) or a timeout counts
//!   as a retry. Retries back off 30 s, 2 min, 8 min, counted from the end of the failed run;
//!   the fourth failure is dead.
//! - Claims use `for update skip locked` and a lease, so two API instances (a rolling update)
//!   never run one job at the same time; a job whose instance died is claimed again once its
//!   lease expires, and goes dead if that was its last attempt.
//! - Recurring jobs ([`Periodic`]): each lane lists them in its `periodic()`; the runner makes
//!   sure one job exists per period (key `periodic:<kind>:<period number>`), at start and every
//!   minute. A period whose job died does not stop the next one.
//! - Finished jobs are deleted after 7 days (succeeded) or 30 days (dead), checked hourly.

pub mod apollo;
pub mod calls;
pub mod day;
pub mod google;
pub mod imports;
pub mod lead;
pub mod reminders;
pub mod whatsapp;

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use db::sales::jobs::{self, ClaimedJob, JobCtx, Outcome};
use domain::ids::StudioId;
use tokio::task::JoinSet;

use crate::AppState;

/// Why a job did not succeed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobError {
    /// Try again later (back-off), until out of attempts.
    Retry(String),
    /// Never try again.
    Dead(String),
}

/// A boxed, sendable future (what a handler returns).
pub type BoxFuture<T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'static>>;

/// A job handler: `fn(state, ctx) -> future`. Plain functions, so every lane's list is static.
pub type Handler = fn(AppState, JobCtx) -> BoxFuture<Result<(), JobError>>;

/// A recurring job: one job of `kind` per `every`, run at the start of its period. The job's
/// payload is `{}`; the handler decides what is due (per rep, per time zone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Periodic {
    pub kind: &'static str,
    pub every: chrono::Duration,
}

/// How long one job may run.
pub const JOB_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// The lease: the timeout plus a margin, so a live run never loses its lease.
pub const LEASE_SECS: i32 = 6 * 60;
/// Jobs run at once by one API instance.
pub const CONCURRENCY: usize = 2;
const IDLE: Duration = Duration::from_secs(2);

/// Every lane's handlers.
pub fn handlers() -> Vec<(&'static str, Handler)> {
    let mut all = Vec::new();
    all.extend(day::handlers());
    all.extend(calls::handlers());
    all.extend(whatsapp::handlers());
    all.extend(google::handlers());
    all.extend(imports::handlers());
    all.extend(apollo::handlers());
    all.extend(lead::handlers());
    all.extend(reminders::handlers());
    all
}

/// Every lane's recurring jobs.
pub fn periodic() -> Vec<Periodic> {
    let mut all = Vec::new();
    all.extend(day::periodic());
    all.extend(calls::periodic());
    all.extend(whatsapp::periodic());
    all.extend(google::periodic());
    all.extend(imports::periodic());
    all.extend(apollo::periodic());
    all.extend(lead::periodic());
    all.extend(reminders::periodic());
    all
}

/// The wait before the next try after `failed` failed attempts (1-based).
pub fn backoff(failed: i32) -> chrono::Duration {
    match failed {
        ..=1 => chrono::Duration::seconds(30),
        2 => chrono::Duration::minutes(2),
        _ => chrono::Duration::minutes(8),
    }
}

/// What a test build (feature `test-endpoints`) holds while the runner claims, runs and records
/// a job, and while it ensures recurring jobs and purges: `crate::test_support::while_no_seed`,
/// so the browser tests' seed never wipes the database under a job (a job writing during the
/// wipe deadlocked with it, and the seed answered 500). Any other build holds nothing and
/// never waits: this is an empty value.
#[cfg(feature = "test-endpoints")]
type NoSeed = tokio::sync::RwLockReadGuard<'static, ()>;
#[cfg(not(feature = "test-endpoints"))]
struct NoSeed;

async fn while_no_seed() -> NoSeed {
    #[cfg(feature = "test-endpoints")]
    return crate::test_support::while_no_seed().await;
    #[cfg(not(feature = "test-endpoints"))]
    NoSeed
}

/// The running jobs of one API instance, at most `max` at a time.
pub struct Pool {
    running: JoinSet<()>,
    max: usize,
}

impl Pool {
    pub fn new(max: usize) -> Self {
        Pool {
            running: JoinSet::new(),
            max: max.max(1),
        }
    }

    /// Jobs running now.
    pub fn busy(&self) -> usize {
        self.running.len()
    }

    /// Forget the runs that finished, then claim and start due jobs until every slot is busy or
    /// none is due. Returns how many started.
    pub async fn fill(
        &mut self,
        state: &AppState,
        handlers: &Arc<Vec<(&'static str, Handler)>>,
    ) -> usize {
        while self.running.try_join_next().is_some() {}
        let mut started = 0;
        while self.running.len() < self.max {
            // Held from the claim to the recorded outcome (test builds only; see `NoSeed`).
            let hold = while_no_seed().await;
            let now = state.clock.now();
            let job = match claim(state, now).await {
                Ok(Some(job)) => job,
                Ok(None) => break,
                Err(e) => {
                    tracing::error!("sales jobs: claim failed: {e}");
                    break;
                }
            };
            let handler = handlers
                .iter()
                .find(|(kind, _)| *kind == job.kind)
                .map(|(_, h)| *h);
            let state = state.clone();
            self.running.spawn(async move {
                let _hold = hold;
                let outcome = execute(&state, &job, handler, now).await;
                let finished_at = state.clock.now();
                if let Err(e) = finish(&state, &job, &outcome, finished_at).await {
                    tracing::error!(kind = %job.kind, "sales jobs: could not record the outcome: {e}");
                }
            });
            started += 1;
        }
        started
    }

    /// Wait until one running job finishes (at once when none runs).
    pub async fn wait_one(&mut self) {
        let _ = self.running.join_next().await;
    }

    /// Wait until every running job finishes.
    pub async fn wait_all(&mut self) {
        while self.running.join_next().await.is_some() {}
    }
}

/// Run sales jobs until the process stops.
pub async fn run(state: AppState) {
    let handlers = Arc::new(handlers());
    let recurring = periodic();
    let mut pool = Pool::new(CONCURRENCY);
    let mut listener = match sqlx::postgres::PgListener::connect_with(&state.db).await {
        Ok(mut l) => match l.listen("sales_jobs").await {
            Ok(()) => Some(l),
            Err(e) => {
                tracing::warn!("sales jobs: no wake-ups ({e}); looking every 2 s");
                None
            }
        },
        Err(e) => {
            tracing::warn!("sales jobs: no wake-ups ({e}); looking every 2 s");
            None
        }
    };
    let mut last_ensure: Option<DateTime<Utc>> = None;
    let mut last_purge: Option<DateTime<Utc>> = None;
    loop {
        let now = state.clock.now();
        {
            // Let go before `fill`, which holds it per job (test builds only; see `NoSeed`).
            let _hold = while_no_seed().await;
            if last_ensure.is_none_or(|t| now - t >= chrono::Duration::minutes(1)) {
                if let Err(e) = ensure_periodic(&state, &recurring, now).await {
                    tracing::error!("sales jobs: recurring jobs not ensured: {e}");
                }
                last_ensure = Some(now);
            }
            if last_purge.is_none_or(|t| now - t >= chrono::Duration::hours(1)) {
                if let Err(e) = purge(&state, now).await {
                    tracing::error!("sales jobs: purge failed: {e}");
                }
                last_purge = Some(now);
            }
        }
        pool.fill(&state, &handlers).await;
        if pool.busy() >= CONCURRENCY {
            pool.wait_one().await;
            continue;
        }
        // A free slot and nothing due: wake on a new job, a finished one, or after 2 s.
        let wake = async {
            match listener.as_mut() {
                Some(l) => {
                    let _ = tokio::time::timeout(IDLE, l.recv()).await;
                }
                None => tokio::time::sleep(IDLE).await,
            }
        };
        if pool.busy() > 0 {
            tokio::select! {
                _ = pool.wait_one() => {}
                _ = wake => {}
            }
        } else {
            wake.await;
        }
    }
}

/// Claim and run up to `concurrency` due jobs, wait for them all, and record each outcome.
/// Returns how many ran. Tests call this directly.
pub async fn run_once(
    state: &AppState,
    handlers: &[(&'static str, Handler)],
    concurrency: usize,
) -> usize {
    let handlers = Arc::new(handlers.to_vec());
    let mut pool = Pool::new(concurrency);
    let ran = pool.fill(state, &handlers).await;
    pool.wait_all().await;
    ran
}

/// Make sure each recurring job has its job for the period that contains `now` (in the single
/// studio, through the system context). Idempotent.
pub async fn ensure_periodic(
    state: &AppState,
    recurring: &[Periodic],
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if recurring.is_empty() {
        return Ok(());
    }
    let studio: Option<uuid::Uuid> = sqlx::query_scalar("select app.auth_single_studio_id()")
        .fetch_one(&state.db)
        .await
        .ok()
        .flatten();
    let Some(studio) = studio.map(StudioId) else {
        return Ok(());
    };
    db::sales::with_system(&state.db, studio, async |c| {
        for p in recurring {
            let every = p.every.num_seconds().max(60);
            let period = now.timestamp().div_euclid(every);
            let start = DateTime::<Utc>::from_timestamp(period * every, 0).unwrap_or(now);
            let key = format!("periodic:{}:{period}", p.kind);
            jobs::enqueue(c, studio, p.kind, &serde_json::json!({}), &key, start).await?;
        }
        Ok::<_, sqlx::Error>(())
    })
    .await
}

/// Delete succeeded jobs older than 7 days and dead ones older than 30 days. Returns how many.
pub async fn purge(state: &AppState, now: DateTime<Utc>) -> Result<i32, sqlx::Error> {
    let mut tx = state.db.begin().await?;
    let n = jobs::purge(
        &mut tx,
        now - chrono::Duration::days(7),
        now - chrono::Duration::days(30),
    )
    .await?;
    // The sales tables' bulk edits are kept a day, for Undo.
    let edits = db::sales::table::bulk::purge_expired(&mut tx, now).await?;
    tx.commit().await?;
    Ok(n + edits)
}

async fn claim(state: &AppState, now: DateTime<Utc>) -> Result<Option<ClaimedJob>, sqlx::Error> {
    let mut tx = state.db.begin().await?;
    let job = jobs::claim(&mut tx, now, LEASE_SECS).await?;
    tx.commit().await?;
    Ok(job)
}

async fn finish(
    state: &AppState,
    job: &ClaimedJob,
    outcome: &Outcome,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let mut tx = state.db.begin().await?;
    let status = jobs::finish(&mut tx, job, outcome, now).await?;
    tx.commit().await?;
    match status.as_deref() {
        None => tracing::warn!(kind = %job.kind, "sales jobs: lease lost before the end"),
        Some("dead") => tracing::error!(kind = %job.kind, id = %job.id, "sales job is dead"),
        _ => {}
    }
    Ok(())
}

/// Run one job's handler in a task of its own (any panic, even before its future starts, is
/// caught), bounded by [`JOB_TIMEOUT`]. Retries are timed from the end of the run.
async fn execute(
    state: &AppState,
    job: &ClaimedJob,
    handler: Option<Handler>,
    now: DateTime<Utc>,
) -> Outcome {
    let Some(handler) = handler else {
        return Outcome::Dead {
            error: format!("unknown job kind {}", job.kind),
        };
    };
    let ctx = JobCtx {
        id: job.id,
        kind: job.kind.clone(),
        studio: StudioId(job.studio_id),
        payload: job.payload.clone(),
        attempt: job.attempts + 1,
        now,
    };
    let run_state = state.clone();
    let mut task = JoinSet::new();
    task.spawn(async move { tokio::time::timeout(JOB_TIMEOUT, handler(run_state, ctx)).await });
    let result = task.join_next().await;
    let retry_at = state.clock.now() + backoff(job.attempts + 1);
    let retry = |error: String| Outcome::Retry {
        error,
        at: retry_at,
    };
    match result {
        Some(Ok(Ok(Ok(())))) => Outcome::Succeeded,
        Some(Ok(Ok(Err(JobError::Dead(error))))) => Outcome::Dead { error },
        Some(Ok(Ok(Err(JobError::Retry(error))))) => retry(error),
        Some(Ok(Err(_elapsed))) => retry("timed out after 5 minutes".into()),
        Some(Err(join)) => retry(format!("the job ended early: {join}")),
        None => retry("the job did not run".into()),
    }
}
