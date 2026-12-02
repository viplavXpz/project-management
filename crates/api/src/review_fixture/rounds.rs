//! Review fixture states `sent`, `addressed`, `approved`, `extra_pending`, `recorded` (Plan 4
//! Slice B), on top of `ctx.base` (the shared review):
//!
//! - `sent`: three comments sent as round 1 (by the client lead; with `no_client_login`, logged
//!   and recorded by the Lead). Adds `round_id`, `comment_ids`.
//! - `addressed`: nine comments sent as round 1, then a next version (the same files carried
//!   over) that ticks eight of them, shared: "8 of 9 changes made". Adds `round_id`,
//!   `comment_ids`, `addressed_ids`, `next_version_id`, `next_client_number`.
//! - `approved`: the whole version approved (by the client lead, or recorded by the Lead).
//! - `extra_pending`: the round limit set to 0, then one comment sent as an extra round that
//!   waits for a Lead. Adds `round_id`, `request_id`, `comment_ids`.
//! - `recorded`: two logged comments recorded by the Lead as round 1 (agreed on a call
//!   today). Adds `round_id`, `comment_ids`.
//!
//! Sends, approvals, ticks and shares go through the db functions the API uses, as the base's
//! people in their own RLS context. Ruling (Slice B): the drafts and logged comments themselves
//! are written with the owner fixtures (`StudioFixture::comment`) until Slice A's
//! `comments::create_draft`/`create_logged` are merged; after that merge they switch to them.

use db::rounds::{RecordInput, SendInput, SendOutcome};
use db::testing::{NewComment, StudioFixture};
use db::tx::with_user;
use domain::ids::{CommentId, RoundId, UserId, VersionId};
use domain::media::VersionKind;
use domain::on_behalf::{Agreement, Channel};
use domain::planning::today_ist;
use domain::review::ClientPowers;
use serde_json::{Value, json};
use uuid::Uuid;

use super::{FixtureCtx, done};
use crate::error::ApiError;

/// Build `ctx.body.state` on the base; the JSON object's keys are added to the answer.
pub async fn build(ctx: &FixtureCtx<'_>) -> Result<Value, ApiError> {
    match ctx.body.state.as_str() {
        "sent" => {
            let (round, comments) = send_round(ctx, ctx.base.version, 3).await?;
            Ok(json!({ "round_id": round, "comment_ids": comments }))
        }
        "addressed" => addressed(ctx).await,
        "approved" => approved(ctx).await,
        "extra_pending" => {
            sqlx::query("update app.projects set round_limit = 0 where id = $1")
                .bind(ctx.base.project.as_uuid())
                .execute(ctx.admin)
                .await?;
            let (round, comments) = send_round(ctx, ctx.base.version, 1).await?;
            let request: Uuid =
                sqlx::query_scalar("select id from app.approval_requests where round_id = $1")
                    .bind(round.as_uuid())
                    .fetch_one(ctx.admin)
                    .await?;
            Ok(json!({ "round_id": round, "request_id": request, "comment_ids": comments }))
        }
        "recorded" => {
            let (round, comments) = record_round(ctx, ctx.base.version, 2).await?;
            Ok(json!({ "round_id": round, "comment_ids": comments }))
        }
        _ => Err(ApiError::Unprocessable("unknown_state")),
    }
}

fn fixture(ctx: &FixtureCtx<'_>) -> StudioFixture {
    StudioFixture {
        admin: ctx.admin.clone(),
        id: ctx.base.studio,
    }
}

const BODIES: [&str; 9] = [
    "Make the cap darker",
    "The logo is too small",
    "Warmer light on the bottle",
    "Slow the turn down",
    "Remove the reflection",
    "Sharper label text",
    "Less grain in the shadows",
    "Brighter background",
    "Hold the last frame longer",
];

/// `n` comments on the base items (round-robin), then one round: sent by the client lead, or
/// recorded by the Lead when nobody at the client signs in.
pub(super) async fn send_round(
    ctx: &FixtureCtx<'_>,
    version: VersionId,
    n: usize,
) -> Result<(RoundId, Vec<CommentId>), ApiError> {
    let Some(lead) = ctx.base.client_lead.as_ref() else {
        return record_round(ctx, version, n).await;
    };
    let s = fixture(ctx);
    let authors: Vec<UserId> = [Some(lead.id), ctx.base.reviewer.as_ref().map(|r| r.id)]
        .into_iter()
        .flatten()
        .collect();
    let mut ids = Vec::with_capacity(n);
    for i in 0..n {
        let item = ctx.base.items[i % ctx.base.items.len()].item;
        let id = s
            .comment(NewComment {
                body: BODIES[i % BODIES.len()],
                ..NewComment::draft(item, authors[i % authors.len()])
            })
            .await?;
        ids.push(CommentId(id));
    }
    let now = ctx.state.clock.now();
    let input = SendInput {
        version,
        expected_drafts: ids.clone(),
        expected_verdicts: vec![],
        approve_items: vec![],
        expected_join: None,
        chosen: None,
    };
    let powers = ClientPowers {
        comment: true,
        send: true,
        approve: true,
        request_extra: true,
    };
    let o = with_user(&ctx.state.db, lead.id, async |c| {
        db::rounds::send(c, ctx.base.project, lead.id, powers, &input, now).await
    })
    .await?;
    round_of(o).map(|r| (r, ids))
}

/// `n` logged comments recorded by the Lead as a round, agreed on a call today.
async fn record_round(
    ctx: &FixtureCtx<'_>,
    version: VersionId,
    n: usize,
) -> Result<(RoundId, Vec<CommentId>), ApiError> {
    let s = fixture(ctx);
    let lead = ctx.base.lead.id;
    let mut ids = Vec::with_capacity(n);
    for i in 0..n {
        let item = ctx.base.items[i % ctx.base.items.len()].item;
        ids.push(CommentId(
            s.logged_comment(item, lead, BODIES[i % BODIES.len()])
                .await?,
        ));
    }
    let now = ctx.state.clock.now();
    let agreed = Agreement {
        via: Channel::Call,
        agreed_on: today_ist(now),
        note: "Agreed on the review call.".into(),
    };
    let input = RecordInput {
        version,
        expected_logged: ids.clone(),
        verdicts: vec![],
        expected_verdicts: vec![],
        approve_items: vec![],
    };
    let o = with_user(&ctx.state.db, lead, async |c| {
        db::rounds::record_feedback(c, ctx.base.project, lead, &agreed, &input, now).await
    })
    .await?;
    round_of(o).map(|r| (r, ids))
}

fn round_of(o: SendOutcome) -> Result<RoundId, ApiError> {
    match o {
        SendOutcome::Sent { round: Some(r), .. } => Ok(r),
        SendOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        _ => Err(ApiError::Internal("fixture send did not make a round")),
    }
}

async fn addressed(ctx: &FixtureCtx<'_>) -> Result<Value, ApiError> {
    let (round, comments) = send_round(ctx, ctx.base.version, 9).await?;
    let lead = ctx.base.lead.id;
    let (project, milestone) = (ctx.base.project, ctx.base.milestone);
    let now = ctx.state.clock.now();
    let next = with_user(&ctx.state.db, lead, async |c| {
        done(
            db::versions::create_from(
                c,
                project,
                milestone,
                VersionKind::Review,
                Some("Fixture changes"),
                Some(ctx.base.version),
                lead,
                now,
            )
            .await?,
        )
    })
    .await?;
    let ticked: Vec<CommentId> = comments.iter().take(8).copied().collect();
    for id in &ticked {
        with_user(&ctx.state.db, lead, async |c| {
            done(db::addresses::mark(c, project, next, *id, lead, now).await?)
        })
        .await?;
    }
    let client_number = with_user(&ctx.state.db, lead, async |c| {
        done(db::versions::share(c, project, next, lead, now).await?)
    })
    .await?;
    let items: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "select id, slot_id, file_id from app.version_items where version_id = $1 order by position",
    )
    .bind(next.as_uuid())
    .fetch_all(ctx.admin)
    .await?;
    Ok(json!({
        "round_id": round,
        "comment_ids": comments,
        "addressed_ids": ticked,
        "next_version_id": next,
        "next_client_number": client_number,
        "next_items": items.iter().map(|(i, s, f)| json!({
            "item_id": i, "slot_id": s, "file_id": f,
        })).collect::<Vec<_>>(),
    }))
}

async fn approved(ctx: &FixtureCtx<'_>) -> Result<Value, ApiError> {
    let now = ctx.state.clock.now();
    let (project, version) = (ctx.base.project, ctx.base.version);
    let outcome = match ctx.base.client_lead.as_ref() {
        Some(cl) => {
            with_user(&ctx.state.db, cl.id, async |c| {
                db::rounds::approve_version(c, project, cl.id, version, now).await
            })
            .await?
        }
        None => {
            let lead = ctx.base.lead.id;
            let agreed = Agreement {
                via: Channel::Call,
                agreed_on: today_ist(now),
                note: "Approved on the review call.".into(),
            };
            with_user(&ctx.state.db, lead, async |c| {
                db::rounds::record_approval(c, project, lead, &agreed, version, now).await
            })
            .await?
            .0
        }
    };
    match outcome {
        db::rounds::ApproveOutcome::Approved { milestone_done } => {
            Ok(json!({ "milestone_done": milestone_done }))
        }
        db::rounds::ApproveOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        db::rounds::ApproveOutcome::NotFound => Err(ApiError::NotFound),
    }
}
