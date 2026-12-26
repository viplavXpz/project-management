//! The import job (lane F): `imports.run { job_id }` writes a started import in batches of 200
//! rows, each batch its own transaction in the system context, and `imports.purge` clears
//! previews nobody started.
//!
//! Safe to run twice and to be killed half-way: every row keeps its outcome, and a batch takes
//! only rows with none, so a restarted job carries on from the last finished batch and writes no
//! row twice.
//!
//! `imports.apollo_stage { job_id, list_id, page, n, seen, international }` reads an Apollo list
//! into its preview (round 4, 9.6): page by page (100 contacts a page, a pause between pages), in
//! runs of at most [`TIME_BUDGET`], each handing the rest to a follow-up job, so a list of any
//! size is read outside the 30 s request. Where it stands is on the staged job
//! ([`ApolloStage`]); the preview's page asks until it is ready.
//!
//! Round 5 (5.1, 5.2): a reading nobody asked after for [`ABANDONED_AFTER`] stops as
//! `abandoned` (the person left the page), and a passing Apollo error carries on later from the
//! page that failed (pages read before it are kept); only the same page failing
//! [`MAX_PAGE_TRIES`] times in a row ends the reading.
//!
//! Round 6 (5.3): a reading whose job dies at the runner (a panic or the 5-minute cut on its last
//! attempt) fails the preview there and then ([`FailIfDropped`]), and a poll that finds a
//! reading with no job left queued or running fails it ([`fail_if_orphaned`]): never "still
//! reading" for good.

use std::time::{Duration, Instant};

use chrono::Duration as ChronoDuration;
use db::sales::imports::stage::{self, Staged};
use db::sales::imports::{jobs, write};
use db::sales::jobs::JobCtx;
use domain::ids::StudioId;
use domain::sales::imports::apollo::{ApolloContact, from_contact};
use domain::sales::market::{Market, of_country};
use providers::apollo::ApolloError;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::{BoxFuture, Handler, JobError, Periodic};
use crate::AppState;

/// How long one run of the job works before it hands over to a follow-up job (the runner stops
/// a job after 5 minutes).
const TIME_BUDGET: Duration = Duration::from_secs(150);
/// A preview nobody started is cleared after this long.
const STAGED_KEEP_HOURS: i64 = 24;

/// The kind of the job that reads an Apollo list into its preview.
pub const APOLLO_STAGE: &str = "imports.apollo_stage";
/// The most pages read from an Apollo list (100 contacts a page). A longer list is cut there,
/// and its preview says so ([`ApolloStage::truncated`]).
pub const MAX_APOLLO_PAGES: u32 = 500;
/// A reading whose preview nobody asked for in this long stops as `abandoned` (round 5, 5.1):
/// the page asks every 1.5 s while it is open.
pub const ABANDONED_AFTER: ChronoDuration = ChronoDuration::minutes(2);
/// How many times in a row the same page may fail on a passing Apollo error before the reading
/// ends with that error (round 5, 5.2).
pub const MAX_PAGE_TRIES: u32 = 4;

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        ("imports.run", run as Handler),
        ("imports.purge", purge as Handler),
        (APOLLO_STAGE, apollo_stage as Handler),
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

// ------------------------------------------------------------------------------------------
// Reading an Apollo list into its preview (round 4, 9.6)
// ------------------------------------------------------------------------------------------

/// Where reading an Apollo list into its preview stands, kept on the staged job
/// (`options.apollo_stage`, [`write::set_apollo_stage`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ApolloStage {
    /// Still reading: the preview is not ready, and the import cannot start.
    pub staging: bool,
    /// The list's name in Apollo (the suggested list name comes from it).
    pub list_name: String,
    /// The market the contacts' countries suggest, once read.
    pub market: Option<Market>,
    /// Why reading stopped (an error code of the preview, e.g. `apollo_unavailable`, or
    /// `abandoned`): the preview failed and is never ready.
    pub error: Option<String>,
    /// The list was longer than [`MAX_APOLLO_PAGES`] pages: only those were read (round 5, 5.1).
    pub truncated: bool,
}

impl ApolloStage {
    /// The stage of a staged Apollo job; `None` for any other job, or one from before 9.6.
    pub fn of(job: &jobs::ImportJob) -> Option<ApolloStage> {
        if !job.is_apollo() || job.state != "staged" {
            return None;
        }
        job.options
            .get("apollo_stage")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
    }
}

/// Where the next run of the reading starts: the next page, the rows staged before it, and what
/// the countries so far say about the market.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StageAt {
    pub page: u32,
    pub n: i32,
    /// A contact with a country was seen.
    pub seen: bool,
    /// A contact outside India was seen.
    pub international: bool,
    /// Runs in a row that failed on `page` with a passing Apollo error (round 5, 5.2).
    pub tries: u32,
}

impl StageAt {
    pub fn start() -> StageAt {
        StageAt {
            page: 1,
            ..StageAt::default()
        }
    }

    fn market(&self) -> Option<Market> {
        if self.international {
            Some(Market::International)
        } else {
            self.seen.then_some(Market::India)
        }
    }
}

/// Where a run of the reading stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageStep {
    /// The whole list is staged and the preview is ready.
    Finished,
    /// The run stopped on its limit or its time; pages are left.
    More(StageAt),
    /// The preview is gone, started, finished or failed: nothing to do.
    Stopped,
}

/// Why a run of the reading did not finish.
#[derive(Debug)]
pub enum StageError {
    /// Apollo failed on the page `at` names; every page before it is staged.
    Apollo(ApolloError, StageAt),
    Db(sqlx::Error),
}

/// Whether a staged Apollo job goes on being read.
enum Live {
    Yes,
    /// Gone, started, finished or failed.
    No,
    /// Still reading, but nobody asked after it for [`ABANDONED_AFTER`].
    Abandoned,
}

fn live(job: Option<&jobs::ImportJob>, now: chrono::DateTime<chrono::Utc>) -> Live {
    match job {
        Some(j) if ApolloStage::of(j).is_some_and(|s| s.staging) => {
            if j.polled_at() < now - ABANDONED_AFTER {
                Live::Abandoned
            } else {
                Live::Yes
            }
        }
        _ => Live::No,
    }
}

impl From<sqlx::Error> for StageError {
    fn from(e: sqlx::Error) -> Self {
        StageError::Db(e)
    }
}

/// The preview's error code for an Apollo failure (the same codes the request gave before 9.6;
/// `not_found`: the list is gone), and whether trying again later may help.
pub fn apollo_stage_code(e: &ApolloError) -> (&'static str, bool) {
    match e {
        ApolloError::NotSetUp => ("apollo_not_set_up", false),
        ApolloError::RateLimited => ("apollo_busy", true),
        ApolloError::Forbidden(_) | ApolloError::KeyRefused => ("apollo_key_cannot_read", false),
        ApolloError::UnknownList => ("not_found", false),
        ApolloError::Rejected(_) => ("apollo_rejected", false),
        ApolloError::Unavailable(_) | ApolloError::Unanswered(_) => ("apollo_unavailable", true),
        ApolloError::OutOfCredits => ("apollo_out_of_credits", false),
    }
}

/// Read pages of the list from `at` and stage each contact, until the list ends (the job's
/// total is set and its stage says ready), or `max_pages` pages or `budget` of time have passed.
/// Each page is one transaction.
pub async fn stage_apollo_pages(
    state: &AppState,
    studio: StudioId,
    job_id: Uuid,
    list_id: &str,
    mut at: StageAt,
    max_pages: Option<u32>,
    budget: Duration,
) -> Result<StageStep, StageError> {
    let started = Instant::now();
    let Some(client) = state.sales.apollo.client.clone() else {
        return Err(StageError::Apollo(ApolloError::NotSetUp, at));
    };
    let pause = state.sales.apollo.page_pause;
    // Only a preview that is still reading, and still asked after, goes on; rows a stopped run
    // staged past `at` go.
    let now = state.clock.now();
    let (stage, alive) = db::sales::with_system(&state.db, studio, async |c| {
        let job = jobs::get(c, job_id).await?;
        let alive = live(job.as_ref(), now);
        if matches!(alive, Live::Yes) {
            write::drop_staged_after(c, job_id, at.n).await?;
        }
        Ok::<_, sqlx::Error>((job.as_ref().and_then(ApolloStage::of), alive))
    })
    .await?;
    match alive {
        Live::Yes => {}
        Live::No => return Ok(StageStep::Stopped),
        Live::Abandoned => {
            fail_stage(state, studio, job_id, ABANDONED).await?;
            return Ok(StageStep::Stopped);
        }
    }
    let Some(mut stage) = stage else {
        return Ok(StageStep::Stopped);
    };
    let mut pages = 0u32;
    loop {
        let got = match client.contacts(list_id, at.page).await {
            Ok(got) => got,
            Err(e) => return Err(StageError::Apollo(e, at)),
        };
        let rows: Vec<(i32, Staged)> = got
            .contacts
            .into_iter()
            .map(|v| {
                at.n += 1;
                let contact: ApolloContact = serde_json::from_value(v).unwrap_or_default();
                let row = from_contact(&contact);
                if let Some(c) = row.country().filter(|c| !c.trim().is_empty()) {
                    at.seen = true;
                    at.international |= of_country(&c) == Market::International;
                }
                (at.n, Staged::Mapped(Box::new(row)))
            })
            .collect();
        let truncated = got.has_more && at.page >= MAX_APOLLO_PAGES;
        let last = !got.has_more || truncated;
        let total = at.n;
        let now = state.clock.now();
        let still = db::sales::with_system(&state.db, studio, async |c| {
            // Gone or started meanwhile (a purge, a second tab), or left: stop without writing.
            let alive = live(jobs::get(c, job_id).await?.as_ref(), now);
            if !matches!(alive, Live::Yes) {
                return Ok::<_, sqlx::Error>(alive);
            }
            stage::insert_rows(c, studio, job_id, &rows).await?;
            if last {
                jobs::set_total(c, job_id, total).await?;
            }
            Ok(Live::Yes)
        })
        .await?;
        match still {
            Live::Yes => {}
            Live::No => return Ok(StageStep::Stopped),
            Live::Abandoned => {
                fail_stage(state, studio, job_id, ABANDONED).await?;
                return Ok(StageStep::Stopped);
            }
        }
        // This page is in: a later failure counts its tries afresh.
        at.tries = 0;
        if last {
            stage.staging = false;
            stage.truncated = truncated;
            stage.market = at.market();
            let value = serde_json::json!(stage);
            db::sales::with_system(&state.db, studio, async |c| {
                write::set_apollo_stage(c, job_id, &value).await
            })
            .await?;
            return Ok(StageStep::Finished);
        }
        at.page += 1;
        pages += 1;
        if max_pages.is_some_and(|m| pages >= m) || started.elapsed() >= budget {
            return Ok(StageStep::More(at));
        }
        if !pause.is_zero() {
            tokio::time::sleep(pause).await;
        }
    }
}

/// The code of a reading nobody asked after ([`ABANDONED_AFTER`]).
pub const ABANDONED: &str = "abandoned";

/// The code a reading ends on when its job died without saying why (round 6, 5.3).
pub const ORPHANED: &str = "apollo_unavailable";

/// Fail the preview `job_id` when it still says "reading" but no `imports.apollo_stage` job is
/// left queued or running for it (round 6, 5.3: the job died at the runner, or was lost). `true`
/// when it was failed. The jobs are looked at first, then the preview, in one transaction: a run
/// that finished meanwhile has written its stage before the runner closed the job, so a ready
/// preview is never failed.
pub async fn fail_if_orphaned(
    state: &AppState,
    studio: StudioId,
    job_id: Uuid,
) -> Result<bool, sqlx::Error> {
    db::sales::with_system(&state.db, studio, async |c| {
        if jobs::stage_job_pending(c, APOLLO_STAGE, job_id).await? {
            return Ok(false);
        }
        let Some(mut stage) = jobs::get(c, job_id)
            .await?
            .as_ref()
            .and_then(ApolloStage::of)
            .filter(|s| s.staging)
        else {
            return Ok(false);
        };
        stage.staging = false;
        stage.error = Some(ORPHANED.to_string());
        write::set_apollo_stage(c, job_id, &serde_json::json!(stage)).await?;
        Ok(true)
    })
    .await
}

/// Armed on a reading's last attempt (round 6, 5.3): dropped while still armed (the run panicked,
/// or the runner cut it off at 5 minutes and dropped its future), it fails the preview with
/// [`ORPHANED`] on a task of its own, since no later attempt will.
pub struct FailIfDropped {
    armed: Option<(AppState, StudioId, Uuid)>,
}

impl FailIfDropped {
    pub fn new(state: &AppState, studio: StudioId, job_id: Uuid) -> FailIfDropped {
        FailIfDropped {
            armed: Some((state.clone(), studio, job_id)),
        }
    }

    /// The run ended on its own terms (it said on the preview what happened, or queued the next).
    pub fn disarm(mut self) {
        self.armed = None;
    }
}

impl Drop for FailIfDropped {
    fn drop(&mut self) {
        let Some((state, studio, job_id)) = self.armed.take() else {
            return;
        };
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                let _ = fail_stage(&state, studio, job_id, ORPHANED).await;
            });
        }
    }
}

/// Mark the preview failed with `code` while it is still being read (it is then never ready;
/// the purge clears it). A preview that is ready, or failed already, keeps what it says.
async fn fail_stage(
    state: &AppState,
    studio: StudioId,
    job_id: Uuid,
    code: &str,
) -> Result<(), sqlx::Error> {
    db::sales::with_system(&state.db, studio, async |c| {
        let Some(mut stage) = jobs::get(c, job_id)
            .await?
            .as_ref()
            .and_then(ApolloStage::of)
            .filter(|s| s.staging)
        else {
            return Ok(());
        };
        stage.staging = false;
        stage.error = Some(code.to_string());
        write::set_apollo_stage(c, job_id, &serde_json::json!(stage))
            .await
            .map(|_| ())
    })
    .await
}

fn apollo_stage(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        let job_id = ctx
            .payload
            .get("job_id")
            .and_then(|v| v.as_str())
            .and_then(|s| Uuid::parse_str(s).ok())
            .ok_or_else(|| JobError::Dead("the job names no import".into()))?;
        let list_id = ctx
            .payload
            .get("list_id")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| JobError::Dead("the job names no Apollo list".into()))?;
        let at: StageAt = serde_json::from_value(ctx.payload.clone()).unwrap_or(StageAt::start());
        let at = StageAt {
            page: at.page.max(1),
            ..at
        };
        let last_try = ctx.attempt >= 4;
        // The last attempt: if it never gets to the end (a panic, the 5-minute cut), the preview
        // says so at once instead of "still reading" (round 6, 5.3).
        let guard = last_try.then(|| FailIfDropped::new(&state, ctx.studio, job_id));
        let result =
            stage_apollo_pages(&state, ctx.studio, job_id, &list_id, at, None, TIME_BUDGET).await;
        let outcome = match result {
            Ok(StageStep::More(next)) => {
                let now = state.clock.now();
                let mut payload = serde_json::json!(next);
                payload["job_id"] = serde_json::json!(job_id);
                payload["list_id"] = serde_json::json!(list_id);
                db::sales::with_system(&state.db, ctx.studio, async |c| {
                    db::sales::jobs::enqueue(
                        c,
                        ctx.studio,
                        APOLLO_STAGE,
                        &payload,
                        &format!("{APOLLO_STAGE}:{job_id}:{}", next.page),
                        now,
                    )
                    .await
                })
                .await
                .map(|_| ())
                .map_err(|e| JobError::Retry(e.to_string()))
            }
            Ok(_) => Ok(()),
            Err(StageError::Apollo(e, failed)) => {
                let (code, transient) = apollo_stage_code(&e);
                // A passing error: carry on later from the page that failed (the pages before it
                // are kept). Only the same page failing again and again ends the reading.
                let tries = failed.tries + 1;
                if transient && tries < MAX_PAGE_TRIES {
                    let now = state.clock.now();
                    let next = StageAt { tries, ..failed };
                    let mut payload = serde_json::json!(next);
                    payload["job_id"] = serde_json::json!(job_id);
                    payload["list_id"] = serde_json::json!(list_id);
                    db::sales::with_system(&state.db, ctx.studio, async |c| {
                        db::sales::jobs::enqueue(
                            c,
                            ctx.studio,
                            APOLLO_STAGE,
                            &payload,
                            &format!("{APOLLO_STAGE}:{job_id}:{}:try{tries}", next.page),
                            now + super::backoff(tries as i32),
                        )
                        .await
                    })
                    .await
                    .map(|_| ())
                    .map_err(|e| JobError::Retry(e.to_string()))
                } else {
                    // Said on the preview, which the person is looking at: the job itself is done.
                    fail_stage(&state, ctx.studio, job_id, code)
                        .await
                        .map_err(|e| JobError::Retry(e.to_string()))
                }
            }
            Err(StageError::Db(e)) if last_try => Err(JobError::Dead(e.to_string())),
            Err(StageError::Db(e)) => Err(JobError::Retry(e.to_string())),
        };
        if let Some(guard) = guard {
            // On the last attempt any failure is the end (no attempt follows): say it on the
            // preview. A run that succeeded has said what it had to, or queued the next.
            if outcome.is_err() {
                let _ = fail_stage(&state, ctx.studio, job_id, ORPHANED).await;
            }
            guard.disarm();
        }
        outcome
    })
}
