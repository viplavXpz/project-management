//! In-app notices (Plan 7 S5, D20): the bell, `/notifications` and `/n/{id}`.
//!
//! - `GET  /api/me/notices?before=&limit=&category=`: the caller's own notices, newest first
//!   (keyset paging; `next` is the id to pass as `before`).
//! - `GET  /api/me/notices/unread`: `{count}`.
//! - `POST /api/me/notices/read {ids?}`: mark these read, or all with `{all: true}`. `204`; any other body is `400`. A preview
//!   session is refused `403 preview_read_only` by the guard.
//! - `GET  /api/notify/link/{id}`: `{href}` when the caller may open the notice's target, else
//!   the identical `404`. The notice is marked read when the caller is its recipient (not in
//!   a preview, which is read-only). Links never sign anyone in.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    routing::{get, post},
};
use db::tx::{with_user, with_user_read_only};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{NoticeId, ProjectId};
use domain::notify::catalogue::{Category, EventKey};
use serde::{Deserialize, Serialize};

use crate::{AppState, error::ApiError, extract::Authed, scope::instant};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/me/notices", get(list))
        .route("/api/me/notices/unread", get(unread))
        .route("/api/me/notices/read", post(mark_read))
        .route("/api/notify/link/{id}", get(link))
}

/// The most a page carries.
pub const MAX_LIMIT: i64 = 100;
pub const DEFAULT_LIMIT: i64 = 30;

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ListQuery {
    /// Page after this notice (the previous answer's `next`).
    pub before: Option<String>,
    /// 1 to 100; default 30.
    pub limit: Option<i64>,
    /// One category key.
    pub category: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NoticeItem {
    pub id: NoticeId,
    pub event: EventKey,
    /// Absent only for the test message.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<Category>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<ProjectId>,
    pub title: String,
    pub body: String,
    /// Notices with the same key are shown as one group on `/notifications`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch_key: Option<String>,
    pub created_at: String,
    pub read: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NoticePage {
    pub items: Vec<NoticeItem>,
    /// Pass as `before` for the next page; absent on the last page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<NoticeId>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UnreadCount {
    pub count: i64,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ReadBody {
    /// Notices to mark read.
    pub ids: Option<Vec<NoticeId>>,
    /// `true` marks every notice read. Required for "all": an empty or unrecognised body used
    /// to mark them all (FUZZ-5).
    pub all: Option<bool>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct LinkTarget {
    /// An app path, always starting with `/`.
    pub href: String,
}

/// The caller's notices.
#[utoipa::path(
    get, path = "/api/me/notices", tag = "notices", security(("session" = [])),
    params(ListQuery),
    responses((status = 200, body = NoticePage), (status = 400, description = "invalid_request"))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Query(q): Query<ListQuery>,
) -> Result<Json<NoticePage>, ApiError> {
    let before = match q.before.as_deref() {
        None => None,
        Some(s) => Some(NoticeId(
            s.parse::<uuid::Uuid>()
                .map_err(|_| ApiError::InvalidRequest)?,
        )),
    };
    let category = match q.category.as_deref() {
        None | Some("") => None,
        Some(s) => Some(Category::parse(s).ok_or(ApiError::InvalidRequest)?),
    };
    let limit = q.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let mut rows = with_user_read_only(&state.db, p.user_id, async |c| {
        db::notices::page(c, before, limit + 1, category, p.preview_of.is_some()).await
    })
    .await?;
    let next = if rows.len() as i64 > limit {
        rows.truncate(limit as usize);
        rows.last().map(|n| n.id)
    } else {
        None
    };
    let items = rows
        .into_iter()
        .map(|n| NoticeItem {
            id: n.id,
            event: n.event,
            category: n.category,
            project_id: n.project,
            title: n.title,
            body: n.body,
            batch_key: n.batch_key,
            created_at: instant(n.created_at),
            read: n.read_at.is_some(),
        })
        .collect();
    Ok(Json(NoticePage { items, next }))
}

/// How many of the caller's notices are unread.
#[utoipa::path(
    get, path = "/api/me/notices/unread", tag = "notices", security(("session" = [])),
    responses((status = 200, body = UnreadCount))
)]
async fn unread(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<UnreadCount>, ApiError> {
    let count = with_user_read_only(&state.db, p.user_id, async |c| {
        db::notices::unread_count(c, p.preview_of.is_some()).await
    })
    .await?;
    Ok(Json(UnreadCount { count }))
}

/// Mark notices read.
#[utoipa::path(
    post, path = "/api/me/notices/read", tag = "notices", security(("session" = [])),
    request_body = ReadBody,
    responses((status = 204), (status = 403, description = "preview_read_only"))
)]
async fn mark_read(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<ReadBody>, axum::extract::rejection::JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let ids = match (body.all, body.ids) {
        (Some(true), None) => None,
        (None | Some(false), Some(ids)) => Some(ids),
        _ => return Err(ApiError::InvalidRequest),
    };
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        db::notices::mark_read(c, ids.as_deref(), now).await
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Where a notice leads, when the caller may open it.
#[utoipa::path(
    get, path = "/api/notify/link/{id}", tag = "notices", security(("session" = [])),
    params(("id" = String, Path, description = "Notice id")),
    responses((status = 200, body = LinkTarget), (status = 404, description = "not_found"))
)]
async fn link(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(id): Path<String>,
) -> Result<Json<LinkTarget>, ApiError> {
    let id: NoticeId = crate::scope::parse_id(&id)?;
    let now = state.clock.now();
    // A preview session is read-only: it follows the link but marks nothing read.
    let preview = p.preview_of.is_some();
    let found = with_user(&state.db, p.user_id, async |c| {
        let Some(t) = db::notices::link_target(c, id).await? else {
            return Ok(None);
        };
        // S-7: only a path of this site ("/\host" is another site to a browser).
        let app_path =
            t.path.starts_with('/') && !t.path.starts_with("//") && !t.path.contains('\\');
        // S-6: another person's notice only for someone on the same side who can open the
        // project; a personal target (test message, digest) belongs to its recipient alone.
        let allowed = app_path
            && match t.project {
                Some(project) => {
                    (t.mine || t.same_side) && can(&p, Cap::ProjectView, Some(project))
                }
                None => t.mine,
            };
        if !allowed {
            return Ok(None);
        }
        if t.mine && !preview {
            db::notices::mark_read(c, Some(&[id]), now).await?;
        }
        Ok::<_, sqlx::Error>(Some(t.path))
    })
    .await?;
    found
        .map(|href| Json(LinkTarget { href }))
        .ok_or(ApiError::NotFound)
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, unread, mark_read, link),
    components(schemas(NoticeItem, NoticePage, UnreadCount, ReadBody, LinkTarget))
)]
pub struct Doc;
