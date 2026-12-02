//! Maintenance jobs and the scheduler.
//!
//! - `expire_uploads` (every 10 minutes, per studio): aborts expired multipart uploads and
//!   resolves sessions stuck in `completing` (`db::worker_side::expire_uploads`).
//! - `gc_objects` (hourly, per studio): queues the objects of files soft-deleted 30 days ago,
//!   then deletes every due key of the GC queue from storage.
//! - [`tick`] (every pool, every 30 s): requeues jobs whose lease expired and fails the files
//!   of jobs that went to the dead letter.
//! - [`schedule`] (general pool, every minute) also deletes finished jobs past their retention
//!   (`db::worker_side::purge_old_jobs`: 30 days, 90 for failed and dead ones) and sign-in rows
//!   past theirs (`db::auth_hygiene::purge`, Plan 8 H6).

use std::sync::Arc;

use chrono::{DateTime, Timelike, Utc};
use db::jobs::{self, Claimed, NewJob};
use db::worker_side::{self, StoreVerdict, UploadCheck, UploadCheckKind};
use domain::clock::Clock;
use domain::ids::StudioId;
use domain::media::JobKind;
use sqlx::PgPool;
use storage::{ObjectStore, StorageError};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::pipelines::PipelineError;

/// Keys deleted per GC batch.
const GC_BATCH: i64 = 200;
/// Maintenance runs before the pipelines (lower is first).
const MAINTENANCE_PRIORITY: i16 = 50;

/// Run a maintenance job. Returns how many sessions or objects it changed.
pub async fn run_job(
    job: &Claimed,
    db: &PgPool,
    store: Arc<dyn ObjectStore>,
    clock: &dyn Clock,
    cancel: &CancellationToken,
) -> Result<u64, PipelineError> {
    let studio = job
        .payload
        .get("studio_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .map(StudioId)
        .ok_or_else(|| PipelineError::Permanent("bad_payload", String::new()))?;
    let db_err = |e: sqlx::Error| PipelineError::Transient("database", e.to_string());
    match job.kind {
        JobKind::ExpireUploads => expire_uploads(db, store, studio, clock.now())
            .await
            .map_err(db_err),
        JobKind::GcObjects => gc_objects(db, store.as_ref(), studio, clock, cancel).await,
        other => Err(PipelineError::Permanent(
            "unsupported_type",
            format!("{} is not a maintenance job", other.key()),
        )),
    }
}

/// See `db::worker_side::expire_uploads`; this supplies the storage side.
pub async fn expire_uploads(
    db: &PgPool,
    store: Arc<dyn ObjectStore>,
    studio: StudioId,
    now: DateTime<Utc>,
) -> Result<u64, sqlx::Error> {
    worker_side::expire_uploads(
        db,
        studio,
        move |c: UploadCheck| {
            let store = store.clone();
            async move {
                check_upload(store.as_ref(), &c)
                    .await
                    .map_err(|e| e.to_string())
            }
        },
        now,
    )
    .await
}

async fn check_upload(
    store: &dyn ObjectStore,
    c: &UploadCheck,
) -> Result<StoreVerdict, StorageError> {
    match c.kind {
        UploadCheckKind::Expired => {
            store
                .abort_multipart(&c.object_key, &c.s3_upload_id)
                .await?;
            Ok(StoreVerdict::Gone)
        }
        UploadCheckKind::StuckCompleting => {
            if let Some(meta) = store.head(&c.object_key).await? {
                return Ok(StoreVerdict::Present { size: meta.size });
            }
            match store.list_parts(&c.object_key, &c.s3_upload_id).await {
                Ok(_) => Ok(StoreVerdict::Pending),
                Err(StorageError::NoSuchUpload | StorageError::NotFound) => Ok(StoreVerdict::Gone),
                Err(e) => Err(e),
            }
        }
    }
}

/// Queue the objects of long-deleted files, then delete every due key of `studio`.
pub async fn gc_objects(
    db: &PgPool,
    store: &dyn ObjectStore,
    studio: StudioId,
    clock: &dyn Clock,
    cancel: &CancellationToken,
) -> Result<u64, PipelineError> {
    let db_err = |e: sqlx::Error| PipelineError::Transient("database", e.to_string());
    worker_side::queue_purged_files(db, studio, clock.now())
        .await
        .map_err(db_err)?;
    let mut deleted = 0;
    loop {
        if cancel.is_cancelled() {
            return Ok(deleted);
        }
        let batch = worker_side::take_gc_batch(db, studio, clock.now(), GC_BATCH)
            .await
            .map_err(db_err)?;
        if batch.is_empty() {
            return Ok(deleted);
        }
        let mut done = Vec::with_capacity(batch.len());
        let mut failure = None;
        for key in &batch {
            match store.delete(key).await {
                Ok(()) => done.push(key.clone()),
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
        }
        worker_side::forget_gc(db, &done).await.map_err(db_err)?;
        deleted += done.len() as u64;
        if let Some(e) = failure {
            return Err(PipelineError::Transient(
                "storage_unavailable",
                e.to_string(),
            ));
        }
    }
}

/// Plan 8 H3 (D6): delete the decision-history exports past their 24 hours and queue their
/// objects (the HTML and the PDF) for the collector at once. Returns how many objects were
/// queued (two per export).
pub async fn sweep_exports(db: &PgPool, now: DateTime<Utc>) -> Result<usize, sqlx::Error> {
    let keys = db::exports::worker_sweep(db, now).await?;
    let mut by_studio: std::collections::BTreeMap<StudioId, Vec<String>> = Default::default();
    for (studio, key) in &keys {
        by_studio.entry(*studio).or_default().push(key.clone());
    }
    for (studio, keys) in by_studio {
        worker_side::queue_gc(db, studio, &keys, "export_expired", now).await?;
    }
    Ok(keys.len())
}

/// Enqueue the periodic maintenance jobs of every studio: `expire_uploads` once per
/// 10-minute window and `gc_objects` once per hour (the idempotency key names the window, so
/// every worker may call this), and purge old finished jobs. Returns how many studios were
/// scheduled.
pub async fn schedule(db: &PgPool, now: DateTime<Utc>) -> Result<usize, sqlx::Error> {
    let purged = worker_side::purge_old_jobs(db, now).await?;
    if purged > 0 {
        tracing::info!(purged, "deleted finished jobs past their retention");
    }
    let expired = sweep_exports(db, now).await?;
    if expired > 0 {
        tracing::info!(expired, "deleted expired decision-history exports");
    }
    // Plan 8 H6: sign-in rows past their retention (README launch blocker).
    let auth = db::auth_hygiene::purge(db, now).await?;
    if auth.total() > 0 {
        tracing::info!(
            challenges = auth.challenges,
            send_log = auth.send_log,
            sessions = auth.sessions,
            invite_log = auth.invite_log,
            "deleted sign-in rows past their retention"
        );
    }
    let studios = worker_side::studios(db).await?;

    let hour = now.format("%Y-%m-%dT%H").to_string();
    let window = format!("{hour}:{}", now.minute() / 10);
    let mut conn = db.acquire().await?;
    for studio in &studios {
        let payload = serde_json::json!({ "studio_id": studio.as_uuid() });
        for (kind, key) in [
            (JobKind::ExpireUploads, format!("expire_uploads:{window}")),
            (JobKind::GcObjects, format!("gc_objects:{hour}")),
        ] {
            jobs::enqueue(
                &mut conn,
                *studio,
                &NewJob {
                    kind,
                    payload: payload.clone(),
                    idempotency_key: &key,
                    priority: MAINTENANCE_PRIORITY,
                    run_after: now,
                },
                now,
            )
            .await?;
        }
    }
    Ok(studios.len())
}

/// Tell the watchdog how much room this pool's scratch disk has (`app.ops_disk_report`, the one
/// ops function `xp_worker` may call; Plan 8 H7). Alerting on it is the watchdog's job.
pub async fn report_scratch(
    db: &PgPool,
    pool: domain::media::Pool,
    root: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let free = i64::try_from(fs2::available_space(root)?)?;
    let total = i64::try_from(fs2::total_space(root)?)?.max(1);
    let mut conn = db.acquire().await?;
    db::ops::report_disk(&mut conn, &format!("scratch:{}", pool.key()), free, total).await?;
    Ok(())
}

/// A reservation younger than this is never judged: its job may be between claim and start.
const RESERVATION_MIN_AGE: std::time::Duration = std::time::Duration::from_secs(120);

/// Free the scratch reservations and job directories whose job holds no live lease (RACE-4: a
/// worker killed with a container id that is never used again). Returns how many were removed.
pub async fn reclaim_scratch(
    db: &PgPool,
    root: &std::path::Path,
    now: DateTime<Utc>,
) -> Result<u64, Box<dyn std::error::Error + Send + Sync>> {
    // List first, ask the database second: a reservation that exists was made after its job
    // was claimed, so a job missing from the answer really has no lease.
    let entries = crate::scratch::reservation_entries(root)?;
    if entries.is_empty() {
        return Ok(0);
    }
    let ids: Vec<Uuid> = entries.iter().map(|e| e.job).collect();
    let live = jobs::live_leases(db, &ids, now).await?;
    let removed = crate::scratch::reclaim_orphans(root, &entries, &live, RESERVATION_MIN_AGE)?;
    if removed > 0 {
        tracing::warn!(removed, "freed scratch reservations of jobs nobody runs");
    }
    Ok(removed)
}

/// Requeue expired leases and fail the files of dead jobs.
pub async fn tick(db: &PgPool, now: DateTime<Utc>) -> Result<(), sqlx::Error> {
    let reaped = jobs::reap_expired(db, now).await?;
    if reaped > 0 {
        tracing::warn!(reaped, "requeued jobs whose lease expired");
    }
    worker_side::fail_stranded_files(db).await?;
    Ok(())
}
