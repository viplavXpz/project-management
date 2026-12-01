//! The one-line studio note on a project (`studio_note.post`).
//!
//! - `PUT /api/projects/{id}/note {body, send_to_client?}`: `204`. An empty body clears the note; more than 200
//!   characters is `422 invalid_note`. Both audiences read it with the project.
//! - `send_to_client: true` records the intent to tell the client (Plan 7 sends it) and is refused
//!   with `422 note_sending_off` (`CLIENT_NOTIFICATIONS` is off), `nothing_to_send` (empty body) or
//!   `no_client_login` (no active client member). The intent is the note row and the audit entry
//!   `studio_note.posted {cleared, send_to_client, note_id}`, written in one transaction. The note
//!   text is never in the audit row.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::put,
};
use db::audit::{AuditEntry, record};
use db::tx::with_user;
use domain::capability::Cap;
use serde::Deserialize;
use serde_json::json;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/note", put(replace))
}

const NOTE_MAX_CHARS: usize = 200;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct NoteBody {
    pub body: String,
    /// "Also send to the client". Absent means false.
    #[serde(default)]
    pub send_to_client: bool,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/note", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = NoteBody,
    responses((status = 204), (status = 404), (status = 422))
)]
async fn replace(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<NoteBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::StudioNotePost, project)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let text = body.body.trim();
    if crate::scope::has_control(text) || text.chars().count() > NOTE_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_note"));
    }
    let send = body.send_to_client;
    if send && !state.config.client_notifications {
        return Err(ApiError::Unprocessable("note_sending_off"));
    }
    if send && text.is_empty() {
        return Err(ApiError::Unprocessable("nothing_to_send"));
    }
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        if db::projects::get_studio(c, project).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        if send && db::contact::client_logins(c, project).await? == 0 {
            return Err(ApiError::Unprocessable("no_client_login"));
        }
        let note_id = db::notes::post(c, project, text, p.user_id, now, send).await?;
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "studio_note.posted",
                target_type: "project",
                target_id: Some(project.as_uuid()),
                data: json!({ "cleared": text.is_empty(), "send_to_client": send, "note_id": note_id }),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(replace), components(schemas(NoteBody)))]
pub struct Doc;
