//! Final delivery (D8): final versions on the Delivery milestone hold the masters. Studio users
//! see every final version; clients only released ones, with the slot name, kind and size of
//! each master and never its original file name (D20). Release itself is `versions::release`;
//! the download link and its audit entry are the API's (`file.downloaded`).

use chrono::{DateTime, Utc};
use domain::ids::{FileId, ProjectId, SlotId, VersionId, VersionItemId};
use domain::media::MediaKind;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::versions::{VersionRow, list_studio as list_versions};

/// The project's final versions, studio view (with original names, statuses and sizes).
pub async fn list_studio(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<VersionRow>, sqlx::Error> {
    Ok(list_versions(conn, project, None, true)
        .await?
        .into_iter()
        .filter(|v| v.kind == domain::media::VersionKind::Final)
        .collect())
}

/// A released final as client users see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalClientRow {
    pub id: VersionId,
    pub client_number: i32,
    pub label: Option<String>,
    pub released_at: DateTime<Utc>,
    pub items: Vec<FinalItemClient>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinalItemClient {
    pub id: VersionItemId,
    pub slot_id: SlotId,
    pub slot_name: String,
    pub file_id: FileId,
    pub media_kind: MediaKind,
    pub size_bytes: i64,
}

type VersionRaw = (Uuid, Option<i32>, Option<String>, Option<DateTime<Utc>>);

/// Released finals of the project, by release.
pub async fn list_client(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<FinalClientRow>, sqlx::Error> {
    let versions: Vec<VersionRaw> = sqlx::query_as(
        "select id, client_number, label, released_at from app.versions \
         where project_id = $1 and kind = 'final' and released_at is not null \
         order by released_at, id",
    )
    .bind(project.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let mut out: Vec<FinalClientRow> = versions
        .into_iter()
        .filter_map(|(id, client_number, label, released_at)| {
            Some(FinalClientRow {
                id: VersionId(id),
                client_number: client_number?,
                label,
                released_at: released_at?,
                items: Vec::new(),
            })
        })
        .collect();
    let ids: Vec<Uuid> = out.iter().map(|v| v.id.as_uuid()).collect();
    let items: Vec<(Uuid, Uuid, Uuid, String, Uuid, String, i64)> = sqlx::query_as(
        "select vi.version_id, vi.id, vi.slot_id, s.name, f.id, f.media_kind, f.size_bytes \
         from app.version_items vi \
         join app.slots s on s.id = vi.slot_id \
         join app.files f on f.id = vi.file_id \
         where vi.version_id = any($1) order by vi.version_id, vi.position",
    )
    .bind(&ids)
    .fetch_all(conn)
    .await?;
    for (version, id, slot, slot_name, file, kind, size_bytes) in items {
        let Some(media_kind) = MediaKind::from_key(&kind) else {
            continue;
        };
        if let Some(v) = out.iter_mut().find(|v| v.id.as_uuid() == version) {
            v.items.push(FinalItemClient {
                id: VersionItemId(id),
                slot_id: SlotId(slot),
                slot_name,
                file_id: FileId(file),
                media_kind,
                size_bytes,
            });
        }
    }
    Ok(out)
}
