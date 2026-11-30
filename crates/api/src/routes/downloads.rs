//! Logged downloads of originals (Plan 3, Task 13; D8, D20).
//!
//! `POST /api/projects/{id}/files/{fid}/download` answers `{url, expires_at}`: a 5-minute signed
//! URL for the unwatermarked original, as an attachment.
//!
//! - Review file: studio users with `files.view_internal`. Clients never download review files:
//!   the uniform 404.
//! - Final master: `final.download` once its version is released; studio users with
//!   `final.upload` or `files.view_internal` also before. A studio user who may download only
//!   released finals gets `422 final_not_released`; a client cannot see unreleased finals at
//!   all (404).
//! - Brief: `project.view`; always `application/octet-stream`.
//!
//! The audit entry `file.downloaded {file_id, purpose}` is written in the same transaction,
//! before the URL is returned; it never contains the URL. Storage offers no per-request access
//! log, so the entry records that a link was issued. Download names: clients get
//! `{project} - {slot}.{ext}` for finals (never the original name, which may carry artist
//! names); everything else keeps its original name.

use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::post,
};
use db::audit::{AuditEntry, record};
use db::tx::with_user;
use domain::ids::FileId;
use domain::media::{FilePurpose, download_name};
use domain::principal::Side;
use serde::Serialize;
use serde_json::json;
use storage::Disposition;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::media::{DownloadRight, download_right},
    scope::{instant, parse_id, parse_project_id},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/files/{fid}/download", post(download))
}

/// Download URLs live 5 minutes (Timeouts table).
pub(crate) const DOWNLOAD_TTL: Duration = Duration::from_secs(300);

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct DownloadLink {
    /// Use it at once; never store or share it.
    pub url: String,
    pub expires_at: String,
}

/// `(base, ext)` of a file name: the extension after the last dot, if any.
fn split_ext(name: &str) -> (&str, &str) {
    match name.rsplit_once('.') {
        Some((base, ext)) if !base.is_empty() && !ext.is_empty() => (base, ext),
        _ => (name, ""),
    }
}

/// Undo the RFC 5987 percent-encoding of [`download_name`]'s second value (its `UTF-8''`
/// prefix removed): `Disposition` encodes the real name itself.
fn decode_rfc5987(encoded: &str) -> String {
    let raw = encoded
        .strip_prefix("UTF-8''")
        .unwrap_or(encoded)
        .as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && i + 2 < raw.len()
            && let Some(b) = std::str::from_utf8(&raw[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The attachment disposition for `name`, cleaned by [`download_name`].
fn attachment(base: &str, ext: &str) -> Disposition {
    let (ascii, encoded) = download_name(base, ext);
    Disposition::Attachment {
        ascii,
        utf8: decode_rfc5987(&encoded),
    }
}

type FileRaw = (String, String, String, String, String);

#[utoipa::path(
    post, path = "/api/projects/{id}/files/{fid}/download", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("fid" = uuid::Uuid, Path, description = "File id"),
    ),
    responses(
        (status = 200, body = DownloadLink), (status = 404),
        (status = 422, description = "final_not_released | file_not_uploaded"),
        (status = 503, description = "storage_unavailable")
    )
)]
async fn download(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_file)): Path<(String, String)>,
) -> Result<Json<DownloadLink>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    let file_id: FileId = parse_id(&raw_file)?;
    let now = state.clock.now();
    let link = with_user(&state.db, p.user_id, async |c| {
        // Visibility first: RLS hides deleted files, other projects' files and, for a client,
        // everything but briefs and files of shared or released versions.
        let Some((_, _, access)) = db::files::get_for_media(c, project, file_id).await? else {
            return Err(ApiError::NotFound);
        };
        let purpose = access.purpose;
        match download_right(&p, project, purpose, access.released) {
            DownloadRight::Allowed => {}
            DownloadRight::NotReleased => {
                return Err(ApiError::Unprocessable("final_not_released"));
            }
            DownloadRight::Denied => return Err(ApiError::NotFound),
        }
        let (object_key, content_type, original_name, status, project_name): FileRaw =
            sqlx::query_as(
                "select f.object_key, f.content_type, f.original_name, f.status, p.name \
                 from app.files f join app.projects p on p.id = f.project_id \
                 where f.id = $1 and f.project_id = $2",
            )
            .bind(file_id.as_uuid())
            .bind(project.as_uuid())
            .fetch_optional(&mut *c)
            .await?
            .ok_or(ApiError::NotFound)?;
        if matches!(status.as_str(), "uploading" | "rejected") {
            return Err(ApiError::Unprocessable("file_not_uploaded"));
        }
        let (base, ext) = split_ext(&original_name);
        let disposition = if purpose == FilePurpose::Final && p.side == Side::Client {
            let slot: Option<String> = sqlx::query_scalar(
                "select s.name from app.version_items vi \
                 join app.versions v on v.id = vi.version_id \
                 join app.slots s on s.id = vi.slot_id \
                 where vi.file_id = $1 and v.released_at is not null \
                 order by v.released_at, v.id limit 1",
            )
            .bind(file_id.as_uuid())
            .fetch_optional(&mut *c)
            .await?;
            let base = match slot {
                Some(slot) => format!("{project_name} - {slot}"),
                None => project_name.clone(),
            };
            attachment(&base, ext)
        } else {
            attachment(base, ext)
        };
        let content_type = if purpose == FilePurpose::Brief {
            "application/octet-stream".to_string()
        } else {
            content_type
        };
        // The log entry is written before the link exists and commits with it.
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "file.downloaded",
                target_type: "file",
                target_id: Some(file_id.as_uuid()),
                data: json!({
                    "project": project,
                    "file_id": file_id,
                    "purpose": purpose,
                    "side": match p.side { Side::Studio => "studio", Side::Client => "client" },
                }),
                at: now,
            },
        )
        .await?;
        let signed = state
            .storage
            .presign_get(&object_key, DOWNLOAD_TTL, now, &content_type, disposition)
            .await?;
        Ok(DownloadLink {
            url: signed.url,
            expires_at: instant(signed.expires_at),
        })
    })
    .await?;
    Ok(Json(link))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(download), components(schemas(DownloadLink)))]
pub struct Doc;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_split_and_decode() {
        assert_eq!(split_ext("a.b.mov"), ("a.b", "mov"));
        assert_eq!(split_ext("README"), ("README", ""));
        assert_eq!(split_ext(".hidden"), (".hidden", ""));
        let d = attachment("Spring launch - Hero", "mov");
        assert_eq!(
            d.header_value(),
            "attachment; filename=\"Spring launch - Hero.mov\"; \
             filename*=UTF-8''Spring%20launch%20-%20Hero.mov"
        );
        let d = attachment("Café/ä", "pdf");
        assert_eq!(
            d.header_value(),
            "attachment; filename=\"Caf__.pdf\"; filename*=UTF-8''Caf%C3%A9%C3%A4.pdf"
        );
    }
}
