//! The schedule fixture for the browser tests (Plan 5; cargo feature `test-endpoints` only,
//! never in a release build, and only for a local origin like every destructive test endpoint).
//!
//! `POST /api/test/schedule-fixture {size: "small" | "big"}` adds to the studio that
//! `POST /api/test/seed` created (call the seed first). Dates are relative to the server's
//! "today" (IST).
//!
//! - **small**: the seed's Lead (Lena), three artists (Meera and Ravi, and Kavya, a freelancer
//!   whose access ends in 10 days) and three projects:
//!   - SCH-A "Lumen film": confirmed, its client dates recorded on a call; a change waits for
//!     the client on its delivery; an unassigned task;
//!   - SCH-B "Orbit spot": Sent; its Animation overlaps Meera's Modelling on SCH-A (one
//!     double-booking);
//!   - SCH-C "Atlas reel": a Draft without any client login; an unassigned milestone.
//!
//!   Plus one holiday ("Studio holiday", today + 3).
//! - **big** (the budgets table): 30 artists and 250 projects spread over 14 months, 8
//!   milestones each, half of them split into 3 tasks (2,000 milestones and 3,000 tasks), all
//!   assigned.
//!
//! Answers the ids and emails the tests need.

use axum::{Json, Router, extract::State, routing::post};
use chrono::{Duration, NaiveDate};
use db::date_changes::{Asked, RequestInput, RequestOutcome};
use db::plans::{RecordConfirmOutcome, SeenDate, SendOutcome};
use db::testing::StudioFixture;
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{MilestoneId, ProjectId, StudioId, UserId};
use domain::on_behalf::{Agreement, Channel};
use domain::planning::{MilestoneKind, today_ist};
use domain::principal::{ProjectScope, Side};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/test/schedule-fixture", post(schedule_fixture))
}

#[derive(Deserialize)]
struct FixtureBody {
    /// `small | big`.
    size: String,
    /// small only (S3): also "Pia", a planner whose custom role has every Lead right except
    /// `client_decision.record` (she may ask the client, not record their agreement).
    #[serde(default)]
    planner: bool,
}

async fn owner_pool(state: &AppState) -> Result<PgPool, ApiError> {
    if !crate::test_support::allowed_origin(&state.config.app_origin)
        || state.config.migrator_database_url.is_empty()
    {
        return Err(ApiError::NotFound);
    }
    Ok(PgPoolOptions::new()
        .max_connections(2)
        .connect(&state.config.migrator_database_url)
        .await?)
}

/// The studio the seed made, and its built-in roles by key.
async fn studio_and_roles(admin: &PgPool) -> Result<(StudioId, Vec<(String, Uuid)>), ApiError> {
    let studio: Uuid =
        sqlx::query_scalar("select id from app.studios order by created_at desc, id desc limit 1")
            .fetch_optional(admin)
            .await?
            .ok_or(ApiError::Unprocessable("no_studio"))?;
    let roles: Vec<(String, Uuid)> =
        sqlx::query_as("select builtin_key, id from app.roles where studio_id = $1 and is_builtin")
            .bind(studio)
            .fetch_all(admin)
            .await?;
    Ok((StudioId(studio), roles))
}

fn role(roles: &[(String, Uuid)], key: &str) -> Result<domain::ids::RoleId, ApiError> {
    roles
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, id)| domain::ids::RoleId(*id))
        .ok_or(ApiError::Unprocessable("no_builtin_roles"))
}

async fn schedule_fixture(
    State(state): State<AppState>,
    Json(body): Json<FixtureBody>,
) -> Result<Json<Value>, ApiError> {
    match body.size.as_str() {
        "small" => small(&state, body.planner).await,
        "big" => big(&state).await,
        _ => Err(ApiError::Unprocessable("unknown_size")),
    }
}

/// Whole-milestone assignees, and the studio membership that gives them the project.
async fn assign_whole(
    s: &StudioFixture,
    project: ProjectId,
    milestone: MilestoneId,
    user: UserId,
) -> Result<(), ApiError> {
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(milestone.as_uuid())
    .bind(user.as_uuid())
    .bind(s.id.as_uuid())
    .bind(project.as_uuid())
    .execute(&s.admin)
    .await?;
    member(s, project, user).await
}

async fn member(s: &StudioFixture, project: ProjectId, user: UserId) -> Result<(), ApiError> {
    sqlx::query(
        "insert into app.project_members (project_id, user_id, studio_id, role_id, status) \
         values ($1, $2, $3, null, 'active') on conflict do nothing",
    )
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .bind(s.id.as_uuid())
    .execute(&s.admin)
    .await?;
    Ok(())
}

pub(crate) async fn small(state: &AppState, with_planner: bool) -> Result<Json<Value>, ApiError> {
    let admin = owner_pool(state).await?;
    let (studio, roles) = studio_and_roles(&admin).await?;
    let s = StudioFixture {
        admin: admin.clone(),
        id: studio,
    };
    let now = state.clock.now();
    let today = today_ist(now);
    let day = |n: i64| today + Duration::days(n);

    let (lead, lead_email): (Uuid, String) = sqlx::query_as(
        "select u.id, coalesce(u.email::text, '') from app.users u \
         join app.studio_memberships m on m.user_id = u.id \
         join app.roles r on r.id = m.role_id \
         where u.studio_id = $1 and r.builtin_key = 'lead' and u.status = 'active' \
         order by u.created_at, u.id limit 1",
    )
    .bind(studio.as_uuid())
    .fetch_optional(&admin)
    .await?
    .ok_or(ApiError::Unprocessable("no_lead"))?;
    let lead = UserId(lead);
    // "Artist (limited)": the fixture's artists have no Lead's rights (see `limited_artist`).
    let artist = s.limited_artist().await?;
    let freelancer = role(&roles, "freelancer")?;
    let meera = s.staff("Meera", "meera@xperie.nz", artist).await?;
    let ravi = s.staff("Ravi", "ravi@xperie.nz", artist).await?;
    let kavya = s
        .freelancer("Kavya", "kavya@xperie.nz", freelancer, day(10))
        .await?;
    let company = s.client_company("Lumen Studios").await?;
    let planner = if with_planner {
        let caps: Vec<Cap> = studio_offerable_caps()
            .into_iter()
            .filter(|c| *c != Cap::ClientDecisionRecord)
            .collect();
        let role = s
            .role(Side::Studio, "Planner", Some(ProjectScope::All), &caps)
            .await?;
        Some(s.staff("Pia", "pia@xperie.nz", role).await?)
    } else {
        None
    };

    // SCH-A: confirmed (recorded on a call), a change waiting on its delivery.
    let a = s.project(company, "SCH-A", "Lumen film").await?;
    let a_model = s
        .milestone(a, 0, "Modelling", MilestoneKind::Internal, day(-5), day(4))
        .await?;
    assign_whole(&s, a, a_model, meera).await?;
    let a_review = s
        .milestone(a, 1, "Layout review", MilestoneKind::Review, day(5), day(9))
        .await?;
    assign_whole(&s, a, a_review, meera).await?;
    let a_delivery = s
        .milestone(
            a,
            2,
            "Final delivery",
            MilestoneKind::Delivery,
            day(10),
            day(16),
        )
        .await?;
    let lighting = s
        .task(a_delivery, 0, "Lighting", day(10), day(13), Some(ravi))
        .await?;
    member(&s, a, ravi).await?;
    let comp = s
        .task(a_delivery, 1, "Comp", day(12), day(16), None)
        .await?;

    // SCH-B: sent, Animation double-books Meera.
    let b = s.project(company, "SCH-B", "Orbit spot").await?;
    let b_anim = s
        .milestone(b, 0, "Animation", MilestoneKind::Internal, day(-2), day(6))
        .await?;
    assign_whole(&s, b, b_anim, meera).await?;
    let b_review = s
        .milestone(
            b,
            1,
            "Client review",
            MilestoneKind::Review,
            day(7),
            day(12),
        )
        .await?;
    assign_whole(&s, b, b_review, ravi).await?;
    let b_delivery = s
        .milestone(b, 2, "Delivery", MilestoneKind::Delivery, day(13), day(20))
        .await?;
    assign_whole(&s, b, b_delivery, kavya).await?;

    // SCH-C: a draft, no client login, an unassigned milestone.
    let c = s.project(company, "SCH-C", "Atlas reel").await?;
    let c_board = s
        .milestone(c, 0, "Storyboard", MilestoneKind::Internal, day(0), day(8))
        .await?;
    assign_whole(&s, c, c_board, kavya).await?;
    let c_delivery = s
        .milestone(c, 1, "Delivery", MilestoneKind::Delivery, day(9), day(15))
        .await?;

    sqlx::query(
        "insert into app.holidays (studio_id, on_date, name) values ($1, $2, 'Studio holiday') \
         on conflict do nothing",
    )
    .bind(studio.as_uuid())
    .bind(day(3))
    .execute(&admin)
    .await?;

    // A: send, record the confirmation for the client (a call), then ask to move the delivery.
    let agreed = Agreement {
        via: Channel::Call,
        agreed_on: today,
        note: "Agreed on the kickoff call.".to_string(),
    };
    with_user(&state.db, lead, async |cx| {
        let version = match db::plans::send(cx, a, lead, now).await? {
            SendOutcome::Sent { version, .. } => version,
            SendOutcome::Refused(code) => return Err(ApiError::Unprocessable(code)),
            SendOutcome::NotFound => return Err(ApiError::NotFound),
        };
        let seen: Vec<SeenDate> = db::milestones::list_studio(cx, a)
            .await?
            .iter()
            .filter(|m| m.kind.client_facing())
            .map(|m| SeenDate {
                milestone: m.id,
                due: m.agreed_date.unwrap_or(m.planned_end),
                name: Some(m.name.clone()),
            })
            .collect();
        match db::plans::record_confirmation(cx, a, Some(version), &seen, lead, &agreed, now)
            .await?
        {
            RecordConfirmOutcome::Confirmed { .. } => {}
            RecordConfirmOutcome::Refused(code) => return Err(ApiError::Unprocessable(code)),
            _ => return Err(ApiError::Conflict("not_confirmable")),
        }
        let input = RequestInput {
            milestone: a_delivery,
            asked: Asked::Move(day(23)),
            reason: "The client asked for another week.".to_string(),
        };
        match db::date_changes::request(cx, a, &input, lead, now).await? {
            RequestOutcome::Created(_) => Ok(()),
            RequestOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
            RequestOutcome::NotFound => Err(ApiError::NotFound),
        }
    })
    .await?;
    // B: sent and waiting for the client.
    with_user(&state.db, lead, async |cx| {
        match db::plans::send(cx, b, lead, now).await? {
            SendOutcome::Sent { .. } => Ok(()),
            SendOutcome::Refused(code) => Err(ApiError::Unprocessable(code)),
            SendOutcome::NotFound => Err(ApiError::NotFound),
        }
    })
    .await?;

    Ok(Json(json!({
        "today": today,
        "lead_email": lead_email,
        "lead_user_id": lead,
        "planner": planner.map(|id| json!({ "id": id, "email": "pia@xperie.nz" })),
        "people": {
            "meera": { "id": meera, "email": "meera@xperie.nz" },
            "ravi": { "id": ravi, "email": "ravi@xperie.nz" },
            "kavya": { "id": kavya, "email": "kavya@xperie.nz", "access_ends_on": day(10) },
        },
        "projects": { "a": a, "b": b, "c": c },
        "milestones": {
            "a_modelling": a_model, "a_review": a_review, "a_delivery": a_delivery,
            "b_animation": b_anim, "b_review": b_review, "b_delivery": b_delivery,
            "c_storyboard": c_board, "c_delivery": c_delivery,
        },
        "tasks": { "lighting": lighting, "comp": comp },
        "holiday": day(3),
        "double_booked": { "person": meera, "start": day(-2), "end": day(4) },
    })))
}

/// The number of people, projects and milestones per project of the big seed.
const BIG_PEOPLE: i32 = 30;
const BIG_PROJECTS: i32 = 250;
/// The projects start across 14 months (about 420 days).
const BIG_SPREAD_DAYS: i32 = 420;

async fn big(state: &AppState) -> Result<Json<Value>, ApiError> {
    let admin = owner_pool(state).await?;
    let (studio, roles) = studio_and_roles(&admin).await?;
    let artist = role(&roles, "artist")?;
    let today = today_ist(state.clock.now());
    let first: NaiveDate = today - Duration::days(60);
    let mut tx = admin.begin().await?;
    let company: Uuid = sqlx::query_scalar(
        "insert into app.companies (studio_id, name, client_since) values ($1, 'Big client', now()) returning id",
    )
    .bind(studio.as_uuid())
    .fetch_one(&mut *tx)
    .await?;
    let people: Vec<Uuid> = sqlx::query_scalar(
        "with u as ( \
             insert into app.users (studio_id, side, display_name, email, google_sub, status) \
             select $1, 'studio', 'Artist ' || lpad(g::text, 2, '0'), \
                    'big-artist-' || g || '@xperie.nz', 'big-sub-' || g, 'active' \
             from generate_series(1, $3) g returning id, display_name) \
         insert into app.studio_memberships (user_id, studio_id, role_id) \
         select id, $1, $2 from u order by display_name returning user_id",
    )
    .bind(studio.as_uuid())
    .bind(artist.as_uuid())
    .bind(BIG_PEOPLE)
    .fetch_all(&mut *tx)
    .await?;
    sqlx::query(
        "insert into app.projects (studio_id, client_company_id, code, name) \
         select $1, $2, 'BIG-' || lpad(g::text, 3, '0'), 'Big project ' || g \
         from generate_series(1, $3) g",
    )
    .bind(studio.as_uuid())
    .bind(company)
    .bind(BIG_PROJECTS)
    .execute(&mut *tx)
    .await?;
    // Eight six-day milestones back to back per project; every third a review, the last the
    // delivery. Project n starts (n - 1) * 420 / 250 days after `first`.
    sqlx::query(
        "insert into app.milestones (studio_id, project_id, position, name, kind, planned_start, planned_end) \
         select p.studio_id, p.id, k, 'Stage ' || (k + 1), \
                case when k = 7 then 'delivery' when k % 3 = 2 then 'review' else 'internal' end, \
                $2::date + ((p.n - 1) * $3 / $4)::int + k * 6, \
                $2::date + ((p.n - 1) * $3 / $4)::int + k * 6 + 5 \
         from (select id, studio_id, row_number() over (order by code) as n \
               from app.projects where studio_id = $1 and code like 'BIG-%') p, \
              generate_series(0, 7) k",
    )
    .bind(studio.as_uuid())
    .bind(first)
    .bind(BIG_SPREAD_DAYS)
    .bind(BIG_PROJECTS)
    .execute(&mut *tx)
    .await?;
    // Half the milestones are split into three two-day tasks; the others are assigned whole.
    sqlx::query(
        "with m as ( \
             select m.id, m.project_id, m.studio_id, m.position, m.planned_start, \
                    row_number() over (order by p.code, m.position) as n \
             from app.milestones m join app.projects p on p.id = m.project_id \
             where p.studio_id = $1 and p.code like 'BIG-%') \
         insert into app.tasks (studio_id, milestone_id, project_id, position, name, \
                                planned_start, planned_end, assignee_user_id) \
         select m.studio_id, m.id, m.project_id, j, 'Task ' || (j + 1), \
                m.planned_start + j * 2, m.planned_start + j * 2 + 1, \
                ($2::uuid[])[((m.n + j) % $3) + 1] \
         from m, generate_series(0, 2) j where m.n % 2 = 0",
    )
    .bind(studio.as_uuid())
    .bind(&people)
    .bind(BIG_PEOPLE)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "with m as ( \
             select m.id, m.project_id, m.studio_id, \
                    row_number() over (order by p.code, m.position) as n \
             from app.milestones m join app.projects p on p.id = m.project_id \
             where p.studio_id = $1 and p.code like 'BIG-%') \
         insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         select m.id, ($2::uuid[])[(m.n % $3) + 1], m.studio_id, m.project_id \
         from m where m.n % 2 = 1",
    )
    .bind(studio.as_uuid())
    .bind(&people)
    .bind(BIG_PEOPLE)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "insert into app.project_members (project_id, user_id, studio_id, role_id, status) \
         select distinct x.project_id, x.user_id, $1::uuid, null::uuid, 'active' from ( \
             select project_id, user_id from app.milestone_assignees where studio_id = $1 \
             union select project_id, assignee_user_id from app.tasks \
             where studio_id = $1 and assignee_user_id is not null) x \
         on conflict do nothing",
    )
    .bind(studio.as_uuid())
    .execute(&mut *tx)
    .await?;
    let (milestones, tasks): (i64, i64) = sqlx::query_as(
        "select (select count(*) from app.milestones m join app.projects p on p.id = m.project_id \
                 where p.studio_id = $1 and p.code like 'BIG-%'), \
                (select count(*) from app.tasks t join app.projects p on p.id = t.project_id \
                 where p.studio_id = $1 and p.code like 'BIG-%')",
    )
    .bind(studio.as_uuid())
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    sqlx::raw_sql("analyze app.milestones; analyze app.tasks; analyze app.milestone_assignees")
        .execute(&admin)
        .await
        .ok();
    Ok(Json(json!({
        "today": today,
        "from": first,
        "to": first + Duration::days(i64::from(BIG_SPREAD_DAYS) + 48),
        "people": people.len(),
        "projects": BIG_PROJECTS,
        "milestones": milestones,
        "tasks": tasks,
    })))
}
