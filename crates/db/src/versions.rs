//! Versions: a set of files (one item per slot) on one milestone (D7). Review versions start
//! internal and are shared with the client by a Lead; final versions hold the masters and are
//! released (D8). History survives (D21): a version that was ever shared or released is never
//! deleted, and deletes are soft.
//!
//! Every write takes the project lock first ([`lock_media_project`], `FOR NO KEY UPDATE`), then
//! the version row (`FOR UPDATE`), and writes its audit entry with before/after values in the
//! same transaction. Rules come from `domain::media` (`can_share`, `can_edit_items`, ...);
//! capabilities are the caller's (`domain::can`).
//!
//! Numbering (Concurrency rule 3): `number` is per milestone over every version, soft-deleted
//! ones included; `client_number` is assigned once, at the first share or the release, and is
//! sequential among the milestone's client-visible versions. Clients read through
//! [`list_client`] / [`get_client`], which never select `number`, the creator or file names.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use domain::ids::{
    FileId, MilestoneId, ProjectId, SlotId, StudioId, UserId, VersionId, VersionItemId,
};
use domain::media::{
    VersionFacts, VersionKind, WatermarkMode, can_delete, can_edit_items, can_release, can_share,
    can_unshare, can_withdraw, validate_withdraw_reason,
};
use domain::planning::{MilestoneKind, WorkStatus, is_working_day, today_ist};
use domain::principal::Side;
use domain::review::{ReviewEvent, feedback_due, release_gate};
use serde_json::{Value, json};
use sqlx::postgres::PgRow;
use sqlx::{PgConnection, Row};
use uuid::Uuid;

use crate::audit::{AuditEntry, record};
use crate::files::{
    FILE_CLIENT_COLS, FILE_COLS, FileClientSummary, FileSummary, client_summary_from, summary_from,
};
use crate::history::{self, HistoryKind, NewHistory};
use crate::review_core::{all_items_approved, allow_archived_writes, apply_review_status};

/// The result of a media write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome<T> {
    Done(T),
    /// A rule refused it; the text is the API error code. Nothing was written.
    Refused(&'static str),
    /// The caller cannot see the target (uniform 404).
    NotFound,
}

/// The project row as a media write needs it, locked `FOR NO KEY UPDATE`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LockedProject {
    pub studio: StudioId,
    pub archived: bool,
    pub watermark_enabled: bool,
}

/// Lock the project row (the first lock of every media write, Concurrency rules 1 and 2) and
/// read what media writes need; `None` when the caller cannot see the project.
///
/// A plain row lock would need the row to pass the `projects` UPDATE policy, which admits a
/// client only inside the agreed-change window (and that window admits more than a lock). The
/// lock is therefore taken by the narrow definer function `app.lock_media_project` (migration
/// 0019), which locks the row for any caller who can see the project and writes nothing.
pub(crate) async fn lock_media_project(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<LockedProject>, sqlx::Error> {
    let row: Option<(Uuid, bool, bool)> = sqlx::query_as(
        "select studio_id, archived, watermark_enabled from app.lock_media_project($1)",
    )
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(
        row.map(|(studio, archived, watermark_enabled)| LockedProject {
            studio: StudioId(studio),
            archived,
            watermark_enabled,
        }),
    )
}

pub(crate) fn audit_entry(
    by: UserId,
    action: &'static str,
    target_type: &'static str,
    target: Uuid,
    data: Value,
    at: DateTime<Utc>,
) -> AuditEntry {
    AuditEntry {
        actor: Some(by),
        preview_of: None,
        action,
        target_type,
        target_id: Some(target),
        data,
        at,
    }
}

pub(crate) fn sqlstate_is(err: &sqlx::Error, code: &str) -> bool {
    err.as_database_error().and_then(|e| e.code()).as_deref() == Some(code)
}

// ---------------------------------------------------------------------------------------------
// Reads
// ---------------------------------------------------------------------------------------------

/// A version as studio users see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionRow {
    pub id: VersionId,
    pub milestone_id: MilestoneId,
    pub kind: VersionKind,
    pub number: i32,
    pub client_number: Option<i32>,
    pub label: Option<String>,
    pub note: Option<String>,
    /// `internal | shared`.
    pub visibility: String,
    pub ever_shared: bool,
    pub watermark_mode: WatermarkMode,
    pub shared_at: Option<DateTime<Utc>>,
    pub released_at: Option<DateTime<Utc>>,
    /// Released at least once (stays true after a withdrawal, D11).
    pub ever_released: bool,
    /// When the release was withdrawn (`None` unless withdrawn and not released again).
    pub withdrawn_at: Option<DateTime<Utc>>,
    /// The reason the client reads for the withdrawal.
    pub withdraw_reason: Option<String>,
    pub created_by: UserId,
    pub created_at: DateTime<Utc>,
    pub items: Vec<ItemRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRow {
    pub id: VersionItemId,
    pub slot_id: SlotId,
    pub slot_name: String,
    pub position: i32,
    pub file: FileSummary,
    /// The earlier version this item's file was carried over from.
    pub carried_from: Option<VersionId>,
}

/// A version as client users see it: shared review versions (finals are on the delivery).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionClientRow {
    pub id: VersionId,
    pub milestone_id: MilestoneId,
    pub kind: VersionKind,
    pub client_number: i32,
    pub label: Option<String>,
    pub shared_at: Option<DateTime<Utc>>,
    pub released_at: Option<DateTime<Utc>>,
    pub items: Vec<ItemClientRow>,
}

/// An item as client users see it: the slot's name, never the file's original name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemClientRow {
    pub id: VersionItemId,
    pub slot_id: SlotId,
    pub slot_name: String,
    pub position: i32,
    pub file: FileClientSummary,
}

/// A soft-deleted version, from the audit trail (studio only): deleted versions are hidden by
/// row-level security, so their history is read from the `version.deleted` entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeletedVersionRow {
    pub id: VersionId,
    pub milestone_id: Option<MilestoneId>,
    pub number: i32,
    pub label: Option<String>,
    pub deleted_at: DateTime<Utc>,
    pub deleted_by: UserId,
}

const STUDIO_SELECT: &str = "select id, milestone_id, kind, number, client_number, label, note, \
     visibility, ever_shared, watermark_mode, shared_at, released_at, ever_released, \
     withdrawn_at, withdraw_reason, created_by, created_at \
     from app.versions";

fn decode<T>(what: &str, found: Option<T>) -> Result<T, sqlx::Error> {
    found.ok_or_else(|| sqlx::Error::Decode(format!("unknown {what}").into()))
}

fn version_from(row: &PgRow) -> Result<VersionRow, sqlx::Error> {
    let kind: String = row.try_get("kind")?;
    let mode: String = row.try_get("watermark_mode")?;
    Ok(VersionRow {
        id: VersionId(row.try_get("id")?),
        milestone_id: MilestoneId(row.try_get("milestone_id")?),
        kind: decode("version kind", VersionKind::from_key(&kind))?,
        number: row.try_get("number")?,
        client_number: row.try_get("client_number")?,
        label: row.try_get("label")?,
        note: row.try_get("note")?,
        visibility: row.try_get("visibility")?,
        ever_shared: row.try_get("ever_shared")?,
        watermark_mode: decode("watermark mode", WatermarkMode::from_key(&mode))?,
        shared_at: row.try_get("shared_at")?,
        released_at: row.try_get("released_at")?,
        ever_released: row.try_get("ever_released")?,
        withdrawn_at: row.try_get("withdrawn_at")?,
        withdraw_reason: row.try_get("withdraw_reason")?,
        created_by: UserId(row.try_get("created_by")?),
        created_at: row.try_get("created_at")?,
        items: Vec::new(),
    })
}

async fn studio_items(
    conn: &mut PgConnection,
    versions: &[Uuid],
) -> Result<Vec<(Uuid, ItemRow)>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "select vi.id, vi.version_id, vi.slot_id, s.name as slot_name, vi.position, \
                vi.carried_from_version_id, {FILE_COLS} \
         from app.version_items vi \
         join app.slots s on s.id = vi.slot_id \
         join app.files f on f.id = vi.file_id \
         where vi.version_id = any($1) order by vi.version_id, vi.position"
    ))
    .bind(versions)
    .fetch_all(conn)
    .await?;
    rows.iter()
        .map(|r| {
            let carried: Option<Uuid> = r.try_get("carried_from_version_id")?;
            Ok((
                r.try_get("version_id")?,
                ItemRow {
                    id: VersionItemId(r.try_get("id")?),
                    slot_id: SlotId(r.try_get("slot_id")?),
                    slot_name: r.try_get("slot_name")?,
                    position: r.try_get("position")?,
                    file: summary_from(r)?,
                    carried_from: carried.map(VersionId),
                },
            ))
        })
        .collect()
}

async fn with_items(
    conn: &mut PgConnection,
    mut rows: Vec<VersionRow>,
) -> Result<Vec<VersionRow>, sqlx::Error> {
    let ids: Vec<Uuid> = rows.iter().map(|v| v.id.as_uuid()).collect();
    for (version, item) in studio_items(conn, &ids).await? {
        if let Some(v) = rows.iter_mut().find(|v| v.id.as_uuid() == version) {
            v.items.push(item);
        }
    }
    Ok(rows)
}

/// The project's versions for studio users, by milestone and number. Without
/// `include_internal` only client-visible ones (shared or released): for people who hold
/// `version.view_shared` but not `version.view_internal`.
pub async fn list_studio(
    conn: &mut PgConnection,
    project: ProjectId,
    milestone: Option<MilestoneId>,
    include_internal: bool,
) -> Result<Vec<VersionRow>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "{STUDIO_SELECT} where project_id = $1 and ($2::uuid is null or milestone_id = $2) \
         and ($3 or visibility = 'shared' or released_at is not null) \
         order by milestone_id, number"
    ))
    .bind(project.as_uuid())
    .bind(milestone.map(|m| m.as_uuid()))
    .bind(include_internal)
    .fetch_all(&mut *conn)
    .await?;
    let rows = rows
        .iter()
        .map(version_from)
        .collect::<Result<Vec<_>, _>>()?;
    with_items(conn, rows).await
}

pub async fn get_studio(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
) -> Result<Option<VersionRow>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "{STUDIO_SELECT} where id = $1 and project_id = $2"
    ))
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(with_items(conn, vec![version_from(&row)?]).await?.pop())
}

type AuditRaw = (Option<Uuid>, Value, DateTime<Utc>, Option<Uuid>);

/// Deleted versions of the project, newest first, from the audit trail.
pub async fn list_deleted_studio(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<DeletedVersionRow>, sqlx::Error> {
    let rows: Vec<AuditRaw> = sqlx::query_as(
        "select target_id, data, at, actor_user_id from app.audit_events \
         where action = 'version.deleted' and data->>'project' = $1 order by at desc, id desc",
    )
    .bind(project.to_string())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(target, data, at, actor)| {
            let before = &data["before"];
            Some(DeletedVersionRow {
                id: VersionId(target?),
                milestone_id: data["milestone"]
                    .as_str()
                    .and_then(|m| m.parse().ok())
                    .map(MilestoneId),
                number: i32::try_from(before["number"].as_i64()?).ok()?,
                label: before["label"].as_str().map(str::to_string),
                deleted_at: at,
                deleted_by: UserId(actor?),
            })
        })
        .collect())
}

const CLIENT_SELECT: &str = "select id, milestone_id, kind, client_number, label, shared_at, \
     released_at from app.versions";

/// Client-visible review versions only: shared now. Released finals reach clients only through
/// the delivery (`finals::list_client`, as "Final N"), never as a review version (QA3-1).
const CLIENT_FILTER: &str =
    "kind = 'review' and visibility = 'shared' and client_number is not null";

fn client_version_from(row: &PgRow) -> Result<VersionClientRow, sqlx::Error> {
    let kind: String = row.try_get("kind")?;
    Ok(VersionClientRow {
        id: VersionId(row.try_get("id")?),
        milestone_id: MilestoneId(row.try_get("milestone_id")?),
        kind: decode("version kind", VersionKind::from_key(&kind))?,
        client_number: row.try_get("client_number")?,
        label: row.try_get("label")?,
        shared_at: row.try_get("shared_at")?,
        released_at: row.try_get("released_at")?,
        items: Vec::new(),
    })
}

async fn with_client_items(
    conn: &mut PgConnection,
    mut rows: Vec<VersionClientRow>,
) -> Result<Vec<VersionClientRow>, sqlx::Error> {
    let ids: Vec<Uuid> = rows.iter().map(|v| v.id.as_uuid()).collect();
    let items = sqlx::query(&format!(
        "select vi.id, vi.version_id, vi.slot_id, s.name as slot_name, vi.position, \
                {FILE_CLIENT_COLS} \
         from app.version_items vi \
         join app.slots s on s.id = vi.slot_id \
         join app.files f on f.id = vi.file_id \
         where vi.version_id = any($1) order by vi.version_id, vi.position"
    ))
    .bind(&ids)
    .fetch_all(conn)
    .await?;
    for r in &items {
        let version: Uuid = r.try_get("version_id")?;
        let item = ItemClientRow {
            id: VersionItemId(r.try_get("id")?),
            slot_id: SlotId(r.try_get("slot_id")?),
            slot_name: r.try_get("slot_name")?,
            position: r.try_get("position")?,
            file: client_summary_from(r)?,
        };
        if let Some(v) = rows.iter_mut().find(|v| v.id.as_uuid() == version) {
            v.items.push(item);
        }
    }
    Ok(rows)
}

/// Client-visible versions of the project, by milestone and client number.
pub async fn list_client(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<VersionClientRow>, sqlx::Error> {
    let rows = sqlx::query(&format!(
        "{CLIENT_SELECT} where project_id = $1 and {CLIENT_FILTER} \
         order by milestone_id, client_number"
    ))
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let rows = rows
        .iter()
        .map(client_version_from)
        .collect::<Result<Vec<_>, _>>()?;
    with_client_items(conn, rows).await
}

pub async fn get_client(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
) -> Result<Option<VersionClientRow>, sqlx::Error> {
    let row = sqlx::query(&format!(
        "{CLIENT_SELECT} where id = $1 and project_id = $2 and {CLIENT_FILTER}"
    ))
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(with_client_items(conn, vec![client_version_from(&row)?])
        .await?
        .pop())
}

type StandingRaw = (
    Uuid,
    String,
    String,
    bool,
    bool,
    bool,
    bool,
    bool,
    bool,
    bool,
    i64,
    i64,
    bool,
    bool,
);

/// Where a version stands for one person.
#[derive(Debug, Clone)]
pub struct Standing {
    pub facts: VersionFacts,
    pub milestone_done: bool,
    /// They created it, or uploaded one of its files (`qc::makers`).
    pub theirs: bool,
}

/// The facts the version rules need, for each of `ids` the caller can see, in one statement.
pub async fn standing(
    conn: &mut PgConnection,
    ids: &[Uuid],
    person: UserId,
) -> Result<HashMap<Uuid, Standing>, sqlx::Error> {
    let rows: Vec<StandingRaw> = sqlx::query_as(&format!(
        "select v.id, v.kind, m.kind, v.ever_shared, v.visibility = 'shared', v.released_at is not null, \
                v.ever_released, v.withdrawn_at is not null, v.deleted_at is not null, p.archived_at is not null, \
                (select count(*) from app.version_items vi where vi.version_id = v.id), \
                (select count(*) from app.version_items vi join app.files f on f.id = vi.file_id \
                 where vi.version_id = v.id and f.status = 'ready' and not {being_remade}), \
                m.status = 'done', \
                v.created_by = $2 \
                or exists (select 1 from app.version_items vi join app.files f on f.id = vi.file_id \
                           where vi.version_id = v.id and f.uploaded_by = $2) \
         from app.versions v \
         join app.milestones m on m.id = v.milestone_id \
         join app.projects p on p.id = v.project_id \
         where v.id = any($1)",
        being_remade = crate::files::BEING_REMADE,
    ))
    .bind(ids)
    .bind(person.as_uuid())
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|r| {
            let facts = VersionFacts {
                kind: decode("version kind", VersionKind::from_key(&r.1))?,
                milestone_kind: decode("milestone kind", MilestoneKind::parse(&r.2))?,
                ever_shared: r.3,
                shared_now: r.4,
                released: r.5,
                ever_released: r.6,
                withdrawn: r.7,
                deleted: r.8,
                project_archived: r.9,
                items_total: usize::try_from(r.10).unwrap_or(0),
                items_ready: usize::try_from(r.11).unwrap_or(0),
            };
            let standing = Standing {
                facts,
                milestone_done: r.12,
                theirs: r.13,
            };
            Ok((r.0, standing))
        })
        .collect()
}

/// The facts the version rules need, or `None` when the caller cannot see the version.
pub async fn facts(
    conn: &mut PgConnection,
    id: VersionId,
) -> Result<Option<VersionFacts>, sqlx::Error> {
    let mut found = standing(conn, &[id.as_uuid()], UserId(Uuid::nil())).await?;
    Ok(found.remove(&id.as_uuid()).map(|s| s.facts))
}

/// Why a version the client does not have cannot be shared now, as [`ready_to_share`] would refuse
/// it: what whoever may share is told before they press. `uploading`: a file is on its way to it.
pub fn share_blocked(s: &Standing, uploading: bool) -> Option<&'static str> {
    match can_share(&s.facts) {
        Err("already_shared") => None,
        Err(code) => Some(code),
        Ok(()) if uploading => Some("upload_unfinished"),
        Ok(()) => (s.facts.milestone_kind == MilestoneKind::Review && s.milestone_done)
            .then_some("review_approved"),
    }
}

// ---------------------------------------------------------------------------------------------
// Writes
// ---------------------------------------------------------------------------------------------

/// The version row of a write, locked `FOR UPDATE` (after the project lock).
struct Locked {
    milestone: MilestoneId,
    kind: VersionKind,
    number: i32,
    client_number: Option<i32>,
    label: Option<String>,
    note: Option<String>,
    visibility: String,
    watermark_mode: WatermarkMode,
    facts: VersionFacts,
}

type LockedRaw = (
    Uuid,
    String,
    i32,
    Option<i32>,
    Option<String>,
    Option<String>,
    String,
    String,
);

/// Project lock, then version lock, then the facts; `None` for a version the caller cannot see
/// on this project.
async fn lock_version(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
) -> Result<Option<Locked>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(None);
    }
    let row: Option<LockedRaw> = sqlx::query_as(
        "select milestone_id, kind, number, client_number, label, note, visibility, \
                    watermark_mode \
             from app.versions where id = $1 and project_id = $2 for update",
    )
    .bind(id.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((milestone, kind, number, client_number, label, note, visibility, mode)) = row else {
        return Ok(None);
    };
    let Some(facts) = facts(conn, id).await? else {
        return Ok(None);
    };
    Ok(Some(Locked {
        milestone: MilestoneId(milestone),
        kind: decode("version kind", VersionKind::from_key(&kind))?,
        number,
        client_number,
        label,
        note,
        visibility,
        watermark_mode: decode("watermark mode", WatermarkMode::from_key(&mode))?,
        facts,
    }))
}

/// Trimmed optional text: blank is `None`; longer than `max` characters is refused.
fn clean(
    text: Option<&str>,
    max: usize,
    code: &'static str,
) -> Result<Option<String>, &'static str> {
    match text.map(str::trim) {
        None | Some("") => Ok(None),
        Some(t) if t.chars().count() > max => Err(code),
        Some(t) => Ok(Some(t.to_string())),
    }
}

/// Create a version on `milestone`. A review version may be created on any milestone (one on
/// an internal milestone is simply never shareable); a final only on the Delivery milestone.
pub async fn create(
    conn: &mut PgConnection,
    project: ProjectId,
    milestone: MilestoneId,
    kind: VersionKind,
    label: Option<&str>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<VersionId>, sqlx::Error> {
    create_from(conn, project, milestone, kind, label, None, by, now).await
}

/// [`create`], optionally starting with every item of `copy_from` (a version of the same
/// milestone and kind) as carry-overs: the same slots, the same files, `carried_from` set.
/// Refused `carry_source_missing` when that version is not one of this milestone's.
#[allow(clippy::too_many_arguments)]
pub async fn create_from(
    conn: &mut PgConnection,
    project: ProjectId,
    milestone: MilestoneId,
    kind: VersionKind,
    label: Option<&str>,
    copy_from: Option<VersionId>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<VersionId>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    let m_kind: Option<String> =
        sqlx::query_scalar("select kind from app.milestones where id = $1 and project_id = $2")
            .bind(milestone.as_uuid())
            .bind(project.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let Some(m_kind) = m_kind else {
        return Ok(Outcome::NotFound);
    };
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if kind == VersionKind::Final && MilestoneKind::parse(&m_kind) != Some(MilestoneKind::Delivery)
    {
        return Ok(Outcome::Refused("not_delivery_milestone"));
    }
    let label = match clean(label, 80, "label_too_long") {
        Ok(l) => l,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    // The items to start with, read before anything is written.
    let carried: Vec<(Uuid, Uuid)> = match copy_from {
        None => Vec::new(),
        Some(source) => {
            let found: Option<String> = sqlx::query_scalar(
                "select kind from app.versions where id = $1 and project_id = $2 and milestone_id = $3",
            )
            .bind(source.as_uuid())
            .bind(project.as_uuid())
            .bind(milestone.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
            if found.as_deref() != Some(kind.key()) {
                return Ok(Outcome::Refused("carry_source_missing"));
            }
            sqlx::query_as(
                "select slot_id, file_id from app.version_items \
                 where version_id = $1 order by position",
            )
            .bind(source.as_uuid())
            .fetch_all(&mut *conn)
            .await?
        }
    };
    // max + 1 over every version of the milestone, soft-deleted ones included (they keep their
    // numbers: history), read by a definer function because row-level security hides deleted
    // versions. The project lock serialises two creates.
    let number: Option<i32> = sqlx::query_scalar("select app.next_version_number($1)")
        .bind(milestone.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
    let Some(number) = number else {
        return Ok(Outcome::NotFound);
    };
    let id = VersionId::new();
    sqlx::query(
        "insert into app.versions \
         (id, studio_id, project_id, milestone_id, kind, number, label, created_by, created_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(id.as_uuid())
    .bind(locked.studio.as_uuid())
    .bind(project.as_uuid())
    .bind(milestone.as_uuid())
    .bind(kind.key())
    .bind(number)
    .bind(&label)
    .bind(by.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    for (position, (slot, file)) in (0_i32..).zip(&carried) {
        sqlx::query(
            "insert into app.version_items \
             (id, studio_id, project_id, version_id, slot_id, file_id, position, carried_from_version_id) \
             values ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(VersionItemId::new().as_uuid())
        .bind(locked.studio.as_uuid())
        .bind(project.as_uuid())
        .bind(id.as_uuid())
        .bind(slot)
        .bind(file)
        .bind(position)
        .bind(copy_from.map(|v| v.as_uuid()))
        .execute(&mut *conn)
        .await?;
    }
    let mut after = json!({ "kind": kind, "number": number, "label": label });
    if let Some(source) = copy_from {
        after["copied_from"] = json!(source);
        after["items"] = item_list(conn, id).await?;
    }
    record(
        conn,
        audit_entry(
            by,
            "version.created",
            "version",
            id.as_uuid(),
            json!({
                "project": project,
                "milestone": milestone,
                "before": null,
                "after": after,
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(id))
}

/// Change the label and/or the note (`Some(None)` clears one).
#[allow(clippy::too_many_arguments)]
pub async fn update(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    label: Option<Option<&str>>,
    note: Option<Option<&str>>,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(v) = lock_version(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    if v.facts.project_archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    let new_label = match label {
        None => v.label.clone(),
        Some(l) => match clean(l, 80, "label_too_long") {
            Ok(l) => l,
            Err(code) => return Ok(Outcome::Refused(code)),
        },
    };
    let new_note = match note {
        None => v.note.clone(),
        Some(n) => match clean(n, 500, "note_too_long") {
            Ok(n) => n,
            Err(code) => return Ok(Outcome::Refused(code)),
        },
    };
    sqlx::query("update app.versions set label = $2, note = $3, updated_at = $4 where id = $1")
        .bind(id.as_uuid())
        .bind(&new_label)
        .bind(&new_note)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    record(
        conn,
        audit_entry(
            by,
            "version.updated",
            "version",
            id.as_uuid(),
            json!({
                "project": project,
                "milestone": v.milestone,
                "before": { "label": v.label, "note": v.note },
                "after": { "label": new_label, "note": new_note },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

/// Where an item's file comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRef {
    /// A file uploaded for this project (purpose matching the version's kind).
    Uploaded(FileId),
    /// The same slot's file in an earlier version of the milestone, without re-uploading.
    CarryFrom(VersionId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemInput {
    pub slot: SlotId,
    pub file: FileRef,
}

async fn item_list(conn: &mut PgConnection, id: VersionId) -> Result<Value, sqlx::Error> {
    let items: Vec<(Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
        "select slot_id, file_id, carried_from_version_id from app.version_items \
         where version_id = $1 order by position",
    )
    .bind(id.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(Value::Array(
        items
            .into_iter()
            .map(|(slot, file, carried)| json!({ "slot": slot, "file": file, "carried_from": carried }))
            .collect(),
    ))
}

/// Replace the version's items, in the given order. Only until the version is first shared or
/// released (`version_frozen`). Each slot must be one of the version's milestone
/// (`slot_not_found`) and appear once (`duplicate_slot`); an uploaded file must be a live file
/// of this project (`file_not_found`) whose purpose matches the version's kind
/// (`file_purpose_mismatch`) and that is uploaded, processing or ready (`file_not_attachable`); a carried
/// item needs the source version to hold that slot (`carry_source_missing`).
pub async fn set_items(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    items: &[ItemInput],
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(v) = lock_version(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    if let Err(code) = can_edit_items(&v.facts) {
        return Ok(Outcome::Refused(code));
    }
    let mut seen: Vec<SlotId> = Vec::with_capacity(items.len());
    let mut resolved: Vec<Resolved> = Vec::with_capacity(items.len());
    for item in items {
        if seen.contains(&item.slot) {
            return Ok(Outcome::Refused("duplicate_slot"));
        }
        seen.push(item.slot);
        match resolve_item(conn, project, id, &v, item).await? {
            Ok(r) => resolved.push(r),
            Err(code) => return Ok(Outcome::Refused(code)),
        }
    }
    if let Err(code) = write_items(conn, project, id, &v, &resolved, by, now).await? {
        return Ok(Outcome::Refused(code));
    }
    Ok(Outcome::Done(()))
}

/// Put one slot's item into the version, keeping every other item as it is. The uploader's
/// attach step and the carry-over control use this, so two people adding files to different
/// slots at once never overwrite each other (the read and the write happen under the version
/// lock, not in the browser). An item already in that slot is replaced in place; a new slot
/// goes last. The same rules and refusals as [`set_items`].
pub async fn put_item(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    item: ItemInput,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(v) = lock_version(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    if let Err(code) = can_edit_items(&v.facts) {
        return Ok(Outcome::Refused(code));
    }
    let new = match resolve_item(conn, project, id, &v, &item).await? {
        Ok(r) => r,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let mut current = current_items(conn, id).await?;
    match current.iter_mut().find(|r| r.0 == new.0) {
        Some(existing) if *existing == new => return Ok(Outcome::Done(())),
        Some(existing) => *existing = new,
        None => current.push(new),
    }
    if let Err(code) = write_items(conn, project, id, &v, &current, by, now).await? {
        return Ok(Outcome::Refused(code));
    }
    Ok(Outcome::Done(()))
}

/// Take one slot's item out of the version, keeping the others (until the first share,
/// `version_frozen`). Removing a slot the version does not hold changes nothing.
pub async fn remove_item(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    slot: SlotId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(v) = lock_version(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    // A slot of another milestone (or none at all) is "not found", not a quiet 200 (PERM-4).
    let slot_here: bool = sqlx::query_scalar(
        "select exists (select 1 from app.slots where id = $1 and milestone_id = $2)",
    )
    .bind(slot.as_uuid())
    .bind(v.milestone.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if !slot_here {
        return Ok(Outcome::NotFound);
    }
    if let Err(code) = can_edit_items(&v.facts) {
        return Ok(Outcome::Refused(code));
    }
    let mut current = current_items(conn, id).await?;
    let before = current.len();
    current.retain(|r| r.0 != slot);
    if current.len() == before {
        return Ok(Outcome::Done(()));
    }
    if let Err(code) = write_items(conn, project, id, &v, &current, by, now).await? {
        return Ok(Outcome::Refused(code));
    }
    Ok(Outcome::Done(()))
}

/// One item ready to write: the slot, the file and the version it was carried from.
type Resolved = (SlotId, Uuid, Option<Uuid>);

/// The version's items as they are now, in order.
async fn current_items(
    conn: &mut PgConnection,
    id: VersionId,
) -> Result<Vec<Resolved>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
        "select slot_id, file_id, carried_from_version_id from app.version_items \
         where version_id = $1 order by position",
    )
    .bind(id.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(slot, file, carried)| (SlotId(slot), file, carried))
        .collect())
}

/// Check one item against the version (a slot of its milestone; a live file of this project
/// with the right purpose, or a carry source holding that slot) and find its file.
async fn resolve_item(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    v: &Locked,
    item: &ItemInput,
) -> Result<Result<Resolved, &'static str>, sqlx::Error> {
    let slot_ok: bool = sqlx::query_scalar(
        "select exists (select 1 from app.slots where id = $1 and milestone_id = $2)",
    )
    .bind(item.slot.as_uuid())
    .bind(v.milestone.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if !slot_ok {
        return Ok(Err("slot_not_found"));
    }
    match item.file {
        FileRef::Uploaded(file) => {
            let found: Option<(String, String)> = sqlx::query_as(
                "select purpose, status from app.files where id = $1 and project_id = $2",
            )
            .bind(file.as_uuid())
            .bind(project.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
            let Some((purpose, status)) = found else {
                return Ok(Err("file_not_found"));
            };
            if purpose != v.kind.key() {
                return Ok(Err("file_purpose_mismatch"));
            }
            // Only a finished upload that is (or will be) playable: never one still uploading,
            // rejected, or failed or corrupt in processing (B-8).
            if !matches!(status.as_str(), "uploaded" | "processing" | "ready") {
                return Ok(Err("file_not_attachable"));
            }
            Ok(Ok((item.slot, file.as_uuid(), None)))
        }
        FileRef::CarryFrom(source) => {
            let file: Option<Uuid> = if source == id {
                None
            } else {
                sqlx::query_scalar(
                    "select vi.file_id from app.version_items vi \
                     join app.versions v on v.id = vi.version_id \
                     where vi.version_id = $1 and vi.slot_id = $2 \
                       and v.project_id = $3 and v.milestone_id = $4",
                )
                .bind(source.as_uuid())
                .bind(item.slot.as_uuid())
                .bind(project.as_uuid())
                .bind(v.milestone.as_uuid())
                .fetch_optional(&mut *conn)
                .await?
            };
            let Some(file) = file else {
                return Ok(Err("carry_source_missing"));
            };
            Ok(Ok((item.slot, file, Some(source.as_uuid()))))
        }
    }
}

/// Replace the version's items with `resolved` (in order) and audit before/after, under the
/// locks the caller holds.
async fn write_items(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    v: &Locked,
    resolved: &[Resolved],
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Result<(), &'static str>, sqlx::Error> {
    let before = item_list(conn, id).await?;
    // Keep the rows of unchanged items (comments hang on them, FK restrict); only the changed
    // or removed ones are deleted, and an item that has comments is never removed (PERM-1: this
    // used to be a 500). Items change only before the client ever had the version, so its
    // comments are the studio's own notes (a QC "needs work"): a new file for that slot keeps the
    // item's row and its notes, which stay on the file they were written on (`comments.file_id`).
    let existing: Vec<(Uuid, Uuid, Uuid, Option<Uuid>, bool)> = sqlx::query_as(
        "select vi.id, vi.slot_id, vi.file_id, vi.carried_from_version_id, \
                exists (select 1 from app.comments c where c.version_item_id = vi.id) \
         from app.version_items vi where vi.version_id = $1",
    )
    .bind(id.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let is_kept = |slot: &Uuid, file: &Uuid, carried: &Option<Uuid>| {
        resolved
            .iter()
            .any(|r| r.0.as_uuid() == *slot && r.1 == *file && r.2 == *carried)
    };
    // The commented items that get a new file: (item, slot).
    let mut swapped: Vec<(Uuid, Uuid)> = Vec::new();
    for (item_id, slot, file, carried, has_comments) in &existing {
        if !*has_comments || is_kept(slot, file, carried) {
            continue;
        }
        if resolved.iter().any(|r| r.0.as_uuid() == *slot) {
            swapped.push((*item_id, *slot));
        } else {
            return Ok(Err("item_has_comments"));
        }
    }
    for (item_id, slot, file, carried, _) in &existing {
        if !is_kept(slot, file, carried) && !swapped.iter().any(|s| s.0 == *item_id) {
            sqlx::query("delete from app.version_items where id = $1")
                .bind(item_id)
                .execute(&mut *conn)
                .await?;
        }
    }
    for (position, (slot, file, carried)) in (0_i32..).zip(resolved) {
        let kept = existing
            .iter()
            .find(|e| e.1 == slot.as_uuid() && e.2 == *file && e.3 == *carried);
        if let Some((item_id, ..)) = kept {
            sqlx::query(
                "update app.version_items set position = $2 where id = $1 and position <> $2",
            )
            .bind(item_id)
            .bind(position)
            .execute(&mut *conn)
            .await?;
            continue;
        }
        if let Some((item_id, _)) = swapped.iter().find(|s| s.1 == slot.as_uuid()) {
            sqlx::query(
                "update app.version_items set file_id = $2, carried_from_version_id = $3, \
                 position = $4 where id = $1",
            )
            .bind(item_id)
            .bind(file)
            .bind(carried)
            .bind(position)
            .execute(&mut *conn)
            .await?;
            continue;
        }
        sqlx::query(
            "insert into app.version_items \
             (id, studio_id, project_id, version_id, slot_id, file_id, position, carried_from_version_id) \
             values ($1, app.current_studio_id(), $2, $3, $4, $5, $6, $7)",
        )
        .bind(VersionItemId::new().as_uuid())
        .bind(project.as_uuid())
        .bind(id.as_uuid())
        .bind(slot.as_uuid())
        .bind(file)
        .bind(position)
        .bind(carried)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query("update app.versions set updated_at = $2 where id = $1")
        .bind(id.as_uuid())
        .bind(now)
        .execute(&mut *conn)
        .await?;
    let after = item_list(conn, id).await?;
    record(
        conn,
        audit_entry(
            by,
            "version.updated",
            "version",
            id.as_uuid(),
            json!({
                "project": project,
                "milestone": v.milestone,
                "before": { "items": before },
                "after": { "items": after },
            }),
            now,
        ),
    )
    .await?;
    Ok(Ok(()))
}

/// Soft-delete a version that was never shared or released (`version_shared`).
pub async fn delete(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(v) = lock_version(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    if let Err(code) = can_delete(&v.facts) {
        return Ok(Outcome::Refused(code));
    }
    let items = item_list(conn, id).await?;
    let deleted: bool = sqlx::query_scalar("select app.soft_delete_version($1, $2)")
        .bind(id.as_uuid())
        .bind(now)
        .fetch_one(&mut *conn)
        .await?;
    if !deleted {
        return Ok(Outcome::NotFound);
    }
    record(
        conn,
        audit_entry(
            by,
            "version.deleted",
            "version",
            id.as_uuid(),
            json!({
                "project": project,
                "milestone": v.milestone,
                "before": {
                    "kind": v.kind, "number": v.number, "label": v.label, "items": items,
                    "deleted": false,
                },
                "after": { "deleted": true },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

/// The milestone's next client number: max + 1 under the project lock. Versions that hold one
/// are never deleted, so every one is visible here.
pub async fn next_client_number(
    conn: &mut PgConnection,
    milestone: MilestoneId,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar(
        "select coalesce(max(client_number), 0) + 1 from app.versions where milestone_id = $1",
    )
    .bind(milestone.as_uuid())
    .fetch_one(conn)
    .await
}

/// Whether a file is still on its way to the version (critique M2), from any browser. Asked under
/// the project lock, which the end of an upload takes too: either the file is in the version by
/// now, or the share is refused.
async fn upload_unfinished(
    conn: &mut PgConnection,
    id: VersionId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    Ok(!crate::uploads::unfinished_for(conn, &[id.as_uuid()], now)
        .await?
        .is_empty())
}

/// What a share that passed every check writes.
struct ReadyToShare {
    client_number: i32,
    /// The version the client has now, when they have unsent comments on it that this share
    /// discards (only with `discard_drafts`).
    drafts_on: Option<Uuid>,
}

/// Every check of a share, in one place for the press and for the moment it is carried out: reads
/// only, under the locks of [`lock_version`]. `Err` is the API code.
async fn ready_to_share(
    conn: &mut PgConnection,
    v: &Locked,
    id: VersionId,
    discard_drafts: bool,
    now: DateTime<Utc>,
) -> Result<Result<ReadyToShare, &'static str>, sqlx::Error> {
    if let Err(code) = can_share(&v.facts) {
        return Ok(Err(code));
    }
    if upload_unfinished(conn, id, now).await? {
        return Ok(Err("upload_unfinished"));
    }
    // D19: no new share on a review milestone whose review is Done until a Lead reopens it.
    let m_status: String = sqlx::query_scalar("select status from app.milestones where id = $1")
        .bind(v.milestone.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
    if v.facts.milestone_kind == MilestoneKind::Review && m_status == WorkStatus::Done.as_str() {
        return Ok(Err("review_approved"));
    }
    let client_number = match v.client_number {
        Some(n) => n,
        None => next_client_number(conn, v.milestone).await?,
    };
    // RACE-3: the version the client has now stops being current with this share.
    let current: Option<Uuid> = sqlx::query_scalar(
        "select id from app.versions where milestone_id = $1 and id <> $2 and kind = 'review' \
           and visibility = 'shared' and deleted_at is null order by client_number desc limit 1",
    )
    .bind(v.milestone.as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let mut drafts_on = None;
    if let Some(current) = current {
        let superseded: bool = sqlx::query_scalar(
            "select client_number < $2 and app.client_has_drafts(id) from app.versions where id = $1",
        )
        .bind(current)
        .bind(client_number)
        .fetch_one(&mut *conn)
        .await?;
        if superseded && !discard_drafts {
            return Ok(Err("client_drafting"));
        }
        drafts_on = superseded.then_some(current);
    }
    Ok(Ok(ReadyToShare {
        client_number,
        drafts_on,
    }))
}

/// The checks of [`share_with`] without sharing (`share_queue::ask`): takes its locks, writes
/// nothing, answers the version's milestone.
pub(crate) async fn check_share(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    discard_drafts: bool,
    now: DateTime<Utc>,
) -> Result<Outcome<MilestoneId>, sqlx::Error> {
    let Some(v) = lock_version(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    Ok(
        match ready_to_share(conn, &v, id, discard_drafts, now).await? {
            Ok(_) => Outcome::Done(v.milestone),
            Err(code) => Outcome::Refused(code),
        },
    )
}

/// Share a review version with the client; answers its client number (assigned at the first
/// share and kept for good).
pub async fn share(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<i32>, sqlx::Error> {
    share_with(conn, project, id, false, by, now).await
}

/// [`share`], with `discard_drafts` when the Lead confirmed that the client's unsent comments
/// on the version they have now are discarded (RACE-3): without it, sharing a newer version
/// while the client has unsent drafts or checks on another shared version of the milestone is
/// refused with `client_drafting` (those drafts could never be sent once this one is current).
pub async fn share_with(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    discard_drafts: bool,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<i32>, sqlx::Error> {
    let Some(v) = lock_version(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    // RACE-1: the time is taken after the lock, so it follows the commit order.
    let now = history::after_lock(conn, project, now).await?;
    let ready = match ready_to_share(conn, &v, id, discard_drafts, now).await? {
        Ok(ready) => ready,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let client_number = ready.client_number;
    let mut discarded = 0i32;
    if let Some(current) = ready.drafts_on {
        discarded = sqlx::query_scalar("select app.discard_client_drafts($1, $2)")
            .bind(current)
            .bind(now)
            .fetch_one(&mut *conn)
            .await?;
    }
    sqlx::query(
        "update app.versions set visibility = 'shared', ever_shared = true, client_number = $2, \
                shared_at = $3, shared_by = $4, updated_at = $3 where id = $1",
    )
    .bind(id.as_uuid())
    .bind(client_number)
    .bind(now)
    .bind(by.as_uuid())
    .execute(&mut *conn)
    .await?;
    // D20: the review opens at the first share, with the client's feedback due on
    // max(milestone due, next working day after the share day); a re-share keeps both.
    let due = feedback_due_at(conn, v.milestone, now).await?;
    sqlx::query(
        "update app.versions set review_opened_at = coalesce(review_opened_at, $2), \
                feedback_due_on = coalesce(feedback_due_on, $3) where id = $1",
    )
    .bind(id.as_uuid())
    .bind(now)
    .bind(due)
    .execute(&mut *conn)
    .await?;
    // D15 (Plan 4 Slice B): the "addressed in" ticks reach the client with the share.
    crate::addresses::apply_on_share(conn, id, now).await?;
    record(
        conn,
        audit_entry(
            by,
            "version.shared",
            "version",
            id.as_uuid(),
            json!({
                "project": project,
                "milestone": v.milestone,
                "before": { "visibility": v.visibility, "client_number": v.client_number },
                "after": { "visibility": "shared", "client_number": client_number },
                "client_drafts_discarded": discarded,
            }),
            now,
        ),
    )
    .await?;
    // D18, last in the lock order: the first share starts the review milestone. A version
    // whose every item is already approved (carried over after a reopen) completes it at once.
    apply_review_status(conn, v.milestone, ReviewEvent::Shared, by, now).await?;
    if all_items_approved(conn, v.milestone).await? {
        apply_review_status(conn, v.milestone, ReviewEvent::Completed, by, now).await?;
    }
    Ok(Outcome::Done(client_number))
}

/// The day the client's feedback is due when the version is shared at `at` (D20): the milestone's
/// day, or the next working day after the share day when that is later.
async fn feedback_due_at(
    conn: &mut PgConnection,
    milestone: MilestoneId,
    at: DateTime<Utc>,
) -> Result<chrono::NaiveDate, sqlx::Error> {
    let m_due: chrono::NaiveDate = sqlx::query_scalar(
        "select coalesce(agreed_date, planned_end) from app.milestones where id = $1",
    )
    .bind(milestone.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    let calendar = crate::calendar::get(conn).await?;
    let holidays: Vec<chrono::NaiveDate> = calendar.holidays.iter().map(|(d, _)| *d).collect();
    Ok(feedback_due(m_due, today_ist(at), |d| {
        is_working_day(d, &calendar.weekdays, &holidays)
    }))
}

/// What the share dialog says before the press: the day the client's feedback would be due if the
/// share were carried out at `at` (a due day kept by an earlier share wins, as in `share_with`).
pub async fn feedback_due_if_shared(
    conn: &mut PgConnection,
    id: VersionId,
    at: DateTime<Utc>,
) -> Result<Option<chrono::NaiveDate>, sqlx::Error> {
    let kept: Option<(Option<chrono::NaiveDate>, Uuid)> =
        sqlx::query_as("select feedback_due_on, milestone_id from app.versions where id = $1")
            .bind(id.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let Some((kept, milestone)) = kept else {
        return Ok(None);
    };
    match kept {
        Some(day) => Ok(Some(day)),
        None => Ok(Some(
            feedback_due_at(conn, MilestoneId(milestone), at).await?,
        )),
    }
}

/// Take a shared version back from the client. It stays frozen and keeps its client number.
pub async fn unshare(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(v) = lock_version(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    if let Err(code) = can_unshare(&v.facts) {
        return Ok(Outcome::Refused(code));
    }
    // D24: once the client has answered in any way (one bit, no count or content), or while
    // the studio holds logged feedback on it, the version stays with the client.
    let (started, logged): (bool, bool) = sqlx::query_as(
        "select app.client_review_started($1), \
                exists (select 1 from app.comments where version_id = $1 \
                        and status = 'logged' and deleted_at is null)",
    )
    .bind(id.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if started {
        return Ok(Outcome::Refused("client_reviewing"));
    }
    if logged {
        return Ok(Outcome::Refused("logged_feedback_pending"));
    }
    sqlx::query(
        // SPEC-7: the review is no longer open; a later share opens it afresh (a new due day).
        "update app.versions set visibility = 'internal', unshared_at = $2, updated_at = $2, \
                review_opened_at = null, feedback_due_on = null \
         where id = $1",
    )
    .bind(id.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    record(
        conn,
        audit_entry(
            by,
            "version.unshared",
            "version",
            id.as_uuid(),
            json!({
                "project": project,
                "milestone": v.milestone,
                "before": { "visibility": v.visibility },
                "after": { "visibility": "internal" },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

/// Whether `user` is a freelancer now (a studio person in the caller's view).
pub(crate) async fn is_freelancer(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.studio_memberships                         where user_id = $1 and is_freelancer)",
    )
    .bind(user.as_uuid())
    .fetch_one(conn)
    .await
}

/// Release a final version's masters to the client. It gets a client number like a share does
/// (clients never see studio numbers) and is frozen from then on. A withdrawn final may be
/// released again (D11): it keeps its client number and the withdrawal columns are cleared.
/// Appends `finals_released` to the project history; the audit entry carries
/// `rerelease: true` after a withdrawal. `NotFound` for a freelancer, whatever their role holds:
/// they hand nothing to a client, as with a share.
pub async fn release(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(v) = lock_version(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    if is_freelancer(conn, by).await? {
        return Ok(Outcome::NotFound);
    }
    // RACE-1: the time is taken after the lock, so it follows the commit order.
    let now = history::after_lock(conn, project, now).await?;
    if let Err(code) = can_release(&v.facts) {
        return Ok(Outcome::Refused(code));
    }
    if upload_unfinished(conn, id, now).await? {
        return Ok(Outcome::Refused("upload_unfinished"));
    }
    // D23: only after approval of the final review (given or recorded); no override.
    let (facts, _) = crate::review_state::release_facts(conn, project, v.milestone).await?;
    if let Err(code) = release_gate(&facts) {
        return Ok(Outcome::Refused(code));
    }
    // B2-7: releasing delivers the project, which needs a plan the client confirmed once.
    if !crate::plans::ever_confirmed(conn, project).await? {
        return Ok(Outcome::Refused("plan_not_confirmed"));
    }
    let rerelease = v.facts.withdrawn;
    let client_number = match v.client_number {
        Some(n) => n,
        None => next_client_number(conn, v.milestone).await?,
    };
    sqlx::query(
        "update app.versions set released_at = $2, released_by = $3, client_number = $4, \
                withdrawn_at = null, withdrawn_by = null, withdraw_reason = null, \
                updated_at = $2 where id = $1",
    )
    .bind(id.as_uuid())
    .bind(now)
    .bind(by.as_uuid())
    .bind(client_number)
    .execute(&mut *conn)
    .await?;
    finals_history(
        conn,
        project,
        id,
        HistoryKind::FinalsReleased,
        json!({ "client_number": client_number, "label": v.label }),
        by,
        now,
    )
    .await?;
    let mut data = json!({
        "project": project,
        "milestone": v.milestone,
        "before": { "released": false, "client_number": v.client_number },
        "after": { "released": true, "client_number": client_number },
    });
    if rerelease {
        data["rerelease"] = json!(true);
    }
    record(
        conn,
        audit_entry(by, "version.released", "version", id.as_uuid(), data, now),
    )
    .await?;
    // D23: the release finishes the Delivery milestone (last in the lock order).
    delivery_status(
        conn,
        project,
        v.milestone,
        WorkStatus::Done,
        "release",
        by,
        now,
    )
    .await?;
    Ok(Outcome::Done(()))
}

/// Withdraw a released final from the client (D11). The client no longer sees the version or
/// its masters (row-level security hides unreleased finals); the version stays frozen and
/// undeletable (`ever_released`) and keeps its client number. The trimmed `reason` is shown to
/// the client. Allowed on archived projects. Appends `finals_withdrawn` to the history.
pub async fn withdraw(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    reason: &str,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    allow_archived_writes(conn).await?;
    let Some(v) = lock_version(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    // RACE-1: the time is taken after the lock, so it follows the commit order.
    let now = history::after_lock(conn, project, now).await?;
    if let Err(code) = can_withdraw(&v.facts) {
        return Ok(Outcome::Refused(code));
    }
    let reason = match validate_withdraw_reason(reason) {
        Ok(r) => r,
        Err(code) => return Ok(Outcome::Refused(code)),
    };
    let released_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "update app.versions v set released_at = null, released_by = null, withdrawn_at = $2, \
                withdrawn_by = $3, withdraw_reason = $4, updated_at = $2 \
         from (select released_at from app.versions where id = $1) old \
         where v.id = $1 returning old.released_at",
    )
    .bind(id.as_uuid())
    .bind(now)
    .bind(by.as_uuid())
    .bind(&reason)
    .fetch_one(&mut *conn)
    .await?;
    finals_history(
        conn,
        project,
        id,
        HistoryKind::FinalsWithdrawn,
        json!({ "client_number": v.client_number, "label": v.label, "reason": reason }),
        by,
        now,
    )
    .await?;
    record(
        conn,
        audit_entry(
            by,
            "version.withdrawn",
            "version",
            id.as_uuid(),
            json!({
                "project": project,
                "milestone": v.milestone,
                "client_number": v.client_number,
                "before": { "released_at": released_at },
                "after": { "withdrawn": true, "reason": reason },
            }),
            now,
        ),
    )
    .await?;
    // D23: a withdrawal reopens a finished delivery (and clears `delivered_at`), unless another
    // final of the milestone is still released.
    let still_released: bool = sqlx::query_scalar(
        "select exists (select 1 from app.versions where milestone_id = $1 and id <> $2 \
                        and kind = 'final' and released_at is not null and deleted_at is null)",
    )
    .bind(v.milestone.as_uuid())
    .bind(id.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if !still_released {
        delivery_status(
            conn,
            project,
            v.milestone,
            WorkStatus::InProgress,
            "withdraw",
            by,
            now,
        )
        .await?;
    }
    Ok(Outcome::Done(()))
}

/// Move the Delivery milestone of a release (`Done`) or a withdrawal (`InProgress`, only from
/// Done) and audit it (`milestone.status`, `data.by` = the cause). `milestones::write_status`
/// stamps or clears `projects.delivered_at` with it.
async fn delivery_status(
    conn: &mut PgConnection,
    project: ProjectId,
    milestone: MilestoneId,
    to: WorkStatus,
    cause: &'static str,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let before: Option<String> =
        sqlx::query_scalar("select status from app.milestones where id = $1 and kind = 'delivery'")
            .bind(milestone.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let Some(before) = before else {
        return Ok(());
    };
    if to == WorkStatus::InProgress && before != WorkStatus::Done.as_str() {
        return Ok(());
    }
    if !crate::milestones::write_status(conn, milestone, to, now).await? {
        return Ok(());
    }
    record(
        conn,
        audit_entry(
            by,
            "milestone.status",
            "milestone",
            milestone.as_uuid(),
            json!({
                "project": project,
                "by": cause,
                "before": { "status": before },
                "after": { "status": to.as_str() },
            }),
            now,
        ),
    )
    .await?;
    Ok(())
}

/// A studio event about a final in the client-safe history (D10), dated the IST day of `now`.
async fn finals_history(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    kind: HistoryKind,
    facts: Value,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    history::append(
        conn,
        project,
        &NewHistory {
            kind,
            actor_side: Side::Studio,
            actor: by,
            on_behalf: None,
            subject: id.as_uuid(),
            happened_on: today_ist(now),
            facts,
        },
        now,
    )
    .await?;
    Ok(())
}

/// Follow the project's watermark setting (`inherit`) or switch it off for this version.
pub async fn set_watermark(
    conn: &mut PgConnection,
    project: ProjectId,
    id: VersionId,
    mode: WatermarkMode,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(v) = lock_version(conn, project, id).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    if v.facts.project_archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if v.watermark_mode == mode {
        return Ok(Outcome::Done(()));
    }
    sqlx::query("update app.versions set watermark_mode = $2, updated_at = $3 where id = $1")
        .bind(id.as_uuid())
        .bind(mode.key())
        .bind(now)
        .execute(&mut *conn)
        .await?;
    record(
        conn,
        audit_entry(
            by,
            "watermark.changed",
            "version",
            id.as_uuid(),
            json!({
                "project": project,
                "milestone": v.milestone,
                "before": { "watermark_mode": v.watermark_mode },
                "after": { "watermark_mode": mode },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}

/// Switch the project's watermark on or off (it is on by default).
pub async fn set_project_watermark(
    conn: &mut PgConnection,
    project: ProjectId,
    enabled: bool,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<Outcome<()>, sqlx::Error> {
    let Some(locked) = lock_media_project(conn, project).await? else {
        return Ok(Outcome::NotFound);
    };
    let now = crate::history::after_lock(conn, project, now).await?;
    if locked.archived {
        return Ok(Outcome::Refused("project_archived"));
    }
    if locked.watermark_enabled == enabled {
        return Ok(Outcome::Done(()));
    }
    sqlx::query("update app.projects set watermark_enabled = $2, updated_at = $3 where id = $1")
        .bind(project.as_uuid())
        .bind(enabled)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    record(
        conn,
        audit_entry(
            by,
            "watermark.changed",
            "project",
            project.as_uuid(),
            json!({
                "project": project,
                "before": { "watermark_enabled": locked.watermark_enabled },
                "after": { "watermark_enabled": enabled },
            }),
            now,
        ),
    )
    .await?;
    Ok(Outcome::Done(()))
}
