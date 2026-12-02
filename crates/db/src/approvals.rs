//! Approval reads (Plan 4 Slice B; D17): which (slot, file) pairs of a version are approved,
//! by whom and whether the studio recorded it on the client's behalf. Approvals are written by
//! `rounds` (send, approve, record) and never updated or deleted.

use chrono::{DateTime, Utc};
use domain::ids::{
    ApprovalId, FileId, OnBehalfId, RoundId, SlotId, UserId, VersionId, VersionItemId,
};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::on_behalf::{self, OnBehalfRow};

/// One approved item of a version (an approval made on an earlier version carries over while
/// the file is unchanged).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRow {
    pub id: ApprovalId,
    pub item_id: VersionItemId,
    pub slot_id: SlotId,
    pub file_id: FileId,
    /// The version the approval was given on (an earlier one for a carried-over item).
    pub approved_on_version: VersionId,
    pub round_id: Option<RoundId>,
    pub approved_by: UserId,
    pub approved_at: DateTime<Utc>,
    pub on_behalf: Option<OnBehalfRow>,
}

type Raw = (
    Uuid,
    Uuid,
    Uuid,
    Uuid,
    Uuid,
    Option<Uuid>,
    Uuid,
    DateTime<Utc>,
    Option<Uuid>,
);

/// The approval that completed a version: the latest of its items.
pub async fn latest(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<Option<ApprovalRow>, sqlx::Error> {
    Ok(for_version(conn, version)
        .await?
        .into_iter()
        .max_by_key(|a| a.approved_at))
}

/// The approvals that cover the items of `version`, in item order, as the caller can see them.
pub async fn for_version(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<Vec<ApprovalRow>, sqlx::Error> {
    let rows: Vec<Raw> = sqlx::query_as(
        "select a.id, vi.id, a.slot_id, a.file_id, a.version_id, a.round_id, a.approved_by, \
                a.approved_at, a.on_behalf_id \
         from app.version_items vi \
         join app.approvals a on a.slot_id = vi.slot_id and a.file_id = vi.file_id \
         where vi.version_id = $1 order by vi.position, vi.id",
    )
    .bind(version.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for (id, item, slot, file, on_version, round, by, at, record_id) in rows {
        let on_behalf = match record_id {
            Some(r) => on_behalf::get(conn, OnBehalfId(r)).await?,
            None => None,
        };
        out.push(ApprovalRow {
            id: ApprovalId(id),
            item_id: VersionItemId(item),
            slot_id: SlotId(slot),
            file_id: FileId(file),
            approved_on_version: VersionId(on_version),
            round_id: round.map(RoundId),
            approved_by: UserId(by),
            approved_at: at,
            on_behalf,
        });
    }
    Ok(out)
}
