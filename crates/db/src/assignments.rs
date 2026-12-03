//! Comment assignments and the My work feed (Plan 4 Slice E; D27).
//!
//! One current assignee per comment (`app.comment_assignments`); the history is the studio
//! audit (`comment.assigned` with before/after, `comment.auto_assigned` when the portal gave it by
//! itself (`rounds::auto_assign`), `comment.unassigned` when a person leaves the project). Studio context only. Writes run under the project lock (`lock_media_project`,
//! Concurrency rule 1) so an assignment never interleaves with a send or a status action.
//! Work waits while a comment's extra-round request is pending (D6): no assignment then.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{CommentId, ProjectId, UserId, VersionId, VersionItemId};
use domain::review::CommentStatus;
use serde_json::json;
use sqlx::{PgConnection, Row};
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
/// assignee. Audited with before and after. The comment row is not touched (S-5, fix round A:
/// its `updated_at` is what the client's poll reads; an assignment is studio-only, and the
/// studio's list is always read whole).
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
    let now = crate::history::after_lock(conn, project, now).await?;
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
    let held: Option<(Uuid, bool)> = sqlx::query_as(
        "select assignee_id, auto from app.comment_assignments where comment_id = $1",
    )
    .bind(comment.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let before = held.map(|(id, _)| id);
    // Saying yes to what the portal gave by itself makes it a person's choice (D6).
    if before == assignee.map(|a| a.as_uuid()) && !held.is_some_and(|(_, auto)| auto) {
        return Ok(Outcome::Done(()));
    }
    match assignee {
        Some(a) => {
            sqlx::query(
                "insert into app.comment_assignments \
                 (comment_id, studio_id, project_id, assignee_id, assigned_by, assigned_at, auto) \
                 values ($1, $2, $3, $4, $5, $6, false) \
                 on conflict (comment_id) do update set assignee_id = excluded.assignee_id, \
                 assigned_by = excluded.assigned_by, assigned_at = excluded.assigned_at, \
                 auto = false, passed_from = null, handed_over_at = null, reason = null",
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

/// The result of [`assign_many`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Assigned {
    pub assigned: Vec<CommentId>,
    /// Left alone: the client team disagrees on them.
    pub disputed: Vec<CommentId>,
}

/// Give several comments to one person ("Give all"), each under [`assign`]'s rules. With
/// `skip_disputed`, comments the client team disagrees on are left out and named. The first
/// refusal is the answer and the caller must roll back.
#[allow(clippy::too_many_arguments)]
pub async fn assign_many(
    conn: &mut PgConnection,
    project: ProjectId,
    comments: &[CommentId],
    assignee: UserId,
    skip_disputed: bool,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<Assigned>, sqlx::Error> {
    // Under the lock, so a "Disagree" that raced is either seen or comes after.
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let mut out = Assigned::default();
    for c in comments {
        if skip_disputed {
            let disputed: bool = sqlx::query_scalar("select cardinality(app.disputed_by($1)) > 0")
                .bind(c.as_uuid())
                .fetch_one(&mut *conn)
                .await?;
            if disputed {
                out.disputed.push(*c);
                continue;
            }
        }
        match assign(conn, project, *c, Some(assignee), by, now).await? {
            Outcome::Done(()) => out.assigned.push(*c),
            Outcome::Refused(code) => return Ok(Outcome::Refused(code)),
            Outcome::NotFound => return Ok(Outcome::NotFound),
        }
    }
    Ok(Outcome::Done(out))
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

/// Passed on by a colleague, for who has the comment now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandedOver {
    /// Who passed it on.
    pub name: String,
    pub reason: Option<String>,
}

/// SQL: `handed_name` and `handed_reason` of the assignment `ca`; null unless the assignment that
/// stands is a hand-over (migration 0048).
pub(crate) const HANDED_OVER: &str = "\
    case when ca.handed_over_at = ca.assigned_at \
         then (select hu.display_name from app.users hu where hu.id = ca.assigned_by) end \
         as handed_name, \
    case when ca.handed_over_at = ca.assigned_at then ca.reason end as handed_reason";

pub(crate) fn handed_over_from(
    row: &sqlx::postgres::PgRow,
) -> Result<Option<HandedOver>, sqlx::Error> {
    let name: Option<String> = row.try_get("handed_name")?;
    let reason = row.try_get("handed_reason")?;
    Ok(name.map(|name| HandedOver { name, reason }))
}

/// How the client's feedback reached the studio when the studio logged it for them and
/// recorded it (Plan 3B on-behalf): the channel key (`call`, `email`, ...) and the day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixRecorded {
    pub via: String,
    pub agreed_on: NaiveDate,
}

/// One row of the My work feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixRow {
    pub comment_id: CommentId,
    pub project_id: ProjectId,
    pub project_code: String,
    pub project_name: String,
    pub milestone_name: String,
    pub version_id: VersionId,
    pub item_id: VersionItemId,
    pub file_id: Uuid,
    pub number: Option<i32>,
    pub status: CommentStatus,
    /// What the comment says.
    pub body: String,
    /// The video frame, when the comment is on one.
    pub frame: Option<u64>,
    /// The comment is a 3D pin.
    pub is_pin: bool,
    /// The worker has made a snapshot of what was commented on (studio only).
    pub has_snapshot: bool,
    /// The day it is due (Plan 5 D17): the version's `feedback_due_on` when set, else the
    /// milestone's planned end.
    pub due: Option<NaiveDate>,
    /// The due day is a template's placeholder (the milestone's dates promise nothing).
    pub due_is_placeholder: bool,
    /// Set when the studio logged it for the client and recorded the round.
    pub recorded: Option<FixRecorded>,
    pub assigned_at: DateTime<Utc>,
    /// The portal gave it by itself, and the holder made the file it is on. False when a person
    /// gave or passed it, and when it came to the milestone's only artist.
    pub auto: bool,
    /// Passed on to the person by a colleague.
    pub handed_over: Option<HandedOver>,
    /// Marked done: made, waiting for the next version.
    pub done: bool,
    /// The client people who disagree with it (empty: nobody).
    pub disputed_by: Vec<String>,
    /// The draft (its number) that says it makes this fix, while nobody shared it.
    pub in_draft: Option<i32>,
    /// Who has that draft: the project's contact.
    pub draft_with: Option<String>,
}

/// The open, in-progress and reopened comments assigned to `user` on projects they can see,
/// oldest assignment first (Plan 5 My work). Always the caller's own: any other `user` gets
/// nothing, whatever the studio policy would let them read. A logged comment that is not
/// recorded yet (status `logged`) is never listed (Plan 4 D38).
pub async fn fixes_for(conn: &mut PgConnection, user: UserId) -> Result<Vec<FixRow>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "select c.id, c.project_id, p.name, m.name, c.version_id, c.version_item_id, c.file_id, \
         c.number, c.status, c.body, c.frame_index, c.anchor_kind = 'pin', \
         exists (select 1 from app.comment_snapshots cs where cs.comment_id = c.id), \
         coalesce(v.feedback_due_on, m.planned_end), \
         (v.feedback_due_on is null and m.dates_placeholder), \
         case when c.logged_by is not null then ob.via end, \
         case when c.logged_by is not null then ob.agreed_on end, \
         ca.assigned_at, p.code,          exists (select 1 from app.comment_done d where d.comment_id = c.id) as done,          app.disputed_by(c.id) as disputed_by,          (ca.auto and ca.assignee_id = (select f.uploaded_by from app.files f                                         where f.id = c.file_id)) as auto, \
         (select max(dv.number) from app.comment_addresses da \
         join app.versions dv on dv.id = da.version_id \
         where da.comment_id = c.id and dv.deleted_at is null \
         and dv.visibility <> 'shared' and dv.released_at is null) as in_draft, \
         (select k.display_name from app.project_contact(p.id) k limit 1) as draft_with,          {HANDED_OVER} \
         from app.comment_assignments ca \
         join app.comments c on c.id = ca.comment_id \
         join app.projects p on p.id = c.project_id \
         join app.milestones m on m.id = c.milestone_id \
         join app.versions v on v.id = c.version_id \
         left join app.rounds r on r.id = c.round_id \
         left join app.on_behalf_records ob on ob.id = r.on_behalf_id \
         where ca.assignee_id = $1 and $1 = app.current_user_id() \
         and c.deleted_at is null and c.status in ('open', 'in_progress', 'reopened') \
         and p.archived_at is null \
         order by ca.assigned_at, c.id",
    ))
    .bind(user.as_uuid())
    .fetch_all(conn)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for r in &rows {
        let status: String = r.try_get(8)?;
        let Some(status) = CommentStatus::parse(&status) else {
            continue;
        };
        let via: Option<String> = r.try_get(15)?;
        let agreed_on: Option<NaiveDate> = r.try_get(16)?;
        let frame: Option<i64> = r.try_get(10)?;
        out.push(FixRow {
            comment_id: CommentId(r.try_get(0)?),
            project_id: ProjectId(r.try_get(1)?),
            project_code: r.try_get(18)?,
            project_name: r.try_get(2)?,
            milestone_name: r.try_get(3)?,
            version_id: VersionId(r.try_get(4)?),
            item_id: VersionItemId(r.try_get(5)?),
            file_id: r.try_get(6)?,
            number: r.try_get(7)?,
            status,
            body: r.try_get(9)?,
            frame: frame.and_then(|f| u64::try_from(f).ok()),
            is_pin: r.try_get(11)?,
            has_snapshot: r.try_get(12)?,
            due: Some(r.try_get(13)?),
            due_is_placeholder: r.try_get(14)?,
            recorded: via
                .zip(agreed_on)
                .map(|(via, agreed_on)| FixRecorded { via, agreed_on }),
            assigned_at: r.try_get(17)?,
            auto: r.try_get("auto")?,
            handed_over: handed_over_from(r)?,
            done: r.try_get("done")?,
            disputed_by: r.try_get("disputed_by")?,
            in_draft: r.try_get("in_draft")?,
            draft_with: r.try_get("draft_with")?,
        });
    }
    Ok(out)
}
