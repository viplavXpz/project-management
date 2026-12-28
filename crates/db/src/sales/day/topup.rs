//! Sharing out fresh leads (design §9.2). Runs in the system context (the top-up job): it sees
//! the unassigned pool, which no rep does.
//!
//! Safe to run twice, and twice at once: each rep's `sales_topups` row for their day is locked
//! first (reps in id order, so two runs never wait on each other in a circle), their need is
//! worked out from Today and the day's calls after the lock, and then each market's pool is held
//! (an advisory lock on studio and market, so two runs wait rather than skip each other: hotfix
//! 28 Dec) and read `for update skip locked`. People, not companies, are handed out (15 Dec): one company's leads go to
//! different reps as much as possible.
//!
//! Markets (22 Dec 2026): an SDR is only given fresh leads of their own market; an SDR with no
//! market gets none. When a market's pool is empty while its SDRs are short, the studio setting
//! `day.market_empty` says so (Today shows "No fresh International leads left") and the sales
//! manager is told once a day.

use std::collections::HashMap;

use chrono::{DateTime, NaiveTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::day::settings::{Takes as TakesAll, TakesKey, is_away};
use domain::sales::day::topup::{PoolLead, RepNeed, need, plan};
use domain::sales::day::{local_day, zone_or_default};
use domain::sales::ids::SalesPersonId;
use domain::sales::market::{Market, MarketEmptyKey, none_left_notice};
use domain::sales::settings::RepDayKey;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{retry, today};
use crate::sales::{markets, people, settings};

/// The words on the Owner timeline entry of a shared-out lead.
pub const SHARED_OUT: &str = "Shared out for today";

/// When the morning top-up runs, in the rep's own time.
pub fn morning_time() -> NaiveTime {
    NaiveTime::from_hms_opt(6, 0, 0).unwrap_or(NaiveTime::MIN)
}

/// What one run gave one rep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Given {
    pub rep: UserId,
    /// People counted against the rep's need.
    pub people: u32,
}

/// (person, company, country, segment, list, market)
type PoolRow = (
    Uuid,
    Option<Uuid>,
    Option<String>,
    Option<String>,
    Option<Uuid>,
    String,
);

/// Top `reps` up to their targets at `now`. A rep is skipped when they have no market, on a day
/// that is not a working day for them, on a day they are away, and (when `morning`) once the
/// morning top-up of their day has run. Call it in the system context.
pub async fn top_up(
    conn: &mut PgConnection,
    studio: StudioId,
    reps: &[UserId],
    now: DateTime<Utc>,
    morning: bool,
) -> Result<Vec<Given>, sqlx::Error> {
    let mut reps = reps.to_vec();
    reps.sort();
    reps.dedup();
    let mut needs = Vec::new();
    let mut days = Vec::new();
    for rep in reps {
        // The SDR's market is read under their hand-out lock, which a change of market takes
        // too: a hand-out never runs on the market they just left. No market, no hand-out (the
        // Team page warns).
        markets::lock_rep_hand_out(conn, rep).await?;
        let Some(market) = markets::rep_market(conn, rep).await? else {
            continue;
        };
        let rep_day = settings::rep_get::<RepDayKey>(conn, rep).await?;
        let zone = zone_or_default(Some(&rep_day.time_zone), None);
        let day = local_day(now, zone);
        let (working, _) = retry::working_days(conn, Some(rep), day).await?;
        let away = settings::rep_get::<domain::sales::day::settings::AwayKey>(conn, rep).await?;
        if !working.is_working(day) || is_away(&away, day) {
            continue;
        }
        sqlx::query(
            "insert into app.sales_topups (studio_id, rep_id, day) values ($1, $2, $3) \
             on conflict (rep_id, day) do nothing",
        )
        .bind(studio.as_uuid())
        .bind(rep.as_uuid())
        .bind(day)
        .execute(&mut *conn)
        .await?;
        let (morning_at, given_today): (Option<DateTime<Utc>>, i32) = sqlx::query_as(
            "select morning_at, given from app.sales_topups where rep_id = $1 and day = $2 for update",
        )
        .bind(rep.as_uuid())
        .bind(day)
        .fetch_one(&mut *conn)
        .await?;
        if morning && morning_at.is_some() {
            continue;
        }
        // People worked today (called, or given an outcome, note or message without a call)
        // count toward the target as well as those still waiting on Today, so a rep who works
        // through the list is not given it again (design §7.1, review finding C2; 22 Dec). A
        // person both still on Today and worked on counts once: `waiting` leaves out the worked.
        // Today's `short` counts the same (round 7, 2.4).
        let data = today::build(conn, studio, rep, now, 1).await?;
        let counted = today::counted_toward_target(conn, studio, rep, &data).await?;
        // Never more fresh leads in a day than the target, whatever happened to them.
        let left_today = rep_day
            .target
            .saturating_sub(u32::try_from(given_today.max(0)).unwrap_or(u32::MAX));
        let takes = settings::rep_get::<TakesKey>(conn, rep).await?;
        days.push((rep, day));
        needs.push(RepNeed {
            rep: rep.as_uuid(),
            need: need(rep_day.target, counted).min(left_today),
            takes,
            market,
        });
    }
    // Each market's pool on its own, so one market's long pool never hides the other's.
    let mut pool_all = Vec::new();
    let mut asked: Vec<Market> = Vec::new();
    for m in Market::ALL {
        let wanted: i64 = needs
            .iter()
            .filter(|n| n.market == m)
            .map(|n| i64::from(n.need))
            .sum();
        if wanted == 0 {
            continue;
        }
        asked.push(m);
        // Two hand-outs of one market wait for each other (hotfix 28 Dec): the pool read below
        // holds up to `wanted * 4 + 50` rows while the run chooses, so a second run at the same
        // moment found them all held and `skip locked` gave its rep nothing. Taken after every
        // rep's lock (reps in id order) and markets in one order, so no two runs wait in a circle;
        // `skip locked` stays as a safety net.
        lock_pool(conn, studio, m).await?;
        pool_all.extend(pool(conn, studio, m, (wanted * 4 + 50).min(5000)).await?);
    }
    let pool = pool_all;
    let at_company = people_at_companies(conn, &pool).await?;
    let shares = plan(&needs, &pool, &at_company);
    let mut empty_now: Vec<Market> = Vec::new();
    let mut found: Vec<Market> = Vec::new();
    for m in asked {
        let gave = shares
            .iter()
            .any(|s| needs.iter().any(|n| n.rep == s.rep && n.market == m));
        // The market has fresh leads when the run gave some, or its pool still holds any (read
        // without locks: rows another run holds still count). An SDR whose Lead preferences match
        // none of them does not make the market empty.
        if gave || pool_has(conn, studio, m, &TakesAll::default()).await? {
            found.push(m);
        } else {
            empty_now.push(m);
        }
    }
    mark_empty(conn, studio, &empty_now, &found, now).await?;
    let mut given: Vec<Given> = needs
        .iter()
        .map(|n| Given {
            rep: UserId(n.rep),
            people: 0,
        })
        .collect();
    let mut moved: Vec<Uuid> = Vec::new();
    for share in &shares {
        let to = UserId(share.rep);
        people::assign_person(conn, None, SalesPersonId(share.person), Some(to), now).await?;
        moved.push(share.rep);
        if let Some(g) = given.iter_mut().find(|g| g.rep == to) {
            g.people += 1;
        }
    }
    if !moved.is_empty() {
        sqlx::query(
            "update app.sales_timeline t set summary = $3 \
             from app.sales_people p \
             where t.person_id = p.id and t.studio_id = $1 and t.kind = 'owner' and t.at = $2 \
               and t.actor_id is null and t.summary = '' and p.owner_id = any($4)",
        )
        .bind(studio.as_uuid())
        .bind(now)
        .bind(SHARED_OUT)
        .bind(&moved)
        .execute(&mut *conn)
        .await?;
    }
    for (rep, day) in days {
        let n = given.iter().find(|g| g.rep == rep).map_or(0, |g| g.people);
        sqlx::query(
            "update app.sales_topups set given = given + $3, ran_at = $4, \
               morning_at = case when $5 then $4 else morning_at end \
             where rep_id = $1 and day = $2",
        )
        .bind(rep.as_uuid())
        .bind(day)
        .bind(i32::try_from(n).unwrap_or(i32::MAX))
        .bind(now)
        .bind(morning)
        .execute(&mut *conn)
        .await?;
    }
    Ok(given)
}

/// Record which markets ran out (and tell the sales manager, once a day a market) and which
/// have fresh leads again.
async fn mark_empty(
    conn: &mut PgConnection,
    studio: StudioId,
    empty_now: &[Market],
    found: &[Market],
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if empty_now.is_empty() && found.is_empty() {
        return Ok(());
    }
    let mut flags = settings::get::<MarketEmptyKey>(conn, studio).await?;
    let before = flags.clone();
    for m in found {
        flags.set(*m, None);
    }
    for m in empty_now {
        if flags.get(*m).is_none() {
            flags.set(*m, Some(now));
        }
        let (title, body) = none_left_notice(*m);
        let day = local_day(now, domain::clock::studio_tz());
        sqlx::query("select app.sales_market_empty_notice($1, $2, $3, $4, $5)")
            .bind(m.as_str())
            .bind(&title)
            .bind(&body)
            .bind(day)
            .bind(now)
            .execute(&mut *conn)
            .await?;
    }
    if flags != before {
        settings::put_system::<MarketEmptyKey>(conn, studio, &flags).await?;
    }
    Ok(())
}

/// The pool's conditions on a person `p`, whatever their market and list: no rep, in the working
/// lane, still UNKNOWN or FU, not do-not-contact, not parked, never an unknown caller, with a
/// valid, usable main number. The Imports page counts each list's "fresh left" with the same
/// words (lists.rs), so the two never disagree. The pool also skips archived lists' people.
macro_rules! fresh_lead {
    () => {
        "p.owner_id is null and p.lane = 'working' \
         and p.status in ('UNKNOWN', 'FU') and not p.do_not_contact and p.parked_at is null \
         and not p.unknown_caller \
         and exists (select 1 from app.sales_phones ph \
                     where ph.person_id = p.id and ph.is_main and ph.valid and ph.usable)"
    };
}
pub(crate) use fresh_lead;

/// Hold `market`'s pool of `studio` for this hand-out until the transaction ends.
async fn lock_pool(
    conn: &mut PgConnection,
    studio: StudioId,
    market: Market,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "select pg_advisory_xact_lock(hashtextextended('sales_pool:' || $1::text || ':' || $2, 0))",
    )
    .bind(studio.as_uuid())
    .bind(market.as_str())
    .execute(conn)
    .await?;
    Ok(())
}

/// The unassigned pool of `market`, in sharing order: list priority, then lead date, then id.
/// People with no rep, in the working lane, still UNKNOWN or FU, not do-not-contact, not parked,
/// with a valid main number ([`fresh_lead`]), on no archived list. Never an unknown caller: they
/// wait in the Inbox for a rep to claim them (design §8.6, fix S3). Rows another run holds are
/// skipped.
async fn pool(
    conn: &mut PgConnection,
    studio: StudioId,
    market: Market,
    limit: i64,
) -> Result<Vec<PoolLead>, sqlx::Error> {
    let rows: Vec<PoolRow> = sqlx::query_as(concat!(
        "select p.id, p.company_id, coalesce(p.country, c.country)::text, \
                s.segment, p.list_id, p.market \
         from app.sales_people p \
         left join app.companies c on c.id = p.company_id \
         left join app.company_sales s on s.company_id = p.company_id \
         left join app.sales_lists l on l.id = p.list_id \
         where p.studio_id = $1 and p.market = $3 and ",
        fresh_lead!(),
        " \
           and l.archived_at is null \
         order by coalesce(l.priority, 2147483647), p.lead_date nulls last, p.id \
         limit $2 \
         for update of p skip locked",
    ))
    .bind(studio.as_uuid())
    .bind(limit)
    .bind(market.as_str())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(person, company, country, segment, list, m)| PoolLead {
            person,
            company,
            country,
            segment,
            list,
            market: Market::parse(&m).unwrap_or(market),
        })
        .collect())
}

/// Is there a lead in `market`'s unassigned pool that `takes` (an SDR's Lead preferences)
/// allows? The pool's own rules, read without locks: a lead another run holds still counts.
async fn pool_has(
    conn: &mut PgConnection,
    studio: StudioId,
    market: Market,
    takes: &domain::sales::day::settings::Takes,
) -> Result<bool, sqlx::Error> {
    let countries: Vec<String> = takes
        .countries
        .iter()
        .map(|c| c.trim().to_ascii_lowercase())
        .collect();
    let segments: Vec<String> = takes
        .segments
        .iter()
        .map(|c| c.to_ascii_lowercase())
        .collect();
    sqlx::query_scalar(concat!(
        "select exists (select 1 from app.sales_people p \
         left join app.companies c on c.id = p.company_id \
         left join app.company_sales s on s.company_id = p.company_id \
         left join app.sales_lists l on l.id = p.list_id \
         where p.studio_id = $1 and p.market = $2 and ",
        fresh_lead!(),
        " \
           and l.archived_at is null \
           and (cardinality($3::text[]) = 0 \
                or lower(btrim(coalesce(p.country, c.country)::text)) = any($3)) \
           and (cardinality($4::text[]) = 0 or lower(btrim(s.segment)) = any($4)) \
           and (cardinality($5::uuid[]) = 0 or p.list_id = any($5)))",
    ))
    .bind(studio.as_uuid())
    .bind(market.as_str())
    .bind(&countries)
    .bind(&segments)
    .bind(&takes.list_ids)
    .fetch_one(conn)
    .await
}

/// How many people each rep already has at each company of the pool.
async fn people_at_companies(
    conn: &mut PgConnection,
    pool: &[PoolLead],
) -> Result<HashMap<Uuid, HashMap<Uuid, u32>>, sqlx::Error> {
    let mut companies: Vec<Uuid> = pool.iter().filter_map(|l| l.company).collect();
    companies.sort();
    companies.dedup();
    if companies.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(Uuid, Uuid, i64)> = sqlx::query_as(
        "select company_id, owner_id, count(*) from app.sales_people \
         where company_id = any($1) and owner_id is not null group by company_id, owner_id",
    )
    .bind(&companies)
    .fetch_all(conn)
    .await?;
    let mut out: HashMap<Uuid, HashMap<Uuid, u32>> = HashMap::new();
    for (company, owner, n) in rows {
        out.entry(company)
            .or_default()
            .insert(owner, u32::try_from(n).unwrap_or(u32::MAX));
    }
    Ok(out)
}
