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
/// The most pages read from an Apollo list (100 contacts a page).
pub const MAX_APOLLO_PAGES: u32 = 500;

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
    /// Why reading stopped (an error code of the preview, e.g. `apollo_unavailable`): the
    /// preview failed and is never ready.
    pub error: Option<String>,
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
    Apollo(ApolloError),
    Db(sqlx::Error),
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
        return Err(StageError::Apollo(ApolloError::NotSetUp));
    };
    let pause = state.sales.apollo.page_pause;
    // Only a preview that is still reading goes on; rows a stopped run staged past `at` go.
    let stage = db::sales::with_system(&state.db, studio, async |c| {
        let stage = jobs::get(c, job_id)
            .await?
            .as_ref()
            .and_then(ApolloStage::of);
        if stage.as_ref().is_some_and(|s| s.staging) {
            write::drop_staged_after(c, job_id, at.n).await?;
        }
        Ok::<_, sqlx::Error>(stage)
    })
    .await?;
    let Some(mut stage) = stage.filter(|s| s.staging) else {
        return Ok(StageStep::Stopped);
    };
    let mut pages = 0u32;
    loop {
        let got = client
            .contacts(list_id, at.page)
            .await
            .map_err(StageError::Apollo)?;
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
        let last = !got.has_more || at.page >= MAX_APOLLO_PAGES;
        let total = at.n;
        let still = db::sales::with_system(&state.db, studio, async |c| {
            // Gone or started meanwhile (a purge, a second tab): stop without writing.
            let live = jobs::get(c, job_id)
                .await?
                .as_ref()
                .and_then(ApolloStage::of)
                .is_some_and(|s| s.staging);
            if !live {
                return Ok::<_, sqlx::Error>(false);
            }
            stage::insert_rows(c, studio, job_id, &rows).await?;
            if last {
                jobs::set_total(c, job_id, total).await?;
            }
            Ok(true)
        })
        .await?;
        if !still {
            return Ok(StageStep::Stopped);
        }
        if last {
            stage.staging = false;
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

/// Mark the preview failed with `code` (it is then never ready; the purge clears it).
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
        match stage_apollo_pages(&state, ctx.studio, job_id, &list_id, at, None, TIME_BUDGET).await
        {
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
            Err(StageError::Apollo(e)) => {
                let (code, transient) = apollo_stage_code(&e);
                if transient && !last_try {
                    return Err(JobError::Retry(e.to_string()));
                }
                // Said on the preview, which the person is looking at: the job itself is done.
                fail_stage(&state, ctx.studio, job_id, code)
                    .await
                    .map_err(|e| JobError::Retry(e.to_string()))
            }
            Err(StageError::Db(e)) => {
                if last_try {
                    let _ = fail_stage(&state, ctx.studio, job_id, "apollo_unavailable").await;
                    return Err(JobError::Dead(e.to_string()));
                }
                Err(JobError::Retry(e.to_string()))
            }
        }
    })
}
