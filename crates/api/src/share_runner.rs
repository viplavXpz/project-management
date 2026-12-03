//! Carries out the shares whose 5 minutes are over (`db::share_queue`) and ends guest access that
//! has run out (`db::hand_over`), inside the API process: one small indexed query every
//! [`EVERY`]. Two API processes may run it at once (a release does that for a moment): the
//! database gives each share to one of them. Whatever was due while the API was down goes at the
//! start. The time is the app's clock.

use std::sync::Mutex;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Utc};
use db::share_queue::Ran;
use domain::ids::VersionId;

use crate::AppState;

/// How often the runner looks.
pub const EVERY: StdDuration = StdDuration::from_secs(10);
/// How often it ends guest access at most.
const GUESTS_EVERY_SECS: i64 = 60;

/// How long a share waits before the client gets it.
pub fn hold(state: &AppState) -> Duration {
    #[cfg(feature = "test-endpoints")]
    if let Some(secs) = crate::test_support::share_hold() {
        return Duration::seconds(secs);
    }
    Duration::seconds(state.config.share_hold_secs)
}

/// Until the process stops.
pub async fn run(state: AppState) {
    let guests = Mutex::new(None);
    let mut tick = tokio::time::interval(EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        #[cfg(feature = "test-endpoints")]
        let _running = crate::test_support::while_no_seed().await;
        run_once(&state).await;
        end_guests(&state, &guests).await;
    }
}

/// Every share due now, one transaction each, and what became of it. A failure is logged and
/// tried again at the next run; it never stops the others.
pub async fn run_once(state: &AppState) -> Vec<(VersionId, Ran)> {
    let due = match db::share_queue::due(&state.db, state.clock.now()).await {
        Ok(due) => due,
        Err(e) => {
            tracing::error!("could not look for waiting shares: {e}");
            return vec![];
        }
    };
    let mut out = Vec::with_capacity(due.len());
    for version in due {
        match db::share_queue::carry_out(&state.db, version, state.clock.now()).await {
            Ok(ran) => {
                tracing::info!(%version, ?ran, "waiting share");
                out.push((version, ran));
            }
            Err(e) => tracing::error!(%version, "a waiting share failed, it is tried again: {e}"),
        }
    }
    out
}

/// Ends the access of guests with nothing left, at most once a minute.
pub async fn end_guests(state: &AppState, last: &Mutex<Option<DateTime<Utc>>>) {
    let now = state.clock.now();
    {
        let Ok(mut last) = last.lock() else { return };
        if last.is_some_and(|at| now - at < Duration::seconds(GUESTS_EVERY_SECS)) {
            return;
        }
        *last = Some(now);
    }
    let ended = async {
        let mut tx = state.db.begin().await?;
        let n = db::hand_over::release_spent_guests(&mut tx, now).await?;
        tx.commit().await?;
        Ok::<_, sqlx::Error>(n)
    };
    match ended.await {
        Ok(0) => {}
        Ok(n) => tracing::info!(ended = n, "guest access ended"),
        Err(e) => tracing::error!("could not end guest access: {e}"),
    }
}
