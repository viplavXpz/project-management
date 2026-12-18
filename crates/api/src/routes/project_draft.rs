//! A whole new project from one document (AI helper plan, Phase 1; `crate::draft`).
//!
//! - `POST /api/projects/draft/preview` (`project.create`): `200` [`DraftPreview`]. Writes
//!   nothing (a read-only transaction, as the person): the plan worked back from the delivery
//!   date over the studio's working days, the template and settings it would use (what the draft
//!   left out is the studio's usual, listed in `assumed`), the people with how busy they are, and
//!   every problem in place (`issues`, blocking or not, each naming its field) with suggestions.
//! - `POST /api/projects/draft` (`project.create`; each part with its own right: `milestone.edit`
//!   for the person's own milestones, `task.assign` for people on them, `client.invite` for
//!   client people, `version.share` for sharing and QC): `201` [`DraftCreated`]. The same
//!   evaluation runs again inside one transaction, then the company (a prospect becomes a client,
//!   a new one is made), the project, its plan, the people on it, sharing and QC, the brief note
//!   and the client people's invitations are written, with the audit entries today's routes
//!   write. Any refusal rolls all of it back: `422 {"error":"draft_invalid","issues":[...]}`
//!   (`DraftRefused`), naming the field. Nothing reaches the client: invitations go with the plan
//!   when it is sent. `429 rate_limited` past the invitation limit.
//!
//! - `GET /api/projects/draft/{id}` (`project.create`): `200` [`HelperDraft`], a draft the AI
//!   helper filled in from what the person described (`draft::helper`), theirs alone (`404` for
//!   anyone else's or none), with which parts the helper filled in and a fresh preview. `410
//!   draft_expired` past its day. Its `draft.helper_draft_id` is its own id: a Create with it
//!   marks every audit entry "via the helper" and remembers the project on the stored draft
//!   (an id that is not one of the person's own drafts is the blocking `unknown_helper_draft`).
//! - `PUT /api/projects/draft/{id}` (`project.create`, [`SaveDraft`]): the Create screen saves the
//!   person's own edits back to the stored draft, so the helper's next change is made on them.
//!   `version` is the one the screen last read or wrote: `409 draft_changed` when the draft was
//!   written since (by the helper, or another tab), and nothing is saved: the screen reads it
//!   again and puts both together. `200` [`DraftSaved`] with the next version; the day it lasts
//!   starts again. `404` for anyone else's, `409 draft_used` once it made a project, `410
//!   draft_expired` past its day, `422 draft_too_big`. Only the person's own draft is written:
//!   no project, nothing sent.
//! - `POST /api/projects/draft/store` (`project.create`): `201` [`DraftSaved`]: what is on the
//!   Create screen becomes a stored draft, when the person asks the helper to go on from a page
//!   they began by hand.
//!
//! `POST /api/projects` keeps its short body exactly as it was (`routes::projects`).

use axum::{
    Json, Router,
    extract::Path,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, Duration, NaiveDate, Utc};
use db::audit::{AuditEntry, record};
use db::milestones::{AssignOutcome, EditOutcome, MilestoneInput};
use db::projects::NewProject;
use db::tx::{with_user, with_user_read_only};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{ClientCompanyId, MilestoneId, ProjectId};
use domain::planning::today_ist;
use domain::principal::Principal;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{
    AppState,
    draft::{
        CompanyPick, DraftIssue, DraftPreview, ProjectDraft, Ready, code_of, evaluate,
        helper::LIFETIME_HOURS, studio_side,
    },
    error::ApiError,
    extract::Authed,
    scope::require,
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/draft/preview", post(preview))
        .route("/api/projects/draft", post(create))
        .route("/api/projects/draft/store", post(store))
        .route("/api/projects/draft/{id}", get(helper_draft).put(save))
}

/// The largest draft kept, as JSON: far more than a plan of 60 milestones needs.
const MAX_STORED_BYTES: usize = 128 * 1024;
/// The most marks kept on a draft.
const MAX_MARKS: usize = 200;

/// A draft the helper filled in, as the Create screen opens it.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct HelperDraft {
    pub id: Uuid,
    /// The draft, ready to edit and send to preview and Create (`helper_draft_id` is this id).
    pub draft: ProjectDraft,
    /// The parts of `draft` the helper filled in, to mark on the screen (`company`, `name`,
    /// `delivery_date`, `template_id`, `milestones[2]` (its name, kind or dates),
    /// `milestones[2].people`, `client_people[0]`, `round_limit`, ...). What the preview lists in
    /// `assumed` is the studio's usual instead.
    pub helper_fields: Vec<String>,
    /// What the helper was given that it could not use, and why.
    pub notes: Vec<crate::draft::resolve::ResolveNote>,
    /// The draft as Create would make it now, judged with the person's rights.
    pub preview: DraftPreview,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// The project the person already created from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_id: Option<Uuid>,
    /// Goes up by one each time the draft is written (by the helper, or a save from the screen).
    pub version: i32,
}

/// The Create screen's draft, saved as the person edited it.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveDraft {
    /// The version the edits were made on. Not read when a draft is stored for the first time.
    #[serde(default)]
    pub version: i32,
    pub draft: ProjectDraft,
    /// The parts that still hold what the helper filled in, as `HelperDraft.helper_fields` names
    /// them. The person's own are not among them.
    #[serde(default)]
    pub helper_fields: Vec<String>,
}

/// A draft as it is stored now.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftSaved {
    pub id: Uuid,
    pub version: i32,
    pub expires_at: DateTime<Utc>,
}

#[utoipa::path(
    get, path = "/api/projects/draft/{id}", tag = "projects", operation_id = "project_draft_helper",
    security(("session" = [])),
    params(("id" = Uuid, Path, description = "The stored draft's id")),
    responses((status = 200, body = HelperDraft), (status = 404), (status = 410, description = "draft_expired"))
)]
async fn helper_draft(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<HelperDraft>, ApiError> {
    studio_side(&p)?;
    require(&p, Cap::ProjectCreate)?;
    let id: Uuid = raw.parse().map_err(|_| ApiError::NotFound)?;
    let now = state.clock.now();
    let domain = state.config.google_workspace_domain.clone();
    with_user_read_only(&state.db, p.user_id, async |c| {
        let row = db::assistant::draft(c, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        if row.expires_at <= now {
            return Err(ApiError::Gone("draft_expired"));
        }
        let mut draft: ProjectDraft =
            serde_json::from_value(row.draft).map_err(|_| ApiError::Internal("stored draft"))?;
        draft.helper_draft_id = Some(row.id);
        let preview = evaluate(c, &p, &domain, &draft, now).await?.preview;
        Ok(Json(HelperDraft {
            id: row.id,
            draft,
            helper_fields: serde_json::from_value(row.helper_fields).unwrap_or_default(),
            notes: serde_json::from_value(row.notes).unwrap_or_default(),
            preview,
            created_at: row.created_at,
            expires_at: row.expires_at,
            project_id: row.project_id,
            version: row.version,
        }))
    })
    .await
}

/// The draft as it is stored: without the id it carries on the screen, and of a size to keep.
fn to_store(mut draft: ProjectDraft) -> Result<serde_json::Value, ApiError> {
    draft.helper_draft_id = None;
    let value = serde_json::to_value(&draft).map_err(|_| ApiError::Internal("draft json"))?;
    if value.to_string().len() > MAX_STORED_BYTES {
        return Err(ApiError::Unprocessable("draft_too_big"));
    }
    Ok(value)
}

/// The marks the screen sends back, against the draft they were on (`was`): one on a plain field
/// stays only while the field holds what the helper put there. One on a row of the plan or a
/// person at the client goes where the screen moved it.
fn marks_kept(
    sent: Vec<String>,
    had: &[String],
    was: &serde_json::Value,
    now: &serde_json::Value,
) -> Vec<String> {
    let row = |m: &str| {
        let rest = m
            .strip_prefix("milestones[")
            .map(|r| r.strip_suffix(".people").unwrap_or(r))
            .or_else(|| m.strip_prefix("client_people["));
        rest.and_then(|r| r.strip_suffix(']'))
            .is_some_and(|n| n.len() <= 3 && n.parse::<usize>().is_ok())
    };
    let mut out: Vec<String> = Vec::new();
    for m in sent.into_iter().take(MAX_MARKS) {
        let stays = row(&m) || (had.contains(&m) && was.get(&m) == now.get(&m));
        if stays && !out.contains(&m) {
            out.push(m);
        }
    }
    out
}

#[utoipa::path(
    put, path = "/api/projects/draft/{id}", tag = "projects", operation_id = "project_draft_save",
    security(("session" = [])),
    params(("id" = Uuid, Path, description = "The stored draft's id")),
    request_body = SaveDraft,
    responses((status = 200, body = DraftSaved), (status = 400), (status = 404),
              (status = 409, description = "draft_changed, draft_used"),
              (status = 410, description = "draft_expired"),
              (status = 422, description = "draft_too_big"))
)]
async fn save(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<SaveDraft>, JsonRejection>,
) -> Result<Json<DraftSaved>, ApiError> {
    studio_side(&p)?;
    require(&p, Cap::ProjectCreate)?;
    let id: Uuid = raw.parse().map_err(|_| ApiError::NotFound)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let draft = to_store(body.draft)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let row = db::assistant::lock_draft(c, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        if row.project_id.is_some() {
            return Err(ApiError::Conflict("draft_used"));
        }
        if row.expires_at <= now {
            return Err(ApiError::Gone("draft_expired"));
        }
        if row.version != body.version {
            return Err(ApiError::Conflict("draft_changed"));
        }
        let had: Vec<String> =
            serde_json::from_value(row.helper_fields.clone()).unwrap_or_default();
        let marks = marks_kept(body.helper_fields, &had, &row.draft, &draft);
        let next = db::assistant::Draft {
            helper_fields: serde_json::json!(marks),
            draft,
            expires_at: now + Duration::hours(LIFETIME_HOURS),
            ..row
        };
        let version = db::assistant::update_draft(c, &next)
            .await?
            .ok_or(ApiError::Conflict("draft_changed"))?;
        Ok(Json(DraftSaved {
            id,
            version,
            expires_at: next.expires_at,
        }))
    })
    .await
}

#[utoipa::path(
    post, path = "/api/projects/draft/store", tag = "projects", operation_id = "project_draft_store",
    security(("session" = [])),
    request_body = SaveDraft,
    responses((status = 201, body = DraftSaved), (status = 400), (status = 404),
              (status = 422, description = "draft_too_big"))
)]
async fn store(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<SaveDraft>, JsonRejection>,
) -> Result<Response, ApiError> {
    studio_side(&p)?;
    require(&p, Cap::ProjectCreate)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    let row = db::assistant::Draft {
        id: Uuid::now_v7(),
        named: json!({}),
        draft: to_store(body.draft)?,
        notes: json!([]),
        // Typed by the person: the helper filled in none of it.
        helper_fields: json!([]),
        created_at: now,
        expires_at: now + Duration::hours(LIFETIME_HOURS),
        project_id: None,
        version: 1,
    };
    with_user(&state.db, p.user_id, async |c| {
        db::assistant::insert_draft(c, p.studio_id, p.user_id, &row).await
    })
    .await?;
    let saved = DraftSaved {
        id: row.id,
        version: row.version,
        expires_at: row.expires_at,
    };
    Ok((StatusCode::CREATED, Json(saved)).into_response())
}

/// `422`: the draft cannot be created; nothing was written.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftRefused {
    /// Always `draft_invalid`.
    pub error: String,
    /// The blocking problems, each naming its part of the draft.
    pub issues: Vec<DraftIssue>,
}

/// The project a draft made.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DraftCreated {
    pub id: Uuid,
    pub code: String,
    pub company_id: Uuid,
    pub milestones: u32,
    /// Client people invited; their invitations go with the plan when it is sent.
    pub invitations: u32,
    /// Always `false`: nothing reaches the client until the plan is sent.
    pub client_notified: bool,
    /// The draft's problems that did not stop it (a delivery too soon, someone busy).
    pub warnings: Vec<DraftIssue>,
}

#[utoipa::path(
    post, path = "/api/projects/draft/preview", tag = "projects", operation_id = "project_draft_preview",
    security(("session" = [])),
    request_body = ProjectDraft,
    responses((status = 200, body = DraftPreview), (status = 400), (status = 404))
)]
async fn preview(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<ProjectDraft>, JsonRejection>,
) -> Result<Json<DraftPreview>, ApiError> {
    studio_side(&p)?;
    require(&p, Cap::ProjectCreate)?;
    let Json(draft) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    let domain = state.config.google_workspace_domain.clone();
    let evaluated = with_user_read_only(&state.db, p.user_id, async |c| {
        evaluate(c, &p, &domain, &draft, now).await
    })
    .await?;
    Ok(Json(evaluated.preview))
}

#[utoipa::path(
    post, path = "/api/projects/draft", tag = "projects", operation_id = "project_draft_create",
    security(("session" = [])),
    request_body = ProjectDraft,
    responses((status = 201, body = DraftCreated), (status = 400), (status = 404),
              (status = 422, body = DraftRefused), (status = 429))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<ProjectDraft>, JsonRejection>,
) -> Result<Response, ApiError> {
    studio_side(&p)?;
    require(&p, Cap::ProjectCreate)?;
    let Json(draft) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    let domain = state.config.google_workspace_domain.clone();
    // A draft that cannot be created is refused before anything is counted.
    let first = with_user_read_only(&state.db, p.user_id, async |c| {
        evaluate(c, &p, &domain, &draft, now).await
    })
    .await?;
    let invitations = match first.ready {
        Some(ready) => ready.persons.len(),
        None => {
            let blocking = first.preview.issues.into_iter().filter(|i| i.blocking);
            return Err(ApiError::Draft(blocking.collect()));
        }
    };
    // Each invitation is counted whatever becomes of the project, as on the invitation route: in
    // its own transaction, so a refusal below does not give the attempts back.
    if invitations > 0 {
        let allowed = with_user(&state.db, p.user_id, async |c| {
            for _ in 0..invitations {
                if !db::invitations::reserve_request(c, now).await? {
                    return Ok::<_, sqlx::Error>(false);
                }
            }
            Ok(true)
        })
        .await?;
        if !allowed {
            return Err(ApiError::RateLimited);
        }
    }
    // The same evaluation again, in the transaction that writes. A draft the helper filled in
    // marks every audit entry of it "via the helper" (`app.via_assistant`, as a card's lines do).
    let from_helper = draft.helper_draft_id;
    let writing = with_user(&state.db, p.user_id, async |c| {
        let evaluated = evaluate(c, &p, &domain, &draft, now).await?;
        let (warnings, blocking): (Vec<DraftIssue>, Vec<DraftIssue>) = evaluated
            .preview
            .issues
            .into_iter()
            .partition(|i| !i.blocking);
        let Some(ready) = evaluated.ready else {
            return Err(ApiError::Draft(blocking));
        };
        let made = write(c, &p, ready, warnings, today_ist(now), now).await?;
        // Two tabs pressing Create at once: the draft makes one project, the other is refused.
        if let Some(helper) = from_helper
            && !db::assistant::set_draft_project(c, helper, made.id).await?
        {
            let used = DraftIssue::new("draft_used", "helper_draft_id", true);
            return Err(ApiError::Draft(vec![used]));
        }
        Ok(made)
    });
    let made = if from_helper.is_some() {
        db::tx::run_via_assistant(writing).await?
    } else {
        writing.await?
    };
    Ok((StatusCode::CREATED, Json(made)).into_response())
}

/// A refusal of one part, as a draft issue naming it; anything else as it is.
fn at(field: impl Into<String>) -> impl FnOnce(ApiError) -> ApiError {
    let field = field.into();
    move |e| match code_of(&e) {
        Some(code) => ApiError::Draft(vec![DraftIssue::new(code, field, true)]),
        None => e,
    }
}

fn company_fail(e: db::companies::Fail) -> ApiError {
    use db::companies::Fail;
    match e {
        Fail::NameTaken => ApiError::Conflict("name_taken"),
        Fail::NotFound | Fail::InvalidName => ApiError::Unprocessable("unknown_company"),
        Fail::Db(d) => d.into(),
    }
}

fn entry(
    p: &Principal,
    action: &'static str,
    target_type: &'static str,
    target: Uuid,
    data: serde_json::Value,
    now: DateTime<Utc>,
) -> AuditEntry {
    AuditEntry {
        actor: Some(p.user_id),
        preview_of: p.preview_of,
        action,
        target_type,
        target_id: Some(target),
        data,
        at: now,
    }
}

/// Write a ready draft, in the caller's transaction: any error rolls all of it back.
async fn write(
    c: &mut PgConnection,
    p: &Principal,
    r: Ready,
    warnings: Vec<DraftIssue>,
    today: NaiveDate,
    now: DateTime<Utc>,
) -> Result<DraftCreated, ApiError> {
    use db::companies as co;
    // The company.
    let company = match r.company {
        CompanyPick::Existing(company) => {
            crate::routes::projects::became_client(c, p, &company, now, company_fail)
                .await
                .map_err(at("company"))?;
            company
        }
        CompanyPick::New(new) => {
            let id = match co::create(c, &new, now).await {
                Ok(id) => Some(id),
                // Made by someone else a moment ago: that one.
                Err(co::Fail::NameTaken) => None,
                Err(e) => return Err(at("company.name")(company_fail(e))),
            };
            match id {
                Some(id) => {
                    let (made, _) = co::get(c, id).await?.ok_or(ApiError::NotFound)?;
                    record(
                        c,
                        entry(
                            p,
                            "company.created",
                            "company",
                            made.id,
                            json!({ "name": made.name, "client": true }),
                            now,
                        ),
                    )
                    .await?;
                    made
                }
                None => {
                    let found = co::named(c, &new.name).await?.into_iter().next().ok_or(
                        ApiError::Draft(vec![DraftIssue::new("name_taken", "company.name", true)]),
                    )?;
                    crate::routes::projects::became_client(c, p, &found, now, company_fail)
                        .await
                        .map_err(at("company"))?;
                    found
                }
            }
        }
    };

    // The project.
    let id = ProjectId::new();
    let new = NewProject {
        id,
        company: ClientCompanyId(company.id),
        code: r.code.as_deref().unwrap_or_default(),
        name: &r.name,
        job_type: r.settings.job_type.as_deref(),
        round_limit: r.settings.round_limit,
        round_mode: &r.settings.round_mode,
        feedback_send_mode: &r.settings.feedback_send_mode,
        now,
    };
    let taken = || ApiError::Draft(vec![DraftIssue::new("code_taken", "code", true)]);
    let code = match &r.code {
        Some(code) => {
            if !db::projects::insert(c, &new).await? {
                return Err(taken());
            }
            code.clone()
        }
        None => {
            let stem = db::projects::code_stem(&company.name, today);
            db::projects::insert_with_code(c, &new, &stem)
                .await?
                .ok_or_else(taken)?
        }
    };
    // An artist joins the project they made before its plan is written (as on `POST
    // /api/projects`), so the plan and the people below are written on a project they reach.
    db::projects::join_created(c, id).await?;
    let me = crate::routes::projects::as_creator(p, id);

    // The plan.
    let mut milestones = Vec::with_capacity(r.rows.len());
    for (i, row) in r.rows.iter().enumerate() {
        let mid = MilestoneId::new();
        let input = MilestoneInput {
            name: &row.name,
            kind: row.kind,
            planned_start: row.start,
            planned_end: row.end,
        };
        match db::milestones::create(c, id, mid, &input, now).await? {
            EditOutcome::Applied { .. } => milestones.push(mid),
            EditOutcome::Refused(code) => {
                return Err(ApiError::Draft(vec![DraftIssue::new(
                    code,
                    format!("milestones[{i}]"),
                    true,
                )]));
            }
            EditOutcome::NotFound => return Err(ApiError::NotFound),
        }
    }

    // The people on it. The named ones as `PUT …/assignees` puts them (one entry each, so each
    // is told); an artist who made the project is on every milestone (UX 10.6), as on `POST
    // /api/projects`.
    for (i, (row, mid)) in r.rows.iter().zip(&milestones).enumerate() {
        let field = format!("milestones[{i}].people");
        let mut users = row.named.clone();
        if r.creator_on_all && !users.contains(&p.user_id) {
            users.push(p.user_id);
        }
        if users.is_empty() {
            continue;
        }
        if !row.named.is_empty() && !can(&me, Cap::TaskAssign, Some(id)) {
            return Err(ApiError::Draft(vec![DraftIssue::new(
                "not_allowed",
                field,
                true,
            )]));
        }
        match db::milestones::set_assignees(c, *mid, &users, today, p.user_id, now).await? {
            AssignOutcome::Applied => {}
            AssignOutcome::NotFound => return Err(ApiError::NotFound),
            AssignOutcome::Refused(code) => {
                return Err(ApiError::Draft(vec![DraftIssue::new(code, field, true)]));
            }
            // Never with consent given; refused all the same.
            AssignOutcome::AccessEnds(_) => {
                return Err(ApiError::Draft(vec![DraftIssue::new(
                    "access_ends",
                    field,
                    true,
                )]));
            }
        }
        for u in &row.named {
            record(
                c,
                entry(
                    p,
                    "milestone.assigned",
                    "milestone",
                    mid.as_uuid(),
                    json!({
                        "project": id, "source": "planning", "to": u, "count": users.len(),
                    }),
                    now,
                ),
            )
            .await?;
        }
    }

    // Sharing and QC, when they differ from a new project's.
    if r.settings.share_by != "artist" || r.settings.qc_required {
        match db::share_queue::set_sharing(
            c,
            id,
            &r.settings.share_by,
            r.settings.qc_required,
            p.user_id,
            now,
        )
        .await?
        {
            db::versions::Outcome::Done(()) => {}
            db::versions::Outcome::NotFound => return Err(ApiError::NotFound),
            db::versions::Outcome::Refused(code) => {
                return Err(ApiError::Draft(vec![DraftIssue::new(
                    code, "share_by", true,
                )]));
            }
        }
    }
    if let Some(note) = &r.brief_note {
        db::projects::set_brief_note(c, id, note).await?;
    }
    if let Some(t) = &r.template {
        db::templates::mark_used(c, t.id, now).await?;
    }
    record(
        c,
        entry(
            p,
            "project.created",
            "project",
            id.as_uuid(),
            json!({
                "code": code,
                "template": r.template.as_ref().map(|t| t.id.as_uuid()),
                "delivery_date": r.delivery,
                "source": "draft",
                "milestones": milestones.len(),
                "client_people": r.persons.len(),
            }),
            now,
        ),
    )
    .await?;

    // The people at the client: invited now, told when the plan is sent.
    for (i, person) in &r.persons {
        crate::routes::projects::invite_person(
            c,
            &me,
            id,
            ClientCompanyId(company.id),
            person,
            now,
        )
        .await
        .map_err(at(format!("client_people[{i}]")))?;
    }

    Ok(DraftCreated {
        id: id.as_uuid(),
        code,
        company_id: company.id,
        milestones: u32::try_from(milestones.len()).unwrap_or(u32::MAX),
        invitations: u32::try_from(r.persons.len()).unwrap_or(u32::MAX),
        client_notified: false,
        warnings,
    })
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(preview, create, helper_draft, save, store),
    components(schemas(
        ProjectDraft,
        HelperDraft,
        SaveDraft,
        DraftSaved,
        crate::draft::resolve::ResolveNote,
        crate::draft::DraftCompany,
        crate::draft::DraftMilestone,
        crate::draft::DraftAssignment,
        crate::draft::DraftClientPerson,
        DraftIssue,
        crate::draft::DraftSuggestion,
        crate::draft::DraftCompanyView,
        crate::draft::DraftTemplateView,
        crate::draft::DraftSettings,
        crate::draft::DraftPersonView,
        crate::draft::DraftPlanRow,
        crate::draft::DraftCandidate,
        crate::draft::DraftClientView,
        DraftPreview,
        DraftRefused,
        DraftCreated
    ))
)]
pub struct Doc;
