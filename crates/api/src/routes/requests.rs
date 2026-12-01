//! Open requests of both kinds and extra-round decisions (Plan 4 B2; D6, D7).
//!
//! - `GET /api/projects/{id}/requests` (`project.view`): every open request (date changes the
//!   client decides, extra rounds the studio decides), oldest first. Clients get
//!   [`RequestClient`] (a label and the deciding side); the studio [`RequestStudio`] adds the
//!   round of an extra round.
//! - `POST /api/projects/{id}/requests/{rqid}/decide {decision: "approve"|"decline", note?}`
//!   (`extra_round.decide`): `204`; `409 already_decided`; `422 note_required | note_too_long`.
//!   Extra rounds only: date changes keep their own routes.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use db::approval_requests::{DecideOutcome, OpenRequest};
use db::tx::with_user;
use domain::approval::{Decision, RequestKind};
use domain::capability::Cap;
use domain::ids::ApprovalRequestId;
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/requests", get(list))
        .route("/api/projects/{id}/requests/{rqid}/decide", post(decide))
}

/// An open request as clients read it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RequestClient {
    pub id: Uuid,
    pub kind: RequestKind,
    /// `client` (date changes) or `studio` (extra rounds).
    pub decider_side: String,
    pub requested_at: String,
    pub label: String,
}

/// An open request as studio users read it.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RequestStudio {
    pub id: Uuid,
    pub kind: RequestKind,
    pub decider_side: String,
    pub requested_at: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub round_number: Option<i32>,
}

#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum RequestsDoc {
    Studio(Vec<RequestStudio>),
    Client(Vec<RequestClient>),
}

fn side(s: Side) -> String {
    match s {
        Side::Client => "client",
        Side::Studio => "studio",
    }
    .into()
}

#[utoipa::path(
    get, path = "/api/projects/{id}/requests", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = RequestsDoc), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::ProjectView, project)?;
    let rows: Vec<OpenRequest> = with_user(&state.db, p.user_id, async |c| {
        let visible: bool =
            sqlx::query_scalar("select exists (select 1 from app.projects where id = $1)")
                .bind(project.as_uuid())
                .fetch_one(&mut *c)
                .await?;
        if !visible {
            return Err(ApiError::NotFound);
        }
        Ok(db::approval_requests::list_open(c, project).await?)
    })
    .await?;
    Ok(match p.side {
        Side::Client => Json(
            rows.into_iter()
                .map(|r| RequestClient {
                    id: r.id,
                    kind: r.kind,
                    decider_side: side(r.decider),
                    requested_at: instant(r.requested_at),
                    label: r.label,
                })
                .collect::<Vec<_>>(),
        )
        .into_response(),
        Side::Studio => Json(
            rows.into_iter()
                .map(|r| RequestStudio {
                    id: r.id,
                    kind: r.kind,
                    decider_side: side(r.decider),
                    requested_at: instant(r.requested_at),
                    label: r.label,
                    round_id: r.round_id.map(|r| r.as_uuid()),
                    round_number: r.round_number,
                })
                .collect::<Vec<_>>(),
        )
        .into_response(),
    })
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ExtraRoundDecideBody {
    pub decision: Decision,
    /// Required to decline (the client reads it); 1–500 characters.
    #[serde(default)]
    pub note: Option<String>,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/requests/{rqid}/decide", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("rqid" = uuid::Uuid, Path, description = "Request id")),
    request_body = ExtraRoundDecideBody,
    responses((status = 204), (status = 400), (status = 404), (status = 409), (status = 422))
)]
async fn decide(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_q)): Path<(String, String)>,
    body: Result<Json<ExtraRoundDecideBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    let request: ApprovalRequestId = parse_id(&raw_q)?;
    require_in(&p, Cap::ExtraRoundDecide, project)?;
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let now = state.clock.now();
    with_user(
        &state.db,
        p.user_id,
        async |c| match db::approval_requests::decide_extra(
            c,
            project,
            request,
            body.decision,
            body.note.as_deref(),
            p.user_id,
            now,
        )
        .await?
        {
            DecideOutcome::Approved | DecideOutcome::Declined => Ok(()),
            DecideOutcome::Refused("already_decided") => Err(ApiError::Conflict("already_decided")),
            DecideOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
            DecideOutcome::NotFound => Err(ApiError::NotFound),
        },
    )
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, decide),
    components(schemas(RequestClient, RequestStudio, RequestsDoc, ExtraRoundDecideBody))
)]
pub struct Doc;
