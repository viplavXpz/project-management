//! Media access (Plan 3, Task 13): the signed playback manifest of one file, and the project's
//! media settings.
//!
//! - `GET /api/projects/{id}/files/{fid}/media`: the [`MediaManifestStudio`] or
//!   [`MediaManifestClient`] of a file the caller may view: a review file through a version
//!   they may see (`version.view_internal`, or `version.view_shared` for shared ones), a final
//!   (studio: `version.view_internal`, `final.upload` or `files.view_internal`; anyone with
//!   `version.view_shared` or `final.download` once released), or a brief (`project.view`).
//!   Everything else is the uniform 404. URLs are signed only after those checks, `inline`, for
//!   1 h; `Cache-Control: no-store`.
//! - `GET /api/projects/{id}/media-settings` (studio: `version.view_internal`,
//!   `watermark.manage` or `project.edit`): `{watermark_enabled, proxy_4k}`, for the versions
//!   page's switches. `proxy_4k` has no effect any more (one 1080p copy is made).
//! - `PUT /api/projects/{id}/media-settings {proxy_4k}` (`project.edit`): `204`; no effect on media;
//!   `422 project_archived`.
//!
//! Clients never see original names, statuses, failures, flags, probes or whether an original
//! could be downloaded (D20): their struct has no such fields.

use std::time::Duration;

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use db::audit::{AuditEntry, record};
use db::files::{FileSummary, VersionAccess};
use db::renditions::RenditionRow;
use db::tx::with_user;
use db::versions::Outcome;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{FileId, ProjectId, UserId};
use domain::media::{FilePurpose, MediaKind, Rendition};
use domain::principal::{Principal, Side};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgConnection;
use storage::Disposition;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::model_view::ModelViewBody,
    scope::{instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/files/{fid}/media", get(manifest))
        .route(
            "/api/projects/{id}/media-settings",
            get(read_media_settings).put(media_settings),
        )
}

/// Playback URLs live 1 h (Timeouts table).
pub(crate) const PLAYBACK_TTL: Duration = Duration::from_secs(3600);

/// A db write outcome as the API answers it.
pub(crate) fn outcome<T>(o: Outcome<T>) -> Result<T, ApiError> {
    match o {
        Outcome::Done(v) => Ok(v),
        Outcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        Outcome::NotFound => Err(ApiError::NotFound),
    }
}

/// Whether the caller holds `cap` on `project`.
fn has(p: &Principal, cap: Cap, project: ProjectId) -> bool {
    can(p, cap, Some(project))
}

/// Whether some live version holding the file is shared or released (what a studio user with
/// only `version.view_shared` may see). Runs under the caller's RLS context.
pub(crate) async fn in_client_visible_version(
    c: &mut PgConnection,
    file: FileId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.version_items vi \
         join app.versions v on v.id = vi.version_id \
         where vi.file_id = $1 and (v.visibility = 'shared' or v.released_at is not null))",
    )
    .bind(file.as_uuid())
    .fetch_one(c)
    .await
}

/// Whether the caller may view (play) this file. `client_visible` is
/// [`in_client_visible_version`]; for a client, RLS already limited `access.versions` to shared
/// and released versions.
pub(crate) fn may_view(
    p: &Principal,
    project: ProjectId,
    purpose: FilePurpose,
    access: &VersionAccess,
    client_visible: bool,
) -> bool {
    let shared_viewer = has(p, Cap::VersionViewShared, project);
    match (purpose, p.side) {
        (FilePurpose::Brief, _) => has(p, Cap::ProjectView, project),
        (FilePurpose::Review, Side::Studio) => {
            has(p, Cap::VersionViewInternal, project) || (shared_viewer && client_visible)
        }
        (FilePurpose::Review, Side::Client) => {
            shared_viewer && client_visible && !access.versions.is_empty()
        }
        (FilePurpose::Final, Side::Studio) => {
            has(p, Cap::VersionViewInternal, project)
                || has(p, Cap::FinalUpload, project)
                || has(p, Cap::FilesViewInternal, project)
                || ((shared_viewer || has(p, Cap::FinalDownload, project)) && access.released)
        }
        (FilePurpose::Final, Side::Client) => {
            access.released && (shared_viewer || has(p, Cap::FinalDownload, project))
        }
    }
}

/// Whether the caller may mint a download link for the original.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DownloadRight {
    Allowed,
    /// A studio user who may download finals only once they are released.
    NotReleased,
    /// The uniform 404.
    Denied,
}

pub(crate) fn download_right(
    p: &Principal,
    project: ProjectId,
    purpose: FilePurpose,
    released: bool,
) -> DownloadRight {
    use DownloadRight::*;
    match (purpose, p.side) {
        (FilePurpose::Brief, _) if has(p, Cap::ProjectView, project) => Allowed,
        (FilePurpose::Review, Side::Studio) if has(p, Cap::FilesViewInternal, project) => Allowed,
        (FilePurpose::Final, Side::Studio)
            if has(p, Cap::FinalUpload, project) || has(p, Cap::FilesViewInternal, project) =>
        {
            Allowed
        }
        (FilePurpose::Final, _) if has(p, Cap::FinalDownload, project) => {
            if released {
                Allowed
            } else if p.side == Side::Studio {
                NotReleased
            } else {
                Denied
            }
        }
        // Clients never download review files (D20).
        _ => Denied,
    }
}

/// The capabilities that can possibly view some file of a project: without one of them the
/// request is a 404 before any query runs.
fn may_view_any(p: &Principal, project: ProjectId) -> bool {
    [
        Cap::ProjectView,
        Cap::VersionViewInternal,
        Cap::VersionViewShared,
        Cap::FinalUpload,
        Cap::FilesViewInternal,
        Cap::FinalDownload,
    ]
    .into_iter()
    .any(|cap| has(p, cap, project))
}

// ---------------------------------------------------------------------------------------------
// The manifest
// ---------------------------------------------------------------------------------------------

/// One `FpsView` schema for items and manifests (a second type of the same name would silently
/// replace this one in the contract).
pub use super::versions::FpsView;

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MediaSource {
    /// `video_720 | video_1080 | video_2160 | image_thumb | image_review | image_full | glb_web | glb_mobile`.
    pub rendition: String,
    /// The rendition's id, for `glb_web` only: a 3D pin names the geometry it was placed on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rendition_id: Option<Uuid>,
    pub url: String,
    pub content_type: String,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub bytes: i64,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MediaPoster {
    pub url: String,
}

/// The sprite strip of a video: one thumbnail every `every_frames` frames, in sheets of
/// `columns` x `rows` tiles.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MediaSprite {
    pub every_frames: u64,
    pub tile_width: u64,
    pub tile_height: u64,
    pub columns: u64,
    pub rows: u64,
    pub count: u64,
    pub sheets: Vec<String>,
}

/// The overlay text, built by the server from the real viewer (D10). The page adds the time.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct WatermarkView {
    pub enabled: bool,
    pub lines: Vec<String>,
    /// The person being previewed, in a preview-as session.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previewing_as: Option<String>,
}

/// The playback manifest as client users see it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MediaManifestClient {
    pub file_id: Uuid,
    pub media_kind: MediaKind,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub has_alpha: Option<bool>,
    pub fps: Option<FpsView>,
    pub frame_count: Option<i64>,
    pub duration_ms: Option<i64>,
    pub sources: Vec<MediaSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poster: Option<MediaPoster>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sprite: Option<MediaSprite>,
    /// Models only: the lighting and exposure the studio chose for clients (D36).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_view: Option<ModelViewBody>,
    pub expires_at: String,
    pub watermark: WatermarkView,
}

/// The playback manifest as studio users see it: the client fields plus status and file facts.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct MediaManifestStudio {
    pub file_id: Uuid,
    pub media_kind: MediaKind,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub has_alpha: Option<bool>,
    pub fps: Option<FpsView>,
    pub frame_count: Option<i64>,
    pub duration_ms: Option<i64>,
    /// Empty until the file is `ready`.
    pub sources: Vec<MediaSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub poster: Option<MediaPoster>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sprite: Option<MediaSprite>,
    /// Models only: the lighting and exposure the studio chose for clients (D36).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_view: Option<ModelViewBody>,
    pub expires_at: String,
    pub watermark: WatermarkView,
    pub purpose: FilePurpose,
    /// `uploading | uploaded | processing | ready | failed | corrupt | rejected`.
    pub status: String,
    pub failure_code: Option<String>,
    pub flags: Vec<String>,
    pub original_name: String,
    pub size_bytes: i64,
    /// Scalar facts from processing (codec, colour, statistics); `null` before processing.
    pub probe_summary: Option<Value>,
    pub can_download_original: bool,
}

/// Documentation-only union: the studio shape for studio users, the client shape for clients.
#[derive(Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum MediaManifestDoc {
    Studio(Box<MediaManifestStudio>),
    Client(Box<MediaManifestClient>),
}

/// Who the overlay names: display name and email (or phone).
struct Identity {
    name: String,
    contact: Option<String>,
}

async fn identity(c: &mut PgConnection, user: UserId) -> Result<Option<Identity>, sqlx::Error> {
    let row: Option<(String, Option<String>, Option<String>)> =
        sqlx::query_as("select display_name, email, phone from app.users where id = $1")
            .bind(user.as_uuid())
            .fetch_optional(c)
            .await?;
    Ok(row.map(|(name, email, phone)| Identity {
        name,
        contact: email.or(phone),
    }))
}

/// `"{client company}: {project}"`, or just the project's name.
async fn project_label(c: &mut PgConnection, project: ProjectId) -> Result<String, sqlx::Error> {
    let row: Option<(String, Option<String>)> = sqlx::query_as(
        "select p.name, c.name from app.projects p \
         left join app.client_companies c on c.id = p.client_company_id where p.id = $1",
    )
    .bind(project.as_uuid())
    .fetch_optional(c)
    .await?;
    Ok(match row {
        Some((name, Some(company))) => format!("{company}: {name}"),
        Some((name, None)) => name,
        None => String::new(),
    })
}

/// Scalar facts of the stored probe: the top-level scalars (a still's `tool`, `bands`), plus
/// the few nested facts the studio reads for videos and models, flattened under plain names
/// (MEDIA-11: the video and model probes keep their facts one level down, so the summary was
/// `{}`). No tool output beyond these.
fn probe_summary(probe: Option<Value>) -> Option<Value> {
    let root = probe?;
    let Value::Object(map) = &root else {
        return None;
    };
    let is_scalar = |v: &Value| matches!(v, Value::Bool(_) | Value::Number(_) | Value::String(_));
    let mut kept: serde_json::Map<String, Value> = map
        .iter()
        .filter(|(_, v)| is_scalar(v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let mut take = |name: &str, v: Option<&Value>| {
        if let Some(v) = v.filter(|v| is_scalar(v)) {
            kept.entry(name.to_string()).or_insert_with(|| v.clone());
        }
    };
    // Videos: what the worker recorded, then ffprobe's first video stream and the container.
    let video = map.get("streams").and_then(Value::as_array).and_then(|s| {
        s.iter()
            .find(|s| s.get("codec_type").and_then(Value::as_str) == Some("video"))
    });
    for key in ["codec", "rotation", "source_frames_declared"] {
        take(key, root.pointer(&format!("/xp/{key}")));
    }
    for key in [
        "profile",
        "pix_fmt",
        "color_space",
        "color_transfer",
        "color_primaries",
        "r_frame_rate",
        "avg_frame_rate",
    ] {
        take(key, video.and_then(|v| v.get(key)));
    }
    take("container", root.pointer("/format/format_name"));
    take("bit_rate", root.pointer("/format/bit_rate"));
    // Models: the source's size and the validator's counts.
    take("source_triangles", root.pointer("/model/source/triangles"));
    take("source_vertices", root.pointer("/model/source/vertices"));
    take("source_bytes", root.pointer("/model/source/bytes"));
    take("texture_count", root.pointer("/model/source/texture_count"));
    take(
        "max_texture_edge",
        root.pointer("/model/source/max_texture_edge"),
    );
    take(
        "validator_warnings",
        root.pointer("/model/validator/warnings"),
    );
    take("generator", root.pointer("/model/validator/generator"));
    Some(Value::Object(kept))
}

#[cfg(test)]
mod probe_summary_tests {
    use super::probe_summary;
    use serde_json::json;

    #[test]
    fn videos_and_models_keep_their_facts_in_the_summary() {
        // MEDIA-11.
        let video = json!({
            "streams": [
                {"codec_type": "audio", "codec_name": "aac"},
                {"codec_type": "video", "profile": "High", "pix_fmt": "yuv420p",
                 "color_transfer": "bt709", "r_frame_rate": "24/1", "tags": {"x": "y"}}
            ],
            "format": {"format_name": "mov,mp4,m4a", "bit_rate": "1000"},
            "xp": {"codec": "h264", "rotation": 0, "source_frames_declared": 150}
        });
        let s = probe_summary(Some(video)).unwrap();
        assert_eq!(s["codec"], "h264");
        assert_eq!(s["pix_fmt"], "yuv420p");
        assert_eq!(s["container"], "mov,mp4,m4a");
        assert_eq!(s["source_frames_declared"], 150);
        assert!(s.get("tags").is_none() && s.get("streams").is_none());

        let model = json!({"model": {
            "source": {"triangles": 2_000_000, "bytes": 5, "texture_count": 2},
            "validator": {"warnings": 3, "generator": "Blender"},
            "renditions": {"glb_web": {"triangles": 1}}
        }});
        let s = probe_summary(Some(model)).unwrap();
        assert_eq!(s["source_triangles"], 2_000_000);
        assert_eq!(s["validator_warnings"], 3);
        assert!(s.get("renditions").is_none());

        // A still keeps its top-level scalars as before.
        let still = json!({"tool": "vips", "bands": 3, "channels": ["R", "G", "B"]});
        let s = probe_summary(Some(still)).unwrap();
        assert_eq!(s["tool"], "vips");
        assert!(s.get("channels").is_none());
    }
}

struct Loaded {
    file: FileSummary,
    renditions: Vec<RenditionRow>,
    access: VersionAccess,
    probe: Option<Value>,
    model_view: Option<ModelViewBody>,
    label: String,
    me: Option<Identity>,
}

fn is_source(kind: Rendition) -> bool {
    use Rendition::*;
    matches!(
        kind,
        Video720
            | Video1080
            | Video2160
            | ImageThumb
            | ImageReview
            | ImageFull
            | GlbWeb
            | GlbMobile
    )
}

fn meta_u64(meta: &Value, key: &str) -> Option<u64> {
    meta.get(key).and_then(Value::as_u64)
}

/// Signed media of the file: sources (when `with_sources`), poster and sprite.
async fn sign_media(
    state: &AppState,
    p: &Principal,
    project: ProjectId,
    file: FileId,
    renditions: &[RenditionRow],
    with_sources: bool,
) -> Result<(Vec<MediaSource>, Option<MediaPoster>, Option<MediaSprite>), ApiError> {
    let now = state.clock.now();
    let sign = async |key: &str, content_type: &str| -> Result<String, ApiError> {
        Ok(state
            .storage
            .presign_get(key, PLAYBACK_TTL, now, content_type, Disposition::Inline)
            .await?
            .url)
    };
    let mut sources = Vec::new();
    let mut poster = None;
    let mut sprite = None;
    if !with_sources {
        return Ok((sources, poster, sprite));
    }
    for r in renditions.iter().filter(|r| is_source(r.kind)) {
        sources.push(MediaSource {
            rendition: r.kind.key().to_string(),
            rendition_id: (r.kind == Rendition::GlbWeb).then(|| r.id.as_uuid()),
            url: sign(&r.object_key, &r.content_type).await?,
            content_type: r.content_type.clone(),
            width: r.width,
            height: r.height,
            bytes: r.size_bytes,
        });
    }
    let poster_row = renditions
        .iter()
        .find(|r| r.kind == Rendition::Poster)
        .or_else(|| renditions.iter().find(|r| r.kind == Rendition::ModelPoster));
    if let Some(r) = poster_row {
        poster = Some(MediaPoster {
            url: sign(&r.object_key, &r.content_type).await?,
        });
    }
    if let Some(r) = renditions.iter().find(|r| r.kind == Rendition::Sprite) {
        let m = &r.meta;
        if let (Some(every), Some(tw), Some(th), Some(cols), Some(rows), Some(count)) = (
            meta_u64(m, "every_frames"),
            meta_u64(m, "tile_width"),
            meta_u64(m, "tile_height"),
            meta_u64(m, "columns"),
            meta_u64(m, "rows"),
            meta_u64(m, "count"),
        ) {
            // Further sheets, when the worker lists them, must be this file's own objects.
            let prefix = format!("s/{}/p/{}/f/{}/r/", p.studio_id, project, file);
            let mut keys = vec![r.object_key.clone()];
            if let Some(extra) = m.get("sheet_keys").and_then(Value::as_array) {
                keys.extend(
                    extra
                        .iter()
                        .filter_map(Value::as_str)
                        .filter(|k| k.starts_with(&prefix) && !k.contains(".."))
                        .filter(|k| *k != r.object_key)
                        .map(str::to_string),
                );
            }
            let mut sheets = Vec::with_capacity(keys.len());
            for key in &keys {
                sheets.push(sign(key, &r.content_type).await?);
            }
            sprite = Some(MediaSprite {
                every_frames: every,
                tile_width: tw,
                tile_height: th,
                columns: cols,
                rows,
                count,
                sheets,
            });
        }
    }
    Ok((sources, poster, sprite))
}

#[utoipa::path(
    get, path = "/api/projects/{id}/files/{fid}/media", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("fid" = uuid::Uuid, Path, description = "File id"),
    ),
    responses(
        (status = 200, body = MediaManifestDoc, description = "Studio or client shape by side"),
        (status = 404), (status = 503, description = "storage_unavailable")
    )
)]
async fn manifest(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_file)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    let file_id: FileId = parse_id(&raw_file)?;
    if !may_view_any(&p, project) {
        return Err(ApiError::NotFound);
    }
    let studio = p.side == Side::Studio;
    let loaded = with_user(&state.db, p.user_id, async |c| {
        let Some((file, renditions, access)) =
            db::files::get_for_media(c, project, file_id).await?
        else {
            return Ok::<_, ApiError>(None);
        };
        let client_visible = in_client_visible_version(c, file_id).await?;
        if !may_view(&p, project, file.purpose, &access, client_visible) {
            return Ok(None);
        }
        let probe = if studio {
            sqlx::query_scalar::<_, Option<Value>>("select probe from app.files where id = $1")
                .bind(file_id.as_uuid())
                .fetch_one(&mut *c)
                .await?
        } else {
            None
        };
        let model_view = if file.media_kind == MediaKind::Model {
            db::model_view::get(c, file_id)
                .await?
                .map(ModelViewBody::from)
        } else {
            None
        };
        let label = project_label(c, project).await?;
        let me = identity(c, p.user_id).await?;
        Ok(Some(Loaded {
            file,
            renditions,
            access,
            probe,
            model_view,
            label,
            me,
        }))
    })
    .await?
    .ok_or(ApiError::NotFound)?;

    // The overlay names the real viewer: the Admin behind a preview (D10).
    let (viewer, previewing_as) = match p.preview_of {
        Some(admin) => {
            let real = with_user(&state.db, admin, async |c| identity(c, admin).await).await?;
            (real, loaded.me.as_ref().map(|me| me.name.clone()))
        }
        None => (loaded.me, None),
    };
    let viewer = viewer.ok_or(ApiError::SignedOut)?;
    let mut lines = vec![viewer.name];
    lines.extend(viewer.contact);
    if !loaded.label.is_empty() {
        lines.push(loaded.label);
    }
    let watermark = WatermarkView {
        enabled: loaded.access.watermark,
        lines,
        previewing_as,
    };

    let f = loaded.file;
    // The studio sees a file's media once it is ready; a client only ever reaches files of
    // shared or released versions, whose current renditions stay live through a re-process.
    let with_sources = !studio || f.status == "ready";
    let (sources, poster, sprite) = sign_media(
        &state,
        &p,
        project,
        file_id,
        &loaded.renditions,
        with_sources,
    )
    .await?;
    let expires_at = instant(state.clock.now() + chrono::Duration::hours(1));
    let fps = f.fps.map(|fps| FpsView {
        num: fps.num(),
        den: fps.den(),
    });
    let body = if studio {
        let can_download_original = !matches!(f.status.as_str(), "uploading" | "rejected")
            && download_right(&p, project, f.purpose, loaded.access.released)
                == DownloadRight::Allowed;
        Json(MediaManifestStudio {
            file_id: f.id.as_uuid(),
            media_kind: f.media_kind,
            width: f.width,
            height: f.height,
            has_alpha: f.has_alpha,
            fps,
            frame_count: f.frame_count,
            duration_ms: f.duration_ms,
            sources,
            poster,
            sprite,
            model_view: loaded.model_view,
            expires_at,
            watermark,
            purpose: f.purpose,
            status: f.status,
            failure_code: f.failure_code,
            flags: f.flags,
            original_name: f.original_name,
            size_bytes: f.size_bytes,
            probe_summary: probe_summary(loaded.probe),
            can_download_original,
        })
        .into_response()
    } else {
        Json(MediaManifestClient {
            file_id: f.id.as_uuid(),
            media_kind: f.media_kind,
            width: f.width,
            height: f.height,
            has_alpha: f.has_alpha,
            fps,
            frame_count: f.frame_count,
            duration_ms: f.duration_ms,
            sources,
            poster,
            sprite,
            model_view: loaded.model_view,
            expires_at,
            watermark,
        })
        .into_response()
    };
    let mut res = body;
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(res)
}

// ---------------------------------------------------------------------------------------------
// Media settings
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MediaSettingsView {
    /// The viewer watermark for this project's review media (versions may switch it off).
    pub watermark_enabled: bool,
    /// Kept for old callers. No effect since the small-server plan: one 1080p copy is made.
    pub proxy_4k: bool,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/media-settings", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = MediaSettingsView), (status = 404))
)]
async fn read_media_settings(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<MediaSettingsView>, ApiError> {
    let project = parse_project_id(&raw)?;
    let allowed = p.side == Side::Studio
        && (has(&p, Cap::VersionViewInternal, project)
            || has(&p, Cap::WatermarkManage, project)
            || has(&p, Cap::ProjectEdit, project));
    if !allowed {
        return Err(ApiError::NotFound);
    }
    let row: Option<(bool, bool)> = with_user(&state.db, p.user_id, async |c| {
        sqlx::query_as("select watermark_enabled, proxy_4k from app.projects where id = $1")
            .bind(project.as_uuid())
            .fetch_optional(&mut *c)
            .await
    })
    .await?;
    let (watermark_enabled, proxy_4k) = row.ok_or(ApiError::NotFound)?;
    Ok(Json(MediaSettingsView {
        watermark_enabled,
        proxy_4k,
    }))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaSettingsBody {
    /// Kept for old callers. No effect since the small-server plan: one 1080p copy is made.
    pub proxy_4k: bool,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/media-settings", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = MediaSettingsBody,
    responses((status = 204), (status = 404), (status = 422, description = "project_archived"))
)]
async fn media_settings(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<MediaSettingsBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::ProjectEdit, project)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        // The project lock first (Concurrency rule 2); project.edit is studio-only.
        let row: Option<(bool, bool)> = sqlx::query_as(
            "select archived_at is not null, proxy_4k from app.projects \
             where id = $1 for no key update",
        )
        .bind(project.as_uuid())
        .fetch_optional(&mut *c)
        .await?;
        let Some((archived, before)) = row else {
            return Err(ApiError::NotFound);
        };
        if archived {
            return Err(ApiError::Unprocessable("project_archived"));
        }
        if before == body.proxy_4k {
            return Ok(());
        }
        sqlx::query("update app.projects set proxy_4k = $2, updated_at = $3 where id = $1")
            .bind(project.as_uuid())
            .bind(body.proxy_4k)
            .bind(now)
            .execute(&mut *c)
            .await?;
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "project.media_settings_changed",
                target_type: "project",
                target_id: Some(project.as_uuid()),
                data: json!({
                    "before": { "proxy_4k": before },
                    "after": { "proxy_4k": body.proxy_4k },
                }),
                at: now,
            },
        )
        .await?;
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(manifest, read_media_settings, media_settings),
    components(schemas(
        MediaManifestStudio,
        MediaManifestClient,
        MediaManifestDoc,
        MediaSource,
        MediaPoster,
        MediaSprite,
        WatermarkView,
        FpsView,
        MediaSettingsBody,
        MediaSettingsView
    ))
)]
pub struct Doc;
