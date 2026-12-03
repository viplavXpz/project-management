//! Plan 8 H3: decision-history exports (`app.decision_exports`, migration 0030).
//!
//! - Request side (`xp_app` inside `with_user`): [`create_pdf`] inserts the export row and its
//!   job (`decision_export_pdf`, payload `{export_id}` only) in the caller's transaction;
//!   [`get`] reads an export, and row-level security admits only the requester's own.
//! - Worker side (`xp_worker`, through owner definer functions only): [`worker_source`],
//!   [`worker_done`] and [`worker_sweep`].
//!
//! Object keys are fixed by the ids ([`source_key`], [`pdf_key`]); the database refuses a ready
//! export pointing anywhere else.

use chrono::{DateTime, Utc};
use domain::ids::{ProjectId, StudioId, UserId};
use domain::media::JobKind;
use serde_json::json;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

/// How long an export (its row and its objects) lives (D6).
pub const EXPORT_TTL: chrono::Duration = chrono::Duration::hours(24);

/// How long a queued export counts as "still being made" (the job's own limit is 8 minutes).
pub const OPEN_FOR: chrono::Duration = chrono::Duration::minutes(10);

/// The caller's own PDF export of `project` that is still being made (queued, made less than
/// [`OPEN_FOR`] ago, not expired), newest first: a second press joins it instead of queuing
/// another print. Not one that lacks a decision recorded since it was asked for (the history only
/// grows). Row-level security shows the requester their own exports only.
pub async fn open_pdf(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select e.id from app.decision_exports e \
         where e.project_id = $1 and e.format = 'pdf' and e.status = 'queued' \
           and e.created_at > $2 and e.expires_at > $3 \
           and e.rows >= (select count(*) from app.project_history h where h.project_id = $1) \
         order by e.created_at desc limit 1",
    )
    .bind(project.as_uuid())
    .bind(now - OPEN_FOR)
    .bind(now)
    .fetch_optional(conn)
    .await
}

/// Where the API writes the HTML the worker prints.
pub fn source_key(studio: StudioId, export: Uuid) -> String {
    format!("exports/{}/{export}/source.html", studio.as_uuid())
}

/// Where the worker writes the PDF.
pub fn pdf_key(studio: StudioId, export: Uuid) -> String {
    format!("exports/{}/{export}/export.pdf", studio.as_uuid())
}

/// A PDF export as its requester reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportRow {
    pub id: Uuid,
    pub project_id: ProjectId,
    pub project_name: String,
    pub status: String,
    pub rows: i32,
    pub fingerprint: String,
    pub object_key: Option<String>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

/// A PDF export to create.
#[derive(Debug, Clone)]
pub struct NewPdfExport<'a> {
    pub id: Uuid,
    pub studio: StudioId,
    pub project: ProjectId,
    pub requested_by: UserId,
    pub rows: i32,
    pub fingerprint: &'a str,
}

/// Insert the export (`queued`, expiring in [`EXPORT_TTL`]) and its job, in the caller's
/// transaction. Row-level security refuses a client, another studio, another requester or a
/// project the caller cannot see (SQLSTATE `42501`).
pub async fn create_pdf(
    conn: &mut PgConnection,
    e: &NewPdfExport<'_>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.decision_exports \
         (id, studio_id, project_id, requested_by, format, status, rows, fingerprint, \
          created_at, expires_at) \
         values ($1, $2, $3, $4, 'pdf', 'queued', $5, $6, $7, $8)",
    )
    .bind(e.id)
    .bind(e.studio.as_uuid())
    .bind(e.project.as_uuid())
    .bind(e.requested_by.as_uuid())
    .bind(e.rows)
    .bind(e.fingerprint)
    .bind(now)
    .bind(now + EXPORT_TTL)
    .execute(&mut *conn)
    .await?;
    let kind = JobKind::DecisionExportPdf;
    sqlx::query("select app.job_enqueue($1, $2, $3, $4, $5, $8, $6, $7, $6)")
        .bind(Uuid::now_v7())
        .bind(e.studio.as_uuid())
        .bind(kind.key())
        // D14: the id only; the worker reads the rest through a definer function.
        .bind(json!({ "export_id": e.id }))
        .bind(format!("export:{}", e.id))
        .bind(now)
        .bind(i32::try_from(kind.max_attempts()).unwrap_or(i32::MAX))
        .bind(domain::media::job_priority(kind, 0))
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// The export, if it is the caller's own (row-level security), with its project's name.
pub async fn get(conn: &mut PgConnection, id: Uuid) -> Result<Option<ExportRow>, sqlx::Error> {
    type Raw = (
        Uuid,
        Uuid,
        String,
        String,
        i32,
        String,
        Option<String>,
        DateTime<Utc>,
        DateTime<Utc>,
    );
    let row: Option<Raw> = sqlx::query_as(
        "select e.id, e.project_id, p.name, e.status, e.rows, e.fingerprint, e.object_key, \
                e.created_at, e.expires_at \
         from app.decision_exports e join app.projects p on p.id = e.project_id \
         where e.id = $1",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(
        |(id, project, name, status, rows, fingerprint, object_key, created_at, expires_at)| {
            ExportRow {
                id,
                project_id: ProjectId(project),
                project_name: name,
                status,
                rows,
                fingerprint,
                object_key,
                created_at,
                expires_at,
            }
        },
    ))
}

/// What the worker prints for an export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportSource {
    pub studio: StudioId,
    pub status: String,
    pub source_key: String,
    pub pdf_key: String,
    pub expires_at: DateTime<Utc>,
}

/// The export's keys and state (worker; `None` when it is gone).
pub async fn worker_source(pool: &PgPool, id: Uuid) -> Result<Option<ExportSource>, sqlx::Error> {
    let row: Option<(Uuid, String, String, String, DateTime<Utc>)> = sqlx::query_as(
        "select studio_id, status, source_key, pdf_key, expires_at \
         from app.worker_export_source($1)",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(
        |(studio, status, source_key, pdf_key, expires_at)| ExportSource {
            studio: StudioId(studio),
            status,
            source_key,
            pdf_key,
            expires_at,
        },
    ))
}

/// Finish a queued export (worker), in the caller's transaction: `Some((key, bytes))` makes it
/// ready, `None` failed. `false` when nothing changed (gone, expired or already finished).
pub async fn worker_done(
    conn: &mut PgConnection,
    id: Uuid,
    pdf: Option<(&str, i64)>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.worker_export_done($1, $2, $3, $4, $5)")
        .bind(id)
        .bind(pdf.map(|(k, _)| k))
        .bind(pdf.map(|(_, b)| b))
        .bind(pdf.is_some())
        .bind(now)
        .fetch_one(conn)
        .await
}

/// Delete the exports past their expiry (worker) and return the object keys they may have
/// left, per studio, for the collector.
pub async fn worker_sweep(
    pool: &PgPool,
    now: DateTime<Utc>,
) -> Result<Vec<(StudioId, String)>, sqlx::Error> {
    let rows: Vec<(Uuid, String)> =
        sqlx::query_as("select studio_id, object_key from app.worker_exports_sweep($1)")
            .bind(now)
            .fetch_all(pool)
            .await?;
    Ok(rows.into_iter().map(|(s, k)| (StudioId(s), k)).collect())
}

/// How many history exports (CSV and PDF) `user` made after `since`: their `history.exported`
/// audit entries (Plan 8 H4, D8: the export limit). Studio context (audit rows are studio-read).
pub async fn exported_since(
    conn: &mut PgConnection,
    user: UserId,
    since: DateTime<Utc>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.audit_events \
         where actor_user_id = $1 and action = 'history.exported' and at > $2",
    )
    .bind(user.as_uuid())
    .bind(since)
    .fetch_one(conn)
    .await
}
