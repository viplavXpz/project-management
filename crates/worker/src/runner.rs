//! The job runner: claim -> admit scratch (else defer) -> mark processing -> heartbeat ->
//! verify and process under the kind's timeout -> upload renditions -> fenced commit.
//!
//! - **Leases** (D11): a claim holds a 120 s lease that a heartbeat task renews every 30 s.
//!   When a renewal finds the lease gone, the job is cancelled and nothing is committed.
//! - **Objects before rows:** every rendition key is queued for garbage collection (due in
//!   6 h) *before* its object is uploaded, and the commit removes the keys it keeps. A run
//!   that crashes, is fenced out or finds its file deleted therefore never leaks objects.
//! - **Graceful stop:** on shutdown the running pipeline is cancelled (its tools are killed)
//!   and the lease is released without counting an attempt.
//! - **Scratch:** a job whose `size × 2.5 + 2 GiB` does not fit is deferred for 5 minutes
//!   without counting an attempt, and a warning is logged.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::Utc;
use db::jobs::{self, Claimed, JobOutcome};
use db::worker_side::{self, CommitResult, FileForJob, NewRendition, ProbeRow};
use domain::clock::Clock;
use domain::ids::{FileId, RenditionId};
use domain::media::{
    FailureClass, JobKind, Pool, SourceFormat, object_key_rendition, scratch_needed, tool_timeout,
};
use sqlx::PgPool;
use storage::ObjectStore;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::maintenance;
use crate::pipelines::{Finished, JobCtx, PipelineError, Processor, run_pipeline};
use crate::scratch::Scratch;

/// Rendition keys stay out of garbage collection this long while their run commits.
const WRITE_AHEAD_GRACE: chrono::Duration = chrono::Duration::hours(6);
/// Backstop for a first video run, whose duration (and so its tool budget) is not known yet;
/// the video pipeline applies the per-tool limits once it has probed the source.
const VIDEO_BACKSTOP: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Clone)]
pub struct RunnerOptions {
    /// The job kinds this runner claims.
    pub kinds: Vec<JobKind>,
    /// `lease_owner` (the worker id).
    pub owner: String,
    pub lease: Duration,
    pub heartbeat_every: Duration,
    /// Delay of a job that does not fit in scratch.
    pub defer_by: Duration,
    /// Pause between claims when the queue is empty.
    pub idle_poll: Duration,
}

impl RunnerOptions {
    /// The kinds of `pool` (the 3D poster job belongs to the separate render image).
    pub fn for_pool(pool: Pool, owner: &str) -> RunnerOptions {
        let kinds = [
            JobKind::ProcessVideo,
            JobKind::ProcessImage,
            JobKind::ProcessModel,
            JobKind::ProcessFinal,
            JobKind::ProcessBrief,
            JobKind::ExpireUploads,
            JobKind::GcObjects,
        ]
        .into_iter()
        .filter(|k| k.pool() == pool)
        .collect();
        RunnerOptions {
            kinds,
            owner: owner.to_string(),
            lease: Duration::from_secs(120),
            heartbeat_every: Duration::from_secs(30),
            defer_by: Duration::from_secs(5 * 60),
            idle_poll: Duration::from_secs(2),
        }
    }
}

/// How one job run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    Committed,
    /// Not enough scratch space: back in the queue, attempt not counted.
    Deferred,
    /// Shutdown: back in the queue, attempt not counted.
    Released,
    /// The lease was lost (reaped): nothing was committed.
    LeaseLost,
    /// The file was deleted: the job is cancelled.
    FileDeleted,
    /// A newer run of the same file exists: cancelled, nothing written to the file.
    Superseded,
    Failed {
        code: &'static str,
        job: JobOutcome,
    },
    /// A maintenance job finished; `changed` rows or objects.
    Maintenance {
        changed: u64,
    },
}

/// Where [`Runner::execute`] stopped.
#[derive(Debug)]
pub enum Step {
    Done(Report),
    /// Renditions uploaded; [`Runner::commit`] writes the result.
    Ready(Box<ReadyToCommit>),
}

/// A processed job whose renditions are uploaded but not committed. Dropping it is a crash
/// before the commit: the heartbeat stops and the lease runs out.
#[derive(Debug)]
pub struct ReadyToCommit {
    job: Claimed,
    file: FileForJob,
    sha256: [u8; 32],
    probe: ProbeRow,
    renditions: Vec<NewRendition>,
    heartbeat: Heartbeat,
}

impl ReadyToCommit {
    pub fn rendition_keys(&self) -> Vec<String> {
        self.renditions
            .iter()
            .map(|r| r.object_key.clone())
            .collect()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RunnerError {
    #[error("database: {0}")]
    Db(#[from] sqlx::Error),
    #[error("scratch: {0}")]
    Io(#[from] std::io::Error),
}

pub struct Runner {
    db: PgPool,
    store: Arc<dyn ObjectStore>,
    scratch: Arc<Scratch>,
    clock: Arc<dyn Clock>,
    processor: Arc<dyn Processor>,
    opts: RunnerOptions,
    shutdown: CancellationToken,
}

impl Runner {
    pub fn new(
        db: PgPool,
        store: Arc<dyn ObjectStore>,
        scratch: Arc<Scratch>,
        clock: Arc<dyn Clock>,
        processor: Arc<dyn Processor>,
        opts: RunnerOptions,
        shutdown: CancellationToken,
    ) -> Runner {
        Runner {
            db,
            store,
            scratch,
            clock,
            processor,
            opts,
            shutdown,
        }
    }

    /// Claim and run jobs until shutdown.
    pub async fn run_loop(&self) {
        while !self.shutdown.is_cancelled() {
            let idle = match self.run_once().await {
                Ok(Some(report)) => {
                    tracing::debug!(?report, "job finished");
                    false
                }
                Ok(None) => true,
                Err(e) => {
                    tracing::error!(error = %e, "job run failed");
                    true
                }
            };
            if idle {
                tokio::select! {
                    _ = tokio::time::sleep(self.opts.idle_poll) => {}
                    _ = self.shutdown.cancelled() => {}
                }
            }
        }
    }

    /// Claim one due job and run it to the end. `None`: nothing was due (or shutting down).
    pub async fn run_once(&self) -> Result<Option<Report>, RunnerError> {
        let Some(job) = self.claim().await? else {
            return Ok(None);
        };
        Ok(Some(match self.execute(job).await? {
            Step::Done(report) => report,
            Step::Ready(ready) => self.commit(*ready).await?,
        }))
    }

    pub async fn claim(&self) -> Result<Option<Claimed>, RunnerError> {
        if self.shutdown.is_cancelled() {
            return Ok(None);
        }
        Ok(jobs::claim(
            &self.db,
            &self.opts.kinds,
            &self.opts.owner,
            self.opts.lease,
            self.clock.now(),
        )
        .await?)
    }

    /// Run a claimed job up to (not including) its commit.
    pub async fn execute(&self, job: Claimed) -> Result<Step, RunnerError> {
        if matches!(job.kind, JobKind::ExpireUploads | JobKind::GcObjects) {
            return Ok(Step::Done(self.maintenance(job).await?));
        }
        let Some(file_id) = file_id_of(&job) else {
            return Ok(Step::Done(
                self.fail_job(&job, PipelineError::Permanent("bad_payload", String::new()))
                    .await?,
            ));
        };
        let Some(file) = worker_side::file_for_job(&self.db, file_id).await? else {
            return Ok(Step::Done(
                self.fail_job(
                    &job,
                    PipelineError::Permanent("file_missing", String::new()),
                )
                .await?,
            ));
        };
        if file.deleted {
            return Ok(Step::Done(
                if worker_side::cancel_job(&self.db, &job, self.clock.now()).await? {
                    Report::FileDeleted
                } else {
                    Report::LeaseLost
                },
            ));
        }

        let needed = scratch_needed(file.size_bytes);
        let Some(_reservation) = self.scratch.admit(job.id, needed)? else {
            tracing::warn!(
                job = %job.id,
                needed,
                available = self.scratch.available().unwrap_or(0),
                "not enough scratch space; job deferred"
            );
            jobs::defer(
                &self.db,
                job.id,
                job.lease_token,
                self.opts.defer_by,
                self.clock.now(),
            )
            .await?;
            return Ok(Step::Done(Report::Deferred));
        };
        worker_side::mark_processing(&self.db, file.id, self.clock.now()).await?;

        let cancel = self.shutdown.child_token();
        let heartbeat = self.start_heartbeat(&job, cancel.clone());
        let dir = self.scratch.job_dir(job.id)?;
        let ctx = JobCtx {
            job: &job,
            file: file.clone(),
            dir: &dir,
            store: self.store.as_ref(),
            cancel: cancel.clone(),
            clock: self.clock.as_ref(),
        };
        let limit = job_timeout(job.kind, &file);
        let result = tokio::select! {
            r = run_pipeline(&ctx, self.processor.as_ref()) => r,
            _ = tokio::time::sleep(limit) => {
                cancel.cancel();
                Err(PipelineError::Transient(
                    "processing_timeout",
                    format!("no result after {} s", limit.as_secs()),
                ))
            }
        };

        if self.shutdown.is_cancelled() {
            drop(heartbeat);
            jobs::release(&self.db, job.id, job.lease_token, self.clock.now()).await?;
            tracing::info!(job = %job.id, "shutting down; lease released");
            return Ok(Step::Done(Report::Released));
        }
        if heartbeat.lost() {
            return Ok(Step::Done(Report::LeaseLost));
        }
        let finished = match result {
            Ok(f) => f,
            Err(e) => {
                drop(heartbeat);
                return Ok(Step::Done(self.fail_job(&job, e).await?));
            }
        };
        match self.upload(&file, finished, &cancel).await? {
            Ok((sha256, probe, renditions)) => Ok(Step::Ready(Box::new(ReadyToCommit {
                job,
                file,
                sha256,
                probe,
                renditions,
                heartbeat,
            }))),
            Err(e) => {
                drop(heartbeat);
                if self.shutdown.is_cancelled() {
                    jobs::release(&self.db, job.id, job.lease_token, self.clock.now()).await?;
                    return Ok(Step::Done(Report::Released));
                }
                Ok(Step::Done(self.fail_job(&job, e).await?))
            }
        }
    }

    /// Write the result of a processed job (fenced).
    pub async fn commit(&self, ready: ReadyToCommit) -> Result<Report, RunnerError> {
        let ReadyToCommit {
            job,
            file,
            sha256,
            probe,
            renditions,
            heartbeat,
        } = ready;
        drop(heartbeat);
        let now = self.clock.now();
        let got =
            worker_side::commit_success(&self.db, &job, file.id, sha256, &probe, &renditions, now)
                .await?;
        let keys: Vec<String> = renditions.iter().map(|r| r.object_key.clone()).collect();
        Ok(match got {
            CommitResult::Committed => Report::Committed,
            CommitResult::FileDeleted => Report::FileDeleted,
            CommitResult::Superseded => Report::Superseded,
            CommitResult::LeaseLost => {
                worker_side::queue_gc(&self.db, file.studio_id, &keys, "fenced_out", now).await?;
                Report::LeaseLost
            }
        })
    }

    /// Upload the produced renditions to fresh keys, queueing each key for collection first.
    /// The outer error is a database failure; the inner one a failed upload.
    #[allow(clippy::type_complexity)]
    async fn upload(
        &self,
        file: &FileForJob,
        finished: Finished,
        cancel: &CancellationToken,
    ) -> Result<Result<([u8; 32], ProbeRow, Vec<NewRendition>), PipelineError>, RunnerError> {
        let mut renditions = Vec::with_capacity(finished.outcome.renditions.len());
        for p in &finished.outcome.renditions {
            let id = RenditionId::new();
            let name = p
                .local
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.kind.key().to_string());
            let size_bytes = match tokio::fs::metadata(&p.local).await {
                Ok(m) => m.len(),
                Err(e) => {
                    return Ok(Err(PipelineError::Transient(
                        "scratch_io",
                        format!("{} output missing: {e}", p.kind.key()),
                    )));
                }
            };
            renditions.push(NewRendition {
                id,
                kind: p.kind,
                object_key: object_key_rendition(
                    file.studio_id,
                    file.project_id,
                    file.id,
                    id,
                    &name,
                ),
                content_type: p.content_type.to_string(),
                size_bytes,
                width: p.width,
                height: p.height,
                meta: p.meta.clone(),
            });
        }
        let keys: Vec<String> = renditions.iter().map(|r| r.object_key.clone()).collect();
        let now = self.clock.now();
        worker_side::queue_gc(
            &self.db,
            file.studio_id,
            &keys,
            "pending_commit",
            now + WRITE_AHEAD_GRACE,
        )
        .await?;
        for (r, p) in renditions.iter().zip(&finished.outcome.renditions) {
            let put = tokio::select! {
                res = self.store.put_file(&r.object_key, &p.local, &r.content_type) => res,
                _ = cancel.cancelled() => {
                    return self.abandon(file, &keys, PipelineError::Transient("cancelled", String::new())).await;
                }
            };
            if let Err(e) = put {
                let err = PipelineError::Transient("storage_unavailable", e.to_string());
                return self.abandon(file, &keys, err).await;
            }
        }
        Ok(Ok((
            finished.sha256,
            finished.outcome.probe.to_row(),
            renditions,
        )))
    }

    /// An upload did not finish: its keys are due for collection now.
    #[allow(clippy::type_complexity)]
    async fn abandon(
        &self,
        file: &FileForJob,
        keys: &[String],
        err: PipelineError,
    ) -> Result<Result<([u8; 32], ProbeRow, Vec<NewRendition>), PipelineError>, RunnerError> {
        worker_side::queue_gc(
            &self.db,
            file.studio_id,
            keys,
            "upload_failed",
            self.clock.now(),
        )
        .await?;
        Ok(Err(err))
    }

    /// Record a failed run: permanent failures mark the file (fenced, with the job); transient
    /// ones back off, and a job that went to the dead letter fails its file.
    async fn fail_job(&self, job: &Claimed, err: PipelineError) -> Result<Report, RunnerError> {
        // A timeout is retried once, then permanent.
        let err = match err {
            PipelineError::Transient("processing_timeout", d) if job.attempt >= 2 => {
                PipelineError::Permanent("processing_timeout", d)
            }
            other => other,
        };
        let code = err.code();
        let now = self.clock.now();
        tracing::warn!(job = %job.id, kind = job.kind.key(), code, attempt = job.attempt, "job failed");
        if err.is_permanent()
            && let Some(file) = file_id_of(job)
        {
            let status = if code == "corrupt" {
                "corrupt"
            } else {
                "failed"
            };
            let got =
                worker_side::commit_failure(&self.db, job, file, status, code, err.detail(), now)
                    .await?;
            return Ok(match got {
                CommitResult::Committed => Report::Failed {
                    code,
                    job: JobOutcome::Failed,
                },
                CommitResult::LeaseLost => Report::LeaseLost,
                CommitResult::FileDeleted => Report::FileDeleted,
                CommitResult::Superseded => Report::Superseded,
            });
        }
        let class = if err.is_permanent() {
            FailureClass::Permanent
        } else {
            FailureClass::Transient
        };
        let outcome = jobs::fail(
            &self.db,
            job.id,
            job.lease_token,
            code,
            err.detail(),
            class,
            now,
            jitter(),
        )
        .await?;
        if outcome == JobOutcome::Dead {
            worker_side::fail_stranded_files(&self.db).await?;
        }
        Ok(match outcome {
            JobOutcome::LeaseLost => Report::LeaseLost,
            other => Report::Failed { code, job: other },
        })
    }

    async fn maintenance(&self, job: Claimed) -> Result<Report, RunnerError> {
        let cancel = self.shutdown.child_token();
        let heartbeat = self.start_heartbeat(&job, cancel.clone());
        let result = maintenance::run_job(
            &job,
            &self.db,
            self.store.clone(),
            self.clock.as_ref(),
            &cancel,
        )
        .await;
        drop(heartbeat);
        if self.shutdown.is_cancelled() {
            jobs::release(&self.db, job.id, job.lease_token, self.clock.now()).await?;
            return Ok(Report::Released);
        }
        match result {
            Ok(changed) => {
                let mut tx = self.db.begin().await?;
                let ok = jobs::lock_fenced(&mut tx, job.id, job.lease_token).await?
                    && jobs::succeed(&mut tx, job.id, job.lease_token, self.clock.now()).await?;
                tx.commit().await?;
                Ok(if ok {
                    Report::Maintenance { changed }
                } else {
                    Report::LeaseLost
                })
            }
            Err(e) => {
                let outcome = jobs::fail(
                    &self.db,
                    job.id,
                    job.lease_token,
                    e.code(),
                    e.detail(),
                    FailureClass::Transient,
                    self.clock.now(),
                    jitter(),
                )
                .await?;
                Ok(Report::Failed {
                    code: e.code(),
                    job: outcome,
                })
            }
        }
    }

    fn start_heartbeat(&self, job: &Claimed, cancel: CancellationToken) -> Heartbeat {
        let lost = Arc::new(AtomicBool::new(false));
        let handle = tokio::spawn({
            let db = self.db.clone();
            let clock = self.clock.clone();
            let lost = lost.clone();
            let (id, token) = (job.id, job.lease_token);
            let (every, lease) = (self.opts.heartbeat_every, self.opts.lease);
            async move {
                loop {
                    tokio::time::sleep(every).await;
                    match jobs::heartbeat(&db, id, token, lease, clock.now()).await {
                        Ok(true) => {}
                        Ok(false) => {
                            tracing::warn!(job = %id, "lease lost; stopping the job");
                            lost.store(true, Ordering::SeqCst);
                            cancel.cancel();
                            break;
                        }
                        Err(e) => tracing::warn!(job = %id, error = %e, "heartbeat failed"),
                    }
                }
            }
        });
        Heartbeat { handle, lost }
    }
}

/// The heartbeat task of a running job; stops when dropped.
#[derive(Debug)]
struct Heartbeat {
    handle: JoinHandle<()>,
    lost: Arc<AtomicBool>,
}

impl Heartbeat {
    fn lost(&self) -> bool {
        self.lost.load(Ordering::SeqCst)
    }
}

impl Drop for Heartbeat {
    fn drop(&mut self) {
        self.handle.abort();
    }
}

fn file_id_of(job: &Claimed) -> Option<FileId> {
    job.payload
        .get("file_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .map(FileId)
}

/// The wall-clock limit of a whole pipeline run: hashing the original plus the kind's tool
/// budget (Timeouts table).
pub fn job_timeout(kind: JobKind, file: &FileForJob) -> Duration {
    let fmt: SourceFormat = file.source_format;
    let hashing = tool_timeout(JobKind::ProcessFinal, fmt, file.size_bytes, None, 0);
    match kind {
        JobKind::ProcessVideo => match file.duration_ms {
            Some(ms) => hashing + tool_timeout(kind, fmt, file.size_bytes, Some(ms), 3),
            None => VIDEO_BACKSTOP,
        },
        JobKind::ProcessFinal | JobKind::ProcessBrief => hashing,
        _ => hashing + tool_timeout(kind, fmt, file.size_bytes, None, 1),
    }
}

/// Backoff jitter in 0..1.
fn jitter() -> f64 {
    let mut b = [0u8; 8];
    if getrandom::fill(&mut b).is_err() {
        return f64::from(Utc::now().timestamp_subsec_nanos() % 1000) / 1000.0;
    }
    (u64::from_le_bytes(b) >> 11) as f64 / (1u64 << 53) as f64
}
