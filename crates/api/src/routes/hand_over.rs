//! Pass on (the team runs itself, slice 2). Studio only; nothing of it reaches a client.
//!
//! - `GET /api/projects/{id}/colleagues?for=hand_over|qc`: who work can be passed on to, the
//!   suggested ones first. With `for=qc` (and `version`, whose makers are left out) who can be
//!   asked to check, the last checker of the project first. How busy someone is comes from every project, as a count of days and
//!   the first free one: never which project or what work.
//! - `POST /api/projects/{id}/hand-over {comment_ids, to, reason?}` (the holder of all of them, or
//!   `comment.assign`): `{moved}`; `422 project_archived | comment_closed | extra_round_pending |
//!   not_available | not_yours_anymore`. Undo is the same call back to the first person, within 30
//!   seconds.

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection, rejection::QueryRejection},
    routing::{get, post},
};
use chrono::NaiveDate;
use db::tx::{with_user, with_user_read_only};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{CommentId, ProjectId, UserId, VersionId};
use domain::principal::Principal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::media::outcome,
    scope::{parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/colleagues", get(colleagues))
        .route("/api/projects/{id}/hand-over", post(hand_over))
}

/// What the picker is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PickFor {
    HandOver,
    Qc,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
#[serde(deny_unknown_fields)]
pub struct ColleaguesQuery {
    /// What the picker is for. `qc` lists only people who can open a draft and comment on it.
    #[serde(rename = "for")]
    #[param(rename = "for")]
    pub pick_for: PickFor,
    /// For `qc`: the version to check. Its creator and everybody who uploaded one of its files are
    /// left out.
    pub version: Option<Uuid>,
}

/// Someone work can be passed on to.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Colleague {
    pub user_id: Uuid,
    pub name: String,
    pub freelancer: bool,
    /// On the project already. Anyone else gets access with the work, and loses it with the last
    /// of it.
    pub on_project: bool,
    /// The first of the next 5 working days from which nothing is booked; `null` when busy to the
    /// end of them.
    pub free_from: Option<NaiveDate>,
    /// On how many of the next 5 working days something is booked (0 to 5).
    pub busy_days: u8,
    /// Free today or from the next working day; for `qc` also who checked last.
    pub suggested: bool,
    /// For `qc`: of these people, the last one asked to check on this project.
    pub checked_last: bool,
    /// UX 10.1: the name of their role ("Artist").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_name: Option<String>,
    /// UX 10.1: a freelancer's last day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_ends_on: Option<NaiveDate>,
}

/// Who can have comments to fix, or give them out.
fn may_have_comments(p: &Principal, project: ProjectId) -> bool {
    can(p, Cap::CommentAssign, Some(project)) || can(p, Cap::CommentResolveOwn, Some(project))
}

#[utoipa::path(
    get, path = "/api/projects/{id}/colleagues", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ColleaguesQuery),
    responses((status = 200, body = Vec<Colleague>), (status = 400), (status = 404))
)]
async fn colleagues(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    query: Result<Query<ColleaguesQuery>, QueryRejection>,
) -> Result<Json<Vec<Colleague>>, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::PeopleViewArtistNames, project)?;
    if !may_have_comments(&p, project) && !can(&p, Cap::VersionUpload, Some(project)) {
        return Err(ApiError::NotFound);
    }
    let today = domain::planning::today_ist(state.clock.now());
    // Read after the caller is known to see the project: the picker's own answer is a 404 then.
    let asked = query.map(|Query(q)| q);
    let people = with_user_read_only(&state.db, p.user_id, async |c| {
        let visible: bool =
            sqlx::query_scalar("select exists (select 1 from app.projects where id = $1)")
                .bind(project.as_uuid())
                .fetch_one(&mut *c)
                .await?;
        if !visible {
            return Err(ApiError::NotFound);
        }
        let asked = asked.map_err(|_| ApiError::InvalidRequest)?;
        match asked.pick_for {
            PickFor::HandOver => Ok(db::hand_over::colleagues(c, project, today)
                .await?
                .into_iter()
                .map(|c| (c, false))
                .collect::<Vec<_>>()),
            PickFor::Qc => {
                let version = asked.version.map(VersionId);
                let people = db::qc::colleagues(c, project, version, today)
                    .await?
                    .ok_or(ApiError::NotFound)?;
                Ok(people
                    .into_iter()
                    .map(|c| (c.person, c.checked_last))
                    .collect())
            }
        }
    })
    .await?;
    Ok(Json(
        people
            .into_iter()
            .map(|(c, checked_last)| Colleague {
                checked_last,
                user_id: c.user_id.as_uuid(),
                name: c.name,
                freelancer: c.freelancer,
                on_project: c.on_project,
                free_from: c.free_from,
                busy_days: c.busy_days,
                suggested: c.suggested,
                role_name: c.role_name,
                access_ends_on: c.access_ends_on,
            })
            .collect(),
    ))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HandOverBody {
    /// 1-50 comments, all or nothing.
    pub comment_ids: Vec<Uuid>,
    pub to: Uuid,
    /// Up to 300 characters, for the studio only.
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct HandOverAnswer {
    /// How many changed hands (one that person had already is not counted).
    pub moved: u32,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/hand-over", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = HandOverBody,
    responses((status = 200, body = HandOverAnswer), (status = 400), (status = 404), (status = 422))
)]
async fn hand_over(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<HandOverBody>, JsonRejection>,
) -> Result<Json<HandOverAnswer>, ApiError> {
    let project = parse_project_id(&raw)?;
    if !may_have_comments(&p, project) {
        return Err(ApiError::NotFound);
    }
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.comment_ids.is_empty() {
        return Err(ApiError::Unprocessable("nothing_to_assign"));
    }
    if body.comment_ids.len() > db::hand_over::MAX_COMMENTS {
        return Err(ApiError::Unprocessable("too_many_items"));
    }
    let reason = body
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty());
    if reason.is_some_and(|r| r.chars().count() > db::hand_over::MAX_REASON_CHARS) {
        return Err(ApiError::Unprocessable("reason_too_long"));
    }
    let comments: Vec<CommentId> = body.comment_ids.into_iter().map(CommentId).collect();
    let moved = with_user(&state.db, p.user_id, async |c| {
        outcome(
            db::hand_over::hand_over(
                c,
                project,
                &comments,
                UserId(body.to),
                reason,
                p.user_id,
                can(&p, Cap::CommentAssign, Some(project)),
                now,
            )
            .await?,
        )
    })
    .await?;
    Ok(Json(HandOverAnswer { moved }))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(colleagues, hand_over),
    components(schemas(PickFor, Colleague, HandOverBody, HandOverAnswer))
)]
pub struct Doc;
