//! Review fixture state `assigned` (Plan 4 Slice E), on top of `ctx.base` (the shared review):
//! four comments sent as round 1 (by the client lead; recorded by the Lead with
//! `no_client_login`), given by the Lead to the two artists in turn (the first and third to the
//! first artist). Adds `round_id`, `comment_ids`, `assignments` (`[{comment_id, user_id}]`).
//!
//! The send goes through Slice B's helper and the assignments through `db::assignments::assign`,
//! as the base's people in their own RLS context.

use db::tx::with_user;
use serde_json::{Value, json};

use super::{FixtureCtx, done};
use crate::error::ApiError;

/// Build `ctx.body.state` on the base; the JSON object's keys are added to the answer.
pub async fn build(ctx: &FixtureCtx<'_>) -> Result<Value, ApiError> {
    let (round, comments) = super::rounds::send_round(ctx, ctx.base.version, 4).await?;
    let lead = ctx.base.lead.id;
    let now = ctx.state.clock.now();
    let mut assignments = Vec::with_capacity(comments.len());
    for (i, comment) in comments.iter().enumerate() {
        let artist = ctx.base.artists[i % 2].id;
        let outcome = with_user(&ctx.state.db, lead, async |c| {
            db::assignments::assign(c, ctx.base.project, *comment, Some(artist), lead, now).await
        })
        .await?;
        done(outcome)?;
        assignments.push(json!({ "comment_id": comment, "user_id": artist }));
    }
    Ok(json!({ "round_id": round, "comment_ids": comments, "assignments": assignments }))
}
