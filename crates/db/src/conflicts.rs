//! Conflict flags (D25): two comments of one milestone flagged as conflicting, stored ordered.
//!
//! The side comes from the caller: client flags involve client comments (drafts included) and
//! travel with the send; studio flags are studio-only. Row-level security decides who reads
//! which flag (a client flag reaches the studio once both comments are sent). Client flags are
//! not audited before the send (the audit log is studio-readable); studio flags are audited
//! when written. Every write takes the project lock first.

use chrono::{DateTime, Utc};
use domain::ids::{CommentId, ConflictFlagId, MilestoneId, ProjectId, UserId};
use domain::review::{CommentSide, conflict_pair};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::record;
use crate::versions::{Outcome, audit_entry, lock_media_project};

/// The most characters of a flag's note.
pub const MAX_FLAG_NOTE_CHARS: usize = 300;

/// An active flag as the caller may read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictRow {
    pub id: ConflictFlagId,
    pub milestone_id: MilestoneId,
    pub comment_a: CommentId,
    pub comment_b: CommentId,
    pub side: CommentSide,
    pub note: Option<String>,
    pub flagged_by: UserId,
    pub created_at: DateTime<Utc>,
}

/// The note: trimmed, at most 300 characters, no control characters except newline; empty is
/// none.
fn clean_note(raw: Option<&str>) -> Result<Option<String>, &'static str> {
    let Some(raw) = raw else {
        return Ok(None);
    };
    let text = domain::text::normalise_newlines(raw);
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if !text.chars().all(domain::text::multiline_char_ok) {
        return Err("bad_characters");
    }
    if text.chars().count() > MAX_FLAG_NOTE_CHARS {
        return Err("note_too_long");
    }
    Ok(Some(text.to_string()))
}

fn audit_side(side: CommentSide) -> bool {
    side == CommentSide::Studio
}

/// Flag `a` and `b` as conflicting: both visible comments of the same milestone
/// (`not_same_review`), different (`same_comment`), still open to change (`comment_closed`),
/// not flagged already (`already_flagged`). A client flag needs two client comments.
#[allow(clippy::too_many_arguments)]
pub async fn flag(
    conn: &mut PgConnection,
    project: ProjectId,
    a: CommentId,
    b: CommentId,
    side: CommentSide,
    by: UserId,
    note: Option<&str>,
    now: DateTime<Utc>,
) -> Result<Outcome<ConflictFlagId>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let (a, b) = match conflict_pair(a, b) {
        Ok(pair) => pair,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let rows: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "select id, milestone_id, side, status from app.comments \
         where id = any($1) and project_id = $2 and deleted_at is null",
    )
    .bind([a.as_uuid(), b.as_uuid()])
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    if rows.len() != 2 {
        return Ok(Outcome::NotFound);
    }
    if side == CommentSide::Client && rows.iter().any(|r| r.2 != "client") {
        return Ok(Outcome::NotFound);
    }
    if rows[0].1 != rows[1].1 {
        return Ok(Outcome::Refused("not_same_review"));
    }
    if rows
        .iter()
        .any(|r| matches!(r.3.as_str(), "verified" | "not_changing" | "resolved"))
    {
        return Ok(Outcome::Refused("comment_closed"));
    }
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    let note = match clean_note(note) {
        Ok(n) => n,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let id = ConflictFlagId::new();
    // The active pair is unique per side (migration 0023: a studio flag of the same pair never
    // blocks or reveals itself to a client): `do nothing` keeps the transaction usable.
    let res = sqlx::query(
        "insert into app.conflict_flags (id, studio_id, project_id, milestone_id, comment_a, \
         comment_b, side, note, flagged_by, created_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) \
         on conflict (comment_a, comment_b, side) where cleared_at is null do nothing",
    )
    .bind(id.as_uuid())
    .bind(locked.studio.as_uuid())
    .bind(project.as_uuid())
    .bind(rows[0].1)
    .bind(a.as_uuid())
    .bind(b.as_uuid())
    .bind(side.as_str())
    .bind(&note)
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    if res.rows_affected() == 0 {
        return Ok(Outcome::Refused("already_flagged"));
    }
    if audit_side(side) {
        record(
            conn,
            audit_entry(
                by,
                "conflict.flagged",
                "conflict_flag",
                id.as_uuid(),
                json!({ "project": project, "after": { "a": a, "b": b, "note": note } }),
                now,
            ),
        )
        .await?;
    }
    Ok(Outcome::Done(id))
}

/// Clear an active flag. `may_clear_any`: the caller is a client sender (client flags) or holds
/// `comment.resolve_any`; otherwise only the flagger clears it (`NotFound` for anyone else).
/// Clearing a cleared flag changes nothing.
pub async fn clear(
    conn: &mut PgConnection,
    project: ProjectId,
    id: ConflictFlagId,
    by: UserId,
    may_clear_any: bool,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    let row: Option<(Uuid, String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "select flagged_by, side, cleared_at from app.conflict_flags \
         where id = $1 and project_id = $2",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((flagger, side, cleared)) = row else {
        return Ok(Outcome::NotFound);
    };
    if flagger != by.as_uuid() && !may_clear_any {
        return Ok(Outcome::NotFound);
    }
    if cleared.is_some() {
        return Ok(Outcome::Done(()));
    }
    let n = sqlx::query(
        "update app.conflict_flags set cleared_by = $2, cleared_at = $3 \
         where id = $1 and cleared_at is null",
    )
    .bind(id.as_uuid())
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if n != 1 {
        return Ok(Outcome::NotFound);
    }
    // A client flag cleared by a client is draft-side; anything the studio does is audited.
    let studio_flag = side == "studio";
    let by_studio: bool = sqlx::query_scalar("select app.current_side() = 'studio'")
        .fetch_one(&mut *conn)
        .await?;
    if studio_flag || by_studio {
        record(
            conn,
            audit_entry(
                by,
                "conflict.cleared",
                "conflict_flag",
                id.as_uuid(),
                json!({ "project": project, "side": side }),
                now,
            ),
        )
        .await?;
    }
    Ok(Outcome::Done(()))
}

/// "Disagree" with a colleague's comment, or take it back (critique M3). It stays through the send.
/// The caller is a client with `comment.create`. Refusals: `own_comment`, `comment_closed`
/// (checked, not changing), `project_archived`. Idempotent. Audited only on a sent comment (the
/// audit log is the studio's).
pub async fn set_disagree(
    conn: &mut PgConnection,
    project: ProjectId,
    comment: CommentId,
    by: UserId,
    disagree: bool,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let row: Option<(Uuid, Uuid, String)> = sqlx::query_as(
        "select author_id, version_id, status from app.comments \
         where id = $1 and project_id = $2 and side = 'client' and deleted_at is null",
    )
    .bind(comment.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((author, version, status)) = row else {
        return Ok(Outcome::NotFound);
    };
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if author == by.as_uuid() {
        return Ok(Outcome::Refused("own_comment"));
    }
    let closed = matches!(status.as_str(), "verified" | "not_changing");
    if closed || (status == "pending" && !drafts_open(conn, version).await?) {
        return Ok(Outcome::Refused("comment_closed"));
    }
    let changed = if disagree {
        sqlx::query(
            "insert into app.comment_disputes (comment_id, user_id, studio_id, project_id, created_at) \
             values ($1, $2, $3, $4, $5) on conflict do nothing",
        )
        .bind(comment.as_uuid())
        .bind(by.as_uuid())
        .bind(locked.studio.as_uuid())
        .bind(project.as_uuid())
        .bind(now)
        .execute(&mut *conn)
        .await?
    } else {
        sqlx::query("delete from app.comment_disputes where comment_id = $1 and user_id = $2")
            .bind(comment.as_uuid())
            .bind(by.as_uuid())
            .execute(&mut *conn)
            .await?
    };
    if changed.rows_affected() == 1 && status != "pending" {
        record(
            conn,
            audit_entry(
                by,
                "comment.disagreed",
                "comment",
                comment.as_uuid(),
                json!({
                    "project": project,
                    "before": { "disagrees": !disagree }, "after": { "disagrees": disagree },
                }),
                now,
            ),
        )
        .await?;
    }
    Ok(Outcome::Done(()))
}

/// Whether unsent comments of `version` can still be sent (else they are "not sent", read-only).
pub(crate) async fn drafts_open(
    conn: &mut PgConnection,
    version: Uuid,
) -> Result<bool, sqlx::Error> {
    let facts = crate::review_core::review_facts(conn, domain::ids::VersionId(version)).await?;
    Ok(facts.is_some_and(|f| domain::review::client_may_comment(&f).is_ok()))
}

/// The client people disagreeing with each comment of a version the caller can read, whole on
/// every read (a poll since a cursor carries changed comments only): `(comment, names, mine)`.
pub async fn disputes_of_version(
    conn: &mut PgConnection,
    version: domain::ids::VersionId,
    me: UserId,
) -> Result<Vec<(CommentId, Vec<String>, bool)>, sqlx::Error> {
    let rows: Vec<(Uuid, Vec<String>, bool)> = sqlx::query_as(
        "select * from (select c.id, app.disputed_by(c.id) as names, \
                exists (select 1 from app.comment_disputes d \
                        where d.comment_id = c.id and d.user_id = $2) as mine \
         from app.comments c where (c.version_id = $1 or c.addressed_in_version_id = $1) \
           and c.side = 'client' and c.deleted_at is null) x \
         where cardinality(names) > 0 order by id",
    )
    .bind(version.as_uuid())
    .bind(me.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(c, names, mine)| (CommentId(c), names, mine))
        .collect())
}

/// The active flags of a milestone the caller may read (row-level security decides the
/// audience).
pub async fn list_for_milestone(
    conn: &mut PgConnection,
    project: ProjectId,
    milestone: MilestoneId,
) -> Result<Vec<ConflictRow>, sqlx::Error> {
    type Raw = (
        Uuid,
        Uuid,
        Uuid,
        Uuid,
        String,
        Option<String>,
        Uuid,
        DateTime<Utc>,
    );
    let rows: Vec<Raw> = sqlx::query_as(
        "select id, milestone_id, comment_a, comment_b, side, note, flagged_by, created_at \
         from app.conflict_flags \
         where project_id = $1 and milestone_id = $2 and cleared_at is null \
         order by created_at, id",
    )
    .bind(project.as_uuid())
    .bind(milestone.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, m, a, b, side, note, by, at)| {
            Some(ConflictRow {
                id: ConflictFlagId(id),
                milestone_id: MilestoneId(m),
                comment_a: CommentId(a),
                comment_b: CommentId(b),
                side: CommentSide::parse(&side)?,
                note,
                flagged_by: UserId(by),
                created_at: at,
            })
        })
        .collect())
}
