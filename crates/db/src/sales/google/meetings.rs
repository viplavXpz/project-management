//! Meetings booked on a rep's Google calendar (`app.sales_meetings`), visible through the person.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct MeetingRow {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub person_id: Uuid,
    pub rep_id: Uuid,
    pub at: DateTime<Utc>,
    pub minutes: i32,
    pub attendees: serde_json::Value,
    pub meet_url: Option<String>,
    pub calendar_event_id: Option<String>,
    pub state: String,
    pub created_at: DateTime<Utc>,
}

const COLS: &str = "id, studio_id, person_id, rep_id, at, minutes, attendees, meet_url, \
     calendar_event_id, state, created_at";

pub struct NewMeeting<'a> {
    pub studio: StudioId,
    pub person: SalesPersonId,
    pub rep: UserId,
    pub at: DateTime<Utc>,
    pub minutes: i32,
    pub attendees: &'a [String],
    pub meet_url: Option<&'a str>,
    pub calendar_event_id: Option<&'a str>,
    pub now: DateTime<Utc>,
}

pub async fn create(
    conn: &mut PgConnection,
    m: &NewMeeting<'_>,
) -> Result<MeetingRow, sqlx::Error> {
    sqlx::query_as(&format!(
        "insert into app.sales_meetings (studio_id, person_id, rep_id, at, minutes, attendees, \
           meet_url, calendar_event_id, state, created_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, 'booked', $9) returning {COLS}"
    ))
    .bind(m.studio.as_uuid())
    .bind(m.person.as_uuid())
    .bind(m.rep.as_uuid())
    .bind(m.at)
    .bind(m.minutes)
    .bind(serde_json::json!(m.attendees))
    .bind(m.meet_url)
    .bind(m.calendar_event_id)
    .bind(m.now)
    .fetch_one(conn)
    .await
}

pub async fn get(conn: &mut PgConnection, id: Uuid) -> Result<Option<MeetingRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_meetings where id = $1"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// A person's meetings, newest first.
pub async fn for_person(
    conn: &mut PgConnection,
    person: SalesPersonId,
    limit: i64,
) -> Result<Vec<MeetingRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_meetings where person_id = $1 order by at desc, id desc limit $2"
    ))
    .bind(person.as_uuid())
    .bind(limit.clamp(1, 100))
    .fetch_all(conn)
    .await
}

/// Booked meetings that have not started, soonest first (of the context's studio).
pub async fn upcoming(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<Vec<MeetingRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_meetings where state = 'booked' and at > $1 \
         order by at, id limit 2000"
    ))
    .bind(now)
    .fetch_all(conn)
    .await
}

/// The person's next booked meeting.
pub async fn next_booked(
    conn: &mut PgConnection,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<Option<MeetingRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_meetings \
         where person_id = $1 and state = 'booked' and at > $2 order by at, id limit 1"
    ))
    .bind(person.as_uuid())
    .bind(now)
    .fetch_optional(conn)
    .await
}

/// Move a booked meeting, with its guests as the calendar event now has them. `None` when it is
/// not visible or not booked.
pub async fn move_to(
    conn: &mut PgConnection,
    id: Uuid,
    at: DateTime<Utc>,
    minutes: i32,
    attendees: &[String],
) -> Result<Option<MeetingRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "update app.sales_meetings set at = $2, minutes = $3, attendees = $4 \
         where id = $1 and state = 'booked' returning {COLS}"
    ))
    .bind(id)
    .bind(at)
    .bind(minutes)
    .bind(serde_json::json!(attendees))
    .fetch_optional(conn)
    .await
}

pub async fn cancel(conn: &mut PgConnection, id: Uuid) -> Result<Option<MeetingRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "update app.sales_meetings set state = 'cancelled' where id = $1 and state = 'booked' \
         returning {COLS}"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// The person's meeting time follows a moved meeting while they are still at MS for it.
pub async fn follow_move(
    conn: &mut PgConnection,
    person: SalesPersonId,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let n = sqlx::query(
        "update app.sales_people set meeting_at = $3, updated_at = $4 \
         where id = $1 and status = 'MS' and meeting_at = $2",
    )
    .bind(person.as_uuid())
    .bind(from)
    .bind(to)
    .bind(now)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// Whether `rep` already has a booked meeting with `person` still ahead (review of 17 Dec: Book
/// meeting refuses a second one, `409 already_booked`; the first is moved instead).
pub async fn has_upcoming(
    conn: &mut PgConnection,
    person: SalesPersonId,
    rep: UserId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.sales_meetings \
         where person_id = $1 and rep_id = $2 and state = 'booked' and at > $3)",
    )
    .bind(person.as_uuid())
    .bind(rep.as_uuid())
    .bind(now)
    .fetch_one(conn)
    .await
}
