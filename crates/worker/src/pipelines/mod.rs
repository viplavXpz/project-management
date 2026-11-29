//! Media pipelines: verification (hash and type) and the per-kind processing.
//!
//! [`run_pipeline`] first verifies the original ([`verify`]: streamed into scratch, SHA-256
//! re-checked against the browser's hash, magic bytes against the declared format), then hands
//! the job to a [`Processor`]. [`MediaProcessor`] dispatches by job kind to the video, image
//! and model pipelines (Tasks 9-11; stubs until then) and to the final/brief pipeline.

pub mod final_brief;
pub mod image;
pub mod model;
pub mod verify;
pub mod video;

use std::path::PathBuf;

use async_trait::async_trait;
use db::jobs::Claimed;
use db::worker_side::{FileForJob, ProbeRow};
use domain::clock::Clock;
use domain::media::{FailureClass, Fps, JobKind, Rendition, failure_class};
use serde_json::Value;
use storage::ObjectStore;
use tokio_util::sync::CancellationToken;

use crate::scratch::JobDir;

/// Everything a pipeline may use for one job.
pub struct JobCtx<'a> {
    pub job: &'a Claimed,
    pub file: FileForJob,
    pub dir: &'a JobDir,
    pub store: &'a dyn ObjectStore,
    /// Fires on shutdown, a lost lease or the job timeout: stop and return.
    pub cancel: CancellationToken,
    pub clock: &'a dyn Clock,
}

/// What processing learned about the original.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Probe {
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<Fps>,
    pub frame_count: Option<u64>,
    pub duration_ms: Option<u64>,
    pub has_alpha: Option<bool>,
    /// `vfr_source`, `approximate_colour`, ...
    pub flags: Vec<String>,
    /// Tool output kept for the studio.
    pub raw: Value,
}

impl Probe {
    pub fn to_row(&self) -> ProbeRow {
        ProbeRow {
            width: self.width,
            height: self.height,
            fps: self.fps.map(|f| (f.num(), f.den())),
            frame_count: self.frame_count,
            duration_ms: self.duration_ms,
            has_alpha: self.has_alpha,
            flags: self.flags.clone(),
            raw: if self.raw.is_null() {
                Value::Object(Default::default())
            } else {
                self.raw.clone()
            },
        }
    }
}

/// A rendition written to scratch, not yet uploaded. The object name is the file name of
/// `local`.
#[derive(Debug, Clone)]
pub struct Produced {
    pub kind: Rendition,
    pub local: PathBuf,
    pub content_type: &'static str,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub meta: Value,
}

/// A pipeline's result.
#[derive(Debug, Clone, Default)]
pub struct Outcome {
    pub probe: Probe,
    pub renditions: Vec<Produced>,
}

/// A verified and processed original.
#[derive(Debug, Clone)]
pub struct Finished {
    /// The SHA-256 the worker computed while downloading.
    pub sha256: [u8; 32],
    pub outcome: Outcome,
}

/// Why a pipeline stopped. The code is shown to the studio; the detail goes (scrubbed) into
/// the job's `last_error` only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PipelineError {
    /// Retrying cannot help (`corrupt`, `type_mismatch`, `unsupported_codec`, ...).
    Permanent(&'static str, String),
    /// May work next time (storage down, a tool timeout, a crash).
    Transient(&'static str, String),
}

impl PipelineError {
    /// The class the policy table gives `code` (`domain::media::failure_class`).
    pub fn classified(code: &'static str, detail: String) -> PipelineError {
        match failure_class(code) {
            FailureClass::Permanent => PipelineError::Permanent(code, detail),
            FailureClass::Transient => PipelineError::Transient(code, detail),
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            PipelineError::Permanent(c, _) | PipelineError::Transient(c, _) => c,
        }
    }

    pub fn detail(&self) -> &str {
        match self {
            PipelineError::Permanent(_, d) | PipelineError::Transient(_, d) => d,
        }
    }

    pub fn is_permanent(&self) -> bool {
        matches!(self, PipelineError::Permanent(..))
    }
}

/// The processing step after verification. The real one is [`MediaProcessor`]; tests use
/// doubles.
#[async_trait]
pub trait Processor: Send + Sync {
    async fn process(&self, ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError>;
}

/// Dispatches by job kind to the media pipelines.
pub struct MediaProcessor;

#[async_trait]
impl Processor for MediaProcessor {
    async fn process(&self, ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
        match ctx.job.kind {
            JobKind::ProcessVideo => video::run(ctx).await,
            JobKind::ProcessImage => image::run(ctx).await,
            JobKind::ProcessModel => model::run(ctx).await,
            JobKind::ProcessFinal | JobKind::ProcessBrief => final_brief::run(ctx).await,
            other => Err(PipelineError::Permanent(
                "unsupported_type",
                format!("{} is not a file pipeline", other.key()),
            )),
        }
    }
}

/// Verify the original, then process it.
pub async fn run_pipeline(
    ctx: &JobCtx<'_>,
    processor: &dyn Processor,
) -> Result<Finished, PipelineError> {
    let sha256 = verify::verify(ctx).await?;
    if ctx.cancel.is_cancelled() {
        return Err(PipelineError::Transient("cancelled", String::new()));
    }
    let outcome = processor.process(ctx).await?;
    Ok(Finished { sha256, outcome })
}
