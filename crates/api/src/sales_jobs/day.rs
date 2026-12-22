//! Sales jobs of the rep's day (lane B):
//!
//! - `day.morning` (recurring, every 15 minutes): the morning hand-out. Each SDR with a market
//!   whose own clock has passed 06:00 is topped up once for their day, on their working days and
//!   when they are not away, with fresh leads of their market only. The sales manager and Admins
//!   who take leads get none unless they are given a market and a target (22 Dec 2026).
//! - `day.top_up` (on demand, payload `{ rep_id }`): a rep asked for more fresh leads.
//! - `day.cover_tick` (recurring, every 15 minutes): covers start and end by the clock's date
//!   in the covered rep's zone.
//! - `day.reshuffle` (on demand, payload `{ person_id }`): a person's tries ran out for the first
//!   time; they move to another rep when one fits (`db::sales::followups::reshuffle`).
//!
//! Every handler runs in the system context and takes "now" from the job (the runner's clock).

use db::sales::jobs::JobCtx;
use db::sales::{access, day as dbday};
use domain::ids::UserId;
use domain::sales::day::zone_or_default;

use super::{BoxFuture, Handler, JobError, Periodic};
use crate::AppState;

pub const MORNING: &str = "day.morning";
pub const TOP_UP: &str = "day.top_up";
pub const COVER_TICK: &str = "day.cover_tick";
pub const RESHUFFLE: &str = db::sales::followups::RESHUFFLE_JOB;

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        (MORNING, morning as Handler),
        (TOP_UP, top_up as Handler),
        (COVER_TICK, cover_tick as Handler),
        (RESHUFFLE, reshuffle as Handler),
    ]
}

pub fn periodic() -> Vec<Periodic> {
    vec![
        Periodic {
            kind: MORNING,
            every: chrono::Duration::minutes(15),
        },
        Periodic {
            kind: COVER_TICK,
            every: chrono::Duration::minutes(15),
        },
    ]
}

fn retry(e: sqlx::Error) -> JobError {
    JobError::Retry(e.to_string())
}

fn morning(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        db::sales::with_system(&state.db, ctx.studio, async |c| {
            // Who has no market is skipped by the top-up itself.
            let due: Vec<UserId> = access::sales_reps(c, ctx.studio)
                .await?
                .into_iter()
                .filter(|r| {
                    let zone = zone_or_default(Some(&r.time_zone), None);
                    ctx.now.with_timezone(&zone).time() >= dbday::topup::morning_time()
                })
                .map(|r| r.user_id)
                .collect();
            dbday::topup::top_up(c, ctx.studio, &due, ctx.now, true).await
        })
        .await
        .map_err(retry)?;
        Ok(())
    })
}

fn top_up(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        let Some(rep) = ctx
            .payload
            .get("rep_id")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<uuid::Uuid>().ok())
        else {
            return Err(JobError::Dead("no rep_id".into()));
        };
        db::sales::with_system(&state.db, ctx.studio, async |c| {
            let reps = access::sales_reps(c, ctx.studio).await?;
            if !reps.iter().any(|r| r.user_id.as_uuid() == rep) {
                return Ok(Vec::new());
            }
            dbday::topup::top_up(c, ctx.studio, &[UserId(rep)], ctx.now, false).await
        })
        .await
        .map_err(retry)?;
        Ok(())
    })
}

fn cover_tick(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        db::sales::with_system(&state.db, ctx.studio, async |c| {
            dbday::cover::tick(c, ctx.studio, ctx.now).await
        })
        .await
        .map_err(retry)?;
        Ok(())
    })
}

fn reshuffle(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        let Some(person) = ctx
            .payload
            .get("person_id")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<uuid::Uuid>().ok())
        else {
            return Err(JobError::Dead("no person_id".into()));
        };
        db::sales::with_system(&state.db, ctx.studio, async |c| {
            db::sales::followups::reshuffle(
                c,
                ctx.studio,
                domain::sales::ids::SalesPersonId(person),
                ctx.now,
            )
            .await
        })
        .await
        .map_err(retry)?;
        Ok(())
    })
}
