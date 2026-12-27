//! Milestones of a project: the plan.
//!
//! - `GET /api/projects/{id}/milestones` (`project.view`): studio users get full rows with tasks
//!   (`milestone.view_internal_work`) and artist names (`people.view_artist_names`); client users
//!   get names, kinds and statuses, with dates only for client-facing milestones, and no tasks
//!   or people at all.
//! - `POST /api/projects/{id}/milestones`, `PATCH|DELETE .../milestones/{mid}`,
//!   `POST .../milestones/reorder` (`milestone.edit`).
//! - `PUT .../milestones/{mid}/assignees` (`task.assign`), `PUT .../milestones/{mid}/status`
//!   (`task.edit`).
//!
//! An edit answers `{plan_status}` (the plan state after it: an edit can withdraw a sent plan or
//! reopen a confirmed one). A milestone with an agreed date is neither deleted nor made internal
//! here (`date_locked`): that is a client-approved change request (`routes::date_changes`).
//! Refusals are `422 {"error": <code>}`: `date_locked`,
//! `beyond_agreed_date`, `bad_dates`, `delivery_required`, `delivery_exists`, `bad_order`,
//! `has_tasks`, `invalid_assignee`, `tasks_outside_milestone` (a date edit would leave a task
//! outside the milestone), `invalid_date` (any date outside 2000..=2100), `plan_sent_lead_only`
//! (owner B23, round 7: an edit that takes back a sent plan or reopens a confirmed one is the
//! project's Lead's; the team keeps every other edit, and every edit of a draft plan).

use axum::{
    Json, Router,
    extract::{Path, Query, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use chrono::NaiveDate;
use db::audit::{AuditEntry, record};
use db::milestones::{
    AssignOutcome, EditOutcome, MilestoneInput, MilestonePatch, MilestoneRow, StatusOutcome,
};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::{MilestoneKind, PlanStatus, WorkStatus};
use domain::principal::{Principal, Side};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::tasks::{TaskView, task_views},
    scope::{instant, load_in_project, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/milestones", get(list).post(create))
        .route("/api/projects/{id}/milestones/reorder", post(reorder))
        .route(
            "/api/projects/{id}/milestones/order",
            axum::routing::put(set_order),
        )
        .route("/api/projects/{id}/assignable-people", get(assignable))
        .route(
            "/api/projects/{id}/milestones/{mid}",
            axum::routing::patch(update).delete(remove),
        )
        .route("/api/projects/{id}/milestones/{mid}/assignees", put(assign))
        .route(
            "/api/projects/{id}/milestones/{mid}/status",
            put(set_status),
        )
}

const NAME_MAX_CHARS: usize = 120;
pub(crate) const MAX_ASSIGNEES: usize = 20;

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct PersonRef {
    pub user_id: Uuid,
    pub name: String,
}

/// A milestone as studio users see it.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MilestoneStudioView {
    pub id: Uuid,
    pub position: i32,
    pub name: String,
    pub kind: MilestoneKind,
    pub status: WorkStatus,
    pub planned_start: NaiveDate,
    pub planned_end: NaiveDate,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agreed_date: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<String>,
    /// The dates came from a template and nobody has set them yet: the plan cannot be sent
    /// (`dates_not_set`) while a client-facing milestone has them.
    pub dates_placeholder: bool,
    /// Present only for callers who may see artist names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignees: Option<Vec<PersonRef>>,
    /// Present only for callers who may see internal work.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tasks: Option<Vec<TaskView>>,
}

/// A milestone as client users see it: no tasks, no people, no dates of internal milestones.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MilestoneClientView {
    pub id: Uuid,
    pub position: i32,
    pub name: String,
    pub kind: MilestoneKind,
    pub status: WorkStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_date: Option<NaiveDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_date: Option<NaiveDate>,
    pub agreed: bool,
}

/// The plan state after an edit.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EditResult {
    pub plan_status: PlanStatus,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CreatedMilestone {
    pub id: Uuid,
    pub plan_status: PlanStatus,
}

/// Documentation-only union: the studio shape for studio users, the client shape for clients.
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum MilestoneListDoc {
    Studio(Vec<MilestoneStudioView>),
    Client(Vec<MilestoneClientView>),
}

/// A milestone that belongs to the project in the path; anything else is the uniform not-found.
pub(crate) async fn owned(
    c: &mut PgConnection,
    project: ProjectId,
    id: MilestoneId,
) -> Result<MilestoneRow, ApiError> {
    db::milestones::get(c, id)
        .await?
        .filter(|m| m.project_id == project)
        .ok_or(ApiError::NotFound)
}

fn edit_result(out: EditOutcome) -> Result<PlanStatus, ApiError> {
    match out {
        EditOutcome::Applied { plan_status } => Ok(plan_status),
        EditOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
        EditOutcome::NotFound => Err(ApiError::NotFound),
    }
}

pub(super) fn audit(
    p: &Principal,
    action: &'static str,
    milestone: Option<Uuid>,
    project: ProjectId,
    data: serde_json::Value,
    at: chrono::DateTime<chrono::Utc>,
) -> AuditEntry {
    // Every milestone entry names its project (gate C-6): a deleted milestone's entries, and a
    // reorder (whose target is the project), could not be placed in the audit viewer otherwise.
    let data = match data {
        serde_json::Value::Object(mut m) => {
            m.entry("project")
                .or_insert_with(|| json!(project.as_uuid()));
            serde_json::Value::Object(m)
        }
        other => json!({ "project": project.as_uuid(), "value": other }),
    };
    AuditEntry {
        actor: Some(p.user_id),
        preview_of: p.preview_of,
        action,
        target_type: "milestone",
        target_id: milestone.or(Some(project.as_uuid())),
        data,
        at,
    }
}

/// The values an audit entry records for a milestone (review B2-3 / P-11: entries used to be `{}`).
pub(super) fn values(m: &MilestoneRow) -> serde_json::Value {
    json!({
        "name": m.name,
        "kind": m.kind,
        "planned_start": m.planned_start,
        "planned_end": m.planned_end,
        "agreed_date": m.agreed_date,
    })
}

pub(super) fn clean_name(text: &str) -> Result<String, ApiError> {
    let t = text.trim();
    if t.is_empty() || crate::scope::has_control(t) || t.chars().count() > NAME_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_name"));
    }
    Ok(t.to_string())
}

#[utoipa::path(
    get, path = "/api/projects/{id}/milestones", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = MilestoneListDoc), (status = 404))
)]
pub(crate) async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    match p.side {
        Side::Client => {
            let rows = load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
                db::milestones::list_client(c, project).await.map(Some)
            })
            .await?;
            let out: Vec<MilestoneClientView> = rows
                .into_iter()
                .map(|m| MilestoneClientView {
                    id: m.id.as_uuid(),
                    position: m.position,
                    name: m.name,
                    kind: m.kind,
                    status: m.status,
                    start_date: m.planned_start,
                    due_date: m.due_date,
                    agreed: m.agreed,
                })
                .collect();
            Ok(Json(out).into_response())
        }
        Side::Studio => {
            let see_tasks = can(&p, Cap::MilestoneViewInternalWork, Some(project));
            let see_names = can(&p, Cap::PeopleViewArtistNames, Some(project));
            let (rows, assignees, tasks) =
                load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
                    let rows = db::milestones::list_studio(c, project).await?;
                    let assignees = if see_names {
                        db::milestones::list_assignees(c, project).await?
                    } else {
                        Vec::new()
                    };
                    let tasks = if see_tasks {
                        task_views(c, project, see_names).await?
                    } else {
                        Vec::new()
                    };
                    Ok(Some((rows, assignees, tasks)))
                })
                .await?;
            let out: Vec<MilestoneStudioView> = rows
                .into_iter()
                .map(|m| {
                    let id = m.id;
                    MilestoneStudioView {
                        id: id.as_uuid(),
                        position: m.position,
                        name: m.name,
                        kind: m.kind,
                        status: m.status,
                        planned_start: m.planned_start,
                        planned_end: m.planned_end,
                        agreed_date: m.agreed_date,
                        completed_at: m.completed_at.map(instant),
                        dates_placeholder: m.dates_placeholder,
                        assignees: see_names.then(|| {
                            assignees
                                .iter()
                                .filter(|(milestone, _, _)| *milestone == id)
                                .map(|(_, user, name)| PersonRef {
                                    user_id: user.as_uuid(),
                                    name: name.clone(),
                                })
                                .collect()
                        }),
                        tasks: see_tasks.then(|| {
                            tasks
                                .iter()
                                .filter(|(milestone, _)| *milestone == id)
                                .map(|(_, t)| t.clone())
                                .collect()
                        }),
                    }
                })
                .collect();
            Ok(Json(out).into_response())
        }
    }
}

#[utoipa::path(
    get, path = "/api/projects/{id}/assignable-people", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = Vec<AssignablePerson>), (status = 404))
)]
pub(crate) async fn assignable(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<Vec<AssignablePerson>>, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::TaskAssign, project)?;
    let today = state
        .clock
        .now()
        .with_timezone(&domain::clock::studio_tz())
        .date_naive();
    let rows = with_user(&state.db, p.user_id, async |c| {
        if db::projects::get_studio(c, project).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        let people = db::tasks::assignable_people(c, today).await?;
        // UX 10.1: how busy each one is, the same days as Pass on and Send for QC count.
        let busy = db::hand_over::colleagues(c, project, today).await?;
        Ok((people, busy))
    })
    .await?;
    let (rows, busy) = rows;
    Ok(Json(
        rows.into_iter()
            .map(|(user_id, name, role_name, access_ends_on)| {
                let b = busy.iter().find(|c| c.user_id.as_uuid() == user_id);
                AssignablePerson {
                    user_id,
                    name,
                    role_name,
                    access_ends_on,
                    busy_days: b.map(|c| c.busy_days),
                    free_from: b.and_then(|c| c.free_from),
                }
            })
            .collect(),
    ))
}

/// Someone a milestone or task can be given to (UX 10.1: with their role and how busy they are).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AssignablePerson {
    pub user_id: Uuid,
    pub name: String,
    /// Their role's name ("Artist").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub role_name: Option<String>,
    /// A freelancer's last day.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_ends_on: Option<NaiveDate>,
    /// On how many of the next 5 working days something is booked; absent for the caller.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub busy_days: Option<u8>,
    /// The first of those days with nothing booked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub free_from: Option<NaiveDate>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateMilestone {
    pub name: String,
    pub kind: MilestoneKind,
    pub planned_start: NaiveDate,
    pub planned_end: NaiveDate,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/milestones", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = CreateMilestone,
    responses((status = 201, body = CreatedMilestone), (status = 404), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<CreateMilestone>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::MilestoneEdit, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    crate::scope::check_dates(&[Some(body.planned_start), Some(body.planned_end)])?;
    let name = clean_name(&body.name)?;
    let now = state.clock.now();
    let id = MilestoneId::new();
    let plan_status = with_user(&state.db, p.user_id, async |c| {
        let out = db::milestones::create(
            c,
            project,
            id,
            &MilestoneInput {
                name: &name,
                kind: body.kind,
                planned_start: body.planned_start,
                planned_end: body.planned_end,
            },
            now,
        )
        .await?;
        let plan_status = edit_result(out)?;
        record(
            c,
            audit(
                &p,
                "milestone.created",
                Some(id.as_uuid()),
                project,
                json!({
                    "kind": body.kind,
                    "after": {
                        "name": name,
                        "kind": body.kind,
                        "planned_start": body.planned_start,
                        "planned_end": body.planned_end,
                        "agreed_date": null,
                    }
                }),
                now,
            ),
        )
        .await?;
        Ok::<_, ApiError>(plan_status)
    })
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedMilestone {
            id: id.as_uuid(),
            plan_status,
        }),
    )
        .into_response())
}

/// `Some(Some(x))` for a value, `Some(None)` for an explicit null, `None` when the key is absent.
pub(crate) fn present<'de, D, T>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

/// A value, or absent; an explicit `null` is an error (FUZZ-13: it used to be read as "absent"
/// and ignored without a word).
pub(crate) fn not_null<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

/// A value or `null`, but the key must be there (FUZZ-13: `PUT {}` used to clear the setting).
pub(crate) fn nullable<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(d)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateMilestone {
    #[serde(default, deserialize_with = "not_null")]
    pub name: Option<String>,
    #[serde(default, deserialize_with = "not_null")]
    pub kind: Option<MilestoneKind>,
    #[serde(default, deserialize_with = "not_null")]
    pub planned_start: Option<NaiveDate>,
    #[serde(default, deserialize_with = "not_null")]
    pub planned_end: Option<NaiveDate>,
    /// Accepted only so it can be refused: agreed dates move through date-change requests
    /// (`422 date_locked`). Sending the date it already has is a no-op.
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<NaiveDate>)]
    pub agreed_date: Option<Option<NaiveDate>>,
    /// The planned dates the editor saw (RACE-2): when the milestone's dates are no longer
    /// these, nothing is saved (`409 milestone_changed`). The web sends it with new dates.
    pub expected: Option<ExpectedDates>,
}

/// The planned dates as the page showed them.
#[derive(Debug, Clone, Copy, Deserialize, utoipa::ToSchema)]
pub struct ExpectedDates {
    pub planned_start: NaiveDate,
    pub planned_end: NaiveDate,
}

#[utoipa::path(
    patch, path = "/api/projects/{id}/milestones/{mid}", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("mid" = uuid::Uuid, Path, description = "Milestone id")),
    request_body = UpdateMilestone,
    responses((status = 200, body = EditResult), (status = 404), (status = 409, description = "milestone_changed"), (status = 422))
)]
async fn update(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_milestone)): Path<(String, String)>,
    body: Result<Json<UpdateMilestone>, JsonRejection>,
) -> Result<Json<EditResult>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::MilestoneEdit, project)?;
    let id: MilestoneId = parse_id(&raw_milestone)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    crate::scope::check_dates(&[
        body.planned_start,
        body.planned_end,
        body.agreed_date.flatten(),
        body.expected.map(|e| e.planned_start),
        body.expected.map(|e| e.planned_end),
    ])?;
    let name = body.name.as_deref().map(clean_name).transpose()?;
    let now = state.clock.now();
    let plan_status = with_user(&state.db, p.user_id, async |c| {
        owned(c, project, id).await?;
        let patch = MilestonePatch {
            name: name.as_deref(),
            kind: body.kind,
            planned_start: body.planned_start,
            planned_end: body.planned_end,
            agreed_date: body.agreed_date,
        };
        let expected = body.expected.map(|e| (e.planned_start, e.planned_end));
        let (out, change) = db::milestones::update_expecting(c, id, &patch, expected, now).await?;
        if out == EditOutcome::Refused("milestone_changed") {
            return Err(ApiError::Conflict("milestone_changed"));
        }
        let plan_status = edit_result(out)?;
        let data = change.map_or(
            json!({}),
            |ch| json!({ "before": values(&ch.before), "after": values(&ch.after) }),
        );
        record(
            c,
            audit(
                &p,
                "milestone.updated",
                Some(id.as_uuid()),
                project,
                data,
                now,
            ),
        )
        .await?;
        Ok::<_, ApiError>(plan_status)
    })
    .await?;
    Ok(Json(EditResult { plan_status }))
}

/// The consent of a delete, which has no body.
#[derive(Debug, Default, Deserialize, utoipa::IntoParams)]
#[serde(deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct AccessConsent {
    /// The person agreed that this ends the people's access named by `409 access_ends`.
    #[serde(default)]
    #[param(required = false)]
    pub accept_access_ends: bool,
}

/// Who has access through assignments before a write, under the project lock ([`ask_first`]).
pub(crate) async fn before_access(
    c: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<Uuid>, ApiError> {
    if !db::project_people::lock(c, project).await? {
        return Err(ApiError::NotFound);
    }
    Ok(db::project_people::assigned_members(c, project).await?)
}

/// STUDIO-2: the write (already made in this transaction) ended the access of someone in
/// `before` and nobody agreed: refuse it with their names, which rolls it back.
pub(crate) async fn ask_first(
    c: &mut PgConnection,
    project: ProjectId,
    before: &[Uuid],
    accepted: bool,
) -> Result<(), ApiError> {
    if accepted {
        return Ok(());
    }
    let after = db::project_people::assigned_members(c, project).await?;
    let gone: Vec<Uuid> = before
        .iter()
        .copied()
        .filter(|u| !after.contains(u))
        .collect();
    if gone.is_empty() {
        return Ok(());
    }
    Err(ApiError::AccessEnds(people_named(c, &gone).await?))
}

async fn people_named(c: &mut PgConnection, ids: &[Uuid]) -> Result<Vec<PersonRef>, ApiError> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select id, display_name from app.users where id = any($1) order by display_name, id",
    )
    .bind(ids)
    .fetch_all(c)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(user_id, name)| PersonRef { user_id, name })
        .collect())
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/milestones/{mid}", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("mid" = uuid::Uuid, Path, description = "Milestone id"), AccessConsent),
    responses((status = 200, body = EditResult), (status = 404), (status = 409, body = AccessEnds), (status = 422))
)]
async fn remove(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_milestone)): Path<(String, String)>,
    Query(consent): Query<AccessConsent>,
) -> Result<Json<EditResult>, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::MilestoneEdit, project)?;
    let id: MilestoneId = parse_id(&raw_milestone)?;
    let now = state.clock.now();
    let plan_status = with_user(&state.db, p.user_id, async |c| {
        owned(c, project, id).await?;
        let before = before_access(c, project).await?;
        let (out, gone) = db::milestones::delete_returning(c, id, now).await?;
        let plan_status = edit_result(out)?;
        ask_first(c, project, &before, consent.accept_access_ends).await?;
        let data = gone.map_or(json!({}), |m| json!({ "before": values(&m) }));
        record(
            c,
            audit(
                &p,
                "milestone.deleted",
                Some(id.as_uuid()),
                project,
                data,
                now,
            ),
        )
        .await?;
        Ok::<_, ApiError>(plan_status)
    })
    .await?;
    Ok(Json(EditResult { plan_status }))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReorderBody {
    /// Every milestone of the project, in the new order.
    pub ids: Vec<Uuid>,
}

#[utoipa::path(
    post, path = "/api/projects/{id}/milestones/reorder", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = ReorderBody,
    responses((status = 200, body = EditResult), (status = 404), (status = 422))
)]
async fn reorder(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<ReorderBody>, JsonRejection>,
) -> Result<Json<EditResult>, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::MilestoneEdit, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let ids: Vec<MilestoneId> = body.ids.into_iter().map(MilestoneId).collect();
    let now = state.clock.now();
    let plan_status = with_user(&state.db, p.user_id, async |c| {
        let out = db::milestones::reorder(c, project, &ids, now).await?;
        let plan_status = edit_result(out)?;
        // UX D4: putting rows in order by hand is the order by hand from now on.
        db::projects::set_milestone_order(c, project, "manual").await?;
        record(
            c,
            audit(
                &p,
                "milestone.reordered",
                None,
                project,
                json!({ "count": ids.len() }),
                now,
            ),
        )
        .await?;
        Ok::<_, ApiError>(plan_status)
    })
    .await?;
    Ok(Json(EditResult { plan_status }))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MilestoneOrderBody {
    /// `date`: by start date, Final delivery last (sorted now and after every change); `manual`:
    /// as it stands, moved by hand.
    pub order: String,
}

/// UX D4: how the plan's milestones are ordered. Choosing date order sorts them now, with the same
/// rules as a reorder by hand (a sent plan is taken back when client milestones change places).
#[utoipa::path(
    put, path = "/api/projects/{id}/milestones/order", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = MilestoneOrderBody,
    responses((status = 200, body = EditResult), (status = 404), (status = 422))
)]
async fn set_order(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<MilestoneOrderBody>, JsonRejection>,
) -> Result<Json<EditResult>, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::MilestoneEdit, project)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.order != "date" && body.order != "manual" {
        return Err(ApiError::Unprocessable("bad_order"));
    }
    let now = state.clock.now();
    let plan_status = with_user(&state.db, p.user_id, async |c| {
        let Some(row) = db::projects::get_studio(c, project).await? else {
            return Err(ApiError::NotFound);
        };
        let mut plan_status = PlanStatus::parse(&row.plan_status).unwrap_or(PlanStatus::Draft);
        if body.order == "date" {
            let mut rows = db::milestones::list_studio(c, project).await?;
            rows.sort_by_key(|m| {
                (
                    m.kind == MilestoneKind::Delivery,
                    m.planned_start,
                    m.planned_end,
                    m.position,
                )
            });
            let ids: Vec<MilestoneId> = rows.iter().map(|m| m.id).collect();
            plan_status = edit_result(db::milestones::reorder(c, project, &ids, now).await?)?;
        }
        db::projects::set_milestone_order(c, project, &body.order).await?;
        record(
            c,
            audit(
                &p,
                "milestone.order_set",
                None,
                project,
                json!({ "order": body.order }),
                now,
            ),
        )
        .await?;
        Ok::<_, ApiError>(plan_status)
    })
    .await?;
    Ok(Json(EditResult { plan_status }))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AssigneesBody {
    pub user_ids: Vec<Uuid>,
    /// STUDIO-2: the Lead agreed that this change ends the named people's access to the
    /// project (asked through `409 access_ends`, like the schedule's `removes_access`).
    #[serde(default)]
    pub accept_access_ends: bool,
}

/// `409 access_ends`: the change takes away these people's last assignment on the project, so
/// their access ends. Nothing was saved; send it again with `accept_access_ends: true`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AccessEnds {
    /// Always `access_ends`.
    pub error: String,
    pub people: Vec<PersonRef>,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/milestones/{mid}/assignees", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("mid" = uuid::Uuid, Path, description = "Milestone id")),
    request_body = AssigneesBody,
    responses((status = 204), (status = 404), (status = 409, body = AccessEnds), (status = 422))
)]
async fn assign(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_milestone)): Path<(String, String)>,
    body: Result<Json<AssigneesBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::TaskAssign, project)?;
    let id: MilestoneId = parse_id(&raw_milestone)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    // The same person twice is one person; only more than the limit of different people is
    // refused, with its own code (FUZZ-9).
    let mut distinct: Vec<uuid::Uuid> = Vec::with_capacity(body.user_ids.len());
    for id in body.user_ids {
        if !distinct.contains(&id) {
            distinct.push(id);
        }
    }
    if distinct.len() > MAX_ASSIGNEES {
        return Err(ApiError::Unprocessable("too_many_assignees"));
    }
    let users: Vec<UserId> = distinct.into_iter().map(UserId).collect();
    let now = state.clock.now();
    let accept = body.accept_access_ends;
    with_user(&state.db, p.user_id, async |c| {
        owned(c, project, id).await?;
        let today = now.with_timezone(&domain::clock::studio_tz()).date_naive();
        let before: Vec<uuid::Uuid> = sqlx::query_scalar(
            "select user_id from app.milestone_assignees where milestone_id = $1",
        )
        .bind(id.as_uuid())
        .fetch_all(&mut *c)
        .await?;
        match db::milestones::set_assignees_consented(c, id, &users, accept, today, p.user_id, now)
            .await?
        {
            AssignOutcome::Applied => {}
            AssignOutcome::AccessEnds(people) => {
                let ids: Vec<Uuid> = people.iter().map(|u| u.as_uuid()).collect();
                return Err(ApiError::AccessEnds(people_named(c, &ids).await?));
            }
            AssignOutcome::NotFound => return Err(ApiError::NotFound),
            AssignOutcome::Refused(code) => return Err(ApiError::Unprocessable(code)),
        }
        // QA-6: one entry per person added, naming them (`to`), so the notifier tells each of
        // them (the schedule's shape); a change that adds nobody is recorded once.
        let added: Vec<&UserId> = users
            .iter()
            .filter(|u| !before.contains(&u.as_uuid()))
            .collect();
        // The people taken off are named too (`from`), so each is told it is no longer theirs.
        let removed: Vec<uuid::Uuid> = before
            .iter()
            .filter(|b| !users.iter().any(|u| u.as_uuid() == **b))
            .copied()
            .collect();
        for gone in &removed {
            record(
                c,
                audit(
                    &p,
                    "milestone.assigned",
                    Some(id.as_uuid()),
                    project,
                    json!({
                        "project": project, "source": "planning", "from": gone,
                        "count": users.len(),
                    }),
                    now,
                ),
            )
            .await?;
        }
        if added.is_empty() && removed.is_empty() {
            record(
                c,
                audit(
                    &p,
                    "milestone.assigned",
                    Some(id.as_uuid()),
                    project,
                    json!({ "project": project, "count": users.len() }),
                    now,
                ),
            )
            .await?;
        }
        for u in added {
            record(
                c,
                audit(
                    &p,
                    "milestone.assigned",
                    Some(id.as_uuid()),
                    project,
                    json!({
                        "project": project, "source": "planning", "to": u,
                        "count": users.len(),
                    }),
                    now,
                ),
            )
            .await?;
        }
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusBody {
    pub status: WorkStatus,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/milestones/{mid}/status", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("mid" = uuid::Uuid, Path, description = "Milestone id")),
    request_body = StatusBody,
    responses((status = 204), (status = 404), (status = 422))
)]
async fn set_status(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_milestone)): Path<(String, String)>,
    body: Result<Json<StatusBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::TaskEdit, project)?;
    let id: MilestoneId = parse_id(&raw_milestone)?;
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    with_user(&state.db, p.user_id, async |c| {
        owned(c, project, id).await?;
        match db::milestones::set_status(c, id, body.status, now).await? {
            StatusOutcome::Applied => {}
            StatusOutcome::NotFound => return Err(ApiError::NotFound),
            StatusOutcome::Refused(code) => return Err(ApiError::Unprocessable(code)),
        }
        record(
            c,
            audit(
                &p,
                "milestone.status",
                Some(id.as_uuid()),
                project,
                json!({ "status": body.status }),
                now,
            ),
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        list, assignable, create, update, remove, reorder, set_order, assign, set_status
    ),
    components(schemas(
        PersonRef,
        AssignablePerson,
        MilestoneStudioView,
        MilestoneClientView,
        MilestoneListDoc,
        EditResult,
        CreatedMilestone,
        CreateMilestone,
        UpdateMilestone,
        ExpectedDates,
        ReorderBody,
        MilestoneOrderBody,
        AssigneesBody,
        StatusBody,
        AccessEnds
    ))
)]
pub struct Doc;
