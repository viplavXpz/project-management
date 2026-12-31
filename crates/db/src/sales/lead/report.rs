//! The Numbers report for judging each rep (29 Dec 2026), read through the definer functions of
//! migration 0155: each allows the team's numbers with `sales.numbers` / `sales.see_all`, and
//! only the caller's own otherwise (a rep's row-level security would hide the calls they made to
//! leads that have since moved on).

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::StudioId;
use domain::sales::lead::report::RawCounts;
use domain::sales::market::Market;
use sqlx::PgConnection;
use uuid::Uuid;

/// Which part of the report a row of [`counts`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// One rep's week.
    RepWeek(Uuid, NaiveDate),
    /// One rep's whole period.
    Rep(Uuid),
    /// The team's week.
    Week(NaiveDate),
    /// The team's whole period.
    All,
    /// The calls to one market's leads (`None`: calls to no lead).
    Market(Option<Market>),
}

type CountRow = (
    i32,
    Option<Uuid>,
    Option<NaiveDate>,
    Option<String>,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
    i64,
);

/// The counts of the rep's dates `from..=to` by rep and week, rep, week, all and market
/// (`app.sales_numbers_report`). `now` decides which meetings have passed, `today` which next
/// actions are late. A caller without the team's numbers gets only their own.
#[allow(clippy::too_many_arguments)]
pub async fn counts(
    conn: &mut PgConnection,
    studio: StudioId,
    from: NaiveDate,
    to: NaiveDate,
    now: DateTime<Utc>,
    today: NaiveDate,
    rep: Option<Uuid>,
    market: Option<Market>,
) -> Result<Vec<(Part, RawCounts)>, sqlx::Error> {
    let rows: Vec<CountRow> = sqlx::query_as(
        "select g, rep_id, wk, km, calls, connected, people_called, leads_connected, booked, \
                leads_booked, held, past_booked, past_held, past_no_shows, fu_due, fu_on_time \
         from app.sales_numbers_report($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(studio.as_uuid())
    .bind(from)
    .bind(to)
    .bind(now)
    .bind(today)
    .bind(rep)
    .bind(market.map(Market::as_str))
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(
            |(
                g,
                rep,
                wk,
                km,
                calls,
                connected,
                people_called,
                leads_connected,
                booked,
                leads_booked,
                held,
                past_booked,
                past_held,
                past_no_shows,
                fu_due,
                fu_on_time,
            )| {
                // grouping(rep_id, wk, km): a bit set for each column left out.
                let part = match (g, rep, wk) {
                    (1, Some(r), Some(w)) => Part::RepWeek(r, w),
                    (3, Some(r), _) => Part::Rep(r),
                    (5, _, Some(w)) => Part::Week(w),
                    (7, _, _) => Part::All,
                    (6, _, _) => Part::Market(km.as_deref().and_then(Market::parse)),
                    _ => return None,
                };
                Some((
                    part,
                    RawCounts {
                        calls,
                        connected,
                        people_called,
                        leads_connected,
                        booked,
                        leads_booked,
                        held,
                        past_booked,
                        past_held,
                        past_no_shows,
                        fu_due,
                        fu_on_time,
                    },
                ))
            },
        )
        .collect())
}

/// Next actions past their date on `today`, by owner (open leads, not parked).
pub async fn overdue(
    conn: &mut PgConnection,
    studio: StudioId,
    today: NaiveDate,
    rep: Option<Uuid>,
    market: Option<Market>,
) -> Result<Vec<(Uuid, i64)>, sqlx::Error> {
    sqlx::query_as("select rep_id, overdue from app.sales_numbers_overdue($1, $2, $3, $4)")
        .bind(studio.as_uuid())
        .bind(today)
        .bind(rep)
        .bind(market.map(Market::as_str))
        .fetch_all(conn)
        .await
}

/// A lead given to a rep: the rep, the day (theirs) and the day they first called it since.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Given {
    pub rep: Uuid,
    pub given_on: NaiveDate,
    pub first_called_on: Option<NaiveDate>,
}

/// Leads given to reps on their dates `from..=to` (not the closer's hand-offs).
pub async fn given(
    conn: &mut PgConnection,
    studio: StudioId,
    from: NaiveDate,
    to: NaiveDate,
    rep: Option<Uuid>,
    market: Option<Market>,
) -> Result<Vec<Given>, sqlx::Error> {
    let rows: Vec<(Uuid, NaiveDate, Option<NaiveDate>)> = sqlx::query_as(
        "select rep_id, given_on, first_called_on \
         from app.sales_numbers_given($1, $2, $3, $4, $5)",
    )
    .bind(studio.as_uuid())
    .bind(from)
    .bind(to)
    .bind(rep)
    .bind(market.map(Market::as_str))
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(rep, given_on, first_called_on)| Given {
            rep,
            given_on,
            first_called_on,
        })
        .collect())
}

/// The reps' saved "day.rep" and "day.away" settings (raw), for those the caller may read.
pub async fn calendars(
    conn: &mut PgConnection,
    studio: StudioId,
    reps: &[Uuid],
) -> Result<Vec<(Uuid, Option<serde_json::Value>, Option<serde_json::Value>)>, sqlx::Error> {
    sqlx::query_as("select rep_id, day, away from app.sales_numbers_calendars($1, $2)")
        .bind(studio.as_uuid())
        .bind(reps)
        .fetch_all(conn)
        .await
}

/// An older lead (`app.sales_numbers_old_leads`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OldLead {
    /// `Some(owner before)` when its owner changed since the spreading; `None` when it never did.
    pub first_change: Option<Option<Uuid>>,
    pub owner: Option<Uuid>,
    pub last_call_at: Option<DateTime<Utc>>,
    pub last_note_at: Option<DateTime<Utc>>,
    /// Its status when exact numbers started (else now), and that status's lane.
    pub status: String,
    pub lane: String,
}

type OldLeadRow = (
    bool,
    Option<Uuid>,
    Option<Uuid>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    String,
    String,
);

/// Every lead with an old-CRM sign (a last call date or an old-CRM note); a rep alone gets those
/// that were theirs. `since`: the spreading; `cutover`: when exact numbers started.
pub async fn old_leads(
    conn: &mut PgConnection,
    studio: StudioId,
    since: DateTime<Utc>,
    cutover: DateTime<Utc>,
    rep: Option<Uuid>,
    market: Option<Market>,
) -> Result<Vec<OldLead>, sqlx::Error> {
    let rows: Vec<OldLeadRow> = sqlx::query_as(
        "select owner_changed, first_owner, owner_id, last_call_at, last_note_at, status, lane \
         from app.sales_numbers_old_leads($1, $2, $3, $4, $5)",
    )
    .bind(studio.as_uuid())
    .bind(since)
    .bind(cutover)
    .bind(rep)
    .bind(market.map(Market::as_str))
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(changed, first_owner, owner, last_call_at, last_note_at, status, lane)| OldLead {
                first_change: changed.then_some(first_owner),
                owner,
                last_call_at,
                last_note_at,
                status,
                lane,
            },
        )
        .collect())
}

/// Old-CRM notes on the IST days `from..=to` (none after `now`): (month, author, how many).
pub async fn old_notes(
    conn: &mut PgConnection,
    studio: StudioId,
    from: NaiveDate,
    to: NaiveDate,
    now: DateTime<Utc>,
    rep: Option<Uuid>,
    market: Option<Market>,
) -> Result<Vec<(NaiveDate, Option<Uuid>, i64)>, sqlx::Error> {
    sqlx::query_as(
        "select month, actor_id, n from app.sales_numbers_old_notes($1, $2, $3, $4, $5, $6)",
    )
    .bind(studio.as_uuid())
    .bind(from)
    .bind(to)
    .bind(now)
    .bind(rep)
    .bind(market.map(Market::as_str))
    .fetch_all(conn)
    .await
}
