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

/// Insert the record of a decision about `subject` (the snapshot or request id, generated in
/// Rust when the subject is new). Studio context only (row-level security).
pub async fn insert(
    conn: &mut PgConnection,
    project: ProjectId,
    kind: SubjectKind,
    subject: Uuid,
    a: &Agreement,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<OnBehalfId, sqlx::Error> {
    let id: Uuid = sqlx::query_scalar(
        "insert into app.on_behalf_records \
         (studio_id, project_id, subject_kind, subject_id, via, agreed_on, note, recorded_by, recorded_at) \
         select p.studio_id, p.id, $2, $3, $4, $5, $6, $7, $8 from app.projects p where p.id = $1 \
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
