//! Brief and references (Plan 3, Task 13; D9).
//!
//! - `GET /api/projects/{id}/brief` (`project.view`): `{files: [...]}` in the studio or the client
//!   shape. The studio sees uploader names (client names always; studio names with
//!   `people.view_artist_names`, otherwise "Studio"); clients see names of client-side
//!   uploaders only, otherwise "Studio".
//! - `PATCH /api/projects/{id}/brief/{fid} {note}` (studio: the uploader or `project.edit`):
//!   `204`; `422 brief_note_locked` for clients (their note is fixed at upload) `| not_own_brief
//!   | note_too_long | project_archived`.
//! - `DELETE /api/projects/{id}/brief/{fid}` (the uploader, or a studio user with
//!   `project.edit`): `204` (soft delete, audited `brief.deleted`); `422 not_own_brief |
//!   project_archived`.
//!
//! Uploads go through the upload routes (`purpose: brief`, `brief.upload`); downloads through
//! `POST …/files/{fid}/download`.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch},
};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{FileId, ProjectId};
use domain::media::MediaKind;
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::media::outcome,
    scope::{instant, load_in_project, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/brief", get(list))
        .route(
            "/api/projects/{id}/brief/{fid}",
            patch(set_note).delete(remove),
        )
}

/// The name shown for an uploader the viewer may not know by name.
const STUDIO: &str = "Studio";

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BriefFileStudio {
    pub id: Uuid,
    pub name: String,
    pub media_kind: MediaKind,
    pub content_type: String,
    pub size_bytes: i64,
    /// `uploaded | processing | ready | failed | corrupt`.
    pub status: String,
    pub failure_code: Option<String>,
    pub flags: Vec<String>,
    pub note: Option<String>,
    pub uploaded_by_name: String,
    /// The uploader is on the client side.
    pub from_client: bool,
    pub uploaded_at: String,
    pub mine: bool,
    pub can_delete: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BriefFileClient {
    pub id: Uuid,
    pub name: String,
    pub media_kind: MediaKind,
    pub size_bytes: i64,
    pub note: Option<String>,
    pub uploaded_by_name: String,
    pub uploaded_at: String,
    pub mine: bool,
    pub can_delete: bool,
    /// Processing finished (a thumbnail may exist for images).
    pub ready: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BriefStudio {
    pub files: Vec<BriefFileStudio>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct BriefClient {
    pub files: Vec<BriefFileClient>,
}

/// Documentation-only union: the studio shape for studio users, the client shape for clients.
#[derive(Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum BriefDoc {
    Studio(BriefStudio),
    Client(BriefClient),
}

/// `file -> (uploader name if visible, uploader is a client)` for the project's briefs. Under
/// RLS a client sees only itself and its client mates, so studio uploaders come back unnamed.
async fn uploaders(
    c: &mut sqlx::PgConnection,
    project: ProjectId,
) -> Result<HashMap<Uuid, (Option<String>, bool)>, sqlx::Error> {
    let rows: Vec<(Uuid, Option<String>, Option<String>)> = sqlx::query_as(
        "select f.id, u.display_name, u.side from app.files f \
         left join app.users u on u.id = f.uploaded_by \
         where f.project_id = $1 and f.purpose = 'brief'",
    )
    .bind(project.as_uuid())
    .fetch_all(c)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, side)| (id, (name, side.as_deref() == Some("client"))))
        .collect())
}

#[utoipa::path(
    get, path = "/api/projects/{id}/brief", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = BriefDoc), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    match p.side {
        Side::Studio => {
            let see_names = can(&p, Cap::PeopleViewArtistNames, Some(project));
            let edit_any = can(&p, Cap::ProjectEdit, Some(project));
            let (rows, names, archived) =
                load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
                    let Some(proj) = db::projects::get_studio(c, project).await? else {
                        return Ok(None);
                    };
                    let rows = db::briefs::list_studio(c, project).await?;
                    let names = uploaders(c, project).await?;
                    Ok(Some((rows, names, proj.archived_at.is_some())))
                })
                .await?;
            let files = rows
                .into_iter()
                .map(|b| {
                    let (name, from_client) =
                        names.get(&b.id.as_uuid()).cloned().unwrap_or((None, false));
                    let shown = match name {
                        Some(n) if from_client || see_names => n,
                        _ => STUDIO.to_string(),
                    };
                    let mine = b.uploaded_by == p.user_id;
                    BriefFileStudio {
                        id: b.id.as_uuid(),
                        name: b.original_name,
                        media_kind: b.media_kind,
                        content_type: b.content_type,
                        size_bytes: b.size_bytes,
                        status: b.status,
                        failure_code: b.failure_code,
                        flags: b.flags,
                        note: b.note,
                        uploaded_by_name: shown,
                        from_client,
                        uploaded_at: instant(b.uploaded_at),
                        mine,
                        can_delete: !archived && (mine || edit_any),
                    }
                })
                .collect();
            Ok(Json(BriefStudio { files }).into_response())
        }
        Side::Client => {
            let (rows, names, archived) =
                load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
                    if db::projects::get_client(c, project).await?.is_none() {
                        return Ok(None);
                    }
                    let archived: bool = sqlx::query_scalar(
                        "select archived_at is not null from app.projects where id = $1",
                    )
                    .bind(project.as_uuid())
                    .fetch_one(&mut *c)
                    .await?;
                    let rows = db::briefs::list_client(c, project).await?;
                    let names = uploaders(c, project).await?;
                    Ok(Some((rows, names, archived)))
                })
                .await?;
            let files = rows
                .into_iter()
                .map(|b| {
                    let shown = match names.get(&b.id.as_uuid()) {
                        Some((Some(n), true)) => n.clone(),
                        _ => STUDIO.to_string(),
                    };
                    BriefFileClient {
                        id: b.id.as_uuid(),
                        name: b.original_name,
                        media_kind: b.media_kind,
                        size_bytes: b.size_bytes,
                        note: b.note,
                        uploaded_by_name: shown,
                        uploaded_at: instant(b.uploaded_at),
                        mine: b.mine,
                        can_delete: b.mine && !archived,
                        ready: b.ready,
                    }
                })
                .collect();
            Ok(Json(BriefClient { files }).into_response())
        }
    }
}

fn ids(raw_project: &str, raw_file: &str) -> Result<(ProjectId, FileId), ApiError> {
    Ok((parse_project_id(raw_project)?, parse_id(raw_file)?))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BriefNoteBody {
    /// Up to 300 characters; empty or `null` clears it. The key is required: `{}` no longer
    /// clears the note.
    #[serde(deserialize_with = "crate::routes::milestones::nullable")]
    #[schema(required = true)]
    pub note: Option<String>,
}

#[utoipa::path(
    patch, path = "/api/projects/{id}/brief/{fid}", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("fid" = uuid::Uuid, Path, description = "Brief file id"),
    ),
    request_body = BriefNoteBody,
    responses((status = 204), (status = 404), (status = 422))
)]
async fn set_note(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_file)): Path<(String, String)>,
    body: Result<Json<BriefNoteBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project, file) = ids(&raw_project, &raw_file)?;
    require_in(&p, Cap::ProjectView, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body
        .note
        .as_deref()
        .is_some_and(crate::scope::bad_multiline)
    {
        return Err(ApiError::Unprocessable("invalid_note"));
    }
    let edit_any = p.side == Side::Studio && can(&p, Cap::ProjectEdit, Some(project));
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        outcome(
            db::briefs::set_note(
                c,
                project,
                file,
                body.note.as_deref(),
                edit_any,
                p.user_id,
                now,
            )
            .await?,
        )
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/brief/{fid}", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("fid" = uuid::Uuid, Path, description = "Brief file id"),
    ),
    responses((status = 204), (status = 404), (status = 422))
)]
async fn remove(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_file)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let (project, file) = ids(&raw_project, &raw_file)?;
    require_in(&p, Cap::ProjectView, project)?;
    let delete_any = p.side == Side::Studio && can(&p, Cap::ProjectEdit, Some(project));
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        outcome(db::briefs::delete(c, project, file, delete_any, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, set_note, remove),
    components(schemas(
        BriefStudio,
        BriefClient,
        BriefDoc,
        BriefFileStudio,
        BriefFileClient,
        BriefNoteBody
    ))
)]
pub struct Doc;
