//! "Addressed in" marks (Plan 4 Slice B; D15): while a version is still editable the studio
//! ticks, one comment per call, which earlier comments of the milestone it addresses. The ticks
//! freeze with the version's items (`domain::media::can_edit_items`: `version_frozen` once it
//! was ever shared) and are applied when it is shared ([`apply_on_share`]): those comments
//! become `addressed` with `addressed_in_version_id`. Until then the client sees nothing (the
//! client read policy shows marks of shared versions only). Studio context only.

use chrono::{DateTime, Utc};
use domain::ids::{CommentId, ProjectId, UserId, VersionId};
use domain::media::can_edit_items;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::record;
use crate::versions::{Outcome, audit_entry, facts, lock_media_project};

/// Check the version and the comment under the project lock: `NotFound` (either unseen, or
/// the version on another project), `project_archived` | `version_frozen`, `other_milestone`,
/// `comment_not_open` (a studio comment, a comment not open, in progress or reopened, or one
/// made on this or a later version).
async fn check(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    comment: CommentId,
    marking: bool,
) -> Result<Outcome<()>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let v: Option<(Uuid, i32)> = sqlx::query_as(
        "select milestone_id, number from app.versions where id = $1 and project_id = $2 \
         and deleted_at is null",
    )
    .bind(version.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((milestone, number)) = v else {
        return Ok(Outcome::NotFound);
    };
    let c: Option<(Uuid, String, String, i32)> = sqlx::query_as(
        "select c.milestone_id, c.side, c.status, v.number \
         from app.comments c join app.versions v on v.id = c.version_id \
         where c.id = $1 and c.project_id = $2",
    )
    .bind(comment.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((c_milestone, side, status, c_number)) = c else {
        return Ok(Outcome::NotFound);
    };
    let Some(f) = facts(conn, version).await? else {
        return Ok(Outcome::NotFound);
    };
    if let Err(code) = can_edit_items(&f) {
        return Ok(Outcome::Refused(code));
    }
    if !marking {
        return Ok(Outcome::Done(()));
    }
    if c_milestone != milestone {
        return Ok(Outcome::Refused("other_milestone"));
    }
    if side != "client"
        || !matches!(status.as_str(), "open" | "in_progress" | "reopened")
        || c_number >= number
    {
        return Ok(Outcome::Refused("comment_not_open"));
    }
    // C-4 (fix round A): the work of an extra round waits for the Lead's decision (D6).
    if crate::approval_requests::pending_for_comment(conn, comment).await? {
        return Ok(Outcome::Refused("extra_round_pending"));
    }
    Ok(Outcome::Done(()))
}

/// Tick "this version addresses that comment". Idempotent; audited
/// (`comment.addressed_marked`). The caller holds `version.upload` and `comment.resolve_any`,
/// or `comment.resolve_own` for a comment assigned to them ([`assignee_of`]).
pub async fn mark(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    comment: CommentId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    match check(conn, project, version, comment, true).await? {
        Outcome::Done(()) => {}
        other => return Ok(other),
    }
    let inserted = sqlx::query(
        "insert into app.comment_addresses (comment_id, version_id, studio_id, project_id, \
         marked_by, marked_at) \
         select $1, v.id, v.studio_id, v.project_id, $3, $4 from app.versions v where v.id = $2 \
         on conflict (comment_id, version_id) do nothing",
    )
    .bind(comment.as_uuid())
    .bind(version.as_uuid())
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if inserted == 1 {
        record(
            conn,
            audit_entry(
                by,
                "comment.addressed_marked",
                "comment",
                comment.as_uuid(),
                json!({
                    "project": project, "version": version,
                    "before": { "marked": false }, "after": { "marked": true },
                }),
                now,
            ),
        )
        .await?;
    }
    Ok(Outcome::Done(()))
}

/// Untick. Idempotent; audited (`comment.addressed_unmarked`) when a mark was removed.
pub async fn unmark(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    comment: CommentId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    match check(conn, project, version, comment, false).await? {
        Outcome::Done(()) => {}
        other => return Ok(other),
    }
    let removed =
        sqlx::query("delete from app.comment_addresses where comment_id = $1 and version_id = $2")
            .bind(comment.as_uuid())
            .bind(version.as_uuid())
            .execute(&mut *conn)
            .await?
            .rows_affected();
    if removed == 1 {
        record(
            conn,
            audit_entry(
                by,
                "comment.addressed_unmarked",
                "comment",
                comment.as_uuid(),
                json!({
                    "project": project, "version": version,
                    "before": { "marked": true }, "after": { "marked": false },
                }),
                now,
            ),
        )
        .await?;
    }
    Ok(Outcome::Done(()))
}

/// The comments a version addresses (ticked), as the caller can see them.
pub async fn of_version(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<Vec<CommentId>, sqlx::Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select comment_id from app.comment_addresses where version_id = $1 order by comment_id",
    )
    .bind(version.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(ids.into_iter().map(CommentId).collect())
}

/// A comment the picker may offer, with whether it is ticked for the version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: CommentId,
    pub number: Option<i32>,
    pub status: String,
    pub body: String,
    pub version_number: i32,
    pub slot_name: String,
    pub assignee: Option<UserId>,
    pub ticked: bool,
    /// Marked done by the studio, waiting for this version: the picker pre-ticks it.
    pub done: bool,
    /// Its extra round still waits for the studio: it cannot be ticked (C-4).
    pub waiting: bool,
}

/// The comments of the version's milestone that it may address (sent on an earlier version,
/// open, in progress or reopened), the caller's assignments first, then by number. Studio only.
pub async fn candidates(
    conn: &mut PgConnection,
    version: VersionId,
    me: UserId,
) -> Result<Vec<Candidate>, sqlx::Error> {
    type Raw = (
        Uuid,
        Option<i32>,
        String,
        String,
        i32,
        String,
        Option<Uuid>,
        bool,
        bool,
        bool,
    );
    let rows: Vec<Raw> = sqlx::query_as(
        "select c.id, c.number, c.status, c.body, cv.number, s.name, a.assignee_id, \
                exists (select 1 from app.comment_addresses x \
                        where x.comment_id = c.id and x.version_id = v.id), \
                exists (select 1 from app.comment_done d where d.comment_id = c.id), \
                exists (select 1 from app.approval_requests q \
                        where q.round_id = c.round_id and q.status = 'pending') \
         from app.versions v \
         join app.comments c on c.milestone_id = v.milestone_id \
         join app.versions cv on cv.id = c.version_id \
         join app.slots s on s.id = c.slot_id \
         left join app.comment_assignments a on a.comment_id = c.id \
         where v.id = $1 and c.side = 'client' and c.status in ('open', 'in_progress', 'reopened') \
           and cv.number < v.number \
         order by (a.assignee_id = $2) desc nulls last, c.number nulls last, c.id",
    )
    .bind(version.as_uuid())
    .bind(me.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                id,
                number,
                status,
                body,
                version_number,
                slot_name,
                assignee,
                ticked,
                done,
                waiting,
            )| Candidate {
                id: CommentId(id),
                number,
                status,
                body,
                version_number,
                slot_name,
                assignee: assignee.map(UserId),
                ticked,
                done,
                waiting,
            },
        )
        .collect())
}

/// The current assignee of a comment (D15: `comment.resolve_own` covers comments assigned to
/// the caller).
pub async fn assignee_of(
    conn: &mut PgConnection,
    comment: CommentId,
) -> Result<Option<UserId>, sqlx::Error> {
    let a: Option<Uuid> =
        sqlx::query_scalar("select assignee_id from app.comment_assignments where comment_id = $1")
            .bind(comment.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(a.map(UserId))
}

/// Apply the ticks of a version being shared (D15): the ticked comments still open, in
/// progress or reopened become `addressed` in this version, except those of an extra round
/// waiting for a Lead (C-4, fix round A: their work waits; a decline removes the tick).
/// Called by `versions::share` after the share write, under its locks. Answers how many
/// changed.
pub(crate) async fn apply_on_share(
    conn: &mut PgConnection,
    version: VersionId,
    now: DateTime<Utc>,
) -> Result<u32, sqlx::Error> {
    let n = sqlx::query(
        "update app.comments c set status = 'addressed', addressed_in_version_id = $1, \
                updated_at = $2 \
         from app.comment_addresses a \
         where a.version_id = $1 and a.comment_id = c.id and c.side = 'client' \
           and c.status in ('open', 'in_progress', 'reopened') \
           and not exists (select 1 from app.approval_requests q \
                           where q.round_id = c.round_id and q.status = 'pending')",
    )
    .bind(version.as_uuid())
    .bind(now)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(u32::try_from(n).unwrap_or(u32::MAX))
}
