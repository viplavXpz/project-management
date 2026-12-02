//! The My work feed, `GET /api/me/fixes` (Plan 4 E2; the Plan 5 contract).
//!
//! The caller's own open, in-progress and reopened comments, with a deep link into the
//! review page. Studio only; a client gets the uniform `404`.

use axum::{
    Json, Router,
    extract::State,
    response::{IntoResponse, Response},
    routing::get,
};
use db::assignments::FixRow;
use db::tx::with_user_read_only;
use domain::principal::Side;
use domain::review::CommentStatus;
use serde::Serialize;
use uuid::Uuid;

use crate::{AppState, error::ApiError, extract::Authed, scope::instant};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/me/fixes", get(list))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Fix {
    pub comment_id: Uuid,
    pub project_id: Uuid,
    pub project_name: String,
    pub milestone_name: String,
    pub version_id: Uuid,
    pub item_id: Uuid,
    pub file_id: Uuid,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<i32>,
    pub status: CommentStatus,
    /// The video frame, when the comment is on one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<chrono::NaiveDate>,
    pub assigned_at: String,
    /// Marked done: made, waiting for the next version.
    pub done: bool,
    /// The client people who disagree with it.
    pub disputed_by: Vec<String>,
    /// `/projects/{p}/versions/{v}?item={file}&comment={id}`.
    pub link: String,
}

fn view(r: FixRow) -> Fix {
    Fix {
        link: format!(
            "/projects/{}/versions/{}?item={}&comment={}",
            r.project_id.as_uuid(),
            r.version_id.as_uuid(),
            r.file_id,
            r.comment_id.as_uuid()
        ),
        comment_id: r.comment_id.as_uuid(),
        project_id: r.project_id.as_uuid(),
        project_name: r.project_name,
        milestone_name: r.milestone_name,
        version_id: r.version_id.as_uuid(),
        item_id: r.item_id.as_uuid(),
        file_id: r.file_id,
        number: r.number,
        status: r.status,
        frame: r.frame,
        due: r.due,
        assigned_at: instant(r.assigned_at),
        done: r.done,
        disputed_by: r.disputed_by,
    }
}

#[utoipa::path(
    get, path = "/api/me/fixes", tag = "review",
    security(("session" = [])),
    responses((status = 200, body = Vec<Fix>), (status = 404))
)]
async fn list(State(state): State<AppState>, Authed(p): Authed) -> Result<Response, ApiError> {
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    let rows = with_user_read_only(&state.db, p.user_id, async |c| {
        Ok::<_, ApiError>(db::assignments::fixes_for(c, p.user_id).await?)
    })
    .await?;
    Ok(Json(rows.into_iter().map(view).collect::<Vec<_>>()).into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(list), components(schemas(Fix)))]
pub struct Doc;
