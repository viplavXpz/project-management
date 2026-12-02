//! My work (Plan 5 S4, D15): the caller's own open bookings.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{MilestoneId, ProjectId, TaskId, UserId};
use domain::planning::{MilestoneKind, WorkStatus};
use domain::schedule::{ItemRef, Span};
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkRow {
    pub item: ItemRef,
    pub project_id: ProjectId,
    pub project_code: String,
    pub project_name: String,
    pub milestone_id: MilestoneId,
    pub milestone_name: String,
    pub milestone_kind: MilestoneKind,
    pub name: String,
    pub status: WorkStatus,
    pub span: Span,
    pub agreed_date: Option<NaiveDate>,
    /// The milestone's dates are a template's placeholder (its tasks' too): they promise
    /// nothing, so the work is never overdue (gate C-6).
    pub dates_placeholder: bool,
    /// Where the dates were, when they moved in the last [`MOVED_DAYS`] days.
    pub moved_from: Option<(NaiveDate, NaiveDate)>,
}

/// How long My work says that dates moved.
pub const MOVED_DAYS: i64 = 3;

type Tuple = (
    bool,              // is_task
    Uuid,              // item id
    Uuid,              // project id
    String,            // project code
    String,            // project name
    Uuid,              // milestone id
    String,            // milestone name
    String,            // milestone kind
    String,            // item name
    String,            // status
    NaiveDate,         // planned_start
    NaiveDate,         // planned_end
    Option<NaiveDate>, // milestone agreed date
    bool,              // milestone dates_placeholder
    Option<NaiveDate>, // moved from: start
    Option<NaiveDate>, // moved from: end
);

fn decode<T>(what: &str, text: &str, parsed: Option<T>) -> Result<T, sqlx::Error> {
    parsed.ok_or_else(|| sqlx::Error::ColumnDecode {
        index: what.to_string(),
        source: format!("unknown value {text:?}").into(),
    })
}

/// The caller's own open work (D15): tasks assigned to them, and milestones without tasks
/// assigned to them whole (a milestone with tasks is carried by its tasks), not done, on
/// non-archived projects. Sorted by end, start, project code, then name and id so the order is
/// total. At most `limit` rows; the flag says more existed (the latest are cut).
pub async fn mine(
    conn: &mut PgConnection,
    me: UserId,
    limit: i64,
    now: DateTime<Utc>,
) -> Result<(Vec<WorkRow>, bool), sqlx::Error> {
    let rows: Vec<Tuple> = sqlx::query_as(
        "select * from (             select true, t.id, p.id, p.code, p.name, m.id, m.name, m.kind, t.name, t.status,                    t.planned_start, t.planned_end, m.agreed_date, m.dates_placeholder, case when t.moved_at > $3 then t.moved_from_start end, case when t.moved_at > $3 then t.moved_from_end end             from app.tasks t             join app.milestones m on m.id = t.milestone_id             join app.projects p on p.id = t.project_id and p.archived_at is null             where t.assignee_user_id = $1 and t.status <> 'done'             union all             select false, m.id, p.id, p.code, p.name, m.id, m.name, m.kind, m.name, m.status,                    m.planned_start, m.planned_end, m.agreed_date, m.dates_placeholder, case when m.moved_at > $3 then m.moved_from_start end, case when m.moved_at > $3 then m.moved_from_end end             from app.milestones m             join app.milestone_assignees ma on ma.milestone_id = m.id and ma.user_id = $1             join app.projects p on p.id = m.project_id and p.archived_at is null             where m.status <> 'done'               and not exists (select 1 from app.tasks x where x.milestone_id = m.id)          ) w(is_task, id, project_id, code, project_name, milestone_id, milestone_name, kind,              name, status, planned_start, planned_end, agreed_date, dates_placeholder, moved_from_start, moved_from_end)          order by planned_end, planned_start, code, name, id limit $2",
    )
    .bind(me.as_uuid())
    .bind(limit.saturating_add(1))
    .bind(now - chrono::Duration::days(MOVED_DAYS))
    .fetch_all(&mut *conn)
    .await?;
    let truncated = i64::try_from(rows.len()).unwrap_or(i64::MAX) > limit;
    let keep = usize::try_from(limit.max(0)).unwrap_or(usize::MAX);
    let mut out = Vec::with_capacity(rows.len().min(keep));
    for (
        is_task,
        id,
        project,
        code,
        pname,
        mid,
        mname,
        kind,
        name,
        status,
        start,
        end,
        agreed,
        placeholder,
        moved_start,
        moved_end,
    ) in rows.into_iter().take(keep)
    {
        let span = Span::new(start, end).ok_or_else(|| sqlx::Error::ColumnDecode {
            index: "planned_end".to_string(),
            source: "planned_end before planned_start".into(),
        })?;
        out.push(WorkRow {
            item: if is_task {
                ItemRef::Task(TaskId(id))
            } else {
                ItemRef::Milestone(MilestoneId(id))
            },
            project_id: ProjectId(project),
            project_code: code,
            project_name: pname,
            milestone_id: MilestoneId(mid),
            milestone_name: mname,
            milestone_kind: decode("milestone kind", &kind, MilestoneKind::parse(&kind))?,
            name,
            status: decode("status", &status, WorkStatus::parse(&status))?,
            span,
            agreed_date: agreed,
            dates_placeholder: placeholder,
            moved_from: moved_start.zip(moved_end),
        });
    }
    Ok((out, truncated))
}

/// The project of `item` when `me` is its assignee (a task's assignee, or one of a milestone's
/// whole assignees) and the row is visible to the caller; `None` otherwise. Takes no lock:
/// the status functions that follow lock the project themselves.
pub async fn is_assignee(
    conn: &mut PgConnection,
    item: ItemRef,
    me: UserId,
) -> Result<Option<ProjectId>, sqlx::Error> {
    let project: Option<Uuid> = match item {
        ItemRef::Task(t) => {
            sqlx::query_scalar(
                "select project_id from app.tasks where id = $1 and assignee_user_id = $2",
            )
            .bind(t.as_uuid())
            .bind(me.as_uuid())
            .fetch_optional(&mut *conn)
            .await?
        }
        ItemRef::Milestone(m) => {
            sqlx::query_scalar(
                "select m.project_id from app.milestones m                  join app.milestone_assignees ma on ma.milestone_id = m.id                  where m.id = $1 and ma.user_id = $2",
            )
            .bind(m.as_uuid())
            .bind(me.as_uuid())
            .fetch_optional(&mut *conn)
            .await?
        }
    };
    Ok(project.map(ProjectId))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusOutcome {
    Applied,
    /// Not the assignee any more (or the row is gone or invisible): the uniform 404.
    NotFound,
    /// `status_not_here`, `has_tasks`, `milestone_done` or `plan_not_confirmed`.
    /// (`status_not_here` also for Done on a task of a review or delivery milestone.)
    Refused(&'static str),
}

/// Set the status of one of my own items, with the project page's rules (D16). The project is
/// locked first and the assignment is checked again under the lock, so a reassignment that
/// raced the caller wins. A milestone is settable only when it is internal (review milestones
/// finish by the client's approval, delivery by release) and has no tasks. For the same reason
/// a task of a review or delivery milestone is never set Done from here (gate S-1): the last
/// one would complete the milestone without the approval or the release.
pub async fn set_status(
    conn: &mut PgConnection,
    item: ItemRef,
    me: UserId,
    status: WorkStatus,
    now: DateTime<Utc>,
) -> Result<StatusOutcome, sqlx::Error> {
    let Some(project) = is_assignee(conn, item, me).await? else {
        return Ok(StatusOutcome::NotFound);
    };
    if crate::milestones::lock_project(conn, project)
        .await?
        .is_none()
    {
        return Ok(StatusOutcome::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    if is_assignee(conn, item, me).await? != Some(project) {
        return Ok(StatusOutcome::NotFound);
    }
    match item {
        ItemRef::Task(task) => {
            if status == WorkStatus::Done
                && task_milestone_kind(conn, task).await? != Some(MilestoneKind::Internal)
            {
                return Ok(StatusOutcome::Refused("status_not_here"));
            }
            match crate::tasks::set_status(conn, task, status, now).await? {
                crate::tasks::TaskOutcome::Applied | crate::tasks::TaskOutcome::Created(_) => {
                    Ok(StatusOutcome::Applied)
                }
                crate::tasks::TaskOutcome::NotFound => Ok(StatusOutcome::NotFound),
                crate::tasks::TaskOutcome::Refused(code) => Ok(StatusOutcome::Refused(code)),
            }
        }
        ItemRef::Milestone(id) => {
            let Some(m) = crate::milestones::get(conn, id).await? else {
                return Ok(StatusOutcome::NotFound);
            };
            if m.kind != MilestoneKind::Internal {
                return Ok(StatusOutcome::Refused("status_not_here"));
            }
            match crate::milestones::set_status(conn, id, status, now).await? {
                crate::milestones::StatusOutcome::Applied => Ok(StatusOutcome::Applied),
                crate::milestones::StatusOutcome::NotFound => Ok(StatusOutcome::NotFound),
                crate::milestones::StatusOutcome::Refused(code) => Ok(StatusOutcome::Refused(code)),
            }
        }
    }
}

/// The kind of a task's milestone (`None` when the task is not visible).
async fn task_milestone_kind(
    conn: &mut PgConnection,
    task: TaskId,
) -> Result<Option<MilestoneKind>, sqlx::Error> {
    let kind: Option<String> = sqlx::query_scalar(
        "select m.kind from app.tasks t join app.milestones m on m.id = t.milestone_id where t.id = $1",
    )
    .bind(task.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(kind.as_deref().and_then(MilestoneKind::parse))
}
