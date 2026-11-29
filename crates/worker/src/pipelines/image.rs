//! Stills pipeline: web images, EXR tone-mapping, PSD flattening (Task 10).
//!
//! Stub until Task 10 lands: every image fails permanently with `unsupported_type`.

use super::{JobCtx, Outcome, PipelineError};

pub async fn run(_ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
    Err(PipelineError::Permanent(
        "unsupported_type",
        "the stills pipeline is not built yet".into(),
    ))
}
