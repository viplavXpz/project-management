//! `GET /api/projects` and `GET /api/projects/{id}`.
//!
//! Studio and client users get different response structs from different queries. Anything
//! the caller cannot access, and anything that does not exist, is the same `404 not_found`.

use axum::{
    Json, Router,
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::get,
};
use db::projects::{ClientProject, StudioProject};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::ProjectId;
use domain::principal::Side;
use serde::Serialize;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{load_in_project, parse_project_id},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects", get(list))
        .route("/api/projects/{id}", get(detail))
}

/// What studio users see of a project.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectSummaryStudio {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub client_company_name: String,
}

/// What client users see of a project. No code, company or member names.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectSummaryClient {
    pub id: Uuid,
    pub name: String,
}

impl From<StudioProject> for ProjectSummaryStudio {
    fn from(p: StudioProject) -> Self {
        Self {
            id: p.id,
            code: p.code,
            name: p.name,
            client_company_name: p.client_company_name,
        }
    }
}

impl From<ClientProject> for ProjectSummaryClient {
    fn from(p: ClientProject) -> Self {
        Self {
            id: p.id,
            name: p.name,
        }
    }
}

#[utoipa::path(
    get, path = "/api/projects", tag = "projects",
    security(("session" = [])),
    responses((status = 200, body = ProjectListDoc, description = "Studio users get the studio shape, client users the client shape"), (status = 401, description = "signed_out"))
)]
async fn list(State(state): State<AppState>, Authed(p): Authed) -> Result<Response, ApiError> {
    // RLS filters inside with_user; `can` is checked again per row (belt and braces).
    let visible = |id: Uuid| can(&p, Cap::ProjectView, Some(ProjectId(id)));
    match p.side {
        Side::Studio => {
            let rows = with_user(&state.db, p.user_id, db::projects::list_studio).await?;
            let out: Vec<ProjectSummaryStudio> = rows
                .into_iter()
                .filter(|r| visible(r.id))
                .map(Into::into)
                .collect();
            Ok(Json(out).into_response())
        }
        Side::Client => {
            let rows = with_user(&state.db, p.user_id, db::projects::list_client).await?;
            let out: Vec<ProjectSummaryClient> = rows
                .into_iter()
                .filter(|r| visible(r.id))
                .map(Into::into)
                .collect();
            Ok(Json(out).into_response())
        }
    }
}

#[utoipa::path(
    get, path = "/api/projects/{id}", tag = "projects",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    responses((status = 200, body = ProjectDetailDoc), (status = 401, description = "signed_out"), (status = 404, description = "not_found: unknown OR inaccessible, identical"))
)]
async fn detail(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let id = parse_project_id(&raw)?;
    match p.side {
        Side::Studio => {
            let row = load_in_project(&state, &p, id, Cap::ProjectView, async |c| {
                db::projects::get_studio(c, id).await
            })
            .await?;
            Ok(Json(ProjectSummaryStudio::from(row)).into_response())
        }
        Side::Client => {
            let row = load_in_project(&state, &p, id, Cap::ProjectView, async |c| {
                db::projects::get_client(c, id).await
            })
            .await?;
            Ok(Json(ProjectSummaryClient::from(row)).into_response())
        }
    }
}

/// Documentation-only: the list is the studio shape for studio users, the client shape for
/// client users (per-audience projections; data is removed, never hidden).
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum ProjectListDoc {
    Studio(Vec<ProjectSummaryStudio>),
    Client(Vec<ProjectSummaryClient>),
}

/// Documentation-only: see [`ProjectListDoc`].
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum ProjectDetailDoc {
    Studio(ProjectSummaryStudio),
    Client(ProjectSummaryClient),
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, detail),
    components(schemas(
        ProjectSummaryStudio,
        ProjectSummaryClient,
        ProjectListDoc,
        ProjectDetailDoc
    ))
)]
pub struct Doc;
