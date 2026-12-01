//! Review fixture state `model_pinned` (Plan 4 Slice C): a shared GLB with one sent pin comment
//! and its snapshot job queued.
//!
//! Needs `kind: "model"` (and a client login): the client lead sent comment `#1`, a pin on the
//! first item's `glb_web` rendition (mesh `Bottle/Cap` is a plain name: the committed fixture's
//! node names are only used for display, and a pin whose node is missing falls back to the
//! stored camera), in round 1. The snapshot job is queued the way Slice B's send queues it
//! (`snapshot:{comment}`); a browser test with the real worker and render service then finds the
//! studio card's snapshot, and one without finds the fallback picture.
//!
//! Written with the db fixtures (`StudioFixture::{round, comment}`, as the owner, like the other
//! slices' review states) because Slice B's `rounds::send` is not part of this slice; the rows
//! are the ones a send leaves.

use db::testing::NewComment;
use serde_json::{Value, json};
use uuid::Uuid;

use super::FixtureCtx;
use crate::error::ApiError;

/// Build `ctx.body.state` on the base; the JSON object's keys are added to the answer.
pub async fn build(ctx: &FixtureCtx<'_>) -> Result<Value, ApiError> {
    let base = ctx.base;
    if ctx.body.kind.as_deref() != Some("model") {
        return Err(ApiError::Unprocessable("model_pinned_needs_kind_model"));
    }
    let client = base
        .client_lead
        .as_ref()
        .ok_or(ApiError::Unprocessable("model_pinned_needs_client_login"))?;
    let item = base.items.first().ok_or(ApiError::NotFound)?;
    let s = db::testing::StudioFixture {
        admin: ctx.admin.clone(),
        id: base.studio,
    };

    let glb_web: Uuid = sqlx::query_scalar(
        "select id from app.renditions where file_id = $1 and kind = 'glb_web' \
         and superseded_at is null",
    )
    .bind(item.file)
    .fetch_optional(ctx.admin)
    .await?
    .ok_or(ApiError::Unprocessable("model_not_processed"))?;

    let round = s
        .round(base.version.as_uuid(), 1, client.id, false, None)
        .await?;
    let comment = s
        .comment(NewComment {
            body: "The cap is too shiny",
            ..NewComment::sent(item.item, client.id, round, 1)
        })
        .await?;
    let pin = json!({
        "rendition_id": glb_web, "mesh_path": "Bottle/Cap", "face_index": 12,
        "local_point": [0.0, 0.5, 0.0], "normal": [0.0, 1.0, 0.0],
        "eye": [0.0, 1.0, 4.0], "target": [0.0, 0.0, 0.0], "fov": 40.0,
        "render_mode": "shaded", "lighting": "studio", "exposure": 1.0,
        "approximate": false
    });
    sqlx::query(
        "update app.comments set anchor_kind = 'pin', pin = $2, frame_index = null, \
         fps_num = null, fps_den = null where id = $1",
    )
    .bind(comment)
    .bind(pin)
    .execute(ctx.admin)
    .await?;
    sqlx::query(
        "insert into app.jobs (studio_id, kind, payload, idempotency_key, run_after, max_attempts) \
         values ($1, 'comment_snapshot', $2, $3, now(), 4) on conflict do nothing",
    )
    .bind(base.studio.as_uuid())
    .bind(json!({ "comment_id": comment }))
    .bind(format!("snapshot:{comment}"))
    .execute(ctx.admin)
    .await?;
    Ok(json!({
        "pin_comment": comment,
        "round_id": round,
        "glb_web_rendition": glb_web,
        "pin_author": client.email,
    }))
}
