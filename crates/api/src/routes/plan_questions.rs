//! A client's question about the plan they were sent (UX redesign S3, critique M9). The plan stays
//! as it was sent; the studio hears it and decides.
//!
//! - `POST /api/projects/{id}/plan/question {text}` (a client member with `project.view`):
//!   `201 {id, version}`. 1 to 500 characters, no control characters (`422 text_required |
//!   text_too_long | bad_characters`), at most three per person and plan version
//!   (`422 too_many_questions`), only while a plan waits for the client (`409 not_sent`).
//! - `GET /api/projects/{id}/plan/questions`: the open ones, oldest first, for the project's client
//!   members and for studio people with `plan.send`.
//! - `POST /api/projects/{id}/plan/questions/{qid}/answered` (`plan.send`): `204`, also when it was
//!   closed before.
//!
//! The audit entries carry ids, never the text.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use db::audit::{AuditEntry, record};
use db::plan_questions::{self, AskOutcome};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::ProjectId;
use domain::principal::{Principal, Side};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{bad_multiline, instant, load_in_project, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/plan/question", post(ask))
        .route("/api/projects/{id}/plan/questions", get(list))
        .route(
            "/api/projects/{id}/plan/questions/{qid}/answered",
            post(answered),
        )
}

const TEXT_MAX_CHARS: usize = 500;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AskBody {
    pub text: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AskedQuestion {
    pub id: Uuid,
    /// The plan version the question is about.
    pub version: i32,
}

/// An open question about the plan.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PlanQuestionView {
    pub id: Uuid,
    pub version: i32,
    pub text: String,
    /// The client person who asked.
    pub asked_by: String,
    /// The caller asked it.
    pub mine: bool,
    pub asked_at: String,
}

fn audit(
    p: &Principal,
    action: &'static str,
    project: ProjectId,
    question: Uuid,
    at: chrono::DateTime<chrono::Utc>,
) -> AuditEntry {
    AuditEntry {
        actor: Some(p.user_id),
        preview_of: p.preview_of,
        action,
        target_type: "project",
        target_id: Some(project.as_uuid()),
        data: json!({ "project": project, "question": question }),
        at,
    }
}

#[utoipa::path(
    post, path = "/api/projects/{id}/plan/question", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = AskBody,
    responses((status = 201, body = AskedQuestion), (status = 404), (status = 409, description = "not_sent"), (status = 422))
)]
async fn ask(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<AskBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    if p.side != Side::Client {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::ProjectView, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let text = domain::text::normalise_newlines(&body.text);
    let text = text.trim();
    if text.is_empty() {
        return Err(ApiError::Unprocessable("text_required"));
    }
    if text.chars().count() > TEXT_MAX_CHARS {
        return Err(ApiError::Unprocessable("text_too_long"));
    }
    if bad_multiline(text) {
        return Err(ApiError::Unprocessable("bad_characters"));
    }
    let now = state.clock.now();
    let asked = with_user(&state.db, p.user_id, async |c| {
        match plan_questions::ask(c, project, text, now).await? {
            AskOutcome::Asked { id, version, at } => {
                record(c, audit(&p, "plan.question_asked", project, id, at)).await?;
                Ok(AskedQuestion { id, version })
            }
            AskOutcome::Refused("not_sent") => Err(ApiError::Conflict("not_sent")),
            AskOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
            AskOutcome::NotFound => Err(ApiError::NotFound),
        }
    })
    .await?;
    Ok((StatusCode::CREATED, Json(asked)).into_response())
}

#[utoipa::path(
    get, path = "/api/projects/{id}/plan/questions", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = Vec<PlanQuestionView>), (status = 404))
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<Vec<PlanQuestionView>>, ApiError> {
    let project = parse_project_id(&raw)?;
    let cap = match p.side {
        Side::Studio => Cap::PlanSend,
        Side::Client => Cap::ProjectView,
    };
    let rows = load_in_project(&state, &p, project, cap, async |c| {
        plan_questions::open_plan_questions(c, &[project])
            .await
            .map(Some)
    })
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|q| PlanQuestionView {
                id: q.id,
                version: q.version,
                text: q.body,
                asked_by: q.asked_by_name,
                mine: q.asked_by == p.user_id.as_uuid(),
                asked_at: instant(q.asked_at),
            })
            .collect(),
    ))
}

#[utoipa::path(
    post, path = "/api/projects/{id}/plan/questions/{qid}/answered", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("qid" = uuid::Uuid, Path, description = "Question id")),
    responses((status = 204), (status = 404), (status = 422))
)]
async fn answered(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw, raw_q)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::PlanSend, project)?;
    let question: Uuid = raw_q.parse().map_err(|_| ApiError::NotFound)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let changed = plan_questions::mark_answered(c, project, question, p.user_id, now)
            .await?
            .ok_or(ApiError::NotFound)?;
        if changed {
            record(
                c,
                audit(&p, "plan.question_answered", project, question, now),
            )
            .await?;
        }
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(ask, list, answered),
    components(schemas(AskBody, AskedQuestion, PlanQuestionView))
)]
pub struct Doc;
