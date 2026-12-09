//! The import job (lane F): `imports.run { job_id }` writes a started import in batches of 200
//! rows, each batch its own transaction in the system context, and `imports.purge` clears
//! previews nobody started.
//!
//! Safe to run twice and to be killed half-way: every row keeps its outcome, and a batch takes
//! only rows with none, so a restarted job carries on from the last finished batch and writes no
//! row twice.

use std::time::{Duration, Instant};

use chrono::Duration as ChronoDuration;
use db::sales::imports::{jobs, write};
use db::sales::jobs::JobCtx;
use domain::ids::StudioId;
use uuid::Uuid;

use super::{BoxFuture, Handler, JobError, Periodic};
use crate::AppState;

/// How long one run of the job works before it hands over to a follow-up job (the runner stops
/// a job after 5 minutes).
const TIME_BUDGET: Duration = Duration::from_secs(150);
/// A preview nobody started is cleared after this long.
const STAGED_KEEP_HOURS: i64 = 24;

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        ("imports.run", run as Handler),
        ("imports.purge", purge as Handler),
    ]
}

pub fn periodic() -> Vec<Periodic> {
    vec![Periodic {
        kind: "imports.purge",
        every: ChronoDuration::hours(6),
    }]
}

/// Where a run of batches stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Every row has its outcome and the import is `done`.
    Finished,
    /// The run stopped on its limit or its time; rows are left. Carries rows done so far.
    More(i32),
    /// The import is gone, undone, failed or was never started: nothing to do.
    Stopped,
}

/// Write batches until the import is finished, or `max_batches` batches or `budget` of time
/// have passed. Each batch is one transaction.
pub async fn run_batches(
    state: &AppState,
    studio: StudioId,
    job_id: Uuid,
    max_batches: Option<usize>,
    budget: Duration,
) -> Result<Step, sqlx::Error> {
    let started = Instant::now();
    let mut batches = 0usize;
    loop {
        let now = state.clock.now();
        let step = db::sales::with_system(&state.db, studio, async |c| {
            let Some(job) = jobs::get(c, job_id).await? else {
                return Ok::<_, sqlx::Error>(Step::Stopped);
            };
            if job.state != "running" {
                return Ok(Step::Stopped);
            }
            let r = write::run_batch(c, &job, now).await?;
            if write::finish_if_done(c, &job, now).await? {
                return Ok(Step::Finished);
            }
            // Nothing taken but rows remain: another run holds them; look again later.
            Ok(Step::More(job.done + r.rows as i32))
        })
        .await?;
        batches += 1;
        match step {
            Step::More(done) => {
                if max_batches.is_some_and(|m| batches >= m) || started.elapsed() >= budget {
                    return Ok(Step::More(done));
                }
            }
            other => return Ok(other),
        }
    }
}

fn run(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        let job_id = ctx
            .payload
            .get("job_id")
            .and_then(|v| v.as_str())
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or_else(|| JobError::Dead("the job names no import".into()))?;
        // A test can ask for a few batches only (as if the process were stopped after them).
        let max_batches = ctx
            .payload
            .get("max_batches")
            .and_then(|v| v.as_u64())
            .map(|n| n as usize);
        match run_batches(&state, ctx.studio, job_id, max_batches, TIME_BUDGET).await {
            Ok(Step::More(done)) => {
                // Hand the rest to a follow-up job (a new key per stretch of progress).
                let now = state.clock.now();
                db::sales::with_system(&state.db, ctx.studio, async |c| {
                    db::sales::jobs::enqueue(
                        c,
                        ctx.studio,
                        "imports.run",
                        &serde_json::json!({ "job_id": job_id }),
                        &format!("imports.run:{job_id}:{done}"),
                        now,
                    )
                    .await
                })
                .await
                .map(|_| ())
                .map_err(|e| JobError::Retry(e.to_string()))
            }
            Ok(_) => Ok(()),
            Err(e) => {
                // The fourth failure is the last: say so on the import itself.
                if ctx.attempt >= 4 {
                    let now = state.clock.now();
                    let _ = db::sales::with_system(&state.db, ctx.studio, async |c| {
                        jobs::mark_failed(c, job_id, "The import could not be finished.", now).await
                    })
                    .await;
                    return Err(JobError::Dead(e.to_string()));
                }
                Err(JobError::Retry(e.to_string()))
            }
        }
    })
}

fn purge(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        let before = state.clock.now() - ChronoDuration::hours(STAGED_KEEP_HOURS);
        db::sales::with_system(&state.db, ctx.studio, async |c| {
            jobs::purge_stale_staged(c, before).await
        })
        .await
        .map(|_| ())
        .map_err(|e| JobError::Retry(e.to_string()))
    })
}
