//! The media worker's queries (role `xp_worker`, no user context; migration 0017 grants).
//!
//! - [`file_for_job`] / [`mark_processing`]: what a pipeline job needs to know about its file.
//! - [`commit_success`] / [`commit_failure`] / [`cancel_job`]: the result commit (Concurrency
//!   rule 5). One transaction locks the file row, then checks the job's fencing token
//!   (`jobs::lock_fenced`, lock order file -> job), and writes the renditions, the file result
//!   and the job state together. A lost lease writes nothing; a file deleted meanwhile gets
//!   nothing written and its new objects are due for garbage collection at once (rule 6).
//!   A re-process supersedes the old renditions in the same commit that inserts the new ones,
//!   so a reader never sees a file without renditions.
//! - [`queue_gc`] / [`take_gc_batch`] / [`forget_gc`] / [`queue_purged_files`]: the object
//!   garbage collector. The runner queues every rendition key *before* it uploads the object
//!   (write-ahead, due hours later) and the commit removes the keys it keeps, so the objects of
//!   a crashed or fenced-out run are always collected.
//! - [`expire_uploads`]: upload sessions past their expiry, and sessions stuck in `completing`.
//! - [`fail_stranded_files`]: files whose job ended in the dead letter.
//!
//! Every instant comes from the caller's clock.

use std::future::Future;

use chrono::{DateTime, Duration, Utc};
use domain::ids::{CommentId, FileId, ProjectId, RenditionId, StudioId, UploadId};
use domain::media::{FilePurpose, Fps, MediaKind, Rendition, SourceFormat};
use serde_json::Value;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::jobs::{self, Claimed};

/// Superseded rendition objects stay this long, so that playback URLs signed before the
/// re-process (valid 1 h) keep working.
pub const SUPERSEDED_GRACE: Duration = Duration::hours(2);
/// Soft-deleted files keep their objects this long (D21).
pub const DELETED_FILE_GRACE: Duration = Duration::days(30);
/// A session in `completing` for longer than this is resolved by [`expire_uploads`].
pub const STUCK_COMPLETING_AFTER: Duration = Duration::minutes(10);
/// Flag set on a soft-deleted file once its objects are queued for collection.
pub const OBJECTS_PURGED_FLAG: &str = "objects_purged";
/// File flags set at upload time; processing replaces all others.
const UPLOAD_FLAGS: &[&str] = &["client_hash_missing"];
/// Flag of a `ready` file whose re-process failed for good: it stays `ready` with its current
/// renditions (W-4), and the next successful run clears the flag.
pub const REPROCESS_FAILED_FLAG: &str = "reprocess_failed";
/// Finished jobs are deleted this long after they ended: succeeded and cancelled ones...
pub const JOB_RETENTION_DONE: Duration = Duration::days(30);
/// ... and failed and dead ones (kept longer for the admin jobs page).
pub const JOB_RETENTION_FAILED: Duration = Duration::days(90);

/// Whether a later run of the same file's pipeline (`process:{file}:M` with `M > N`, in any
/// state) exists for the job `j` (`process:{file}:N`). Such a run owns the file's result: the
/// older run must neither commit nor fail the file (B-1).
const NEWER_RUN_EXISTS: &str = "exists (select 1 from app.jobs n \
     where n.studio_id = j.studio_id and n.id <> j.id \
       and n.idempotency_key like 'process:' || split_part(j.idempotency_key, ':', 2) || ':%' \
       and (case when n.idempotency_key ~ '^process:[^:]+:[0-9]{1,18}$' \
                 then split_part(n.idempotency_key, ':', 3)::bigint end) \
           > (case when j.idempotency_key ~ '^process:[^:]+:[0-9]{1,18}$' \
                   then split_part(j.idempotency_key, ':', 3)::bigint end))";

/// Renditions whose objects stay even when superseded (B-2/S-4): every `glb_web` (Plan 4 pins
/// annotations to it) and every rendition of a file that an ever-shared or ever-released version
/// item holds (what the client saw stays available). `r` is the rendition row.
const KEEP_SUPERSEDED: &str = "(r.kind = 'glb_web' or exists ( \
     select 1 from app.version_items vi join app.versions v on v.id = vi.version_id \
     where vi.file_id = r.file_id and (v.ever_shared or v.ever_released)))";

/// The file a pipeline job works on.
#[derive(Debug, Clone)]
pub struct FileForJob {
    pub id: FileId,
    pub studio_id: StudioId,
    pub project_id: ProjectId,
    pub purpose: FilePurpose,
    pub media_kind: MediaKind,
    pub source_format: SourceFormat,
    pub object_key: String,
    pub content_type: String,
    pub size_bytes: u64,
    /// The browser's SHA-256 (`None`: the file is flagged `client_hash_missing`).
    pub sha256_claimed: Option<[u8; 32]>,
    pub status: String,
    pub deleted: bool,
    /// EXR view transform (`standard` | `aces_sdr`).
    pub exr_view: Option<String>,
    /// From an earlier probe (re-process), for the tool timeouts.
    pub duration_ms: Option<u64>,
    /// The project's `proxy_4k` setting. Not used since the small-server plan (one 1080p copy).
    pub proxy_4k: bool,
}

/// What processing learned about a file (studio-only probe data included).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProbeRow {
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// `(num, den)`.
    pub fps: Option<(u32, u32)>,
    pub frame_count: Option<u64>,
    pub duration_ms: Option<u64>,
    pub has_alpha: Option<bool>,
    /// Processing flags (`vfr_source`, `approximate_colour`, ...).
    pub flags: Vec<String>,
    /// Tool output for the studio (never shown to clients).
    pub raw: Value,
}

/// A rendition whose object is already uploaded to `object_key`.
#[derive(Debug, Clone)]
pub struct NewRendition {
    pub id: RenditionId,
    pub kind: Rendition,
    pub object_key: String,
    pub content_type: String,
    pub size_bytes: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub meta: Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitResult {
    Committed,
    /// The claim's token no longer holds the lease: nothing was written.
    LeaseLost,
    /// The file was deleted while processing: nothing was written to it and the job is
    /// `cancelled`.
    FileDeleted,
    /// A newer run of the file's pipeline exists: nothing was written to the file, the job is
    /// `cancelled` (`superseded`) and its new objects are due for collection at once.
    Superseded,
}

fn decode_err(what: &str, text: &str) -> sqlx::Error {
    sqlx::Error::Decode(format!("unknown {what} {text:?}").into())
}

fn to_u64(v: Option<i64>) -> Option<u64> {
    v.and_then(|n| u64::try_from(n).ok())
}

fn to_i32(v: Option<u32>) -> Option<i32> {
    v.and_then(|n| i32::try_from(n).ok())
}

fn to_i64(v: Option<u64>) -> Option<i64> {
    v.and_then(|n| i64::try_from(n).ok())
}

/// The file `file` with its project's `proxy_4k`, or `None` when it does not exist.
pub async fn file_for_job(pool: &PgPool, file: FileId) -> Result<Option<FileForJob>, sqlx::Error> {
    type Row = (
        Uuid,
        Uuid,
        Uuid,
        String,
        String,
        String,
        String,
        String,
        i64,
        Option<Vec<u8>>,
        String,
        bool,
        Option<String>,
        Option<i64>,
        bool,
    );
    let row: Option<Row> = sqlx::query_as(
        "select f.id, f.studio_id, f.project_id, f.purpose, f.media_kind, f.source_format, \
                f.object_key, f.content_type, f.size_bytes, f.sha256_claimed, f.status, \
                f.deleted_at is not null, f.exr_view, f.duration_ms, p.proxy_4k \
         from app.files f join app.projects p on p.id = f.project_id \
         where f.id = $1",
    )
    .bind(file.as_uuid())
    .fetch_optional(pool)
    .await?;
    let Some(r) = row else {
        return Ok(None);
    };
    let sha256_claimed = match r.9 {
        None => None,
        Some(bytes) => Some(
            <[u8; 32]>::try_from(bytes.as_slice()).map_err(|_| decode_err("hash length", ""))?,
        ),
    };
    Ok(Some(FileForJob {
        id: FileId(r.0),
        studio_id: StudioId(r.1),
        project_id: ProjectId(r.2),
        purpose: FilePurpose::from_key(&r.3).ok_or_else(|| decode_err("purpose", &r.3))?,
        media_kind: MediaKind::from_key(&r.4).ok_or_else(|| decode_err("media kind", &r.4))?,
        source_format: SourceFormat::from_key(&r.5)
            .ok_or_else(|| decode_err("source format", &r.5))?,
        object_key: r.6,
        content_type: r.7,
        size_bytes: u64::try_from(r.8).map_err(|_| decode_err("size", ""))?,
        sha256_claimed,
        status: r.10,
        deleted: r.11,
        exr_view: r.12,
        duration_ms: to_u64(r.13),
        proxy_4k: r.14,
    }))
}

/// A file starts processing: `uploaded` (or `failed`, on a replay) becomes `processing`. A
/// `ready` file being re-processed stays `ready`, so its current renditions stay in use until
/// the new ones commit.
pub async fn mark_processing(
    pool: &PgPool,
    file: FileId,
    _now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.files set status = 'processing', failure_code = null \
         where id = $1 and deleted_at is null and status in ('uploaded', 'failed')",
    )
    .bind(file.as_uuid())
    .execute(pool)
    .await?;
    Ok(())
}

/// Lock the file row, then the job's fencing token. `None`: the lease is lost.
/// `Some(deleted)` otherwise, with the file row locked until the transaction ends.
async fn lock_file_and_job(
    conn: &mut PgConnection,
    job: &Claimed,
    file: FileId,
) -> Result<Option<Locked>, sqlx::Error> {
    let row: Option<(bool, Uuid, String)> = sqlx::query_as(
        "select deleted_at is not null, studio_id, status from app.files where id = $1 for update",
    )
    .bind(file.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    if !jobs::lock_fenced(&mut *conn, job.id, job.lease_token).await? {
        return Ok(None);
    }
    let superseded = newer_run_exists(&mut *conn, job).await?;
    // A missing file row counts as deleted: there is nothing to write the result to.
    Ok(Some(match row {
        Some((deleted, studio, status)) => Locked {
            deleted,
            studio: StudioId(studio),
            status,
            superseded,
        },
        None => Locked {
            deleted: true,
            studio: StudioId(Uuid::nil()),
            status: String::new(),
            superseded,
        },
    }))
}

/// The file row (locked) and the job, as a commit sees them.
struct Locked {
    deleted: bool,
    studio: StudioId,
    status: String,
    superseded: bool,
}

async fn newer_run_exists(conn: &mut PgConnection, job: &Claimed) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "select coalesce((select {NEWER_RUN_EXISTS} from app.jobs j where j.id = $1), false)"
    ))
    .bind(job.id.as_uuid())
    .fetch_one(conn)
    .await
}

/// Whether a newer run of the job's file pipeline exists (see [`CommitResult::Superseded`]).
/// The runner asks before processing, so an older queued run never does the work (W-13).
pub async fn superseded(pool: &PgPool, job: &Claimed) -> Result<bool, sqlx::Error> {
    let mut conn = pool.acquire().await?;
    newer_run_exists(&mut conn, job).await
}

/// End a claimed job that a newer run of its file supersedes (fenced). `false`: lease lost.
pub async fn cancel_superseded(
    pool: &PgPool,
    job: &Claimed,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if !jobs::lock_fenced(&mut tx, job.id, job.lease_token).await? {
        return Ok(false);
    }
    end_locked(&mut tx, job, "superseded", now).await?;
    tx.commit().await?;
    Ok(true)
}

/// End a job whose file is gone (fenced; the caller holds the job lock).
async fn cancel_locked(
    conn: &mut PgConnection,
    job: &Claimed,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    end_locked(conn, job, "file_deleted", now).await
}

/// Cancel the job with `reason` as its last error (fenced; the caller holds the job lock).
async fn end_locked(
    conn: &mut PgConnection,
    job: &Claimed,
    reason: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.jobs \
         set status = 'cancelled', lease_token = null, lease_owner = null, \
             lease_expires_at = null, last_error = $4, finished_at = $3, \
             updated_at = $3 \
         where id = $1 and lease_token = $2 and status = 'running'",
    )
    .bind(job.id.as_uuid())
    .bind(job.lease_token)
    .bind(now)
    .bind(reason)
    .execute(conn)
    .await?;
    Ok(())
}

/// Commit a successful run (Concurrency rule 5). `renditions` must already be uploaded.
pub async fn commit_success(
    pool: &PgPool,
    job: &Claimed,
    file: FileId,
    verified_sha: [u8; 32],
    probe: &ProbeRow,
    renditions: &[NewRendition],
    now: DateTime<Utc>,
) -> Result<CommitResult, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let Some(locked) = lock_file_and_job(&mut tx, job, file).await? else {
        return Ok(CommitResult::LeaseLost);
    };
    let studio = locked.studio;
    let new_keys: Vec<String> = renditions.iter().map(|r| r.object_key.clone()).collect();
    if locked.deleted {
        cancel_locked(&mut tx, job, now).await?;
        if studio.as_uuid() != Uuid::nil() {
            upsert_gc(&mut tx, studio, &new_keys, "file_deleted", now).await?;
        }
        tx.commit().await?;
        return Ok(CommitResult::FileDeleted);
    }
    if locked.superseded {
        end_locked(&mut tx, job, "superseded", now).await?;
        upsert_gc(&mut tx, studio, &new_keys, "superseded_run", now).await?;
        tx.commit().await?;
        return Ok(CommitResult::Superseded);
    }
    // A file an ever-shared or ever-released version (withdrawn finals too) holds keeps the
    // facts the client reviewed against (size, frame rate and count, duration) when they are
    // known (S-4).
    let frozen: bool = sqlx::query_scalar(
        "select exists (select 1 from app.version_items vi \
                        join app.versions v on v.id = vi.version_id \
                        where vi.file_id = $1 and (v.ever_shared or v.ever_released))",
    )
    .bind(file.as_uuid())
    .fetch_one(&mut *tx)
    .await?;

    // Supersede and insert in one transaction: readers see either the old or the new set.
    // Superseded objects that must stay (KEEP_SUPERSEDED) are not queued for collection.
    let old_keys: Vec<Option<String>> = sqlx::query_scalar(&format!(
        "update app.renditions r set superseded_at = $2 \
         where r.file_id = $1 and r.superseded_at is null \
         returning case when {KEEP_SUPERSEDED} then null else r.object_key end"
    ))
    .bind(file.as_uuid())
    .bind(now)
    .fetch_all(&mut *tx)
    .await?;
    let old_keys: Vec<String> = old_keys.into_iter().flatten().collect();
    for r in renditions {
        sqlx::query(
            "insert into app.renditions (id, studio_id, project_id, file_id, kind, object_key, \
             content_type, size_bytes, width, height, meta, created_at) \
             select $1, f.studio_id, f.project_id, f.id, $3, $4, $5, $6, $7, $8, $9, $10 \
             from app.files f where f.id = $2",
        )
        .bind(r.id.as_uuid())
        .bind(file.as_uuid())
        .bind(r.kind.key())
        .bind(&r.object_key)
        .bind(&r.content_type)
        .bind(i64::try_from(r.size_bytes).unwrap_or(i64::MAX))
        .bind(to_i32(r.width))
        .bind(to_i32(r.height))
        .bind(&r.meta)
        .bind(now)
        .execute(&mut *tx)
        .await?;
    }
    let upload_flags: Vec<&str> = UPLOAD_FLAGS.to_vec();
    sqlx::query(
        "update app.files set \
             status = 'ready', failure_code = null, sha256_verified = $2, \
             width = case when $14 and width is not null then width else $3 end, \
             height = case when $14 and height is not null then height else $4 end, \
             fps_num = case when $14 and fps_num is not null then fps_num else $5 end, \
             fps_den = case when $14 and fps_num is not null then fps_den else $6 end, \
             frame_count = case when $14 and frame_count is not null then frame_count \
                                else $7 end, \
             duration_ms = case when $14 and duration_ms is not null then duration_ms \
                                else $8 end, \
             has_alpha = $9, probe = $10, ready_at = $11, \
             flags = array(select distinct x from unnest( \
                 array(select f from unnest(flags) f where f = any($12)) || $13::text[]) x \
                 order by x) \
         where id = $1",
    )
    .bind(file.as_uuid())
    .bind(verified_sha.as_slice())
    .bind(to_i32(probe.width))
    .bind(to_i32(probe.height))
    .bind(probe.fps.and_then(|(n, _)| i32::try_from(n).ok()))
    .bind(probe.fps.and_then(|(_, d)| i32::try_from(d).ok()))
    .bind(to_i64(probe.frame_count))
    .bind(to_i64(probe.duration_ms))
    .bind(probe.has_alpha)
    .bind(&probe.raw)
    .bind(now)
    .bind(&upload_flags)
    .bind(&probe.flags)
    .bind(frozen)
    .execute(&mut *tx)
    .await?;
    // The kept objects leave the write-ahead GC queue; the superseded ones join it.
    sqlx::query("delete from app.gc_queue where object_key = any($1)")
        .bind(&new_keys)
        .execute(&mut *tx)
        .await?;
    upsert_gc(
        &mut tx,
        studio,
        &old_keys,
        "superseded",
        now + SUPERSEDED_GRACE,
    )
    .await?;
    enqueue_poster_in_tx(&mut tx, job, file, now).await?;
    if !jobs::succeed(&mut tx, job.id, job.lease_token, now).await? {
        // Unreachable while the job row is locked, but never commit without the lease.
        return Ok(CommitResult::LeaseLost);
    }
    tx.commit().await?;
    Ok(CommitResult::Committed)
}

/// Commit a permanent failure: the file gets `status` (`failed` | `corrupt` | `rejected`) and
/// `code`, and the job becomes `failed` with the scrubbed `code: detail` as its last error.
///
/// A file that is `ready` (a re-process failed) stays `ready` with its current renditions and
/// gets the flag [`REPROCESS_FAILED_FLAG`] (W-4). A job a newer run supersedes writes nothing
/// to the file ([`CommitResult::Superseded`]).
#[allow(clippy::too_many_arguments)]
pub async fn commit_failure(
    pool: &PgPool,
    job: &Claimed,
    file: FileId,
    status: &str,
    code: &str,
    detail: &str,
    now: DateTime<Utc>,
) -> Result<CommitResult, sqlx::Error> {
    if !matches!(status, "failed" | "corrupt" | "rejected") {
        return Err(sqlx::Error::Protocol(format!(
            "commit_failure: bad file status {status:?}"
        )));
    }
    let mut tx = pool.begin().await?;
    let Some(locked) = lock_file_and_job(&mut tx, job, file).await? else {
        return Ok(CommitResult::LeaseLost);
    };
    if locked.deleted {
        cancel_locked(&mut tx, job, now).await?;
        tx.commit().await?;
        return Ok(CommitResult::FileDeleted);
    }
    if locked.superseded {
        end_locked(&mut tx, job, "superseded", now).await?;
        tx.commit().await?;
        return Ok(CommitResult::Superseded);
    }
    if locked.status == "ready" {
        sqlx::query(
            "update app.files \
             set flags = array(select distinct x from unnest(flags || $2::text) x order by x) \
             where id = $1",
        )
        .bind(file.as_uuid())
        .bind(REPROCESS_FAILED_FLAG)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query("update app.files set status = $2, failure_code = $3 where id = $1")
            .bind(file.as_uuid())
            .bind(status)
            .bind(code)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query(
        "update app.jobs \
         set status = 'failed', attempts = attempts + 1, last_error = $3, lease_token = null, \
             lease_owner = null, lease_expires_at = null, finished_at = $4, updated_at = $4 \
         where id = $1 and lease_token = $2 and status = 'running'",
    )
    .bind(job.id.as_uuid())
    .bind(job.lease_token)
    .bind(jobs::error_text(code, detail))
    .bind(now)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(CommitResult::Committed)
}

/// End a job whose file was deleted before it was processed (fenced). `false`: lease lost.
pub async fn cancel_job(
    pool: &PgPool,
    job: &Claimed,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if !jobs::lock_fenced(&mut tx, job.id, job.lease_token).await? {
        return Ok(false);
    }
    cancel_locked(&mut tx, job, now).await?;
    tx.commit().await?;
    Ok(true)
}

async fn upsert_gc(
    conn: &mut PgConnection,
    studio: StudioId,
    keys: &[String],
    reason: &str,
    not_before: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if keys.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "insert into app.gc_queue (object_key, studio_id, reason, not_before) \
         select k, $2, $3, $4 from unnest($1::text[]) k \
         on conflict (object_key) do update \
             set reason = excluded.reason, not_before = excluded.not_before",
    )
    .bind(keys)
    .bind(studio.as_uuid())
    .bind(reason)
    .bind(not_before)
    .execute(conn)
    .await?;
    Ok(())
}

/// Queue `keys` for deletion from storage at or after `not_before` (an existing entry takes the
/// new reason and time).
pub async fn queue_gc(
    pool: &PgPool,
    studio: StudioId,
    keys: &[String],
    reason: &str,
    not_before: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let mut conn = pool.acquire().await?;
    upsert_gc(&mut conn, studio, keys, reason, not_before).await
}

/// Up to `limit` keys of `studio` due for deletion. Keys still in use (the original of a live,
/// not rejected file, a current rendition of one, a superseded rendition that must stay: every
/// `glb_web` and those of files an ever-shared or released version holds, or the object a
/// comment snapshot row names, fix C-1/S-7) are dropped
/// from the queue instead of returned: the collector can never delete a live object, whoever
/// queued it.
pub async fn take_gc_batch(
    pool: &PgPool,
    studio: StudioId,
    now: DateTime<Utc>,
    limit: i64,
) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query(&format!(
        "delete from app.gc_queue q \
         where q.studio_id = $1 and q.not_before <= $2 and ( \
             exists (select 1 from app.files f \
                     where f.object_key = q.object_key and f.deleted_at is null \
                       and f.status <> 'rejected') \
             or exists (select 1 from app.renditions r join app.files f on f.id = r.file_id \
                        where r.object_key = q.object_key and f.deleted_at is null \
                          and (r.superseded_at is null or {KEEP_SUPERSEDED})) \
             or exists (select 1 from app.comment_snapshots cs where cs.object_key = q.object_key))"
    ))
    .bind(studio.as_uuid())
    .bind(now)
    .execute(pool)
    .await?;
    sqlx::query_scalar(
        "select object_key from app.gc_queue \
         where studio_id = $1 and not_before <= $2 \
         order by not_before, object_key limit $3",
    )
    .bind(studio.as_uuid())
    .bind(now)
    .bind(limit.clamp(0, 1000))
    .fetch_all(pool)
    .await
}

/// Remove `keys` from the queue (their objects are deleted).
pub async fn forget_gc(pool: &PgPool, keys: &[String]) -> Result<(), sqlx::Error> {
    sqlx::query("delete from app.gc_queue where object_key = any($1)")
        .bind(keys)
        .execute(pool)
        .await?;
    Ok(())
}

/// Queue the objects (original and every rendition) of files of `studio` soft-deleted more
/// than 30 days before `now`, once per file. Returns how many files were queued.
pub async fn queue_purged_files(
    pool: &PgPool,
    studio: StudioId,
    now: DateTime<Utc>,
) -> Result<u64, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let files: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.files \
         where studio_id = $1 and deleted_at is not null and deleted_at < $2 \
           and not ($3 = any(flags)) \
         for update skip locked",
    )
    .bind(studio.as_uuid())
    .bind(now - DELETED_FILE_GRACE)
    .bind(OBJECTS_PURGED_FLAG)
    .fetch_all(&mut *tx)
    .await?;
    if files.is_empty() {
        return Ok(0);
    }
    let keys: Vec<String> = sqlx::query_scalar(
        "select object_key from app.files where id = any($1) \
         union select object_key from app.renditions where file_id = any($1)",
    )
    .bind(&files)
    .fetch_all(&mut *tx)
    .await?;
    upsert_gc(&mut tx, studio, &keys, "file_deleted", now).await?;
    sqlx::query("update app.files set flags = flags || $2::text where id = any($1)")
        .bind(&files)
        .bind(OBJECTS_PURGED_FLAG)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(files.len() as u64)
}

/// Files still `uploaded`/`processing` whose pipeline job is in the dead letter (and none of
/// whose jobs is queued or running) become `failed` with `processing_failed`, so the studio
/// sees them. Returns how many files changed.
pub async fn fail_stranded_files(pool: &PgPool) -> Result<u64, sqlx::Error> {
    let n = sqlx::query(
        "update app.files f set status = 'failed', failure_code = 'processing_failed' \
         where f.status in ('uploaded', 'processing') and f.deleted_at is null \
           and exists (select 1 from app.jobs j \
                       where j.studio_id = f.studio_id and j.status = 'dead' \
                         and j.kind not in ('render_model_poster', 'comment_snapshot') \
                         and j.payload->>'file_id' = f.id::text) \
           and not exists (select 1 from app.jobs j \
                           where j.studio_id = f.studio_id \
                             and j.status in ('queued', 'running') \
                             and j.payload->>'file_id' = f.id::text)",
    )
    .execute(pool)
    .await?
    .rows_affected();
    // A ready file whose re-process went to the dead letter stays ready (W-4), flagged.
    let flagged = sqlx::query(
        "update app.files f \
         set flags = array(select distinct x from unnest(f.flags || $1::text) x order by x) \
         where f.status = 'ready' and f.deleted_at is null and not ($1 = any(f.flags)) \
           and exists (select 1 from app.jobs j \
                       where j.studio_id = f.studio_id and j.status = 'dead' \
                         and j.kind not in ('render_model_poster', 'comment_snapshot') \
                         and j.payload->>'file_id' = f.id::text \
                         and j.finished_at > coalesce(f.ready_at, '-infinity')) \
           and not exists (select 1 from app.jobs j \
                           where j.studio_id = f.studio_id \
                             and j.status in ('queued', 'running') \
                             and j.payload->>'file_id' = f.id::text)",
    )
    .bind(REPROCESS_FAILED_FLAG)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n + flagged)
}

/// Delete finished jobs older than the retention (W-11/O-13): succeeded and cancelled ones
/// [`JOB_RETENTION_DONE`] after they ended, failed and dead ones [`JOB_RETENTION_FAILED`].
/// Queued and running jobs are never deleted. Returns how many were deleted.
pub async fn purge_old_jobs(pool: &PgPool, now: DateTime<Utc>) -> Result<u64, sqlx::Error> {
    let n = sqlx::query(
        "delete from app.jobs \
         where (status in ('succeeded', 'cancelled') and finished_at < $1) \
            or (status in ('failed', 'dead') and finished_at < $2)",
    )
    .bind(now - JOB_RETENTION_DONE)
    .bind(now - JOB_RETENTION_FAILED)
    .execute(pool)
    .await?
    .rows_affected();
    Ok(n)
}

/// Why [`expire_uploads`] asks about an upload.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadCheckKind {
    /// Past `expires_at`: the check must also abort the multipart upload in storage.
    Expired,
    /// In `completing` for more than 10 minutes.
    StuckCompleting,
}

/// One upload [`expire_uploads`] needs storage facts about.
#[derive(Debug, Clone)]
pub struct UploadCheck {
    pub session: UploadId,
    pub file: FileId,
    pub object_key: String,
    pub s3_upload_id: String,
    /// The declared file size.
    pub size: u64,
    pub kind: UploadCheckKind,
}

/// What storage holds for an upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreVerdict {
    /// The completed object exists with this size.
    Present { size: u64 },
    /// No object, but the multipart upload still exists.
    Pending,
    /// Neither.
    Gone,
}

/// Resolve the upload sessions of `studio` that need it, asking `store_check` (which runs
/// outside any transaction) about each:
///
/// - **Expired** (`active` or `completing` past `expires_at`): the check aborts the multipart
///   upload; the session becomes `expired`, the file `rejected` (`upload_expired`) and its key
///   is queued for collection.
/// - **Stuck in `completing`** for more than 10 minutes: when the object exists with the
///   declared size, or the multipart upload is still there, the session goes back to `active`
///   so the uploader's retry of complete finishes it through the API (which writes the audit
///   entry and enqueues the pipeline job in the user's context; the worker can do neither).
///   Otherwise the session is `aborted`, the file `rejected` (`upload_incomplete`, or
///   `size_mismatch` for an object of the wrong size) and the key queued.
///
/// A check that fails leaves its session for the next run. Every update is guarded by the
/// status it was decided on, so a concurrent API call always wins. Returns how many sessions
/// changed.
pub async fn expire_uploads<F, Fut>(
    pool: &PgPool,
    studio: StudioId,
    mut store_check: F,
    now: DateTime<Utc>,
) -> Result<u64, sqlx::Error>
where
    F: FnMut(UploadCheck) -> Fut,
    Fut: Future<Output = Result<StoreVerdict, String>>,
{
    type Row = (Uuid, Uuid, String, String, i64, String, bool);
    let rows: Vec<Row> = sqlx::query_as(
        "select s.id, s.file_id, f.object_key, s.s3_upload_id, f.size_bytes, s.status, \
                s.expires_at <= $2 \
         from app.upload_sessions s join app.files f on f.id = s.file_id \
         where s.studio_id = $1 \
           and ((s.status in ('active', 'completing') and s.expires_at <= $2) \
                or (s.status = 'completing' and s.completing_since <= $3)) \
         order by s.created_at limit 500",
    )
    .bind(studio.as_uuid())
    .bind(now)
    .bind(now - STUCK_COMPLETING_AFTER)
    .fetch_all(pool)
    .await?;
    let mut changed = 0;
    for (session, file, object_key, s3_upload_id, size, status, expired) in rows {
        let size = u64::try_from(size).unwrap_or(0);
        let kind = if expired {
            UploadCheckKind::Expired
        } else {
            UploadCheckKind::StuckCompleting
        };
        let check = UploadCheck {
            session: UploadId(session),
            file: FileId(file),
            object_key: object_key.clone(),
            s3_upload_id,
            size,
            kind,
        };
        let verdict = match store_check(check).await {
            Ok(v) => v,
            Err(_) => continue,
        };
        let (session_status, file_code) = match (kind, verdict) {
            (UploadCheckKind::Expired, _) => ("expired", Some("upload_expired")),
            (UploadCheckKind::StuckCompleting, StoreVerdict::Present { size: got })
                if got == size =>
            {
                ("active", None)
            }
            (UploadCheckKind::StuckCompleting, StoreVerdict::Present { .. }) => {
                ("aborted", Some("size_mismatch"))
            }
            (UploadCheckKind::StuckCompleting, StoreVerdict::Pending) => ("active", None),
            (UploadCheckKind::StuckCompleting, StoreVerdict::Gone) => {
                ("aborted", Some("upload_incomplete"))
            }
        };
        let mut tx = pool.begin().await?;
        // Lock order: session, then file.
        let n =
            sqlx::query("update app.upload_sessions set status = $3 where id = $1 and status = $2")
                .bind(session)
                .bind(&status)
                .bind(session_status)
                .execute(&mut *tx)
                .await?
                .rows_affected();
        if n == 0 {
            continue;
        }
        if let Some(code) = file_code {
            sqlx::query(
                "update app.files set status = 'rejected', failure_code = $2 \
                 where id = $1 and status = 'uploading'",
            )
            .bind(file)
            .bind(code)
            .execute(&mut *tx)
            .await?;
            upsert_gc(&mut tx, studio, &[object_key], "upload_abandoned", now).await?;
            // MEDIA-7: the slot this upload's begin created goes with it.
            sqlx::query("select app.upload_release_slot($1, $2)")
                .bind(session)
                .bind(now)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        changed += 1;
    }
    Ok(changed)
}

/// Every studio that has a project (maintenance jobs are scheduled per studio).
pub async fn studios(pool: &PgPool) -> Result<Vec<StudioId>, sqlx::Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar("select distinct studio_id from app.projects")
        .fetch_all(pool)
        .await?;
    Ok(ids.into_iter().map(StudioId).collect())
}

// ---------------------------------------------------------------------------------------------
// Plan 4 Slice C: the 3D poster and comment snapshots (D30)
// ---------------------------------------------------------------------------------------------

/// Content type of a stored comment snapshot.
pub const SNAPSHOT_CONTENT_TYPE: &str = "image/jpeg";
/// Content type of a model poster.
pub const POSTER_CONTENT_TYPE: &str = "image/png";

/// In the commit of a model's process run: queue its poster, `poster:{file}:{n}` with `n` the
/// run's number (`process:{file}:{n}`; 1 when the key has none), once per run. Not a model: no
/// job. A repeat of the process run queues the same key again, which is a no-op.
async fn enqueue_poster_in_tx(
    conn: &mut PgConnection,
    job: &Claimed,
    file: FileId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.jobs (id, studio_id, kind, payload, idempotency_key, priority, status, \
             run_after, attempts, max_attempts, created_at, updated_at) \
         select uuidv7(), f.studio_id, 'render_model_poster', \
                jsonb_build_object('file_id', f.id), \
                'poster:' || f.id || ':' || coalesce( \
                    substring(j.idempotency_key from '^process:[^:]+:([0-9]{1,18})$'), '1'), \
                $5, 'queued', $3, 0, $4, $3, $3 \
         from app.files f, app.jobs j \
         where f.id = $1 and j.id = $2 and f.media_kind = 'model' \
         on conflict (studio_id, idempotency_key) do nothing",
    )
    .bind(file.as_uuid())
    .bind(job.id.as_uuid())
    .bind(now)
    .bind(i32::try_from(domain::media::JobKind::RenderModelPoster.max_attempts()).unwrap_or(3))
    .bind(domain::media::job_priority(
        domain::media::JobKind::RenderModelPoster,
        0,
    ))
    .execute(conn)
    .await?;
    Ok(())
}

/// What the snapshot job needs to know about a sent or recorded comment.
#[derive(Debug, Clone)]
pub struct CommentForSnapshot {
    pub comment: CommentId,
    pub studio: StudioId,
    pub project: ProjectId,
    pub file: FileId,
    pub kind: MediaKind,
    /// The frame (video).
    pub frame: Option<u64>,
    pub fps: Option<Fps>,
    /// The rendition the snapshot is made from: the video's current copy (`video_1080`, or
    /// `video_720` for a small source or an old file; the smallest when there are several),
    /// `image_review` or `glb_web` (for a pin: the very rendition the pin was placed on, current
    /// or superseded).
    pub source_rendition: Rendition,
    /// Its object key.
    pub source_key: String,
    pub pin: Option<Value>,
    /// The comment's number (`#7`): the pin snapshot draws it on its badge (fix C-8).
    pub number: Option<i32>,
}

/// The comment to snapshot, or `None` when it must not be: deleted, a draft (`pending`: the
/// client's private batch) or logged feedback that is not recorded yet (`logged`). The check is
/// repeated by [`commit_snapshot`], so a draft is never snapshotted even if the job was queued
/// by mistake. The worker reads the anchor only, never the words.
pub async fn comment_for_snapshot(
    pool: &PgPool,
    comment: CommentId,
) -> Result<Option<CommentForSnapshot>, sqlx::Error> {
    type Row = (
        Uuid,
        Uuid,
        Uuid,
        String,
        Option<i64>,
        Option<i32>,
        Option<i32>,
        Option<Value>,
        Option<i32>,
    );
    // Sent client comments only (fix C-9): never a draft, unrecorded logged feedback or a
    // studio note.
    let row: Option<Row> = sqlx::query_as(
        "select c.studio_id, c.project_id, c.file_id, f.media_kind, c.frame_index, c.fps_num, \
                c.fps_den, c.pin, c.number \
         from app.comments c join app.files f on f.id = c.file_id \
         where c.id = $1 and c.side = 'client' and c.deleted_at is null \
           and c.status not in ('pending', 'logged') and f.deleted_at is null",
    )
    .bind(comment.as_uuid())
    .fetch_optional(pool)
    .await?;
    let Some((studio, project, file, kind, frame, fps_num, fps_den, pin, number)) = row else {
        return Ok(None);
    };
    let kind = MediaKind::from_key(&kind).ok_or_else(|| decode_err("media kind", &kind))?;
    // A video has one copy now (`video_1080`, or `video_720` when the source is smaller); older
    // files have 720, 1080 and 2160. The frame is cut from the current copy, smallest first.
    let kinds: Vec<&str> = match kind {
        MediaKind::Video => vec![
            Rendition::Video720.key(),
            Rendition::Video1080.key(),
            Rendition::Video2160.key(),
        ],
        MediaKind::Image => vec![Rendition::ImageReview.key()],
        MediaKind::Model => vec![Rendition::GlbWeb.key()],
        MediaKind::Document => return Ok(None),
    };
    // A pin is rendered on the geometry it was placed on, even when that rendition has been
    // superseded since; otherwise the file's current rendition.
    let pinned: Option<Uuid> = pin
        .as_ref()
        .and_then(|p| p.get("rendition_id"))
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok());
    let found: Option<(String, String)> = sqlx::query_as(
        "select kind, object_key from app.renditions \
         where file_id = $1 and kind = any($2) and ($3::uuid is null or id = $3) \
         order by (superseded_at is null) desc, \
                  array_position($2::text[], kind), created_at desc limit 1",
    )
    .bind(file)
    .bind(&kinds)
    .bind(pinned)
    .fetch_optional(pool)
    .await?;
    let Some((source_kind, source_key)) = found else {
        return Ok(None);
    };
    let source_rendition =
        Rendition::from_key(&source_kind).ok_or_else(|| decode_err("rendition", &source_kind))?;
    let fps = match (fps_num, fps_den) {
        (Some(n), Some(d)) => match (u32::try_from(n), u32::try_from(d)) {
            (Ok(n), Ok(d)) => Fps::new(n, d).ok(),
            _ => None,
        },
        _ => None,
    };
    Ok(Some(CommentForSnapshot {
        comment,
        studio: StudioId(studio),
        project: ProjectId(project),
        file: FileId(file),
        kind,
        frame: to_u64(frame),
        fps,
        source_rendition,
        source_key,
        pin,
        number,
    }))
}

/// Commit a snapshot (fenced). The comment is checked again under the job's lock: one that was
/// deleted, or is (still) a draft or unrecorded logged feedback, gets nothing (`FileDeleted`:
/// the job is cancelled, the new object is due for collection now). An existing snapshot is
/// replaced and its object queued for collection.
pub async fn commit_snapshot(
    pool: &PgPool,
    job: &Claimed,
    comment: CommentId,
    key: &str,
    width: i32,
    height: i32,
    now: DateTime<Utc>,
) -> Result<CommitResult, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if !jobs::lock_fenced(&mut tx, job.id, job.lease_token).await? {
        return Ok(CommitResult::LeaseLost);
    }
    let live: Option<(Uuid, Uuid)> = sqlx::query_as(
        "select studio_id, project_id from app.comments \
         where id = $1 and side = 'client' and deleted_at is null \
           and status not in ('pending', 'logged')",
    )
    .bind(comment.as_uuid())
    .fetch_optional(&mut *tx)
    .await?;
    let Some((studio, project)) = live else {
        // Gone, or never to be shown: no row, and the new object is collected at once.
        let studio: Option<Uuid> =
            sqlx::query_scalar("select studio_id from app.comments where id = $1")
                .bind(comment.as_uuid())
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(s) = studio {
            upsert_gc(
                &mut tx,
                StudioId(s),
                &[key.to_string()],
                "snapshot_gone",
                now,
            )
            .await?;
        }
        end_locked(&mut tx, job, "comment_not_snapshotable", now).await?;
        tx.commit().await?;
        return Ok(CommitResult::FileDeleted);
    };
    let old: Option<String> =
        sqlx::query_scalar("select object_key from app.comment_snapshots where comment_id = $1")
            .bind(comment.as_uuid())
            .fetch_optional(&mut *tx)
            .await?;
    sqlx::query(
        "insert into app.comment_snapshots \
             (comment_id, studio_id, project_id, object_key, content_type, width, height, \
              created_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8) \
         on conflict (comment_id) do update set object_key = excluded.object_key, \
             content_type = excluded.content_type, width = excluded.width, \
             height = excluded.height, created_at = excluded.created_at",
    )
    .bind(comment.as_uuid())
    .bind(studio)
    .bind(project)
    .bind(key)
    .bind(SNAPSHOT_CONTENT_TYPE)
    .bind(width)
    .bind(height)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query("delete from app.gc_queue where object_key = $1")
        .bind(key)
        .execute(&mut *tx)
        .await?;
    if let Some(old) = old.filter(|o| o != key) {
        upsert_gc(
            &mut tx,
            StudioId(studio),
            &[old],
            "superseded_snapshot",
            now + SUPERSEDED_GRACE,
        )
        .await?;
    }
    if !jobs::succeed(&mut tx, job.id, job.lease_token, now).await? {
        return Ok(CommitResult::LeaseLost);
    }
    tx.commit().await?;
    Ok(CommitResult::Committed)
}

/// Commit a model's poster (fenced): a `model_poster` rendition `rendition` at `key`. The
/// file's other renditions stay current; an earlier poster is superseded and its object queued
/// for collection. A deleted file gets nothing (the job is cancelled). A poster rendered from a
/// `glb_web` rendition (`source`) that is no longer current is `Superseded` (fix C-7): an older
/// render never replaces the poster of a newer model; its object is collected now.
#[allow(clippy::too_many_arguments)]
pub async fn commit_poster(
    pool: &PgPool,
    job: &Claimed,
    file: FileId,
    rendition: RenditionId,
    source: RenditionId,
    key: &str,
    size_bytes: u64,
    width: i32,
    height: i32,
    now: DateTime<Utc>,
) -> Result<CommitResult, sqlx::Error> {
    let mut tx = pool.begin().await?;
    let Some(locked) = lock_file_and_job(&mut tx, job, file).await? else {
        return Ok(CommitResult::LeaseLost);
    };
    let studio = locked.studio;
    if locked.deleted {
        cancel_locked(&mut tx, job, now).await?;
        if studio.as_uuid() != Uuid::nil() {
            upsert_gc(&mut tx, studio, &[key.to_string()], "file_deleted", now).await?;
        }
        tx.commit().await?;
        return Ok(CommitResult::FileDeleted);
    }
    let current_source: bool = sqlx::query_scalar(
        "select exists (select 1 from app.renditions where id = $1 and file_id = $2 \
                        and kind = 'glb_web' and superseded_at is null)",
    )
    .bind(source.as_uuid())
    .bind(file.as_uuid())
    .fetch_one(&mut *tx)
    .await?;
    if !current_source {
        upsert_gc(
            &mut tx,
            studio,
            &[key.to_string()],
            "superseded_source",
            now,
        )
        .await?;
        end_locked(&mut tx, job, "superseded_source", now).await?;
        tx.commit().await?;
        return Ok(CommitResult::Superseded);
    }
    let old: Vec<String> = sqlx::query_scalar(
        "update app.renditions set superseded_at = $2 \
         where file_id = $1 and kind = 'model_poster' and superseded_at is null \
         returning object_key",
    )
    .bind(file.as_uuid())
    .bind(now)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query(
        "insert into app.renditions (id, studio_id, project_id, file_id, kind, object_key, \
         content_type, size_bytes, width, height, meta, created_at) \
         select $1, f.studio_id, f.project_id, f.id, 'model_poster', $3, $4, $5, $6, $7, '{}', $8 \
         from app.files f where f.id = $2",
    )
    .bind(rendition.as_uuid())
    .bind(file.as_uuid())
    .bind(key)
    .bind(POSTER_CONTENT_TYPE)
    .bind(i64::try_from(size_bytes).unwrap_or(i64::MAX))
    .bind(width)
    .bind(height)
    .bind(now)
    .execute(&mut *tx)
    .await?;
    sqlx::query("delete from app.gc_queue where object_key = $1")
        .bind(key)
        .execute(&mut *tx)
        .await?;
    upsert_gc(&mut tx, studio, &old, "superseded", now + SUPERSEDED_GRACE).await?;
    if !jobs::succeed(&mut tx, job.id, job.lease_token, now).await? {
        return Ok(CommitResult::LeaseLost);
    }
    tx.commit().await?;
    Ok(CommitResult::Committed)
}

/// The id and object key of the current `kind` rendition of `file`, if it has one.
pub async fn current_rendition(
    pool: &PgPool,
    file: FileId,
    kind: Rendition,
) -> Result<Option<(RenditionId, String)>, sqlx::Error> {
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "select id, object_key from app.renditions \
         where file_id = $1 and kind = $2 and superseded_at is null",
    )
    .bind(file.as_uuid())
    .bind(kind.key())
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|(id, key)| (RenditionId(id), key)))
}

/// The object key of the current `kind` rendition of `file`, if it has one.
pub async fn current_rendition_key(
    pool: &PgPool,
    file: FileId,
    kind: Rendition,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "select object_key from app.renditions \
         where file_id = $1 and kind = $2 and superseded_at is null",
    )
    .bind(file.as_uuid())
    .bind(kind.key())
    .fetch_optional(pool)
    .await
}

/// End a claimed job that has nothing to do (fenced), with `reason` as its last error.
/// `false`: lease lost.
pub async fn cancel_job_for(
    pool: &PgPool,
    job: &Claimed,
    reason: &str,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let mut tx = pool.begin().await?;
    if !jobs::lock_fenced(&mut tx, job.id, job.lease_token).await? {
        return Ok(false);
    }
    end_locked(&mut tx, job, reason, now).await?;
    tx.commit().await?;
    Ok(true)
}
