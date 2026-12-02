//! The studio feedback board (Plan 4 E2).
//!
//! `GET /api/projects/{id}/feedback?milestone=&round=&status=&assignee=&item=`
//! (`version.view_internal`, studio only): the project's sent comments as studio users read
//! them (never a client draft: row-level security), the rounds, and the open extra-round
//! requests the studio decides. A client, a client preview and an unknown project all get the
//! same `404`; a filter that is not an id or a status is `400`.

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::QueryRejection},
    response::{IntoResponse, Response},
    routing::get,
};
use db::comments::StudioFilter;
use db::tx::with_user_read_only;
use domain::approval::RequestKind;
use domain::capability::Cap;
use domain::ids::{MilestoneId, RoundId, UserId, VersionItemId};
use domain::principal::Side;
use domain::review::CommentStatus;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::{
        comments::{CommentStudio, studio_view},
        history::StudioNames,
        requests::{RequestStudio, studio_request},
        rounds::{RoundStudio, studio_round},
    },
    scope::{parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/feedback", get(board))
}

#[derive(Debug, Deserialize)]
pub struct BoardQuery {
    pub milestone: Option<Uuid>,
    pub round: Option<Uuid>,
    pub status: Option<String>,
    pub assignee: Option<Uuid>,
    pub item: Option<Uuid>,
}

/// The board: what the studio works from.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FeedbackBoard {
    pub comments: Vec<CommentStudio>,
    pub rounds: Vec<RoundStudio>,
    /// Open extra-round requests (a Lead accepts or declines them).
    pub requests: Vec<RequestStudio>,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/feedback", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("milestone" = Option<uuid::Uuid>, Query, description = "Only this milestone"),
           ("round" = Option<uuid::Uuid>, Query, description = "Only this round"),
           ("status" = Option<String>, Query, description = "Only this status"),
           ("assignee" = Option<uuid::Uuid>, Query, description = "Only this person's comments"),
           ("item" = Option<uuid::Uuid>, Query, description = "Only this version item")),
    responses((status = 200, body = FeedbackBoard), (status = 400), (status = 404))
)]
async fn board(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    query: Result<Query<BoardQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::VersionViewInternal, project)?;
    let Ok(Query(q)) = query else {
        return Err(ApiError::InvalidRequest);
    };
    let status = match q.status.as_deref() {
        None => None,
        Some(s) => Some(CommentStatus::parse(s).ok_or(ApiError::InvalidRequest)?),
    };
    let filter = StudioFilter {
        milestone: q.milestone.map(MilestoneId),
        version: None,
        round: q.round.map(RoundId),
        status,
        assignee: q.assignee.map(UserId),
        item: q.item.map(VersionItemId),
    };
    let body = with_user_read_only(&state.db, p.user_id, async |c| {
        let visible: bool =
            sqlx::query_scalar("select exists (select 1 from app.projects where id = $1)")
                .bind(project.as_uuid())
                .fetch_one(&mut *c)
                .await?;
        if !visible {
            return Err(ApiError::NotFound);
        }
        let rows = db::comments::list_studio(c, project, &filter).await?;
        let mut rounds = db::rounds::list(c, project).await?;
        if let Some(m) = filter.milestone {
            rounds.retain(|r| r.milestone_id == m);
        }
        let requests = db::approval_requests::list_open(c, project)
            .await?
            .into_iter()
            .filter(|r| r.kind == RequestKind::ExtraRound)
            .collect::<Vec<_>>();
        let mut people: Vec<UserId> = rounds
            .iter()
            .filter(|r| r.sent_by_side == Side::Studio)
            .map(|r| r.sent_by)
            .chain(
                rounds
                    .iter()
                    .filter_map(|r| r.on_behalf.as_ref().map(|o| o.recorded_by)),
            )
            .collect();
        people.extend(rows.iter().flat_map(|r| {
            [
                Some(r.author.id),
                r.logged_by.as_ref().map(|a| a.id),
                r.assignee,
                r.done.map(|(by, _)| by),
            ]
            .into_iter()
            .flatten()
        }));
        let names = StudioNames::load(c, &p, project, people).await?;
        Ok::<_, ApiError>(FeedbackBoard {
            comments: rows
                .into_iter()
                .map(|r| studio_view(r, &names, p.user_id))
                .collect(),
            rounds: rounds
                .into_iter()
                .map(|r| studio_round(r, &names))
                .collect(),
            requests: requests.into_iter().map(studio_request).collect(),
        })
    })
    .await?;
    Ok(Json(body).into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(board), components(schemas(FeedbackBoard)))]
pub struct Doc;
