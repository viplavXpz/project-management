//! Brief files (D9): files with purpose `brief` on the project, not on a version. Everyone on
//! the project sees them (studio members and that project's client members); never other
//! clients. Uploads go through `uploads::begin` like any file. The uploader deletes their own;
//! studio users with `project.edit` delete any (the caller passes that as `can_delete_any`).
//!
//! Lists leave out uploads that never finished (`uploading`, `rejected`): those are upload
//! sessions, which the uploader sees in their own list.

use chrono::{DateTime, Utc};
use domain::ids::{FileId, ProjectId, UserId};
use domain::media::MediaKind;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::record;
use crate::files::delete_found;
use crate::versions::{Outcome, audit_entry, lock_media_project};

/// A brief as studio users see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefStudioRow {
    pub id: FileId,
    pub original_name: String,
    pub media_kind: MediaKind,
    pub content_type: String,
    pub size_bytes: i64,
    /// `uploaded | processing | ready | failed | corrupt`.
    pub status: String,
    pub failure_code: Option<String>,
    pub flags: Vec<String>,
    pub note: Option<String>,
    pub uploaded_by: UserId,
    pub uploaded_at: DateTime<Utc>,
}

/// A brief as client users see it: no status details, flags or uploader identity beyond
/// whether it is the viewer's own (which decides whether they may delete it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BriefClientRow {
    pub id: FileId,
    pub original_name: String,
    pub media_kind: MediaKind,
    pub size_bytes: i64,
    pub note: Option<String>,
    pub uploaded_at: DateTime<Utc>,
    pub mine: bool,
    pub ready: bool,
}

type StudioRaw = (
    Uuid,
    String,
    String,
    String,
    i64,
    String,
    Option<String>,
    Vec<String>,
    Option<String>,
    Uuid,
    DateTime<Utc>,
);

type ClientRaw = (
    Uuid,
    String,
    String,
    i64,
    Option<String>,
    DateTime<Utc>,
    bool,
    bool,
);

pub async fn list_studio(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<BriefStudioRow>, sqlx::Error> {
    let rows: Vec<StudioRaw> = sqlx::query_as(
        "select id, original_name, media_kind, content_type, size_bytes, status, failure_code, \
                flags, note, uploaded_by, created_at \
         from app.files where project_id = $1 and purpose = 'brief' \
           and status not in ('uploading', 'rejected') \
         order by created_at, id",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            Some(BriefStudioRow {
                id: FileId(r.0),
                original_name: r.1,
                media_kind: MediaKind::from_key(&r.2)?,
                content_type: r.3,
                size_bytes: r.4,
                status: r.5,
                failure_code: r.6,
                flags: r.7,
                note: r.8,
                uploaded_by: UserId(r.9),
                uploaded_at: r.10,
            })
        })
        .collect())
}

pub async fn list_client(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<BriefClientRow>, sqlx::Error> {
    let rows: Vec<ClientRaw> = sqlx::query_as(
        "select id, original_name, media_kind, size_bytes, note, created_at, \
                    uploaded_by = app.current_user_id(), status = 'ready' \
             from app.files where project_id = $1 and purpose = 'brief' \
               and status in ('uploaded', 'processing', 'ready') \
             order by created_at, id",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(
            |(id, original_name, kind, size_bytes, note, uploaded_at, mine, ready)| {
                Some(BriefClientRow {
                    id: FileId(id),
                    original_name,
                    media_kind: MediaKind::from_key(&kind)?,
                    size_bytes,
                    note,
                    uploaded_at,
                    mine,
                    ready,
                })
            },
        )
        .collect())
}

/// Project lock, then the brief row: `(project archived, name, status, uploaded_by)`.
async fn lock_brief(
    conn: &mut PgConnection,
    project: ProjectId,
    file: FileId,
) -> Result<Option<(bool, String, String, Uuid)>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(None);
    };
    let row: Option<(String, String, Uuid)> = sqlx::query_as(
        "select original_name, status, uploaded_by from app.files \
         where id = $1 and project_id = $2 and purpose = 'brief'",
    )
    .bind(file.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(name, status, by)| (locked.archived, name, status, by)))
}

/// Soft-delete a brief: the uploader's own, or any with `can_delete_any` (studio
/// `project.edit`). Refused: `not_own_brief`, `project_archived`.
pub async fn delete(
    conn: &mut PgConnection,
    project: ProjectId,
    file: FileId,
    can_delete_any: bool,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some((archived, name, status, uploader)) = lock_brief(conn, project, file).await? else {
        return Ok(Outcome::NotFound);
    };
    if archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if !can_delete_any && uploader != by.as_uuid() {
        return Ok(Outcome::Refused("not_own_brief"));
    }
    delete_found(conn, project, file, "brief", &name, &status, by, now).await
}

/// Change a brief's note (studio side: the uploader, or anyone with `can_edit_any`). A client's
/// note is fixed at upload, since clients may write only the upload result of their brief
/// (`brief_note_locked`).
#[allow(clippy::too_many_arguments)]
pub async fn set_note(
    conn: &mut PgConnection,
    project: ProjectId,
    file: FileId,
    note: Option<&str>,
    can_edit_any: bool,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some((archived, _, _, uploader)) = lock_brief(conn, project, file).await? else {
        return Ok(Outcome::NotFound);
    };
    let side: Option<String> = sqlx::query_scalar("select app.current_side()")
        .fetch_one(&mut *conn)
        .await?;
    if side.as_deref() != Some("studio") {
        return Ok(Outcome::Refused("brief_note_locked"));
    }
    if archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if !can_edit_any && uploader != by.as_uuid() {
        return Ok(Outcome::Refused("not_own_brief"));
    }
    let note = note.map(str::trim).filter(|n| !n.is_empty());
    if note.is_some_and(|n| n.chars().count() > crate::uploads::MAX_NOTE_CHARS) {
        return Ok(Outcome::Refused("note_too_long"));
    }
    let before: Option<String> =
        sqlx::query_scalar("select note from app.files where id = $1 for update")
            .bind(file.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    sqlx::query("update app.files set note = $2 where id = $1")
        .bind(file.as_uuid())
        .bind(note)
        .execute(&mut *conn)
        .await?;
    record(
        conn,
        audit_entry(
            by,
            "brief.updated",
            "file",
            file.as_uuid(),
            json!({ "project": project, "before": { "note": before }, "after": { "note": note } }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}
