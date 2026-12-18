//! Sharing, release, withdrawal and watermarks (Plan 3, Task 13; Plan 3B Task 8).
//!
//! - `POST /api/projects/{id}/versions/{vid}/share {reason?}` (`app.may_share_review`: `version.share`, or
//!   an artist's own review version while the project's artists share): `200 {due_at}`. The client
//!   gets it then (`share_runner`), and nothing of it before; every check runs again at that time.
//!   `422 share_pending` while a share of the milestone waits; `qc_required` where the project wants
//!   QC and nobody passed it (a holder of `version.share` sends a `reason`, kept in the audit log;
//!   `share_reason_too_long`); `project_archived | final_not_shareable | internal_milestone | already_shared |
//!   empty_version | files_not_ready | upload_unfinished (a file is still on its way to it) |
//!   review_approved` (Plan 4 D19), or `422 client_drafting`
//!   while the client has unsent comments or checks on another shared version of the milestone
//!   (RACE-3), unless `?discard_drafts=true` (the Lead confirmed it; from an artist it counts for
//!   nothing). The first share of a
//!   review version opens the review: feedback due date (D20), milestone In progress (D18).
//! - `DELETE …/versions/{vid}/share` (who pressed, or `version.share`): `204`, the share that waited is
//!   undone; `422 already_shared` when it has reached the client. Allowed on archived projects.
//! - `PUT /api/projects/{id}/sharing {share_by, qc_required}` (`version.share`): `204`;
//!   `422 project_archived | invalid_share_by`.
//! - `GET …/versions/{vid}/share-check` (who may share it, UX redesign S1): what to check before the
//!   share ([`ShareCheck`]): the items whose file the client already has, and the comments this
//!   version may address, done ones apart. Reads only: a comment is addressed by the ticks
//!   (`PUT …/addresses/{cid}`), which the share applies.
//! - `POST …/versions/{vid}/stop-uploads` (`version.share`): `200 {stopped}`: stop waiting for
//!   files nobody finishes sending; their upload sessions end now (not one being completed).
//! - `POST …/versions/{vid}/unshare` (`version.share`): `204`; `422 not_shared |
//!   client_reviewing | logged_feedback_pending` (Plan 4 D24). Allowed on archived projects.
//! - `POST …/versions/{vid}/release` (`version.share`, finals only): `204`;
//!   `422 project_archived | not_final | not_delivery_milestone | already_released |
//!   empty_version | files_not_ready | no_final_review | plan_not_confirmed`, or
//!   `422 {error: "not_approved", final_review: {milestone_id, milestone_name, version_id,
//!   client_number}}` naming the review whose approval releases it (Plan 4 D23: the client's
//!   approval is given or recorded; there is no override). Sets the Delivery milestone Done.
//!   Also re-releases a withdrawn final (Plan 3B D11): it keeps its client number, and the
//!   audit entry carries `rerelease: true`; a withdrawal sets the Delivery milestone back to
//!   In progress.
//! - `POST …/versions/{vid}/withdraw {reason}` (`version.share`, Plan 3B D11): `204`;
//!   `422 not_final | not_released | withdraw_reason_required | withdraw_reason_too_long`.
//!   Takes a released final back from the client: the client no longer reaches the version, its
//!   masters or new links to them (a link issued in the last 5 minutes lives until it expires);
//!   the version stays frozen and undeletable and keeps its client number and download log. The
//!   reason (1–300 characters) is shown to the client. Allowed on archived projects.
//! - `PUT /api/projects/{id}/watermark {enabled}` and `PUT …/versions/{vid}/watermark {mode}`
//!   (`watermark.manage`): `204`. Allowed on archived projects.
//!
//! Every write locks the project first and writes its audit entry with before/after values in
//! the same transaction (`db::versions`). Sharing does not change the project's turn or stage
//! yet (D26).

use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use db::tx::{with_user, with_user_read_only};
use db::versions::Outcome;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, VersionId};
use domain::media::WatermarkMode;
use domain::principal::Principal;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::addresses::AddressCandidate,
    routes::media::outcome,
    routes::uploads::optional_json,
    scope::{instant, parse_id, parse_project_id, require_in},
    share_runner,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/projects/{id}/versions/{vid}/share",
            post(share).delete(undo_share),
        )
        .route("/api/projects/{id}/sharing", put(project_sharing))
        .route(
            "/api/projects/{id}/versions/{vid}/share-check",
            get(share_check),
        )
        .route(
            "/api/projects/{id}/versions/{vid}/stop-uploads",
            post(stop_uploads),
        )
        .route("/api/projects/{id}/versions/{vid}/unshare", post(unshare))
        .route("/api/projects/{id}/versions/{vid}/release", post(release))
        .route("/api/projects/{id}/versions/{vid}/withdraw", post(withdraw))
        .route("/api/projects/{id}/watermark", put(project_watermark))
        .route(
            "/api/projects/{id}/versions/{vid}/watermark",
            put(version_watermark),
        )
}

fn ids(raw_project: &str, raw_version: &str) -> Result<(ProjectId, VersionId), ApiError> {
    Ok((parse_project_id(raw_project)?, parse_id(raw_version)?))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ShareAsked {
    /// When the client gets it. Until then it can be undone, and they see nothing.
    pub due_at: String,
}

/// An item whose file is the same as in the version the client has now.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UnchangedFile {
    pub item_id: Uuid,
    pub slot_id: Uuid,
    /// The item's name (never the file's).
    pub slot_name: String,
}

/// What to check before sharing a version.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ShareCheck {
    pub items_total: u32,
    /// "Version N" the client has now, which `unchanged_files` compares with; absent when the
    /// client has none on this milestone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compared_with: Option<i32>,
    pub unchanged_files: Vec<UnchangedFile>,
    /// "Version N": what the client will call it.
    pub becomes: i32,
    /// Why sharing would be refused now, as on the version (`share_blocked`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share_blocked: Option<String>,
    /// Comments marked done and not ticked otherwise: pre-tick them, then `PUT` a tick for each
    /// one kept before sharing.
    pub done_comments: Vec<AddressCandidate>,
    /// The other comments still to make. `ticked` ones are addressed by the share already.
    pub open_comments: Vec<AddressCandidate>,
    /// The day the client's feedback would be due if it were shared when the wait is over (a day kept
    /// by an earlier share wins). None while the project is on hold: no day counts then.
    #[schema(value_type = Option<String>, format = Date)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback_due_on: Option<chrono::NaiveDate>,
    /// How long a share waits before the client gets it.
    pub hold_seconds: i64,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/versions/{vid}/share-check", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Version id"),
    ),
    responses((status = 200, body = ShareCheck), (status = 404),
              (status = 422, description = "final_not_shareable"))
)]
async fn share_check(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Json<ShareCheck>, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    let check = with_user_read_only(&state.db, p.user_id, async |c| {
        require_may_share(&p, c, version).await?;
        let v = db::versions::get_studio(c, project, version)
            .await?
            .ok_or(ApiError::NotFound)?;
        if v.kind != domain::media::VersionKind::Review {
            return Err(ApiError::Unprocessable("final_not_shareable"));
        }
        let compared = db::share_check::compare(c, version).await?;
        let (done, open): (Vec<_>, Vec<_>) = db::addresses::candidates(c, version, p.user_id)
            .await?
            .into_iter()
            .map(|x| AddressCandidate::of(x, p.user_id))
            .partition(|x| x.done && !x.waiting);
        let at = state.clock.now() + crate::share_runner::hold(&state);
        let feedback_due_on = db::versions::feedback_due_if_shared(c, version, at)
            .await?
            .ok_or(ApiError::NotFound)?;
        let on_hold = !db::delays::open_pauses(c, Some(&[project.as_uuid()]))
            .await?
            .is_empty();
        let becomes = match v.client_number {
            Some(n) => n,
            None => db::versions::next_client_number(c, v.milestone_id).await?,
        };
        let id = version.as_uuid();
        let uploading = !db::uploads::unfinished_for(c, &[id], state.clock.now())
            .await?
            .is_empty();
        let standing = db::versions::standing(c, &[id], p.user_id).await?;
        let share_blocked = standing
            .get(&id)
            .and_then(|s| db::versions::share_blocked(s, uploading))
            .map(str::to_string);
        Ok::<_, ApiError>(ShareCheck {
            becomes,
            share_blocked,
            feedback_due_on: (!on_hold).then_some(feedback_due_on),
            hold_seconds: crate::share_runner::hold(&state).num_seconds(),
            items_total: u32::try_from(v.items.len()).unwrap_or(u32::MAX),
            compared_with: compared.as_ref().map(|x| x.client_number),
            unchanged_files: compared
                .map(|x| x.unchanged)
                .unwrap_or_default()
                .into_iter()
                .map(|u| UnchangedFile {
                    item_id: u.item.as_uuid(),
                    slot_id: u.slot.as_uuid(),
                    slot_name: u.slot_name,
                })
                .collect(),
            done_comments: done,
            open_comments: open,
        })
    })
    .await?;
    Ok(Json(check))
}

#[derive(Debug, Default, Deserialize)]
struct ShareQuery {
    /// The Lead confirmed that the client's unsent comments are discarded (RACE-3).
    discard_drafts: Option<bool>,
}

/// Why it goes without QC.
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[serde(default)]
pub struct ShareBody {
    /// 1 to 300 characters; read only where the project wants QC, nobody passed it, and the caller
    /// holds `version.share`.
    pub reason: Option<String>,
}

/// Who may share `version`, otherwise the uniform `404`. Nobody in a preview.
async fn require_may_share(
    p: &Principal,
    c: &mut PgConnection,
    version: VersionId,
) -> Result<(), ApiError> {
    if p.preview_of.is_none() && db::share_queue::may_share(c, version).await? {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/share", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Version id"),
        ("discard_drafts" = Option<bool>, Query, description = "Share although the client has unsent comments on the version they have now (they can no longer be sent)"),
    ),
    request_body(content = Option<ShareBody>, description = "Needed only to share without the QC the project wants"),
    responses((status = 200, body = ShareAsked), (status = 404),
              (status = 422, description = "share_pending, qc_required, share_reason_too_long, client_drafting and the other refusals"))
)]
async fn share(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    Query(query): Query<ShareQuery>,
    bytes: Bytes,
) -> Result<Json<ShareAsked>, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    let discard = query.discard_drafts.unwrap_or(false);
    let now = state.clock.now();
    let hold = share_runner::hold(&state);
    let due = with_user(&state.db, p.user_id, async |c| {
        require_may_share(&p, c, version).await?;
        let body: ShareBody = optional_json(&bytes)?;
        outcome(
            db::share_queue::ask(
                c,
                project,
                version,
                discard,
                body.reason.as_deref(),
                p.user_id,
                hold,
                now,
            )
            .await?,
        )
    })
    .await?;
    // Only where a wait of 0 is allowed (the browser tests): do not wait for the next run either.
    if hold.is_zero() {
        share_runner::run_once(&state).await;
    }
    Ok(Json(ShareAsked {
        due_at: instant(due),
    }))
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/versions/{vid}/share", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Version id"),
    ),
    responses((status = 204), (status = 404), (status = 422, description = "already_shared: the client has it"))
)]
async fn undo_share(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    if p.preview_of.is_some() {
        return Err(ApiError::NotFound);
    }
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        outcome(db::share_queue::undo(c, project, version, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct SharingBody {
    /// `artist`: artists share their own review versions. `lead`: holders of `version.share` do.
    pub share_by: String,
    /// Sharing waits for a colleague's QC.
    pub qc_required: bool,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/sharing", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = SharingBody,
    responses((status = 204), (status = 400), (status = 404),
              (status = 422, description = "project_archived, invalid_share_by"))
)]
async fn project_sharing(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<SharingBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::VersionShare, project)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        outcome(
            db::share_queue::set_sharing(
                c,
                project,
                &body.share_by,
                body.qc_required,
                p.user_id,
                now,
            )
            .await?,
        )
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// How many unfinished uploads were ended.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct UploadsStopped {
    pub stopped: u32,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/stop-uploads", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Version id"),
    ),
    responses((status = 200, body = UploadsStopped), (status = 404))
)]
async fn stop_uploads(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Json<UploadsStopped>, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    require_in(&p, Cap::VersionShare, project)?;
    let now = state.clock.now();
    let stopped = with_user(&state.db, p.user_id, async |c| {
        outcome(db::uploads::stop_for_version(c, project, version, p.user_id, now).await?)
    })
    .await?;
    Ok(Json(UploadsStopped { stopped }))
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/unshare", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Version id"),
    ),
    responses((status = 204), (status = 404), (status = 422))
)]
async fn unshare(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    require_in(&p, Cap::VersionShare, project)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        outcome(db::versions::unshare(c, project, version, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// The review whose approval releases the finals (Plan 4 D23).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FinalReviewRef {
    pub milestone_id: Uuid,
    pub milestone_name: String,
    pub version_id: Uuid,
    /// "Version 2" as the client knows it.
    pub client_number: i32,
}

/// `422` for a release before the final review's approval.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NotApproved {
    /// Always `not_approved`.
    pub error: String,
    pub final_review: FinalReviewRef,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/release", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Final version id"),
    ),
    responses((status = 204), (status = 404),
              (status = 422, body = NotApproved, description = "not_approved names the final review; other codes are {error}"))
)]
async fn release(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    require_in(&p, Cap::VersionShare, project)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| match db::versions::release(
        c, project, version, p.user_id, now,
    )
    .await?
    {
        Outcome::Refused("not_approved") => {
            let milestone: Uuid =
                sqlx::query_scalar("select milestone_id from app.versions where id = $1")
                    .bind(version.as_uuid())
                    .fetch_one(&mut *c)
                    .await?;
            let (_, names) =
                db::review_state::release_facts(c, project, MilestoneId(milestone)).await?;
            let Some(n) = names else {
                return Err(ApiError::Unprocessable("not_approved"));
            };
            Ok((
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(NotApproved {
                    error: "not_approved".to_string(),
                    final_review: FinalReviewRef {
                        milestone_id: n.milestone.as_uuid(),
                        milestone_name: n.milestone_name,
                        version_id: n.version.as_uuid(),
                        client_number: n.version_client_number,
                    },
                }),
            )
                .into_response())
        }
        other => {
            outcome(other)?;
            Ok(StatusCode::NO_CONTENT.into_response())
        }
    })
    .await
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct WithdrawBody {
    /// Why the files are taken back (1–300 characters after trimming). The client reads it.
    pub reason: String,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/versions/{vid}/withdraw", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Final version id"),
    ),
    request_body = WithdrawBody,
    responses(
        (status = 204), (status = 400), (status = 404),
        (status = 422, description = "not_final, not_released, withdraw_reason_required, withdraw_reason_too_long")
    )
)]
async fn withdraw(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<WithdrawBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    require_in(&p, Cap::VersionShare, project)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        outcome(db::versions::withdraw(c, project, version, &body.reason, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct ProjectWatermarkBody {
    pub enabled: bool,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/watermark", tag = "media",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = ProjectWatermarkBody,
    responses((status = 204), (status = 404), (status = 422, description = "project_archived"))
)]
async fn project_watermark(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<ProjectWatermarkBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::WatermarkManage, project)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        outcome(
            db::versions::set_project_watermark(c, project, body.enabled, p.user_id, now).await?,
        )
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct VersionWatermarkBody {
    /// `inherit` follows the project's setting; `off` switches the overlay off for this version.
    pub mode: WatermarkMode,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/versions/{vid}/watermark", tag = "media",
    security(("session" = [])),
    params(
        ("id" = uuid::Uuid, Path, description = "Project id"),
        ("vid" = uuid::Uuid, Path, description = "Version id"),
    ),
    request_body = VersionWatermarkBody,
    responses((status = 204), (status = 400), (status = 404), (status = 422, description = "project_archived"))
)]
async fn version_watermark(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_version)): Path<(String, String)>,
    body: Result<Json<VersionWatermarkBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let (project, version) = ids(&raw_project, &raw_version)?;
    require_in(&p, Cap::WatermarkManage, project)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        outcome(db::versions::set_watermark(c, project, version, body.mode, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        share,
        undo_share,
        project_sharing,
        share_check,
        stop_uploads,
        unshare,
        release,
        withdraw,
        project_watermark,
        version_watermark
    ),
    components(schemas(
        ShareAsked,
        ShareBody,
        SharingBody,
        UnchangedFile,
        ShareCheck,
        WithdrawBody,
        ProjectWatermarkBody,
        VersionWatermarkBody,
        FinalReviewRef,
        NotApproved
    ))
)]
pub struct Doc;
