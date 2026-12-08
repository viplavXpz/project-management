//! The sales job runner (foundation Task 3): a small pool inside the API process over
//! `app.sales_jobs`, never the media queue. Each lane registers its handlers in its own file
//! (`day`, `calls`, `whatsapp`, `google`, `imports`, `lead`); kinds are `<lane>.<name>`.
//!
//! - [`run`] loops for the life of the process: claims up to two jobs at a time, wakes early on
//!   `pg_notify('sales_jobs')` and otherwise looks every 2 s.
//! - A job runs at most 5 minutes; a panic or a timeout counts as a retry.
//! - Retries back off 30 s, 2 min, 8 min; the fourth failure is dead.
//! - Claims use `for update skip locked` and a lease, so two API instances (a rolling update)
//!   never run one job at the same time; a job whose instance died is claimed again once its
//!   lease expires.

pub mod calls;
pub mod day;
pub mod google;
pub mod imports;
pub mod lead;
pub mod whatsapp;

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
    all.extend(lead::handlers());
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

/// Run sales jobs until the process stops.
pub async fn run(state: AppState) {
    let handlers = handlers();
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
    loop {
        let ran = run_once(&state, &handlers, CONCURRENCY).await;
        if ran > 0 {
            continue;
        }
        match listener.as_mut() {
            Some(l) => {
                let _ = tokio::time::timeout(IDLE, l.recv()).await;
            }
            None => tokio::time::sleep(IDLE).await,
        }
    }
}

/// Claim and run up to `concurrency` due jobs, wait for them, and record each outcome.
/// Returns how many ran. Tests call this directly.
pub async fn run_once(
    state: &AppState,
    handlers: &[(&'static str, Handler)],
    concurrency: usize,
) -> usize {
    let now = state.clock.now();
    let mut claimed = Vec::new();
    for _ in 0..concurrency.max(1) {
        match claim(state, now).await {
            Ok(Some(job)) => claimed.push(job),
            Ok(None) => break,
            Err(e) => {
                tracing::error!("sales jobs: claim failed: {e}");
                break;
            }
        }
    }
    let ran = claimed.len();
    let mut set = JoinSet::new();
    for job in claimed {
        let handler = handlers
            .iter()
            .find(|(kind, _)| *kind == job.kind)
            .map(|(_, h)| *h);
        let state = state.clone();
        set.spawn(async move {
            let outcome = execute(&state, &job, handler, now).await;
            let finished_at = state.clock.now();
            if let Err(e) = finish(&state, &job, &outcome, finished_at).await {
                tracing::error!(kind = %job.kind, "sales jobs: could not record the outcome: {e}");
            }
        });
    }
    while set.join_next().await.is_some() {}
    ran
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

/// Run one job's handler in a task of its own (a panic is caught), bounded by [`JOB_TIMEOUT`].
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
        studio: StudioId(job.studio_id),
        payload: job.payload.clone(),
        attempt: job.attempts + 1,
        now,
    };
    let fut = handler(state.clone(), ctx);
    let mut task = JoinSet::new();
    task.spawn(tokio::time::timeout(JOB_TIMEOUT, fut));
    let retry_at = |failed: i32| now + backoff(failed);
    match task.join_next().await {
        Some(Ok(Ok(Ok(())))) => Outcome::Succeeded,
        Some(Ok(Ok(Err(JobError::Dead(error))))) => Outcome::Dead { error },
        Some(Ok(Ok(Err(JobError::Retry(error))))) => Outcome::Retry {
            error,
            at: retry_at(job.attempts + 1),
        },
        Some(Ok(Err(_elapsed))) => Outcome::Retry {
            error: "timed out after 5 minutes".into(),
            at: retry_at(job.attempts + 1),
        },
        Some(Err(join)) => Outcome::Retry {
            error: format!("the job ended early: {join}"),
            at: retry_at(job.attempts + 1),
        },
        None => Outcome::Retry {
            error: "the job did not run".into(),
            at: retry_at(job.attempts + 1),
        },
    }
}
