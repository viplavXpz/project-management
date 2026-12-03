//! Plan 8 H3: print a decision-history export (D6).
//!
//! The job's payload is `{export_id}` only (D14). The worker reads the export's keys through the
//! owner definer function `app.worker_export_source`, fetches the self-contained HTML the API
//! wrote (`exports/{studio}/{export}/source.html`), copies it into the render scratch (the only
//! directory the render service can read; fix S-1) and asks the render service's `POST /pdf
//! {html_path}` (with `X-Render-Token`) to print it. The service opens it with JavaScript off and
//! every other request aborted. The runner uploads `export.pdf`, marks the export ready through
//! `app.worker_export_done`, and deletes the HTML.

use std::path::{Path, PathBuf};
use std::time::Duration;

use db::jobs::Claimed;
use serde_json::json;
use uuid::Uuid;

use super::model_render::{RenderDir, post_to, render_scratch_dir};
use super::{PipelineError, RenderCtx};

/// The render service's own limit is 180 s per document (one slow CPU); this leaves room to
/// connect and read. `render_limits_agree_and_the_jobs_outlast_them` ties the numbers together.
pub const PDF_TIMEOUT: Duration = Duration::from_secs(195);
/// The largest HTML document the worker prints (5,000 entries are about 3 MB).
pub const MAX_HTML_BYTES: u64 = 32 * 1024 * 1024;
/// The largest PDF the worker accepts back.
pub const MAX_PDF_BYTES: usize = 128 * 1024 * 1024;

/// What an export job found to do.
#[derive(Debug)]
pub enum ExportWork {
    /// Nothing to print: the export is gone, expired or already finished.
    Skip(&'static str),
    /// The PDF is in scratch, not yet uploaded.
    Printed(Printed),
}

#[derive(Debug, Clone)]
pub struct Printed {
    pub export: Uuid,
    pub studio: domain::ids::StudioId,
    pub source_key: String,
    pub pdf_key: String,
    pub expires_at: chrono::DateTime<chrono::Utc>,
    pub local: PathBuf,
}

/// The export id of a job's payload.
pub fn export_id(job: &Claimed) -> Result<Uuid, PipelineError> {
    job.payload
        .get("export_id")
        .and_then(|v| v.as_str())
        .and_then(|s| Uuid::parse_str(s).ok())
        .ok_or_else(|| PipelineError::Permanent("bad_payload", "no export_id".into()))
}

/// The JSON the render service's `/pdf` takes.
pub fn pdf_request_json(html_path: &Path) -> serde_json::Value {
    json!({ "html_path": html_path.to_string_lossy() })
}

/// Fetch the document, print it through the render service at `url` (with `secret`) and keep
/// the PDF under the job's scratch directory.
pub async fn run(
    ctx: &RenderCtx<'_>,
    url: &str,
    secret: &str,
) -> Result<ExportWork, PipelineError> {
    let db = |e: sqlx::Error| PipelineError::Transient("database", e.to_string());
    let id = export_id(ctx.job)?;
    let Some(src) = db::exports::worker_source(ctx.db, id).await.map_err(db)? else {
        return Ok(ExportWork::Skip("export_missing"));
    };
    if src.status != "queued" || src.expires_at <= ctx.clock.now() {
        return Ok(ExportWork::Skip("export_finished"));
    }
    let storage =
        |e: storage::StorageError| PipelineError::Transient("storage_unavailable", e.to_string());
    let Some(meta) = ctx.store.head(&src.source_key).await.map_err(storage)? else {
        return Err(PipelineError::Permanent(
            "source_missing",
            "the export document is gone".into(),
        ));
    };
    if meta.size == 0 || meta.size > MAX_HTML_BYTES {
        return Err(PipelineError::Permanent(
            "source_too_large",
            format!("{} bytes", meta.size),
        ));
    }
    let html = ctx
        .store
        .get_range(&src.source_key, 0, meta.size - 1)
        .await
        .map_err(storage)?;
    // The render service reads only the render scratch (fix S-1); the guard removes the copy.
    let (html_path, _guard) = match render_scratch_dir() {
        Some(root) => {
            let dir = RenderDir::create(&root, ctx.job.id.as_uuid())
                .map_err(|e| PipelineError::Transient("scratch_io", e.to_string()))?;
            (dir.path().join("source.html"), Some(dir))
        }
        None => (ctx.dir.path().join("source.html"), None),
    };
    tokio::fs::write(&html_path, &html)
        .await
        .map_err(|e| PipelineError::Transient("scratch_io", e.to_string()))?;
    let body = pdf_request_json(&html_path);
    let pdf = tokio::select! {
        r = post_to(url, "/pdf", &body, PDF_TIMEOUT, secret, MAX_PDF_BYTES) => r?,
        _ = ctx.cancel.cancelled() => {
            return Err(PipelineError::Transient("cancelled", String::new()));
        }
    };
    if !pdf.starts_with(b"%PDF-") {
        return Err(PipelineError::Transient(
            "render_failed",
            "the renderer did not send a PDF".into(),
        ));
    }
    let local = ctx.dir.path().join("export.pdf");
    tokio::fs::write(&local, &pdf)
        .await
        .map_err(|e| PipelineError::Transient("scratch_io", e.to_string()))?;
    Ok(ExportWork::Printed(Printed {
        export: id,
        studio: src.studio,
        source_key: src.source_key,
        pdf_key: src.pdf_key,
        expires_at: src.expires_at,
        local,
    }))
}
