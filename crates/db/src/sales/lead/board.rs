//! The team board's counts (design §9.4). Plain queries in a `with_user` transaction: the board
//! is for holders of `sales.see_all`, who see every row.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::settings::{RepDay, RepDayKey};
use domain::sales::status::COUNTS_TRIES;
use sqlx::PgConnection;
use uuid::Uuid;

/// The instants one rep's counts run over, worked out in the rep's own time zone.
#[derive(Debug, Clone)]
pub struct RepWindow {
    pub rep: UserId,
    /// The rep's local date.
    pub today: NaiveDate,
    pub today_from: DateTime<Utc>,
    pub today_to: DateTime<Utc>,
    /// Start of the pick-up window (the first of the last few working days).
    pub window_from: DateTime<Utc>,
    /// Start of the rep's week (Monday).
    pub week_from: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RepCounts {
    /// Calls counted today (a hand-logged miss repeated in the same half-day is not, D11).
    pub dials_today: i64,
    /// Of `dials_today`: started with the Call button (through the portal's calling, or "Call
    /// from my phone", whose press saves a `client_key`), and logged by hand (Log outcome, a
    /// status set by hand; D11, sdr #2 round 5).
    pub dials_via_portal_today: i64,
    pub dials_by_hand_today: i64,
    /// Different people called today: words only; the Called meter counts `dials_today`
    /// (round 6, 2.2).
    pub called_today: i64,
    pub dials_window: i64,
    pub answered_window: i64,
    /// Meetings booked this week, each booking once (a re-booking after a no-show counts): a lead
    /// that already reached DC, or came in at DC, books none (B17, round 5; round 6, 2.1). A
    /// status taken from a file in the import review books none either (round 7, 3.3).
    pub meetings_week: i64,
    pub late_follow_ups: i64,
    /// People they own who are not closed (their Today list is made of these).
    pub open_leads: i64,
    /// Everyone they own, closed included (what "Move their leads" moves), and their companies.
    pub owned_people: i64,
    pub owned_companies: i64,
    /// Leads they closed as "No number found" this week by taking away the last number to call
    /// (the no-mobile rule's closes made by a number they removed, D13; data #3), less those put
    /// back in play since.
    pub no_number_closes_week: i64,
}

type CountRow = (Uuid, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64);

/// The counts of each window's rep, in the order given.
pub async fn rep_counts(
    conn: &mut PgConnection,
    studio: StudioId,
    windows: &[RepWindow],
) -> Result<Vec<(UserId, RepCounts)>, sqlx::Error> {
    if windows.is_empty() {
        return Ok(Vec::new());
    }
    let reps: Vec<Uuid> = windows.iter().map(|w| w.rep.as_uuid()).collect();
    let today: Vec<NaiveDate> = windows.iter().map(|w| w.today).collect();
    let today_from: Vec<DateTime<Utc>> = windows.iter().map(|w| w.today_from).collect();
    let today_to: Vec<DateTime<Utc>> = windows.iter().map(|w| w.today_to).collect();
    let window_from: Vec<DateTime<Utc>> = windows.iter().map(|w| w.window_from).collect();
    let week_from: Vec<DateTime<Utc>> = windows.iter().map(|w| w.week_from).collect();
    let rows: Vec<CountRow> = sqlx::query_as(
        "select r.rep, \
           (select count(*) from app.sales_calls c where c.studio_id = $1 and c.rep_id = r.rep \
              and c.direction = 'out' and c.counted \
              and c.started_at >= r.today_from and c.started_at < r.today_to), \
           (select count(*) from app.sales_calls c where c.studio_id = $1 and c.rep_id = r.rep \
              and c.direction = 'out' and c.counted \
              and (c.source = 'browser' or (c.source = 'phone' and c.client_key is not null)) \
              and c.started_at >= r.today_from and c.started_at < r.today_to), \
           (select count(distinct c.person_id) from app.sales_calls c where c.studio_id = $1 \
              and c.rep_id = r.rep and c.direction = 'out' \
              and c.started_at >= r.today_from and c.started_at < r.today_to), \
           (select count(*) from app.sales_calls c where c.studio_id = $1 and c.rep_id = r.rep \
              and c.direction = 'out' and c.counted \
              and c.started_at >= r.window_from and c.started_at < r.today_to), \
           (select count(*) from app.sales_calls c where c.studio_id = $1 and c.rep_id = r.rep \
              and c.direction = 'out' and c.result = 'answered' \
              and c.started_at >= r.window_from and c.started_at < r.today_to), \
           (select count(*) from app.sales_timeline t join app.sales_people p on p.id = t.person_id \
              where t.studio_id = $1 and t.data ->> 'to' = 'MS' \
                and ((t.kind = 'status' and (t.data ->> 'from') is distinct from 'MS') \
                     or (t.kind = 'call' and (t.data ->> 'to') in ('MS', 'DC') \
                         and (t.data ->> 'from') is distinct from (t.data ->> 'to'))) \
                and not (t.data ?| array['bulk', 'undo_of', 'import']) \
                and not app.sales_reached_dc(t.person_id, t.at) \
                and t.at >= r.week_from and t.at < r.today_to \
                and coalesce(t.actor_id, p.owner_id) = r.rep), \
           (select count(*) from app.sales_people p where p.studio_id = $1 and p.owner_id = r.rep \
              and p.lane in ('working', 'meeting') and p.follow_up_on < r.today), \
           (select count(*) from app.sales_people p where p.studio_id = $1 and p.owner_id = r.rep \
              and p.lane <> 'closed'), \
           (select count(*) from app.sales_people p where p.studio_id = $1 and p.owner_id = r.rep), \
           (select count(distinct p.company_id) from app.sales_people p where p.studio_id = $1 \
              and p.owner_id = r.rep), \
           (select count(*) from app.sales_timeline t where t.studio_id = $1 \
              and t.kind = 'status' and t.actor_id = r.rep and t.data ->> 'rule' = 'no_mobile' \
              and t.data @> '{\"emptied\": true}' \
              and t.at >= r.week_from and t.at < r.today_to \
              and not exists (select 1 from app.sales_timeline b \
                where b.person_id = t.person_id and b.kind = 'status' \
                  and b.data @> '{\"reopened\": true}' and (b.at, b.id) > (t.at, t.id))) \
         from unnest($2::uuid[], $3::date[], $4::timestamptz[], $5::timestamptz[], \
                     $6::timestamptz[], $7::timestamptz[]) \
              as r(rep, today, today_from, today_to, window_from, week_from)",
    )
    .bind(studio.as_uuid())
    .bind(&reps)
    .bind(&today)
    .bind(&today_from)
    .bind(&today_to)
    .bind(&window_from)
    .bind(&week_from)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(rep, a, portal, b, c, d, e, f, g, h, i, closes)| {
            (
                UserId(rep),
                RepCounts {
                    dials_today: a,
                    dials_via_portal_today: portal,
                    dials_by_hand_today: a - portal,
                    no_number_closes_week: closes,
                    called_today: b,
                    dials_window: c,
                    answered_window: d,
                    meetings_week: e,
                    late_follow_ups: f,
                    open_leads: g,
                    owned_people: h,
                    owned_companies: i,
                },
            )
        })
        .collect())
}

/// The calls `rep` made on their date `day` that count (D11: outgoing, not a miss logged by hand
/// again in the same half-day), read through `app.sales_rep_dials` (whoever may read the rep's
/// numbers): My numbers' calls meter, the same calls as [`RepCounts::dials_today`] and Today's
/// meter (round 6, 2.2).
pub async fn rep_dials(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: Uuid,
    day: NaiveDate,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("select app.sales_rep_dials($1, $2, $3, $3)")
        .bind(studio.as_uuid())
        .bind(rep)
        .bind(day)
        .fetch_one(conn)
        .await
}

/// Fresh leads left: unassigned people in the working lane at UNKNOWN or FU with a valid main
/// phone, on no archived list (an archived list hands out nothing).
pub async fn fresh_pool(conn: &mut PgConnection, studio: StudioId) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.sales_people p \
         where p.studio_id = $1 and p.owner_id is null and p.lane = 'working' \
           and p.status in ('UNKNOWN', 'FU') \
           and exists (select 1 from app.sales_phones ph \
                       where ph.person_id = p.id and ph.is_main and ph.valid and ph.usable) \
           and not exists (select 1 from app.sales_lists l \
                           where l.id = p.list_id and l.archived_at is not null)",
    )
    .bind(studio.as_uuid())
    .fetch_one(conn)
    .await
}

/// The fresh pool of each market (as [`fresh_pool`]), by market word.
pub async fn fresh_pools(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<Vec<(String, i64)>, sqlx::Error> {
    sqlx::query_as(
        "select p.market, count(*) from app.sales_people p \
         where p.studio_id = $1 and p.owner_id is null and p.lane = 'working' \
           and p.status in ('UNKNOWN', 'FU') \
           and exists (select 1 from app.sales_phones ph \
                       where ph.person_id = p.id and ph.is_main and ph.valid and ph.usable) \
           and not exists (select 1 from app.sales_lists l \
                           where l.id = p.list_id and l.archived_at is not null) \
         group by p.market",
    )
    .bind(studio.as_uuid())
    .fetch_all(conn)
    .await
}

/// One qualified lead whose calls all went unanswered: (person, name, owner).
pub type UnansweredRow = (Uuid, String, Option<Uuid>);

/// Open leads someone qualified (any status but the untouched ones, [`COUNTS_TRIES`]) whose
/// last `calls` calls all went unanswered (sdr #1, 23 Dec): they stay with their rep, so the
/// sales manager is told which, and whose (sdr #5), by name. A status set by hand is an answered
/// call, so it starts them again.
pub async fn qualified_unanswered(
    conn: &mut PgConnection,
    studio: StudioId,
    calls: u8,
) -> Result<Vec<UnansweredRow>, sqlx::Error> {
    if calls == 0 {
        return Ok(Vec::new());
    }
    sqlx::query_as(
        "select p.id, p.name, p.owner_id from app.sales_people p \
         where p.studio_id = $1 and p.lane <> 'closed' and p.last_try_at is not null \
           and p.status <> all($3) \
           and (select count(*) filter (where x.result is distinct from 'answered') \
                from (select c.result from app.sales_calls c \
                      where c.person_id = p.id and c.direction = 'out' and c.counted \
                        and c.result is not null \
                      order by c.started_at desc limit $2) x) >= $2 \
         order by p.name, p.id",
    )
    .bind(studio.as_uuid())
    .bind(i64::from(calls))
    .bind(COUNTS_TRIES.to_vec())
    .fetch_all(conn)
    .await
}

/// Leads out of tries, waiting for review: open ones, as the Parked list shows (a closed lead
/// is not waiting; data #3, round 5).
pub async fn parked(conn: &mut PgConnection, studio: StudioId) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.sales_people \
         where studio_id = $1 and parked_at is not null and lane <> 'closed'",
    )
    .bind(studio.as_uuid())
    .fetch_one(conn)
    .await
}

/// A rep's day settings (target, working days, time zone).
pub async fn rep_day(conn: &mut PgConnection, rep: UserId) -> Result<RepDay, sqlx::Error> {
    crate::sales::settings::rep_get::<RepDayKey>(conn, rep).await
}

/// The dates a rep is away, as lane B stores them (rep setting `day.away`: a list of
/// `{from, to}` days, both inclusive). Anything unreadable counts as no leave.
pub async fn away_ranges(
    conn: &mut PgConnection,
    rep: UserId,
) -> Result<Vec<(NaiveDate, NaiveDate)>, sqlx::Error> {
    let raw: Option<serde_json::Value> = sqlx::query_scalar(
        "select value from app.sales_rep_settings where user_id = $1 and key = 'day.away'",
    )
    .bind(rep.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(domain::sales::lead::days::parse_away(raw.as_ref()))
}
