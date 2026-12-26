//! Resumable browser-to-bucket uploads (Plan 3, D5 and Concurrency rule 4).
//!
//! - `POST /api/projects/{id}/uploads` (review: `version.upload`, final: `final.upload`, brief:
//!   `brief.upload`): classifies the file, creates the multipart upload in storage **before** the
//!   transaction (with ids minted here), then writes the file and the session. When the
//!   transaction refuses or fails, the multipart upload is aborted again (`expire_uploads` and the
//!   bucket lifecycle are the backstops). An optional `version_id` with `slot_id` or `slot_name`
//!   checks the target up front (the version is editable and of the file's kind; a new slot name
//!   creates the slot; with neither, a new slot named `Item N`, or `Final file N` for a final, is
//!   made: never a name from the file), so nobody uploads 10 GB into a frozen version; the
//!   complete puts the file into the version in its own transaction (the browser's
//!   `PUT .../versions/{vid}/items/{sid}` after it changes nothing then).
//!   Briefs: at most 2 GiB each (`422 brief_too_large`) and 20 GiB per project (`422 brief_quota`).
//! - `POST /api/uploads/{uid}/parts`: presigned part URLs (1 h), at most 50 per call.
//! - `GET /api/uploads/{uid}`: the session with the parts storage already holds (`ListParts`).
//! - `POST /api/uploads/{uid}/complete`: transaction A (`completing`), storage outside any
//!   transaction (`ListParts`, the size check, `CompleteMultipartUpload`; a `NoSuchUpload` is a
//!   `HEAD` of the key), then transaction B (`completed`, the file `uploaded`, the pipeline job).
//!   A second complete answers the same `200`. Bad parts: `422 parts_missing | size_mismatch`, and
//!   the session is aborted.
//! - `DELETE /api/uploads/{uid}`: abort (`409 upload_completing` while completing).
//! - `GET /api/me/uploads?project=`: the caller's unfinished sessions (the resume list).
//!
//! Sessions are their creator's only: anyone else's, an unknown id and a malformed id are the
//! same `404`. The capability is checked again on every call, so someone who lost it cannot
//! carry on. Presigned URLs are minted only after those checks and are never logged.

use std::time::Duration;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State, rejection::JsonRejection, rejection::QueryRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use db::tx::with_user;
use db::uploads::{NewUpload, UploadRow};
use db::versions::Outcome;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{FileId, ProjectId, SlotId, UploadId, VersionId};
use domain::media::{FilePurpose, check_part_request, check_parts, classify, object_key_original};
use domain::principal::{Principal, Side};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sqlx::PgConnection;
use storage::{ObjectStore, StorageError};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{has_control, instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/uploads", post(begin))
        .route("/api/uploads/{uid}", get(status).delete(abort))
        .route("/api/uploads/{uid}/parts", post(sign_parts))
        .route("/api/uploads/{uid}/complete", post(complete))
        .route("/api/me/uploads", get(mine))
}

/// How long a presigned part URL lives (D5).
pub const PART_URL_TTL: Duration = Duration::from_secs(3600);

/// The capability an upload of this purpose needs.
pub fn purpose_cap(purpose: FilePurpose) -> Cap {
    match purpose {
        FilePurpose::Review => Cap::VersionUpload,
        FilePurpose::Final => Cap::FinalUpload,
        FilePurpose::Brief => Cap::BriefUpload,
    }
}

/// A JSON body that may be left out entirely (`{}` is assumed then).
pub(crate) fn optional_json<T: DeserializeOwned + Default>(bytes: &Bytes) -> Result<T, ApiError> {
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(T::default());
    }
    serde_json::from_slice(bytes).map_err(|_| ApiError::InvalidRequest)
}

pub(crate) fn outcome_of<T>(out: Outcome<T>) -> Result<T, ApiError> {
    match out {
        Outcome::Done(v) => Ok(v),
        Outcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        Outcome::NotFound => Err(ApiError::NotFound),
    }
}

// ---------------------------------------------------------------------------------------------
// Begin
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct BeginUpload {
    pub purpose: FilePurpose,
    pub filename: String,
    /// Bytes: at most 2 GiB for a review original or a brief, 10 GiB for a final.
    pub size: u64,
    /// The version the file is meant for (review or final): checked to be editable now.
    pub version_id: Option<Uuid>,
    /// An existing slot of that version's milestone...
    pub slot_id: Option<Uuid>,
    /// ...or a slot name, found ignoring case or created.
    pub slot_name: Option<String>,
    /// Briefs only, up to 300 characters.
    pub note: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UploadStarted {
    pub upload_id: Uuid,
    pub file_id: Uuid,
    pub part_bytes: u64,
    pub parts: u32,
    pub expires_at: String,
    /// The slot the file is for, when a version target was given with a slot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slot_id: Option<Uuid>,
}

enum SlotRef {
    Id(SlotId),
    Name(String),
}

/// Checks the version target of an upload and resolves its slot (creating one by name).
async fn resolve_target(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    version: VersionId,
    purpose: FilePurpose,
    slot: Option<SlotRef>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Option<(SlotId, bool)>, ApiError> {
    let v = db::versions::get_studio(c, project, version)
        .await?
        .ok_or(ApiError::NotFound)?;
    if v.kind.key() != purpose.key() {
        return Err(ApiError::Unprocessable("file_purpose_mismatch"));
    }
    crate::routes::versions::own_job(c, project, v.milestone_id).await?;
    let facts = db::versions::facts(c, version)
        .await?
        .ok_or(ApiError::NotFound)?;
    domain::media::can_edit_items(&facts).map_err(ApiError::Unprocessable)?;
    // Creating a slot is a slot write, with the capability of the file's purpose (a final
    // master's slot needs `final.upload`, not `version.upload`).
    require_in(p, purpose_cap(purpose), project)?;
    let Some(slot) = slot else {
        // No slot named: a new one with a neutral name, never one taken from the file name
        // (which can carry artist names or studio numbering to the client, P-1/S-1).
        let prefix = if purpose == FilePurpose::Final {
            "Final file"
        } else {
            "Item"
        };
        // The number is chosen under the project lock, so two uploads at once never collide.
        let id = outcome_of(
            db::slots::create_neutral(c, project, v.milestone_id, prefix, p.user_id, now).await?,
        )?;
        return Ok(Some((id, true)));
    };
    let slots = db::slots::list(c, v.milestone_id).await?;
    match slot {
        SlotRef::Id(id) => {
            if slots.iter().any(|s| s.id == id) {
                Ok(Some((id, false)))
            } else {
                Err(ApiError::Unprocessable("slot_not_found"))
            }
        }
        SlotRef::Name(name) => {
            let wanted = name.trim().to_lowercase();
            if let Some(found) = slots.iter().find(|s| s.name.to_lowercase() == wanted) {
                return Ok(Some((found.id, false)));
            }
            let id = outcome_of(
                db::slots::create(c, project, v.milestone_id, &name, p.user_id, now).await?,
            )?;
            Ok(Some((id, true)))
        }
    }
}

#[utoipa::path(
    post, path = "/api/projects/{id}/uploads", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = BeginUpload,
    responses((status = 201, body = UploadStarted), (status = 400), (status = 404), (status = 422),
              (status = 503, description = "storage_unavailable"))
)]
async fn begin(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<BeginUpload>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    // The capability depends on the purpose, so the body is read first; without any of the
    // three capabilities the answer is the uniform 404 whatever the body.
    if ![Cap::VersionUpload, Cap::FinalUpload, Cap::BriefUpload]
        .into_iter()
        .any(|cap| can(&p, cap, Some(project)))
    {
        return Err(ApiError::NotFound);
    }
    let Json(body) = body.map_err(ApiError::bad_json)?;
    require_in(&p, purpose_cap(body.purpose), project)?;
    let slot = match (body.slot_id, body.slot_name.as_deref()) {
        (Some(_), Some(_)) => return Err(ApiError::InvalidRequest),
        (Some(id), None) => Some(SlotRef::Id(SlotId(id))),
        (None, Some(name)) => {
            if has_control(name) {
                return Err(ApiError::Unprocessable("bad_slot_name"));
            }
            Some(SlotRef::Name(name.to_string()))
        }
        (None, None) => None,
    };
    if body.version_id.is_none() && slot.is_some() {
        return Err(ApiError::InvalidRequest);
    }
    if body.version_id.is_some() && body.purpose == FilePurpose::Brief {
        // Briefs belong to the project, never to a version.
        return Err(ApiError::Unprocessable("file_purpose_mismatch"));
    }
    if body
        .note
        .as_deref()
        .is_some_and(crate::scope::bad_multiline)
    {
        return Err(ApiError::Unprocessable("invalid_note"));
    }
    // Refuse what classification refuses before anything exists in storage.
    let (format, _) =
        classify(body.purpose, &body.filename, body.size).map_err(ApiError::Unprocessable)?;

    let now = state.clock.now();
    let (upload, file) = (UploadId::new(), FileId::new());
    let key = object_key_original(p.studio_id, project, file);
    let s3_upload = state
        .storage
        .create_multipart(&key, db::uploads::content_type(format))
        .await?;

    let written = with_user(&state.db, p.user_id, async |c| {
        if body.purpose == FilePurpose::Brief && p.side == Side::Studio {
            crate::routes::versions::not_freelancer_brief(c, project).await?;
        }
        let slot = match body.version_id {
            Some(v) => {
                resolve_target(c, &p, project, VersionId(v), body.purpose, slot, now).await?
            }
            None => None,
        };
        let row = outcome_of(
            db::uploads::begin(
                c,
                project,
                p.user_id,
                &NewUpload {
                    purpose: body.purpose,
                    filename: &body.filename,
                    size: body.size,
                    note: body.note.as_deref(),
                    target: body
                        .version_id
                        .zip(slot.as_ref())
                        .map(|(v, (slot, _))| (VersionId(v), *slot)),
                },
                &s3_upload,
                (upload, file),
                now,
            )
            .await?,
        )?;
        // MEDIA-7: remember a slot this begin created, so cancelling the upload takes it away.
        if let Some((slot, true)) = slot {
            db::uploads::set_created_slot(c, row.id, slot).await?;
        }
        Ok::<_, ApiError>((row, slot.map(|(id, _)| id)))
    })
    .await;
    let (row, slot) = match written {
        Ok(found) => found,
        Err(err) => {
            abort_in_storage(state.storage.as_ref(), &key, &s3_upload).await;
            return Err(err);
        }
    };
    Ok((
        StatusCode::CREATED,
        Json(UploadStarted {
            upload_id: row.id.as_uuid(),
            file_id: row.file_id.as_uuid(),
            part_bytes: row.plan.part_bytes,
            parts: row.plan.parts,
            expires_at: instant(row.expires_at),
            slot_id: slot.map(|s| s.as_uuid()),
        }),
    )
        .into_response())
}

/// Best effort: a failure leaves the upload to `expire_uploads` and the bucket lifecycle.
async fn abort_in_storage(store: &dyn ObjectStore, key: &str, s3_upload: &str) {
    if let Err(e) = store.abort_multipart(key, s3_upload).await {
        tracing::warn!(error = %e, "could not abort a multipart upload; expiry will");
    }
}

// ---------------------------------------------------------------------------------------------
// The caller's own session
// ---------------------------------------------------------------------------------------------

/// The caller's session, with the capability for its purpose still held; else the uniform 404.
async fn own(state: &AppState, p: &Principal, raw: &str) -> Result<UploadRow, ApiError> {
    let id: UploadId = parse_id(raw)?;
    let row = with_user(&state.db, p.user_id, async |c| {
        db::uploads::get_own(c, id).await
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    require_in(p, purpose_cap(row.purpose), row.project_id)?;
    Ok(row)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct PartsRequest {
    /// Part numbers (1-based), 1 to 50 distinct ones.
    pub parts: Vec<u32>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SignedPart {
    pub number: u32,
    /// PUT the part's bytes here. A bearer credential: never log it. When it has expired the
    /// store answers 400 or 403 (Garage and B2 differ); ask for the batch again either way.
    pub url: String,
    pub expires_at: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SignedParts {
    pub parts: Vec<SignedPart>,
}

#[utoipa::path(
    post, path = "/api/uploads/{uid}/parts", tag = "media",
    security(("session" = [])),
    params(("uid" = uuid::Uuid, Path, description = "Upload id")),
    request_body = PartsRequest,
    responses((status = 200, body = SignedParts), (status = 400), (status = 404), (status = 422),
              (status = 503, description = "storage_unavailable"))
)]
async fn sign_parts(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<PartsRequest>, JsonRejection>,
) -> Result<Json<SignedParts>, ApiError> {
    let row = own(&state, &p, &raw).await?;
    let now = state.clock.now();
    if row.status != "active" {
        return Err(ApiError::Unprocessable("upload_not_active"));
    }
    if row.expires_at <= now {
        return Err(ApiError::Unprocessable("upload_expired"));
    }
    let Json(body) = body.map_err(ApiError::bad_json)?;
    check_part_request(row.plan, &body.parts).map_err(ApiError::Unprocessable)?;
    // No new bytes for an archived project (S-7).
    let archived: Option<bool> = with_user(&state.db, p.user_id, async |c| {
        sqlx::query_scalar("select archived_at is not null from app.projects where id = $1")
            .bind(row.project_id.as_uuid())
            .fetch_optional(&mut *c)
            .await
    })
    .await?;
    match archived {
        None => return Err(ApiError::NotFound),
        Some(true) => return Err(ApiError::Unprocessable("project_archived")),
        Some(false) => {}
    }
    let mut parts = Vec::with_capacity(body.parts.len());
    for number in body.parts {
        // SEC-6: the part's exact length is part of the signature.
        let length = if number < row.plan.parts {
            row.plan.part_bytes
        } else {
            row.size - u64::from(row.plan.parts - 1) * row.plan.part_bytes
        };
        let signed = state
            .storage
            .presign_part(
                &row.object_key,
                &row.s3_upload_id,
                number,
                length,
                PART_URL_TTL,
                now,
            )
            .await?;
        parts.push(SignedPart {
            number,
            url: signed.url,
            expires_at: instant(signed.expires_at),
        });
    }
    Ok(Json(SignedParts { parts }))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UploadStatus {
    pub upload_id: Uuid,
    pub file_id: Uuid,
    pub project_id: Uuid,
    pub purpose: FilePurpose,
    /// `active | completing | completed | aborted | expired`.
    pub status: String,
    /// Parts storage holds already (from `ListParts`): resume sends only the others.
    pub parts_done: Vec<u32>,
    pub parts: u32,
    pub part_bytes: u64,
    pub size: u64,
    pub original_name: String,
    pub expires_at: String,
}

#[utoipa::path(
    get, path = "/api/uploads/{uid}", tag = "media",
    security(("session" = [])),
    params(("uid" = uuid::Uuid, Path, description = "Upload id")),
    responses((status = 200, body = UploadStatus), (status = 404),
              (status = 503, description = "storage_unavailable"))
)]
async fn status(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<UploadStatus>, ApiError> {
    let row = own(&state, &p, &raw).await?;
    let parts_done = match row.status.as_str() {
        "active" | "completing" => {
            match state
                .storage
                .list_parts(&row.object_key, &row.s3_upload_id)
                .await
            {
                Ok(parts) => parts.iter().map(|part| part.number).collect(),
                Err(StorageError::NoSuchUpload) => Vec::new(),
                Err(e) => return Err(e.into()),
            }
        }
        "completed" => (1..=row.plan.parts).collect(),
        _ => Vec::new(),
    };
    Ok(Json(UploadStatus {
        upload_id: row.id.as_uuid(),
        file_id: row.file_id.as_uuid(),
        project_id: row.project_id.as_uuid(),
        purpose: row.purpose,
        status: row.status,
        parts_done,
        parts: row.plan.parts,
        part_bytes: row.plan.part_bytes,
        size: row.size,
        original_name: row.original_name,
        expires_at: instant(row.expires_at),
    }))
}

// ---------------------------------------------------------------------------------------------
// Complete
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
pub struct CompleteUpload {
    /// The browser's SHA-256 of the whole file, 64 hex digits. Without it the file is verified
    /// on the server only (flag `client_hash_missing`).
    pub sha256: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UploadCompleted {
    pub file_id: Uuid,
    /// Always `uploaded`: the upload is done; processing status is on the file.
    pub status: &'static str,
    /// Set when the upload named a version and the file could not go into it (the version
    /// changed meanwhile): the refusal's code. The file stays an uploaded file that can be added
    /// by hand. Absent when it went in, or when no version was named.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_attached: Option<&'static str>,
}

fn parse_sha256(hex: &str) -> Option<[u8; 32]> {
    let bytes = hex.as_bytes();
    if bytes.len() != 64 {
        return None;
    }
    let digit = |b: u8| char::from(b).to_digit(16);
    let mut out = [0u8; 32];
    for (i, pair) in bytes.chunks(2).enumerate() {
        let value = digit(pair[0])? * 16 + digit(pair[1])?;
        out[i] = u8::try_from(value).ok()?;
    }
    Some(out)
}

/// The storage half of a complete, outside any transaction. `Ok(Err(code))` is a refusal
/// (the session is then aborted); `Err` is a storage failure (the session stays `completing`
/// and the complete can be retried; `expire_uploads` resolves it otherwise).
async fn complete_in_storage(
    store: &dyn ObjectStore,
    row: &UploadRow,
) -> Result<Result<(), &'static str>, ApiError> {
    let parts = match store.list_parts(&row.object_key, &row.s3_upload_id).await {
        Ok(parts) => parts,
        Err(StorageError::NoSuchUpload) => return already_complete(store, row).await,
        Err(e) => return Err(e.into()),
    };
    let listed: Vec<(u32, u64)> = parts.iter().map(|part| (part.number, part.size)).collect();
    if let Err(code) = check_parts(row.plan, row.size, &listed) {
        return Ok(Err(code));
    }
    match store
        .complete_multipart(&row.object_key, &row.s3_upload_id, &parts)
        .await
    {
        Ok(()) => Ok(Ok(())),
        // Another request completed it in the meantime.
        Err(StorageError::NoSuchUpload) => already_complete(store, row).await,
        // The parts changed between listing and completing (a part sent again).
        // Either the parts changed between listing and completing (a part sent again), or a
        // concurrent complete already finished it: the object decides (B-3).
        Err(StorageError::Rejected(cause)) => match store.head(&row.object_key).await? {
            Some(meta) if meta.size == row.size => Ok(Ok(())),
            _ => {
                tracing::warn!(error = %cause, "storage refused to complete an upload");
                Ok(Err("size_mismatch"))
            }
        },
        Err(e) => Err(e.into()),
    }
}

/// The multipart upload is gone: it counts as done when the object exists with the right size.
async fn already_complete(
    store: &dyn ObjectStore,
    row: &UploadRow,
) -> Result<Result<(), &'static str>, ApiError> {
    match store.head(&row.object_key).await? {
        Some(meta) if meta.size == row.size => Ok(Ok(())),
        _ => Ok(Err("parts_missing")),
    }
}

#[utoipa::path(
    post, path = "/api/uploads/{uid}/complete", tag = "media",
    security(("session" = [])),
    params(("uid" = uuid::Uuid, Path, description = "Upload id")),
    request_body = CompleteUpload,
    responses((status = 200, body = UploadCompleted), (status = 400), (status = 404),
              (status = 422, description = "parts_missing | size_mismatch (the upload is aborted) | upload_not_active | upload_expired | project_archived"),
              (status = 503, description = "storage_unavailable"))
)]
async fn complete(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Bytes,
) -> Result<Json<UploadCompleted>, ApiError> {
    let row = own(&state, &p, &raw).await?;
    let body: CompleteUpload = optional_json(&body)?;
    let sha256 = match body.sha256.as_deref() {
        Some(hex) => Some(parse_sha256(hex).ok_or(ApiError::InvalidRequest)?),
        None => None,
    };
    let id = row.id;
    let now = state.clock.now();
    // Transaction A.
    let marked = with_user(&state.db, p.user_id, async |c| {
        outcome_of(db::uploads::mark_completing(c, id, now).await?)
    })
    .await?;
    let done = |f: db::uploads::Finished| {
        Json(UploadCompleted {
            file_id: f.file_id.as_uuid(),
            status: "uploaded",
            not_attached: f.not_attached,
        })
    };
    // Already completed: transaction B answers the same result again (whether the file is in its
    // version), and writes nothing.
    let already = marked.status == "completed";
    if already {
        let file = with_user(&state.db, p.user_id, async |c| {
            outcome_of(db::uploads::finish(c, id, sha256, now).await?)
        })
        .await?;
        return Ok(done(file));
    }
    // Storage, outside any transaction.
    match complete_in_storage(state.storage.as_ref(), &marked).await? {
        Ok(()) => {
            // Transaction B.
            let file = with_user(&state.db, p.user_id, async |c| {
                outcome_of(db::uploads::finish(c, id, sha256, now).await?)
            })
            .await?;
            Ok(done(file))
        }
        Err(code) => {
            with_user(&state.db, p.user_id, async |c| {
                db::uploads::fail_completing(c, id, code, now).await
            })
            .await?;
            abort_in_storage(
                state.storage.as_ref(),
                &marked.object_key,
                &marked.s3_upload_id,
            )
            .await;
            Err(ApiError::Unprocessable(code))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Abort and the resume list
// ---------------------------------------------------------------------------------------------

#[utoipa::path(
    delete, path = "/api/uploads/{uid}", tag = "media",
    security(("session" = [])),
    params(("uid" = uuid::Uuid, Path, description = "Upload id")),
    responses((status = 204), (status = 404), (status = 409, description = "upload_completing"),
              (status = 422, description = "upload_not_active"))
)]
async fn abort(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let row = own(&state, &p, &raw).await?;
    let now = state.clock.now();
    let aborted = with_user(&state.db, p.user_id, async |c| {
        match db::uploads::abort(c, row.id, p.user_id, now).await? {
            Outcome::Done(r) => Ok(r),
            Outcome::Refused("upload_completing") => Err(ApiError::Conflict("upload_completing")),
            Outcome::Refused(code) => Err(ApiError::Unprocessable(code)),
            Outcome::NotFound => Err(ApiError::NotFound),
        }
    })
    .await?;
    abort_in_storage(
        state.storage.as_ref(),
        &aborted.object_key,
        &aborted.s3_upload_id,
    )
    .await;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize)]
pub struct MineQuery {
    pub project: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UploadSummary {
    pub upload_id: Uuid,
    pub file_id: Uuid,
    pub project_id: Uuid,
    pub purpose: FilePurpose,
    /// `active | completing`.
    pub status: String,
    pub parts: u32,
    pub part_bytes: u64,
    pub size: u64,
    pub original_name: String,
    pub expires_at: String,
}

#[utoipa::path(
    get, path = "/api/me/uploads", tag = "media",
    security(("session" = [])),
    params(("project" = Option<uuid::Uuid>, Query, description = "Only this project's sessions")),
    responses((status = 200, body = Vec<UploadSummary>), (status = 400))
)]
async fn mine(
    State(state): State<AppState>,
    Authed(p): Authed,
    query: Result<Query<MineQuery>, QueryRejection>,
) -> Result<Json<Vec<UploadSummary>>, ApiError> {
    let Ok(Query(query)) = query else {
        return Err(ApiError::InvalidRequest);
    };
    let project: Option<ProjectId> = match query.project.as_deref() {
        Some(raw) => Some(parse_id(raw).map_err(|_| ApiError::InvalidRequest)?),
        None => None,
    };
    let now = state.clock.now();
    let rows = with_user(&state.db, p.user_id, async |c| {
        db::uploads::list_own_active(c, project).await
    })
    .await?;
    Ok(Json(
        rows.into_iter()
            .filter(|r| r.expires_at > now && can(&p, purpose_cap(r.purpose), Some(r.project_id)))
            .map(|r| UploadSummary {
                upload_id: r.id.as_uuid(),
                file_id: r.file_id.as_uuid(),
                project_id: r.project_id.as_uuid(),
                purpose: r.purpose,
                status: r.status,
                parts: r.plan.parts,
                part_bytes: r.plan.part_bytes,
                size: r.size,
                original_name: r.original_name,
                expires_at: instant(r.expires_at),
            })
            .collect(),
    ))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(begin, sign_parts, status, complete, abort, mine),
    components(schemas(
        BeginUpload,
        UploadStarted,
        PartsRequest,
        SignedPart,
        SignedParts,
        UploadStatus,
        CompleteUpload,
        UploadCompleted,
        UploadSummary
    ))
)]
pub struct Doc;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_hex_parses_exactly_64_digits() {
        assert_eq!(parse_sha256(&"aB".repeat(32)), Some([0xab; 32]));
        assert_eq!(parse_sha256(&"a".repeat(63)), None);
        assert_eq!(parse_sha256(&"g".repeat(64)), None);
        assert_eq!(parse_sha256(&format!("{}\u{e9}", "a".repeat(62))), None);
    }
}
