//! GLB pipeline: validation, Meshopt + KTX2 web and mobile models (Task 11).
//!
//! Stub until Task 11 lands: every model fails permanently with `unsupported_type`.

use super::{JobCtx, Outcome, PipelineError};

pub async fn run(_ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
    Err(PipelineError::Permanent(
        "unsupported_type",
        "the model pipeline is not built yet".into(),
    ))
}
