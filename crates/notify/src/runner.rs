//! The service loop: wake on `NOTIFY xp_notify` (written by the outbox triggers and alert
//! raisers at commit) or every 5 s (held sends falling due, retries, a missed notification),
//! fan out and deliver until nothing is due, run maintenance every 60 s, and touch the
//! heartbeat file while the loop makes progress.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use domain::clock::Clock;
use domain::planning::today_ist;
use sqlx::PgPool;
use sqlx::postgres::PgListener;
use tokio_util::sync::CancellationToken;

use crate::config::NotifierConfig;
use crate::deliver::drain;
use crate::maintenance;
use crate::senders::Senders;
use crate::{access, clashes, digest, late, reminders};

/// The channel the outbox triggers notify.
pub const CHANNEL: &str = "xp_notify";
pub const TICK: Duration = Duration::from_secs(5);
pub const MAINTENANCE_EVERY: Duration = Duration::from_secs(60);
const ALIVE_EVERY: Duration = Duration::from_secs(15);
/// The loop must have made progress this recently for the heartbeat file to be touched.
const LOOP_MAX_AGE_SECS: i64 = 60;

/// The IST day each daily scan last finished (in memory: after a restart the scan runs again
/// and its dedupe keys make that harmless, which is also how a missed 09:30 is caught up).
#[derive(Debug, Default)]
pub struct Scans {
    clashes: Option<NaiveDate>,
    digest: Option<NaiveDate>,
    reminders: Option<NaiveDate>,
    access: Option<NaiveDate>,
    late: Option<NaiveDate>,
}

impl Scans {
    /// Run every scan that is due and has not finished today. Called each maintenance tick
    /// (every 60 s); a scan acts only at or after its IST time (digest 09:00, clashes 09:15,
    /// reminders 09:30) and only on studio working days. The notice that a freelancer's access
    /// ends goes on any day (from 09:00 IST): the end date does not wait for Monday.
    pub async fn run(&mut self, db: &PgPool, origin: &str, now: DateTime<Utc>) {
        let today = today_ist(now);
        if self.digest != Some(today) && digest::due_now(now) {
            match digest::scan(db, origin, now).await {
                Ok(n) => {
                    self.digest = Some(today);
                    tracing::info!(rows = n, "digest scan");
                }
                Err(e) => tracing::warn!("digest scan failed: {e}"),
            }
        }
        if self.access != Some(today) && access::due_now(now) {
            match access::scan(db, now).await {
                Ok(n) => {
                    self.access = Some(today);
                    tracing::info!(rows = n, "access-ending scan");
                }
                Err(e) => tracing::warn!("access-ending scan failed: {e}"),
            }
        }
        if self.clashes != Some(today) && clashes::due_now(now) {
            match clashes::scan(db, now).await {
                Ok(n) => {
                    self.clashes = Some(today);
                    tracing::info!(rows = n, "double-booking scan");
                }
                Err(e) => tracing::warn!("double-booking scan failed: {e}"),
            }
        }
        if self.late != Some(today) && late::due_now(now) {
            match late::scan(db, now).await {
                Ok(n) => {
                    self.late = Some(today);
                    tracing::info!(rows = n, "delay warning scan");
                }
                Err(e) => tracing::warn!("delay warning scan failed: {e}"),
            }
        }
        if self.reminders != Some(today) && reminders::due_now(now) {
            match reminders::scan(db, now).await {
                Ok(n) => {
                    self.reminders = Some(today);
                    tracing::info!(rows = n, "reminder scan");
                }
                Err(e) => tracing::warn!("reminder scan failed: {e}"),
            }
        }
    }
}

/// A pool that logs in as `xp_notifier` (and refuses any other role).
pub async fn connect(url: &str, max: u32) -> Result<PgPool, String> {
    let pool = db::pool::guarded_pool_options(max, Duration::from_secs(10))
        .connect(url)
        .await
        .map_err(|e| format!("database: {e}"))?;
    let who: String = sqlx::query_scalar("select current_user::text")
        .fetch_one(&pool)
        .await
        .map_err(|e| format!("database: {e}"))?;
    if who != "xp_notifier" {
        return Err(format!(
            "NOTIFIER_DATABASE_URL must log in as xp_notifier (got {who})"
        ));
    }
    Ok(pool)
}

/// Run until `shutdown`. Several notifiers may run at once: every claim is skip-locked.
pub async fn run(
    cfg: NotifierConfig,
    senders: Senders,
    clock: Arc<dyn Clock>,
    shutdown: CancellationToken,
) -> Result<(), String> {
    let pool_size = u32::try_from(cfg.send_concurrency).unwrap_or(4) + 4;
    let db = connect(&cfg.database_url, pool_size).await?;
    let mut listener = PgListener::connect_with(&db)
        .await
        .map_err(|e| format!("listen: {e}"))?;
    listener
        .listen(CHANNEL)
        .await
        .map_err(|e| format!("listen: {e}"))?;

    let alive = Arc::new(AtomicI64::new(chrono::Utc::now().timestamp()));
    let heartbeat = tokio::spawn(alive_loop(
        db.clone(),
        alive.clone(),
        cfg.heartbeat_file.clone(),
        shutdown.clone(),
    ));
    let mut last_maintenance: Option<tokio::time::Instant> = None;
    let mut scans = Scans::default();
    tracing::info!(
        email_live = cfg.email_live,
        whatsapp_live = cfg.whatsapp_live,
        "notifier started"
    );
    while !shutdown.is_cancelled() {
        match drain(&db, &senders, &cfg, clock.now()).await {
            Ok((f, d)) => {
                alive.store(chrono::Utc::now().timestamp(), Ordering::Relaxed);
                if f.claimed > 0 || d.claimed > 0 {
                    tracing::info!(
                        outbox = f.claimed,
                        notices = f.notices,
                        sends = f.sends,
                        sent = d.sent,
                        retried = d.retried,
                        failed = d.failed,
                        fell_back = d.fell_back,
                        cancelled = d.cancelled,
                        "notify pass"
                    );
                }
            }
            Err(e) => tracing::warn!("notify pass failed: {e}"),
        }
        if last_maintenance.is_none_or(|t| t.elapsed() >= MAINTENANCE_EVERY) {
            match maintenance::tick(&db, clock.now()).await {
                Ok(_) => last_maintenance = Some(tokio::time::Instant::now()),
                Err(e) => tracing::warn!("notify maintenance failed: {e}"),
            }
            scans.run(&db, &cfg.app_origin, clock.now()).await;
            // S3: pause notification email when bounces or complaints near SES's limits.
            if let Err(e) = maintenance::email_guard(&db, clock.now()).await {
                tracing::warn!("email rate guard failed: {e}");
            }
        }
        tokio::select! {
            n = listener.recv() => {
                if let Err(e) = n {
                    // The listener reconnects by itself; wait a tick so a dead database is not
                    // hammered.
                    tracing::warn!("listen: {e}");
                    tokio::time::sleep(TICK).await;
                }
            }
            _ = tokio::time::sleep(TICK) => {}
            _ = shutdown.cancelled() => {}
        }
    }
    shutdown.cancel();
    let _ = heartbeat.await;
    db.close().await;
    tracing::info!("notifier stopped");
    Ok(())
}

/// Touch the heartbeat file while the database answers and the loop makes progress.
async fn alive_loop(db: PgPool, alive: Arc<AtomicI64>, file: PathBuf, shutdown: CancellationToken) {
    while !shutdown.is_cancelled() {
        let age = chrono::Utc::now().timestamp() - alive.load(Ordering::Relaxed);
        if age > LOOP_MAX_AGE_SECS {
            tracing::warn!(
                age,
                "the notify loop made no progress; heartbeat not renewed"
            );
        } else if sqlx::query("select 1").execute(&db).await.is_ok()
            && let Err(e) = std::fs::write(&file, b"")
        {
            tracing::warn!(error = %e, "could not write the heartbeat file");
        }
        tokio::select! {
            _ = tokio::time::sleep(ALIVE_EVERY) => {}
            _ = shutdown.cancelled() => {}
        }
    }
}
