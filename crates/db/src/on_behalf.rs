//! The on-behalf record (Plan 3B D1–D3): how and when the client agreed a decision outside the
//! portal, recorded by a studio user. One immutable row per decision; the decision row links it
//! through `on_behalf_id`, and the database refuses a studio-side client decision without one
//! (migration 0021, `app.guard_client_decision`).
//!
//! The caller validates the agreement (`domain::on_behalf::validate_agreement`), holds the
//! project lock, and inserts the record **before** the decision row it links.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{OnBehalfId, ProjectId, UserId};
use domain::on_behalf::{Agreement, Channel, SubjectKind};
use sqlx::PgConnection;
use uuid::Uuid;

/// A stored record. Studio code only: `recorded_by` never reaches a client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnBehalfRow {
    pub id: OnBehalfId,
    pub subject_kind: SubjectKind,
    pub subject_id: Uuid,
    pub via: Channel,
    pub agreed_on: NaiveDate,
    pub note: String,
    pub recorded_by: UserId,
    pub recorded_at: DateTime<Utc>,
}

type RawRow = (
    Uuid,
    String,
    Uuid,
    String,
    NaiveDate,
    String,
    Uuid,
    DateTime<Utc>,
);

pub(crate) const RECORD_COLUMNS: &str =
    "id, subject_kind, subject_id, via, agreed_on, note, recorded_by, recorded_at";

pub(crate) fn from_raw(r: RawRow) -> Result<OnBehalfRow, sqlx::Error> {
    let (id, kind, subject_id, via, agreed_on, note, recorded_by, recorded_at) = r;
    Ok(OnBehalfRow {
        id: OnBehalfId(id),
        subject_kind: SubjectKind::parse(&kind).ok_or_else(|| decode("subject_kind", &kind))?,
        subject_id,
        via: Channel::parse(&via).ok_or_else(|| decode("via", &via))?,
        agreed_on,
        note,
        recorded_by: UserId(recorded_by),
        recorded_at,
    })
}

fn decode(column: &str, value: &str) -> sqlx::Error {
    sqlx::Error::ColumnDecode {
        index: column.to_string(),
        source: format!("unknown value {value:?}").into(),
    }
}

/// The unique constraint that keeps one record per decision. A second record for the same
/// subject violates it; the API answers `409 already_recorded` (gate S-2).
pub const ONE_PER_SUBJECT: &str = "on_behalf_records_one_per_subject";

/// Whether `e` is the unique violation of a second record for one decision.
pub fn is_duplicate_record(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .is_some_and(|d| d.is_unique_violation() && d.constraint() == Some(ONE_PER_SUBJECT))
}

/// Insert the record of a decision about `subject` (the snapshot or request id). Studio context
/// only, and only while the subject is undecided: a sent snapshot or a pending request of the
/// project (row-level security, gate S-2), so the subject is written first.
pub async fn insert(
    conn: &mut PgConnection,
    project: ProjectId,
    kind: SubjectKind,
    subject: Uuid,
    a: &Agreement,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<OnBehalfId, sqlx::Error> {
    insert_with_id(conn, OnBehalfId::new(), project, kind, subject, a, by, now).await
}

/// [`insert`] with an id chosen by the caller (when an audit entry written before the record
/// must name it).
#[allow(clippy::too_many_arguments)]
pub async fn insert_with_id(
    conn: &mut PgConnection,
    id: OnBehalfId,
    project: ProjectId,
    kind: SubjectKind,
    subject: Uuid,
    a: &Agreement,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<OnBehalfId, sqlx::Error> {
    let id: Uuid = sqlx::query_scalar(
        "insert into app.on_behalf_records \
         (id, studio_id, project_id, subject_kind, subject_id, via, agreed_on, note, recorded_by, recorded_at) \
         select $9, p.studio_id, p.id, $2, $3, $4, $5, $6, $7, $8 from app.projects p where p.id = $1 \
         returning id",
    )
    .bind(project.as_uuid())
    .bind(kind.as_str())
    .bind(subject)
    .bind(a.via.as_str())
    .bind(a.agreed_on)
    .bind(&a.note)
    .bind(by.as_uuid())
    .bind(now)
    .bind(id.as_uuid())
    .fetch_one(conn)
    .await?;
    Ok(OnBehalfId(id))
}

/// A record the caller can see (row-level security decides).
pub async fn get(
    conn: &mut PgConnection,
    id: OnBehalfId,
) -> Result<Option<OnBehalfRow>, sqlx::Error> {
    let row: Option<RawRow> = sqlx::query_as(&format!(
        "select {RECORD_COLUMNS} from app.on_behalf_records where id = $1"
    ))
    .bind(id.as_uuid())
    .fetch_optional(conn)
    .await?;
    row.map(from_raw).transpose()
}

/// [`get`] for several records at once (the ones the caller can see), by id.
pub async fn get_many(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<std::collections::HashMap<Uuid, OnBehalfRow>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let rows: Vec<RawRow> = sqlx::query_as(&format!(
        "select {RECORD_COLUMNS} from app.on_behalf_records where id = any($1)"
    ))
    .bind(ids)
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|r| from_raw(r).map(|o| (o.id.as_uuid(), o)))
        .collect()
}

/// The IST day the project was created (the earliest day an agreement may carry), if the
/// caller can see the project.
pub async fn project_created_ist(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<NaiveDate>, sqlx::Error> {
    sqlx::query_scalar(
        "select (created_at at time zone 'Asia/Kolkata')::date from app.projects where id = $1",
    )
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await
}

/// The record as audit entries carry it: `data.on_behalf = {id, via, agreed_on, note}`.
pub fn audit_value(id: OnBehalfId, a: &Agreement) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "via": a.via.as_str(),
        "agreed_on": a.agreed_on,
        "note": a.note,
    })
}

/// How many on-behalf records `user` wrote after `since`, across every project of their
/// studio (Plan 8 H4, D7: the record limit). Only the caller's own count: for any other user
/// it is 0 (`app.on_behalf_recorded_since`, a definer function, so a project the recorder no
/// longer sees still counts).
pub async fn recorded_since(
    conn: &mut PgConnection,
    user: UserId,
    since: DateTime<Utc>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("select app.on_behalf_recorded_since($1, $2)")
        .bind(user.as_uuid())
        .bind(since)
        .fetch_one(conn)
        .await
}
