//! Background jobs for admins (Plan 3, Task 13; D11), `settings.manage` only.
//!
//! - `GET /api/admin/jobs[?status=dead,failed]`: the studio's jobs in those states (default
//!   `dead,failed`), most recently changed first, at most 200. `422 invalid_job_status`.
//! - `POST /api/admin/jobs/{id}/replay`: a `dead` or `failed` job goes back to the queue with
//!   its attempts reset: `204`, audited `job.replayed` with before/after values;
//!   `422 job_not_replayable` for any other state.
//!
//! `last_error` was scrubbed of signed-URL query strings when it was stored.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use db::audit::{AuditEntry, record};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::JobId;
use domain::media::JobKind;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, parse_id, require},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/jobs", get(list))
        .route("/api/admin/jobs/{id}/replay", post(replay))
}

const STATUSES: &[&str] = &[
    "queued",
    "running",
    "succeeded",
    "failed",
    "dead",
    "cancelled",
];
const LIST_LIMIT: i64 = 200;

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct JobsQuery {
    /// Comma-separated statuses (`queued, running, succeeded, failed, dead, cancelled`).
    pub status: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct JobView {
    pub id: Uuid,
    pub kind: JobKind,
    pub status: String,
    pub priority: i16,
    pub attempts: i32,
    pub max_attempts: i32,
    pub run_after: String,
    pub last_error: Option<String>,
    /// For pipeline jobs `{file_id}`.
    #[schema(value_type = Object)]
    pub payload: Value,
    pub created_at: String,
    pub updated_at: String,
    pub finished_at: Option<String>,
}

#[utoipa::path(
    get, path = "/api/admin/jobs", tag = "admin",
    security(("session" = [])),
    params(JobsQuery),
    responses((status = 200, body = Vec<JobView>), (status = 404), (status = 422))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Query(q): Query<JobsQuery>,
) -> Result<Json<Vec<JobView>>, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let wanted: Vec<&str> = match q.status.as_deref().map(str::trim) {
        None | Some("") => vec!["dead", "failed"],
        Some(list) => list.split(',').map(str::trim).collect(),
    };
    if wanted.iter().any(|s| !STATUSES.contains(s)) {
        return Err(ApiError::Unprocessable("invalid_job_status"));
    }
    let rows = with_user(&state.db, p.user_id, async |c| {
        db::jobs::list_for_admin(c, &wanted, LIST_LIMIT).await
    })
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|j| JobView {
                id: j.id.as_uuid(),
                kind: j.kind,
                status: j.status,
                priority: j.priority,
                attempts: j.attempts,
                max_attempts: j.max_attempts,
                run_after: instant(j.run_after),
                last_error: j.last_error,
                payload: j.payload,
                created_at: instant(j.created_at),
                updated_at: instant(j.updated_at),
                finished_at: j.finished_at.map(instant),
            })
            .collect(),
    ))
}

#[utoipa::path(
    post, path = "/api/admin/jobs/{id}/replay", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Job id")),
    responses((status = 204), (status = 404), (status = 422, description = "job_not_replayable"))
)]
async fn replay(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let id: JobId = parse_id(&raw)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let before: Option<(String, i32, String)> =
            sqlx::query_as("select status, attempts, kind from app.jobs where id = $1 for update")
                .bind(id.as_uuid())
                .fetch_optional(&mut *c)
                .await?;
        let Some((status, attempts, kind)) = before else {
            return Err(ApiError::NotFound);
        };
        if !db::jobs::replay(c, id, now).await? {
            return Err(ApiError::Unprocessable("job_not_replayable"));
        }
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "job.replayed",
                target_type: "job",
                target_id: Some(id.as_uuid()),
                data: json!({
                    "kind": kind,
                    "before": { "status": status, "attempts": attempts },
                    "after": { "status": "queued", "attempts": 0 },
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
#[openapi(paths(list, replay), components(schemas(JobView)))]
pub struct Doc;
