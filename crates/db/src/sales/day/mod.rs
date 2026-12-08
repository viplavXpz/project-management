//! The rep's day (lane B). Wave 0 lays the two seams other lanes call (contract C4), with
//! working defaults; lane B replaces their bodies, never their signatures.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use sqlx::PgConnection;

/// The person's retry state after an attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptOutcome {
    pub tries: i32,
    pub next_try_at: Option<DateTime<Utc>>,
    pub parked: bool,
}

/// (tries, next try, parked at)
type RetryRow = (i32, Option<DateTime<Utc>>, Option<DateTime<Utc>>);

/// Called by the wrap-up after every call. Default: connected resets tries to 0; not connected
/// adds 1 and sets no retry date. `RowNotFound` when the person is not visible.
pub async fn record_attempt(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    connected: bool,
    now: DateTime<Utc>,
) -> Result<AttemptOutcome, sqlx::Error> {
    let _ = studio;
    let row: Option<RetryRow> = sqlx::query_as(
        "update app.sales_people set \
           tries = case when $2 then 0 else tries + 1 end, \
           last_try_at = $3, \
           next_try_at = case when $2 then null else next_try_at end \
         where id = $1 returning tries, next_try_at, parked_at",
    )
    .bind(person.as_uuid())
    .bind(connected)
    .bind(now)
    .fetch_optional(conn)
    .await?;
    let (tries, next_try_at, parked_at) = row.ok_or(sqlx::Error::RowNotFound)?;
    Ok(AttemptOutcome {
        tries,
        next_try_at,
        parked: parked_at.is_some(),
    })
}

/// The person after `after` in the rep's Today order. Default: none.
pub async fn next_in_today(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    after: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<Option<SalesPersonId>, sqlx::Error> {
    let _ = (conn, studio, rep, after, now);
    Ok(None)
}
