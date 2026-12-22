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

/// A lead not worked yet: fresh (FU, or the retired UNKNOWN), never called, no tries.
pub const NOT_WORKED: &str =
    "(p.status in ('UNKNOWN', 'FU') and p.last_call_at is null and p.tries = 0)";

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

/// Leads of an import whose number or country does not fit their market (the import review
/// screen's flag).
pub async fn import_misfits(conn: &mut PgConnection, job: Uuid) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "select count(*) from app.sales_people_imports i \
         join app.sales_people p on p.id = i.person_id \
         left join app.companies c on c.id = p.company_id \
         left join lateral (select ph.e164 from app.sales_phones ph \
                            where ph.person_id = p.id and ph.is_main limit 1) mp on true \
         where i.job_id = $1 and not {}",
        crate::sales::table::query::MARKET_FIT
    ))
    .bind(job)
    .fetch_one(conn)
    .await
}

/// What setting an SDR's market did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepMarketSet {
    pub market: Market,
    /// Fresh leads not yet called that went back to the old market's pool.
    pub returned: usize,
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
        for id in &fresh {
            people::assign_person(conn, Some(actor), SalesPersonId(*id), None, now).await?;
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

/// Who a lead may be given to in `market`: SDRs of that market and the sales manager or Admins
/// who take leads (they take any lead). `None` when `user` is not a rep.
pub async fn takes_market(
    conn: &mut PgConnection,
    studio: StudioId,
    user: Uuid,
    market: Market,
) -> Result<Option<bool>, sqlx::Error> {
    let reps = access::sales_reps(conn, studio).await?;
    let Some(rep) = reps.iter().find(|r| r.user_id.as_uuid() == user) else {
        return Ok(None);
    };
    if rep.is_lead {
        return Ok(Some(true));
    }
    Ok(Some(
        rep_market(conn, rep.user_id)
            .await?
            .is_none_or(|m| m == market),
    ))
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
    if !rep.is_lead && markets.get(&to).is_some_and(|m| *m != market) {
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
}

/// Change a list's market (who may import), and with `move_leads` its leads of the other market
/// too, each as [`set_person_market`]. `to`: who in the new market takes the worked leads whose
/// SDR is of the other market (asked once for all of them).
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
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.sales_people where list_id = $1 and market <> $2 order by id",
    )
    .bind(list)
    .bind(market.as_str())
    .fetch_all(&mut *conn)
    .await?;
    let mut out = ListMarketSet {
        leads: ids.len(),
        ..ListMarketSet::default()
    };
    // Who would need asking (always counted, so the confirm can say so).
    for id in &ids {
        match move_one(
            conn,
            actor,
            SalesPersonId(*id),
            market,
            None,
            true,
            now,
            &reps,
            &markets,
        )
        .await?
        {
            LeadMoved::ToPool => out.to_pool += 1,
            LeadMoved::AskWho => out.ask_who += 1,
            _ => {}
        }
    }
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
    if move_leads {
        for id in &ids {
            let moved = move_one(
                conn,
                actor,
                SalesPersonId(*id),
                market,
                to,
                false,
                now,
                &reps,
                &markets,
            )
            .await?;
            out.moved += 1;
            if let LeadMoved::To(_) = moved {
                out.given += 1;
            }
        }
    }
    Ok(out)
}
