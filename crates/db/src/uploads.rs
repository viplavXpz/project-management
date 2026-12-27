//! Upload sessions: browser-to-bucket multipart uploads (D5) and the file rows they create.
//!
//! Flow (Concurrency rule 4):
//! 1. [`begin`]: the caller has created the multipart upload in storage for the key
//!    `object_key_original(studio, project, file)` with ids it minted; this classifies the file,
//!    applies the limits and writes the file (`uploading`) and the session (`active`). On a
//!    refusal the caller aborts the multipart upload it created.
//! 2. [`mark_completing`] (transaction A): `active` -> `completing`.
//! 3. Outside any transaction the caller runs `ListParts`, checks them and completes.
//! 4. [`finish`] (transaction B): `completed`, the file `uploaded`, the pipeline job
//!    `process:{file}:1` and the `file.uploaded` audit entry; idempotent. Or
//!    [`fail_completing`]: `aborted`, the file `rejected`.
//!
//! An [`abort`] while completing is refused (`upload_completing`). Sessions are visible to their
//! creator only (row-level security), so anyone else's session is a 404. Every write locks the
//! project, then the session, then the file.

use chrono::{DateTime, Duration, Utc};
use domain::ids::{FileId, ProjectId, SlotId, UploadId, UserId, VersionId};
use domain::media::{
    FilePurpose, MediaKind, PartPlan, SourceFormat, can_edit_items, classify, object_key_original,
    part_plan, pipeline_job,
};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::record;
use crate::files::enqueue_pipeline;
use crate::versions::{FileRef, ItemInput, Outcome, audit_entry, lock_media_project, put_item};

/// Active (or completing) sessions one user may hold at once (D5).
pub const MAX_ACTIVE_UPLOADS: i64 = 50;
/// How long a session lives (D5).
pub const SESSION_DAYS: i64 = 7;
/// Most characters of a brief's note.
pub const MAX_NOTE_CHARS: usize = 300;
/// Most bytes of one brief file (S-6): briefs are reference material, not masters.
pub const MAX_BRIEF_BYTES: u64 = domain::media::MAX_BRIEF_FILE_BYTES;
/// Most bytes of all of a project's briefs together, unfinished uploads included (S-6).
pub const MAX_PROJECT_BRIEF_BYTES: u64 = 20 * 1024 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct NewUpload<'a> {
    pub purpose: FilePurpose,
    pub filename: &'a str,
    pub size: u64,
    /// Briefs only.
    pub note: Option<&'a str>,
    /// The version and item the file is for (review and final files): [`finish`] puts it there.
    pub target: Option<(VersionId, SlotId)>,
}

/// A session with its file. `object_key` and `s3_upload_id` are for storage calls only; they
/// are never logged or audited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadRow {
    pub id: UploadId,
    pub project_id: ProjectId,
    pub file_id: FileId,
    pub purpose: FilePurpose,
    pub object_key: String,
    pub s3_upload_id: String,
    pub plan: PartPlan,
    /// `active | completing | completed | aborted | expired`.
    pub status: String,
    pub expires_at: DateTime<Utc>,
    pub original_name: String,
    pub size: u64,
}

/// The Content-Type stored with the original (and sent on download). The API creates the
/// multipart upload with the same value.
pub fn content_type(format: SourceFormat) -> &'static str {
    match format {
        SourceFormat::Mp4 => "video/mp4",
        SourceFormat::Mov => "video/quicktime",
        SourceFormat::Jpeg => "image/jpeg",
        SourceFormat::Png => "image/png",
        SourceFormat::Tiff => "image/tiff",
        SourceFormat::Exr => "image/x-exr",
        SourceFormat::Psd => "image/vnd.adobe.photoshop",
        SourceFormat::Glb => "model/gltf-binary",
        SourceFormat::Pdf => "application/pdf",
        // Briefs that are stored as is: always downloaded as an attachment (D9).
        SourceFormat::Other => "application/octet-stream",
    }
}

type Raw = (
    Uuid,
    Uuid,
    Uuid,
    String,
    String,
    String,
    i64,
    i32,
    String,
    DateTime<Utc>,
    String,
    i64,
);

const SELECT: &str = "select s.id, s.project_id, s.file_id, f.purpose, f.object_key, s.s3_upload_id, \
     s.part_bytes, s.parts, s.status, s.expires_at, f.original_name, f.size_bytes \
     from app.upload_sessions s join app.files f on f.id = s.file_id";

fn convert(raw: Raw) -> Option<UploadRow> {
    let (
        id,
        project,
        file,
        purpose,
        object_key,
        s3,
        part_bytes,
        parts,
        status,
        expires_at,
        name,
        size,
    ) = raw;
    Some(UploadRow {
        id: UploadId(id),
        project_id: ProjectId(project),
        file_id: FileId(file),
        purpose: FilePurpose::from_key(&purpose)?,
        object_key,
        s3_upload_id: s3,
        plan: PartPlan {
            part_bytes: u64::try_from(part_bytes).ok()?,
            parts: u32::try_from(parts).ok()?,
        },
        status,
        expires_at,
        original_name: name,
        size: u64::try_from(size).ok()?,
    })
}

/// Start an upload: classify (`empty_file`, `file_too_large`, `unsupported_type`), refuse on an
/// archived project (`project_archived`), for a client anything but a brief
/// (`purpose_not_allowed`), a note on a non-brief (`note_only_for_briefs`) or a long one
/// (`note_too_long`), a bad name (`bad_filename`), a brief over 2 GiB or past the project's
/// 20 GiB of briefs (`brief_quota`; one file over 2 GiB is `brief_too_large`), and a 51st active session (`too_many_uploads`). The capability (`version.upload`, `final.upload`, `brief.upload`) is
/// the caller's.
#[allow(clippy::too_many_arguments)]
pub async fn begin(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    u: &NewUpload<'_>,
    s3_upload_id: &str,
    ids: (UploadId, FileId),
    now: DateTime<Utc>,
) -> Result<Outcome<UploadRow>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let side: Option<String> = sqlx::query_scalar("select app.current_side()")
        .fetch_one(&mut *conn)
        .await?;
    if side.as_deref() != Some("studio") && u.purpose != FilePurpose::Brief {
        return Ok(Outcome::Refused("purpose_not_allowed"));
    }
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    // Under the project lock, so a share that went first is seen: nobody sends a file to a version
    // that froze a moment ago.
    if let Some((version, _)) = u.target {
        let Some(facts) = crate::versions::facts(conn, version).await? else {
            return Ok(Outcome::NotFound);
        };
        if let Err(code) = can_edit_items(&facts) {
            return Ok(Outcome::Refused(code));
        }
        // Nor to one whose share waits: that file could not get in, and would stop the share.
        let waits: bool = sqlx::query_scalar(
            "select exists (select 1 from app.pending_shares where version_id = $1)",
        )
        .bind(version.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
        if waits {
            return Ok(Outcome::Refused("version_share_pending"));
        }
    }
    let (format, kind) = match classify(u.purpose, u.filename, u.size) {
        Ok(found) => found,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let name = u.filename.trim();
    if !filename_ok(name) {
        return Ok(Outcome::Refused("bad_filename"));
    }
    let note = match u.note.map(str::trim).filter(|n| !n.is_empty()) {
        Some(_) if u.purpose != FilePurpose::Brief => {
            return Ok(Outcome::Refused("note_only_for_briefs"));
        }
        Some(n) if n.chars().count() > MAX_NOTE_CHARS => {
            return Ok(Outcome::Refused("note_too_long"));
        }
        other => other,
    };
    if u.purpose == FilePurpose::Brief {
        if u.size > MAX_BRIEF_BYTES {
            // MEDIA-13: this one file is too big; the project's budget is another sentence.
            return Ok(Outcome::Refused("brief_too_large"));
        }
        // Live briefs of the project (row-level security shows every one of them to both
        // sides), including uploads still running; the project lock serialises two begins.
        let used: i64 = sqlx::query_scalar(
            "select coalesce(sum(size_bytes), 0)::bigint from app.files              where project_id = $1 and purpose = 'brief' and status <> 'rejected'",
        )
        .bind(project.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
        if u64::try_from(used)
            .unwrap_or(u64::MAX)
            .saturating_add(u.size)
            > MAX_PROJECT_BRIEF_BYTES
        {
            return Ok(Outcome::Refused("brief_quota"));
        }
    }
    let active: i64 = sqlx::query_scalar(
        "select count(*) from app.upload_sessions where created_by = $1 \
         and status in ('active', 'completing') and expires_at > $2",
    )
    .bind(by.as_uuid())
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    if active >= MAX_ACTIVE_UPLOADS {
        return Ok(Outcome::Refused("too_many_uploads"));
    }
    let (upload, file) = ids;
    let object_key = object_key_original(locked.studio, project, file);
    let size =
        i64::try_from(u.size).map_err(|_| sqlx::Error::Protocol("size out of range".into()))?;
    // Product call (d): a new EXR is shown through the ACES view; files from before it keep
    // `standard` (migration 0021). Other formats have no view.
    let exr_view = (format == SourceFormat::Exr).then_some("aces_sdr");
    // status is left to its default ('uploading').
    sqlx::query(
        "insert into app.files (id, studio_id, project_id, purpose, media_kind, source_format, \
         original_name, content_type, size_bytes, object_key, note, uploaded_by, created_at, \
         exr_view) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
    )
    .bind(file.as_uuid())
    .bind(locked.studio.as_uuid())
    .bind(project.as_uuid())
    .bind(u.purpose.key())
    .bind(kind.key())
    .bind(format.key())
    .bind(name)
    .bind(content_type(format))
    .bind(size)
    .bind(&object_key)
    .bind(note)
    .bind(by.as_uuid())
    .bind(now)
    .bind(exr_view)
    .execute(&mut *conn)
    .await?;
    let plan = part_plan(u.size);
    let expires_at = now + Duration::days(SESSION_DAYS);
    sqlx::query(
        "insert into app.upload_sessions (id, studio_id, project_id, file_id, s3_upload_id, \
         part_bytes, parts, created_by, created_at, expires_at, version_id, slot_id) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(upload.as_uuid())
    .bind(locked.studio.as_uuid())
    .bind(project.as_uuid())
    .bind(file.as_uuid())
    .bind(s3_upload_id)
    .bind(i64::try_from(plan.part_bytes).unwrap_or(i64::MAX))
    .bind(i32::try_from(plan.parts).unwrap_or(i32::MAX))
    .bind(by.as_uuid())
    .bind(now)
    .bind(expires_at)
    .bind(u.target.map(|(version, _)| version.as_uuid()))
    .bind(u.target.map(|(_, slot)| slot.as_uuid()))
    .execute(&mut *conn)
    .await?;
    Ok(Outcome::Done(UploadRow {
        id: upload,
        project_id: project,
        file_id: file,
        purpose: u.purpose,
        object_key,
        s3_upload_id: s3_upload_id.to_string(),
        plan,
        status: "active".to_string(),
        expires_at,
        original_name: name.to_string(),
        size: u.size,
    }))
}

/// The caller's own session, or `None` (someone else's, unknown, or its file deleted).
pub async fn get_own(
    conn: &mut PgConnection,
    id: UploadId,
) -> Result<Option<UploadRow>, sqlx::Error> {
    let row: Option<Raw> = sqlx::query_as(&format!(
        "{SELECT} where s.id = $1 and s.created_by = app.current_user_id()"
    ))
    .bind(id.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.and_then(convert))
}

/// The caller's unfinished sessions (`active` or `completing`), oldest first: what the uploader
/// offers to resume.
pub async fn list_own_active(
    conn: &mut PgConnection,
    project: Option<ProjectId>,
) -> Result<Vec<UploadRow>, sqlx::Error> {
    let rows: Vec<Raw> = sqlx::query_as(&format!(
        "{SELECT} where s.created_by = app.current_user_id() \
         and s.status in ('active', 'completing') and ($1::uuid is null or s.project_id = $1) \
         order by s.created_at, s.id"
    ))
    .bind(project.map(|p| p.as_uuid()))
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().filter_map(convert).collect())
}

/// Project lock, then the session lock; the session's status, or `None` when it is not the
/// caller's.
async fn lock_session(
    conn: &mut PgConnection,
    id: UploadId,
) -> Result<Option<(String, DateTime<Utc>)>, sqlx::Error> {
    Ok(lock_session_in(conn, id)
        .await?
        .map(|(status, expires, _)| (status, expires)))
}

/// [`lock_session`], also answering whether the project is archived.
async fn lock_session_in(
    conn: &mut PgConnection,
    id: UploadId,
) -> Result<Option<(String, DateTime<Utc>, bool)>, sqlx::Error> {
    let project: Option<Uuid> = sqlx::query_scalar(
        "select project_id from app.upload_sessions where id = $1 and created_by = app.current_user_id()",
    )
    .bind(id.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some(project) = project else {
        return Ok(None);
    };
    let Some(locked) = lock_media_project(conn, ProjectId(project)).await? else {
        return Ok(None);
    };
    let row: Option<(String, DateTime<Utc>)> = sqlx::query_as(
        "select status, expires_at from app.upload_sessions where id = $1 for update",
    )
    .bind(id.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(status, expires)| (status, expires, locked.archived)))
}

async fn reload(conn: &mut PgConnection, id: UploadId) -> Result<Outcome<UploadRow>, sqlx::Error> {
    Ok(match get_own(conn, id).await? {
        Some(row) => Outcome::Done(row),
        None => Outcome::NotFound,
    })
}

/// Transaction A of a complete. Answers the session with status `completing` (go on with the
/// storage calls) or `completed` (already done: answer the earlier result). Refused:
/// `upload_not_active` (aborted or expired), `upload_expired` (past its expiry),
/// `project_archived` (an unfinished upload of an archived project, S-7). A retried complete of
/// a session still `completing` refreshes `completing_since`, so the stuck-upload sweep does not
/// take it back while this attempt runs (B-4).
pub async fn mark_completing(
    conn: &mut PgConnection,
    id: UploadId,
    now: DateTime<Utc>,
) -> Result<Outcome<UploadRow>, sqlx::Error> {
    let Some((status, expires_at, archived)) = lock_session_in(conn, id).await? else {
        return Ok(Outcome::NotFound);
    };
    if archived && matches!(status.as_str(), "active" | "completing") {
        return Ok(Outcome::Refused("project_archived"));
    }
    match status.as_str() {
        "active" if expires_at <= now => Ok(Outcome::Refused("upload_expired")),
        "completing" => {
            sqlx::query("update app.upload_sessions set completing_since = $2 where id = $1")
                .bind(id.as_uuid())
                .bind(now)
                .execute(&mut *conn)
                .await?;
            reload(conn, id).await
        }
        "active" => {
            sqlx::query(
                "update app.upload_sessions set status = 'completing', completing_since = $2 \
                 where id = $1",
            )
            .bind(id.as_uuid())
            .bind(now)
            .execute(&mut *conn)
            .await?;
            reload(conn, id).await
        }
        "completed" => reload(conn, id).await,
        _ => Ok(Outcome::Refused("upload_not_active")),
    }
}

/// Transaction B of a complete, after storage confirmed the object. Idempotent: a second call
/// answers the same file and enqueues and audits nothing. `sha256` is the browser's hash;
/// without it the file is flagged `client_hash_missing` and verified by the worker only (D6).
/// A file with a target goes into its version in the same transaction, so there is no moment in
/// which the upload is over and the version is still without it (a share could slip in). When the
/// version refuses it by now (deleted, the item has comments) the file stays an uploaded file that
/// can be added by hand, and the answer says why it is not in the version (never silently).
pub async fn finish(
    conn: &mut PgConnection,
    id: UploadId,
    sha256: Option<[u8; 32]>,
    now: DateTime<Utc>,
) -> Result<Outcome<Finished>, sqlx::Error> {
    let Some((status, _)) = lock_session(conn, id).await? else {
        return Ok(Outcome::NotFound);
    };
    let Outcome::Done(row) = reload(conn, id).await? else {
        return Ok(Outcome::NotFound);
    };
    match status.as_str() {
        "completed" => {
            // The same answer again: whether the file is in its version now.
            let missing: bool = sqlx::query_scalar(
                "select s.version_id is not null and not exists ( \
                     select 1 from app.version_items vi \
                     where vi.version_id = s.version_id and vi.file_id = s.file_id) \
                 from app.upload_sessions s where s.id = $1",
            )
            .bind(id.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
            return Ok(Outcome::Done(Finished {
                file_id: row.file_id,
                not_attached: missing.then_some("not_attached"),
            }));
        }
        "completing" => {}
        _ => return Ok(Outcome::Refused("upload_not_active")),
    }
    let (studio, kind): (Uuid, String) =
        sqlx::query_as("select studio_id, media_kind from app.files where id = $1 for update")
            .bind(row.file_id.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    sqlx::query(
        "update app.upload_sessions set status = 'completed', completed_at = $2 where id = $1",
    )
    .bind(id.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let hash: Option<&[u8]> = sha256.as_ref().map(|h| h.as_slice());
    sqlx::query(
        "update app.files set status = 'uploaded', sha256_claimed = $2, \
                flags = case when $2::bytea is null and not ('client_hash_missing' = any(flags)) \
                             then flags || array['client_hash_missing']::text[] else flags end \
         where id = $1",
    )
    .bind(row.file_id.as_uuid())
    .bind(hash)
    .execute(&mut *conn)
    .await?;
    let job = match MediaKind::from_key(&kind).and_then(|k| pipeline_job(row.purpose, k)) {
        Some(job_kind) => Some(
            enqueue_pipeline(
                conn,
                domain::ids::StudioId(studio),
                row.file_id,
                job_kind,
                1,
                now,
            )
            .await?,
        ),
        None => None,
    };
    let actor = row_actor(conn).await?;
    record(
        conn,
        audit_entry(
            actor,
            "file.uploaded",
            "file",
            row.file_id.as_uuid(),
            json!({
                "project": row.project_id,
                "upload": id,
                "purpose": row.purpose,
                "original_name": row.original_name,
                "size_bytes": row.size,
                "browser_hash": sha256.is_some(),
                "job": job,
                "before": { "status": "uploading" },
                "after": { "status": "uploaded" },
            }),
            now,
        ),
    )
    .await?;
    let target: (Option<Uuid>, Option<Uuid>) =
        sqlx::query_as("select version_id, slot_id from app.upload_sessions where id = $1")
            .bind(id.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    let mut not_attached = None;
    if let (Some(version), Some(slot)) = target {
        let item = ItemInput {
            slot: SlotId(slot),
            file: FileRef::Uploaded(row.file_id),
        };
        match put_item(conn, row.project_id, VersionId(version), item, actor, now).await? {
            Outcome::Done(()) => {}
            Outcome::Refused(code) => not_attached = Some(code),
            Outcome::NotFound => not_attached = Some("version_not_found"),
        }
        if let Some(code) = not_attached {
            tracing::warn!(upload = %id.as_uuid(), code, "an uploaded file could not go into its version");
        }
    }
    Ok(Outcome::Done(Finished {
        file_id: row.file_id,
        not_attached,
    }))
}

/// What the end of an upload came to: the file, and why it is not in the version it was sent to
/// (`None` when it is, or when it had no version).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Finished {
    pub file_id: FileId,
    pub not_attached: Option<&'static str>,
}

/// An upload that is still running for a version.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Unfinished {
    pub version_id: Uuid,
    pub user_id: Uuid,
    pub started_at: DateTime<Utc>,
}

/// The uploads still running for `versions`, whoever sends them and from whichever browser,
/// oldest first. Empty for a client.
pub async fn unfinished_for(
    conn: &mut PgConnection,
    versions: &[Uuid],
    now: DateTime<Utc>,
) -> Result<Vec<Unfinished>, sqlx::Error> {
    if versions.is_empty() {
        return Ok(Vec::new());
    }
    sqlx::query_as("select version_id, user_id, started_at from app.unfinished_uploads($1, $2)")
        .bind(versions)
        .bind(now)
        .fetch_all(conn)
        .await
}

/// Stop waiting for the unfinished uploads of a version (`version.share`, the caller's check and
/// the database's): their time ends now, the worker cleans up. Answers how many. An upload that
/// is being completed is not touched: it is seconds from done.
pub async fn stop_for_version(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<u32>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let here: bool = sqlx::query_scalar(
        "select exists (select 1 from app.versions where id = $1 and project_id = $2)",
    )
    .bind(version.as_uuid())
    .bind(project.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if !here {
        return Ok(Outcome::NotFound);
    }
    let stopped: Vec<Uuid> = sqlx::query_scalar("select app.version_stop_uploads($1, $2)")
        .bind(version.as_uuid())
        .bind(now)
        .fetch_all(&mut *conn)
        .await?;
    if !stopped.is_empty() {
        record(
            conn,
            audit_entry(
                by,
                "version.uploads_stopped",
                "version",
                version.as_uuid(),
                json!({ "project": project, "uploads": stopped }),
                now,
            ),
        )
        .await?;
    }
    Ok(Outcome::Done(
        u32::try_from(stopped.len()).unwrap_or(u32::MAX),
    ))
}

/// The context user (sessions are only ever touched by their creator).
async fn row_actor(conn: &mut PgConnection) -> Result<UserId, sqlx::Error> {
    let user: Option<Uuid> = sqlx::query_scalar("select app.current_user_id()")
        .fetch_one(conn)
        .await?;
    user.map(UserId).ok_or(sqlx::Error::RowNotFound)
}

/// Mark the file `rejected` (with `code` for the studio; a client's own brief keeps only the
/// status, since clients may not write failure details).
async fn reject_file(conn: &mut PgConnection, file: FileId, code: &str) -> Result<(), sqlx::Error> {
    let side: Option<String> = sqlx::query_scalar("select app.current_side()")
        .fetch_one(&mut *conn)
        .await?;
    let studio = side.as_deref() == Some("studio");
    sqlx::query(
        "update app.files set status = 'rejected', \
                failure_code = case when $3 then $2 else failure_code end \
         where id = $1 and status = 'uploading'",
    )
    .bind(file.as_uuid())
    .bind(code)
    .bind(studio)
    .execute(conn)
    .await?;
    Ok(())
}

/// Transaction B when storage refused the upload (`size_mismatch`, `parts_missing`, ...): the
/// session is `aborted` and the file `rejected`. The caller aborts the multipart upload.
pub async fn fail_completing(
    conn: &mut PgConnection,
    id: UploadId,
    code: &'static str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let Some((status, _)) = lock_session(conn, id).await? else {
        return Ok(());
    };
    if !matches!(status.as_str(), "active" | "completing") {
        return Ok(());
    }
    let Outcome::Done(row) = reload(conn, id).await? else {
        return Ok(());
    };
    sqlx::query("update app.upload_sessions set status = 'aborted' where id = $1")
        .bind(id.as_uuid())
        .execute(&mut *conn)
        .await?;
    reject_file(conn, row.file_id, code).await?;
    release_created_slot(conn, id, now).await?;
    queue_rejected_original(conn, row.file_id, now).await
}

/// Queue the original of a rejected upload for collection (B-3): a complete may have finished
/// in storage after all, and nothing else would ever remove that object.
async fn queue_rejected_original(
    conn: &mut PgConnection,
    file: FileId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("select app.gc_rejected_original($1, $2)")
        .bind(file.as_uuid())
        .bind(now)
        .execute(conn)
        .await?;
    Ok(())
}

/// Remember the slot this upload's begin created (MEDIA-7): cancelling or expiring the upload
/// deletes it again when nothing holds it.
pub async fn set_created_slot(
    conn: &mut PgConnection,
    upload: UploadId,
    slot: domain::ids::SlotId,
) -> Result<(), sqlx::Error> {
    sqlx::query("select app.upload_set_created_slot($1, $2)")
        .bind(upload.as_uuid())
        .bind(slot.as_uuid())
        .execute(conn)
        .await?;
    Ok(())
}

/// Delete the slot an upload's begin created when the upload ends without a file in it.
async fn release_created_slot(
    conn: &mut PgConnection,
    upload: UploadId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("select app.upload_release_slot($1, $2)")
        .bind(upload.as_uuid())
        .bind(now)
        .execute(conn)
        .await?;
    Ok(())
}

/// Abort an unfinished upload (the caller then aborts it in storage). Idempotent for a session
/// already aborted or expired; refused while completing (`upload_completing`) and once
/// completed (`upload_not_active`).
pub async fn abort(
    conn: &mut PgConnection,
    id: UploadId,
    _by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<UploadRow>, sqlx::Error> {
    let Some((status, _)) = lock_session(conn, id).await? else {
        return Ok(Outcome::NotFound);
    };
    match status.as_str() {
        "completing" => Ok(Outcome::Refused("upload_completing")),
        "completed" => Ok(Outcome::Refused("upload_not_active")),
        "aborted" | "expired" => reload(conn, id).await,
        _ => {
            let Outcome::Done(row) = reload(conn, id).await? else {
                return Ok(Outcome::NotFound);
            };
            sqlx::query("update app.upload_sessions set status = 'aborted' where id = $1")
                .bind(id.as_uuid())
                .execute(&mut *conn)
                .await?;
            reject_file(conn, row.file_id, "aborted").await?;
            queue_rejected_original(conn, row.file_id, now).await?;
            release_created_slot(conn, id, now).await?;
            reload(conn, id).await
        }
    }
}

/// Whether an original file name may be stored (FUZZ-16): 1 to 255 characters, no control
/// characters, no path separators or angle brackets, no leading dot (hidden, or an empty stem
/// like ".pdf") and no leading `=`, `+` or `@` (a spreadsheet would run it as a formula).
fn filename_ok(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= 255
        && !name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | '<' | '>' | '"'))
        && !name.starts_with(['.', '=', '+', '@'])
}

#[cfg(test)]
mod filename_tests {
    use super::filename_ok;

    #[test]
    fn filenames() {
        for ok in [
            "a.mp4",
            "My file (v2).mov",
            "-final.mov",
            "été 2.png",
            "a.b.c",
        ] {
            assert!(filename_ok(ok), "{ok}");
        }
        for bad in [
            "",
            ".pdf",
            "../../a.pdf",
            "a/b.pdf",
            "a\\b.pdf",
            "<script>.html",
            "=cmd.pdf",
            "+1.pdf",
            "@x.pdf",
            "a\nb.pdf",
            "a\"b.pdf",
        ] {
            assert!(!filename_ok(bad), "{bad:?}");
        }
        assert!(!filename_ok(&"x".repeat(256)));
    }
}
