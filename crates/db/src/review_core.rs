//! The few review helpers every Plan 4 slice needs (Foundation F4): the review facts of a
//! version, the facts of a commented file, the review write window, the approved (slot, file)
//! pairs of a milestone, its completeness, and the one writer of a review milestone's
//! automatic status (D18).
//!
//! Callers hold the project lock (`versions::lock_media_project`) first, as every review write
//! does (Concurrency rule 1); the milestone status is the last thing a transaction writes.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use domain::ids::{FileId, MilestoneId, RenditionId, SlotId, UserId, VersionId, VersionItemId};
use domain::media::{Fps, MediaKind};
use domain::planning::{MilestoneKind, WorkStatus};
use domain::review::{FileFacts, ReviewEvent, ReviewFacts, review_complete, review_status};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::record;
use crate::versions::audit_entry;

/// Run `f` while the transaction-local review window (`app.allow_review_write`, Concurrency
/// rule 7) is open, and put back whatever was set before (re-entrant, the shape of
/// `milestones::allowing_agreed_change`). Only the send, approve, verdict and hold-back paths
/// open it; the client policies that move comments out of the draft batch and insert rounds,
/// approvals, extra-round requests, automatic delay flags and review history need it.
// Slice B's send, approve, verdict and hold-back paths are its callers.
#[cfg_attr(not(feature = "testing"), allow(dead_code))]
pub(crate) async fn allowing_review_write<T>(
    conn: &mut PgConnection,
    f: impl AsyncFnOnce(&mut PgConnection) -> Result<T, sqlx::Error>,
) -> Result<T, sqlx::Error> {
    let before: String =
        sqlx::query_scalar("select coalesce(current_setting('app.allow_review_write', true), '')")
            .fetch_one(&mut *conn)
            .await?;
    sqlx::query("select set_config('app.allow_review_write', 'on', true)")
        .execute(&mut *conn)
        .await?;
    // On an error the caller rolls back (which ends the setting too): keep the original error.
    let value = f(&mut *conn).await?;
    sqlx::query("select set_config('app.allow_review_write', $1, true)")
        .bind(before)
        .execute(&mut *conn)
        .await?;
    Ok(value)
}

/// Let the rest of this transaction write to an archived project's rows: the database refuses
/// every request-path write there (migration 0037) except taking something back (withdrawing a
/// released final or a pending request), which stays possible. Transaction-local.
pub(crate) async fn allow_archived_writes(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("select set_config('app.archived_ok', 'on', true)")
        .execute(conn)
        .await?;
    Ok(())
}

/// Let the rest of this transaction end people's assignments on archived projects too (XSEC-1,
/// XSEC-2), because their access is being taken away: deleting a milestone assignment and
/// clearing a task's assignee, nothing else (migration 0037). Transaction-local.
pub(crate) async fn allow_access_removal(conn: &mut PgConnection) -> Result<(), sqlx::Error> {
    sqlx::query("select set_config('app.archived_ok', 'remove_access', true)")
        .execute(conn)
        .await?;
    Ok(())
}

/// Mark the rest of the transaction as the recorded client decision `record` (fix round A,
/// S-4), or clear it: `app.recorded_decision` (transaction-local) names an on-behalf record the
/// caller just inserted, which is what lets a studio context move addressed comments to verified
/// or reopened (`app.recording_decision` in the comment guard). Only the recorded flows set it.
pub(crate) async fn set_recording(
    conn: &mut PgConnection,
    record: Option<domain::ids::OnBehalfId>,
) -> Result<(), sqlx::Error> {
    sqlx::query("select set_config('app.recorded_decision', $1, true)")
        .bind(record.map(|r| r.as_uuid().to_string()).unwrap_or_default())
        .execute(conn)
        .await?;
    Ok(())
}

/// When a Lead reopened the milestone's review and it has not been approved again since (fix
/// round A, C-6): the reopen time while the review milestone is not Done after a reopen.
pub async fn reopened_since(
    conn: &mut PgConnection,
    milestone: MilestoneId,
) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    let at: Option<Option<DateTime<Utc>>> = sqlx::query_scalar(
        "select review_reopened_at from app.milestones \
         where id = $1 and kind = 'review' and status <> 'done'",
    )
    .bind(milestone.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(at.flatten())
}

/// The milestone's current review version: its latest shared review version (D10).
pub async fn current_review_version(
    conn: &mut PgConnection,
    milestone: MilestoneId,
) -> Result<Option<VersionId>, sqlx::Error> {
    let id: Option<Uuid> = sqlx::query_scalar(
        "select id from app.versions where milestone_id = $1 and kind = 'review' \
         and visibility = 'shared' and deleted_at is null \
         order by client_number desc limit 1",
    )
    .bind(milestone.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(id.map(VersionId))
}

/// The review facts of a version the caller can see (`None` otherwise). `is_current`: it is
/// its milestone's current review version; `complete`: the milestone's review is complete
/// ([`is_complete`]); `sends_on_version`: rounds sent or recorded on it; `extra_pending`: an
/// extra-round request of it waits for the studio.
pub async fn review_facts(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<Option<ReviewFacts>, sqlx::Error> {
    let row: Option<(Uuid, bool, bool)> = sqlx::query_as(
        "select v.milestone_id, v.kind = 'review' and v.visibility = 'shared', \
                p.archived_at is not null \
         from app.versions v join app.projects p on p.id = v.project_id \
         where v.id = $1 and v.deleted_at is null",
    )
    .bind(version.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((milestone, shared, archived)) = row else {
        return Ok(None);
    };
    let milestone = MilestoneId(milestone);
    let current = current_review_version(conn, milestone).await?;
    // After a reopen (C-6) the review is the client's again: only rounds since count.
    let reopened = reopened_since(conn, milestone).await?;
    let (sends, extra_pending): (i64, bool) = sqlx::query_as(
        "select (select count(*) from app.rounds where version_id = $1 \
                 and ($2::timestamptz is null or sent_at > $2)), \
                exists (select 1 from app.approval_requests q join app.rounds r on r.id = q.round_id \
                        where r.version_id = $1 and q.status = 'pending')",
    )
    .bind(version.as_uuid())
    .bind(reopened)
    .fetch_one(&mut *conn)
    .await?;
    Ok(Some(ReviewFacts {
        version_shared: shared,
        is_current: current == Some(version),
        complete: is_complete(conn, milestone).await?,
        sends_on_version: u32::try_from(sends).unwrap_or(u32::MAX),
        extra_pending,
        archived,
    }))
}

/// The commented file of an item the caller can see: its id, the item's slot and the facts
/// anchors are validated against (fps and frame count; the file's `glb_web` renditions,
/// current and superseded). `None` when the item is not visible.
pub async fn file_facts(
    conn: &mut PgConnection,
    item: VersionItemId,
) -> Result<Option<(FileId, SlotId, FileFacts)>, sqlx::Error> {
    type Raw = (Uuid, Uuid, String, Option<i64>, Option<i32>, Option<i32>);
    let row: Option<Raw> = sqlx::query_as(
        "select f.id, vi.slot_id, f.media_kind, f.frame_count, f.fps_num, f.fps_den \
         from app.version_items vi join app.files f on f.id = vi.file_id \
         where vi.id = $1",
    )
    .bind(item.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((file, slot, kind, frame_count, fps_num, fps_den)) = row else {
        return Ok(None);
    };
    let Some(kind) = MediaKind::parse(&kind) else {
        return Ok(None);
    };
    let fps = match (fps_num, fps_den) {
        (Some(n), Some(d)) => match (u32::try_from(n), u32::try_from(d)) {
            (Ok(n), Ok(d)) => Fps::new(n, d).ok(),
            _ => None,
        },
        _ => None,
    };
    let glb_web: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.renditions where file_id = $1 and kind = 'glb_web' order by created_at, id",
    )
    .bind(file)
    .fetch_all(&mut *conn)
    .await?;
    Ok(Some((
        FileId(file),
        SlotId(slot),
        FileFacts {
            kind,
            frame_count: frame_count.and_then(|n| u64::try_from(n).ok()),
            fps,
            glb_web: glb_web.into_iter().map(RenditionId).collect(),
        },
    )))
}

/// Every approved (slot, file) pair of a milestone, whichever version approved it (D17: a
/// carried-over file stays approved).
pub async fn approved_pairs(
    conn: &mut PgConnection,
    milestone: MilestoneId,
) -> Result<HashSet<(SlotId, FileId)>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid)> =
        sqlx::query_as("select slot_id, file_id from app.approvals where milestone_id = $1")
            .bind(milestone.as_uuid())
            .fetch_all(conn)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(s, f)| (SlotId(s), FileId(f)))
        .collect())
}

/// Whether the milestone's review is complete (approved): every item of its current review
/// version has an approved (slot, file) pair ([`all_items_approved`]) and it is not reopened
/// (fix round A, C-6: after Reopen review, until approved again, the client may comment, the
/// review does not read Approved and the release gate is closed).
pub async fn is_complete(
    conn: &mut PgConnection,
    milestone: MilestoneId,
) -> Result<bool, sqlx::Error> {
    Ok(all_items_approved(conn, milestone).await?
        && reopened_since(conn, milestone).await?.is_none())
}

/// Whether every item of the milestone's current review version has an approved (slot, file)
/// pair (`domain::review::review_complete`). No current version, or an empty one, is not.
/// What a send, an approval or a share checks before it completes the review.
pub async fn all_items_approved(
    conn: &mut PgConnection,
    milestone: MilestoneId,
) -> Result<bool, sqlx::Error> {
    let Some(current) = current_review_version(conn, milestone).await? else {
        return Ok(false);
    };
    let items: Vec<(Uuid, Uuid)> =
        sqlx::query_as("select slot_id, file_id from app.version_items where version_id = $1")
            .bind(current.as_uuid())
            .fetch_all(&mut *conn)
            .await?;
    let items: Vec<(SlotId, FileId)> = items
        .into_iter()
        .map(|(s, f)| (SlotId(s), FileId(f)))
        .collect();
    let approved = approved_pairs(conn, milestone).await?;
    Ok(review_complete(&items, &approved))
}

/// Move a review milestone's status for a review event (D18) and audit it with before/after
/// values (`milestone.status`, `data.by = "review"`). Returns the new status, or `None` when
/// nothing changed (another kind of milestone, or a status the event does not move).
///
/// The write goes through `app.write_review_status` (the only writer the database accepts for
/// a review milestone: a client's send or approval completes a review, and a client context
/// may not update milestones under row-level security; the function re-checks that `done`
/// means a complete review and that only the studio reopens). `completed_at` is set once.
pub async fn apply_review_status(
    conn: &mut PgConnection,
    milestone: MilestoneId,
    e: ReviewEvent,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Option<WorkStatus>, sqlx::Error> {
    let row: Option<(Uuid, String, String)> =
        sqlx::query_as("select project_id, kind, status from app.milestones where id = $1")
            .bind(milestone.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let Some((project, kind, status)) = row else {
        return Ok(None);
    };
    let (Some(kind), Some(current)) = (MilestoneKind::parse(&kind), WorkStatus::parse(&status))
    else {
        return Ok(None);
    };
    let Some(next) = review_status(kind, current, e) else {
        return Ok(None);
    };
    let changed: bool = sqlx::query_scalar("select app.write_review_status($1, $2, $3)")
        .bind(milestone.as_uuid())
        .bind(next.as_str())
        .bind(now)
        .fetch_one(&mut *conn)
        .await?;
    if !changed {
        return Ok(None);
    }
    let event = match e {
        ReviewEvent::Shared => "shared",
        ReviewEvent::Completed => "completed",
        ReviewEvent::Reopened => "reopened",
    };
    record(
        conn,
        audit_entry(
            by,
            "milestone.status",
            "milestone",
            milestone.as_uuid(),
            json!({
                "project": project,
                "by": "review",
                "event": event,
                "before": { "status": current.as_str() },
                "after": { "status": next.as_str() },
            }),
            now,
        ),
    )
    .await?;
    Ok(Some(next))
}

/// [`allowing_review_write`] for the db integration tests (cargo feature `testing`); request
/// code never opens the window outside the db paths that need it.
#[cfg(feature = "testing")]
pub async fn allowing_review_write_for_tests<T>(
    conn: &mut PgConnection,
    f: impl AsyncFnOnce(&mut PgConnection) -> Result<T, sqlx::Error>,
) -> Result<T, sqlx::Error> {
    allowing_review_write(conn, f).await
}
