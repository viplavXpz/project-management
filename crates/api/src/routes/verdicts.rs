//! The client's checks of addressed comments (Plan 4 B2; D16).
//!
//! - `PUT /api/projects/{id}/comments/{cid}/verdict {verified}` (client, `comment.create`):
//!   "Looks good" (or taking it back) on an addressed comment of the current review; a draft
//!   mark, applied at the next send or approval. `204`; `422 not_addressed |
//!   not_current_review | review_approved | project_archived`.
//! - `POST /api/projects/{id}/comments/{cid}/reopen {item_id, body, anchor}` (client,
//!   `comment.create`): "Still needs work": a draft on the same slot of the current version,
//!   reopening the original at send. `201 {id}`; `422` as above plus `item_not_in_version`,
//!   `too_many_comments` and the body and anchor codes.
//!
//! The anchor is `{kind: "whole"|"point"|"rect"|"pin", x?, y?, w?, h?, frame?, range?: [in,
//! out], pin?}`; the frame rate is never taken from the browser (D11).

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{post, put},
};
use db::tx::with_user;
use db::verdicts::ReopenInput;
use domain::capability::Cap;
use domain::ids::{CommentId, ProjectId, VersionItemId};
use domain::principal::Side;
use domain::review::{AnchorInput, AnchorKind, Mark, Norm, NormRect, Pin};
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
        .route("/api/projects/{id}/comments/{cid}/verdict", put(verdict))
        .route("/api/projects/{id}/comments/{cid}/reopen", post(reopen))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct VerdictBody {
    pub verified: bool,
}

fn client_ids(
    p: &domain::principal::Principal,
    raw: &str,
    raw_c: &str,
) -> Result<(ProjectId, CommentId), ApiError> {
    let project = parse_project_id(raw)?;
    let comment: CommentId = parse_id(raw_c)?;
    if p.side != Side::Client {
        return Err(ApiError::NotFound);
    }
    require_in(p, Cap::CommentCreate, project)?;
    Ok((project, comment))
}

#[utoipa::path(
    put, path = "/api/projects/{id}/comments/{cid}/verdict", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("cid" = uuid::Uuid, Path, description = "Comment id")),
    request_body = VerdictBody,
    responses((status = 204), (status = 400), (status = 404), (status = 422))
)]
async fn verdict(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_c)): Path<(String, String)>,
    body: Result<Json<VerdictBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project, comment) = client_ids(&p, &raw, &raw_c)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        outcome(
            db::verdicts::set_verdict(c, project, comment, p.user_id, body.verified, now).await?,
        )
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// An anchor as the browser sends it (D11). No frame rate: the server copies it from the file.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct ReopenAnchorBody {
    pub kind: AnchorKind,
    #[serde(default)]
    pub x: Option<f64>,
    #[serde(default)]
    pub y: Option<f64>,
    #[serde(default)]
    pub w: Option<f64>,
    #[serde(default)]
    pub h: Option<f64>,
    #[serde(default)]
    pub frame: Option<u64>,
    /// `[in, out]`, both inclusive.
    #[serde(default)]
    pub range: Option<[u64; 2]>,
    #[serde(default)]
    pub pin: Option<Pin>,
}

impl ReopenAnchorBody {
    /// The anchor input, or `422 bad_anchor` for a kind without its fields.
    pub fn input(&self) -> Result<AnchorInput, ApiError> {
        let bad = ApiError::Unprocessable("bad_anchor");
        let mark = match self.kind {
            AnchorKind::Whole => Mark::Whole,
            AnchorKind::Point => match (self.x, self.y) {
                (Some(x), Some(y)) => Mark::Point(Norm { x, y }),
                _ => return Err(bad),
            },
            AnchorKind::Rect => match (self.x, self.y, self.w, self.h) {
                (Some(x), Some(y), Some(w), Some(h)) => Mark::Rect(NormRect { x, y, w, h }),
                _ => return Err(bad),
            },
            AnchorKind::Pin => match &self.pin {
                Some(p) => Mark::Pin(p.clone()),
                None => return Err(bad),
            },
        };
        Ok(AnchorInput {
            mark,
            frame: self.frame,
            range: self.range.map(|[a, b]| (a, b)),
        })
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ReopenBody {
    pub item_id: Uuid,
    /// What is still missing. May be empty or absent ("Not yet"): the studio then reads "no text".
    #[serde(default)]
    pub body: String,
    pub anchor: ReopenAnchorBody,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReopenedDraft {
    pub id: Uuid,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/comments/{cid}/reopen", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("cid" = uuid::Uuid, Path, description = "The addressed comment")),
    request_body = ReopenBody,
    responses((status = 201, body = ReopenedDraft), (status = 400), (status = 404), (status = 422))
)]
async fn reopen(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_c)): Path<(String, String)>,
    body: Result<Json<ReopenBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project, original) = client_ids(&p, &raw, &raw_c)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let input = ReopenInput {
        item: VersionItemId(body.item_id),
        body: body.body,
        anchor: body.anchor.input()?,
    };
    let now = state.clock.now();
    let id = with_user(&state.db, p.user_id, async |c| {
        outcome(db::verdicts::reopen(c, project, original, p.user_id, &input, now).await?)
    })
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(ReopenedDraft { id: id.as_uuid() }),
    )
        .into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(verdict, reopen),
    components(schemas(VerdictBody, ReopenAnchorBody, ReopenBody, ReopenedDraft))
)]
pub struct Doc;
