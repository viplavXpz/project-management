//! Final masters and brief files (D8, D9): stored as uploaded, so after verification (hash and
//! type, done by `run_pipeline`) there is nothing to produce.
//!
//! The thumbnail for brief images (D9) is added with the stills pipeline (Task 10), which owns
//! the image tools.

use super::{JobCtx, Outcome, PipelineError};

pub async fn run(_ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
    Ok(Outcome::default())
}
