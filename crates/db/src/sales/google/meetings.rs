//! Meetings booked on a rep's Google calendar (`app.sales_meetings`), visible through the person.
//!
//! A booking is reserved before Google is asked and confirmed once Google answered and it was
//! saved (`confirmed_at`, 0146). A reservation Google never confirmed is no meeting: it gets no
//! reminders, is not the lead's booked meeting and cannot be moved (round 3, 5.2).

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::day::zone_or_default;
use domain::sales::ids::SalesPersonId;
use domain::sales::status::{FollowUpAction, after_meeting_day};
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
    /// When Google confirmed the booking; `None`: a reservation whose answer never came.
    pub confirmed_at: Option<DateTime<Utc>>,
    /// Who pressed Book. `rep_id` is whose calendar holds the event, which is another rep when
    /// someone who sees everyone's leads booked it for them (29 Dec).
    pub booked_by: Option<Uuid>,
}

impl MeetingRow {
    /// Booked, and confirmed by Google.
    pub fn is_booked(&self) -> bool {
        self.state == "booked" && self.confirmed_at.is_some()
    }
}

const COLS: &str = "id, studio_id, person_id, rep_id, at, minutes, attendees, meet_url, \
     calendar_event_id, state, created_at, confirmed_at, booked_by";

pub struct NewMeeting<'a> {
    pub studio: StudioId,
    pub person: SalesPersonId,
    pub rep: UserId,
    pub booked_by: UserId,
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
           meet_url, calendar_event_id, state, created_at, booked_by) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, 'booked', $9, $10) returning {COLS}"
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
    .bind(m.booked_by.as_uuid())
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

/// Booked (and confirmed) meetings that have not started, soonest first (of the context's
/// studio).
pub async fn upcoming(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<Vec<MeetingRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_meetings \
         where state = 'booked' and confirmed_at is not null and at > $1 \
         order by at, id limit 2000"
    ))
    .bind(now)
    .fetch_all(conn)
    .await
}

/// The person's next booked (and confirmed) meeting.
pub async fn next_booked(
    conn: &mut PgConnection,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<Option<MeetingRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_meetings \
         where person_id = $1 and state = 'booked' and confirmed_at is not null and at > $2 \
         order by at, id limit 1"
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

/// What [`confirm`] found.
#[derive(Debug, Clone, PartialEq)]
pub enum Confirmed {
    /// Confirmed now, with Google's Meet link and the booking's time and guests.
    Now(MeetingRow),
    /// Confirmed already (another press of Book got there first): nothing was written.
    Already(MeetingRow),
}

/// Confirm a reserved booking once Google answered (round 3, 5.3): the row is locked, so two
/// presses of Book confirm it once; a booking confirmed already is given back untouched. `None`
/// when it is not visible or no longer booked (cancelled meanwhile).
pub async fn confirm(
    conn: &mut PgConnection,
    id: Uuid,
    meet_url: Option<&str>,
    at: DateTime<Utc>,
    minutes: i32,
    attendees: &[String],
    now: DateTime<Utc>,
) -> Result<Option<Confirmed>, sqlx::Error> {
    let row: Option<MeetingRow> = sqlx::query_as(&format!(
        "select {COLS} from app.sales_meetings where id = $1 and state = 'booked' for update"
    ))
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    if row.confirmed_at.is_some() {
        return Ok(Some(Confirmed::Already(row)));
    }
    let row: MeetingRow = sqlx::query_as(&format!(
        "update app.sales_meetings set meet_url = $2, at = $3, minutes = $4, attendees = $5, \
           confirmed_at = $6 where id = $1 returning {COLS}"
    ))
    .bind(id)
    .bind(meet_url)
    .bind(at)
    .bind(minutes)
    .bind(serde_json::json!(attendees))
    .bind(now)
    .fetch_one(conn)
    .await?;
    Ok(Some(Confirmed::Now(row)))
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

/// What [`follow_move`] reads of the lead: follow-up day and action, zone and country.
type FollowRow = (
    Option<NaiveDate>,
    Option<String>,
    Option<String>,
    Option<String>,
);

/// The person's meeting time follows a moved meeting while they are in the meeting lane and it
/// is their next booked meeting (round 7, 1.2: matched on the booking, not on equal times, so a
/// lead whose time once differed from its booking still follows its moves). The call that logs
/// how the meeting went (a call on the lead's day after it) moves with the meeting's day. Call
/// it after [`move_to`]: `meeting` is then at `to`; `from` is where it was.
pub async fn follow_move(
    conn: &mut PgConnection,
    person: SalesPersonId,
    meeting: Uuid,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let next = next_booked(conn, person, now).await?;
    if next.is_none_or(|m| m.id != meeting) {
        return Ok(false);
    }
    let row: Option<FollowRow> = sqlx::query_as(
        "select follow_up_on, follow_up_action, time_zone, country::text \
             from app.sales_people where id = $1 and lane = 'meeting'",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((on, action, tz, country)) = row else {
        return Ok(false);
    };
    let zone = zone_or_default(tz.as_deref(), country.as_deref());
    let (old_after, new_after) = (after_meeting_day(from, zone), after_meeting_day(to, zone));
    let carries = on == Some(old_after)
        && old_after != new_after
        && action
            .as_deref()
            .is_none_or(|a| a == FollowUpAction::Call.as_str());
    sqlx::query(
        "update app.sales_people set meeting_at = $2, updated_at = $3, \
           follow_up_on = case when $4 then $5 else follow_up_on end, \
           follow_up_time = case when $4 then null else follow_up_time end \
         where id = $1",
    )
    .bind(person.as_uuid())
    .bind(to)
    .bind(now)
    .bind(carries)
    .bind(new_after)
    .execute(&mut *conn)
    .await?;
    Ok(true)
}

/// Whether `rep` already has a booked (and confirmed) meeting with `person` still ahead (review
/// of 17 Dec: Book meeting refuses a second one, `409 already_booked`; the first is moved
/// instead).
pub async fn has_upcoming(
    conn: &mut PgConnection,
    person: SalesPersonId,
    rep: UserId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.sales_meetings \
         where person_id = $1 and rep_id = $2 and state = 'booked' \
           and confirmed_at is not null and at > $3)",
    )
    .bind(person.as_uuid())
    .bind(rep.as_uuid())
    .bind(now)
    .fetch_one(conn)
    .await
}
