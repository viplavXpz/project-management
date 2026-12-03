//! Carries out the shares whose 5 minutes are over (`db::share_queue`) and ends guest access that
//! has run out (`db::hand_over`), inside the API process: one small indexed query every
//! [`EVERY`]. Two API processes may run it at once (a release does that for a moment): the
//! database gives each share to one of them. Whatever was due while the API was down goes at the
//! start. The time is the app's clock.

use std::sync::{Arc, Mutex};
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, Utc};
use db::share_queue::Ran;
use domain::ids::VersionId;
use tokio::task::JoinSet;

use crate::AppState;

/// How often the runner looks.
pub const EVERY: StdDuration = StdDuration::from_secs(10);
/// The longest one share may take.
const ATTEMPT: StdDuration = StdDuration::from_secs(60);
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
    let guests = Arc::new(Mutex::new(None));
    let mut tick = tokio::time::interval(EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        #[cfg(feature = "test-endpoints")]
        let _running = crate::test_support::while_no_seed().await;
        let (s, g) = (state.clone(), guests.clone());
        guarded("waiting shares", async move { run_once(&s).await }).await;
        let s = state.clone();
        guarded("guest access", async move { end_guests(&s, &g).await }).await;
    }
}

/// `work` in a task of its own: a panic in it is logged and answered `None`, and never ends the
/// loop. Dropped (the process stops), it ends with its caller.
pub async fn guarded<T: Send + 'static>(
    what: &str,
    work: impl Future<Output = T> + Send + 'static,
) -> Option<T> {
    let mut task = JoinSet::new();
    task.spawn(work);
    match task.join_next().await? {
        Ok(done) => Some(done),
        Err(e) => {
            tracing::error!(what, "the share runner's work ended early: {e}");
            None
        }
    }
}

/// Every share due now, one transaction each, and what became of it. One that fails, panics or
/// hangs is logged and tried again at the next run, after the others, until it is given up 15
/// minutes after the first time (`share_queue::attempt_failed`); it never stops the others.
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
        let now = state.clock.now();
        let db = state.db.clone();
        let attempt = guarded("a waiting share", async move {
            tokio::time::timeout(ATTEMPT, db::share_queue::carry_out(&db, version, now)).await
        });
        match attempt.await {
            Some(Ok(Ok(ran))) => {
                tracing::info!(%version, ?ran, "waiting share");
                out.push((version, ran));
                continue;
            }
            Some(Ok(Err(e))) => tracing::error!(%version, "a waiting share failed: {e}"),
            Some(Err(_)) => tracing::error!(%version, "a waiting share took too long"),
            None => {}
        }
        match db::share_queue::attempt_failed(&state.db, version, now).await {
            Ok(true) => out.push((version, Ran::Refused("refused".into()))),
            Ok(false) => {}
            Err(e) => tracing::error!(%version, "could not note the failed share: {e}"),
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
