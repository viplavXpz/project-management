//! The sales job runner (foundation Task 3): a small pool inside the API process over
//! `app.sales_jobs`, never the media queue. Each lane registers its handlers, and its recurring
//! jobs, in its own file (`day`, `calls`, `whatsapp`, `google`, `imports`, `apollo`, `lead`, `reminders`); kinds are
//! `<lane>.<name>`.
//!
//! - [`run`] loops for the life of the process with [`CONCURRENCY`] slots, plus
//!   [`MAIL_SLOTS`] of their own for the mailbox check ([`MAIL_KINDS`]), which never takes a
//!   general slot (audit of 23 Dec, A15): a slot is filled as soon as it frees (a slow job never
//!   holds up the other slot), woken early by `pg_notify('sales_jobs')`, otherwise looking
//!   every 2 s.
//! - A job runs at most 5 minutes; a panic (even before its future starts) or a timeout counts
//!   as a retry. Retries back off 30 s, 2 min, 8 min, counted from the end of the failed run;
//!   the fourth failure is dead.
//! - Claims use `for update skip locked` and a lease, so two API instances (a rolling update)
//!   never run one job at the same time; a job whose instance died is claimed again once its
//!   lease expires, and goes dead if that was its last attempt.
//! - Recurring jobs ([`Periodic`]): each lane lists them in its `periodic()`; the runner makes
//!   sure one job exists per period (key `periodic:<kind>:<period number>`), at start and every
//!   minute. A period whose job died does not stop the next one. A kind in
//!   [`PENDING_ONCE`] (the mailbox check) gets no new period's job while one is still queued or
//!   running: a slow check is not followed by a pile of them.
//! - Finished jobs are deleted after 7 days (succeeded) or 30 days (dead), checked hourly.
//! - A stop (a deploy) stops claiming at once and waits up to the grace period for the running
//!   jobs; a job still running then is cut off and given back at once as a retry, the attempt
//!   counted as its lease running out would count it, instead of waiting out its lease: no
//!   rep's mailbox goes unread for 6 minutes after every release (round 5, 9.6).

pub mod apollo;
pub mod calls;
pub mod day;
pub mod google;
pub mod imports;
pub mod lead;
pub mod reminders;
pub mod whatsapp;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use db::sales::jobs::{self, ClaimedJob, JobCtx, Outcome};
use domain::ids::StudioId;
use tokio::sync::watch;
use tokio::task::JoinSet;
use uuid::Uuid;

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
/// Jobs run at once by one API instance, besides the mail lane.
pub const CONCURRENCY: usize = 2;
/// The mail lane's slots: the kinds in [`MAIL_KINDS`] run only there.
pub const MAIL_SLOTS: usize = 1;
/// Kinds that run in the mail lane, never in a general slot.
pub const MAIL_KINDS: &[&str] = &[google::MAILBOX_CHECK];
/// Recurring kinds whose next period's job is not queued while one is queued or running.
pub const PENDING_ONCE: &[&str] = &[google::MAILBOX_CHECK];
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

/// The jobs a pool started whose outcome is not recorded yet, by id: what a stop gives back.
type InFlight = Arc<Mutex<HashMap<Uuid, ClaimedJob>>>;

/// The running jobs of one API instance: at most `max` of the general kinds, and at most
/// [`MAIL_SLOTS`] of the [`MAIL_KINDS`] in a lane of their own.
pub struct Pool {
    running: JoinSet<()>,
    max: usize,
    mail: JoinSet<()>,
    mail_max: usize,
    in_flight: InFlight,
}

impl Pool {
    pub fn new(max: usize) -> Self {
        Pool {
            running: JoinSet::new(),
            max: max.max(1),
            mail: JoinSet::new(),
            mail_max: MAIL_SLOTS,
            in_flight: Arc::default(),
        }
    }

    /// Jobs running now, in both lanes.
    pub fn busy(&self) -> usize {
        self.running.len() + self.mail.len()
    }

    /// Every slot of both lanes is busy.
    pub fn full(&self) -> bool {
        self.running.len() >= self.max && self.mail.len() >= self.mail_max
    }

    /// Forget the runs that finished, then claim and start due jobs until every slot is busy or
    /// none is due: the general slots first, then the mail lane. Returns how many started.
    pub async fn fill(
        &mut self,
        state: &AppState,
        handlers: &Arc<Vec<(&'static str, Handler)>>,
    ) -> usize {
        while self.running.try_join_next().is_some() {}
        while self.mail.try_join_next().is_some() {}
        let general = jobs::Lane {
            kinds: MAIL_KINDS,
            only: false,
        };
        let mail = jobs::Lane {
            kinds: MAIL_KINDS,
            only: true,
        };
        let mut started = 0;
        while self.running.len() < self.max {
            if !start_one(state, handlers, general, &mut self.running, &self.in_flight).await {
                break;
            }
            started += 1;
        }
        while self.mail.len() < self.mail_max {
            if !start_one(state, handlers, mail, &mut self.mail, &self.in_flight).await {
                break;
            }
            started += 1;
        }
        started
    }

    /// Stop: wait up to `grace` for the running jobs to finish (and record their outcomes),
    /// then cut off the rest. Returns the jobs cut off, whose leases are still held: give them
    /// back with [`give_back`]. Nothing new is claimed (the caller stops calling `fill`).
    pub async fn stop(&mut self, grace: Duration) -> Vec<ClaimedJob> {
        let _ = tokio::time::timeout(grace, self.wait_all()).await;
        self.running.abort_all();
        self.mail.abort_all();
        while self.running.join_next().await.is_some() {}
        while self.mail.join_next().await.is_some() {}
        let mut cut = self
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        cut.drain().map(|(_, job)| job).collect()
    }

    /// Start `job` as `work`, tracked like a claimed job: it counts as cut off by [`Pool::stop`]
    /// until `work` returns. For tests of the stop, which claim nothing.
    #[cfg(test)]
    fn start_tracked(
        &mut self,
        job: ClaimedJob,
        work: impl std::future::Future<Output = ()> + Send + 'static,
    ) {
        let id = job.id;
        track(&self.in_flight, job);
        let in_flight = self.in_flight.clone();
        self.running.spawn(async move {
            work.await;
            untrack(&in_flight, id);
        });
    }

    /// Wait until one running job finishes, in either lane (at once when none runs).
    pub async fn wait_one(&mut self) {
        match (self.running.is_empty(), self.mail.is_empty()) {
            (true, true) => {}
            (false, true) => {
                let _ = self.running.join_next().await;
            }
            (true, false) => {
                let _ = self.mail.join_next().await;
            }
            (false, false) => {
                tokio::select! {
                    _ = self.running.join_next() => {}
                    _ = self.mail.join_next() => {}
                }
            }
        }
    }

    /// Wait until every running job finishes.
    pub async fn wait_all(&mut self) {
        while self.running.join_next().await.is_some() {}
        while self.mail.join_next().await.is_some() {}
    }
}

fn track(in_flight: &InFlight, job: ClaimedJob) {
    in_flight
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(job.id, job);
}

/// Called only once the outcome is recorded: a run cut off before that (aborted by a stop)
/// stays in flight, so the stop gives its lease back.
fn untrack(in_flight: &InFlight, id: Uuid) {
    in_flight
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&id);
}

/// Claim one due job of `lane` and start it in `set`. False when none is due (or the claim
/// failed).
async fn start_one(
    state: &AppState,
    handlers: &Arc<Vec<(&'static str, Handler)>>,
    lane: jobs::Lane<'static>,
    set: &mut JoinSet<()>,
    in_flight: &InFlight,
) -> bool {
    // Held from the claim to the recorded outcome (test builds only; see `NoSeed`).
    let hold = while_no_seed().await;
    let now = state.clock.now();
    let job = match claim(state, now, lane).await {
        Ok(Some(job)) => job,
        Ok(None) => return false,
        Err(e) => {
            tracing::error!("sales jobs: claim failed: {e}");
            return false;
        }
    };
    let handler = handlers
        .iter()
        .find(|(kind, _)| *kind == job.kind)
        .map(|(_, h)| *h);
    let state = state.clone();
    track(in_flight, job.clone());
    let in_flight = in_flight.clone();
    set.spawn(async move {
        let _hold = hold;
        let outcome = execute(&state, &job, handler, now).await;
        let finished_at = state.clock.now();
        if let Err(e) = finish(&state, &job, &outcome, finished_at).await {
            tracing::error!(kind = %job.kind, "sales jobs: could not record the outcome: {e}");
        }
        untrack(&in_flight, job.id);
    });
    true
}

/// What a job cut off by a stop records: a retry due now, so the next instance runs it at once.
pub const CUT_OFF_BY_STOP: &str = "stopped by a restart before it finished";

/// Give back the leases of jobs a stop cut off ([`Pool::stop`]): each is queued again, due now,
/// fenced by its lease token (a run that recorded its outcome meanwhile is left alone). The
/// attempt counts, as it would when the lease ran out; the runner's own functions offer no
/// uncounted give-back. Returns how many were given back.
pub async fn give_back(state: &AppState, cut: &[ClaimedJob]) -> usize {
    let mut given = 0;
    for job in cut {
        let now = state.clock.now();
        let outcome = Outcome::Retry {
            error: CUT_OFF_BY_STOP.into(),
            at: now,
        };
        match finish(state, job, &outcome, now).await {
            Ok(()) => given += 1,
            Err(e) => {
                tracing::warn!(kind = %job.kind, "sales jobs: lease not given back at stop: {e}")
            }
        }
    }
    given
}

/// Resolves once `stop` says stop (or its sender is gone).
async fn until_stop(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|s| *s).await;
}

/// Run sales jobs until `stop` says stop; then wait up to `grace` for the running jobs and give
/// back the leases of those still running ([`Pool::stop`], [`give_back`]).
pub async fn run(state: AppState, mut stop: watch::Receiver<bool>, grace: Duration) {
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
        if *stop.borrow() || stop.has_changed().is_err() {
            break;
        }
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
        if pool.full() {
            tokio::select! {
                _ = pool.wait_one() => {}
                _ = until_stop(&mut stop) => {}
            }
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
                _ = until_stop(&mut stop) => {}
            }
        } else {
            tokio::select! {
                _ = wake => {}
                _ = until_stop(&mut stop) => {}
            }
        }
    }
    let busy = pool.busy();
    if busy > 0 {
        tracing::info!(
            running = busy,
            "sales jobs: stopping, waiting for running jobs"
        );
    }
    let cut = pool.stop(grace).await;
    if !cut.is_empty() {
        let given = give_back(&state, &cut).await;
        tracing::warn!(
            cut = cut.len(),
            given,
            "sales jobs: jobs still running at stop were cut off and given back"
        );
    }
}

/// Claim and run up to `concurrency` due jobs (and up to [`MAIL_SLOTS`] mailbox checks), wait
/// for them all, and record each outcome. Returns how many ran. Tests call this directly.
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
            let payload = serde_json::json!({});
            if PENDING_ONCE.contains(&p.kind) {
                jobs::enqueue_unless_pending(c, studio, p.kind, &payload, &key, start).await?;
            } else {
                jobs::enqueue(c, studio, p.kind, &payload, &key, start).await?;
            }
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

async fn claim(
    state: &AppState,
    now: DateTime<Utc>,
    lane: jobs::Lane<'_>,
) -> Result<Option<ClaimedJob>, sqlx::Error> {
    let mut tx = state.db.begin().await?;
    let job = jobs::claim_lane(&mut tx, now, LEASE_SECS, lane).await?;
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

#[cfg(test)]
mod tests {
    use super::*;

    fn job(kind: &str) -> ClaimedJob {
        ClaimedJob {
            id: Uuid::now_v7(),
            studio_id: Uuid::now_v7(),
            kind: kind.into(),
            payload: serde_json::json!({}),
            attempts: 0,
            max_attempts: 4,
            lease_token: Uuid::now_v7(),
        }
    }

    /// Round 5, 9.6: a stop waits for a job that ends within the grace period (its outcome is
    /// its own) and cuts off only the one still running, which it hands back for `give_back`.
    /// Round 6, 9.5: no race on sleeps. The test runtime has one thread, so neither job has run
    /// when the stop begins; the quick one ends only once the stop is waiting (its signal is sent
    /// by a task that runs when the stop yields), and the slow one never ends.
    #[tokio::test]
    async fn a_stop_waits_out_short_jobs_and_hands_back_the_rest() {
        let mut pool = Pool::new(2);
        let quick = job("google.mailbox_check");
        let slow = job("imports.preview");
        let (quick_id, slow_id) = (quick.id, slow.id);
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        pool.start_tracked(quick, async {
            let _ = wait.await;
        });
        pool.start_tracked(slow, std::future::pending());
        assert_eq!(pool.busy(), 2);
        tokio::spawn(async move {
            let _ = go.send(());
        });
        // The grace is generous for the quick job; the outer limit only catches a stop that hangs.
        let cut = tokio::time::timeout(Duration::from_secs(60), pool.stop(Duration::from_secs(2)))
            .await
            .expect("the stop is bounded by its grace");
        assert_eq!(cut.iter().map(|j| j.id).collect::<Vec<_>>(), vec![slow_id]);
        assert!(
            !cut.iter().any(|j| j.id == quick_id),
            "the quick job was waited for"
        );
        assert_eq!(pool.busy(), 0, "nothing runs after a stop");
    }

    #[tokio::test]
    async fn a_stop_with_nothing_running_cuts_nothing() {
        let mut pool = Pool::new(2);
        let cut = pool.stop(Duration::from_millis(10)).await;
        assert!(cut.is_empty());
    }
}
