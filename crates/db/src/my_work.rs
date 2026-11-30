//! My work (Plan 5 S4, D15): the caller's own open bookings.

use chrono::NaiveDate;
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
}

type Tuple = (
    bool,           // is_task
    Uuid,           // item id
    Uuid,           // project id
    String,         // project code
    String,         // project name
    Uuid,           // milestone id
    String,         // milestone name
    String,         // milestone kind
    String,         // item name
    String,         // status
    NaiveDate,      // planned_start
    NaiveDate,      // planned_end
    Option<NaiveDate>, // milestone agreed date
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
) -> Result<(Vec<WorkRow>, bool), sqlx::Error> {
    let rows: Vec<Tuple> = sqlx::query_as(
        "select * from (             select true, t.id, p.id, p.code, p.name, m.id, m.name, m.kind, t.name, t.status,                    t.planned_start, t.planned_end, m.agreed_date             from app.tasks t             join app.milestones m on m.id = t.milestone_id             join app.projects p on p.id = t.project_id and p.archived_at is null             where t.assignee_user_id = $1 and t.status <> 'done'             union all             select false, m.id, p.id, p.code, p.name, m.id, m.name, m.kind, m.name, m.status,                    m.planned_start, m.planned_end, m.agreed_date             from app.milestones m             join app.milestone_assignees ma on ma.milestone_id = m.id and ma.user_id = $1             join app.projects p on p.id = m.project_id and p.archived_at is null             where m.status <> 'done'               and not exists (select 1 from app.tasks x where x.milestone_id = m.id)          ) w(is_task, id, project_id, code, project_name, milestone_id, milestone_name, kind,              name, status, planned_start, planned_end, agreed_date)          order by planned_end, planned_start, code, name, id limit $2",
    )
    .bind(me.as_uuid())
    .bind(limit.saturating_add(1))
    .fetch_all(&mut *conn)
    .await?;
    let truncated = i64::try_from(rows.len()).unwrap_or(i64::MAX) > limit;
    let keep = usize::try_from(limit.max(0)).unwrap_or(usize::MAX);
    let mut out = Vec::with_capacity(rows.len().min(keep));
    for (is_task, id, project, code, pname, mid, mname, kind, name, status, start, end, agreed) in
        rows.into_iter().take(keep)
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
