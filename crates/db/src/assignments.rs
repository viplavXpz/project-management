//! Comment assignments and the My work feed (Plan 4 Slice E; D27).
//!
//! One current assignee per comment (`app.comment_assignments`); the history is the studio
//! audit (`comment.assigned` with before/after, `comment.unassigned` when a person leaves the
//! project). Studio context only. Writes run under the project lock (`lock_media_project`,
//! Concurrency rule 1) so an assignment never interleaves with a send or a status action.
//! Work waits while a comment's extra-round request is pending (D6): no assignment then.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{CommentId, ProjectId, UserId, VersionId, VersionItemId};
use domain::review::CommentStatus;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::approval_requests::pending_for_comment;
use crate::audit::{AuditEntry, record};
use crate::versions::{Outcome, audit_entry, lock_media_project};

const ASSIGNABLE: &str = "select u.id, u.display_name \
     from app.users u \
     join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id \
     join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id \
     where u.side = 'studio' and u.status = 'active' \
       and not (m.is_freelancer and m.access_ends_on < $2) \
       and (r.project_scope = 'all' \
            or exists (select 1 from app.project_members pm \
                       where pm.project_id = $1 and pm.user_id = u.id \
                         and pm.role_id is null and pm.status = 'active'))";

/// Whether `user` is a studio person who can be given work on `project` on `today`: active,
/// not a freelancer whose access ended, and either reaching every project or an active member
/// of this one.
async fn is_assignable(
    conn: &mut PgConnection,
    project: ProjectId,
    user: UserId,
    today: NaiveDate,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(&format!("select exists ({ASSIGNABLE} and u.id = $3)"))
        .bind(project.as_uuid())
        .bind(today)
        .bind(user.as_uuid())
        .fetch_one(conn)
        .await
}

/// The studio people comments of `project` can be assigned to, by name.
pub async fn assignable(
    conn: &mut PgConnection,
    project: ProjectId,
    today: NaiveDate,
) -> Result<Vec<(UserId, String)>, sqlx::Error> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(&format!(
        "{ASSIGNABLE} order by lower(u.display_name), u.id"
    ))
    .bind(project.as_uuid())
    .bind(today)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|(id, n)| (UserId(id), n)).collect())
}

/// Give a comment to `assignee`, or take it back (`None`). Refusals: `project_archived`,
/// `comment_not_sent` (a logged comment is not sent yet), `comment_closed` (verified, not
/// changing or resolved), `extra_round_pending` (D6), `not_on_project` (the assignee).
/// `NotFound` when the caller cannot see the comment (drafts never). Idempotent for the same
/// assignee. Audited with before and after; `updated_at` moves so polling shows it.
pub async fn assign(
    conn: &mut PgConnection,
    project: ProjectId,
    comment: CommentId,
    assignee: Option<UserId>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let c: Option<(String,)> = sqlx::query_as(
        "select status from app.comments \
         where id = $1 and project_id = $2 and deleted_at is null",
    )
    .bind(comment.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((status,)) = c else {
        return Ok(Outcome::NotFound);
    };
    if status == "pending" {
        return Ok(Outcome::NotFound);
    }
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if status == "logged" {
        return Ok(Outcome::Refused("comment_not_sent"));
    }
    if matches!(status.as_str(), "verified" | "not_changing" | "resolved") {
        return Ok(Outcome::Refused("comment_closed"));
    }
    if pending_for_comment(conn, comment).await? {
        return Ok(Outcome::Refused("extra_round_pending"));
    }
    if let Some(a) = assignee {
        let today = domain::planning::today_ist(now);
        if !is_assignable(conn, project, a, today).await? {
            return Ok(Outcome::Refused("not_on_project"));
        }
    }
    let before: Option<Uuid> =
        sqlx::query_scalar("select assignee_id from app.comment_assignments where comment_id = $1")
            .bind(comment.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    if before == assignee.map(|a| a.as_uuid()) {
        return Ok(Outcome::Done(()));
    }
    match assignee {
        Some(a) => {
            sqlx::query(
                "insert into app.comment_assignments \
                 (comment_id, studio_id, project_id, assignee_id, assigned_by, assigned_at) \
                 values ($1, $2, $3, $4, $5, $6) \
                 on conflict (comment_id) do update set assignee_id = excluded.assignee_id, \
                 assigned_by = excluded.assigned_by, assigned_at = excluded.assigned_at",
            )
            .bind(comment.as_uuid())
            .bind(locked.studio.as_uuid())
            .bind(project.as_uuid())
            .bind(a.as_uuid())
            .bind(by.as_uuid())
            .bind(now)
            .execute(&mut *conn)
            .await?;
        }
        None => {
            sqlx::query("delete from app.comment_assignments where comment_id = $1")
                .bind(comment.as_uuid())
                .execute(&mut *conn)
                .await?;
        }
    }
    touch(conn, &[comment.as_uuid()], now).await?;
    record(
        conn,
        audit_entry(
            by,
            "comment.assigned",
            "comment",
            comment.as_uuid(),
            json!({
                "project": project,
                "before": { "assignee": before },
                "after": { "assignee": assignee },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

/// Move `updated_at` so a polling reader sees the change.
async fn touch(
    conn: &mut PgConnection,
    comments: &[Uuid],
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("update app.comments set updated_at = greatest(updated_at, $2) where id = any($1)")
        .bind(comments)
        .bind(now)
        .execute(conn)
        .await?;
    Ok(())
}

/// Drop every assignment `user` holds on `project` (they left the project's studio people).
/// Called inside the transaction of the removal, under the project lock the caller holds.
/// One `comment.unassigned` audit entry per comment. Returns how many were cleared.
pub async fn clear_for_user(
    conn: &mut PgConnection,
    project: ProjectId,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<u64, sqlx::Error> {
    let gone: Vec<Uuid> = sqlx::query_scalar(
        "delete from app.comment_assignments where project_id = $1 and assignee_id = $2 \
         returning comment_id",
    )
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    if gone.is_empty() {
        return Ok(0);
    }
    touch(conn, &gone, now).await?;
    for c in &gone {
        record(
            conn,
            AuditEntry {
                actor: None,
                preview_of: None,
                action: "comment.unassigned",
                target_type: "comment",
                target_id: Some(*c),
                data: json!({
                    "project": project,
                    "before": { "assignee": user },
                    "after": { "assignee": null },
                    "reason": "left_project",
                }),
                at: now,
            },
        )
        .await?;
    }
    Ok(gone.len() as u64)
}

/// One row of the My work feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixRow {
    pub comment_id: CommentId,
    pub project_id: ProjectId,
    pub project_name: String,
    pub milestone_name: String,
    pub version_id: VersionId,
    pub item_id: VersionItemId,
    pub file_id: Uuid,
    pub number: Option<i32>,
    pub status: CommentStatus,
    /// The video frame, when the comment is on one.
    pub frame: Option<u64>,
    /// The milestone's planned end: when the studio means to be done.
    pub due: Option<NaiveDate>,
    pub assigned_at: DateTime<Utc>,
}

/// The open, in-progress and reopened comments assigned to `user` on projects they can see,
/// oldest assignment first (Plan 5 My work). Always the caller's own: any other `user` gets
/// nothing, whatever the studio policy would let them read.
pub async fn fixes_for(conn: &mut PgConnection, user: UserId) -> Result<Vec<FixRow>, sqlx::Error> {
    type Raw = (
        Uuid,
        Uuid,
        String,
        String,
        Uuid,
        Uuid,
        Uuid,
        Option<i32>,
        String,
        Option<i64>,
        NaiveDate,
        DateTime<Utc>,
    );
    let rows: Vec<Raw> = sqlx::query_as(
        "select c.id, c.project_id, p.name, m.name, c.version_id, c.version_item_id, c.file_id, \
                c.number, c.status, c.frame_index, m.planned_end, ca.assigned_at \
         from app.comment_assignments ca \
         join app.comments c on c.id = ca.comment_id \
         join app.projects p on p.id = c.project_id \
         join app.milestones m on m.id = c.milestone_id \
         where ca.assignee_id = $1 and $1 = app.current_user_id() \
           and c.deleted_at is null and c.status in ('open', 'in_progress', 'reopened') \
           and p.archived_at is null \
         order by ca.assigned_at, c.id",
    )
    .bind(user.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(
            |(id, project, pname, mname, version, item, file, number, status, frame, due, at)| {
                Some(FixRow {
                    comment_id: CommentId(id),
                    project_id: ProjectId(project),
                    project_name: pname,
                    milestone_name: mname,
                    version_id: VersionId(version),
                    item_id: VersionItemId(item),
                    file_id: file,
                    number,
                    status: CommentStatus::parse(&status)?,
                    frame: frame.and_then(|f| u64::try_from(f).ok()),
                    due: Some(due),
                    assigned_at: at,
                })
            },
        )
        .collect())
}
