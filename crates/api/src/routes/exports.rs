//! Plan 8 H3: a project's decision history as CSV or PDF, for the studio (D3-D6).
//!
//! - `GET /api/projects/{id}/history/export.csv` (`history.export`): the CSV at once, as an
//!   attachment named `{project name}-decision-history-{YYYYMMDD}.csv`, with its fingerprint in
//!   `X-Export-Fingerprint`.
//! - `POST /api/projects/{id}/history/export {format: "pdf"}` (`history.export`): `202
//!   {export_id}`. The API writes a self-contained HTML document to
//!   `exports/{studio}/{export}/source.html` and, in one transaction, the export row (`queued`,
//!   24 h), its job (`decision_export_pdf`, payload `{export_id}` only) and the audit entry.
//!   `worker-general` prints it through the render service.
//! - `GET /api/exports/{eid}` (the requester only, still holding `history.export` on the
//!   project): `{status, rows, fingerprint, url?, expires_at}`; `url` is a 5-minute signed
//!   download of the PDF once it is ready.
//!
//! Every export is audited `history.exported {format, rows, fingerprint, project_id}`, in the
//! same transaction. A client, or a studio person without the capability on the project, gets
//! the uniform 404 from every route (the export is never reachable from client routes). A
//! preview session is refused (`403 preview_read_only`): an export writes its audit entry, and a
//! preview may write nothing (ruling H3-R2). Over 5,000 entries: `422 history_too_large`.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use db::audit::{AuditEntry, record};
use db::exports::{NewPdfExport, pdf_key, source_key};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::ProjectId;
use domain::principal::{Principal, Side};
use serde::{Deserialize, Serialize};
use serde_json::json;
use storage::Disposition;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    export::{self, csv_bytes, file_name, fingerprint, html_document},
    extract::Authed,
    routes::downloads::DOWNLOAD_TTL,
    scope::{instant, parse_project_id},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/history/export.csv", get(csv))
        .route("/api/projects/{id}/history/export", post(request_pdf))
        .route("/api/exports/{eid}", get(status))
}

/// The response header carrying the CSV's fingerprint.
pub const FINGERPRINT_HEADER: &str = "x-export-fingerprint";

/// Studio side and `history.export` on the project, else the uniform 404; then no preview.
fn gate(p: &Principal, project: ProjectId) -> Result<(), ApiError> {
    if p.side != Side::Studio || !can(p, Cap::HistoryExport, Some(project)) {
        return Err(ApiError::NotFound);
    }
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    Ok(())
}

fn exported(
    p: &Principal,
    project: ProjectId,
    format: &str,
    rows: usize,
    fingerprint: &str,
    export_id: Option<Uuid>,
    now: chrono::DateTime<chrono::Utc>,
) -> AuditEntry {
    let mut data = json!({
        "format": format,
        "rows": rows,
        "fingerprint": fingerprint,
        "project_id": project,
    });
    if let Some(id) = export_id {
        data["export_id"] = json!(id);
    }
    AuditEntry {
        actor: Some(p.user_id),
        preview_of: p.preview_of,
        action: "history.exported",
        target_type: "project",
        target_id: Some(project.as_uuid()),
        data,
        at: now,
    }
}

/// Everything an export is made of, read in one transaction.
struct Made {
    header: export::ExportHeader,
    rows: Vec<export::ExportRow>,
    csv: Vec<u8>,
    fingerprint: String,
}

async fn make(
    c: &mut sqlx::PgConnection,
    p: &Principal,
    project: ProjectId,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Made, ApiError> {
    // The project itself must be visible to the caller (row-level security).
    if db::on_behalf::project_created_ist(c, project)
        .await?
        .is_none()
    {
        return Err(ApiError::NotFound);
    }
    let rows = export::rows(c, p, project)
        .await?
        .map_err(ApiError::Unprocessable)?;
    let header = export::header(c, p, project, rows.len(), now)
        .await?
        .ok_or(ApiError::NotFound)?;
    let csv = csv_bytes(&header, &rows);
    let fingerprint = fingerprint(&csv);
    Ok(Made {
        header,
        rows,
        csv,
        fingerprint,
    })
}

#[utoipa::path(
    get, path = "/api/projects/{id}/history/export.csv", tag = "history",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses(
        (status = 200, content_type = "text/csv", description = "The decision history; `X-Export-Fingerprint` is its SHA-256"),
        (status = 403, description = "preview_read_only"),
        (status = 404),
        (status = 422, description = "history_too_large")
    )
)]
async fn csv(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    gate(&p, project)?;
    if let Some(limited) = crate::abuse::export_limit(&state, p.user_id).await? {
        return Ok(limited);
    }
    let now = state.clock.now();
    let (bytes, fp, project_name) = with_user(&state.db, p.user_id, async |c| {
        let made = make(c, &p, project, now).await?;
        record(
            c,
            exported(
                &p,
                project,
                "csv",
                made.rows.len(),
                &made.fingerprint,
                None,
                now,
            ),
        )
        .await?;
        Ok::<_, ApiError>((made.csv, made.fingerprint, made.header.name))
    })
    .await?;
    let name = file_name(&project_name, now, "csv");
    let disposition = Disposition::Attachment {
        ascii: name.clone(),
        utf8: name,
    }
    .header_value();
    let mut res = (StatusCode::OK, bytes).into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/csv; charset=utf-8"),
    );
    h.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_str(&disposition).map_err(|_| ApiError::Internal("disposition"))?,
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        FINGERPRINT_HEADER,
        HeaderValue::from_str(&fp).map_err(|_| ApiError::Internal("fingerprint"))?,
    );
    Ok(res)
}

/// What to make.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ExportRequest {
    /// `pdf` (the CSV is a plain download).
    pub format: String,
}

/// A queued export.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ExportQueued {
    pub export_id: Uuid,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/history/export", tag = "history",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = ExportRequest,
    responses(
        (status = 202, body = ExportQueued),
        (status = 400, description = "invalid_request"),
        (status = 403, description = "preview_read_only"),
        (status = 404),
        (status = 422, description = "history_too_large | unsupported_format"),
        (status = 503, description = "storage_unavailable")
    )
)]
async fn request_pdf(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<ExportRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    gate(&p, project)?;
    if let Some(limited) = crate::abuse::export_limit(&state, p.user_id).await? {
        return Ok(limited);
    }
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.format != "pdf" {
        return Err(ApiError::Unprocessable("unsupported_format"));
    }
    let now = state.clock.now();
    // A PDF of this project that the caller already asked for and that is still being made:
    // join it (the same answer), do not queue a second print.
    let open = with_user(&state.db, p.user_id, async |c| {
        db::exports::open_pdf(c, project, now).await
    })
    .await?;
    if let Some(export_id) = open {
        return Ok((StatusCode::ACCEPTED, Json(ExportQueued { export_id })).into_response());
    }
    let id = Uuid::now_v7();
    let key = source_key(p.studio_id, id);
    let stored = std::sync::atomic::AtomicBool::new(false);
    let done = with_user(&state.db, p.user_id, async |c| {
        let made = make(c, &p, project, now).await?;
        let html = html_document(&made.header, &made.rows, &made.fingerprint);
        put_html(&state, &key, html.as_bytes()).await?;
        stored.store(true, std::sync::atomic::Ordering::SeqCst);
        db::exports::create_pdf(
            c,
            &NewPdfExport {
                id,
                studio: p.studio_id,
                project,
                requested_by: p.user_id,
                rows: i32::try_from(made.rows.len()).unwrap_or(i32::MAX),
                fingerprint: &made.fingerprint,
            },
            now,
        )
        .await?;
        record(
            c,
            exported(
                &p,
                project,
                "pdf",
                made.rows.len(),
                &made.fingerprint,
                Some(id),
                now,
            ),
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await;
    if let Err(e) = done {
        // Nothing refers to the document any more: take it back (best effort; an object left
        // behind holds no more than the caller could read).
        if stored.load(std::sync::atomic::Ordering::SeqCst)
            && let Err(gone) = state.storage.delete(&key).await
        {
            tracing::warn!(error = %gone, "could not delete an unused export document");
        }
        return Err(e);
    }
    Ok((StatusCode::ACCEPTED, Json(ExportQueued { export_id: id })).into_response())
}

/// Write `bytes` to `key` through a private temporary file (the store uploads files).
async fn put_html(state: &AppState, key: &str, bytes: &[u8]) -> Result<(), ApiError> {
    let path = std::env::temp_dir().join(format!("xp-export-{}.html", Uuid::now_v7()));
    tokio::fs::write(&path, bytes)
        .await
        .map_err(|_| ApiError::Internal("export temp file"))?;
    let put = state
        .storage
        .put_file(key, &path, "text/html; charset=utf-8")
        .await;
    let _ = tokio::fs::remove_file(&path).await;
    put.map_err(ApiError::from)
}

/// An export's state, for its requester.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ExportStatus {
    pub export_id: Uuid,
    /// `queued | ready | failed | expired`.
    pub status: String,
    pub rows: i32,
    /// SHA-256 of the CSV of the same export (also in the PDF and in the audit entry).
    pub fingerprint: String,
    pub expires_at: String,
    /// A 5-minute download link, only while `ready`. Use it at once; never store it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[utoipa::path(
    get, path = "/api/exports/{eid}", tag = "history",
    security(("session" = [])),
    params(("eid" = uuid::Uuid, Path, description = "Export id")),
    responses(
        (status = 200, body = ExportStatus),
        (status = 403, description = "preview_read_only"),
        (status = 404),
        (status = 503, description = "storage_unavailable")
    )
)]
async fn status(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<ExportStatus>, ApiError> {
    let id: Uuid = raw.parse().map_err(|_| ApiError::NotFound)?;
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    let now = state.clock.now();
    let row = with_user(&state.db, p.user_id, async |c| {
        db::exports::get(c, id).await
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    gate(&p, row.project_id)?;
    let expired = row.expires_at <= now;
    let status = if expired {
        "expired".to_string()
    } else {
        row.status.clone()
    };
    let url = match (&row.object_key, status.as_str()) {
        (Some(key), "ready") if *key == pdf_key(p.studio_id, row.id) => {
            let name = file_name(&row.project_name, row.created_at, "pdf");
            let signed = state
                .storage
                .presign_get(
                    key,
                    DOWNLOAD_TTL,
                    now,
                    "application/pdf",
                    Disposition::Attachment {
                        ascii: name.clone(),
                        utf8: name,
                    },
                )
                .await?;
            Some(signed.url)
        }
        _ => None,
    };
    Ok(Json(ExportStatus {
        export_id: row.id,
        status,
        rows: row.rows,
        fingerprint: row.fingerprint,
        expires_at: instant(row.expires_at),
        url,
    }))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(csv, request_pdf, status),
    components(schemas(ExportRequest, ExportQueued, ExportStatus))
)]
pub struct Doc;
