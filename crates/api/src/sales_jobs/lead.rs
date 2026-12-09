//! Sales jobs of the sales lead's area (lane H, and the follow-ups of Dec 2026):
//!
//! - `lead.to_closer` (on demand, payload `{ person_id }`): a lead reached DC and a closer is
//!   set; the lead (with their company) goes to the closer (`db::sales::followups::to_closer`).
//!
//! Every handler runs in the system context and takes "now" from the job.

use db::sales::jobs::JobCtx;

use super::{BoxFuture, Handler, JobError, Periodic};
use crate::AppState;

pub const TO_CLOSER: &str = db::sales::followups::CLOSER_JOB;

pub fn handlers() -> Vec<(&'static str, Handler)> {
    vec![(TO_CLOSER, to_closer as Handler)]
}

pub fn periodic() -> Vec<Periodic> {
    Vec::new()
}

fn to_closer(state: AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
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
            db::sales::followups::to_closer(
                c,
                ctx.studio,
                domain::sales::ids::SalesPersonId(person),
                ctx.now,
            )
            .await
        })
        .await
        .map_err(|e| JobError::Retry(e.to_string()))?;
        Ok(())
    })
}
