//! Video pipeline: frame-exact H.264 proxies, sprite strip and poster (Task 9).
//!
//! Stub until Task 9 lands: every video fails permanently with `unsupported_type`.

use super::{JobCtx, Outcome, PipelineError};

pub async fn run(_ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
    Err(PipelineError::Permanent(
        "unsupported_type",
        "the video pipeline is not built yet".into(),
    ))
}
