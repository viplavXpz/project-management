//! Markets (22 Dec 2026), the data side: SDRs' markets, a lead's or a list's market changed by
//! the sales manager, and what moves with them. The rules are `domain::sales::market`'s.
//!
//! - An SDR who changes market keeps the leads they have worked; their fresh leads not yet
//!   called go back to the old market's pool (decision 14).
//! - A lead whose market changes: never called, it goes back to the new market's fresh pool;
//!   worked, it stays with an SDR of the new market or the one the manager chooses (decision 20).
//! - A list whose market changes: its leads may move too (decision 21), each as above.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use domain::sales::market::{Market, MarketMove, market_move};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::{access, people};
use crate::audit::{self, AuditEntry};

/// A lead not worked yet: fresh (FU, or the retired UNKNOWN), never called, no tries, and its
/// owner never gave it an outcome, a note, a message or a next action without a call (what
/// `today::worked_since` counts as worked). SQL over the alias `p`.
pub const NOT_WORKED: &str = "(p.status in ('UNKNOWN', 'FU') and p.last_call_at is null and p.tries = 0 \
     and not exists (select 1 from app.sales_timeline wt \
                     where wt.person_id = p.id and wt.actor_id = p.owner_id \
                       and wt.kind in ('note', 'status', 'meeting', 'whatsapp', 'email', 'call', \
                                       'next_action')))";

/// Every SDR's market in the context's studio (SDRs with none are absent).
pub async fn rep_markets(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<HashMap<Uuid, Market>, sqlx::Error> {
    let rows: Vec<(Uuid, String)> =
        sqlx::query_as("select user_id, market from app.sales_rep_markets where studio_id = $1")
            .bind(studio.as_uuid())
            .fetch_all(conn)
            .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(u, m)| Market::parse(&m).map(|m| (u, m)))
        .collect())
}

/// One SDR's market.
pub async fn rep_market(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Option<Market>, sqlx::Error> {
    let m: Option<String> =
        sqlx::query_scalar("select market from app.sales_rep_markets where user_id = $1")
            .bind(user.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(m.as_deref().and_then(Market::parse))
}

/// A lead's market, when the context sees the lead.
pub async fn person_market(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<Option<Market>, sqlx::Error> {
    let m: Option<String> = sqlx::query_scalar("select market from app.sales_people where id = $1")
        .bind(person.as_uuid())
        .fetch_optional(conn)
        .await?;
    Ok(m.as_deref().and_then(Market::parse))
}

/// The markets of `people` the context sees, by id.
pub async fn people_markets(
    conn: &mut PgConnection,
    people: &[Uuid],
) -> Result<HashMap<Uuid, Market>, sqlx::Error> {
    let rows: Vec<(Uuid, String)> =
        sqlx::query_as("select id, market from app.sales_people where id = any($1)")
            .bind(people)
            .fetch_all(conn)
            .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(u, m)| Market::parse(&m).map(|m| (u, m)))
        .collect())
}

/// A list's market, when the list exists for the context.
pub async fn list_market(
    conn: &mut PgConnection,
    list: Uuid,
) -> Result<Option<Market>, sqlx::Error> {
    let m: Option<String> = sqlx::query_scalar("select market from app.sales_lists where id = $1")
        .bind(list)
        .fetch_optional(conn)
        .await?;
    Ok(m.as_deref().and_then(Market::parse))
}

/// The country a number typed for this lead without its `+` code is read in (sdr #41, 23 Dec):
/// its own country, else its market's (India; none for an International lead,
/// [`domain::sales::phone::typed_country`]), with its market. Never its company's: that is where
/// the company has its head office, not where the person is (sdr #4). `None` when the lead is
/// not visible.
pub async fn typed_country_of(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<Option<(Option<String>, Market)>, sqlx::Error> {
    let row: Option<(Option<String>, String)> = sqlx::query_as(
        "select nullif(btrim(p.country), '')::text, p.market from app.sales_people p \
         where p.id = $1",
    )
    .bind(person.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(country, market)| {
        let market = Market::parse(&market).unwrap_or(Market::India);
        (
            domain::sales::phone::typed_country(country.as_deref(), market),
            market,
        )
    }))
}

/// The market a new lead with no country yet arrives in, for reading its typed numbers: its
/// list's, else that of the rep it is for (an SDR's), else India, as the arrival rule falls back.
pub async fn arriving_market(
    conn: &mut PgConnection,
    list: Option<Uuid>,
    rep: UserId,
) -> Result<Market, sqlx::Error> {
    if let Some(l) = list
        && let Some(m) = list_market(&mut *conn, l).await?
    {
        return Ok(m);
    }
    Ok(rep_market(conn, rep).await?.unwrap_or(Market::India))
}

/// Leads an import found again that belong to the other market than its list's: they keep their
/// own (a lead's market stays with it, D17, the owner, 23 Dec), by that market.
pub async fn kept_other_market(
    conn: &mut PgConnection,
    job: Uuid,
) -> Result<Vec<(Market, i64)>, sqlx::Error> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "select p.market, count(distinct p.id) from app.sales_people_imports i \
         join app.sales_import_jobs j on j.id = i.job_id \
         join app.sales_lists l on l.id = j.list_id \
         join app.sales_people p on p.id = i.person_id \
         where i.job_id = $1 and not i.created and p.market <> l.market \
         group by p.market order by p.market",
    )
    .bind(job)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(m, n)| Market::parse(&m).map(|m| (m, n)))
        .collect())
}

/// Leads of an import whose number or country does not fit their market (the import review
/// screen's flag).
pub async fn import_misfits(conn: &mut PgConnection, job: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "select count(*) from app.sales_people_imports i \
         join app.sales_people p on p.id = i.person_id \
         left join app.companies c on c.id = p.company_id \
         left join lateral (select ph.e164, ph.valid from app.sales_phones ph \
                            where ph.person_id = p.id and ph.is_main limit 1) mp on true \
         where i.job_id = $1 and not {}",
        crate::sales::table::query::MARKET_FIT
    ))
    .bind(job)
    .fetch_one(conn)
    .await
}

/// Does a lead's country (else its company's) and valid main number fit its market? The lead
/// page's flag, by the same SQL as the Leads table. `None` when the context does not see it.
pub async fn person_fits(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<Option<bool>, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "select {} from app.sales_people p \
         left join app.companies c on c.id = p.company_id \
         left join lateral (select ph.e164, ph.valid from app.sales_phones ph \
                            where ph.person_id = p.id and ph.is_main limit 1) mp on true \
         where p.id = $1",
        crate::sales::table::query::MARKET_FIT
    ))
    .bind(person.as_uuid())
    .fetch_optional(conn)
    .await
}

/// SDRs whose saved Lead preferences reach outside their market (countries or lists of the other
/// market, kept by the move to markets rather than widened to "any"): the Team page lists them
/// for the sales manager to decide.
pub async fn preferences_outside_market(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select m.user_id from app.sales_rep_markets m \
         join app.sales_rep_settings s on s.user_id = m.user_id and s.key = 'day.takes' \
         where m.studio_id = $1 and jsonb_typeof(s.value) = 'object' and ( \
           exists (select 1 from jsonb_array_elements_text( \
                     case when jsonb_typeof(s.value -> 'countries') = 'array' \
                          then s.value -> 'countries' else '[]'::jsonb end) c(v) \
                   where (upper(btrim(c.v)) = 'IN') <> (m.market = 'india')) \
           or exists (select 1 from jsonb_array_elements_text( \
                        case when jsonb_typeof(s.value -> 'list_ids') = 'array' \
                             then s.value -> 'list_ids' else '[]'::jsonb end) l(v) \
                      join app.sales_lists sl on sl.id::text = l.v \
                      where sl.market <> m.market)) \
         order by m.user_id",
    )
    .bind(studio.as_uuid())
    .fetch_all(conn)
    .await
}

/// What setting an SDR's market did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepMarketSet {
    pub market: Market,
    /// Fresh leads not yet called that went back to the old market's pool.
    pub returned: usize,
}

/// Hold `rep`'s hand-out until the transaction ends: the top-up takes it before it reads the
/// SDR's market, and a change of market takes it first, so a hand-out running at the same time
/// never gives fresh leads of the market the SDR just left.
pub async fn lock_rep_hand_out(conn: &mut PgConnection, rep: UserId) -> Result<(), sqlx::Error> {
    sqlx::query(
        "select pg_advisory_xact_lock(hashtextextended('sales_rep_hand_out:' || $1::text, 0))",
    )
    .bind(rep.as_uuid())
    .execute(conn)
    .await?;
    Ok(())
}

/// Set `rep`'s market (needs `sales.settings`). When it changes from another market, their fresh
/// leads of the old market not yet called go back to the pool; the leads they worked stay.
pub async fn set_rep_market(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    rep: UserId,
    market: Market,
    now: DateTime<Utc>,
) -> Result<RepMarketSet, sqlx::Error> {
    lock_rep_hand_out(conn, rep).await?;
    let before = rep_market(conn, rep).await?;
    if before == Some(market) {
        return Ok(RepMarketSet {
            market,
            returned: 0,
        });
    }
    sqlx::query(
        "insert into app.sales_rep_markets (user_id, studio_id, market, updated_at) \
         values ($1, $2, $3, $4) \
         on conflict (user_id) do update set market = excluded.market, updated_at = excluded.updated_at",
    )
    .bind(rep.as_uuid())
    .bind(studio.as_uuid())
    .bind(market.as_str())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let mut returned = 0;
    if let Some(old) = before {
        let fresh: Vec<Uuid> = sqlx::query_scalar(&format!(
            "select p.id from app.sales_people p \
             where p.owner_id = $1 and p.market = $2 and p.lane = 'working' and {NOT_WORKED} \
             order by p.id"
        ))
        .bind(rep.as_uuid())
        .bind(old.as_str())
        .fetch_all(&mut *conn)
        .await?;
        // Those the hand-out gave them today no longer count against today's hand-out: the
        // top-up then fills their day from the new market (the caller asks for it).
        let rep_day =
            super::settings::rep_get::<domain::sales::settings::RepDayKey>(conn, rep).await?;
        let zone = domain::sales::day::zone_or_default(Some(&rep_day.time_zone), None);
        let day = domain::sales::day::local_day(now, zone);
        let (day_start, _) = domain::sales::day::day_bounds(day, zone);
        let given_today: i64 = sqlx::query_scalar(
            "select count(distinct t.person_id) from app.sales_timeline t \
             where t.person_id = any($1) and t.kind = 'owner' and t.actor_id is null \
               and t.summary = $2 and t.at >= $3 and t.data ->> 'to' = $4::text",
        )
        .bind(&fresh)
        .bind(super::day::topup::SHARED_OUT)
        .bind(day_start)
        .bind(rep.as_uuid().to_string())
        .fetch_one(&mut *conn)
        .await?;
        for id in &fresh {
            people::assign_person(conn, Some(actor), SalesPersonId(*id), None, now).await?;
        }
        if given_today > 0 {
            sqlx::query("select app.sales_topup_given_back($1, $2, $3)")
                .bind(rep.as_uuid())
                .bind(day)
                .bind(i32::try_from(given_today).unwrap_or(i32::MAX))
                .execute(&mut *conn)
                .await?;
        }
        returned = fresh.len();
    }
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "sales.rep_market_changed",
            target_type: "user",
            target_id: Some(rep.as_uuid()),
            data: json!({
                "from": before.map(Market::as_str),
                "to": market.as_str(),
                "returned": returned,
            }),
            at: now,
        },
    )
    .await?;
    Ok(RepMarketSet { market, returned })
}

/// Which markets' leads someone takes from a cover or a hand-over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taker {
    /// The sales manager or an Admin: any market.
    Any,
    /// An SDR: their own.
    Only(Market),
    /// An SDR with no market yet: none.
    Nothing,
}

impl Taker {
    pub fn takes(self, m: Market) -> bool {
        match self {
            Taker::Any => true,
            Taker::Only(o) => o == m,
            Taker::Nothing => false,
        }
    }
}

/// What `rep` takes: any market for the sales manager or an Admin, else their market's.
pub async fn takes_of(conn: &mut PgConnection, rep: &access::RepRef) -> Result<Taker, sqlx::Error> {
    if rep.is_lead {
        return Ok(Taker::Any);
    }
    Ok(match rep_market(conn, rep.user_id).await? {
        Some(m) => Taker::Only(m),
        None => Taker::Nothing,
    })
}

/// Why a market change was refused.
#[derive(Debug, thiserror::Error)]
pub enum MarketFail {
    /// No such lead or list for the context (404).
    #[error("not found")]
    NotFound,
    /// A worked lead whose SDR is of the other market: say who in the new market takes it.
    #[error("choose who takes it")]
    ChooseSdr,
    /// The SDR chosen is not a rep, or works the other market.
    #[error("not in the market")]
    NotInMarket,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

/// What happened (or, in a dry run, would happen) to one lead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeadMoved {
    /// Already of that market.
    Unchanged,
    /// Back to the new market's fresh pool.
    ToPool,
    /// Its SDR kept it.
    Stays,
    /// Given to the SDR chosen.
    To(Uuid),
    /// Worked, its SDR is of the other market and nobody was chosen (dry run only).
    AskWho,
}

/// (owner, market, worked)
type LeadRow = (Option<Uuid>, String, bool);

/// (has an owner, the owner's market, the owner keeps any market: the sales manager, an Admin or
/// someone no longer in sales).
fn owner_facts(
    owner: Option<Uuid>,
    reps: &[access::RepRef],
    markets: &HashMap<Uuid, Market>,
) -> (bool, Option<Market>, bool) {
    match owner {
        None => (false, None, false),
        Some(o) => {
            let keeps = reps
                .iter()
                .find(|r| r.user_id.as_uuid() == o)
                .is_none_or(|r| r.is_lead);
            (true, markets.get(&o).copied(), keeps)
        }
    }
}

/// Change one lead's market (the sales manager or an Admin; the caller checks the right).
/// `to`: who in the new market takes a worked lead whose SDR is of the other market. In a dry run
/// nothing is written and `AskWho` says the question is needed.
#[allow(clippy::too_many_arguments)]
pub async fn set_person_market(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    person: SalesPersonId,
    market: Market,
    to: Option<UserId>,
    dry_run: bool,
    now: DateTime<Utc>,
) -> Result<LeadMoved, MarketFail> {
    let reps = access::sales_reps(conn, studio).await?;
    let markets = rep_markets(conn, studio).await?;
    if let Some(to) = to {
        check_taker(&reps, &markets, to.as_uuid(), market)?;
    }
    move_one(
        conn, actor, person, market, to, dry_run, now, &reps, &markets,
    )
    .await
}

fn check_taker(
    reps: &[access::RepRef],
    markets: &HashMap<Uuid, Market>,
    to: Uuid,
    market: Market,
) -> Result<(), MarketFail> {
    let Some(rep) = reps.iter().find(|r| r.user_id.as_uuid() == to) else {
        return Err(MarketFail::NotInMarket);
    };
    // An SDR with no market yet works none (the sales manager and Admins take any).
    if !rep.is_lead && markets.get(&to) != Some(&market) {
        return Err(MarketFail::NotInMarket);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn move_one(
    conn: &mut PgConnection,
    actor: UserId,
    person: SalesPersonId,
    market: Market,
    to: Option<UserId>,
    dry_run: bool,
    now: DateTime<Utc>,
    reps: &[access::RepRef],
    markets: &HashMap<Uuid, Market>,
) -> Result<LeadMoved, MarketFail> {
    let row: Option<LeadRow> = sqlx::query_as(&format!(
        "select p.owner_id, p.market, not {NOT_WORKED} from app.sales_people p \
         where p.id = $1 for update"
    ))
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((owner, before, worked)) = row else {
        return Err(MarketFail::NotFound);
    };
    if Market::parse(&before) == Some(market) {
        return Ok(LeadMoved::Unchanged);
    }
    let (has_owner, owner_market, keeps) = owner_facts(owner, reps, markets);
    let outcome = match market_move(market, worked, has_owner, owner_market, keeps) {
        MarketMove::Stays => LeadMoved::Stays,
        MarketMove::ToPool => LeadMoved::ToPool,
        MarketMove::AskWho => match to {
            Some(t) => LeadMoved::To(t.as_uuid()),
            None if dry_run => LeadMoved::AskWho,
            None => return Err(MarketFail::ChooseSdr),
        },
    };
    if dry_run {
        return Ok(outcome);
    }
    sqlx::query(
        "update app.sales_people set market = $2, market_from = 'hand', updated_at = $3 \
         where id = $1",
    )
    .bind(person.as_uuid())
    .bind(market.as_str())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    match outcome {
        LeadMoved::ToPool => {
            people::assign_person(conn, Some(actor), person, None, now).await?;
        }
        LeadMoved::To(t) => {
            people::assign_person(conn, Some(actor), person, Some(UserId(t)), now).await?;
            // A parked lead given to another rep starts afresh with them (round 5, 1.6).
            if owner != Some(t) {
                people::unpark_moved(conn, &[person.as_uuid()], now).await?;
            }
        }
        _ => {}
    }
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "sales.market_changed",
            target_type: "sales_person",
            target_id: Some(person.as_uuid()),
            data: json!({ "from": before, "to": market.as_str() }),
            at: now,
        },
    )
    .await?;
    Ok(outcome)
}

/// What changing a list's market did (or, in a dry run, would do).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListMarketSet {
    /// Leads in the list of another market (the ones "Also move" would move).
    pub leads: usize,
    /// Of those: moved to the new market (0 without `move_leads` or in a dry run).
    pub moved: usize,
    /// Of those: back to the new market's fresh pool.
    pub to_pool: usize,
    /// Of those: worked, with an SDR of the other market (who takes them is asked).
    pub ask_who: usize,
    /// Of those: given to the SDR chosen.
    pub given: usize,
    /// Of those: they stay with whoever has them (closed, at the meeting stage (MS, DC), with
    /// an SDR who works the new market or the sales manager, or nobody's).
    pub kept: usize,
}

/// (id, owner, worked, closed or at the meeting stage)
type ListLeadRow = (Uuid, Option<Uuid>, bool, bool);

/// The list's leads of another market than `market`, and what each would do. `lock`: the rows
/// are locked (the real run); a dry run reads without locks.
async fn list_moves(
    conn: &mut PgConnection,
    list: Uuid,
    market: Market,
    lock: bool,
    reps: &[access::RepRef],
    markets: &HashMap<Uuid, Market>,
) -> Result<Vec<(Uuid, Option<Uuid>, LeadMoved)>, sqlx::Error> {
    let rows: Vec<ListLeadRow> = sqlx::query_as(&format!(
        "select p.id, p.owner_id, not {NOT_WORKED}, \
                (p.lane in ('closed', 'meeting') or p.status in ('MS', 'DC')) \
         from app.sales_people p where p.list_id = $1 and p.market <> $2 order by p.id{}",
        if lock { " for update" } else { "" }
    ))
    .bind(list)
    .bind(market.as_str())
    .fetch_all(&mut *conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, owner, worked, settled)| {
            let (has_owner, owner_market, keeps) = owner_facts(owner, reps, markets);
            let moved = if settled {
                LeadMoved::Stays
            } else {
                match market_move(market, worked, has_owner, owner_market, keeps) {
                    MarketMove::Stays => LeadMoved::Stays,
                    MarketMove::ToPool => LeadMoved::ToPool,
                    MarketMove::AskWho => LeadMoved::AskWho,
                }
            };
            (id, owner, moved)
        })
        .collect())
}

/// Change a list's market (who may import), and with `move_leads` its leads of the other market
/// too: a lead never called goes back to the new market's fresh pool, a worked one stays with
/// its SDR when they work the new market, else goes to `to` (asked once for all of them);
/// closed leads and leads at the meeting stage (MS, DC) keep their SDR. Set-based: one update
/// for the market, one for the pool and one for `to`, then the timeline and audit rows. A dry
/// run takes no locks and writes nothing.
#[allow(clippy::too_many_arguments)]
pub async fn set_list_market(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    list: Uuid,
    market: Market,
    move_leads: bool,
    to: Option<UserId>,
    dry_run: bool,
    now: DateTime<Utc>,
) -> Result<ListMarketSet, MarketFail> {
    let Some(before) = list_market(conn, list).await? else {
        return Err(MarketFail::NotFound);
    };
    let reps = access::sales_reps(conn, studio).await?;
    let markets = rep_markets(conn, studio).await?;
    if let Some(to) = to {
        check_taker(&reps, &markets, to.as_uuid(), market)?;
    }
    let moves = list_moves(conn, list, market, !dry_run && move_leads, &reps, &markets).await?;
    let mut out = ListMarketSet {
        leads: moves.len(),
        ..ListMarketSet::default()
    };
    for (_, _, m) in &moves {
        match m {
            LeadMoved::ToPool => out.to_pool += 1,
            LeadMoved::AskWho => out.ask_who += 1,
            _ => {}
        }
    }
    out.kept = moves.len() - out.to_pool - out.ask_who;
    if dry_run {
        return Ok(out);
    }
    if move_leads && out.ask_who > 0 && to.is_none() {
        return Err(MarketFail::ChooseSdr);
    }
    if before != market {
        sqlx::query("update app.sales_lists set market = $2 where id = $1")
            .bind(list)
            .bind(market.as_str())
            .execute(&mut *conn)
            .await?;
        audit::record(
            conn,
            AuditEntry {
                actor: Some(actor),
                preview_of: None,
                action: "sales.list_market_changed",
                target_type: "sales_list",
                target_id: Some(list),
                data: json!({
                    "from": before.as_str(),
                    "to": market.as_str(),
                    "leads_moved": move_leads,
                }),
                at: now,
            },
        )
        .await?;
    }
    if !move_leads || moves.is_empty() {
        return Ok(out);
    }
    let ids: Vec<Uuid> = moves.iter().map(|(id, _, _)| *id).collect();
    let befores: Vec<String> = sqlx::query_scalar(
        "select p.market from unnest($1::uuid[]) with ordinality x(id, n) \
         join app.sales_people p on p.id = x.id order by x.n",
    )
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    sqlx::query(
        "update app.sales_people set market = $2, market_from = 'hand', updated_at = $3 \
         where id = any($1)",
    )
    .bind(&ids)
    .bind(market.as_str())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    // Who changes hands: (lead, from, to).
    let mut changed: Vec<(Uuid, Option<Uuid>, Option<Uuid>)> = Vec::new();
    for (id, owner, m) in &moves {
        let new_owner = match m {
            LeadMoved::ToPool => None,
            LeadMoved::AskWho => to.map(|t| t.as_uuid()),
            _ => continue,
        };
        if *owner != new_owner {
            changed.push((*id, *owner, new_owner));
        }
        if matches!(m, LeadMoved::AskWho) {
            out.given += 1;
        }
    }
    out.moved = ids.len();
    let pool_ids: Vec<Uuid> = changed
        .iter()
        .filter(|(_, _, t)| t.is_none())
        .map(|(id, _, _)| *id)
        .collect();
    let given_ids: Vec<Uuid> = changed
        .iter()
        .filter(|(_, _, t)| t.is_some())
        .map(|(id, _, _)| *id)
        .collect();
    if !pool_ids.is_empty() {
        sqlx::query(
            "update app.sales_people set owner_id = null, updated_at = $2 where id = any($1)",
        )
        .bind(&pool_ids)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    }
    if let Some(t) = to
        && !given_ids.is_empty()
    {
        sqlx::query(
            "update app.sales_people set owner_id = $2, updated_at = $3 where id = any($1)",
        )
        .bind(&given_ids)
        .bind(t.as_uuid())
        .bind(now)
        .execute(&mut *conn)
        .await?;
        // A parked lead given to another rep starts afresh with them (round 5, 1.6).
        people::unpark_moved(conn, &given_ids, now).await?;
    }
    if !changed.is_empty() {
        let c_ids: Vec<Uuid> = changed.iter().map(|x| x.0).collect();
        let c_from: Vec<Option<Uuid>> = changed.iter().map(|x| x.1).collect();
        let c_to: Vec<Option<Uuid>> = changed.iter().map(|x| x.2).collect();
        // The Owner entries assign_person writes, one per lead, and its audit rows.
        sqlx::query(
            "insert into app.sales_timeline \
               (studio_id, person_id, at, actor_id, kind, summary, data, ref_id) \
             select p.studio_id, p.id, $4, $5, 'owner', '', \
                    jsonb_build_object('from', x.from_id, 'to', x.to_id, 'company_id', p.company_id), \
                    p.company_id \
             from unnest($1::uuid[], $2::uuid[], $3::uuid[]) x(id, from_id, to_id) \
             join app.sales_people p on p.id = x.id",
        )
        .bind(&c_ids)
        .bind(&c_from)
        .bind(&c_to)
        .bind(now)
        .bind(actor.as_uuid())
        .execute(&mut *conn)
        .await?;
        sqlx::query(
            "update app.sales_people set last_activity_at = greatest(last_activity_at, $2) \
             where id = any($1)",
        )
        .bind(&c_ids)
        .bind(now)
        .execute(&mut *conn)
        .await?;
        sqlx::query(
            "insert into app.audit_events \
               (studio_id, actor_user_id, action, target_type, target_id, data, at) \
             select app.current_studio_id(), $4, 'sales.owner_changed', 'sales_person', x.id, \
                    jsonb_build_object('from', x.from_id, 'to', x.to_id), $5 \
             from unnest($1::uuid[], $2::uuid[], $3::uuid[]) x(id, from_id, to_id)",
        )
        .bind(&c_ids)
        .bind(&c_from)
        .bind(&c_to)
        .bind(actor.as_uuid())
        .bind(now)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query(
        "insert into app.audit_events \
           (studio_id, actor_user_id, action, target_type, target_id, data, at) \
         select app.current_studio_id(), $3, 'sales.market_changed', 'sales_person', x.id, \
                jsonb_build_object('from', x.before, 'to', $4::text), $5 \
         from unnest($1::uuid[], $2::text[]) x(id, before)",
    )
    .bind(&ids)
    .bind(&befores)
    .bind(actor.as_uuid())
    .bind(market.as_str())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    // Today and the Team board of everyone who lost or got a lead.
    let mut owners: Vec<Uuid> = changed
        .iter()
        .flat_map(|(_, f, t)| f.iter().chain(t.iter()).copied())
        .collect();
    owners.sort();
    owners.dedup();
    for o in owners {
        super::live::hint_user(
            conn,
            studio,
            UserId(o),
            domain::sales::live::SalesTopic::Today,
            None,
        )
        .await?;
    }
    if !changed.is_empty() {
        super::live::hint_all(conn, studio, domain::sales::live::SalesTopic::Board, None).await?;
    }
    Ok(out)
}
