//! Tasks: the optional split of a milestone. Studio-only (clients never receive them).
//! A task's dates lie inside its milestone's planned dates; a split milestone is done when all
//! its tasks are. Every write takes the project lock first (see `milestones::lock_project`).

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{MilestoneId, ProjectId, TaskId, UserId};
use domain::planning::{MilestoneKind, WorkStatus, check_task_window};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::milestones::{
    MilestoneRow, all_active_studio_users, delivers_unconfirmed, ensure_member,
    get as get_milestone, lock_project, remove_milestone_assignees, write_status,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRow {
    pub id: TaskId,
    pub milestone_id: MilestoneId,
    pub position: i32,
    pub name: String,
    pub status: WorkStatus,
    pub planned_start: NaiveDate,
    pub planned_end: NaiveDate,
    pub assignee_user_id: Option<UserId>,
}

type Raw = (
    Uuid,
    Uuid,
    i32,
    String,
    String,
    NaiveDate,
    NaiveDate,
    Option<Uuid>,
);

const SELECT: &str = "select id, milestone_id, position, name, status, planned_start, planned_end, \
     assignee_user_id from app.tasks";

fn convert(raw: Raw) -> Option<TaskRow> {
    let (id, milestone, position, name, status, planned_start, planned_end, assignee) = raw;
    Some(TaskRow {
        id: TaskId(id),
        milestone_id: MilestoneId(milestone),
        position,
        name,
        status: WorkStatus::parse(&status)?,
        planned_start,
        planned_end,
        assignee_user_id: assignee.map(UserId),
    })
}

pub async fn list(
    conn: &mut PgConnection,
    milestone: MilestoneId,
) -> Result<Vec<TaskRow>, sqlx::Error> {
    let rows: Vec<Raw> = sqlx::query_as(&format!(
        "{SELECT} where milestone_id = $1 order by position"
    ))
    .bind(milestone.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().filter_map(convert).collect())
}

pub async fn list_for_project(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<TaskRow>, sqlx::Error> {
    let rows: Vec<Raw> = sqlx::query_as(&format!(
        "{SELECT} where project_id = $1 order by milestone_id, position"
    ))
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().filter_map(convert).collect())
}

/// Active studio users, the people work can be assigned to on `today` (studio-local date):
/// freelancers whose access has ended are left out (review P-3 v2).
pub async fn assignable_people(
    conn: &mut PgConnection,
    today: NaiveDate,
) -> Result<Vec<AssignableRow>, sqlx::Error> {
    sqlx::query_as(
        "select u.id, u.display_name, r.name as role_name, \
                case when m.is_freelancer then m.access_ends_on end as access_ends_on \
         from app.users u \
         join app.studio_memberships m on m.user_id = u.id \
         left join app.roles r on r.id = m.role_id \
         where u.side = 'studio' and u.status = 'active' \
           and not (m.is_freelancer and m.access_ends_on < $1) \
         order by lower(u.display_name), u.id",
    )
    .bind(today)
    .fetch_all(conn)
    .await
}

/// Someone work can be given to: id, name, role name (UX 10.1) and a freelancer's last day.
pub type AssignableRow = (Uuid, String, Option<String>, Option<NaiveDate>);

/// Display names of the given users (for showing task assignees and who did what). Someone
/// deactivated is marked, since they still appear in history (review F-11).
pub async fn display_names(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<std::collections::HashMap<Uuid, String>, sqlx::Error> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select id, case when status = 'deactivated' then display_name || ' (deactivated)' \
                             else display_name end \
             from app.users where id = any($1)",
    )
    .bind(ids)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().collect())
}

pub async fn get(conn: &mut PgConnection, id: TaskId) -> Result<Option<TaskRow>, sqlx::Error> {
    let row: Option<Raw> = sqlx::query_as(&format!("{SELECT} where id = $1"))
        .bind(id.as_uuid())
        .fetch_optional(conn)
        .await?;
    Ok(row.and_then(convert))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskOutcome {
    Created(TaskId),
    Applied,
    NotFound,
    /// `bad_dates`, `task_outside_milestone`, `invalid_assignee`, `milestone_done` or
    /// `plan_not_confirmed`.
    Refused(&'static str),
}

/// Lock the project of `milestone`, then read the milestone as it now is. `None` when either
/// cannot be seen.
async fn lock_milestone(
    conn: &mut PgConnection,
    milestone: MilestoneId,
) -> Result<Option<MilestoneRow>, sqlx::Error> {
    let Some(found) = get_milestone(conn, milestone).await? else {
        return Ok(None);
    };
    if lock_project(conn, found.project_id).await?.is_none() {
        return Ok(None);
    }
    get_milestone(conn, milestone).await
}

/// Lock the project of a task, then read the task (and its milestone) as they now are.
async fn lock_task(
    conn: &mut PgConnection,
    id: TaskId,
) -> Result<Option<(TaskRow, MilestoneRow)>, sqlx::Error> {
    let Some(task) = get(conn, id).await? else {
        return Ok(None);
    };
    if lock_milestone(conn, task.milestone_id).await?.is_none() {
        return Ok(None);
    }
    let Some(task) = get(conn, id).await? else {
        return Ok(None);
    };
    let Some(parent) = get_milestone(conn, task.milestone_id).await? else {
        return Ok(None);
    };
    Ok(Some((task, parent)))
}

/// Whether the milestone would be done once `task` (when given) is done and every other task
/// is as it is now, and that would deliver a project whose plan was never confirmed.
async fn completes_unconfirmed_delivery(
    conn: &mut PgConnection,
    milestone: MilestoneId,
    except: TaskId,
) -> Result<bool, sqlx::Error> {
    let Some(parent) = get_milestone(conn, milestone).await? else {
        return Ok(false);
    };
    if !delivers_unconfirmed(conn, &parent).await? {
        return Ok(false);
    }
    let open_others: i64 = sqlx::query_scalar(
        "select count(*) from app.tasks where milestone_id = $1 and id <> $2 and status <> 'done'",
    )
    .bind(milestone.as_uuid())
    .bind(except.as_uuid())
    .fetch_one(conn)
    .await?;
    Ok(open_others == 0)
}

/// Re-derive the milestone's status from its tasks (`domain::review::rolled_up_status`): all
/// done is Done, any progress is InProgress, otherwise NotStarted. A milestone without tasks is
/// left as it is, and so is a review milestone: its status follows the review (Plan 4 D18; the
/// database refuses any other writer, `app.guard_review_milestone_status`). The Delivery
/// milestone is never finished here: only a release does that (SPEC-1).
async fn recompute_milestone(
    conn: &mut PgConnection,
    milestone: MilestoneId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let row: Option<(String, String)> =
        sqlx::query_as("select kind, status from app.milestones where id = $1")
            .bind(milestone.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let Some((kind, current)) = row else {
        return Ok(());
    };
    let (Some(kind), Some(current)) = (MilestoneKind::parse(&kind), WorkStatus::parse(&current))
    else {
        return Ok(());
    };
    let (total, done, started): (i64, i64, i64) = sqlx::query_as(
        "select count(*), count(*) filter (where status = 'done'), \
         count(*) filter (where status <> 'not_started') \
         from app.tasks where milestone_id = $1",
    )
    .bind(milestone.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    let n = |v: i64| u32::try_from(v).unwrap_or(u32::MAX);
    if let Some(status) =
        domain::review::rolled_up_status(kind, current, n(done), n(total), n(started))
    {
        write_status(conn, milestone, status, now).await?;
    }
    Ok(())
}

pub async fn create(
    conn: &mut PgConnection,
    milestone: MilestoneId,
    name: &str,
    start: NaiveDate,
    end: NaiveDate,
    assignee: Option<UserId>,
    now: DateTime<Utc>,
) -> Result<TaskOutcome, sqlx::Error> {
    let Some(parent) = lock_milestone(conn, milestone).await? else {
        return Ok(TaskOutcome::NotFound);
    };
    if let Err(code) = check_task_window(&parent.facts(), start, end) {
        return Ok(TaskOutcome::Refused(code));
    }
    if let Some(user) = assignee
        && !all_active_studio_users(conn, &[user.as_uuid()]).await?
    {
        return Ok(TaskOutcome::Refused("invalid_assignee"));
    }
    let existing: i64 =
        sqlx::query_scalar("select count(*) from app.tasks where milestone_id = $1")
            .bind(milestone.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    let first_split = existing == 0;
    let mut assignee = assignee;
    let mut status = WorkStatus::NotStarted;
    // A new (open) task in a finished milestone would un-finish it, and un-deliver the project:
    // whether it is the first split or one more task (review B3-2).
    if parent.status == WorkStatus::Done {
        return Ok(TaskOutcome::Refused("milestone_done"));
    }
    if first_split {
        // The first task carries the work already started, so the split does not send the
        // milestone back to Not started.
        status = parent.status;
        // From now on work is assigned per task: a sole whole-milestone assignee moves onto
        // the first task (unless it names someone), everyone else is unassigned.
        let removed = remove_milestone_assignees(conn, milestone, &[]).await?;
        // Only someone work can still go to today (not a freelancer whose access ended:
        // review S3-9).
        let today = now.with_timezone(&domain::clock::studio_tz()).date_naive();
        if assignee.is_none()
            && let [only] = removed.as_slice()
            && crate::project_people::all_assignable(conn, &[*only], today).await?
        {
            assignee = Some(UserId(*only));
        }
        // Whoever no longer has any assignment here loses project access (review P-4).
        let by: Uuid = sqlx::query_scalar("select app.current_user_id()")
            .fetch_one(&mut *conn)
            .await?;
        for gone in removed
            .iter()
            .filter(|u| assignee.map(|a| a.as_uuid()) != Some(**u))
        {
            crate::project_people::release_if_unassigned(
                conn,
                parent.project_id,
                UserId(*gone),
                UserId(by),
                now,
            )
            .await?;
        }
    }
    let id = TaskId::new();
    sqlx::query(
        "insert into app.tasks (id, studio_id, milestone_id, project_id, position, name, planned_start, \
                                planned_end, assignee_user_id, status) \
         select $1, app.current_studio_id(), $2, $3, coalesce(max(position) + 1, 0), $4, $5, $6, $7, $8 \
         from app.tasks where milestone_id = $2",
    )
    .bind(id.as_uuid())
    .bind(milestone.as_uuid())
    .bind(parent.project_id.as_uuid())
    .bind(name)
    .bind(start)
    .bind(end)
    .bind(assignee.map(|u| u.as_uuid()))
    .bind(status.as_str())
    .execute(&mut *conn)
    .await?;
    if let Some(user) = assignee {
        ensure_member(conn, parent.project_id, user.as_uuid()).await?;
    }
    recompute_milestone(conn, milestone, now).await?;
    Ok(TaskOutcome::Created(id))
}

#[derive(Debug, Clone, Default)]
pub struct TaskPatch<'a> {
    pub name: Option<&'a str>,
    pub planned_start: Option<NaiveDate>,
    pub planned_end: Option<NaiveDate>,
    /// `Some(None)` unassigns.
    pub assignee: Option<Option<UserId>>,
}

pub async fn update(
    conn: &mut PgConnection,
    id: TaskId,
    patch: &TaskPatch<'_>,
) -> Result<TaskOutcome, sqlx::Error> {
    update_returning(conn, id, patch).await.map(|(out, _)| out)
}

/// [`update`], also answering the assignee the task had before, read under the project lock
/// (review S3-3: a concurrent edit cannot slip in between reading it and releasing them).
pub async fn update_returning(
    conn: &mut PgConnection,
    id: TaskId,
    patch: &TaskPatch<'_>,
) -> Result<(TaskOutcome, Option<UserId>), sqlx::Error> {
    let Some((task, parent)) = lock_task(conn, id).await? else {
        return Ok((TaskOutcome::NotFound, None));
    };
    let before = task.assignee_user_id;
    let out = update_locked(conn, id, patch, task, parent).await?;
    Ok((out, before))
}

async fn update_locked(
    conn: &mut PgConnection,
    id: TaskId,
    patch: &TaskPatch<'_>,
    task: TaskRow,
    parent: MilestoneRow,
) -> Result<TaskOutcome, sqlx::Error> {
    let start = patch.planned_start.unwrap_or(task.planned_start);
    let end = patch.planned_end.unwrap_or(task.planned_end);
    // The window is checked only when the dates change, so a task left outside its milestone
    // (by older rules) can still be renamed or reassigned.
    if (start, end) != (task.planned_start, task.planned_end)
        && let Err(code) = check_task_window(&parent.facts(), start, end)
    {
        return Ok(TaskOutcome::Refused(code));
    }
    let assignee = match patch.assignee {
        Some(value) => value,
        None => task.assignee_user_id,
    };
    if let Some(user) = patch.assignee.flatten()
        && !all_active_studio_users(conn, &[user.as_uuid()]).await?
    {
        return Ok(TaskOutcome::Refused("invalid_assignee"));
    }
    sqlx::query(
        "update app.tasks set name = $2, planned_start = $3, planned_end = $4, assignee_user_id = $5 \
         where id = $1",
    )
    .bind(id.as_uuid())
    .bind(patch.name.unwrap_or(&task.name))
    .bind(start)
    .bind(end)
    .bind(assignee.map(|u| u.as_uuid()))
    .execute(&mut *conn)
    .await?;
    if let Some(user) = patch.assignee.flatten() {
        ensure_member(conn, parent.project_id, user.as_uuid()).await?;
    }
    Ok(TaskOutcome::Applied)
}

pub async fn delete(
    conn: &mut PgConnection,
    id: TaskId,
    now: DateTime<Utc>,
) -> Result<TaskOutcome, sqlx::Error> {
    delete_returning(conn, id, now).await.map(|(out, _)| out)
}

/// [`delete`], also answering the assignee the task had, read under the project lock.
pub async fn delete_returning(
    conn: &mut PgConnection,
    id: TaskId,
    now: DateTime<Utc>,
) -> Result<(TaskOutcome, Option<UserId>), sqlx::Error> {
    let Some((task, parent)) = lock_task(conn, id).await? else {
        return Ok((TaskOutcome::NotFound, None));
    };
    let before = task.assignee_user_id;
    let out = delete_locked(conn, id, task, parent.project_id, now).await?;
    Ok((out, before))
}

async fn delete_locked(
    conn: &mut PgConnection,
    id: TaskId,
    task: TaskRow,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<TaskOutcome, sqlx::Error> {
    // The time the milestone finishes at is read after the project lock (RACE-1).
    let now = crate::history::after_lock(conn, project, now).await?;
    // Removing the last open task finishes the milestone just as completing it would.
    let others: i64 =
        sqlx::query_scalar("select count(*) from app.tasks where milestone_id = $1 and id <> $2")
            .bind(task.milestone_id.as_uuid())
            .bind(id.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    if others > 0
        && task.status != WorkStatus::Done
        && completes_unconfirmed_delivery(conn, task.milestone_id, id).await?
    {
        return Ok(TaskOutcome::Refused("plan_not_confirmed"));
    }
    sqlx::query("delete from app.tasks where id = $1")
        .bind(id.as_uuid())
        .execute(&mut *conn)
        .await?;
    recompute_milestone(conn, task.milestone_id, now).await?;
    Ok(TaskOutcome::Applied)
}

pub async fn set_status(
    conn: &mut PgConnection,
    id: TaskId,
    status: WorkStatus,
    now: DateTime<Utc>,
) -> Result<TaskOutcome, sqlx::Error> {
    let Some((task, parent)) = lock_task(conn, id).await? else {
        return Ok(TaskOutcome::NotFound);
    };
    // The time the milestone finishes at is read after the project lock (RACE-1).
    let now = crate::history::after_lock(conn, parent.project_id, now).await?;
    if status == WorkStatus::Done
        && completes_unconfirmed_delivery(conn, task.milestone_id, id).await?
    {
        return Ok(TaskOutcome::Refused("plan_not_confirmed"));
    }
    sqlx::query("update app.tasks set status = $2 where id = $1")
        .bind(id.as_uuid())
        .bind(status.as_str())
        .execute(&mut *conn)
        .await?;
    recompute_milestone(conn, task.milestone_id, now).await?;
    Ok(TaskOutcome::Applied)
}
