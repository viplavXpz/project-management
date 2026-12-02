//! Client companies (studio users with `project.create`; clients never reach these routes).
//!
//! - `GET /api/companies`
//! - `POST /api/companies {name}`: `201`, `409 name_taken` (any letter case), `422 invalid_name`.

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use db::audit::{AuditEntry, record};
use db::tx::with_user;
use domain::capability::Cap;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::{AppState, error::ApiError, extract::Authed, scope::require};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/companies", get(list).post(create))
}

const NAME_MAX_CHARS: usize = 120;

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CompanyView {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateCompany {
    pub name: String,
}

/// The trimmed company name (`invalid_name`).
pub(super) fn clean_name(raw: &str) -> Result<&str, ApiError> {
    let name = raw.trim();
    if name.is_empty() || crate::scope::has_control(name) || name.chars().count() > NAME_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_name"));
    }
    Ok(name)
}

#[utoipa::path(
    get, path = "/api/companies", tag = "planning",
    security(("session" = [])),
    responses((status = 200, body = Vec<CompanyView>), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<Vec<CompanyView>>, ApiError> {
    require(&p, Cap::ProjectCreate)?;
    let rows = with_user(&state.db, p.user_id, db::companies::list).await?;
    Ok(Json(
        rows.into_iter()
            .map(|c| CompanyView {
                id: c.id,
                name: c.name,
            })
            .collect(),
    ))
}

#[utoipa::path(
    post, path = "/api/companies", tag = "planning",
    security(("session" = [])),
    request_body = CreateCompany,
    responses((status = 201, body = CompanyView), (status = 404), (status = 409), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<CreateCompany>, JsonRejection>,
) -> Result<Response, ApiError> {
    require(&p, Cap::ProjectCreate)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let name = clean_name(&body.name)?;
    let now = state.clock.now();
    let created = with_user(&state.db, p.user_id, async |c| {
        let Some(company) = db::companies::create(c, name, now).await? else {
            return Err(ApiError::Conflict("name_taken"));
        };
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "company.created",
                target_type: "client_company",
                target_id: Some(company.id),
                data: json!({ "name": company.name }),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(company)
    })
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(CompanyView {
            id: created.id,
            name: created.name,
        }),
    )
        .into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(list, create), components(schemas(CompanyView, CreateCompany)))]
pub struct Doc;
