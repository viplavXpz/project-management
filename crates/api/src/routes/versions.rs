//! Versions and their items (D7), and re-processing a file.
//!
//! - `GET /api/projects/{id}/versions[?milestone=]`: studio users with `version.view_internal`
//!   get every live version in the studio shape; with `version.view_shared` only, the shared and
//!   released ones (studio shape); clients (`version.view_shared`) the client shape
//!   ([`VersionClient`]: client numbers, slot names, no studio number, creator, file name,
//!   status, failure, flags or note).
//! - `POST /api/projects/{id}/versions {milestone_id, kind, label?}` (review: `version.upload`,
//!   final: `final.upload`): `201` with the new version.
//! - `GET|PATCH|DELETE /api/projects/{id}/versions/{vid}`: view as for the list; edit with the
//!   kind's upload capability; delete with it as the creator, or with `version.share`
//!   (`422 version_shared` once ever shared or released).
//! - `PUT .../versions/{vid}/items {items:[{slot_id, file_id | carry_from_version_id}]}` (the
//!   kind's upload capability): replaces the items until the first share
//!   (`422 version_frozen | file_not_found | file_purpose_mismatch | file_not_uploaded |
//!   slot_not_found | duplicate_slot | carry_source_missing`).
//! - `PUT .../versions/{vid}/items/{sid} {file_id | carry_from_version_id}` and `DELETE` of the
//!   same path: put or take out one slot's item, keeping the others (the uploader's attach step;
//!   the read-modify-write happens under the version lock, so concurrent uploads into different
//!   slots never overwrite each other). Same capability and refusals as the full list.
//! - `POST /api/projects/{id}/files/{fid}/reprocess {exr_view?}` (`version.upload`): `202
//!   {job_id}`.
//!
//! The creator's name appears only with `people.view_artist_names`, otherwise `"Studio"`.
//! Anything the caller may not see (another project's version, an internal version for a
//! client or a shared-only viewer, a deleted one) is the uniform `404`.

use std::collections::HashMap;

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State, rejection::JsonRejection, rejection::QueryRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use chrono::{DateTime, Utc};
use db::files::{FileClientSummary, FileSummary};
use db::tx::with_user;
use db::versions::{FileRef, ItemInput, VersionClientRow, VersionRow};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{FileId, MilestoneId, ProjectId, SlotId, VersionId};
use domain::media::{FilePurpose, Fps, MediaKind, VersionKind, WatermarkMode};
use domain::principal::{Principal, Side};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::milestones::present,
    routes::uploads::{optional_json, outcome_of},
    scope::{has_control, instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/versions", get(list).post(create))
        .route(
            "/api/projects/{id}/versions/{vid}",
            get(get_one).patch(update).delete(remove),
        )
        .route("/api/projects/{id}/versions/{vid}/items", put(set_items))
        .route(
            "/api/projects/{id}/versions/{vid}/items/{sid}",
            put(put_item).delete(remove_item),
        )
        .route("/api/projects/{id}/files/{fid}/reprocess", post(reprocess))
}

/// Most items one version may hold in one request.
const MAX_ITEMS: usize = 500;

/// The capability that writes a version of this kind (and uploads its files).
pub fn write_cap(kind: VersionKind) -> Cap {
    match kind {
        VersionKind::Review => Cap::VersionUpload,
        VersionKind::Final => Cap::FinalUpload,
    }
}

// ---------------------------------------------------------------------------------------------
// Response shapes
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, Serialize, utoipa::ToSchema)]
pub struct FpsView {
    pub num: u32,
    pub den: u32,
}

fn fps_view(fps: Option<Fps>) -> Option<FpsView> {
    fps.map(|f| FpsView {
        num: f.num(),
        den: f.den(),
    })
}

/// A file as studio users see it on an item.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FileStudio {
    pub id: Uuid,
    pub purpose: FilePurpose,
    pub media_kind: MediaKind,
    /// `uploading | uploaded | processing | ready | failed | corrupt | rejected`.
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failure_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<FpsView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_alpha: Option<bool>,
    pub original_name: String,
    pub size_bytes: i64,
    pub flags: Vec<String>,
}

impl From<FileSummary> for FileStudio {
    fn from(f: FileSummary) -> Self {
        FileStudio {
            id: f.id.as_uuid(),
            purpose: f.purpose,
            media_kind: f.media_kind,
            status: f.status,
            failure_code: f.failure_code,
            width: f.width,
            height: f.height,
            fps: fps_view(f.fps),
            frame_count: f.frame_count,
            duration_ms: f.duration_ms,
            has_alpha: f.has_alpha,
            original_name: f.original_name,
            size_bytes: f.size_bytes,
            flags: f.flags,
        }
    }
}

/// A file as clients see it: what a player needs and nothing else (D20).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FileClient {
    pub id: Uuid,
    pub media_kind: MediaKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps: Option<FpsView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_count: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_alpha: Option<bool>,
}

impl From<FileClientSummary> for FileClient {
    fn from(f: FileClientSummary) -> Self {
        FileClient {
            id: f.id.as_uuid(),
            media_kind: f.media_kind,
            width: f.width,
            height: f.height,
            fps: fps_view(f.fps),
            frame_count: f.frame_count,
            duration_ms: f.duration_ms,
            has_alpha: f.has_alpha,
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ItemStudio {
    pub id: Uuid,
    pub slot_id: Uuid,
    pub slot_name: String,
    pub position: i32,
    pub file: FileStudio,
    /// The earlier version this item's file was carried over from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carried_from_version_id: Option<Uuid>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ItemClient {
    pub id: Uuid,
    pub slot_id: Uuid,
    /// The slot's name: clients never see original file names.
    pub slot_name: String,
    pub position: i32,
    pub file: FileClient,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct VersionStudio {
    pub id: Uuid,
    pub milestone_id: Uuid,
    pub kind: VersionKind,
    /// Per milestone, counting every version.
    pub number: i32,
    /// Assigned at the first share or the release.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_number: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// `internal | shared`.
    pub visibility: String,
    pub ever_shared: bool,
    pub watermark_mode: WatermarkMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released_at: Option<String>,
    /// The creator's name with `people.view_artist_names`, otherwise `"Studio"`.
    pub created_by: String,
    pub created_at: String,
    pub items: Vec<ItemStudio>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct VersionClient {
    pub id: Uuid,
    pub milestone_id: Uuid,
    pub kind: VersionKind,
    pub client_number: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shared_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub released_at: Option<String>,
    pub items: Vec<ItemClient>,
}

/// Documentation-only union: the studio shape for studio users, the client shape for clients.
#[derive(Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum VersionListDoc {
    Studio(Vec<VersionStudio>),
    Client(Vec<VersionClient>),
}

/// Documentation-only union of one version.
#[derive(Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum VersionDoc {
    Studio(VersionStudio),
    Client(VersionClient),
}

fn opt_instant(t: Option<DateTime<Utc>>) -> Option<String> {
    t.map(instant)
}

fn studio_view(v: VersionRow, names: &HashMap<Uuid, String>) -> VersionStudio {
    VersionStudio {
        id: v.id.as_uuid(),
        milestone_id: v.milestone_id.as_uuid(),
        kind: v.kind,
        number: v.number,
        client_number: v.client_number,
        label: v.label,
        note: v.note,
        visibility: v.visibility,
        ever_shared: v.ever_shared,
        watermark_mode: v.watermark_mode,
        shared_at: opt_instant(v.shared_at),
        released_at: opt_instant(v.released_at),
        created_by: names
            .get(&v.created_by.as_uuid())
            .cloned()
            .unwrap_or_else(|| "Studio".to_string()),
        created_at: instant(v.created_at),
        items: v
            .items
            .into_iter()
            .map(|i| ItemStudio {
                id: i.id.as_uuid(),
                slot_id: i.slot_id.as_uuid(),
                slot_name: i.slot_name,
                position: i.position,
                file: i.file.into(),
                carried_from_version_id: i.carried_from.map(|v| v.as_uuid()),
            })
            .collect(),
    }
}

fn client_view(v: VersionClientRow) -> VersionClient {
    VersionClient {
        id: v.id.as_uuid(),
        milestone_id: v.milestone_id.as_uuid(),
        kind: v.kind,
        client_number: v.client_number,
        label: v.label,
        shared_at: opt_instant(v.shared_at),
        released_at: opt_instant(v.released_at),
        items: v
            .items
            .into_iter()
            .map(|i| ItemClient {
                id: i.id.as_uuid(),
                slot_id: i.slot_id.as_uuid(),
                slot_name: i.slot_name,
                position: i.position,
                file: i.file.into(),
            })
            .collect(),
    }
}

/// Creator names for `rows` when the caller may see them; empty otherwise (every creator is
/// then `"Studio"`).
async fn creator_names(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    rows: &[VersionRow],
) -> Result<HashMap<Uuid, String>, sqlx::Error> {
    if !can(p, Cap::PeopleViewArtistNames, Some(project)) {
        return Ok(HashMap::new());
    }
    let mut ids: Vec<Uuid> = rows.iter().map(|v| v.created_by.as_uuid()).collect();
    ids.sort_unstable();
    ids.dedup();
    db::tasks::display_names(c, &ids).await
}

/// Whether a studio caller may see this version: everything with `version.view_internal`,
/// client-visible ones with `version.view_shared` only (`get_studio` does not filter).
fn studio_may_view(p: &Principal, project: ProjectId, v: &VersionRow) -> bool {
    can(p, Cap::VersionViewInternal, Some(project))
        || (can(p, Cap::VersionViewShared, Some(project))
            && (v.visibility == "shared" || v.released_at.is_some()))
}

/// One version in the studio shape, for the caller (writes answer it after the change).
async fn studio_version(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    id: VersionId,
) -> Result<VersionStudio, ApiError> {
    let v = db::versions::get_studio(c, project, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let names = creator_names(c, p, project, std::slice::from_ref(&v)).await?;
    Ok(studio_view(v, &names))
}

/// The version a write targets, with the write capability for its kind; otherwise `404`.
async fn writable(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    id: VersionId,
) -> Result<VersionRow, ApiError> {
    let v = db::versions::get_studio(c, project, id)
        .await?
        .ok_or(ApiError::NotFound)?;
    require_in(p, write_cap(v.kind), project)?;
    Ok(v)
}

/// The cheap gate before any query: some capability that writes versions.
fn any_write(p: &Principal, project: ProjectId) -> Result<(), ApiError> {
    if can(p, Cap::VersionUpload, Some(project)) || can(p, Cap::FinalUpload, Some(project)) {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

// ---------------------------------------------------------------------------------------------
// Reads
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct ListQuery {
    pub milestone: Option<String>,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/versions", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("milestone" = Option<uuid::Uuid>, Query, description = "Only this milestone's versions")),
    responses((status = 200, body = VersionListDoc), (status = 400), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    let internal = can(&p, Cap::VersionViewInternal, Some(project)) && p.side == Side::Studio;
    if !internal && !can(&p, Cap::VersionViewShared, Some(project)) {
        return Err(ApiError::NotFound);
    }
    let Ok(Query(query)) = query else {
        return Err(ApiError::InvalidRequest);
    };
    let milestone: Option<MilestoneId> = match query.milestone.as_deref() {
        Some(raw) => Some(parse_id(raw).map_err(|_| ApiError::InvalidRequest)?),
        None => None,
    };
    match p.side {
        Side::Client => {
            let rows = with_user(&state.db, p.user_id, async |c| {
                db::versions::list_client(c, project).await
            })
            .await?;
            let out: Vec<VersionClient> = rows
                .into_iter()
                .filter(|v| milestone.is_none_or(|m| v.milestone_id == m))
                .map(client_view)
                .collect();
            Ok(Json(out).into_response())
        }
        Side::Studio => {
            let (rows, names) = with_user(&state.db, p.user_id, async |c| {
                let rows = db::versions::list_studio(c, project, milestone, internal).await?;
                let names = creator_names(c, &p, project, &rows).await?;
                Ok::<_, sqlx::Error>((rows, names))
            })
            .await?;
            let out: Vec<VersionStudio> =
                rows.into_iter().map(|v| studio_view(v, &names)).collect();
            Ok(Json(out).into_response())
        }
    }
}

#[utoipa::path(
    get, path = "/api/projects/{id}/versions/{vid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("vid" = uuid::Uuid, Path, description = "Version id")),
    responses((status = 200, body = VersionDoc), (status = 404))
)]
async fn get_one(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    if !can(&p, Cap::VersionViewInternal, Some(project))
        && !can(&p, Cap::VersionViewShared, Some(project))
    {
        return Err(ApiError::NotFound);
    }
    let id: VersionId = parse_id(&raw_version)?;
    match p.side {
        Side::Client => {
            let v = with_user(&state.db, p.user_id, async |c| {
                db::versions::get_client(c, project, id).await
            })
            .await?
            .ok_or(ApiError::NotFound)?;
            Ok(Json(client_view(v)).into_response())
        }
        Side::Studio => {
            let v = with_user(&state.db, p.user_id, async |c| {
                let v = db::versions::get_studio(c, project, id)
                    .await?
                    .filter(|v| studio_may_view(&p, project, v))
                    .ok_or(ApiError::NotFound)?;
                let names = creator_names(c, &p, project, std::slice::from_ref(&v)).await?;
                Ok::<_, ApiError>(studio_view(v, &names))
            })
            .await?;
            Ok(Json(v).into_response())
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Writes
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CreateVersion {
    pub milestone_id: Uuid,
    pub kind: VersionKind,
    /// Up to 80 characters, one line.
    pub label: Option<String>,
}

fn check_label(label: Option<&str>) -> Result<(), ApiError> {
    if label.is_some_and(has_control) {
        Err(ApiError::Unprocessable("invalid_label"))
    } else {
        Ok(())
    }
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = CreateVersion,
    responses((status = 201, body = VersionStudio), (status = 400), (status = 404), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<CreateVersion>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    any_write(&p, project)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    require_in(&p, write_cap(body.kind), project)?;
    check_label(body.label.as_deref())?;
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        let id = outcome_of(
            db::versions::create(
                c,
                project,
                MilestoneId(body.milestone_id),
                body.kind,
                body.label.as_deref(),
                p.user_id,
                now,
            )
            .await?,
        )?;
        studio_version(c, &p, project, id).await
    })
    .await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct UpdateVersion {
    /// Absent: unchanged; `null` or blank: cleared.
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<String>)]
    pub label: Option<Option<String>>,
    /// Absent: unchanged; `null` or blank: cleared. Up to 500 characters.
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<String>)]
    pub note: Option<Option<String>>,
}

#[utoipa::path(
    patch, path = "/api/projects/{id}/versions/{vid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body = UpdateVersion,
    responses((status = 200, body = VersionStudio), (status = 400), (status = 404), (status = 422))
)]
async fn update(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<UpdateVersion>, JsonRejection>,
) -> Result<Json<VersionStudio>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    any_write(&p, project)?;
    let id: VersionId = parse_id(&raw_version)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    check_label(body.label.as_ref().and_then(|l| l.as_deref()))?;
    if body.note.as_ref().and_then(|n| n.as_deref()).is_some_and(has_control) {
        return Err(ApiError::Unprocessable("invalid_note"));
    }
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        writable(c, &p, project, id).await?;
        outcome_of(
            db::versions::update(
                c,
                project,
                id,
                body.label.as_ref().map(|l| l.as_deref()),
                body.note.as_ref().map(|n| n.as_deref()),
                p.user_id,
                now,
            )
            .await?,
        )?;
        studio_version(c, &p, project, id).await
    })
    .await?;
    Ok(Json(view))
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/versions/{vid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("vid" = uuid::Uuid, Path, description = "Version id")),
    responses((status = 204), (status = 404), (status = 422, description = "version_shared | project_archived"))
)]
async fn remove(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    let sharer = can(&p, Cap::VersionShare, Some(project));
    if !sharer {
        any_write(&p, project)?;
    }
    let id: VersionId = parse_id(&raw_version)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let v = db::versions::get_studio(c, project, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let creator = v.created_by == p.user_id && can(&p, write_cap(v.kind), Some(project));
        if !sharer && !creator {
            return Err(ApiError::NotFound);
        }
        outcome_of(db::versions::delete(c, project, id, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ItemBody {
    pub slot_id: Uuid,
    /// A file uploaded for this project (exactly one of `file_id` and `carry_from_version_id`).
    pub file_id: Option<Uuid>,
    /// The same slot's file in an earlier version of the milestone, without re-uploading.
    pub carry_from_version_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SetItems {
    /// The version's items, in order.
    pub items: Vec<ItemBody>,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/versions/{vid}/items", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body = SetItems,
    responses((status = 200, body = VersionStudio), (status = 400), (status = 404), (status = 422))
)]
async fn set_items(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<SetItems>, JsonRejection>,
) -> Result<Json<VersionStudio>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    any_write(&p, project)?;
    let id: VersionId = parse_id(&raw_version)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    if body.items.len() > MAX_ITEMS {
        return Err(ApiError::InvalidRequest);
    }
    let items = body
        .items
        .iter()
        .map(|i| {
            let file = match (i.file_id, i.carry_from_version_id) {
                (Some(f), None) => FileRef::Uploaded(FileId(f)),
                (None, Some(v)) => FileRef::CarryFrom(VersionId(v)),
                _ => return Err(ApiError::InvalidRequest),
            };
            Ok(ItemInput {
                slot: SlotId(i.slot_id),
                file,
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        writable(c, &p, project, id).await?;
        outcome_of(db::versions::set_items(c, project, id, &items, p.user_id, now).await?)?;
        studio_version(c, &p, project, id).await
    })
    .await?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct OneItem {
    /// A file uploaded for this project (exactly one of `file_id` and `carry_from_version_id`).
    pub file_id: Option<Uuid>,
    /// The same slot's file in an earlier version of the milestone, without re-uploading.
    pub carry_from_version_id: Option<Uuid>,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/versions/{vid}/items/{sid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id"),
           ("sid" = uuid::Uuid, Path, description = "Slot id")),
    request_body = OneItem,
    responses((status = 200, body = VersionStudio), (status = 400), (status = 404), (status = 422))
)]
async fn put_item(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version, raw_slot)): Path<(String, String, String)>,
    body: Result<Json<OneItem>, JsonRejection>,
) -> Result<Json<VersionStudio>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    any_write(&p, project)?;
    let id: VersionId = parse_id(&raw_version)?;
    let slot: SlotId = parse_id(&raw_slot)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let file = match (body.file_id, body.carry_from_version_id) {
        (Some(f), None) => FileRef::Uploaded(FileId(f)),
        (None, Some(v)) => FileRef::CarryFrom(VersionId(v)),
        _ => return Err(ApiError::InvalidRequest),
    };
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        writable(c, &p, project, id).await?;
        outcome_of(
            db::versions::put_item(c, project, id, ItemInput { slot, file }, p.user_id, now)
                .await?,
        )?;
        studio_version(c, &p, project, id).await
    })
    .await?;
    Ok(Json(view))
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/versions/{vid}/items/{sid}", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id"),
           ("sid" = uuid::Uuid, Path, description = "Slot id")),
    responses((status = 200, body = VersionStudio), (status = 400), (status = 404), (status = 422))
)]
async fn remove_item(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version, raw_slot)): Path<(String, String, String)>,
) -> Result<Json<VersionStudio>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    any_write(&p, project)?;
    let id: VersionId = parse_id(&raw_version)?;
    let slot: SlotId = parse_id(&raw_slot)?;
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        writable(c, &p, project, id).await?;
        outcome_of(db::versions::remove_item(c, project, id, slot, p.user_id, now).await?)?;
        studio_version(c, &p, project, id).await
    })
    .await?;
    Ok(Json(view))
}

#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
pub struct Reprocess {
    /// EXR files only: `standard` (sRGB) or `aces_sdr`.
    pub exr_view: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReprocessQueued {
    pub job_id: Uuid,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/files/{fid}/reprocess", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("fid" = uuid::Uuid, Path, description = "File id")),
    request_body(content = Reprocess, description = "Optional"),
    responses((status = 202, body = ReprocessQueued), (status = 400), (status = 404), (status = 422))
)]
async fn reprocess(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_file)): Path<(String, String)>,
    body: Bytes,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::VersionUpload, project)?;
    let file: FileId = parse_id(&raw_file)?;
    let body: Reprocess = optional_json(&body)?;
    let now = state.clock.now();
    let job = with_user(&state.db, p.user_id, async |c| {
        outcome_of(
            db::files::request_reprocess(c, project, file, body.exr_view.as_deref(), p.user_id, now)
                .await?,
        )
    })
    .await?;
    Ok((
        StatusCode::ACCEPTED,
        Json(ReprocessQueued {
            job_id: job.as_uuid(),
        }),
    )
        .into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, get_one, create, update, remove, set_items, put_item, remove_item, reprocess),
    components(schemas(
        FpsView,
        FileStudio,
        FileClient,
        ItemStudio,
        ItemClient,
        VersionStudio,
        VersionClient,
        VersionListDoc,
        VersionDoc,
        CreateVersion,
        UpdateVersion,
        ItemBody,
        SetItems,
        OneItem,
        Reprocess,
        ReprocessQueued
    ))
)]
pub struct Doc;
