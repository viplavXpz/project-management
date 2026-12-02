//! What sharing a version would tell the client (UX redesign S1): read before the share, writes
//! nothing. Which files are the same as in the version the client has now; the comments it may
//! address are `addresses::candidates`.

use domain::ids::{SlotId, VersionId, VersionItemId};
use sqlx::PgConnection;
use uuid::Uuid;

/// An item whose file the client already has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unchanged {
    pub item: VersionItemId,
    pub slot: SlotId,
    pub slot_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    pub version: VersionId,
    /// "Version N" as the client knows it.
    pub client_number: i32,
    pub unchanged: Vec<Unchanged>,
}

/// Compare `version` with the milestone's current shared review version (the one the client has
/// now); `None` when there is no other one. Same slot, same file is unchanged.
pub async fn compare(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<Option<Compared>, sqlx::Error> {
    let current: Option<(Uuid, i32)> = sqlx::query_as(
        "select p.id, p.client_number from app.versions v \
         join app.versions p on p.milestone_id = v.milestone_id and p.id <> v.id \
         where v.id = $1 and p.kind = 'review' and p.visibility = 'shared' \
           and p.deleted_at is null and p.client_number is not null \
         order by p.client_number desc limit 1",
    )
    .bind(version.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((current, client_number)) = current else {
        return Ok(None);
    };
    let rows: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "select vi.id, vi.slot_id, s.name from app.version_items vi \
         join app.slots s on s.id = vi.slot_id \
         join app.version_items o on o.version_id = $2 and o.slot_id = vi.slot_id \
          and o.file_id = vi.file_id \
         where vi.version_id = $1 order by vi.position, vi.id",
    )
    .bind(version.as_uuid())
    .bind(current)
    .fetch_all(conn)
    .await?;
    Ok(Some(Compared {
        version: VersionId(current),
        client_number,
        unchanged: rows
            .into_iter()
            .map(|(i, s, slot_name)| Unchanged {
                item: VersionItemId(i),
                slot: SlotId(s),
                slot_name,
            })
            .collect(),
    }))
}
