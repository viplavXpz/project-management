//! Comment assignment and the assignable people (Plan 4 E2, D27).
//!
//! - `PUT /api/projects/{id}/comments/{cid}/assignee {user_id | null}` (`comment.assign`):
//!   `204`; `422 not_on_project | extra_round_pending | comment_closed | comment_not_sent |
//!   project_archived`. The assignee never appears in client JSON.
//! - `GET /api/projects/{id}/assignable` (`comment.assign` and `people.view_artist_names`):
//!   the studio people comments can be given to. Without the names capability the list would
//!   name artists to someone who may not see them, so it is the uniform `404`.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, put},
};
use db::tx::{with_user, with_user_read_only};
use domain::capability::Cap;
use domain::ids::{CommentId, UserId};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::media::outcome,
    scope::{parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{id}/comments/{cid}/assignee",
            put(set_assignee),
        )
        .route("/api/projects/{id}/assignable", get(assignable))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AssigneeBody {
    /// The studio person to give the comment to; `null` takes it back. The key is required.
    #[serde(deserialize_with = "crate::routes::milestones::nullable")]
    #[schema(required = true)]
    pub user_id: Option<Uuid>,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/comments/{cid}/assignee", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    request_body = AssigneeBody,
    responses((status = 204), (status = 400), (status = 404), (status = 422))
)]
async fn set_assignee(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_c)): Path<(String, String)>,
    body: Result<Json<AssigneeBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::CommentAssign, project)?;
    let comment: CommentId = parse_id(&raw_c)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        outcome(
            db::assignments::assign(
                c,
                project,
                comment,
                body.user_id.map(UserId),
                p.user_id,
                now,
            )
            .await?,
        )
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// A studio person comments can be assigned to.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Assignable {
    pub user_id: Uuid,
    pub name: String,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/assignable", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = Vec<Assignable>), (status = 404))
)]
async fn assignable(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::CommentAssign, project)?;
    require_in(&p, Cap::PeopleViewArtistNames, project)?;
    let today = domain::planning::today_ist(state.clock.now());
    let people = with_user_read_only(&state.db, p.user_id, async |c| {
        let visible: bool =
            sqlx::query_scalar("select exists (select 1 from app.projects where id = $1)")
                .bind(project.as_uuid())
                .fetch_one(&mut *c)
                .await?;
        if !visible {
            return Err(ApiError::NotFound);
        }
        Ok(db::assignments::assignable(c, project, today).await?)
    })
    .await?;
    Ok(Json(
        people
            .into_iter()
            .map(|(id, name)| Assignable {
                user_id: id.as_uuid(),
                name,
            })
            .collect::<Vec<_>>(),
    )
    .into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(set_assignee, assignable),
    components(schemas(AssigneeBody, Assignable))
)]
pub struct Doc;
