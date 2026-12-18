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
use domain::planning::{
    self, ClientReview, HealthReason, MilestoneFacts, MilestoneKind, PlanStatus, ProjectFacts,
    WorkStatus,
};
use domain::studio_home::{HealthReasonCode, HealthReasonView, NextDate};
use sqlx::PgConnection;
use uuid::Uuid;

/// A project as studio users see it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct StudioProject {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub client_company_id: Uuid,
    pub client_company_name: String,
    pub job_type: Option<String>,
    pub round_limit: i32,
    /// How the rounds are counted (0125): `project` or `milestone`.
    pub round_mode: String,
    pub feedback_send_mode: String,
    /// Who shares review versions: `artist` or `lead`.
    pub share_by: String,
    /// Sharing waits for a colleague's QC.
    pub qc_required: bool,
    pub plan_status: String,
    pub archived_at: Option<DateTime<Utc>>,
    /// The IST day the project was created.
    pub created_on: chrono::NaiveDate,
    /// UX D4: `date` (milestones follow their start dates, Final delivery last) or `manual`.
    pub milestone_order: String,
    /// A few words about the brief, from the project draft (0116).
    pub brief_note: Option<String>,
}

/// A project as client users see it: id, name, the round limit and the plan state.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ClientProject {
    pub id: Uuid,
    pub name: String,
    pub round_limit: i32,
    /// How the rounds are counted (0125): `project` or `milestone`.
    pub round_mode: String,
    pub plan_status: String,
    /// Archived projects stay readable to their clients; the pages say so and offer no
    /// writes (P-11/F-6).
    pub archived: bool,
}

const STUDIO_SELECT: &str = "select p.id, p.code, p.name, p.client_company_id, c.name as client_company_name, \
     p.job_type, p.round_limit, p.round_mode, p.feedback_send_mode, p.share_by, p.qc_required, p.plan_status, p.archived_at, \
     (p.created_at at time zone 'Asia/Kolkata')::date as created_on, p.milestone_order, p.brief_note \
     from app.projects p \
     join app.companies c on c.id = p.client_company_id and c.studio_id = p.studio_id";

const CLIENT_SELECT: &str = "select id, name, round_limit, round_mode, plan_status, archived_at is not null as archived \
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

/// UX D4: how the project's milestones are ordered, `date` or `manual`. In date order they are
/// sorted at once (and after every later change, by `app.keep_date_order`).
pub async fn set_milestone_order(
    conn: &mut PgConnection,
    id: ProjectId,
    order: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("update app.projects set milestone_order = $2 where id = $1")
        .bind(id.as_uuid())
        .bind(order)
        .execute(&mut *conn)
        .await?;
    Ok(())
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
    /// `project` or `milestone` (0125).
    pub round_mode: &'a str,
    pub feedback_send_mode: &'a str,
    pub now: DateTime<Utc>,
}

/// Keep a few words about the brief on a new project (the project draft, 0116).
pub async fn set_brief_note(
    conn: &mut PgConnection,
    project: ProjectId,
    note: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("update app.projects set brief_note = $2 where id = $1")
        .bind(project.as_uuid())
        .bind(note)
        .execute(conn)
        .await?;
    Ok(())
}

/// The caller joins the project they have just created, when their role reaches only the projects
/// they are on (`app.join_created_project`). `Ok(true)` when they joined.
pub async fn join_created(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.join_created_project($1)")
        .bind(project.as_uuid())
        .fetch_one(conn)
        .await
}

/// `Ok(false)` when the studio already has a project with that code.
pub async fn insert(conn: &mut PgConnection, p: &NewProject<'_>) -> Result<bool, sqlx::Error> {
    let rows = sqlx::query(
        "insert into app.projects \
         (id, studio_id, client_company_id, code, name, job_type, round_limit, feedback_send_mode, \
          created_at, updated_at, round_mode) \
         values ($1, app.current_studio_id(), $2, $3, $4, $5, $6, $7, $8, $8, $9) \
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
    .bind(p.round_mode)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(rows == 1)
}

/// The start of a generated project code: up to four letters of the client's name and the year,
/// "KEST-26" ("PRJ-26" when the name has no plain letters).
pub fn code_stem(company: &str, today: NaiveDate) -> String {
    use chrono::Datelike;
    let letters: String = company
        .chars()
        .filter(char::is_ascii_alphabetic)
        .take(4)
        .collect::<String>()
        .to_ascii_uppercase();
    let letters = if letters.is_empty() { "PRJ" } else { &letters };
    format!("{letters}-{:02}", today.year().rem_euclid(100))
}

/// The most numbers tried after a stem before giving up.
const CODE_TRIES: u32 = 10_000;

/// [`insert`] with a generated code: the stem and the first free number ("KEST-26-1"). Two
/// projects created at once never share one: the unique index decides and the loser takes the
/// next number. `None` when no number is free.
pub async fn insert_with_code(
    conn: &mut PgConnection,
    p: &NewProject<'_>,
    stem: &str,
) -> Result<Option<String>, sqlx::Error> {
    // Codes the caller can see only save tries; the insert is the judge.
    let taken: Vec<String> = sqlx::query_scalar(
        "select lower(code) from app.projects where lower(code) like lower($1) || '-%'",
    )
    .bind(stem)
    .fetch_all(&mut *conn)
    .await?;
    for n in 1..=CODE_TRIES {
        let code = format!("{stem}-{n}");
        if taken.contains(&code.to_ascii_lowercase()) {
            continue;
        }
        if insert(conn, &NewProject { code: &code, ..*p }).await? {
            return Ok(Some(code));
        }
    }
    Ok(None)
}

/// Fields to change; `None` leaves a field alone. `job_type: Some(None)` clears it.
#[derive(Debug, Clone, Default)]
pub struct ProjectPatch<'a> {
    pub name: Option<&'a str>,
    pub job_type: Option<Option<&'a str>>,
    pub round_limit: Option<i32>,
    pub feedback_send_mode: Option<&'a str>,
    /// `project` or `milestone`; refused by the database once the project has a round (0125).
    pub round_mode: Option<&'a str>,
    /// `Some(None)` clears the note.
    pub brief_note: Option<Option<&'a str>>,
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
    let (set_note, note) = match patch.brief_note {
        Some(value) => (true, value),
        None => (false, None),
    };
    let rows = sqlx::query(
        "update app.projects set \
            name = coalesce($2, name), \
            brief_note = case when $9 then $10 else brief_note end, \
            job_type = case when $3 then $4 else job_type end, \
            round_limit = coalesce($5, round_limit), \
            feedback_send_mode = coalesce($6, feedback_send_mode), \
            round_mode = coalesce($8, round_mode), \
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
    .bind(patch.round_mode)
    .bind(set_note)
    .bind(note)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(rows == 1)
}

/// What became of a company change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompanyOutcome {
    /// `from` is the company before.
    Changed {
        from: Uuid,
    },
    /// It already was that company.
    Same,
    /// Something reached a client, or a client person was invited.
    Fixed,
    NotFound,
}

/// Move the project to another client company of the studio, while nothing was ever sent to or
/// shared with a client and no client person was invited (`app.project_company_fixed`; a trigger
/// holds the same line). The row is locked against anything that refers to the project
/// (`for update`), so an invitation made at the same moment is seen, or waits.
pub async fn change_company(
    conn: &mut PgConnection,
    id: ProjectId,
    company: ClientCompanyId,
    now: DateTime<Utc>,
) -> Result<CompanyOutcome, sqlx::Error> {
    let before: Option<Uuid> =
        sqlx::query_scalar("select client_company_id from app.projects where id = $1 for update")
            .bind(id.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let Some(from) = before else {
        return Ok(CompanyOutcome::NotFound);
    };
    if from == company.as_uuid() {
        return Ok(CompanyOutcome::Same);
    }
    let fixed: bool = sqlx::query_scalar("select app.project_company_fixed($1)")
        .bind(id.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
    if fixed {
        return Ok(CompanyOutcome::Fixed);
    }
    sqlx::query("update app.projects set client_company_id = $2, updated_at = $3 where id = $1")
        .bind(id.as_uuid())
        .bind(company.as_uuid())
        .bind(now)
        .execute(conn)
        .await?;
    Ok(CompanyOutcome::Changed { from })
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
    /// The same per step: `(milestone, rounds used, approved extra rounds)`, steps with a round
    /// only (0125; read when each review step has its own rounds).
    pub step_rounds: Vec<(Uuid, u32, u32)>,
    /// SPEC-3: the due days of what else waits on the client (a sent plan, pending date-change
    /// requests), by the one rule `domain::needs_you::client_due_on`.
    pub waiting_due: Vec<NaiveDate>,
    /// The id and name of each milestone, by position. Live names: never for a client (a draft
    /// plan's renames are hidden from them; `milestones::list_client` decides what they read).
    pub milestone_names: HashMap<i32, (Uuid, String)>,
    /// The oldest pending date-change request. Studio only, like [`Self::health_reason`].
    pub pending_change: Option<PendingChangeFact>,
    /// On hold since that day (0126), with the reason the client reads.
    pub on_hold: Option<(NaiveDate, Option<String>)>,
    /// Every pause, the open one too, oldest first: what counts days leaves them out.
    pub pauses: Vec<domain::delays::PauseSpan>,
}

/// What a pending date-change request asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingChangeFact {
    pub milestone: Option<Uuid>,
    pub milestone_name: String,
    /// Moves only.
    pub to: Option<NaiveDate>,
}

impl PlanFacts {
    /// No plan at all (a project without any facts).
    pub fn empty() -> Self {
        PlanFacts {
            plan: PlanStatus::Draft,
            milestones: Vec::new(),
            pending_date_change: false,
            ever_sent: false,
            ever_confirmed: false,
            client_reviews: Vec::new(),
            rounds_used: 0,
            extra_rounds: 0,
            step_rounds: Vec::new(),
            waiting_due: Vec::new(),
            milestone_names: HashMap::new(),
            pending_change: None,
            on_hold: None,
            pauses: Vec::new(),
        }
    }

    /// The facts the planning rules take.
    pub fn planning(&self) -> ProjectFacts<'_> {
        ProjectFacts {
            plan: self.plan,
            milestones: &self.milestones,
            pending_date_change: self.pending_date_change,
            client_reviews: &self.client_reviews,
            ever_sent: self.ever_sent,
            ever_confirmed: self.ever_confirmed,
            on_hold: self.on_hold.is_some(),
        }
    }

    fn named(&self, position: i32) -> (Option<Uuid>, Option<String>) {
        match self.milestone_names.get(&position) {
            Some((id, name)) => (Some(*id), Some(name.clone())),
            None => (None, None),
        }
    }

    /// Why the project is late or at risk, as data (`None`: on track). Studio only. The Projects
    /// list, the studio home, the project page and the daily summary all read this.
    pub fn health_reason(&self, today: NaiveDate) -> Option<HealthReasonView> {
        Some(match planning::health_reason(&self.planning(), today)? {
            HealthReason::MilestoneLate {
                position,
                due,
                agreed,
            } => {
                let (milestone_id, milestone_name) = self.named(position);
                HealthReasonView {
                    code: HealthReasonCode::MilestoneLate,
                    milestone_id,
                    milestone_name,
                    due_on: Some(due),
                    agreed: Some(agreed),
                    overdue_days: Some((today - due).num_days()),
                    expected_on: None,
                    asked_date: None,
                }
            }
            HealthReason::DateChangeWaiting => HealthReasonView {
                code: HealthReasonCode::DateChangeWaiting,
                milestone_id: self.pending_change.as_ref().and_then(|c| c.milestone),
                milestone_name: self
                    .pending_change
                    .as_ref()
                    .map(|c| c.milestone_name.clone()),
                due_on: None,
                agreed: None,
                overdue_days: None,
                expected_on: None,
                asked_date: self.pending_change.as_ref().and_then(|c| c.to),
            },
            HealthReason::VersionAfterAgreed {
                position,
                agreed,
                expected,
            } => {
                let (milestone_id, milestone_name) = self.named(position);
                HealthReasonView {
                    code: HealthReasonCode::VersionAfterAgreed,
                    milestone_id,
                    milestone_name,
                    due_on: Some(agreed),
                    agreed: Some(true),
                    overdue_days: None,
                    expected_on: Some(expected),
                    asked_date: None,
                }
            }
            HealthReason::MilestoneOverrun {
                position,
                planned_end,
            } => {
                let (milestone_id, milestone_name) = self.named(position);
                HealthReasonView {
                    code: HealthReasonCode::MilestoneOverrun,
                    milestone_id,
                    milestone_name,
                    due_on: Some(planned_end),
                    agreed: None,
                    overdue_days: Some((today - planned_end).num_days()),
                    expected_on: None,
                    asked_date: None,
                }
            }
        })
    }

    /// The project's next date (studio names).
    pub fn next_date(&self) -> Option<NextDate> {
        let m = planning::next_milestone(&self.planning()).copied()?;
        let (id, name) = self.milestone_names.get(&m.position)?.clone();
        Some(NextDate {
            milestone_id: id,
            milestone_name: name,
            kind: m.kind,
            due_on: planning::due(&m),
            agreed: m.agreed_date.is_some(),
        })
    }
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
    Uuid,
    String,
);

/// The review states of the projects (`review_state::for_projects(…, Side::Studio)`).
type Reviews = HashMap<Uuid, Vec<crate::review_state::MilestoneReview>>;

/// The facts of `only` (`None`: every project the caller sees), with a fixed number of
/// statements. `reviews`: the studio-side review states when the caller has them already.
async fn load_facts(
    conn: &mut PgConnection,
    only: Option<&[Uuid]>,
    reviews: Option<&Reviews>,
) -> Result<HashMap<Uuid, PlanFacts>, sqlx::Error> {
    let projects: Vec<(Uuid, String, bool, bool)> = sqlx::query_as(
        "select p.id, p.plan_status, \
                p.plan_status <> 'draft' \
                    or exists (select 1 from app.plan_snapshots s where s.project_id = p.id), \
                p.plan_status = 'confirmed' \
                    or exists (select 1 from app.plan_snapshots s \
                               where s.project_id = p.id and s.confirmed_at is not null) \
         from app.projects p where ($1::uuid[] is null or p.id = any($1))",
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
                    ever_sent,
                    ever_confirmed,
                    ..PlanFacts::empty()
                },
            )
        })
        .collect();
    let milestones: Vec<MilestoneFactsRow> = sqlx::query_as(
        "select project_id, position, kind, status, planned_start, planned_end, agreed_date, \
                dates_placeholder, id, name \
         from app.milestones where ($1::uuid[] is null or project_id = any($1)) \
         order by project_id, position",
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
        id,
        name,
    ) in milestones
    {
        if let (Some(facts), Some(kind), Some(status)) = (
            out.get_mut(&project),
            MilestoneKind::parse(&kind),
            WorkStatus::parse(&status),
        ) {
            facts.milestone_names.insert(position, (id, name));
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
    let pending: Vec<(Uuid, Option<Uuid>, String, Option<NaiveDate>)> = sqlx::query_as(
        "select distinct on (project_id) project_id, milestone_id, milestone_name, to_date \
         from app.date_change_requests \
         where status = 'pending' and ($1::uuid[] is null or project_id = any($1)) \
         order by project_id, requested_at, id",
    )
    .bind(only)
    .fetch_all(&mut *conn)
    .await?;
    for (project, milestone, milestone_name, to) in pending {
        if let Some(facts) = out.get_mut(&project) {
            facts.pending_date_change = true;
            facts.pending_change = Some(PendingChangeFact {
                milestone,
                milestone_name,
                to,
            });
        }
    }
    let held = match reviews {
        Some(r) => crate::review_state::held_by_client(r),
        None => {
            let ids: Vec<ProjectId> = out.keys().copied().map(ProjectId).collect();
            crate::review_state::client_reviews(&mut *conn, &ids).await?
        }
    };
    for (project, reviews) in held {
        if let Some(facts) = out.get_mut(&project) {
            facts.client_reviews = reviews;
        }
    }
    for (project, steps) in crate::review_state::step_round_counts(&mut *conn, only).await? {
        if let Some(facts) = out.get_mut(&project) {
            facts.rounds_used = steps.iter().map(|s| s.1).sum();
            facts.extra_rounds = steps.iter().map(|s| s.2).sum();
            facts.step_rounds = steps;
        }
    }
    for (project, span, reason) in crate::delays::all_pauses(&mut *conn, only).await? {
        if let Some(facts) = out.get_mut(&project) {
            if span.until.is_none() {
                facts.on_hold = Some((span.from, reason));
            }
            facts.pauses.push(span);
        }
    }
    waiting_due(conn, only, &mut out).await?;
    Ok(out)
}

/// SPEC-3: the due day of a waiting plan (the newest snapshot of a Sent plan is the sent one)
/// and of each pending date-change request, on each project's studio calendar.
async fn waiting_due(
    conn: &mut PgConnection,
    only: Option<&[Uuid]>,
    out: &mut HashMap<Uuid, PlanFacts>,
) -> Result<(), sqlx::Error> {
    use domain::needs_you::{NeedKind, client_due_on};
    use domain::planning::today_ist;
    let rows: Vec<(Uuid, Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "select * from ( \
         select distinct on (s.project_id) s.project_id, p.studio_id, 'plan'::text, s.sent_at \
         from app.plan_snapshots s join app.projects p on p.id = s.project_id \
         where p.plan_status = 'sent' and s.status in ('sent', 'confirmed') \
         and ($1::uuid[] is null or s.project_id = any($1)) \
         and s.status = 'sent' \
         order by s.project_id, s.version desc) plans \
         union all \
         select r.project_id, p.studio_id, 'change', r.requested_at \
         from app.date_change_requests r join app.projects p on p.id = r.project_id \
         where r.status = 'pending' and ($1::uuid[] is null or r.project_id = any($1))",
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
        let since = domain::delays::clock_from(today_ist(at), &facts.pauses);
        facts
            .waiting_due
            .push(client_due_on(kind, since, None, &cal));
    }
    Ok(())
}

/// The planning facts of one project (`None` when not visible).
pub async fn facts(
    conn: &mut PgConnection,
    id: ProjectId,
) -> Result<Option<PlanFacts>, sqlx::Error> {
    Ok(load_facts(conn, Some(&[id.as_uuid()]), None)
        .await?
        .remove(&id.as_uuid()))
}

/// The planning facts of `ids` (the visible ones), from their studio-side review states. The
/// same rules as [`facts_all`], which they share.
pub async fn facts_many(
    conn: &mut PgConnection,
    ids: &[Uuid],
    reviews: &Reviews,
) -> Result<HashMap<Uuid, PlanFacts>, sqlx::Error> {
    load_facts(conn, Some(ids), Some(reviews)).await
}

/// The planning facts of every project the caller can see, keyed by project id. The notifier has
/// no user context and gets every studio's: it picks its projects from the map (the digest does).
pub async fn facts_all(conn: &mut PgConnection) -> Result<HashMap<Uuid, PlanFacts>, sqlx::Error> {
    load_facts(conn, None, None).await
}
