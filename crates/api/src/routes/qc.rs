//! QC by a colleague (the team runs itself, slice 3). Studio only; nothing of it reaches a client.
//!
//! - `POST /api/projects/{id}/versions/{vid}/qc {checker, look_at?}`: `201` with the request. On a
//!   draft of the caller's own (`version.upload`, and they created it or uploaded one of its files)
//!   or any draft (`version.share`). `422 project_archived | version_frozen | empty_version |
//!   files_not_ready | qc_open | own_work | not_available | look_at_too_long`.
//! - `POST .../qc/{qid}/answer {passed}`: the checker alone. `422 comment_needed` ("needs work" wants
//!   a studio comment of theirs on the version since they were asked) `| qc_changed |
//!   project_archived | files_not_ready` (a file is being made again). The same answer again changes nothing.
//! - `POST .../qc/{qid}/withdraw`: whoever may ask. `422 qc_changed | project_archived`.
//!
//! Who can be asked: `GET /api/projects/{id}/colleagues?for=qc&version=`. The version itself says
//! where its request stands (`qc`), and My work lists what waits for the caller (`checks`).

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use db::qc::{Powers, QcRow};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{ProjectId, QcRequestId, UserId, VersionId};
use domain::principal::{Principal, Side};
use domain::qc::QcState;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::media::outcome,
    scope::{bad_multiline, instant, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/versions/{vid}/qc", post(ask))
        .route(
            "/api/projects/{id}/versions/{vid}/qc/{qid}/answer",
            post(answer),
        )
        .route(
            "/api/projects/{id}/versions/{vid}/qc/{qid}/withdraw",
            post(withdraw),
        )
}

/// A QC request as the studio sees it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct QcView {
    pub id: Uuid,
    /// `withdrawn` and `reset` both mean: not checked.
    pub state: QcState,
    /// The names with `people.view_artist_names`, otherwise `"Studio"`.
    pub checker: String,
    /// The caller is the checker, and answers it while it is `asked`.
    pub checker_is_me: bool,
    pub asked_by: String,
    pub asked_at: String,
    /// When it was answered, or ended without an answer.
    pub answered_at: Option<String>,
    /// What to look at, if the asker said so.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub look_at: Option<String>,
}

impl QcView {
    /// `names` holds the two people when the caller may know them.
    pub(crate) fn of(q: &QcRow, names: &HashMap<Uuid, String>, me: UserId) -> Self {
        let name = |who: UserId| {
            names
                .get(&who.as_uuid())
                .cloned()
                .unwrap_or_else(|| "Studio".to_string())
        };
        QcView {
            id: q.id.as_uuid(),
            state: q.state,
            checker: name(q.checker),
            checker_is_me: q.checker == me,
            asked_by: name(q.asked_by),
            asked_at: instant(q.asked_at),
            answered_at: q.answered_at.map(instant),
            look_at: q.look_at.clone(),
        }
    }
}

async fn view(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    q: &QcRow,
) -> Result<QcView, ApiError> {
    let names = if can(p, Cap::PeopleViewArtistNames, Some(project)) {
        db::tasks::display_names(c, &[q.asked_by.as_uuid(), q.checker.as_uuid()]).await?
    } else {
        HashMap::new()
    };
    Ok(QcView::of(q, &names, p.user_id))
}

/// What the caller may ask with; `404` when neither, and for a client.
pub(crate) fn powers(p: &Principal, project: ProjectId) -> Result<Powers, ApiError> {
    let powers = Powers {
        upload: can(p, Cap::VersionUpload, Some(project)),
        share: can(p, Cap::VersionShare, Some(project)),
    };
    if p.side == Side::Studio && (powers.upload || powers.share) {
        Ok(powers)
    } else {
        Err(ApiError::NotFound)
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct QcAskBody {
    /// One of `GET /api/projects/{id}/colleagues?for=qc&version=`.
    pub checker: Uuid,
    /// Up to 300 characters, for the studio only.
    #[serde(default)]
    pub look_at: Option<String>,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/qc", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id")),
    request_body = QcAskBody,
    responses((status = 201, body = QcView), (status = 400), (status = 404), (status = 422))
)]
async fn ask(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<QcAskBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    let powers = powers(&p, project)?;
    let version: VersionId = parse_id(&raw_version)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let look_at = body
        .look_at
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty());
    if look_at.is_some_and(|t| t.chars().count() > db::qc::MAX_LOOK_AT_CHARS) {
        return Err(ApiError::Unprocessable("look_at_too_long"));
    }
    if look_at.is_some_and(bad_multiline) {
        return Err(ApiError::Unprocessable("invalid_look_at"));
    }
    let now = state.clock.now();
    let asked = with_user(&state.db, p.user_id, async |c| {
        let q = outcome(
            db::qc::ask(
                c,
                project,
                version,
                UserId(body.checker),
                look_at,
                p.user_id,
                powers,
                now,
            )
            .await?,
        )?;
        view(c, &p, project, &q).await
    })
    .await?;
    Ok((StatusCode::CREATED, Json(asked)).into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct QcAnswerBody {
    /// `false`: needs work.
    pub passed: bool,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/qc/{qid}/answer", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id"),
           ("qid" = uuid::Uuid, Path, description = "QC request id")),
    request_body = QcAnswerBody,
    responses((status = 200, body = QcView), (status = 400), (status = 404), (status = 422))
)]
async fn answer(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version, raw_request)): Path<(String, String, String)>,
    body: Result<Json<QcAnswerBody>, JsonRejection>,
) -> Result<Json<QcView>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::VersionViewInternal, project)?;
    let version: VersionId = parse_id(&raw_version)?;
    let id: QcRequestId = parse_id(&raw_request)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    let answered = with_user(&state.db, p.user_id, async |c| {
        let q =
            outcome(db::qc::answer(c, project, version, id, body.passed, p.user_id, now).await?)?;
        view(c, &p, project, &q).await
    })
    .await?;
    Ok(Json(answered))
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/qc/{qid}/withdraw", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"),
           ("vid" = uuid::Uuid, Path, description = "Version id"),
           ("qid" = uuid::Uuid, Path, description = "QC request id")),
    responses((status = 200, body = QcView), (status = 404), (status = 422))
)]
async fn withdraw(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version, raw_request)): Path<(String, String, String)>,
) -> Result<Json<QcView>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    let powers = powers(&p, project)?;
    let version: VersionId = parse_id(&raw_version)?;
    let id: QcRequestId = parse_id(&raw_request)?;
    let now = state.clock.now();
    let ended = with_user(&state.db, p.user_id, async |c| {
        let q = outcome(db::qc::withdraw(c, project, version, id, p.user_id, powers, now).await?)?;
        view(c, &p, project, &q).await
    })
    .await?;
    Ok(Json(ended))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(ask, answer, withdraw),
    components(schemas(QcState, QcView, QcAskBody, QcAnswerBody))
)]
pub struct Doc;
