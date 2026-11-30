//! Review fixture states `overdue`, `final_released` (Plan 4 Slice D): feedback due two days ago; released finals after the final review's approval.
//!
//! Foundation F4 created this file with the dispatcher; Slice D builds the states here, on
//! top of `ctx.base` (the shared review), through the db functions the API uses.

use serde_json::Value;

use super::{FixtureCtx, not_built};
use crate::error::ApiError;

/// Build `ctx.body.state` on the base; the JSON object's keys are added to the answer.
pub async fn build(ctx: &FixtureCtx<'_>) -> Result<Value, ApiError> {
    let _ = ctx;
    not_built()
}
