//! Client drafts, studio comments, logged client feedback (D38) and the polling reads (Plan 4
//! Slice A).
//!
//! Every write takes the project lock first (`versions::lock_media_project`, Concurrency rules 1
//! and 2), then checks the review rules (`domain::review`), then writes. Capabilities are the
//! caller's (`domain::can`, `review::client_powers`); row-level security decides what the
//! caller can see, so a row the caller cannot read is [`Outcome::NotFound`].
//!
//! Audience rules:
//! - drafts, verdicts and hold-backs are never audited (the audit log is studio-readable,
//!   D33); studio comments are audited as `comment.created`, logged client feedback as
//!   `comment.logged`;
//! - the verdict and hold-back columns are not readable by `xp_app`: clients read them through
//!   `app.client_draft_marks` (ruling F3), the studio never does;
//! - a soft delete goes through `app.soft_delete_comment` (an update that hides the row from
//!   its own reader needs the owner's rights);
//! - client reads ([`list_client`], [`get_client`]) select no assignee, no studio author, no
//!   `logged_by` and no snapshot.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{
    CommentId, FileId, MilestoneId, ProjectId, RoundId, SlotId, UserId, VersionId, VersionItemId,
};
use domain::media::Fps;
use domain::on_behalf::Channel;
use domain::principal::Side;
use domain::review::{
    Anchor, AnchorInput, AnchorKind, ClientStatus, CommentSide, CommentStatus,
    MAX_DRAFTS_PER_VERSION, Mark, Norm, NormRect, Pin, client_may_comment, client_status,
    studio_may_log, validate_anchor, validate_body,
};
use serde_json::{Value, json};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::assignments::HANDED_OVER;
use crate::audit::record;
use crate::review_core::{allowing_review_write, file_facts, review_facts};
use crate::versions::{Outcome, audit_entry, lock_media_project};

// ---------------------------------------------------------------------------------------------
// Inputs
// ---------------------------------------------------------------------------------------------

/// A new comment: a client draft, a studio comment or logged client feedback.
#[derive(Debug, Clone)]
pub struct NewComment<'a> {
    pub version: VersionId,
    pub item: VersionItemId,
    pub body: &'a str,
    pub anchor: AnchorInput,
    /// Logged comments only: the addressed comment the client said still needs work (D16,
    /// D38). Drafts that reopen are Slice B's `verdicts::reopen`.
    pub reopens: Option<CommentId>,
    /// Logged comments only: about the whole version. `item` is then the version's first item and
    /// the anchor `whole` (see migration 0043).
    pub whole_version: bool,
}

// ---------------------------------------------------------------------------------------------
// Anchors as columns
// ---------------------------------------------------------------------------------------------

struct AnchorCols {
    kind: &'static str,
    x: Option<f64>,
    y: Option<f64>,
    w: Option<f64>,
    h: Option<f64>,
    frame: Option<i64>,
    fps_num: Option<i32>,
    fps_den: Option<i32>,
    range_start: Option<i64>,
    range_end: Option<i64>,
    pin: Option<Value>,
}

fn to_i64(v: u64) -> Result<i64, &'static str> {
    i64::try_from(v).map_err(|_| "bad_anchor")
}

fn anchor_cols(a: &Anchor) -> Result<AnchorCols, &'static str> {
    let (x, y, w, h) = match &a.mark {
        Mark::Whole | Mark::Pin(_) => (None, None, None, None),
        Mark::Point(n) => (Some(n.x), Some(n.y), None, None),
        Mark::Rect(r) => (Some(r.x), Some(r.y), Some(r.w), Some(r.h)),
    };
    let pin = match &a.mark {
        Mark::Pin(p) => Some(serde_json::to_value(p).map_err(|_| "bad_pin")?),
        _ => None,
    };
    let fps = a.fps.map(|f| {
        (
            i32::try_from(f.num()).unwrap_or(i32::MAX),
            i32::try_from(f.den()).unwrap_or(i32::MAX),
        )
    });
    Ok(AnchorCols {
        kind: a.mark.kind().as_str(),
        x,
        y,
        w,
        h,
        frame: a.frame.map(to_i64).transpose()?,
        fps_num: fps.map(|f| f.0),
        fps_den: fps.map(|f| f.1),
        range_start: a.range.map(|r| to_i64(r.0)).transpose()?,
        range_end: a.range.map(|r| to_i64(r.1)).transpose()?,
        pin,
    })
}

const ANCHOR_SELECT: &str = "c.anchor_kind, c.x, c.y, c.w, c.h, c.frame_index, c.fps_num, \
     c.fps_den, c.range_start, c.range_end, c.pin";

fn decode_err(what: &str) -> sqlx::Error {
    sqlx::Error::Decode(format!("bad stored {what}").into())
}

fn anchor_from(row: &PgRow) -> Result<Anchor, sqlx::Error> {
    let kind: String = row.try_get("anchor_kind")?;
    let kind = AnchorKind::parse(&kind).ok_or_else(|| decode_err("anchor kind"))?;
    let get = |c: &str| row.try_get::<Option<f64>, _>(c);
    let mark = match kind {
        AnchorKind::Whole => Mark::Whole,
        AnchorKind::Point => Mark::Point(Norm {
            x: get("x")?.ok_or_else(|| decode_err("x"))?,
            y: get("y")?.ok_or_else(|| decode_err("y"))?,
        }),
        AnchorKind::Rect => Mark::Rect(NormRect {
            x: get("x")?.ok_or_else(|| decode_err("x"))?,
            y: get("y")?.ok_or_else(|| decode_err("y"))?,
            w: get("w")?.ok_or_else(|| decode_err("w"))?,
            h: get("h")?.ok_or_else(|| decode_err("h"))?,
        }),
        AnchorKind::Pin => {
            let raw: Option<Value> = row.try_get("pin")?;
            let pin: Pin = serde_json::from_value(raw.ok_or_else(|| decode_err("pin"))?)
                .map_err(|_| decode_err("pin"))?;
            Mark::Pin(pin)
        }
    };
    let u = |v: Option<i64>| v.and_then(|n| u64::try_from(n).ok());
    let frame = u(row.try_get("frame_index")?);
    let fps = match (
        row.try_get::<Option<i32>, _>("fps_num")?,
        row.try_get::<Option<i32>, _>("fps_den")?,
    ) {
        (Some(n), Some(d)) => match (u32::try_from(n), u32::try_from(d)) {
            (Ok(n), Ok(d)) => Fps::new(n, d).ok(),
            _ => None,
        },
        _ => None,
    };
    let range = match (u(row.try_get("range_start")?), u(row.try_get("range_end")?)) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => None,
    };
    Ok(Anchor {
        mark,
        frame,
        fps,
        range,
    })
}

// ---------------------------------------------------------------------------------------------
// Writes
// ---------------------------------------------------------------------------------------------

/// The version a comment goes on, as the caller sees it.
struct VersionAt {
    milestone: MilestoneId,
}

async fn version_in_project(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
) -> Result<Option<VersionAt>, sqlx::Error> {
    let row: Option<Uuid> = sqlx::query_scalar(
        "select milestone_id from app.versions \
         where id = $1 and project_id = $2 and deleted_at is null",
    )
    .bind(version.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|m| VersionAt {
        milestone: MilestoneId(m),
    }))
}

/// The item's file, slot and validated anchor; `Refused` when the item is not on the version or
/// a rule fails.
async fn checked_anchor(
    conn: &mut PgConnection,
    version: VersionId,
    item: VersionItemId,
    anchor: &AnchorInput,
) -> Result<Result<(FileId, SlotId, Anchor), &'static str>, sqlx::Error> {
    let on: Option<Uuid> =
        sqlx::query_scalar("select version_id from app.version_items where id = $1")
            .bind(item.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    if on != Some(version.as_uuid()) {
        return Ok(Err("item_not_in_version"));
    }
    let Some((file, slot, facts)) = file_facts(conn, item).await? else {
        return Ok(Err("item_not_in_version"));
    };
    Ok(validate_anchor(&facts, anchor).map(|a| (file, slot, a)))
}

/// What kind of row an insert writes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Draft,
    Studio,
    Logged,
}

async fn insert(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    c: &NewComment<'_>,
    kind: Kind,
    now: DateTime<Utc>,
) -> Result<Outcome<CommentId>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(v) = version_in_project(conn, project, c.version).await? else {
        return Ok(Outcome::NotFound);
    };
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if kind != Kind::Studio {
        let Some(facts) = review_facts(conn, c.version).await? else {
            return Ok(Outcome::NotFound);
        };
        let rule = if kind == Kind::Draft {
            client_may_comment(&facts)
        } else {
            studio_may_log(&facts)
        };
        if let Err(code) = rule {
            return Ok(Outcome::Refused(code));
        }
    }
    let body = match validate_body(c.body) {
        Ok(b) => b,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let (file, slot, anchor) = match checked_anchor(conn, c.version, c.item, &c.anchor).await? {
        Ok(v) => v,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let cols = match anchor_cols(&anchor) {
        Ok(cols) => cols,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    if kind != Kind::Studio {
        let status = if kind == Kind::Draft {
            "pending"
        } else {
            "logged"
        };
        let n: i64 = sqlx::query_scalar(
            "select count(*) from app.comments \
             where version_id = $1 and status = $2 and deleted_at is null",
        )
        .bind(c.version.as_uuid())
        .bind(status)
        .fetch_one(&mut *conn)
        .await?;
        if n >= MAX_DRAFTS_PER_VERSION {
            return Ok(Outcome::Refused("too_many_comments"));
        }
    }
    let reopens = match (kind, c.reopens) {
        (Kind::Logged, Some(original)) => {
            // C-11 (fix round A): like the client's "Still needs work", only a change this
            // version addressed (not one an earlier version addressed).
            let row: Option<(String, Uuid, String, Option<Uuid>)> = sqlx::query_as(
                "select status, milestone_id, side, addressed_in_version_id from app.comments \
                 where id = $1 and project_id = $2",
            )
            .bind(original.as_uuid())
            .bind(project.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
            match row {
                Some((status, m, side, addressed_in))
                    if status == "addressed"
                        && m == v.milestone.as_uuid()
                        && side == "client"
                        && addressed_in == Some(c.version.as_uuid()) =>
                {
                    Some(original)
                }
                _ => return Ok(Outcome::Refused("not_addressed")),
            }
        }
        (_, Some(_)) => return Ok(Outcome::Refused("not_addressed")),
        (_, None) => None,
    };
    let (side, status, logged_by) = match kind {
        Kind::Draft => ("client", "pending", None),
        Kind::Studio => ("studio", "open", None),
        Kind::Logged => ("client", "logged", Some(by.as_uuid())),
    };
    let id = CommentId::new();
    sqlx::query(
        "insert into app.comments (id, studio_id, project_id, milestone_id, version_id, \
         version_item_id, slot_id, file_id, side, author_id, logged_by, body, anchor_kind, x, y, \
         w, h, frame_index, fps_num, fps_den, range_start, range_end, pin, status, \
         reopens_comment_id, created_at, updated_at, whole_version) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, \
         $19, $20, $21, $22, $23, $24, $25, $26, $26, $27)",
    )
    .bind(id.as_uuid())
    .bind(locked.studio.as_uuid())
    .bind(project.as_uuid())
    .bind(v.milestone.as_uuid())
    .bind(c.version.as_uuid())
    .bind(c.item.as_uuid())
    .bind(slot.as_uuid())
    .bind(file.as_uuid())
    .bind(side)
    .bind(by.as_uuid())
    .bind(logged_by)
    .bind(&body)
    .bind(cols.kind)
    .bind(cols.x)
    .bind(cols.y)
    .bind(cols.w)
    .bind(cols.h)
    .bind(cols.frame)
    .bind(cols.fps_num)
    .bind(cols.fps_den)
    .bind(cols.range_start)
    .bind(cols.range_end)
    .bind(&cols.pin)
    .bind(status)
    .bind(reopens.map(|r| r.as_uuid()))
    .bind(now)
    .bind(kind == Kind::Logged && c.whole_version)
    .execute(&mut *conn)
    .await?;
    // Drafts are never audited (D33): the audit log is studio-readable.
    let action = match kind {
        Kind::Draft => None,
        Kind::Studio => Some("comment.created"),
        Kind::Logged => Some("comment.logged"),
    };
    if let Some(action) = action {
        record(
            conn,
            audit_entry(
                by,
                action,
                "comment",
                id.as_uuid(),
                json!({
                    "project": project,
                    "version": c.version,
                    "item": c.item,
                    "after": { "body": body, "anchor_kind": cols.kind, "reopens": reopens,
                               "whole_version": c.whole_version },
                }),
                now,
            ),
        )
        .await?;
    }
    Ok(Outcome::Done(id))
}

/// A client draft (`pending`): on the milestone's current review version, not approved, on a
/// live project (`client_may_comment`); a valid body and anchor (fps copied from the file);
/// fewer than 500 drafts on the version. Never audited.
pub async fn create_draft(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    c: &NewComment<'_>,
    now: DateTime<Utc>,
) -> Result<Outcome<CommentId>, sqlx::Error> {
    if c.reopens.is_some() {
        return Ok(Outcome::Refused("not_addressed"));
    }
    insert(conn, project, by, c, Kind::Draft, now).await
}

/// An internal studio comment (D26) on any version the caller can see (the caller checks
/// `version.view_internal` / `version.view_shared`). Audited `comment.created`.
pub async fn create_studio(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    c: &NewComment<'_>,
    now: DateTime<Utc>,
) -> Result<Outcome<CommentId>, sqlx::Error> {
    if c.reopens.is_some() {
        return Ok(Outcome::Refused("not_addressed"));
    }
    insert(conn, project, by, c, Kind::Studio, now).await
}

/// Client feedback the studio logs (D38): client side, `logged`, `logged_by = author = by`, on
/// the current review version (`studio_may_log`), with the draft rules; `reopens` must be an
/// addressed client comment of the milestone (`not_addressed`). The caller holds
/// `client_decision.record`. Audited `comment.logged`.
pub async fn create_logged(
    conn: &mut PgConnection,
    project: ProjectId,
    by: UserId,
    c: &NewComment<'_>,
    now: DateTime<Utc>,
) -> Result<Outcome<CommentId>, sqlx::Error> {
    insert(conn, project, by, c, Kind::Logged, now).await
}

/// One line of a pasted message.
#[derive(Debug, Clone)]
pub struct LoggedLine {
    pub body: String,
    /// The item it is about; `None`: the whole version.
    pub item: Option<VersionItemId>,
}

/// Log several comments at once (UX redesign S1), in the order given, each under
/// [`create_logged`]'s rules with a `whole` anchor (on video: frame 0). Without an item the
/// comment is about the whole version: it belongs to the version's first item and carries
/// `whole_version`. The first refusal is the answer and the caller must roll back: all or nothing.
pub async fn create_logged_many(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    by: UserId,
    lines: &[LoggedLine],
    now: DateTime<Utc>,
) -> Result<Outcome<Vec<CommentId>>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    if version_in_project(conn, project, version).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let items: Vec<(Uuid, String)> = sqlx::query_as(
        "select vi.id, f.media_kind from app.version_items vi join app.files f on f.id = vi.file_id \
         where vi.version_id = $1 order by vi.position, vi.id",
    )
    .bind(version.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let mut out = Vec::with_capacity(lines.len());
    for line in lines {
        let found = match line.item {
            Some(i) => items.iter().find(|(id, _)| *id == i.as_uuid()),
            None => items.first(),
        };
        let Some((item, kind)) = found else {
            return Ok(Outcome::Refused("item_not_in_version"));
        };
        let new = NewComment {
            version,
            item: VersionItemId(*item),
            body: &line.body,
            anchor: AnchorInput {
                mark: Mark::Whole,
                frame: (kind == "video").then_some(0),
                range: None,
            },
            reopens: None,
            whole_version: line.item.is_none(),
        };
        match insert(conn, project, by, &new, Kind::Logged, now).await? {
            Outcome::Done(id) => out.push(id),
            Outcome::Refused(code) => return Ok(Outcome::Refused(code)),
            Outcome::NotFound => return Ok(Outcome::NotFound),
        }
    }
    Ok(Outcome::Done(out))
}

/// The stored row a write needs.
struct Current {
    side: CommentSide,
    status: CommentStatus,
    author: UserId,
    version: VersionId,
    item: VersionItemId,
    body: String,
    anchor_kind: String,
}

async fn current(
    conn: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
) -> Result<Option<Current>, sqlx::Error> {
    let row: Option<(String, String, Uuid, Uuid, Uuid, String, String)> = sqlx::query_as(
        "select side, status, author_id, version_id, version_item_id, body, anchor_kind \
         from app.comments where id = $1 and project_id = $2 and deleted_at is null",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    let Some((side, status, author, version, item, body, anchor_kind)) = row else {
        return Ok(None);
    };
    let (Some(side), Some(status)) = (CommentSide::parse(&side), CommentStatus::parse(&status))
    else {
        return Err(decode_err("comment side or status"));
    };
    Ok(Some(Current {
        side,
        status,
        author: UserId(author),
        version: VersionId(version),
        item: VersionItemId(item),
        body,
        anchor_kind,
    }))
}

/// Write a new body and/or anchor on a row the caller may edit.
async fn rewrite(
    conn: &mut PgConnection,
    id: CommentId,
    cur: &Current,
    body: Option<&str>,
    anchor: Option<&AnchorInput>,
    now: DateTime<Utc>,
) -> Result<Outcome<(String, &'static str)>, sqlx::Error> {
    let body = match body.map(validate_body).transpose() {
        Ok(b) => b,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let cols = match anchor {
        None => None,
        Some(a) => match checked_anchor(conn, cur.version, cur.item, a).await? {
            Ok((_, _, anchor)) => match anchor_cols(&anchor) {
                Ok(cols) => Some(cols),
                Err(code) => return Ok(Outcome::Refused(code)),
            },
            Err(code) => return Ok(Outcome::Refused(code)),
        },
    };
    let new_body = body.clone().unwrap_or_else(|| cur.body.clone());
    let kind = cols.as_ref().map_or_else(
        || AnchorKind::parse(&cur.anchor_kind).map_or("whole", |k| k.as_str()),
        |c| c.kind,
    );
    match cols {
        Some(c) => {
            sqlx::query(
                "update app.comments set body = $2, anchor_kind = $3, x = $4, y = $5, w = $6, \
                 h = $7, frame_index = $8, fps_num = $9, fps_den = $10, range_start = $11, \
                 range_end = $12, pin = $13, updated_at = $14 where id = $1",
            )
            .bind(id.as_uuid())
            .bind(&new_body)
            .bind(c.kind)
            .bind(c.x)
            .bind(c.y)
            .bind(c.w)
            .bind(c.h)
            .bind(c.frame)
            .bind(c.fps_num)
            .bind(c.fps_den)
            .bind(c.range_start)
            .bind(c.range_end)
            .bind(&c.pin)
            .bind(now)
            .execute(&mut *conn)
            .await?;
        }
        None => {
            sqlx::query("update app.comments set body = $2, updated_at = $3 where id = $1")
                .bind(id.as_uuid())
                .bind(&new_body)
                .bind(now)
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(Outcome::Done((new_body, kind)))
}

/// Edit the caller's own draft (client) or own open studio comment: `not_draft` for anything
/// else, `not_author` for someone else's. Studio edits are audited `comment.edited` with
/// before/after; draft edits are not audited.
pub async fn edit(
    conn: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
    by: UserId,
    body: Option<&str>,
    anchor: Option<AnchorInput>,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(cur) = current(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    let editable = match cur.side {
        CommentSide::Client => cur.status == CommentStatus::Pending,
        CommentSide::Studio => cur.status == CommentStatus::Open,
    };
    if !editable {
        return Ok(Outcome::Refused("not_draft"));
    }
    if cur.author != by {
        return Ok(Outcome::Refused("not_author"));
    }
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    // M1: a draft that can no longer be sent is read-only (its author may still delete it).
    if cur.side == CommentSide::Client
        && !crate::conflicts::drafts_open(conn, cur.version.as_uuid()).await?
    {
        return Ok(Outcome::Refused("not_sendable"));
    }
    let (new_body, kind) = match rewrite(conn, id, &cur, body, anchor.as_ref(), now).await? {
        Outcome::Done(v) => v,
        Outcome::Refused(code) => return Ok(Outcome::Refused(code)),
        Outcome::NotFound => return Ok(Outcome::NotFound),
    };
    if cur.side == CommentSide::Studio {
        record(
            conn,
            audit_entry(
                by,
                "comment.edited",
                "comment",
                id.as_uuid(),
                json!({
                    "project": project,
                    "before": { "body": cur.body, "anchor_kind": cur.anchor_kind },
                    "after": { "body": new_body, "anchor_kind": kind },
                }),
                now,
            ),
        )
        .await?;
    }
    Ok(Outcome::Done(()))
}

/// Edit a logged comment (any holder of `client_decision.record`, checked by the caller):
/// `not_logged` once it is recorded. Audited `comment.logged` with `op = "edited"`.
pub async fn edit_logged(
    conn: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
    by: UserId,
    body: Option<&str>,
    anchor: Option<AnchorInput>,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(cur) = current(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    if cur.status != CommentStatus::Logged {
        return Ok(Outcome::Refused("not_logged"));
    }
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    let (new_body, kind) = match rewrite(conn, id, &cur, body, anchor.as_ref(), now).await? {
        Outcome::Done(v) => v,
        Outcome::Refused(code) => return Ok(Outcome::Refused(code)),
        Outcome::NotFound => return Ok(Outcome::NotFound),
    };
    record(
        conn,
        audit_entry(
            by,
            "comment.logged",
            "comment",
            id.as_uuid(),
            json!({
                "project": project,
                "op": "edited",
                "before": { "body": cur.body, "anchor_kind": cur.anchor_kind },
                "after": { "body": new_body, "anchor_kind": kind },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

/// Soft-delete a logged comment before it is recorded (`not_logged` after). Audited
/// `comment.logged` with `op = "deleted"`.
pub async fn delete_logged(
    conn: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(cur) = current(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    if cur.status != CommentStatus::Logged {
        return Ok(Outcome::Refused("not_logged"));
    }
    if !soft_delete(conn, id, now).await? {
        return Ok(Outcome::NotFound);
    }
    record(
        conn,
        audit_entry(
            by,
            "comment.logged",
            "comment",
            id.as_uuid(),
            json!({ "project": project, "op": "deleted", "before": { "body": cur.body } }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

async fn soft_delete(
    conn: &mut PgConnection,
    id: CommentId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.soft_delete_comment($1, $2)")
        .bind(id.as_uuid())
        .bind(now)
        .fetch_one(conn)
        .await
}

/// Soft-delete the caller's own draft (`not_draft`, `not_author`). Never audited; clients
/// polling see a tombstone.
pub async fn delete_draft(
    conn: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(cur) = current(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    if cur.side != CommentSide::Client || cur.status != CommentStatus::Pending {
        return Ok(Outcome::Refused("not_draft"));
    }
    if cur.author != by {
        return Ok(Outcome::Refused("not_author"));
    }
    if soft_delete(conn, id, now).await? {
        Ok(Outcome::Done(()))
    } else {
        Ok(Outcome::NotFound)
    }
}

/// Leave a draft out of the next send, or put it back (D8): a draft of anyone on the client
/// side (the caller checks `powers.send`). It stays a draft and is never deleted by someone
/// else. Written inside the review window; never audited.
pub async fn set_held_back(
    conn: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
    by: UserId,
    held: bool,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let Some(cur) = current(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    if cur.side != CommentSide::Client || cur.status != CommentStatus::Pending {
        return Ok(Outcome::Refused("not_draft"));
    }
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if !crate::conflicts::drafts_open(conn, cur.version.as_uuid()).await? {
        return Ok(Outcome::Refused("not_sendable"));
    }
    let n = allowing_review_write(conn, async |c| {
        sqlx::query(
            "update app.comments set held_back_by = $2, held_back_at = $3, updated_at = $4 \
             where id = $1 and status = 'pending'",
        )
        .bind(id.as_uuid())
        .bind(held.then_some(by.as_uuid()))
        .bind(held.then_some(now))
        .bind(now)
        .execute(c)
        .await
        .map(|r| r.rows_affected())
    })
    .await?;
    Ok(if n == 1 {
        Outcome::Done(())
    } else {
        Outcome::NotFound
    })
}

// ---------------------------------------------------------------------------------------------
// Reads
// ---------------------------------------------------------------------------------------------

/// Who wrote a comment, as the studio reads it (the API names studio people per
/// `people.view_artist_names`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorView {
    pub id: UserId,
    pub side: Side,
    pub name: String,
}

/// A comment as studio users see it: never a draft (row-level security).
#[derive(Debug, Clone, PartialEq)]
pub struct CommentStudioRow {
    pub id: CommentId,
    pub project_id: ProjectId,
    pub number: Option<i32>,
    pub side: CommentSide,
    pub milestone_id: MilestoneId,
    pub version_id: VersionId,
    pub version_number: i32,
    pub version_client_number: Option<i32>,
    pub item_id: VersionItemId,
    pub slot_id: SlotId,
    pub slot_name: String,
    pub file_id: FileId,
    pub author: AuthorView,
    pub logged_by: Option<AuthorView>,
    pub body: String,
    pub anchor: Anchor,
    pub status: CommentStatus,
    pub round_id: Option<RoundId>,
    pub sent_at: Option<DateTime<Utc>>,
    pub assignee: Option<UserId>,
    /// When the current assignee was given the comment (the studio's poll position follows
    /// assignments without touching the comment, fix round A S-5).
    pub assigned_at: Option<DateTime<Utc>>,
    /// Passed on to the assignee by a colleague. The API shows it to the assignee and to who holds
    /// `comment.assign`.
    pub handed_over: Option<crate::assignments::HandedOver>,
    pub addressed_in: Option<VersionId>,
    pub reopens: Option<CommentId>,
    pub not_changing_reason: Option<String>,
    pub has_snapshot: bool,
    /// Logged feedback about the whole version, not its item.
    pub whole_version: bool,
    /// Marked done (made, waiting for the next version): by whom and when.
    pub done: Option<(UserId, DateTime<Utc>)>,
    /// The client people who disagree with it.
    pub disputed_by: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// How and when the client agreed the round that recorded a logged comment (never who
/// recorded it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoggedClient {
    pub via: Channel,
    pub agreed_on: NaiveDate,
    pub note: String,
}

/// A comment as client users see it. Selected by its own query: no assignee, no studio author,
/// no `logged_by`, no round sender, no snapshot, no studio version number. The author of a
/// logged comment is "the studio".
#[derive(Debug, Clone, PartialEq)]
pub struct CommentClientRow {
    pub id: CommentId,
    pub number: Option<i32>,
    pub milestone_id: MilestoneId,
    pub version_id: VersionId,
    pub version_client_number: i32,
    pub item_id: VersionItemId,
    pub slot_name: String,
    pub author_name: String,
    pub mine: bool,
    pub body: String,
    pub anchor: Anchor,
    pub status: ClientStatus,
    pub sent_at: Option<DateTime<Utc>>,
    pub addressed_in_client_number: Option<i32>,
    pub reopens: Option<CommentId>,
    pub not_changing_reason: Option<String>,
    pub held_back_by_name: Option<String>,
    pub pending_verdict: bool,
    pub logged: Option<LoggedClient>,
    /// Feedback about the whole version, not its item.
    pub whole_version: bool,
    /// A colleague disagrees with it.
    pub disputed: bool,
    /// A draft that can no longer be sent (the review was approved without it): read-only.
    pub not_sent: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// The author name clients read for studio-logged feedback.
pub const THE_STUDIO: &str = "the studio";
/// The name clients read for a client person they can no longer see (left the project).
pub const FORMER_MEMBER: &str = "A former member";

/// Filters of the studio list.
#[derive(Debug, Clone, Default)]
pub struct StudioFilter {
    pub milestone: Option<MilestoneId>,
    pub version: Option<VersionId>,
    pub round: Option<RoundId>,
    pub status: Option<CommentStatus>,
    pub assignee: Option<UserId>,
    pub item: Option<VersionItemId>,
}

/// A polling position: rows with `(updated_at, id)` after it (encoded by the API).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Cursor(pub DateTime<Utc>, pub Uuid);

const STUDIO_SELECT: &str = "select c.id, c.project_id, c.number, c.side, c.milestone_id, c.version_id, \
     v.number as version_number, v.client_number as version_client_number, c.version_item_id, \
     c.slot_id, s.name as slot_name, c.file_id, c.author_id, ua.side as author_side, \
     ua.display_name as author_name, c.logged_by, ul.side as logged_side, \
     ul.display_name as logged_name, c.body, c.status, c.round_id, c.sent_at, ca.assignee_id, \
     ca.assigned_at, c.addressed_in_version_id, c.reopens_comment_id, c.not_changing_reason, \
     exists (select 1 from app.comment_snapshots cs where cs.comment_id = c.id) as has_snapshot, \
     c.whole_version and c.anchor_kind = 'whole' as whole_version, cd.done_by, cd.done_at, \
     app.disputed_by(c.id) as disputed_by, \
     c.created_at, c.updated_at, ";

const STUDIO_FROM: &str = " from app.comments c \
     join app.versions v on v.id = c.version_id \
     join app.slots s on s.id = c.slot_id \
     left join app.users ua on ua.id = c.author_id \
     left join app.users ul on ul.id = c.logged_by \
     left join app.comment_assignments ca on ca.comment_id = c.id \
     left join app.comment_done cd on cd.comment_id = c.id";

fn side_of(raw: Option<String>) -> Side {
    match raw.as_deref() {
        Some("client") => Side::Client,
        _ => Side::Studio,
    }
}

fn studio_from(row: &PgRow) -> Result<CommentStudioRow, sqlx::Error> {
    let side: String = row.try_get("side")?;
    let status: String = row.try_get("status")?;
    let author = UserId(row.try_get("author_id")?);
    let logged_by: Option<Uuid> = row.try_get("logged_by")?;
    Ok(CommentStudioRow {
        id: CommentId(row.try_get("id")?),
        project_id: ProjectId(row.try_get("project_id")?),
        number: row.try_get("number")?,
        side: CommentSide::parse(&side).ok_or_else(|| decode_err("side"))?,
        milestone_id: MilestoneId(row.try_get("milestone_id")?),
        version_id: VersionId(row.try_get("version_id")?),
        version_number: row.try_get("version_number")?,
        version_client_number: row.try_get("version_client_number")?,
        item_id: VersionItemId(row.try_get("version_item_id")?),
        slot_id: SlotId(row.try_get("slot_id")?),
        slot_name: row.try_get("slot_name")?,
        file_id: FileId(row.try_get("file_id")?),
        author: AuthorView {
            id: author,
            side: side_of(row.try_get("author_side")?),
            name: row
                .try_get::<Option<String>, _>("author_name")?
                .unwrap_or_default(),
        },
        logged_by: match logged_by {
            Some(id) => Some(AuthorView {
                id: UserId(id),
                side: side_of(row.try_get("logged_side")?),
                name: row
                    .try_get::<Option<String>, _>("logged_name")?
                    .unwrap_or_default(),
            }),
            None => None,
        },
        body: row.try_get("body")?,
        anchor: anchor_from(row)?,
        status: CommentStatus::parse(&status).ok_or_else(|| decode_err("status"))?,
        round_id: row.try_get::<Option<Uuid>, _>("round_id")?.map(RoundId),
        sent_at: row.try_get("sent_at")?,
        assignee: row.try_get::<Option<Uuid>, _>("assignee_id")?.map(UserId),
        assigned_at: row.try_get("assigned_at")?,
        handed_over: crate::assignments::handed_over_from(row)?,
        addressed_in: row
            .try_get::<Option<Uuid>, _>("addressed_in_version_id")?
            .map(VersionId),
        reopens: row
            .try_get::<Option<Uuid>, _>("reopens_comment_id")?
            .map(CommentId),
        not_changing_reason: row.try_get("not_changing_reason")?,
        has_snapshot: row.try_get("has_snapshot")?,
        whole_version: row.try_get("whole_version")?,
        done: match (
            row.try_get::<Option<Uuid>, _>("done_by")?,
            row.try_get::<Option<DateTime<Utc>>, _>("done_at")?,
        ) {
            (Some(by), Some(at)) => Some((UserId(by), at)),
            _ => None,
        },
        disputed_by: row.try_get("disputed_by")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

/// The project's comments for studio users (row-level security leaves drafts out), filtered,
/// in milestone, number and creation order (unsent ones last).
pub async fn list_studio(
    conn: &mut PgConnection,
    project: ProjectId,
    f: &StudioFilter,
) -> Result<Vec<CommentStudioRow>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "{STUDIO_SELECT}{HANDED_OVER}, {ANCHOR_SELECT}{STUDIO_FROM} \
         where c.project_id = $1 and c.deleted_at is null and c.status <> 'pending' \
           and ($2::uuid is null or c.milestone_id = $2) \
           and ($3::uuid is null or c.version_id = $3 or c.addressed_in_version_id = $3) \
           and ($4::uuid is null or c.round_id = $4) \
           and ($5::text is null or c.status = $5) \
           and ($6::uuid is null or ca.assignee_id = $6) \
           and ($7::uuid is null or c.version_item_id = $7) \
         order by c.milestone_id, c.number nulls last, c.created_at, c.id"
    ))
    .bind(project.as_uuid())
    .bind(f.milestone.map(|m| m.as_uuid()))
    .bind(f.version.map(|v| v.as_uuid()))
    .bind(f.round.map(|r| r.as_uuid()))
    .bind(f.status.map(|s| s.as_str()))
    .bind(f.assignee.map(|u| u.as_uuid()))
    .bind(f.item.map(|i| i.as_uuid()))
    .fetch_all(conn)
    .await?;
    rows.iter().map(studio_from).collect()
}

/// One comment for studio users, or `None` (a draft, another project's, deleted, unknown).
pub async fn get_studio(
    conn: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
) -> Result<Option<CommentStudioRow>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "{STUDIO_SELECT}{HANDED_OVER}, {ANCHOR_SELECT}{STUDIO_FROM} \
         where c.id = $1 and c.project_id = $2 and c.deleted_at is null \
           and c.status <> 'pending'"
    ))
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    row.as_ref().map(studio_from).transpose()
}

const CLIENT_SELECT: &str = "select c.id, c.number, c.milestone_id, c.version_id, \
     v.client_number as version_client_number, c.version_item_id, s.name as slot_name, \
     c.author_id, ua.display_name as author_name, c.logged_by is not null as logged, c.body, \
     c.status, c.sent_at, av.client_number as addressed_in_client_number, \
     c.reopens_comment_id, c.not_changing_reason, ob.via, ob.agreed_on, ob.note, \
     cardinality(app.disputed_by(c.id)) > 0 as disputed, \
     c.whole_version and c.anchor_kind = 'whole' as whole_version, \
     c.deleted_at, c.created_at, c.updated_at, ";

const CLIENT_FROM: &str = " from app.comments c \
     join app.versions v on v.id = c.version_id \
     join app.slots s on s.id = c.slot_id \
     left join app.users ua on ua.id = c.author_id \
     left join app.versions av on av.id = c.addressed_in_version_id \
     left join app.rounds r on r.id = c.round_id \
     left join app.on_behalf_records ob on ob.id = r.on_behalf_id";

/// The client's filter: client comments of client-visible review versions (row-level security
/// already hides studio comments, logged ones and unshared versions; this repeats it).
const CLIENT_FILTER: &str = "c.side = 'client' and c.status <> 'logged' \
     and v.kind = 'review' and v.visibility = 'shared' and v.client_number is not null";

/// The draft marks of a version, for a client context (`app.client_draft_marks`).
async fn draft_marks(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<std::collections::HashMap<Uuid, (bool, Option<String>)>, sqlx::Error> {
    let rows: Vec<(Uuid, Option<String>, Option<String>)> = sqlx::query_as(
        "select m.comment_id, m.pending_verdict, u.display_name \
         from app.client_draft_marks($1) m left join app.users u on u.id = m.held_back_by",
    )
    .bind(version.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, verdict, held)| (id, (verdict.is_some(), held)))
        .collect())
}

fn client_from(
    row: &PgRow,
    me: UserId,
    marks: &std::collections::HashMap<Uuid, (bool, Option<String>)>,
    drafts_open: bool,
) -> Result<Option<CommentClientRow>, sqlx::Error> {
    let status: String = row.try_get("status")?;
    let status = CommentStatus::parse(&status).ok_or_else(|| decode_err("status"))?;
    let Some(client) = client_status(status) else {
        return Ok(None);
    };
    let id: Uuid = row.try_get("id")?;
    let author = UserId(row.try_get("author_id")?);
    let logged: bool = row.try_get("logged")?;
    let via: Option<String> = row.try_get("via")?;
    let recorded = match (via, row.try_get::<Option<NaiveDate>, _>("agreed_on")?) {
        (Some(via), Some(agreed_on)) if logged => Some(LoggedClient {
            via: Channel::parse(&via).ok_or_else(|| decode_err("via"))?,
            agreed_on,
            note: row
                .try_get::<Option<String>, _>("note")?
                .unwrap_or_default(),
        }),
        _ => None,
    };
    let author_name = if logged {
        THE_STUDIO.to_string()
    } else {
        row.try_get::<Option<String>, _>("author_name")?
            .unwrap_or_else(|| FORMER_MEMBER.to_string())
    };
    let (pending_verdict, held_back_by_name) = marks.get(&id).cloned().unwrap_or((false, None));
    Ok(Some(CommentClientRow {
        id: CommentId(id),
        number: row.try_get("number")?,
        milestone_id: MilestoneId(row.try_get("milestone_id")?),
        version_id: VersionId(row.try_get("version_id")?),
        version_client_number: row
            .try_get::<Option<i32>, _>("version_client_number")?
            .unwrap_or(0),
        item_id: VersionItemId(row.try_get("version_item_id")?),
        slot_name: row.try_get("slot_name")?,
        author_name,
        mine: author == me && !logged,
        body: row.try_get("body")?,
        anchor: anchor_from(row)?,
        status: client,
        sent_at: row.try_get("sent_at")?,
        addressed_in_client_number: row.try_get("addressed_in_client_number")?,
        reopens: row
            .try_get::<Option<Uuid>, _>("reopens_comment_id")?
            .map(CommentId),
        not_changing_reason: row.try_get("not_changing_reason")?,
        held_back_by_name,
        pending_verdict,
        logged: recorded,
        disputed: row.try_get("disputed")?,
        not_sent: status == CommentStatus::Pending && !drafts_open,
        whole_version: row.try_get("whole_version")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    }))
}

/// A page of the client's comments of one version.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClientPage {
    pub rows: Vec<CommentClientRow>,
    /// Drafts deleted since the cursor (tombstones; only with a cursor).
    pub removed: Vec<CommentId>,
    /// The latest `(updated_at, id)` among the rows and tombstones returned.
    pub last: Option<Cursor>,
}

/// The client's comments of `version` (drafts of the whole client team included). Without a
/// cursor: every live comment. With one: the rows changed after it, and the drafts deleted
/// after it as tombstones. This version's rows, plus the earlier comments it addressed (D16:
/// the client checks each change on the version that made it); no other version's.
pub async fn list_client(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    me: UserId,
    since: Option<Cursor>,
) -> Result<ClientPage, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "{CLIENT_SELECT}{ANCHOR_SELECT}{CLIENT_FROM} \
         where c.project_id = $1 and (c.version_id = $2 or c.addressed_in_version_id = $2) \
           and {CLIENT_FILTER} \
           and ($3::timestamptz is null or (c.updated_at, c.id) > ($3, $4::uuid)) \
           and ($3::timestamptz is not null or c.deleted_at is null) \
           and (c.deleted_at is null or c.status = 'pending') \
         order by c.number nulls last, c.created_at, c.id"
    ))
    .bind(project.as_uuid())
    .bind(version.as_uuid())
    .bind(since.map(|c| c.0))
    .bind(since.map(|c| c.1))
    .fetch_all(&mut *conn)
    .await?;
    let mut marks = draft_marks(conn, version).await?;
    // A "looks good" mark sits on the addressed comment, which belongs to an earlier version.
    let mut origins: Vec<Uuid> = Vec::new();
    for row in &rows {
        let origin: Uuid = row.try_get("version_id")?;
        if origin != version.as_uuid() && !origins.contains(&origin) {
            origins.push(origin);
        }
    }
    for origin in origins {
        marks.extend(draft_marks(conn, VersionId(origin)).await?);
    }
    let drafts_open = crate::conflicts::drafts_open(conn, version.as_uuid()).await?;
    let mut page = ClientPage::default();
    for row in &rows {
        let at = Cursor(row.try_get("updated_at")?, row.try_get("id")?);
        page.last = Some(page.last.map_or(at, |l| l.max(at)));
        let deleted: Option<DateTime<Utc>> = row.try_get("deleted_at")?;
        if deleted.is_some() {
            page.removed.push(CommentId(at.1));
            continue;
        }
        if let Some(c) = client_from(row, me, &marks, drafts_open)? {
            page.rows.push(c);
        }
    }
    Ok(page)
}

/// One comment for a client user, or `None` (a studio or logged comment, another project's, a
/// deleted draft, an unshared version's).
pub async fn get_client(
    conn: &mut PgConnection,
    project: ProjectId,
    id: CommentId,
    me: UserId,
) -> Result<Option<CommentClientRow>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "{CLIENT_SELECT}{ANCHOR_SELECT}{CLIENT_FROM} \
         where c.id = $1 and c.project_id = $2 and {CLIENT_FILTER} and c.deleted_at is null"
    ))
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let version = VersionId(row.try_get("version_id")?);
    let marks = draft_marks(conn, version).await?;
    let open = crate::conflicts::drafts_open(conn, version.as_uuid()).await?;
    client_from(&row, me, &marks, open)
}
