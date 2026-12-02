//! Studio status actions on comments (Plan 4 Slice E; D14, D6: extra rounds hold the work).
//!
//! Start, Not changing (with a reason the client reads), Reopen and, for the studio's own
//! comments, Resolve. The move itself is `domain::review::studio_transition`; this adds the
//! project lock, the archive and extra-round refusals, the assignee check for
//! `comment.resolve_own`, and an audit entry with before and after.

use chrono::{DateTime, Utc};
use domain::ids::{CommentId, ProjectId, UserId};
use domain::review::{CommentSide, CommentStatus, StudioAction, studio_transition};
use serde_json::json;
use sqlx::PgConnection;

use crate::addresses::assignee_of;
use crate::approval_requests::pending_for_comment;
use crate::audit::record;
use crate::versions::{Outcome, audit_entry, lock_media_project};

/// The most characters of a "not changing" reason (the column's own check).
pub const MAX_REASON_CHARS: usize = 600;

/// Apply `a` to a comment. `may_any` is `comment.resolve_any`; without it the caller must be
/// the comment's assignee (`comment.resolve_own`), else `NotFound`. Refusals:
/// `project_archived`, `extra_round_pending` (D6), `bad_transition`, `reason_required` and
/// `reason_too_long` (Not changing). Answers the new status.
#[allow(clippy::too_many_arguments)]
pub async fn studio_action(
    conn: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
    by: UserId,
    a: StudioAction,
    reason: Option<&str>,
    may_any: bool,
    now: DateTime<Utc>,
) -> Result<Outcome<CommentStatus>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let row: Option<(String, String)> = sqlx::query_as(
        "select side, status from app.comments \
         where id = $1 and project_id = $2 and deleted_at is null",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((side, status)) = row else {
        return Ok(Outcome::NotFound);
    };
    let (Some(side), Some(from)) = (CommentSide::parse(&side), CommentStatus::parse(&status))
    else {
        return Ok(Outcome::NotFound);
    };
    if from == CommentStatus::Pending {
        return Ok(Outcome::NotFound);
    }
    if !may_any && assignee_of(conn, id).await? != Some(by) {
        return Ok(Outcome::NotFound);
    }
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if pending_for_comment(conn, id).await? {
        return Ok(Outcome::Refused("extra_round_pending"));
    }
    let to = match studio_transition(side, from, a) {
        Ok(to) => to,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let reason = match a {
        StudioAction::NotChanging => {
            let r = reason.map(str::trim).unwrap_or_default();
            if r.is_empty() {
                return Ok(Outcome::Refused("reason_required"));
            }
            if r.chars().count() > MAX_REASON_CHARS {
                return Ok(Outcome::Refused("reason_too_long"));
            }
            Some(r.to_string())
        }
        _ => None,
    };
    sqlx::query(
        "update app.comments set status = $2, not_changing_reason = $3, \
                updated_at = greatest(updated_at, $4) \
         where id = $1",
    )
    .bind(id.as_uuid())
    .bind(to.as_str())
    .bind(reason.as_deref())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    record(
        conn,
        audit_entry(
            by,
            "comment.status_changed",
            "comment",
            id.as_uuid(),
            json!({
                "project": project,
                "action": a.as_str(),
                "before": { "status": from.as_str() },
                "after": { "status": to.as_str(), "reason": reason },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(to))
}
