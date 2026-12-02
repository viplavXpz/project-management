//! Review fixture states `drafts`, `logged` (Plan 4 Slice A): three drafts by two client
//! people (one held back); two logged comments by the Lead.
//!
//! Built on top of `ctx.base` (the shared review) through the db functions the API uses, as
//! the people of the base in their own RLS context.
//!
//! - `drafts`: the client lead writes two drafts (a point and a rectangle on the first item),
//!   the reviewer one (the whole item); the client lead leaves the reviewer's out of the send.
//!   Answers `{drafts: [id, id, id], held_back: id}`. Needs client people (`422
//!   fixture_needs_client` with `no_client_login`).
//! - `logged`: the Lead logs two points on the first item. Answers `{logged: [id, id]}`.
//!
//! On video the marks sit on frames 12, 24 and 36 (the fixture is longer than that); stills
//! and models take no frame.

use db::comments::NewComment;
use db::tx::with_user;
use domain::ids::{UserId, VersionItemId};
use domain::review::{AnchorInput, Mark, Norm, NormRect};
use serde_json::{Value, json};

use super::{FixtureCtx, done};
use crate::error::ApiError;

fn anchor(ctx: &FixtureCtx<'_>, mark: Mark, frame: u64) -> AnchorInput {
    let video = ctx.body.kind.as_deref().unwrap_or("video") == "video";
    AnchorInput {
        mark,
        frame: video.then_some(frame),
        range: None,
    }
}

/// Model items take whole-item marks only (pins are Slice C's).
fn mark(ctx: &FixtureCtx<'_>, m: Mark) -> Mark {
    if ctx.body.kind.as_deref() == Some("model") {
        Mark::Whole
    } else {
        m
    }
}

async fn write(
    ctx: &FixtureCtx<'_>,
    who: UserId,
    logged: bool,
    body: &str,
    a: AnchorInput,
) -> Result<domain::ids::CommentId, ApiError> {
    let base = ctx.base;
    let item = base
        .items
        .first()
        .ok_or(ApiError::Internal("fixture has no item"))?;
    let now = ctx.state.clock.now();
    let new = NewComment {
        version: base.version,
        item: VersionItemId(item.item),
        body,
        anchor: a,
        reopens: None,
        whole_version: false,
    };
    with_user(&ctx.state.db, who, async |c| {
        let out = if logged {
            db::comments::create_logged(c, base.project, who, &new, now).await?
        } else {
            db::comments::create_draft(c, base.project, who, &new, now).await?
        };
        done(out)
    })
    .await
}

/// Build `ctx.body.state` on the base; the JSON object's keys are added to the answer.
pub async fn build(ctx: &FixtureCtx<'_>) -> Result<Value, ApiError> {
    let base = ctx.base;
    match ctx.body.state.as_str() {
        "drafts" => {
            let (Some(lead), Some(reviewer)) = (&base.client_lead, &base.reviewer) else {
                return Err(ApiError::Unprocessable("fixture_needs_client"));
            };
            let a = write(
                ctx,
                lead.id,
                false,
                "Make the cap darker",
                anchor(ctx, mark(ctx, Mark::Point(Norm { x: 0.42, y: 0.3 })), 12),
            )
            .await?;
            let b = write(
                ctx,
                lead.id,
                false,
                "Crop tighter on the label",
                anchor(
                    ctx,
                    mark(
                        ctx,
                        Mark::Rect(NormRect {
                            x: 0.2,
                            y: 0.2,
                            w: 0.3,
                            h: 0.25,
                        }),
                    ),
                    24,
                ),
            )
            .await?;
            let c = write(
                ctx,
                reviewer.id,
                false,
                "The music feels too loud",
                anchor(ctx, Mark::Whole, 36),
            )
            .await?;
            let now = ctx.state.clock.now();
            with_user(&ctx.state.db, lead.id, async |conn| {
                done(db::comments::set_held_back(conn, base.project, c, lead.id, true, now).await?)
            })
            .await?;
            Ok(json!({ "drafts": [a, b, c], "held_back": c }))
        }
        "logged" => {
            let a = write(
                ctx,
                base.lead.id,
                true,
                "From the call: brighten the label",
                anchor(ctx, mark(ctx, Mark::Point(Norm { x: 0.6, y: 0.5 })), 12),
            )
            .await?;
            let b = write(
                ctx,
                base.lead.id,
                true,
                "From the call: slower push-in",
                anchor(ctx, mark(ctx, Mark::Point(Norm { x: 0.3, y: 0.7 })), 24),
            )
            .await?;
            Ok(json!({ "logged": [a, b] }))
        }
        _ => Err(ApiError::Unprocessable("unknown_state")),
    }
}
