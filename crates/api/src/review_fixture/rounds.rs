//! Review fixture states `sent`, `addressed`, `approved`, `extra_pending`, `recorded` (Plan 4 Slice B): a sent round; nine sent comments with eight addressed in a shared next version; an approved review; a pending extra round; a round recorded for the client.
//!
//! Foundation F4 created this file with the dispatcher; Slice B builds the states here, on
//! top of `ctx.base` (the shared review), through the db functions the API uses.

use serde_json::Value;

use super::{FixtureCtx, not_built};
use crate::error::ApiError;

/// Build `ctx.body.state` on the base; the JSON object's keys are added to the answer.
pub async fn build(ctx: &FixtureCtx<'_>) -> Result<Value, ApiError> {
    let _ = ctx;
    not_built()
}
