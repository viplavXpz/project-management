//! The person's timeline (contract C4).

use chrono::{DateTime, Utc};
use domain::ids::StudioId;
use domain::sales::ids::SalesPersonId;
use domain::sales::timeline::NewEntry;
use sqlx::PgConnection;
use uuid::Uuid;

/// One `app.sales_timeline` row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct EntryRow {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub person_id: Uuid,
    pub at: DateTime<Utc>,
    pub actor_id: Option<Uuid>,
    pub kind: String,
    pub summary: String,
    pub data: serde_json::Value,
    pub ref_id: Option<Uuid>,
    pub twenty_id: Option<String>,
    pub created_at: DateTime<Utc>,
    /// Edited by its author (CRM feedback, 14 Dec).
    pub edited_at: Option<DateTime<Utc>>,
}

pub const ENTRY_COLS: &str = "id, studio_id, person_id, at, actor_id, kind, summary, data, ref_id, \
     twenty_id, created_at, edited_at";

/// Add an entry; also moves the person's `last_activity_at` forward to `e.at`.
pub async fn add(
    conn: &mut PgConnection,
    studio: StudioId,
    e: &NewEntry,
) -> Result<Uuid, sqlx::Error> {
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data, ref_id) \
         values ($1, $2, $3, $4, $5, $6, $7, $8) returning id",
    )
    .bind(studio.as_uuid())
    .bind(e.person.as_uuid())
    .bind(e.at)
    .bind(e.actor.map(|u| u.as_uuid()))
    .bind(e.kind.as_str())
    .bind(&e.summary)
    .bind(&e.data)
    .bind(e.ref_id)
    .fetch_one(&mut *conn)
    .await?;
    // A company, list or follow-up edited in a table cell is housekeeping, not activity with
    // the lead: it does not move "Last activity".
    // A next action set on its own is planning, not contact: it does not move it either.
    if !matches!(
        e.kind,
        domain::sales::timeline::EntryKind::Change | domain::sales::timeline::EntryKind::NextAction
    ) {
        sqlx::query(
            "update app.sales_people set last_activity_at = greatest(last_activity_at, $2) where id = $1",
        )
        .bind(e.person.as_uuid())
        .bind(e.at)
        .execute(conn)
        .await?;
    }
    Ok(id)
}

/// A page of the person's timeline, newest first, strictly before `before` when given.
pub async fn page(
    conn: &mut PgConnection,
    person: SalesPersonId,
    before: Option<DateTime<Utc>>,
    limit: i64,
) -> Result<Vec<EntryRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {ENTRY_COLS} from app.sales_timeline \
         where person_id = $1 and ($2::timestamptz is null or at < $2) \
         order by at desc, id desc limit $3"
    ))
    .bind(person.as_uuid())
    .bind(before)
    .bind(limit.clamp(1, 500))
    .fetch_all(conn)
    .await
}
