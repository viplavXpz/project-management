//! Tasks: the optional split of a milestone (studio only; clients never receive them).
//!
//! - `POST /api/projects/{id}/milestones/{mid}/tasks`, `PATCH|DELETE .../tasks/{tid}`,
//!   `PUT .../tasks/{tid}/status` need `task.edit`; setting or changing the assignee also needs
//!   `task.assign`.
//! - Refusals are `422`: `bad_dates`, `task_outside_milestone`, `invalid_assignee`,
//!   `invalid_name`, `invalid_date`, `milestone_done` (splitting a finished milestone).
//!   A task's dates lie inside its milestone's planned dates (re-checked when they change).
//!   The first task of a milestone takes its status, and a sole whole-milestone assignee.

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{patch, post, put},
};
use chrono::NaiveDate;
use db::audit::{AuditEntry, record};
use db::tasks::{TaskOutcome, TaskPatch};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, TaskId, UserId};
use domain::planning::WorkStatus;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::milestones::{
        AccessConsent, AccessEnds, PersonRef, ask_first, before_access, owned, present,
    },
    scope::{parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/milestones/{mid}/tasks", post(create))
        .route(
            "/api/projects/{id}/milestones/{mid}/tasks/{tid}",
            patch(update).delete(remove),
        )
        .route(
            "/api/projects/{id}/milestones/{mid}/tasks/{tid}/status",
            put(set_status),
        )
}

const NAME_MAX_CHARS: usize = 120;

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TaskView {
    pub id: Uuid,
    pub position: i32,
    pub name: String,
    pub status: WorkStatus,
    pub planned_start: NaiveDate,
    pub planned_end: NaiveDate,
    /// Present only for callers who may see artist names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignee: Option<PersonRef>,
}

/// Every task of the project with its milestone, optionally with assignee names.
pub(crate) async fn task_views(
    c: &mut PgConnection,
    project: ProjectId,
    with_names: bool,
) -> Result<Vec<(MilestoneId, TaskView)>, sqlx::Error> {
    let rows = db::tasks::list_for_project(c, project).await?;
    let names: HashMap<Uuid, String> = if with_names {
        let ids: Vec<Uuid> = rows
            .iter()
            .filter_map(|t| t.assignee_user_id.map(|u| u.as_uuid()))
            .collect();
        db::tasks::display_names(c, &ids).await?
    } else {
        HashMap::new()
    };
    Ok(rows
        .into_iter()
        .map(|t| {
            let assignee = if with_names {
                t.assignee_user_id.and_then(|u| {
                    names.get(&u.as_uuid()).map(|name| PersonRef {
                        user_id: u.as_uuid(),
                        name: name.clone(),
                    })
                })
            } else {
                None
            };
            (
                t.milestone_id,
                TaskView {
                    id: t.id.as_uuid(),
                    position: t.position,
                    name: t.name,
                    status: t.status,
                    planned_start: t.planned_start,
                    planned_end: t.planned_end,
                    assignee,
                },
            )
        })
        .collect())
}

fn clean_name(text: &str) -> Result<String, ApiError> {
    let t = text.trim();
    if t.is_empty() || crate::scope::has_control(t) || t.chars().count() > NAME_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_name"));
    }
    Ok(t.to_string())
}

fn outcome(out: TaskOutcome) -> Result<Option<TaskId>, ApiError> {
    match out {
        TaskOutcome::Created(id) => Ok(Some(id)),
        TaskOutcome::Applied => Ok(None),
        TaskOutcome::NotFound => Err(ApiError::NotFound),
        TaskOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
    }
}

/// A newly named assignee must be someone work can go to today: not deactivated, and not a
/// freelancer whose access ended (review P-3 v2). `invalid_assignee` otherwise.
async fn check_new_assignee(
    c: &mut PgConnection,
    user: Option<Uuid>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), ApiError> {
    let Some(user) = user else { return Ok(()) };
    let today = now.with_timezone(&domain::clock::studio_tz()).date_naive();
    if db::project_people::all_assignable(c, &[user], today).await? {
        Ok(())
    } else {
        Err(ApiError::Unprocessable("invalid_assignee"))
    }
}

/// A task of the milestone in the path (which belongs to the project in the path).
async fn owned_task(
    c: &mut PgConnection,
    project: ProjectId,
    milestone: MilestoneId,
    task: TaskId,
) -> Result<db::tasks::TaskRow, ApiError> {
    owned(c, project, milestone).await?;
    db::tasks::get(c, task)
        .await?
        .filter(|t| t.milestone_id == milestone)
        .ok_or(ApiError::NotFound)
}

fn audit(
    p: &domain::principal::Principal,
    action: &'static str,
    task: Uuid,
    project: ProjectId,
    at: chrono::DateTime<chrono::Utc>,
) -> AuditEntry {
    AuditEntry {
        actor: Some(p.user_id),
        preview_of: p.preview_of,
        action,
        target_type: "task",
        target_id: Some(task),
        data: json!({ "project": project }),
        at,
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateTask {
    pub name: String,
    pub planned_start: NaiveDate,
    pub planned_end: NaiveDate,
    pub assignee_user_id: Option<Uuid>,
    /// The person agreed that splitting the milestone ends the access of the people named by
    /// `409 access_ends` (STUDIO-2).
    #[serde(default)]
    pub accept_access_ends: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CreatedTask {
    pub id: Uuid,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/milestones/{mid}/tasks", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("mid" = uuid::Uuid, Path, description = "Milestone id")),
    request_body = CreateTask,
    responses((status = 201, body = CreatedTask), (status = 404), (status = 409, body = AccessEnds), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_milestone)): Path<(String, String)>,
    body: Result<Json<CreateTask>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::TaskEdit, project)?;
    let milestone: MilestoneId = parse_id(&raw_milestone)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.assignee_user_id.is_some() {
        require_in(&p, Cap::TaskAssign, project)?;
    }
    crate::scope::check_dates(&[Some(body.planned_start), Some(body.planned_end)])?;
    let name = clean_name(&body.name)?;
    let now = state.clock.now();
    let id = with_user(&state.db, p.user_id, async |c| {
        owned(c, project, milestone).await?;
        check_new_assignee(c, body.assignee_user_id, now).await?;
        let before = before_access(c, project).await?;
        let created = outcome(
            db::tasks::create(
                c,
                milestone,
                &name,
                body.planned_start,
                body.planned_end,
                body.assignee_user_id.map(UserId),
                now,
            )
            .await?,
        )?
        .ok_or(ApiError::Internal("task id"))?;
        ask_first(c, project, &before, body.accept_access_ends).await?;
        // QA-6: the values, so whoever is put on it hears (the notifier's AssignedToYou).
        let mut entry = audit(&p, "task.created", created.as_uuid(), project, now);
        entry.data = json!({
            "project": project,
            "after": {
                "start": body.planned_start,
                "end": body.planned_end,
                "assignee": body.assignee_user_id,
            },
        });
        record(c, entry).await?;
        Ok::<_, ApiError>(created)
    })
    .await?;
    Ok((StatusCode::CREATED, Json(CreatedTask { id: id.as_uuid() })).into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateTask {
    #[serde(default, deserialize_with = "crate::routes::milestones::not_null")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "crate::routes::milestones::not_null")]
    pub planned_start: Option<NaiveDate>,
    #[serde(default, deserialize_with = "crate::routes::milestones::not_null")]
    pub planned_end: Option<NaiveDate>,
    /// A person, or `null` to unassign; absent leaves the assignee alone.
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<Uuid>)]
    pub assignee_user_id: Option<Option<Uuid>>,
    /// The person agreed that this ends the access of the people named by `409 access_ends`
    /// (STUDIO-2).
    #[serde(default)]
    pub accept_access_ends: bool,
}

#[utoipa::path(
    patch, path = "/api/projects/{id}/milestones/{mid}/tasks/{tid}", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("mid" = uuid::Uuid, Path, description = "Milestone id"), ("tid" = uuid::Uuid, Path, description = "Task id")),
    request_body = UpdateTask,
    responses((status = 204), (status = 404), (status = 409, body = AccessEnds), (status = 422))
)]
async fn update(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_milestone, raw_task)): Path<(String, String, String)>,
    body: Result<Json<UpdateTask>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::TaskEdit, project)?;
    let milestone: MilestoneId = parse_id(&raw_milestone)?;
    let task: TaskId = parse_id(&raw_task)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.assignee_user_id.is_some() {
        require_in(&p, Cap::TaskAssign, project)?;
    }
    crate::scope::check_dates(&[body.planned_start, body.planned_end])?;
    let name = body.name.as_deref().map(clean_name).transpose()?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let seen_row = owned_task(c, project, milestone, task).await?;
        let seen = seen_row.assignee_user_id;
        let new_assignee = body.assignee_user_id.flatten();
        if new_assignee.map(UserId) != seen {
            check_new_assignee(c, new_assignee, now).await?;
        }
        let patch = TaskPatch {
            name: name.as_deref(),
            planned_start: body.planned_start,
            planned_end: body.planned_end,
            assignee: body.assignee_user_id.map(|a| a.map(UserId)),
        };
        let access = before_access(c, project).await?;
        // The assignee before the change is the one read under the project lock (review S3-3).
        let (out, before) = db::tasks::update_returning(c, task, &patch).await?;
        outcome(out)?;
        if let Some(old) = before
            && body.assignee_user_id.is_some()
            && new_assignee != Some(old.as_uuid())
        {
            db::project_people::release_if_unassigned(c, project, old, p.user_id, now).await?;
        }
        ask_first(c, project, &access, body.accept_access_ends).await?;
        // What changed (before and after), so the notifier can tell the assignee about new work
        // and new dates (Plan 7). The assignee before is the one read under the lock.
        let after = db::tasks::get(c, task).await?;
        let mut entry = audit(&p, "task.updated", task.as_uuid(), project, now);
        if let Some(after) = after {
            entry.data = json!({
                "project": project,
                "before": {
                    "start": seen_row.planned_start,
                    "end": seen_row.planned_end,
                    "assignee": before,
                },
                "after": {
                    "start": after.planned_start,
                    "end": after.planned_end,
                    "assignee": after.assignee_user_id,
                },
            });
        }
        record(c, entry).await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/milestones/{mid}/tasks/{tid}", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("mid" = uuid::Uuid, Path, description = "Milestone id"), ("tid" = uuid::Uuid, Path, description = "Task id"), AccessConsent),
    responses((status = 204), (status = 404), (status = 409, body = AccessEnds))
)]
async fn remove(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_milestone, raw_task)): Path<(String, String, String)>,
    Query(consent): Query<AccessConsent>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::TaskEdit, project)?;
    let milestone: MilestoneId = parse_id(&raw_milestone)?;
    let task: TaskId = parse_id(&raw_task)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        owned_task(c, project, milestone, task).await?;
        let access = before_access(c, project).await?;
        let (out, before) = db::tasks::delete_returning(c, task, now).await?;
        outcome(out)?;
        if let Some(old) = before {
            db::project_people::release_if_unassigned(c, project, old, p.user_id, now).await?;
        }
        ask_first(c, project, &access, consent.accept_access_ends).await?;
        record(c, audit(&p, "task.deleted", task.as_uuid(), project, now)).await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskStatusBody {
    pub status: WorkStatus,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/milestones/{mid}/tasks/{tid}/status", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("mid" = uuid::Uuid, Path, description = "Milestone id"), ("tid" = uuid::Uuid, Path, description = "Task id")),
    request_body = TaskStatusBody,
    responses((status = 204), (status = 404))
)]
async fn set_status(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_milestone, raw_task)): Path<(String, String, String)>,
    body: Result<Json<TaskStatusBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::TaskEdit, project)?;
    let milestone: MilestoneId = parse_id(&raw_milestone)?;
    let task: TaskId = parse_id(&raw_task)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        owned_task(c, project, milestone, task).await?;
        outcome(db::tasks::set_status(c, task, body.status, now).await?)?;
        record(c, audit(&p, "task.status", task.as_uuid(), project, now)).await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(create, update, remove, set_status),
    components(schemas(TaskView, CreateTask, CreatedTask, UpdateTask, TaskStatusBody))
)]
pub struct Doc;
