//! Review fixture states `assigned` (Plan 4 Slice E): a sent round with comments assigned to the two artists.
//!
//! Foundation F4 created this file with the dispatcher; Slice E builds the states here, on
//! top of `ctx.base` (the shared review), through the db functions the API uses.

use serde_json::Value;

use super::{FixtureCtx, not_built};
use crate::error::ApiError;

/// Build `ctx.body.state` on the base; the JSON object's keys are added to the answer.
pub async fn build(ctx: &FixtureCtx<'_>) -> Result<Value, ApiError> {
    let _ = ctx;
    not_built()
}
