//! Recordings of calls: copied from the provider into our storage, played from there, deleted
//! after the retention period (design §8.1). An attachment of kind `recording` whose `ref_id` is
//! the call.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::{SalesCallId, SalesPersonId};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::sales::attachments::{
    self, ATTACHMENT_COLS, AttachmentKind, AttachmentRow, NewAttachment,
};
use crate::sales::calls::CallRow;

/// The call's recording, when visible.
pub async fn of_call(
    conn: &mut PgConnection,
    call: SalesCallId,
) -> Result<Option<AttachmentRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {ATTACHMENT_COLS} from app.sales_attachments \
         where kind = 'recording' and ref_id = $1 order by created_at limit 1"
    ))
    .bind(call.as_uuid())
    .fetch_optional(conn)
    .await
}

/// Add the call's recording (dated by the clock); `object_key` of the result is where the
/// bytes go.
pub async fn add(
    conn: &mut PgConnection,
    studio: StudioId,
    call: &CallRow,
    file_name: &str,
    content_type: &str,
    bytes: i64,
    now: DateTime<Utc>,
) -> Result<AttachmentRow, sqlx::Error> {
    let row = attachments::create(
        conn,
        &NewAttachment {
            studio,
            kind: AttachmentKind::Recording,
            file_name: file_name.into(),
            content_type: content_type.into(),
            bytes,
            person: call.person_id.map(SalesPersonId),
            ref_id: Some(call.id),
            created_by: call.rep_id.map(UserId),
        },
    )
    .await?;
    sqlx::query_as(&format!(
        "update app.sales_attachments set created_at = $2 where id = $1 returning {ATTACHMENT_COLS}"
    ))
    .bind(row.id)
    .bind(now)
    .fetch_one(conn)
    .await
}

/// Recordings older than `cutoff`, oldest first (at most `limit`).
pub async fn older_than(
    conn: &mut PgConnection,
    studio: StudioId,
    cutoff: DateTime<Utc>,
    limit: i64,
) -> Result<Vec<AttachmentRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {ATTACHMENT_COLS} from app.sales_attachments \
         where studio_id = $1 and kind = 'recording' and created_at < $2 \
         order by created_at limit $3"
    ))
    .bind(studio.as_uuid())
    .bind(cutoff)
    .bind(limit)
    .fetch_all(conn)
    .await
}

/// Forget a recording whose object is deleted; its call says "purged".
pub async fn remove(
    conn: &mut PgConnection,
    studio: StudioId,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let call: Option<Option<Uuid>> =
        sqlx::query_scalar("delete from app.sales_attachments where id = $1 returning ref_id")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    if let Some(Some(call)) = call {
        super::set_recording(conn, SalesCallId(call), studio, "purged", now).await?;
    }
    Ok(())
}
