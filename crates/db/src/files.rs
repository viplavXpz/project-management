//! Files (originals) on the request side: the summaries versions and players show, media access
//! for playback, soft delete and re-processing.
//!
//! Two summaries, one per audience: [`FileSummary`] (studio: original name, status, failure,
//! flags, size) and [`FileClientSummary`] (client: only what a player needs). The client query
//! never selects the studio-only columns.

use chrono::{DateTime, Utc};
use domain::ids::{FileId, JobId, ProjectId, UserId, VersionId};
use domain::media::{
    FilePurpose, Fps, JobKind, MediaKind, SourceFormat, WatermarkMode, pipeline_job,
};
use serde_json::json;
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::audit::record;
use crate::jobs::{NewJob, enqueue};
use crate::renditions::{RenditionRow, current_for_file};
use crate::versions::{Outcome, audit_entry, lock_media_project};

/// A file as studio users see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileSummary {
    pub id: FileId,
    pub purpose: FilePurpose,
    pub media_kind: MediaKind,
    /// `uploading | uploaded | processing | ready | failed | corrupt | rejected`.
    pub status: String,
    pub failure_code: Option<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub fps: Option<Fps>,
    pub frame_count: Option<i64>,
    pub duration_ms: Option<i64>,
    pub has_alpha: Option<bool>,
    pub original_name: String,
    pub size_bytes: i64,
    pub flags: Vec<String>,
    /// EXR files: the view transform of the current renditions (`standard | aces_sdr`);
    /// `None` for other files and for EXRs processed with the default.
    pub exr_view: Option<String>,
    /// While the file waits for processing: how many jobs of its kind run or wait before it
    /// (MEDIA-4). `None` when it is not waiting.
    pub queue_ahead: Option<i64>,
    /// A ready file whose re-process is queued or running: the old preview still works
    /// (MEDIA-19).
    pub reprocessing: bool,
}

/// A file as client users see it: what the player needs, never the original name, size,
/// status, failure details, flags or hashes (D20).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileClientSummary {
    pub id: FileId,
    pub media_kind: MediaKind,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub fps: Option<Fps>,
    pub frame_count: Option<i64>,
    pub duration_ms: Option<i64>,
    pub has_alpha: Option<bool>,
}

/// Studio columns of `app.files f`, aliased `f_*` so they combine with other tables' columns.
///
/// `f_queue_ahead` counts every job of the file's pool (the video pool, or the general pool: every
/// other kind) that runs before the file's job, by the same aged priority as the claim
/// ([`crate::jobs::aged_priority_sql`]; `queue_ahead_sql_matches_the_claim_ageing` keeps the
/// 10 points an hour in step), plus every job of that pool already running.
pub(crate) const FILE_COLS: &str = "f.id as f_id, f.purpose as f_purpose, \
     f.media_kind as f_media_kind, f.status as f_status, f.failure_code as f_failure_code, \
     f.width as f_width, f.height as f_height, f.fps_num as f_fps_num, f.fps_den as f_fps_den, \
     f.frame_count as f_frame_count, f.duration_ms as f_duration_ms, f.has_alpha as f_has_alpha, \
     f.original_name as f_original_name, f.size_bytes as f_size_bytes, f.flags as f_flags, \
     f.exr_view as f_exr_view, \
     case when f.status in ('uploaded', 'processing') then ( \
         select (select count(*) from app.jobs q where q.status = 'queued' \
                   and (q.kind = 'process_video') = (j.kind = 'process_video') \
                   and q.id <> j.id and q.run_after <= now() \
                   and (q.priority::float8 - 10.0 * greatest(extract(epoch from (now() - q.run_after)), 0) / 3600.0, \
                        q.run_after, q.id) \
                     < (j.priority::float8 - 10.0 * greatest(extract(epoch from (now() - j.run_after)), 0) / 3600.0, \
                        j.run_after, j.id)) \
              + (select count(*) from app.jobs r where r.status = 'running' \
                   and (r.kind = 'process_video') = (j.kind = 'process_video') \
                   and r.id <> j.id) \
         from app.jobs j where j.status = 'queued' \
           and j.idempotency_key like 'process:' || f.id::text || ':%' \
         order by j.created_at desc limit 1) end as f_queue_ahead, \
     (f.status = 'ready' and exists (select 1 from app.jobs j2 \
         where j2.idempotency_key like 'process:' || f.id::text || ':%' \
           and j2.status in ('queued', 'running'))) as f_reprocessing";

/// Whether the file `f` is being made again: a run of its review pipeline waits or runs. It stays
/// `ready` and shows the old picture until the new one is there, so QC and sharing count it as not
/// ready. Only runs that replace what people see: not a poster or a comment's still (they add
/// something), nor the check of a final's master. One that ended, whatever way, does not count. The
/// active jobs are few and found by `jobs_claim_idx`, however many finished ones are kept.
pub(crate) const BEING_REMADE: &str = "exists (select 1 from app.jobs rj      where rj.status in ('queued', 'running')        and rj.kind in ('process_video', 'process_image', 'process_model')        and rj.idempotency_key like 'process:' || f.id::text || ':%')";

/// Whether a file of `version` is being made again ([`BEING_REMADE`]).
pub(crate) async fn being_remade(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "select exists (select 1 from app.version_items vi join app.files f on f.id = vi.file_id                         where vi.version_id = $1 and f.status = 'ready' and {BEING_REMADE})"
    ))
    .bind(version.as_uuid())
    .fetch_one(conn)
    .await
}

/// Client columns of `app.files f` (a strict subset of [`FILE_COLS`]).
pub(crate) const FILE_CLIENT_COLS: &str = "f.id as f_id, f.media_kind as f_media_kind, \
     f.width as f_width, f.height as f_height, f.fps_num as f_fps_num, f.fps_den as f_fps_den, \
     f.frame_count as f_frame_count, f.duration_ms as f_duration_ms, f.has_alpha as f_has_alpha";

fn decode<T>(what: &str, found: Option<T>) -> Result<T, sqlx::Error> {
    found.ok_or_else(|| sqlx::Error::Decode(format!("unknown {what}").into()))
}

fn fps_of(row: &PgRow) -> Result<Option<Fps>, sqlx::Error> {
    let num: Option<i32> = row.try_get("f_fps_num")?;
    let den: Option<i32> = row.try_get("f_fps_den")?;
    Ok(match (num, den) {
        (Some(n), Some(d)) => match (u32::try_from(n), u32::try_from(d)) {
            (Ok(n), Ok(d)) => Fps::new(n, d).ok(),
            _ => None,
        },
        _ => None,
    })
}

pub(crate) fn summary_from(row: &PgRow) -> Result<FileSummary, sqlx::Error> {
    let purpose: String = row.try_get("f_purpose")?;
    let kind: String = row.try_get("f_media_kind")?;
    Ok(FileSummary {
        id: FileId(row.try_get("f_id")?),
        purpose: decode("file purpose", FilePurpose::from_key(&purpose))?,
        media_kind: decode("media kind", MediaKind::from_key(&kind))?,
        status: row.try_get("f_status")?,
        failure_code: row.try_get("f_failure_code")?,
        width: row.try_get("f_width")?,
        height: row.try_get("f_height")?,
        fps: fps_of(row)?,
        frame_count: row.try_get("f_frame_count")?,
        duration_ms: row.try_get("f_duration_ms")?,
        has_alpha: row.try_get("f_has_alpha")?,
        original_name: row.try_get("f_original_name")?,
        size_bytes: row.try_get("f_size_bytes")?,
        flags: row.try_get("f_flags")?,
        exr_view: row.try_get("f_exr_view")?,
        queue_ahead: row.try_get("f_queue_ahead")?,
        reprocessing: row.try_get("f_reprocessing")?,
    })
}

pub(crate) fn client_summary_from(row: &PgRow) -> Result<FileClientSummary, sqlx::Error> {
    let kind: String = row.try_get("f_media_kind")?;
    Ok(FileClientSummary {
        id: FileId(row.try_get("f_id")?),
        media_kind: decode("media kind", MediaKind::from_key(&kind))?,
        width: row.try_get("f_width")?,
        height: row.try_get("f_height")?,
        fps: fps_of(row)?,
        frame_count: row.try_get("f_frame_count")?,
        duration_ms: row.try_get("f_duration_ms")?,
        has_alpha: row.try_get("f_has_alpha")?,
    })
}

/// Why the caller may see a file, and whether it plays with the watermark overlay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionAccess {
    pub purpose: FilePurpose,
    /// The versions the caller can see that hold the file (for a client: shared or released
    /// ones only). Empty for briefs and for files not in any version yet.
    pub versions: Vec<VersionId>,
    /// Some visible version holding it is a released final.
    pub released: bool,
    /// The overlay is on: review files only, when the project's setting is on and the file is
    /// in no visible version or in at least one that inherits it (the safer reading when two
    /// versions disagree). Finals and briefs are never watermarked (D8, D10).
    pub watermark: bool,
}

/// The file, its current renditions and its access facts, or `None` when the caller cannot
/// see the file on this project (deleted, another project, a client and an internal version).
///
/// The summary is the studio one; client routes build their own response from it and must
/// not pass on the studio-only fields.
pub async fn get_for_media(
    conn: &mut PgConnection,
    project: ProjectId,
    id: FileId,
) -> Result<Option<(FileSummary, Vec<RenditionRow>, VersionAccess)>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "select {FILE_COLS}, p.watermark_enabled from app.files f \
         join app.projects p on p.id = f.project_id where f.id = $1 and f.project_id = $2"
    ))
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let file = summary_from(&row)?;
    let project_watermark: bool = row.try_get("watermark_enabled")?;
    let holders: Vec<(Uuid, String, bool)> = sqlx::query_as(
        "select v.id, v.watermark_mode, v.released_at is not null \
         from app.version_items vi join app.versions v on v.id = vi.version_id \
         where vi.file_id = $1 order by v.created_at, v.id",
    )
    .bind(id.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let inherits = holders.is_empty()
        || holders
            .iter()
            .any(|(_, mode, _)| WatermarkMode::from_key(mode) != Some(WatermarkMode::Off));
    let access = VersionAccess {
        purpose: file.purpose,
        versions: holders.iter().map(|(v, _, _)| VersionId(*v)).collect(),
        released: holders.iter().any(|(_, _, released)| *released),
        watermark: file.purpose == FilePurpose::Review && project_watermark && inherits,
    };
    let renditions = current_for_file(conn, id).await?;
    Ok(Some((file, renditions, access)))
}

/// One of the caller's uploads that no live version holds (P-3: "add an uploaded file").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnattachedRow {
    pub id: FileId,
    pub media_kind: MediaKind,
    pub size_bytes: i64,
    /// `uploaded | processing | ready`: the statuses an item accepts.
    pub status: String,
    pub uploaded_at: DateTime<Utc>,
}

/// The context user's own files of `purpose` on the project, finished uploading and not
/// failed, that no live version holds, newest first (studio side; row-level security hides
/// deleted files and deleted versions).
pub async fn list_unattached(
    conn: &mut PgConnection,
    project: ProjectId,
    purpose: FilePurpose,
) -> Result<Vec<UnattachedRow>, sqlx::Error> {
    let rows: Vec<(Uuid, String, i64, String, DateTime<Utc>)> = sqlx::query_as(
        "select f.id, f.media_kind, f.size_bytes, f.status, f.created_at from app.files f \
         where f.project_id = $1 and f.purpose = $2 \
           and f.uploaded_by = app.current_user_id() \
           and f.status in ('uploaded', 'processing', 'ready') \
           and not exists (select 1 from app.version_items vi \
                           join app.versions v on v.id = vi.version_id where vi.file_id = f.id) \
         order by f.created_at desc, f.id desc",
    )
    .bind(project.as_uuid())
    .bind(purpose.key())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, kind, size_bytes, status, uploaded_at)| {
            Some(UnattachedRow {
                id: FileId(id),
                media_kind: MediaKind::from_key(&kind)?,
                size_bytes,
                status,
                uploaded_at,
            })
        })
        .collect())
}

/// Soft-delete a file (studio side; clients delete their briefs through `briefs::delete`).
/// Refused while a live version holds it (`file_in_version`), mid-upload
/// (`upload_in_progress`) and on archived projects.
pub async fn soft_delete(
    conn: &mut PgConnection,
    project: ProjectId,
    id: FileId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let found: Option<(String, String, String)> = sqlx::query_as(
        "select purpose, original_name, status from app.files where id = $1 and project_id = $2",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((purpose, name, status)) = found else {
        return Ok(Outcome::NotFound);
    };
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    delete_found(conn, project, id, &purpose, &name, &status, by, now).await
}

/// The shared tail of a file delete: the version check, the definer function and the audit.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn delete_found(
    conn: &mut PgConnection,
    project: ProjectId,
    id: FileId,
    purpose: &str,
    name: &str,
    status: &str,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    // Mid-upload the session still points at the file (B-5): abort the upload instead.
    if status == "uploading" {
        return Ok(Outcome::Refused("upload_in_progress"));
    }
    // The same rule app.soft_delete_file applies, checked first for the error code.
    let held: bool = sqlx::query_scalar(
        "select exists (select 1 from app.version_items vi \
         join app.versions v on v.id = vi.version_id where vi.file_id = $1)",
    )
    .bind(id.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if held {
        return Ok(Outcome::Refused("file_in_version"));
    }
    let deleted: bool = sqlx::query_scalar("select app.soft_delete_file($1, $2)")
        .bind(id.as_uuid())
        .bind(now)
        .fetch_one(&mut *conn)
        .await?;
    if !deleted {
        return Ok(Outcome::NotFound);
    }
    let action = if purpose == FilePurpose::Brief.key() {
        "brief.deleted"
    } else {
        "file.deleted"
    };
    record(
        conn,
        audit_entry(
            by,
            action,
            "file",
            id.as_uuid(),
            json!({
                "project": project,
                "before": { "original_name": name, "purpose": purpose, "status": status, "deleted": false },
                "after": { "deleted": true },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

/// Queue another pipeline run of a file (studio side), optionally with a new EXR view
/// transform. The job's idempotency key is `process:{file}:{n + 1}` after the `n` runs queued
/// so far (the upload's is `:1`). The file keeps its status and current renditions until the
/// worker commits new ones (Concurrency rule 5).
pub async fn request_reprocess(
    conn: &mut PgConnection,
    project: ProjectId,
    id: FileId,
    exr_view: Option<&str>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<JobId>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let found: Option<(String, String, String, String, Option<String>)> = sqlx::query_as(
        "select purpose, media_kind, source_format, status, exr_view from app.files \
         where id = $1 and project_id = $2 for update",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((purpose, kind, format, status, view_before)) = found else {
        return Ok(Outcome::NotFound);
    };
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if matches!(status.as_str(), "uploading" | "rejected") {
        return Ok(Outcome::Refused("file_not_uploaded"));
    }
    if let Some(view) = exr_view {
        if SourceFormat::from_key(&format) != Some(SourceFormat::Exr) {
            return Ok(Outcome::Refused("exr_view_not_applicable"));
        }
        if !matches!(view, "standard" | "aces_sdr") {
            return Ok(Outcome::Refused("bad_exr_view"));
        }
    }
    let job_kind = FilePurpose::from_key(&purpose)
        .zip(MediaKind::from_key(&kind))
        .and_then(|(p, k)| pipeline_job(p, k));
    let Some(job_kind) = job_kind else {
        return Ok(Outcome::Refused("not_processable"));
    };
    // Studio users read their studio's jobs; the project lock serialises two requests. One
    // processing run of a file at a time (B-1): a newer run committing before an older one
    // would leave the file with the older run's results. The API answers `409`.
    let busy: bool = sqlx::query_scalar(
        "select exists (select 1 from app.jobs where studio_id = $1 and idempotency_key like $2 \
         and status in ('queued', 'running'))",
    )
    .bind(locked.studio.as_uuid())
    .bind(format!("process:{id}:%"))
    .fetch_one(&mut *conn)
    .await?;
    if busy {
        return Ok(Outcome::Refused("file_processing"));
    }
    // Another view is another picture: not while a share of it waits. What was checked counts as not
    // checked by the trigger of 0049.
    let before = view_before.as_deref().unwrap_or("standard");
    if exr_view.is_some_and(|v| v != before) {
        let waits: bool = sqlx::query_scalar(
            "select exists (select 1 from app.pending_shares s \
             join app.version_items vi on vi.version_id = s.version_id where vi.file_id = $1)",
        )
        .bind(id.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
        if waits {
            return Ok(Outcome::Refused("version_share_pending"));
        }
    }
    if let Some(view) = exr_view {
        sqlx::query("update app.files set exr_view = $2 where id = $1")
            .bind(id.as_uuid())
            .bind(view)
            .execute(&mut *conn)
            .await?;
    }
    let last: Option<i64> = sqlx::query_scalar(
        "select max(split_part(idempotency_key, ':', 3)::bigint) from app.jobs \
         where studio_id = $1 and idempotency_key like $2",
    )
    .bind(locked.studio.as_uuid())
    .bind(format!("process:{id}:%"))
    .fetch_one(&mut *conn)
    .await?;
    // Run 1 is the upload's, even when it is missing (files made before the queue existed).
    let next = last.unwrap_or(1).max(1) + 1;
    let job = enqueue_pipeline(conn, locked.studio, id, job_kind, next, now).await?;
    let view_after = exr_view.map(str::to_string).or(view_before.clone());
    record(
        conn,
        audit_entry(
            by,
            "file.reprocessed",
            "file",
            id.as_uuid(),
            json!({
                "project": project,
                "job": job,
                "run": next,
                "before": { "exr_view": view_before },
                "after": { "exr_view": view_after },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(job))
}

/// Enqueue run `run` of the file's pipeline job: key `process:{file}:{run}`, payload
/// `{"file_id": "…"}` (the worker reads the rest from the file row).
pub async fn enqueue_pipeline(
    conn: &mut PgConnection,
    studio: domain::ids::StudioId,
    file: FileId,
    kind: JobKind,
    run: i64,
    now: DateTime<Utc>,
) -> Result<JobId, sqlx::Error> {
    let key = format!("process:{file}:{run}");
    let size: Option<i64> = sqlx::query_scalar("select size_bytes from app.files where id = $1")
        .bind(file.as_uuid())
        .fetch_optional(&mut *conn)
        .await?;
    let priority = domain::media::job_priority(kind, u64::try_from(size.unwrap_or(0)).unwrap_or(0));
    enqueue(
        conn,
        studio,
        &NewJob {
            kind,
            payload: json!({ "file_id": file }),
            idempotency_key: &key,
            priority,
            run_after: now,
        },
        now,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::FILE_COLS;
    use crate::jobs::AGEING_POINTS_PER_HOUR;
    use domain::media::{JobKind, Pool};

    #[test]
    fn queue_ahead_sql_matches_the_claim_ageing() {
        assert!(FILE_COLS.contains(&format!("{AGEING_POINTS_PER_HOUR}.0 * greatest(")));
    }

    #[test]
    fn the_pool_test_in_the_queue_count_is_the_domain_pool() {
        // The count reads "video pool" as kind = 'process_video'; every other kind is general.
        for kind in [
            JobKind::ProcessVideo,
            JobKind::ProcessImage,
            JobKind::ProcessModel,
            JobKind::ProcessFinal,
            JobKind::ProcessBrief,
            JobKind::RenderModelPoster,
            JobKind::CommentSnapshot,
            JobKind::ExpireUploads,
            JobKind::GcObjects,
            JobKind::DecisionExportPdf,
        ] {
            assert_eq!(
                kind == JobKind::ProcessVideo,
                kind.pool() == Pool::Video,
                "{kind:?}"
            );
        }
    }
}
