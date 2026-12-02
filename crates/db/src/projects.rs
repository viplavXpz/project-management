//! Projects: reads and the project-level writes. Every function expects a connection carrying
//! the caller's RLS context (run it inside `db::tx::with_user`), so rows the caller cannot see
//! are simply absent.
//!
//! Studio and client audiences have separate row types and separate queries: the client
//! queries never select `code`, the company, the job type or any member, so the data is removed
//! rather than hidden by the serializer.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{ClientCompanyId, ProjectId};
use domain::planning::{ClientReview, MilestoneFacts, MilestoneKind, PlanStatus, WorkStatus};
use sqlx::PgConnection;
use uuid::Uuid;

/// A project as studio users see it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct StudioProject {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub client_company_name: String,
    pub job_type: Option<String>,
    pub round_limit: i32,
    pub feedback_send_mode: String,
    pub plan_status: String,
    pub archived_at: Option<DateTime<Utc>>,
    /// The IST day the project was created.
    pub created_on: chrono::NaiveDate,
}

/// A project as client users see it: id, name, the round limit and the plan state.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ClientProject {
    pub id: Uuid,
    pub name: String,
    pub round_limit: i32,
    pub plan_status: String,
    /// Archived projects stay readable to their clients; the pages say so and offer no
    /// writes (P-11/F-6).
    pub archived: bool,
}

const STUDIO_SELECT: &str = "select p.id, p.code, p.name, c.name as client_company_name, \
     p.job_type, p.round_limit, p.feedback_send_mode, p.plan_status, p.archived_at, \
     (p.created_at at time zone 'Asia/Kolkata')::date as created_on \
     from app.projects p \
     join app.client_companies c on c.id = p.client_company_id and c.studio_id = p.studio_id";

const CLIENT_SELECT: &str = "select id, name, round_limit, plan_status, archived_at is not null as archived \
     from app.projects";

/// Active projects (archived ones are left out).
pub async fn list_studio(conn: &mut PgConnection) -> Result<Vec<StudioProject>, sqlx::Error> {
    list_studio_filtered(conn, false).await
}

pub async fn list_studio_filtered(
    conn: &mut PgConnection,
    include_archived: bool,
) -> Result<Vec<StudioProject>, sqlx::Error> {
    sqlx::query_as(&format!(
        "{STUDIO_SELECT} where ($1 or p.archived_at is null) order by p.name, p.id"
    ))
    .bind(include_archived)
    .fetch_all(conn)
    .await
}

/// One project, archived or not.
pub async fn get_studio(
    conn: &mut PgConnection,
    id: ProjectId,
) -> Result<Option<StudioProject>, sqlx::Error> {
    sqlx::query_as(&format!("{STUDIO_SELECT} where p.id = $1"))
        .bind(id.as_uuid())
        .fetch_optional(conn)
        .await
}

pub async fn list_client(conn: &mut PgConnection) -> Result<Vec<ClientProject>, sqlx::Error> {
    sqlx::query_as(&format!(
        "{CLIENT_SELECT} where archived_at is null order by name, id"
    ))
    .fetch_all(conn)
    .await
}

/// [`get_client`] for several projects in one statement.
pub async fn get_client_many(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<Vec<ClientProject>, sqlx::Error> {
    sqlx::query_as(&format!("{CLIENT_SELECT} where id = any($1)"))
        .bind(ids)
        .fetch_all(conn)
        .await
}

pub async fn get_client(
    conn: &mut PgConnection,
    id: ProjectId,
) -> Result<Option<ClientProject>, sqlx::Error> {
    sqlx::query_as(&format!("{CLIENT_SELECT} where id = $1"))
        .bind(id.as_uuid())
        .fetch_optional(conn)
        .await
}

/// A project to create. The id is minted by the caller: the insert has no `RETURNING`, because
/// under forced row-level security a row is not visible to the visibility function while it is
/// being inserted (read it back with a later statement).
#[derive(Debug, Clone)]
pub struct NewProject<'a> {
    pub id: ProjectId,
    pub company: ClientCompanyId,
    pub code: &'a str,
    pub name: &'a str,
    pub job_type: Option<&'a str>,
    pub round_limit: i32,
    pub feedback_send_mode: &'a str,
    pub now: DateTime<Utc>,
}

/// `Ok(false)` when the studio already has a project with that code.
pub async fn insert(conn: &mut PgConnection, p: &NewProject<'_>) -> Result<bool, sqlx::Error> {
    let rows = sqlx::query(
        "insert into app.projects \
         (id, studio_id, client_company_id, code, name, job_type, round_limit, feedback_send_mode, \
          created_at, updated_at) \
         values ($1, app.current_studio_id(), $2, $3, $4, $5, $6, $7, $8, $8) \
         on conflict do nothing",
    )
    .bind(p.id.as_uuid())
    .bind(p.company.as_uuid())
    .bind(p.code)
    .bind(p.name)
    .bind(p.job_type)
    .bind(p.round_limit)
    .bind(p.feedback_send_mode)
    .bind(p.now)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(rows == 1)
}

/// Fields to change; `None` leaves a field alone. `job_type: Some(None)` clears it.
#[derive(Debug, Clone, Default)]
pub struct ProjectPatch<'a> {
    pub name: Option<&'a str>,
    pub job_type: Option<Option<&'a str>>,
    pub round_limit: Option<i32>,
    pub feedback_send_mode: Option<&'a str>,
}

/// `false` when the project is not visible to the caller.
pub async fn update(
    conn: &mut PgConnection,
    id: ProjectId,
    patch: &ProjectPatch<'_>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let (set_job_type, job_type) = match patch.job_type {
        Some(value) => (true, value),
        None => (false, None),
    };
    let rows = sqlx::query(
        "update app.projects set \
            name = coalesce($2, name), \
            job_type = case when $3 then $4 else job_type end, \
            round_limit = coalesce($5, round_limit), \
            feedback_send_mode = coalesce($6, feedback_send_mode), \
            updated_at = $7 \
         where id = $1",
    )
    .bind(id.as_uuid())
    .bind(patch.name)
    .bind(set_job_type)
    .bind(job_type)
    .bind(patch.round_limit)
    .bind(patch.feedback_send_mode)
    .bind(now)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(rows == 1)
}

pub async fn set_archived(
    conn: &mut PgConnection,
    id: ProjectId,
    archived: bool,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let rows = sqlx::query(
        "update app.projects set archived_at = case when $2 then $3 else null end, updated_at = $3 \
         where id = $1",
    )
    .bind(id.as_uuid())
    .bind(archived)
    .bind(now)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(rows == 1)
}

/// Everything the planning rules need to know about one project.
#[derive(Debug, Clone)]
pub struct PlanFacts {
    pub plan: PlanStatus,
    pub milestones: Vec<MilestoneFacts>,
    pub pending_date_change: bool,
    /// A plan was sent to the client at least once.
    pub ever_sent: bool,
    /// The client confirmed a plan at least once.
    pub ever_confirmed: bool,
    /// The review milestones the client holds now (Plan 4 D21).
    pub client_reviews: Vec<ClientReview>,
    /// Rounds used (counted rounds, D4) and approved extra rounds.
    pub rounds_used: u32,
    pub extra_rounds: u32,
    /// SPEC-3: the due days of what else waits on the client (a sent plan, pending date-change
    /// requests), by the one rule `domain::needs_you::client_due_on`.
    pub waiting_due: Vec<NaiveDate>,
}

type MilestoneFactsRow = (
    Uuid,
    i32,
    String,
    String,
    chrono::NaiveDate,
    chrono::NaiveDate,
    Option<chrono::NaiveDate>,
    bool,
);

async fn load_facts(
    conn: &mut PgConnection,
    only: Option<ProjectId>,
) -> Result<HashMap<Uuid, PlanFacts>, sqlx::Error> {
    let only = only.map(|p| p.as_uuid());
    let projects: Vec<(Uuid, String, bool, bool)> = sqlx::query_as(
        "select p.id, p.plan_status, \
                p.plan_status <> 'draft' \
                    or exists (select 1 from app.plan_snapshots s where s.project_id = p.id), \
                p.plan_status = 'confirmed' \
                    or exists (select 1 from app.plan_snapshots s \
                               where s.project_id = p.id and s.confirmed_at is not null) \
         from app.projects p where ($1::uuid is null or p.id = $1)",
    )
    .bind(only)
    .fetch_all(&mut *conn)
    .await?;
    let mut out: HashMap<Uuid, PlanFacts> = projects
        .into_iter()
        .map(|(id, plan, ever_sent, ever_confirmed)| {
            (
                id,
                PlanFacts {
                    plan: PlanStatus::parse(&plan).unwrap_or(PlanStatus::Draft),
                    milestones: Vec::new(),
                    pending_date_change: false,
                    ever_sent,
                    ever_confirmed,
                    client_reviews: Vec::new(),
                    rounds_used: 0,
                    extra_rounds: 0,
                    waiting_due: Vec::new(),
                },
            )
        })
        .collect();
    let milestones: Vec<MilestoneFactsRow> = sqlx::query_as(
        "select project_id, position, kind, status, planned_start, planned_end, agreed_date, \
                dates_placeholder \
         from app.milestones where ($1::uuid is null or project_id = $1) order by project_id, position",
    )
    .bind(only)
    .fetch_all(&mut *conn)
    .await?;
    for (
        project,
        position,
        kind,
        status,
        planned_start,
        planned_end,
        agreed_date,
        dates_placeholder,
    ) in milestones
    {
        if let (Some(facts), Some(kind), Some(status)) = (
            out.get_mut(&project),
            MilestoneKind::parse(&kind),
            WorkStatus::parse(&status),
        ) {
            facts.milestones.push(MilestoneFacts {
                position,
                kind,
                status,
                planned_start,
                planned_end,
                agreed_date,
                dates_placeholder,
            });
        }
    }
    let pending: Vec<Uuid> = sqlx::query_scalar(
        "select distinct project_id from app.date_change_requests \
         where status = 'pending' and ($1::uuid is null or project_id = $1)",
    )
    .bind(only)
    .fetch_all(&mut *conn)
    .await?;
    for project in pending {
        if let Some(facts) = out.get_mut(&project) {
            facts.pending_date_change = true;
        }
    }
    let ids: Vec<ProjectId> = out.keys().copied().map(ProjectId).collect();
    for (project, reviews) in crate::review_state::client_reviews(&mut *conn, &ids).await? {
        if let Some(facts) = out.get_mut(&project) {
            facts.client_reviews = reviews;
        }
    }
    for (project, (used, extra)) in
        crate::review_state::round_counts(&mut *conn, only.map(ProjectId)).await?
    {
        if let Some(facts) = out.get_mut(&project) {
            facts.rounds_used = used;
            facts.extra_rounds = extra;
        }
    }
    waiting_due(conn, only, &mut out).await?;
    Ok(out)
}

/// SPEC-3: the due day of a waiting plan (the newest snapshot of a Sent plan is the sent one)
/// and of each pending date-change request, on each project's studio calendar.
async fn waiting_due(
    conn: &mut PgConnection,
    only: Option<Uuid>,
    out: &mut HashMap<Uuid, PlanFacts>,
) -> Result<(), sqlx::Error> {
    use domain::needs_you::{NeedKind, client_due_on};
    use domain::planning::today_ist;
    let rows: Vec<(Uuid, Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "select * from ( \
         select distinct on (s.project_id) s.project_id, p.studio_id, 'plan'::text, s.sent_at \
         from app.plan_snapshots s join app.projects p on p.id = s.project_id \
         where p.plan_status = 'sent' and s.status in ('sent', 'confirmed') \
         and ($1::uuid is null or s.project_id = $1) \
         and s.status = 'sent' \
         order by s.project_id, s.version desc) plans \
         union all \
         select r.project_id, p.studio_id, 'change', r.requested_at \
         from app.date_change_requests r join app.projects p on p.id = r.project_id \
         where r.status = 'pending' and ($1::uuid is null or r.project_id = $1)",
    )
    .bind(only)
    .fetch_all(&mut *conn)
    .await?;
    let mut calendars: HashMap<Uuid, (Vec<chrono::Weekday>, Vec<NaiveDate>)> = HashMap::new();
    for (project, studio, kind, at) in rows {
        if let std::collections::hash_map::Entry::Vacant(slot) = calendars.entry(studio) {
            slot.insert(crate::calendar::working_days(&mut *conn, studio).await?);
        }
        let (Some(facts), Some((weekdays, holidays))) =
            (out.get_mut(&project), calendars.get(&studio))
        else {
            continue;
        };
        let cal = domain::schedule::Calendar { weekdays, holidays };
        let kind = if kind == "plan" {
            NeedKind::ConfirmPlan
        } else {
            NeedKind::DecideDateChange
        };
        facts
            .waiting_due
            .push(client_due_on(kind, today_ist(at), None, &cal));
    }
    Ok(())
}

/// The planning facts of one project (`None` when not visible).
pub async fn facts(
    conn: &mut PgConnection,
    id: ProjectId,
) -> Result<Option<PlanFacts>, sqlx::Error> {
    Ok(load_facts(conn, Some(id)).await?.remove(&id.as_uuid()))
}

/// The planning facts of every project the caller can see, keyed by project id. The notifier has
/// no user context and gets every studio's: it picks its projects from the map (the digest does).
pub async fn facts_all(conn: &mut PgConnection) -> Result<HashMap<Uuid, PlanFacts>, sqlx::Error> {
    load_facts(conn, None).await
}
