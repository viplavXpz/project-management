//! Review fixture states `overdue`, `final_released` (Plan 4 Slice D), on top of `ctx.base`
//! (the shared review):
//!
//! - `overdue`: the shared review's feedback was due two days ago (IST): the client holds it,
//!   the studio reads "Client · 2 days overdue". Adds `feedback_due_on`.
//! - `final_ready`: the plan is confirmed and a final with one ready master waits on the
//!   Delivery milestone (created when missing); the review is not approved, so the release is
//!   refused `not_approved` naming it. Adds `delivery_milestone_id`, `final_version_id`.
//! - `final_released`: the plan is confirmed; the review is approved (by the client lead, or
//!   recorded by the Lead with `no_client_login`), which makes it the final review when the
//!   project has no Delivery review; a final with one ready master on the Delivery milestone
//!   (created when missing) is released. Adds `delivery_milestone_id`, `final_version_id`.
//!
//! Approvals, items and the release go through the db functions the API uses, as the base's
//! people in their own RLS context.

use chrono::{Datelike, Duration, Weekday};
use db::rounds::ApproveOutcome;
use db::testing::{NewFile, StudioFixture};
use db::tx::with_user;
use db::versions::{FileRef, ItemInput};
use domain::ids::{FileId, MilestoneId, SlotId};
use domain::media::VersionKind;
use domain::on_behalf::{Agreement, Channel};
use domain::planning::{MilestoneKind, today_ist};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{FixtureCtx, done};
use crate::error::ApiError;

/// Build `ctx.body.state` on the base; the JSON object's keys are added to the answer.
pub async fn build(ctx: &FixtureCtx<'_>) -> Result<Value, ApiError> {
    match ctx.body.state.as_str() {
        "overdue" => overdue(ctx).await,
        "final_ready" => final_version(ctx, false).await,
        "final_released" => final_version(ctx, true).await,
        _ => Err(ApiError::Unprocessable("unknown_state")),
    }
}

fn fixture(ctx: &FixtureCtx<'_>) -> StudioFixture {
    StudioFixture {
        admin: ctx.admin.clone(),
        id: ctx.base.studio,
    }
}

async fn overdue(ctx: &FixtureCtx<'_>) -> Result<Value, ApiError> {
    // At least two days ago and on a weekday: a feedback day on a day off counts as the next
    // working day (NOTIFY-11), which would change the number of days with the day of the week.
    let today = today_ist(ctx.state.clock.now());
    let mut due = today - Duration::days(2);
    while matches!(due.weekday(), Weekday::Sat | Weekday::Sun) {
        due -= Duration::days(1);
    }
    fixture(ctx)
        .set_feedback_due(ctx.base.version.as_uuid(), due)
        .await?;
    Ok(json!({ "feedback_due_on": due, "overdue_days": (today - due).num_days() }))
}

async fn final_version(ctx: &FixtureCtx<'_>, release: bool) -> Result<Value, ApiError> {
    let b = ctx.base;
    let now = ctx.state.clock.now();
    let s = fixture(ctx);
    s.confirm_plan(b.project, b.lead.id).await?;
    // The review's approval: the client's own, or recorded for them.
    let approved = if !release {
        ApproveOutcome::Approved {
            milestone_done: false,
        }
    } else {
        match &b.client_lead {
            Some(cl) => {
                with_user(&ctx.state.db, cl.id, async |c| {
                    db::rounds::approve_version(c, b.project, cl.id, b.version, now).await
                })
                .await?
            }
            None => {
                let agreed = Agreement {
                    via: Channel::Call,
                    agreed_on: today_ist(now),
                    note: "Approved on the review call.".to_string(),
                };
                with_user(&ctx.state.db, b.lead.id, async |c| {
                    db::rounds::record_approval(c, b.project, b.lead.id, &agreed, b.version, now)
                        .await
                })
                .await?
                .0
            }
        }
    };
    match approved {
        ApproveOutcome::Approved { .. } => {}
        ApproveOutcome::Refused(code) => return Err(ApiError::Unprocessable(code)),
        ApproveOutcome::NotFound => return Err(ApiError::NotFound),
    }
    // The Delivery milestone, after every other one.
    let existing: Option<Uuid> = sqlx::query_scalar(
        "select id from app.milestones where project_id = $1 and kind = 'delivery' \
         order by position limit 1",
    )
    .bind(b.project.as_uuid())
    .fetch_optional(ctx.admin)
    .await?;
    let delivery = match existing {
        Some(id) => MilestoneId(id),
        None => {
            let position: i32 = sqlx::query_scalar(
                "select coalesce(max(position), 0) + 1 from app.milestones where project_id = $1",
            )
            .bind(b.project.as_uuid())
            .fetch_one(ctx.admin)
            .await?;
            let today = today_ist(now);
            s.milestone(
                b.project,
                position,
                "Delivery",
                MilestoneKind::Delivery,
                today + Duration::days(8),
                today + Duration::days(10),
            )
            .await?
        }
    };
    let master = s
        .file(NewFile::ready(b.project, "final", "master.mp4", b.lead.id))
        .await?;
    let slot = SlotId(
        s.slot(
            delivery,
            900,
            &format!("Master {}", &Uuid::now_v7().simple().to_string()[24..]),
            b.lead.id,
        )
        .await?,
    );
    let fin = with_user(&ctx.state.db, b.lead.id, async |c| {
        let v = done(
            db::versions::create(
                c,
                b.project,
                delivery,
                VersionKind::Final,
                None,
                b.lead.id,
                now,
            )
            .await?,
        )?;
        done(
            db::versions::put_item(
                c,
                b.project,
                v,
                ItemInput {
                    slot,
                    file: FileRef::Uploaded(FileId(master)),
                },
                b.lead.id,
                now,
            )
            .await?,
        )?;
        if release {
            done(db::versions::release(c, b.project, v, b.lead.id, now).await?)?;
        }
        Ok::<_, ApiError>(v)
    })
    .await?;
    Ok(json!({ "delivery_milestone_id": delivery, "final_version_id": fin }))
}
