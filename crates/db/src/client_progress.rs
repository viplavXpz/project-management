//! The facts behind the client's progress and home (Plan 6).
//!
//! S1: what waits on the client ([`needs_facts`], [`needs_facts_all`]). The facts come from the
//! existing loaders, never a copy of their rules: `projects::get_client` (visibility, archived),
//! `rounds::send_mode`, `plans::current_for_client` and `plans::ever_confirmed`,
//! `date_changes::list_client` and `review_state::for_project(…, Side::Client)`. Which of them
//! waits is decided by `domain::needs_you`.
//!
//! Everything runs in the caller's RLS context: a client sees only its own projects. RLS is
//! not the whole rule: a project is listed only when `can(ProjectView, project)` holds for the
//! person (gate S-1: a client role may lack `project.view`). [`needs_facts_all`] and
//! [`home_projects`] therefore take the person's [`Principal`] and apply that filter; Plan 7's
//! reminder job must call [`needs_facts_all`] (in the person's context, with the person's loaded
//! principal) and never list projects by RLS alone (contract).
//!
//! S3: where things stand ([`standing`]): the milestones, the shared review versions, the
//! withdrawn finals and the newest history, each from its existing loader.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{ProjectId, UserId};
use domain::needs_you::{
    ChangeWaiting, NeedKind, NeedsFacts, PlanWaiting, ReviewWaiting, change_waits, client_due_on,
    plan_waits, review_waits,
};
use domain::planning::{PlanStatus, today_ist};
use domain::principal::{Principal, Side};
use domain::progress::{MilestoneLine, SeenCandidate};
use domain::review::ReviewState;
use domain::schedule::Calendar;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{date_changes, finals, history, milestones, plans, projects, review_state, rounds};

/// What waits on the client in `project`, from live state. `None` when the caller cannot see
/// the project. An archived project gives its facts with `archived: true` (and no items).
pub async fn needs_facts(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<NeedsFacts>, sqlx::Error> {
    Ok(needs_facts_many(conn, &[project]).await?.pop())
}

/// [`needs_facts`] for several projects with a fixed number of statements, in the order of
/// `projects`; the ones the caller cannot see are left out. The rules live here once.
pub async fn needs_facts_many(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<Vec<NeedsFacts>, sqlx::Error> {
    needs_facts_loaded(conn, projects, None).await
}

/// [`needs_facts_many`] with the client's review states already loaded for these projects
/// (`review_state::for_projects(…, Side::Client)`), so a caller that needs them too reads them
/// once (C-7). `None` loads them here.
pub(crate) async fn needs_facts_loaded(
    conn: &mut PgConnection,
    projects: &[ProjectId],
    reviews: Option<HashMap<Uuid, Vec<review_state::MilestoneReview>>>,
) -> Result<Vec<NeedsFacts>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let mut visible: HashMap<Uuid, projects::ClientProject> = projects::get_client_many(conn, &ids)
        .await?
        .into_iter()
        .map(|p| (p.id, p))
        .collect();
    let visible_ids: Vec<ProjectId> = projects
        .iter()
        .copied()
        .filter(|p| visible.contains_key(&p.as_uuid()))
        .collect();
    let mut send_modes = rounds::send_modes(conn, &visible_ids).await?;
    // SPEC-3: due days on the studio's live calendar (one studio per caller).
    let (weekdays, holidays) = match visible_ids.first() {
        Some(first) => studio_working_days(conn, *first).await?,
        None => (Vec::new(), Vec::new()),
    };
    let cal = Calendar {
        weekdays: &weekdays,
        holidays: &holidays,
    };
    // 0126: what waits counts again from the day a paused project was picked up.
    let pauses = crate::delays::pause_spans(conn, Some(&ids)).await?;
    let counts_from = |project: Uuid, day: chrono::NaiveDate| {
        domain::delays::clock_from(day, pauses.get(&project).map_or(&[], Vec::as_slice))
    };
    let mut snapshots = plans::current_for_client_many(conn, &visible_ids).await?;
    let confirmed = plans::ever_confirmed_many(conn, &visible_ids).await?;
    let mut changes: HashMap<Uuid, Vec<ChangeWaiting>> = HashMap::new();
    for (project, c) in date_changes::list_client_many(conn, &visible_ids).await? {
        if change_waits(&c.status) {
            changes.entry(project).or_default().push(ChangeWaiting {
                request: c.id,
                milestone_name: c.milestone_name,
                kind: c.kind,
                from: c.from_date,
                to: c.to_date,
                requested_at: c.requested_at,
                requested_on: counts_from(project, today_ist(c.requested_at)),
                due_on: client_due_on(
                    NeedKind::DecideDateChange,
                    counts_from(project, today_ist(c.requested_at)),
                    None,
                    &cal,
                ),
            });
        }
    }
    let mut reviews = match reviews {
        Some(r) => r,
        None => review_state::for_projects(conn, &visible_ids, Side::Client).await?,
    };
    let mut member_caps = member_caps_many(conn, &visible_ids).await?;

    let mut out = Vec::with_capacity(visible_ids.len());
    for project in visible_ids {
        let key = project.as_uuid();
        let Some(p) = visible.remove(&key) else {
            continue;
        };
        let project_plan = PlanStatus::parse(&p.plan_status).unwrap_or(PlanStatus::Draft);
        let plan = match snapshots.remove(&key) {
            Some(s) if plan_waits(project_plan, &s.status) => Some(PlanWaiting {
                version: s.version,
                sent_on: counts_from(key, today_ist(s.sent_at)),
                due_on: client_due_on(
                    NeedKind::ConfirmPlan,
                    counts_from(key, today_ist(s.sent_at)),
                    None,
                    &cal,
                ),
                update: confirmed.contains(&key),
            }),
            _ => None,
        };
        let reviews = reviews
            .remove(&key)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|r| {
                let version = review_waits(r.state, r.current_version)?;
                let reopened_at = r.fresh_reopen();
                Some(ReviewWaiting {
                    milestone: r.milestone_id,
                    milestone_name: r.milestone_name,
                    position: r.position,
                    version,
                    client_number: r.client_number,
                    // A shared version always has its share instant; the due day (or, failing
                    // both, the earliest day) keeps a waiting review listed rather than
                    // dropping it.
                    since_on: r
                        .with_client_since
                        .or(r.feedback_due_on)
                        .unwrap_or_default(),
                    due_on: r.feedback_due_on,
                    drafts: r.drafts,
                    reopened_at,
                })
            })
            .collect();
        out.push(NeedsFacts {
            project,
            project_name: p.name,
            archived: p.archived,
            send_mode: send_modes.remove(&key).unwrap_or_default(),
            plan,
            changes: changes.remove(&key).unwrap_or_default(),
            reviews,
            member_caps: member_caps.remove(&key).unwrap_or_default(),
            on_hold: pauses
                .get(&key)
                .is_some_and(|p| p.iter().any(|s| s.until.is_none())),
        });
    }
    Ok(out)
}

/// The working weekdays and holidays of the studio that owns `project` (the calendar the due
/// days and the bar count on).
pub async fn studio_working_days(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<(Vec<chrono::Weekday>, Vec<chrono::NaiveDate>), sqlx::Error> {
    let studio: Option<Uuid> =
        sqlx::query_scalar("select studio_id from app.projects where id = $1")
            .bind(project.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    match studio {
        Some(studio) => crate::calendar::working_days(conn, studio).await,
        None => Ok((Vec::new(), Vec::new())),
    }
}

/// Every capability some active client member of each project holds through their project
/// role (gate P-2: can anyone at the client finish an item?). Active membership and an active
/// account; invited, removed and deactivated people do not count.
async fn member_caps_many(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<HashMap<Uuid, Vec<Cap>>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select distinct pm.project_id, rc.cap_key \
         from app.project_members pm \
         join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id \
         join app.role_capabilities rc on rc.role_id = pm.role_id \
         where pm.project_id = any($1) and pm.role_id is not null and pm.status = 'active' \
           and u.side = 'client' and u.status = 'active' \
         order by pm.project_id, rc.cap_key",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut out: HashMap<Uuid, Vec<Cap>> = HashMap::new();
    for (project, key) in rows {
        if let Some(cap) = Cap::from_key(&key) {
            out.entry(project).or_default().push(cap);
        }
    }
    Ok(out)
}

/// One active client member of a project and what their project role lets them do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Colleague {
    pub user: UserId,
    pub name: String,
    pub caps: Vec<Cap>,
}

/// The active client members of each project by name, with their capabilities (one statement):
/// the same people [`member_caps_many`] counts. "Riya is confirming the dates" names them, so a
/// page never says a role. Client context: RLS shows a client their own project's people only.
pub async fn colleagues_many(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<HashMap<Uuid, Vec<Colleague>>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let rows: Vec<(Uuid, Uuid, String, Vec<String>)> = sqlx::query_as(
        "select pm.project_id, u.id, u.display_name, array_agg(rc.cap_key order by rc.cap_key) \
         from app.project_members pm \
         join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id \
         join app.role_capabilities rc on rc.role_id = pm.role_id \
         where pm.project_id = any($1) and pm.role_id is not null and pm.status = 'active' \
           and u.side = 'client' and u.status = 'active' \
         group by pm.project_id, u.id, u.display_name \
         order by pm.project_id, lower(u.display_name), u.id",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let mut out: HashMap<Uuid, Vec<Colleague>> = HashMap::new();
    for (project, user, name, keys) in rows {
        out.entry(project).or_default().push(Colleague {
            user: UserId(user),
            name,
            caps: keys.iter().filter_map(|k| Cap::from_key(k)).collect(),
        });
    }
    Ok(out)
}

/// The day (IST) of the latest final release of each project that has one (one statement; RLS
/// shows a client the released ones only).
pub async fn finals_released_many(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<HashMap<Uuid, chrono::NaiveDate>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let rows: Vec<(Uuid, DateTime<Utc>)> = sqlx::query_as(
        "select project_id, max(released_at) from app.versions \
         where project_id = any($1) and kind = 'final' and released_at is not null \
         group by project_id",
    )
    .bind(&ids)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|(p, at)| (p, today_ist(at))).collect())
}

/// Whether `p` may see `project` at all (gate S-1): RLS gives the memberships, the capability
/// decides.
fn may_view(p: &Principal, project: ProjectId) -> bool {
    can(p, Cap::ProjectView, Some(project))
}

/// [`needs_facts`] for every project visible in the context that is not archived and that the
/// person `p` may view (`can(ProjectView)`, gate S-1), by name. **Plan 7's reminder job must use
/// this** (contract), in the person's context with the person's loaded principal.
pub async fn needs_facts_all(
    conn: &mut PgConnection,
    p: &Principal,
) -> Result<Vec<NeedsFacts>, sqlx::Error> {
    let visible = projects::list_client(conn).await?;
    let ids: Vec<ProjectId> = visible
        .iter()
        .map(|v| ProjectId(v.id))
        .filter(|id| may_view(p, *id))
        .collect();
    Ok(needs_facts_many(conn, &ids)
        .await?
        .into_iter()
        .filter(|f| !f.archived)
        .collect())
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
    /// Released finals, by release (`finals::list_client`).
    pub finals: Vec<finals::FinalClientRow>,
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
    Ok(Some(standing_from(conn, project, reviews).await?))
}

/// The client's project page in one go (C-7): what waits and where things stand, with the
/// project and its review states read once for both. `None` when the caller cannot see the
/// project. The progress line comes from `Standing::lines` (the same `milestones::list_client`
/// rows, in plan order).
pub async fn project_page(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<(NeedsFacts, Standing)>, sqlx::Error> {
    let reviews = review_state::for_project(conn, project, Side::Client).await?;
    let preloaded = HashMap::from([(project.as_uuid(), reviews.clone())]);
    let Some(facts) = needs_facts_loaded(conn, &[project], Some(preloaded))
        .await?
        .pop()
    else {
        return Ok(None);
    };
    let standing = standing_from(conn, project, reviews).await?;
    Ok(Some((facts, standing)))
}

/// [`standing`] for a project the caller sees, from its loaded review states.
async fn standing_from(
    conn: &mut PgConnection,
    project: ProjectId,
    reviews: Vec<review_state::MilestoneReview>,
) -> Result<Standing, sqlx::Error> {
    let lines = milestones::list_client(conn, project)
        .await?
        .into_iter()
        .map(|m| MilestoneLine {
            id: m.id,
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
                milestone: r.milestone_id,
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
    let released = finals::list_client(conn, project).await?;
    let withdrawn = finals::list_client_withdrawn(conn, project).await?;
    let recent = history::page(conn, project, RECENT_HISTORY as i64 + 1, None)
        .await?
        .unwrap_or_default();
    Ok(Standing {
        lines,
        seen,
        finals: released,
        withdrawn,
        recent,
    })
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

/// The caller's active, non-archived projects that the person `p` may view (`can(ProjectView)`,
/// gate S-1) by most recent activity (the newest history entry or the newest share, whichever
/// is later; then the project name), the first `limit` with their detail, the rest as plain
/// entries.
pub async fn home_projects(
    conn: &mut PgConnection,
    limit: usize,
    p: &Principal,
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
    let ordered: Vec<(Uuid, String, DateTime<Utc>)> = ordered
        .into_iter()
        .filter(|(id, _, _)| may_view(p, ProjectId(*id)))
        .collect();
    let detailed_ids: Vec<ProjectId> = ordered
        .iter()
        .take(limit)
        .map(|(id, _, _)| ProjectId(*id))
        .collect();
    let mut facts: HashMap<Uuid, NeedsFacts> = needs_facts_many(conn, &detailed_ids)
        .await?
        .into_iter()
        .map(|f| (f.project.as_uuid(), f))
        .collect();
    let mut milestones = milestones::list_client_many(conn, &detailed_ids).await?;
    let mut recent = history::recent_many(conn, &detailed_ids, HOME_RECENT).await?;
    let mut out = HomeProjects::default();
    for (n, (id, name, last_activity)) in ordered.into_iter().enumerate() {
        if n >= limit {
            out.plain.push((ProjectId(id), name));
            continue;
        }
        let Some(needs) = facts.remove(&id) else {
            continue;
        };
        out.detailed.push(HomeProject {
            id: ProjectId(id),
            name,
            needs,
            milestones: milestones.remove(&id).unwrap_or_default(),
            recent: recent.remove(&id).unwrap_or_default(),
            last_activity,
        });
    }
    Ok(out)
}
