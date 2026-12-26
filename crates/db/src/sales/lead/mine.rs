//! One rep's own numbers, read through definer functions (migration 0133) that allow the rep
//! themself, or `sales.numbers` / `sales.see_all`. Row-level security alone would drop the
//! rep's calls to leads that have since gone to the closer or another rep.

use chrono::NaiveDate;
use domain::ids::StudioId;
use domain::sales::lead::mine::RepCall;
use sqlx::PgConnection;
use uuid::Uuid;

/// The rep's zone and calls-a-day target; `None` when the caller may not read their numbers.
pub async fn rep_day(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: Uuid,
) -> Result<Option<(String, Option<i32>)>, sqlx::Error> {
    sqlx::query_as("select tz, target from app.sales_rep_day($1, $2)")
        .bind(studio.as_uuid())
        .bind(rep)
        .fetch_optional(conn)
        .await
}

/// The rep's outgoing calls on their dates `from..=to`, with one for each lead whose status they
/// changed that day without a call record (dialled from their own phone).
pub async fn calls(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<RepCall>, sqlx::Error> {
    type Row = (NaiveDate, Option<Uuid>, bool, Option<i32>, Option<String>);
    let rows: Vec<Row> = sqlx::query_as(
        "select d, person_id, answered, talk_s, outcome from app.sales_rep_calls($1, $2, $3, $4)",
    )
    .bind(studio.as_uuid())
    .bind(rep)
    .bind(from)
    .bind(to)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(day, person, answered, talk_s, outcome)| RepCall {
            day,
            person,
            answered,
            talk_s: talk_s.map_or(0, i64::from),
            outcome,
        })
        .collect())
}

/// Of the rep's calls on their dates `from..=to`, those started with the Call button: through
/// the portal's own calling, or a "Call from my phone" press, which saves its press key
/// (migration 0141; sdr #2, round 5). The rest of [`calls`] were logged by hand (D11).
pub async fn portal_calls(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("select app.sales_rep_portal_calls($1, $2, $3, $4)")
        .bind(studio.as_uuid())
        .bind(rep)
        .bind(from)
        .bind(to)
        .fetch_one(conn)
        .await
}

/// Of the rep's calls on their dates `from..=to`, those that count (D11: outgoing call records,
/// not a miss logged by hand again in the same half-day), through `app.sales_rep_dials`: what the
/// calls target, the board and Today count. [`calls`] also has a call for each status changed
/// with no call record, so it can be more (round 7, 3.2: "5 logged · 4 counted").
pub async fn counted_calls(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("select app.sales_rep_dials($1, $2, $3, $4)")
        .bind(studio.as_uuid())
        .bind(rep)
        .bind(from)
        .bind(to)
        .fetch_one(conn)
        .await
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, sqlx::FromRow)]
pub struct Results {
    pub meetings_booked: i64,
    pub discovery_done: i64,
    pub onboarded: i64,
    pub no_shows: i64,
}

/// Meetings booked, discovery calls done, onboarded and no-shows on the rep's dates.
pub async fn results(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: Uuid,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Results, sqlx::Error> {
    sqlx::query_as(
        "select meetings_booked, discovery_done, onboarded, no_shows \
         from app.sales_rep_results($1, $2, $3, $4)",
    )
    .bind(studio.as_uuid())
    .bind(rep)
    .bind(from)
    .bind(to)
    .fetch_one(conn)
    .await
}

/// Next actions of the rep's open leads: (due `today`, overdue before it).
pub async fn due(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: Uuid,
    today: NaiveDate,
) -> Result<(i64, i64), sqlx::Error> {
    sqlx::query_as("select due_today, overdue from app.sales_rep_due($1, $2, $3)")
        .bind(studio.as_uuid())
        .bind(rep)
        .bind(today)
        .fetch_one(conn)
        .await
}
