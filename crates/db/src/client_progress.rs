//! The facts behind the client's progress and home (Plan 6).
//!
//! S1: what waits on the client ([`needs_facts`], [`needs_facts_all`]). The facts come from the
//! existing loaders, never a copy of their rules: `projects::get_client` (visibility, archived),
//! `rounds::send_mode`, `plans::current_for_client` and `plans::ever_confirmed`,
//! `date_changes::list_client` and `review_state::for_project(…, Side::Client)`. Which of them
//! waits is decided by `domain::needs_you`.
//!
//! Everything runs in the caller's RLS context: a client sees only its own projects. Plan 7's
//! reminder job reads [`needs_facts_all`] in a context of its choosing (contract).
//!
//! S3: where things stand ([`standing`]): the milestones, the shared review versions, the
//! withdrawn finals and the newest history, each from its existing loader.

use chrono::{DateTime, Utc};
use domain::ids::ProjectId;
use domain::needs_you::{
    ChangeWaiting, NeedsFacts, PlanWaiting, ReviewWaiting, change_waits, plan_waits, review_waits,
};
use domain::planning::{PlanStatus, today_ist};
use domain::principal::Side;
use domain::progress::{MilestoneLine, SeenCandidate};
use domain::review::ReviewState;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{date_changes, finals, history, milestones, plans, projects, review_state, rounds};

/// What waits on the client in `project`, from live state. `None` when the caller cannot see
/// the project. An archived project gives its facts with `archived: true` (and no items).
pub async fn needs_facts(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<NeedsFacts>, sqlx::Error> {
    let Some(p) = projects::get_client(conn, project).await? else {
        return Ok(None);
    };
    let send_mode = rounds::send_mode(conn, project).await?.unwrap_or_default();
    let project_plan = PlanStatus::parse(&p.plan_status).unwrap_or(PlanStatus::Draft);

    let plan = match plans::current_for_client(conn, project).await? {
        Some(s) if plan_waits(project_plan, &s.status) => Some(PlanWaiting {
            version: s.version,
            sent_on: today_ist(s.sent_at),
            update: plans::ever_confirmed(conn, project).await?,
        }),
        _ => None,
    };

    let changes = date_changes::list_client(conn, project)
        .await?
        .into_iter()
        .filter(|c| change_waits(&c.status))
        .map(|c| ChangeWaiting {
            request: c.id,
            milestone_name: c.milestone_name,
            kind: c.kind,
            from: c.from_date,
            to: c.to_date,
            requested_at: c.requested_at,
            requested_on: today_ist(c.requested_at),
        })
        .collect();

    let reviews = review_state::for_project(conn, project, Side::Client)
        .await?
        .into_iter()
        .filter_map(|r| {
            let version = review_waits(r.state, r.current_version)?;
            Some(ReviewWaiting {
                milestone: r.milestone_id,
                milestone_name: r.milestone_name,
                position: r.position,
                version,
                client_number: r.client_number,
                // A shared version always has its share instant; the due day (or, failing both,
                // the earliest day) keeps a waiting review listed rather than dropping it.
                since_on: r
                    .with_client_since
                    .or(r.feedback_due_on)
                    .unwrap_or_default(),
                due_on: r.feedback_due_on,
                drafts: r.drafts,
            })
        })
        .collect();

    Ok(Some(NeedsFacts {
        project,
        project_name: p.name,
        archived: p.archived,
        send_mode,
        plan,
        changes,
        reviews,
    }))
}

/// [`needs_facts`] for every project visible in the context that is not archived, by name.
/// For Plan 7's reminder job (contract) and the client home.
pub async fn needs_facts_all(conn: &mut PgConnection) -> Result<Vec<NeedsFacts>, sqlx::Error> {
    let visible = projects::list_client(conn).await?;
    let mut out = Vec::with_capacity(visible.len());
    for p in visible {
        if let Some(f) = needs_facts(conn, ProjectId(p.id)).await?
            && !f.archived
        {
            out.push(f);
        }
    }
    Ok(out)
}

/// How many entries the project page shows; [`standing`] reads one more to know "there is more".
pub const RECENT_HISTORY: usize = 5;

/// What the client's project page needs to say where things stand (Plan 6 S3).
#[derive(Debug, Clone)]
pub struct Standing {
    /// The client's milestones in plan order (`milestones::list_client`: the draft-plan privacy
    /// rule lives there).
    pub lines: Vec<MilestoneLine>,
    /// Every review milestone with a shared version (`review_state::for_project`).
    pub seen: Vec<SeenCandidate>,
    /// Finals the studio took back and has not released again (`finals::list_client_withdrawn`).
    pub withdrawn: Vec<finals::WithdrawnClientRow>,
    /// The newest history entries, up to `RECENT_HISTORY + 1` (the extra one means "more").
    pub recent: Vec<history::HistoryRow>,
}

/// Where things stand in `project`, from the existing loaders. `None` when the caller cannot
/// see the project.
pub async fn standing(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<Standing>, sqlx::Error> {
    if projects::get_client(conn, project).await?.is_none() {
        return Ok(None);
    }
    let reviews = review_state::for_project(conn, project, Side::Client).await?;
    let lines = milestones::list_client(conn, project)
        .await?
        .into_iter()
        .map(|m| MilestoneLine {
            with_client: reviews
                .iter()
                .any(|r| r.milestone_id == m.id && r.state == ReviewState::WithClient),
            name: m.name,
            kind: m.kind,
            status: m.status,
            position: m.position,
            due_on: m.due_date,
            agreed: m.agreed,
        })
        .collect();
    let seen = reviews
        .into_iter()
        .filter_map(|r| {
            Some(SeenCandidate {
                milestone_name: r.milestone_name,
                position: r.position,
                version: r.current_version?,
                client_number: r.client_number,
                shared_on: r.with_client_since?,
                state: r.state,
                approved_on: r.approved_on,
                recorded: r.approved_on_behalf.map(|o| (o.via, o.agreed_on)),
            })
        })
        .collect();
    let withdrawn = finals::list_client_withdrawn(conn, project).await?;
    let recent = history::page(conn, project, RECENT_HISTORY as i64 + 1, None)
        .await?
        .unwrap_or_default();
    Ok(Some(Standing {
        lines,
        seen,
        withdrawn,
        recent,
    }))
}

// ---------------------------------------------------------------------------------------------
// S4: the client home
// ---------------------------------------------------------------------------------------------

/// One project of the client home with everything the home shows, loaded by the existing
/// per-project loaders (their rules live once): what waits, the milestones the client sees
/// (draft-plan privacy included) and the newest history entries.
#[derive(Debug, Clone)]
pub struct HomeProject {
    pub id: ProjectId,
    pub name: String,
    pub needs: NeedsFacts,
    pub milestones: Vec<crate::milestones::MilestoneClientRow>,
    /// Up to [`HOME_RECENT`] entries, newest first.
    pub recent: Vec<crate::history::HistoryRow>,
    pub last_activity: DateTime<Utc>,
}

/// The client's visible projects split by the detail limit.
#[derive(Debug, Clone, Default)]
pub struct HomeProjects {
    /// The most recently active projects, newest first, with full detail.
    pub detailed: Vec<HomeProject>,
    /// The rest, newest first: id and name only (D19).
    pub plain: Vec<(ProjectId, String)>,
}

impl HomeProjects {
    pub fn truncated(&self) -> bool {
        !self.plain.is_empty()
    }
}

/// How many history entries each project contributes to, and the home shows of, "Recent decisions".
pub const HOME_RECENT: i64 = 5;

/// The caller's active, non-archived projects by most recent activity (the newest history
/// entry or the newest share, whichever is later; then the project name), the first `limit`
/// with their detail, the rest as plain entries.
pub async fn home_projects(
    conn: &mut PgConnection,
    limit: usize,
) -> Result<HomeProjects, sqlx::Error> {
    let ordered: Vec<(Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "select p.id, p.name, coalesce(greatest( \
             (select max(h.at) from app.project_history h where h.project_id = p.id), \
             (select max(v.shared_at) from app.versions v where v.project_id = p.id)), \
             'epoch'::timestamptz) as last_activity \
         from app.projects p where p.archived_at is null \
         order by last_activity desc, p.name, p.id",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut out = HomeProjects::default();
    for (n, (id, name, last_activity)) in ordered.into_iter().enumerate() {
        let id = ProjectId(id);
        if n >= limit {
            out.plain.push((id, name));
            continue;
        }
        let Some(needs) = needs_facts(conn, id).await? else {
            continue;
        };
        let milestones = milestones::list_client(conn, id).await?;
        let recent = history::page(conn, id, HOME_RECENT, None)
            .await?
            .unwrap_or_default();
        out.detailed.push(HomeProject {
            id,
            name,
            needs,
            milestones,
            recent,
            last_activity,
        });
    }
    Ok(out)
}
