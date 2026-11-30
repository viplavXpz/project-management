//! Milestone templates: saved milestone lists a project can start from (names and kinds only).
//!
//! - `GET|POST /api/templates` and `DELETE /api/templates/{id}` need `project.create`.
//! - `POST /api/projects/{id}/templates/{tid}/apply` needs `milestone.edit` on the project and
//!   an empty project (`422 project_not_empty`).
//!
//! Errors: `422 empty_plan | delivery_required | invalid_name`, `409 name_taken`.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use db::audit::{AuditEntry, record};
use db::templates::{ApplyOutcome, CreateOutcome, TemplateItem};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{ProjectId, TemplateId};
use domain::planning::{MilestoneKind, today_ist};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{parse_id, require, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/templates", get(list).post(create))
        .route("/api/templates/{id}", delete(remove))
        .route("/api/projects/{id}/templates/{tid}/apply", post(apply))
}

const NAME_MAX_CHARS: usize = 120;
const MAX_ITEMS: usize = 50;

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct TemplateItemView {
    pub name: String,
    pub kind: MilestoneKind,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct TemplateView {
    pub id: Uuid,
    pub name: String,
    pub items: Vec<TemplateItemView>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct CreateTemplate {
    pub name: String,
    pub items: Vec<TemplateItemView>,
}

#[utoipa::path(
    get, path = "/api/templates", tag = "planning",
    security(("session" = [])),
    responses((status = 200, body = Vec<TemplateView>), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<Vec<TemplateView>>, ApiError> {
    require(&p, Cap::ProjectCreate)?;
    let rows = with_user(&state.db, p.user_id, db::templates::list).await?;
    Ok(Json(
        rows.into_iter()
            .map(|t| TemplateView {
                id: t.id.as_uuid(),
                name: t.name,
                items: t
                    .items
                    .into_iter()
                    .map(|i| TemplateItemView {
                        name: i.name,
                        kind: i.kind,
                    })
                    .collect(),
            })
            .collect(),
    ))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Created {
    pub id: Uuid,
}

#[utoipa::path(
    post, path = "/api/templates", tag = "planning",
    security(("session" = [])),
    request_body = CreateTemplate,
    responses((status = 201, body = Created), (status = 404), (status = 409), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<CreateTemplate>, JsonRejection>,
) -> Result<Response, ApiError> {
    require(&p, Cap::ProjectCreate)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let name = body.name.trim();
    if name.is_empty() || crate::scope::has_control(name) || name.chars().count() > NAME_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_name"));
    }
    if body.items.len() > MAX_ITEMS
        || body.items.iter().any(|i| {
            i.name.trim().is_empty()
                || crate::scope::has_control(&i.name)
                || i.name.chars().count() > NAME_MAX_CHARS
        })
    {
        return Err(ApiError::Unprocessable("invalid_name"));
    }
    let items: Vec<TemplateItem> = body
        .items
        .into_iter()
        .map(|i| TemplateItem {
            name: i.name.trim().to_string(),
            kind: i.kind,
        })
        .collect();
    let now = state.clock.now();
    let id = with_user(&state.db, p.user_id, async |c| match db::templates::create(
        c, name, &items, now,
    )
    .await?
    {
        CreateOutcome::Created(id) => {
            record(
                c,
                AuditEntry {
                    actor: Some(p.user_id),
                    preview_of: p.preview_of,
                    action: "template.created",
                    target_type: "milestone_template",
                    target_id: Some(id.as_uuid()),
                    data: json!({ "name": name, "milestones": items.len() }),
                    at: now,
                },
            )
            .await?;
            Ok(id)
        }
        CreateOutcome::DuplicateName => Err(ApiError::Conflict("name_taken")),
        CreateOutcome::Invalid(code) => Err(ApiError::Unprocessable(code)),
    })
    .await?;
    Ok((StatusCode::CREATED, Json(Created { id: id.as_uuid() })).into_response())
}

#[utoipa::path(
    delete, path = "/api/templates/{id}", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Template id")),
    responses((status = 204), (status = 404))
)]
async fn remove(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    require(&p, Cap::ProjectCreate)?;
    let id: TemplateId = parse_id(&raw)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        if !db::templates::delete(c, id).await? {
            return Err(ApiError::NotFound);
        }
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "template.deleted",
                target_type: "milestone_template",
                target_id: Some(id.as_uuid()),
                data: json!({}),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ApplyBody {
    /// Every created milestone starts and ends on this day (default today, IST).
    pub start_date: Option<chrono::NaiveDate>,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/templates/{tid}/apply", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("tid" = uuid::Uuid, Path, description = "Template id")),
    request_body = ApplyBody,
    responses((status = 204), (status = 404), (status = 422))
)]
async fn apply(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_template)): Path<(String, String)>,
    body: Result<Json<ApplyBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project: ProjectId = parse_id(&raw_project)?;
    require_in(&p, Cap::MilestoneEdit, project)?;
    let template: TemplateId = parse_id(&raw_template)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let now = state.clock.now();
    crate::scope::check_dates(&[body.start_date])?;
    let start = body.start_date.unwrap_or_else(|| today_ist(now));
    with_user(&state.db, p.user_id, async |c| {
        if db::projects::get_studio(c, project).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        match db::templates::apply_to_project(c, template, project, start).await? {
            ApplyOutcome::Applied(count) => {
                record(
                    c,
                    AuditEntry {
                        actor: Some(p.user_id),
                        preview_of: p.preview_of,
                        action: "template.applied",
                        target_type: "project",
                        target_id: Some(project.as_uuid()),
                        data: json!({ "template": template, "milestones": count }),
                        at: now,
                    },
                )
                .await?;
                Ok(())
            }
            ApplyOutcome::NotFound => Err(ApiError::NotFound),
            ApplyOutcome::ProjectNotEmpty => Err(ApiError::Unprocessable("project_not_empty")),
        }
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, create, remove, apply),
    components(schemas(TemplateItemView, TemplateView, CreateTemplate, Created, ApplyBody))
)]
pub struct Doc;
