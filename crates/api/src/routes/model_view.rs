//! The studio's 3D look for clients (C2, D36).
//!
//! - `PUT /api/projects/{id}/files/{fid}/model-view {lighting, exposure}` (`version.upload`):
//!   `204`. The look is stored per file and shown in the media manifest of both audiences
//!   (`model_view`), so a client sees exactly what the studio chose; every pin records the look
//!   it was placed under. `422`: `bad_exposure`, `not_a_model`, `project_archived`. Anyone
//!   without the capability, and any file they cannot see, gets the uniform `404`.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::put,
};
use db::model_view::{self, ModelLook};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::FileId;
use domain::review::Lighting;
use serde::{Deserialize, Serialize};

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::media::outcome,
    scope::{parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/files/{fid}/model-view", put(set_look))
}

/// The look of a model as the manifest carries it.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, utoipa::ToSchema)]
pub struct ModelViewBody {
    /// `studio` | `softbox` | `daylight`.
    pub lighting: Lighting,
    /// 0.25 to 4.
    pub exposure: f64,
}

impl From<ModelLook> for ModelViewBody {
    fn from(l: ModelLook) -> Self {
        ModelViewBody {
            lighting: l.lighting,
            exposure: l.exposure,
        }
    }
}

#[utoipa::path(
    put, path = "/api/projects/{id}/files/{fid}/model-view", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("fid" = uuid::Uuid, Path, description = "File id"),
    ),
    request_body = ModelViewBody,
    responses(
        (status = 204), (status = 404),
        (status = 422, description = "bad_exposure | not_a_model | project_archived")
    )
)]
async fn set_look(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_file)): Path<(String, String)>,
    body: Result<Json<ModelViewBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    let file: FileId = parse_id(&raw_file)?;
    require_in(&p, Cap::VersionUpload, project)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let look = ModelLook {
            lighting: body.lighting,
            exposure: body.exposure,
        };
        outcome(model_view::set(c, project, file, look, p.user_id, p.preview_of, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(set_look), components(schemas(ModelViewBody)))]
pub struct Doc;
