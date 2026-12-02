//! The client's checks of addressed comments (Plan 4 Slice B; D16): "Looks good" is a draft
//! verdict (`pending_verdict = 'verified'`) applied at the next send or approval; "Still needs
//! work" is a new draft on the same slot of the current version that reopens the original when
//! sent. Both are draft-side: invisible to the studio and never audited before the send (D33).
//! Client context only; the verdict mark moves inside the review window.

use chrono::{DateTime, Utc};
use domain::ids::{CommentId, ProjectId, UserId, VersionId, VersionItemId};
use domain::review::{
    AnchorInput, MAX_DRAFTS_PER_VERSION, Mark, client_may_comment, validate_anchor, validate_body,
};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::review_core::{allowing_review_write, file_facts, review_facts};
use crate::versions::{Outcome, lock_media_project};

/// The addressed comment a check is about: `(version it was addressed in, slot)`, or a refusal.
async fn addressed(
    conn: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
) -> Result<Outcome<(VersionId, Uuid)>, sqlx::Error> {
    let row: Option<(String, Option<Uuid>, Uuid)> = sqlx::query_as(
        "select status, addressed_in_version_id, slot_id from app.comments \
         where id = $1 and project_id = $2 and side = 'client' and deleted_at is null",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((status, addressed_in, slot)) = row else {
        return Ok(Outcome::NotFound);
    };
    let (true, Some(version)) = (status == "addressed", addressed_in) else {
        return Ok(Outcome::Refused("not_addressed"));
    };
    let version = VersionId(version);
    let Some(facts) = review_facts(conn, version).await? else {
        return Ok(Outcome::NotFound);
    };
    if let Err(code) = client_may_comment(&facts) {
        return Ok(Outcome::Refused(code));
    }
    Ok(Outcome::Done((version, slot)))
}

/// Set or clear "Looks good" on an addressed comment of the current review (D16). Refusals:
/// `not_addressed`, `not_current_review`, `review_approved`, `project_archived`. The row's
/// `updated_at` is left alone, so a check never surfaces in anyone's poll of sent comments
/// (the client reads its marks through `app.client_draft_marks`).
pub async fn set_verdict(
    conn: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
    by: UserId,
    verified: bool,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let _ = (by, now);
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    match addressed(conn, project, id).await? {
        Outcome::Done(_) => {}
        Outcome::Refused(c) => return Ok(Outcome::Refused(c)),
        Outcome::NotFound => return Ok(Outcome::NotFound),
    }
    allowing_review_write(conn, async |c| {
        sqlx::query(
            "update app.comments set pending_verdict = case when $2 then 'verified' end \
             where id = $1 and side = 'client' and status = 'addressed'",
        )
        .bind(id.as_uuid())
        .bind(verified)
        .execute(c)
        .await
    })
    .await?;
    Ok(Outcome::Done(()))
}

/// The new draft of "Still needs work".
#[derive(Debug, Clone)]
pub struct ReopenInput {
    /// The item of the current version (the same slot as the original).
    pub item: VersionItemId,
    pub body: String,
    pub anchor: AnchorInput,
}

/// "Still needs work" (D16): a draft on the same slot of the version the original was
/// addressed in, reopening it at send; the original's "Looks good" mark is cleared. Refusals:
/// `not_addressed`, `item_not_in_version` (another version or slot), `too_many_comments`, the
/// body and anchor codes, and the review codes of [`set_verdict`].
pub async fn reopen(
    conn: &mut PgConnection,
    project: ProjectId,
    original: CommentId,
    by: UserId,
    input: &ReopenInput,
    now: DateTime<Utc>,
) -> Result<Outcome<CommentId>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let (version, slot) = match addressed(conn, project, original).await? {
        Outcome::Done(v) => v,
        Outcome::Refused(c) => return Ok(Outcome::Refused(c)),
        Outcome::NotFound => return Ok(Outcome::NotFound),
    };
    let item: Option<(Uuid, Uuid)> = sqlx::query_as(
        "select vi.slot_id, v.milestone_id from app.version_items vi \
         join app.versions v on v.id = vi.version_id where vi.id = $1 and vi.version_id = $2",
    )
    .bind(input.item.as_uuid())
    .bind(version.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((item_slot, milestone)) = item else {
        return Ok(Outcome::Refused("item_not_in_version"));
    };
    if item_slot != slot {
        return Ok(Outcome::Refused("item_not_in_version"));
    }
    // M10: "Not yet" may come without words; the studio reads "no text".
    let body = match validate_body(&input.body) {
        Ok(b) => b,
        Err("empty_comment") => String::new(),
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let Some((file, _, facts)) = file_facts(conn, input.item).await? else {
        return Ok(Outcome::NotFound);
    };
    let anchor = match validate_anchor(&facts, &input.anchor) {
        Ok(a) => a,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let drafts: i64 = sqlx::query_scalar(
        "select count(*) from app.comments where version_id = $1 and status = 'pending' \
         and deleted_at is null",
    )
    .bind(version.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if drafts >= MAX_DRAFTS_PER_VERSION {
        return Ok(Outcome::Refused("too_many_comments"));
    }
    let (x, y, w, h) = match &anchor.mark {
        Mark::Point(n) => (Some(n.x), Some(n.y), None, None),
        Mark::Rect(r) => (Some(r.x), Some(r.y), Some(r.w), Some(r.h)),
        Mark::Whole | Mark::Pin(_) => (None, None, None, None),
    };
    let pin = match &anchor.mark {
        Mark::Pin(p) => Some(serde_json::to_value(p).map_err(|e| sqlx::Error::Encode(e.into()))?),
        _ => None,
    };
    let to_i64 = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
    let to_i32 = |v: u32| i32::try_from(v).unwrap_or(i32::MAX);
    let id = CommentId::new();
    sqlx::query(
        "insert into app.comments (id, studio_id, project_id, milestone_id, version_id, \
         version_item_id, slot_id, file_id, side, author_id, body, anchor_kind, x, y, w, h, \
         frame_index, fps_num, fps_den, range_start, range_end, pin, status, reopens_comment_id, \
         created_at, updated_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, 'client', $9, $10, $11, $12, $13, $14, $15, \
                 $16, $17, $18, $19, $20, $21, 'pending', $22, $23, $23)",
    )
    .bind(id.as_uuid())
    .bind(locked.studio.as_uuid())
    .bind(project.as_uuid())
    .bind(milestone)
    .bind(version.as_uuid())
    .bind(input.item.as_uuid())
    .bind(slot)
    .bind(file.as_uuid())
    .bind(by.as_uuid())
    .bind(&body)
    .bind(anchor.mark.kind().as_str())
    .bind(x)
    .bind(y)
    .bind(w)
    .bind(h)
    .bind(anchor.frame.map(to_i64))
    .bind(anchor.fps.map(|f| to_i32(f.num())))
    .bind(anchor.fps.map(|f| to_i32(f.den())))
    .bind(anchor.range.map(|(s, _)| to_i64(s)))
    .bind(anchor.range.map(|(_, e)| to_i64(e)))
    .bind(pin)
    .bind(original.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    allowing_review_write(conn, async |c| {
        sqlx::query(
            "update app.comments set pending_verdict = null \
             where id = $1 and side = 'client' and status = 'addressed'",
        )
        .bind(original.as_uuid())
        .execute(c)
        .await
    })
    .await?;
    Ok(Outcome::Done(id))
}
