//! "Client said...": everything one call or message agreed, recorded at once (UX redesign S1).
//!
//! `POST /api/projects/{id}/record {agreed, plan?, date_changes?, feedback_version?,
//! approve_version?}` (`client_decision.record`; a plan recorded from Draft also needs
//! `plan.send`). Runs the existing record functions in the order plan, date changes, feedback,
//! approval, in one transaction: each writes its own on-behalf record (with the one agreement),
//! history and audit, under its own rules. The first refusal undoes everything before it and
//! answers that function's own status and body with `part` (`plan | date_change | feedback |
//! approval`, and `id` of the date change). Unknown keys are refused at every level
//! (`400 invalid_request`).
//!
//! The parts carry what the sheet showed (the plan's dates, the logged comments), because the
//! record functions refuse a decision about something that changed since (D9): a bare version id
//! could not be checked. `422 nothing_to_record` without a part. The record limit (30 an hour)
//! counts every part: `429`.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use chrono::{DateTime, NaiveDate, Utc};
use db::date_changes::DecideOutcome;
use db::plans::{RecordConfirmOutcome, SeenDate};
use db::rounds::{ApproveOutcome, RecordInput, SendOutcome};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{CommentId, DateChangeId, MilestoneId, ProjectId, VersionId, VersionItemId};
use domain::on_behalf::Agreement;
use domain::principal::Principal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    abuse::{Limit, RECORD_LIMIT_PER_HOUR, limited, record_limit_window},
    error::ApiError,
    extract::Authed,
    routes::history::{AgreementBody, agreement},
    routes::plans::RecordConfirmationResult,
    routes::rounds::{BatchChanged, RecordedApprovalAnswer, SentAnswer, not_sent},
    scope::{parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/record", post(record))
}

/// The most date changes of one recording.
const MAX_DATE_CHANGES: usize = 20;

/// How and when the client said it, once for every part.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordAgreed {
    /// `call | meeting | email | whatsapp | other`.
    pub via: String,
    pub agreed_on: NaiveDate,
    /// 1-300 characters; the client reads it as written.
    pub note: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordPlanDate {
    pub milestone_id: Uuid,
    pub due_date: NaiveDate,
    #[serde(default)]
    pub name: Option<String>,
}

/// "Yes to the plan", as `POST .../plan/record-confirmation` takes it.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordPlanPart {
    /// The Sent version the sheet showed; absent when the plan is a Draft.
    #[serde(default)]
    pub version: Option<i32>,
    /// Every client-facing milestone as the sheet showed it, in plan order.
    pub dates: Vec<RecordPlanDate>,
}

/// "Yes (or no) to a new date".
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordDatePart {
    /// The date-change request.
    pub id: Uuid,
    pub approve: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordCheck {
    pub comment_id: Uuid,
    pub verified: bool,
}

/// "Changes to Hero film V2", as `POST .../record-feedback` takes it.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordFeedbackPart {
    pub version_id: Uuid,
    /// The logged comments the sheet showed.
    #[serde(default)]
    pub logged: Vec<Uuid>,
    #[serde(default)]
    pub verdicts: Vec<RecordCheck>,
    /// The addressed comments the sheet listed as checkable.
    #[serde(default)]
    pub checkable: Vec<Uuid>,
    #[serde(default)]
    pub approve_items: Vec<Uuid>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RecordBody {
    pub agreed: RecordAgreed,
    #[serde(default)]
    pub plan: Option<RecordPlanPart>,
    /// At most 20, decided in this order.
    #[serde(default)]
    pub date_changes: Vec<RecordDatePart>,
    #[serde(default)]
    pub feedback_version: Option<RecordFeedbackPart>,
    /// The version the client approved as a whole.
    #[serde(default)]
    pub approve_version: Option<Uuid>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RecordedDate {
    pub id: Uuid,
    pub approved: bool,
}

/// What was recorded, part by part.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RecordedAnswer {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<RecordConfirmationResult>,
    pub date_changes: Vec<RecordedDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feedback: Option<SentAnswer>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub approval: Option<RecordedApprovalAnswer>,
}

/// Why the recording stopped: an error, so the transaction rolls back.
enum Stop {
    Api(ApiError),
    Part {
        part: &'static str,
        id: Option<Uuid>,
        status: StatusCode,
        body: serde_json::Value,
    },
}

impl From<sqlx::Error> for Stop {
    fn from(e: sqlx::Error) -> Self {
        Stop::Api(e.into())
    }
}

impl From<ApiError> for Stop {
    fn from(e: ApiError) -> Self {
        Stop::Api(e)
    }
}

impl IntoResponse for Stop {
    fn into_response(self) -> Response {
        match self {
            Stop::Api(e) => e.into_response(),
            Stop::Part {
                part,
                id,
                status,
                mut body,
            } => {
                if let Some(o) = body.as_object_mut() {
                    o.insert("part".into(), json!(part));
                    if let Some(id) = id {
                        o.insert("id".into(), json!(id));
                    }
                }
                (status, Json(body)).into_response()
            }
        }
    }
}

fn refused(part: &'static str, code: &str) -> Stop {
    Stop::Part {
        part,
        id: None,
        status: StatusCode::UNPROCESSABLE_ENTITY,
        body: json!({ "error": code }),
    }
}

fn conflict(part: &'static str, code: &str) -> Stop {
    Stop::Part {
        part,
        id: None,
        status: StatusCode::CONFLICT,
        body: json!({ "error": code }),
    }
}

#[utoipa::path(
    post, path = "/api/projects/{id}/record", tag = "review",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = RecordBody,
    responses((status = 200, body = RecordedAnswer), (status = 400), (status = 404),
              (status = 409, description = "The refusing part's own answer with `part`"),
              (status = 422, description = "The refusing part's own answer with `part`"),
              (status = 429))
)]
async fn record(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<RecordBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::ClientDecisionRecord, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.plan.as_ref().is_some_and(|x| x.version.is_none()) {
        require_in(&p, Cap::PlanSend, project)?;
    }
    if body.date_changes.len() > MAX_DATE_CHANGES {
        return Err(ApiError::Unprocessable("too_many_items"));
    }
    let parts = usize::from(body.plan.is_some())
        + body.date_changes.len()
        + usize::from(body.feedback_version.is_some())
        + usize::from(body.approve_version.is_some());
    if parts == 0 {
        return Err(ApiError::Unprocessable("nothing_to_record"));
    }
    let now = state.clock.now();
    let agreed = AgreementBody {
        via: body.agreed.via.clone(),
        agreed_on: body.agreed.agreed_on,
        note: body.agreed.note.clone(),
    };
    let done: Result<Option<RecordedAnswer>, Stop> = with_user(&state.db, p.user_id, async |c| {
        // The limit layer let the request in with one record to spare; this one may write more.
        let before =
            db::on_behalf::recorded_since(c, p.user_id, now - record_limit_window()).await?;
        if before + i64::try_from(parts).unwrap_or(i64::MAX) > RECORD_LIMIT_PER_HOUR {
            return Ok(None);
        }
        let agreed = agreement(c, project, &agreed, now).await?;
        record_parts(c, &p, project, &agreed, body, now)
            .await
            .map(Some)
    })
    .await;
    Ok(match done {
        Ok(Some(answer)) => Json(answer).into_response(),
        Ok(None) => limited(Limit::Record),
        Err(stop) => stop.into_response(),
    })
}

async fn record_parts(
    c: &mut PgConnection,
    p: &Principal,
    project: ProjectId,
    agreed: &Agreement,
    body: RecordBody,
    now: DateTime<Utc>,
) -> Result<RecordedAnswer, Stop> {
    let mut out = RecordedAnswer {
        plan: None,
        date_changes: Vec::new(),
        feedback: None,
        approval: None,
    };
    if let Some(plan) = body.plan {
        let seen: Vec<SeenDate> = plan
            .dates
            .into_iter()
            .map(|d| SeenDate {
                milestone: MilestoneId(d.milestone_id),
                due: d.due_date,
                name: d.name,
            })
            .collect();
        out.plan = Some(
            match db::plans::record_confirmation(
                c,
                project,
                plan.version,
                &seen,
                p.user_id,
                agreed,
                now,
            )
            .await?
            {
                RecordConfirmOutcome::Confirmed { version, locked } => RecordConfirmationResult {
                    version,
                    locked: locked.len(),
                },
                RecordConfirmOutcome::AlreadyConfirmed => {
                    return Err(conflict("plan", "already_confirmed"));
                }
                RecordConfirmOutcome::PlanChanged => return Err(conflict("plan", "plan_changed")),
                RecordConfirmOutcome::Refused(code) => return Err(refused("plan", code)),
                RecordConfirmOutcome::NotFound => return Err(ApiError::NotFound.into()),
            },
        );
    }
    for change in body.date_changes {
        let id = DateChangeId(change.id);
        // A request of another project is the uniform 404: the capability was checked on this one.
        if db::date_changes::project_of(c, id).await? != Some(project) {
            return Err(ApiError::NotFound.into());
        }
        let stop = |s: Stop| match s {
            Stop::Part {
                part, status, body, ..
            } => Stop::Part {
                part,
                id: Some(change.id),
                status,
                body,
            },
            other => other,
        };
        match db::date_changes::record_decision(c, id, change.approve, p.user_id, agreed, now)
            .await?
        {
            DecideOutcome::Approved => {
                // Plan 5 (owner answer 3): the bar extends to the new client date.
                db::schedule_change::extend_after_approval(c, id, p.user_id, now).await?;
            }
            DecideOutcome::Declined => {}
            DecideOutcome::AlreadyDecided => {
                return Err(stop(conflict("date_change", "already_decided")));
            }
            DecideOutcome::Withdrawn => {
                return Err(stop(conflict("date_change", "request_withdrawn")));
            }
            DecideOutcome::NotFound => return Err(ApiError::NotFound.into()),
            DecideOutcome::Refused(code) => return Err(stop(refused("date_change", code))),
        }
        out.date_changes.push(RecordedDate {
            id: change.id,
            approved: change.approve,
        });
    }
    if let Some(f) = body.feedback_version {
        let input = RecordInput {
            version: VersionId(f.version_id),
            expected_logged: f.logged.into_iter().map(CommentId).collect(),
            verdicts: f
                .verdicts
                .iter()
                .map(|v| (CommentId(v.comment_id), v.verified))
                .collect(),
            expected_verdicts: f.checkable.into_iter().map(CommentId).collect(),
            approve_items: f.approve_items.into_iter().map(VersionItemId).collect(),
        };
        out.feedback = Some(
            match db::rounds::record_feedback(c, project, p.user_id, agreed, &input, now).await? {
                SendOutcome::Sent {
                    round,
                    number,
                    extra,
                    joined,
                    milestone_done,
                } => SentAnswer {
                    round_id: round.map(|r| r.as_uuid()),
                    number,
                    extra,
                    joined,
                    rounds_used: crate::routes::rounds::rounds_used_on(c, project, input.version)
                        .await?,
                    milestone_done,
                },
                SendOutcome::BatchChanged { drafts, verdicts } => {
                    let body = serde_json::to_value(BatchChanged {
                        error: "batch_changed".into(),
                        drafts: None,
                        logged: Some(drafts.iter().map(|i| i.as_uuid()).collect()),
                        verdicts: verdicts.iter().map(|i| i.as_uuid()).collect(),
                    })
                    .map_err(|_| ApiError::Internal("batch_changed"))?;
                    return Err(Stop::Part {
                        part: "feedback",
                        id: None,
                        status: StatusCode::CONFLICT,
                        body,
                    });
                }
                // Only a client's own send joins a round.
                SendOutcome::RoundChanged { .. } => {
                    return Err(conflict("feedback", "round_changed"));
                }
                SendOutcome::Refused(code) => return Err(refused("feedback", code)),
                SendOutcome::NotFound => return Err(ApiError::NotFound.into()),
            },
        );
    }
    if let Some(version) = body.approve_version {
        out.approval = Some(
            match db::rounds::record_approval(
                c,
                project,
                p.user_id,
                agreed,
                VersionId(version),
                now,
            )
            .await?
            {
                (ApproveOutcome::Approved { milestone_done }, client_started) => {
                    RecordedApprovalAnswer {
                        milestone_done,
                        not_sent: not_sent(c, VersionId(version)).await?,
                        client_started,
                    }
                }
                (ApproveOutcome::Refused(code), _) => return Err(refused("approval", code)),
                (ApproveOutcome::NotFound, _) => return Err(ApiError::NotFound.into()),
            },
        );
    }
    Ok(out)
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(record),
    components(schemas(
        RecordAgreed,
        RecordPlanDate,
        RecordPlanPart,
        RecordDatePart,
        RecordCheck,
        RecordFeedbackPart,
        RecordBody,
        RecordedDate,
        RecordedAnswer
    ))
)]
pub struct Doc;
