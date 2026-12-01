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
//! - **Scratch:** each job reserves its kind's estimate (`scratch::estimate`). One that does
//!   not fit now is deferred for 5 minutes without counting an attempt (a warning is logged);
//!   one that can never fit fails permanently (`too_large_for_scratch`, W-1). A video's
//!   pipeline grows the reservation after its probe; when that cannot happen now the job is
//!   deferred the same way.
//! - **Newer runs (B-1, W-13):** a job whose file has a newer `process:{file}:N` job is
//!   cancelled before it does any work, and its commit is a no-op if the newer one appears
//!   while it runs.
//! - **Wall clock (W-3):** downloading the original is not part of the job's time limit (its
//!   ranges have stall timeouts instead); the limit covers the processing that follows.
//! - **Retries:** a failure that repeats the previous run's code for a code that is usually
//!   deterministic ([`RETRY_ONCE`]) is permanent on its second occurrence (W-9, O-12).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use std::time::Duration;

use chrono::Utc;
use db::jobs::{self, Claimed, JobOutcome};
use db::worker_side::{self, CommitResult, FileForJob, NewRendition, ProbeRow};
use domain::clock::Clock;
use domain::ids::{FileId, RenditionId};
use domain::media::{
    FailureClass, JobKind, Pool, SourceFormat, object_key_rendition, tool_timeout,
};
use sqlx::PgPool;
use storage::ObjectStore;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::maintenance;
use crate::pipelines::export_pdf::{self, ExportWork};
use crate::pipelines::{
    Finished, JobCtx, PipelineError, Processor, RenderCtx, Rendered, SCRATCH_FULL, image,
    model_render, snapshot, verify,
};
use crate::scratch::{Scratch, estimate};

/// Rendition keys stay out of garbage collection this long while their run commits.
const WRITE_AHEAD_GRACE: chrono::Duration = chrono::Duration::hours(6);
/// Backstop for a first video run, whose duration (and so its tool budget) is not known yet;
/// the video pipeline applies the per-tool limits once it has probed the source.
const VIDEO_BACKSTOP: Duration = Duration::from_secs(24 * 3600);
/// After verification there is nothing to do for a final; this only bounds a hang.
const FINAL_BACKSTOP: Duration = Duration::from_secs(5 * 60);
/// Failure codes that a repeat makes permanent: the second run in a row failing the same way
/// would fail the same way again (W-9). `processing_timeout`: the second timeout (O-12).
pub const RETRY_ONCE: &[&str] = &[
    "processing_timeout",
    "tool_failed",
    "tool_crashed",
    "proxy_frame_mismatch",
    "proxy_invalid",
];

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
    /// The kinds of `pool`. The 3D poster and the comment snapshots run in the general pool;
    /// the 3D ones call the render service (`RENDER_URL`) over the internal network.
    pub fn for_pool(pool: Pool, owner: &str) -> RunnerOptions {
        let kinds = [
            JobKind::ProcessVideo,
            JobKind::ProcessImage,
            JobKind::ProcessModel,
            JobKind::ProcessFinal,
            JobKind::ProcessBrief,
            JobKind::RenderModelPoster,
            JobKind::CommentSnapshot,
            JobKind::ExpireUploads,
            JobKind::GcObjects,
            // Plan 8 H3
            JobKind::DecisionExportPdf,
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
    /// Nothing left to do (Plan 8 H3: the export is gone, expired or finished): cancelled.
    Cancelled,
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
    /// Unix seconds of the last sign of life of the claim loop or a running job's lease
    /// renewal; the heartbeat file follows it (O-11).
    alive: Arc<AtomicI64>,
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
            alive: Arc::new(AtomicI64::new(Utc::now().timestamp())),
        }
    }

    /// When the claim loop or a running job's lease renewal last made progress (Unix
    /// seconds). `xp-worker` touches its heartbeat file only while this is recent, so a stuck
    /// loop makes the container unhealthy even though the database answers.
    pub fn last_alive(&self) -> i64 {
        self.alive.load(Ordering::SeqCst)
    }

    fn mark_alive(&self) {
        self.alive.store(Utc::now().timestamp(), Ordering::SeqCst);
    }

    /// Claim and run jobs until shutdown.
    pub async fn run_loop(&self) {
        while !self.shutdown.is_cancelled() {
            self.mark_alive();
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
        if matches!(
            job.kind,
            JobKind::RenderModelPoster | JobKind::CommentSnapshot
        ) {
            return Ok(Step::Done(Box::pin(self.render_job(job)).await?));
        }
        // Plan 8 H3: a decision-history PDF.
        if job.kind == JobKind::DecisionExportPdf {
            return Ok(Step::Done(Box::pin(self.export_job(job)).await?));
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
        // A newer run of this file owns its result: do no work (W-13).
        if worker_side::superseded(&self.db, &job).await? {
            return Ok(Step::Done(
                if worker_side::cancel_superseded(&self.db, &job, self.clock.now()).await? {
                    Report::Superseded
                } else {
                    Report::LeaseLost
                },
            ));
        }

        let needed = estimate::needed(
            job.kind,
            file.media_kind,
            file.source_format,
            file.size_bytes,
            file.duration_ms,
            image::max_exr_psd_pixels(),
        );
        let total = self.scratch.total()?;
        if needed > total {
            let err = PipelineError::Permanent(
                "too_large_for_scratch",
                format!("needs {needed} bytes of scratch; this worker has {total}"),
            );
            return Ok(Step::Done(self.fail_job(&job, err).await?));
        }
        let Some(reservation) = self.scratch.admit(job.id, needed)? else {
            return Ok(Step::Done(self.defer(&job, needed).await?));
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
            scratch: Some(&reservation),
        };
        // The download has stall timeouts of its own; the wall clock starts after it (W-3).
        let result = match verify::verify(&ctx).await {
            Err(e) => Err(e),
            Ok(_) if cancel.is_cancelled() => {
                Err(PipelineError::Transient("cancelled", String::new()))
            }
            Ok(sha256) => {
                let limit = job_timeout(job.kind, &file);
                tokio::select! {
                    r = self.processor.process(&ctx) => r.map(|outcome| Finished { sha256, outcome }),
                    _ = tokio::time::sleep(limit) => {
                        cancel.cancel();
                        Err(PipelineError::Transient(
                            "processing_timeout",
                            format!("no result after {} s", limit.as_secs()),
                        ))
                    }
                }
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
            Err(e) if e.code() == SCRATCH_FULL => {
                drop(heartbeat);
                return Ok(Step::Done(self.defer(&job, reservation.reserved()).await?));
            }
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

    // ---------------------------------------------------------------------------------------
    // Snapshots and posters (Plan 4 Slice C)
    // ---------------------------------------------------------------------------------------

    /// Run a snapshot or poster job to its commit. These jobs make one image: they never touch
    /// the file's status or flags, and every failure is the job's own (the lists then show the
    /// icon, and the dead letter can be replayed from the admin jobs page).
    async fn render_job(&self, job: Claimed) -> Result<Report, RunnerError> {
        let needed = estimate::needed(
            job.kind,
            domain::media::MediaKind::Model,
            SourceFormat::Glb,
            0,
            None,
            0,
        );
        let total = self.scratch.total()?;
        if needed > total {
            let err = PipelineError::Permanent(
                "too_large_for_scratch",
                format!("needs {needed} bytes of scratch; this worker has {total}"),
            );
            return self.fail_render(&job, err).await;
        }
        let Some(reservation) = self.scratch.admit(job.id, needed)? else {
            return self.defer(&job, needed).await;
        };
        let cancel = self.shutdown.child_token();
        let heartbeat = self.start_heartbeat(&job, cancel.clone());
        let dir = self.scratch.job_dir(job.id)?;
        let ctx = RenderCtx {
            job: &job,
            db: &self.db,
            dir: &dir,
            store: self.store.as_ref(),
            cancel: cancel.clone(),
            clock: self.clock.as_ref(),
            scratch: Some(&reservation),
        };
        let limit = domain::media::tool_timeout(job.kind, SourceFormat::Glb, 0, None, 1);
        let result = tokio::select! {
            r = Box::pin(self.render_work(&ctx)) => r,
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
            return Ok(Report::Released);
        }
        if heartbeat.lost() {
            return Ok(Report::LeaseLost);
        }
        let work = match result {
            Ok(w) => w,
            Err(e) if e.code() == SCRATCH_FULL => {
                drop(heartbeat);
                return self.defer(&job, reservation.reserved()).await;
            }
            Err(e) => {
                drop(heartbeat);
                return self.fail_render(&job, e).await;
            }
        };
        let (target, rendered) = match work {
            RenderWork::Skip(reason) => {
                drop(heartbeat);
                return Ok(
                    if worker_side::cancel_job_for(&self.db, &job, reason, self.clock.now()).await?
                    {
                        Report::FileDeleted
                    } else {
                        Report::LeaseLost
                    },
                );
            }
            RenderWork::Done(target, rendered) => (target, rendered),
        };
        let uploaded = self.upload_render(&target, &rendered, &cancel).await?;
        drop(heartbeat);
        let (key, size) = match uploaded {
            Ok(u) => u,
            Err(e) => {
                if self.shutdown.is_cancelled() {
                    jobs::release(&self.db, job.id, job.lease_token, self.clock.now()).await?;
                    return Ok(Report::Released);
                }
                return self.fail_render(&job, e).await;
            }
        };
        let now = self.clock.now();
        let (w, h) = (
            i32::try_from(rendered.width).unwrap_or(i32::MAX),
            i32::try_from(rendered.height).unwrap_or(i32::MAX),
        );
        let got = match &target {
            RenderTarget::Snapshot { comment, .. } => {
                worker_side::commit_snapshot(&self.db, &job, *comment, &key, w, h, now).await?
            }
            RenderTarget::Poster {
                file,
                rendition,
                source,
                ..
            } => {
                worker_side::commit_poster(
                    &self.db, &job, *file, *rendition, *source, &key, size, w, h, now,
                )
                .await?
            }
        };
        Ok(match got {
            CommitResult::Committed => Report::Committed,
            CommitResult::FileDeleted => Report::FileDeleted,
            CommitResult::Superseded => Report::Superseded,
            CommitResult::LeaseLost => {
                worker_side::queue_gc(&self.db, target.studio(), &[key], "fenced_out", now).await?;
                Report::LeaseLost
            }
        })
    }

    /// Decide what the job is for and make its image.
    async fn render_work(&self, ctx: &RenderCtx<'_>) -> Result<RenderWork, PipelineError> {
        let db = |e: sqlx::Error| PipelineError::Transient("database", e.to_string());
        let id = |key: &str| {
            ctx.job
                .payload
                .get(key)
                .and_then(|v| v.as_str())
                .and_then(|s| Uuid::parse_str(s).ok())
                .ok_or_else(|| PipelineError::Permanent("bad_payload", format!("no {key}")))
        };
        match ctx.job.kind {
            JobKind::CommentSnapshot => {
                let comment = domain::ids::CommentId(id("comment_id")?);
                // A draft, an unrecorded logged comment or a deleted one is never snapshotted.
                let Some(c) = worker_side::comment_for_snapshot(ctx.db, comment)
                    .await
                    .map_err(db)?
                else {
                    return Ok(RenderWork::Skip("comment_not_snapshotable"));
                };
                let rendered = Box::pin(snapshot::run_snapshot(ctx, &c)).await?;
                Ok(RenderWork::Done(
                    RenderTarget::Snapshot {
                        comment,
                        studio: c.studio,
                        key: snapshot::snapshot_key(c.studio, c.project, comment, Uuid::now_v7()),
                    },
                    rendered,
                ))
            }
            JobKind::RenderModelPoster => {
                let file = FileId(id("file_id")?);
                let Some(f) = worker_side::file_for_job(ctx.db, file).await.map_err(db)? else {
                    return Ok(RenderWork::Skip("file_missing"));
                };
                if f.deleted {
                    return Ok(RenderWork::Skip("file_deleted"));
                }
                let Some((source, key)) =
                    worker_side::current_rendition(ctx.db, file, domain::media::Rendition::GlbWeb)
                        .await
                        .map_err(db)?
                else {
                    return Ok(RenderWork::Skip("no_glb_web"));
                };
                // The render service reads only the render scratch (fix S-1).
                let (glb, _guard) = model_render::glb_target(ctx)?;
                snapshot::download(ctx, &key, &glb).await?;
                let rendered = model_render::run_poster(ctx, &glb).await?;
                let rendition = RenditionId::new();
                Ok(RenderWork::Done(
                    RenderTarget::Poster {
                        file,
                        rendition,
                        source,
                        studio: f.studio_id,
                        key: object_key_rendition(
                            f.studio_id,
                            f.project_id,
                            file,
                            rendition,
                            "poster.png",
                        ),
                    },
                    rendered,
                ))
            }
            other => Err(PipelineError::Permanent(
                "unsupported_type",
                format!("{} is not a render job", other.key()),
            )),
        }
    }

    /// Upload the image to its key, queueing the key for collection first (write-ahead).
    /// Returns the key and its size.
    async fn upload_render(
        &self,
        target: &RenderTarget,
        rendered: &Rendered,
        cancel: &CancellationToken,
    ) -> Result<Result<(String, u64), PipelineError>, RunnerError> {
        let key = target.key().to_string();
        let size = match tokio::fs::metadata(&rendered.local).await {
            Ok(m) => m.len(),
            Err(e) => {
                return Ok(Err(PipelineError::Transient(
                    "scratch_io",
                    format!("the image is missing: {e}"),
                )));
            }
        };
        let now = self.clock.now();
        worker_side::queue_gc(
            &self.db,
            target.studio(),
            std::slice::from_ref(&key),
            "pending_commit",
            now + WRITE_AHEAD_GRACE,
        )
        .await?;
        let put = tokio::select! {
            res = self.store.put_file(&key, &rendered.local, rendered.content_type) => res,
            _ = cancel.cancelled() => {
                worker_side::queue_gc(&self.db, target.studio(), &[key], "upload_failed", now).await?;
                return Ok(Err(PipelineError::Transient("cancelled", String::new())));
            }
        };
        if let Err(e) = put {
            worker_side::queue_gc(&self.db, target.studio(), &[key], "upload_failed", now).await?;
            return Ok(Err(PipelineError::Transient(
                "storage_unavailable",
                e.to_string(),
            )));
        }
        Ok(Ok((key, size)))
    }

    // ---------------------------------------------------------------------------------------
    // Decision-history PDFs (Plan 8 H3)
    // ---------------------------------------------------------------------------------------

    /// Print an export through the render service, upload the PDF (queued for collection at the
    /// export's expiry, which is also its write-ahead entry), finish the export and its job in
    /// one fenced transaction, then delete the HTML. A failure that ends the job marks the
    /// export failed, so the page stops waiting.
    async fn export_job(&self, job: Claimed) -> Result<Report, RunnerError> {
        let needed = estimate::needed(
            job.kind,
            domain::media::MediaKind::Document,
            SourceFormat::Other,
            0,
            None,
            0,
        );
        let total = self.scratch.total()?;
        if needed > total {
            let err = PipelineError::Permanent(
                "too_large_for_scratch",
                format!("needs {needed} bytes of scratch; this worker has {total}"),
            );
            return self.fail_export(&job, err).await;
        }
        let Some(reservation) = self.scratch.admit(job.id, needed)? else {
            return self.defer(&job, needed).await;
        };
        let cancel = self.shutdown.child_token();
        let heartbeat = self.start_heartbeat(&job, cancel.clone());
        let dir = self.scratch.job_dir(job.id)?;
        let ctx = RenderCtx {
            job: &job,
            db: &self.db,
            dir: &dir,
            store: self.store.as_ref(),
            cancel: cancel.clone(),
            clock: self.clock.as_ref(),
            scratch: Some(&reservation),
        };
        let limit = tool_timeout(job.kind, SourceFormat::Other, 0, None, 0);
        let url = model_render::render_url();
        let secret = model_render::render_secret();
        let result = tokio::select! {
            r = Box::pin(export_pdf::run(&ctx, &url, &secret)) => r,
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
            return Ok(Report::Released);
        }
        if heartbeat.lost() {
            return Ok(Report::LeaseLost);
        }
        let printed = match result {
            Ok(ExportWork::Printed(p)) => p,
            Ok(ExportWork::Skip(reason)) => {
                drop(heartbeat);
                return Ok(
                    if worker_side::cancel_job_for(&self.db, &job, reason, self.clock.now()).await?
                    {
                        Report::Cancelled
                    } else {
                        Report::LeaseLost
                    },
                );
            }
            Err(e) if e.code() == SCRATCH_FULL => {
                drop(heartbeat);
                return self.defer(&job, reservation.reserved()).await;
            }
            Err(e) => {
                drop(heartbeat);
                return self.fail_export(&job, e).await;
            }
        };
        let size = match tokio::fs::metadata(&printed.local).await {
            Ok(m) => m.len(),
            Err(e) => {
                drop(heartbeat);
                let err = PipelineError::Transient("scratch_io", e.to_string());
                return self.fail_export(&job, err).await;
            }
        };
        // The PDF lives as long as its export: queued for collection at the expiry before it
        // exists, so no run (crashed, fenced out, finished late) can leak it.
        worker_side::queue_gc(
            &self.db,
            printed.studio,
            std::slice::from_ref(&printed.pdf_key),
            "export_expiry",
            printed.expires_at,
        )
        .await?;
        let put = tokio::select! {
            res = self.store.put_file(&printed.pdf_key, &printed.local, "application/pdf") => res,
            _ = cancel.cancelled() => Err(storage::StorageError::Unavailable("cancelled".into())),
        };
        drop(heartbeat);
        if let Err(e) = put {
            if self.shutdown.is_cancelled() {
                jobs::release(&self.db, job.id, job.lease_token, self.clock.now()).await?;
                return Ok(Report::Released);
            }
            let err = PipelineError::Transient("storage_unavailable", e.to_string());
            return self.fail_export(&job, err).await;
        }
        let now = self.clock.now();
        let mut tx = self.db.begin().await?;
        if !jobs::lock_fenced(&mut tx, job.id, job.lease_token).await? {
            return Ok(Report::LeaseLost);
        }
        let bytes = i64::try_from(size).unwrap_or(i64::MAX);
        let ready = db::exports::worker_done(
            &mut tx,
            printed.export,
            Some((&printed.pdf_key, bytes)),
            now,
        )
        .await?;
        jobs::succeed(&mut tx, job.id, job.lease_token, now).await?;
        tx.commit().await?;
        if !ready {
            tracing::info!(job = %job.id, "the export ended while it was printed");
        }
        // The document has done its job (the sweep would also collect it at the expiry).
        if let Err(e) = self.store.delete(&printed.source_key).await {
            tracing::warn!(job = %job.id, error = %e, "could not delete an export document");
        }
        Ok(Report::Committed)
    }

    /// An export job failed: back off, or stop; when the job stops, the export is failed.
    async fn fail_export(&self, job: &Claimed, err: PipelineError) -> Result<Report, RunnerError> {
        let report = self.fail_render(job, err).await?;
        if let Report::Failed {
            job: JobOutcome::Failed | JobOutcome::Dead,
            ..
        } = report
            && let Ok(id) = export_pdf::export_id(job)
        {
            let mut conn = self.db.acquire().await?;
            db::exports::worker_done(&mut conn, id, None, self.clock.now()).await?;
        }
        Ok(report)
    }

    /// A render job failed: back off, or stop for good. The file is never touched.
    async fn fail_render(&self, job: &Claimed, err: PipelineError) -> Result<Report, RunnerError> {
        let code = err.code();
        tracing::warn!(job = %job.id, kind = job.kind.key(), code, attempt = job.attempt, "render job failed");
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
            self.clock.now(),
            jitter(),
        )
        .await?;
        Ok(match outcome {
            JobOutcome::LeaseLost => Report::LeaseLost,
            other => Report::Failed { code, job: other },
        })
    }

    /// Not enough scratch now: back in the queue in `defer_by`, attempt not counted.
    async fn defer(&self, job: &Claimed, needed: u64) -> Result<Report, RunnerError> {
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
        Ok(Report::Deferred)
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
        // A usually deterministic failure is retried once: the second in a row is permanent.
        let err = match err {
            PipelineError::Transient(code, d)
                if RETRY_ONCE.contains(&code) && self.previous_code(job).await? == Some(code) =>
            {
                PipelineError::Permanent(code, d)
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

    /// The failure code the job's previous run recorded (`last_error` is `code: detail`).
    async fn previous_code(&self, job: &Claimed) -> Result<Option<&'static str>, RunnerError> {
        let last: Option<String> =
            sqlx::query_scalar("select last_error from app.jobs where id = $1")
                .bind(job.id.as_uuid())
                .fetch_optional(&self.db)
                .await?
                .flatten();
        Ok(last.and_then(|l| {
            let code = l.split(':').next().unwrap_or("").trim().to_string();
            RETRY_ONCE.iter().copied().find(|c| *c == code)
        }))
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
            let alive = self.alive.clone();
            let (id, token) = (job.id, job.lease_token);
            let (every, lease) = (self.opts.heartbeat_every, self.opts.lease);
            async move {
                loop {
                    tokio::time::sleep(every).await;
                    match jobs::heartbeat(&db, id, token, lease, clock.now()).await {
                        Ok(true) => alive.store(Utc::now().timestamp(), Ordering::SeqCst),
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

/// What a render job decided to do.
enum RenderWork {
    /// Nothing to make (the comment is a draft, the file is gone): the job is cancelled.
    Skip(&'static str),
    Done(RenderTarget, Rendered),
}

/// Where a made image goes.
enum RenderTarget {
    Snapshot {
        comment: domain::ids::CommentId,
        studio: domain::ids::StudioId,
        key: String,
    },
    Poster {
        file: FileId,
        rendition: RenditionId,
        /// The `glb_web` rendition the poster was rendered from (fix C-7).
        source: RenditionId,
        studio: domain::ids::StudioId,
        key: String,
    },
}

impl RenderTarget {
    fn key(&self) -> &str {
        match self {
            RenderTarget::Snapshot { key, .. } | RenderTarget::Poster { key, .. } => key,
        }
    }

    fn studio(&self) -> domain::ids::StudioId {
        match self {
            RenderTarget::Snapshot { studio, .. } | RenderTarget::Poster { studio, .. } => *studio,
        }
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

/// The wall-clock limit of a pipeline's processing, after the original is downloaded and
/// verified (W-3): the kind's tool budget (Timeouts table). A brief's thumbnail has its own
/// budget; a final has nothing left to do.
pub fn job_timeout(kind: JobKind, file: &FileForJob) -> Duration {
    let fmt: SourceFormat = file.source_format;
    match kind {
        JobKind::ProcessVideo => match file.duration_ms {
            Some(ms) => tool_timeout(kind, fmt, file.size_bytes, Some(ms), 3),
            None => VIDEO_BACKSTOP,
        },
        JobKind::ProcessFinal => FINAL_BACKSTOP,
        JobKind::ProcessBrief => image::BRIEF_THUMB_BUDGET + Duration::from_secs(60),
        _ => tool_timeout(kind, fmt, file.size_bytes, None, 1),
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
