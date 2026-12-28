//! The sales lead's follow-ups (Dec 2026), the data side: the reshuffle when a person's tries
//! run out, "Later today", and the move to the closer after a discovery call.
//!
//! The two moves need to see other reps and to give a company away, which a rep's row-level
//! security forbids. So the rep's own transaction only asks for them (a sales job, committed
//! with the change that caused it) and the job does the move in the system context
//! ([`super::with_system`]), as the morning top-up does. Owner changes made by the system are
//! audited through `app.sales_system_audit` (no actor).

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::day::settings::{AwayKey, TakesKey, is_away};
use domain::sales::day::{day_bounds, local_day, zone_or_default};
use domain::sales::followups::{
    Candidate, CloserKey, LaterTodayKey, closer_text, goes_to_closer, later_today as later_rule,
    pick_rep, reshuffle_text,
};
use domain::sales::ids::SalesPersonId;
use domain::sales::market::Market;
use domain::sales::settings::RepDayKey;
use domain::sales::status::counts_tries;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::day::retry;
use super::{access, jobs, markets, people, settings};

/// The job that moves a person whose tries ran out (payload `{ person_id }`).
pub const RESHUFFLE_JOB: &str = "day.reshuffle";
/// The job that gives a lead at DC to the closer (payload `{ person_id }`).
pub const CLOSER_JOB: &str = "lead.to_closer";

/// Write an audit entry as the sales system (a background job, no actor).
pub async fn system_audit(
    conn: &mut PgConnection,
    action: &str,
    target_type: &str,
    target_id: Option<Uuid>,
    data: serde_json::Value,
    at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("select app.sales_system_audit($1, $2, $3, $4, $5)")
        .bind(action)
        .bind(target_type)
        .bind(target_id)
        .bind(data)
        .bind(at)
        .execute(conn)
        .await?;
    Ok(())
}

/// A rep's name for the timeline (the system context reads names through `app.sales_reps`).
fn name_in(reps: &[access::RepRef], user: Uuid) -> String {
    reps.iter()
        .find(|r| r.user_id.as_uuid() == user)
        .map_or_else(|| "a former rep".into(), |r| r.name.clone())
}

/// Put `summary` on the Owner entries the system just wrote at `now` for `people`.
async fn owner_entry_text(
    conn: &mut PgConnection,
    studio: StudioId,
    people: &[Uuid],
    now: DateTime<Utc>,
    summary: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_timeline set summary = $4 \
         where studio_id = $1 and person_id = any($2) and kind = 'owner' and at = $3 \
           and actor_id is null and summary = ''",
    )
    .bind(studio.as_uuid())
    .bind(people)
    .bind(now)
    .bind(summary)
    .execute(conn)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Retry and reshuffle
// ---------------------------------------------------------------------------------------------

/// Ask for a reshuffle of `person`, whose tries ran out at `now` (the rep's own transaction).
/// Returns whether a job was added.
pub async fn ask_reshuffle(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    jobs::enqueue(
        conn,
        studio,
        RESHUFFLE_JOB,
        &json!({ "person_id": person }),
        &format!("{RESHUFFLE_JOB}:{person}:{}", now.timestamp_micros()),
        now,
    )
    .await
}

/// What a reshuffle did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reshuffle {
    /// Moved from one rep to another; tries back to 0.
    Moved { from: UserId, to: UserId },
    /// Left parked, which is COLD (glossary, 22 Dec): no other SDR of the lead's market
    /// qualifies. A lead never crosses to the other market.
    NobodyFits,
    /// Nothing to do any more: no longer parked, closed, moved before, or nobody's.
    NotDue,
}

/// (owner, company, parked at, lane, reshuffled at, tries, country, segment, list, market,
/// status)
type ReshuffleRow = (
    Option<Uuid>,
    Option<Uuid>,
    Option<DateTime<Utc>>,
    String,
    Option<DateTime<Utc>>,
    i32,
    Option<String>,
    Option<String>,
    Option<Uuid>,
    String,
    String,
);

/// Move a parked person whose tries ran out to another rep (once only), the person alone (15
/// Dec: people, not companies): a rep with nobody at their company first. Only an SDR of the
/// lead's market (22 Dec 2026); with nobody left there the lead stays parked, COLD. Only an
/// untouched lead moves (sdr #1, 23 Dec: [`counts_tries`]); a lead someone qualified stays with
/// its rep. Call it in the system context.
pub async fn reshuffle(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<Reshuffle, sqlx::Error> {
    let row: Option<ReshuffleRow> = sqlx::query_as(
        "select p.owner_id, p.company_id, p.parked_at, p.lane, p.reshuffled_at, p.tries, \
                coalesce(p.country, c.country)::text, s.segment, p.list_id, p.market, p.status \
         from app.sales_people p left join app.companies c on c.id = p.company_id \
         left join app.company_sales s on s.company_id = p.company_id \
         where p.id = $1 and p.studio_id = $2 for update of p",
    )
    .bind(person.as_uuid())
    .bind(studio.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((
        owner,
        company,
        parked_at,
        lane,
        reshuffled_at,
        tries,
        country,
        segment,
        list,
        market,
        status,
    )) = row
    else {
        return Ok(Reshuffle::NotDue);
    };
    let market = Market::parse(&market).unwrap_or(Market::India);
    let Some(from) = owner else {
        return Ok(Reshuffle::NotDue);
    };
    if parked_at.is_none() || lane == "closed" || reshuffled_at.is_some() || !counts_tries(&status)
    {
        return Ok(Reshuffle::NotDue);
    }
    // Retries off (hotfix, 28 Dec): no hand-on, even of a move asked for before the switch.
    if !retry::rule_and_hours(conn, studio).await?.0.enabled {
        return Ok(Reshuffle::NotDue);
    }
    let all_reps = access::sales_reps(conn, studio).await?;
    let rep_markets = markets::rep_markets(conn, studio).await?;
    let reps: Vec<&access::RepRef> = all_reps
        .iter()
        .filter(|r| {
            !r.is_lead
                && r.user_id.as_uuid() != from
                && rep_markets.get(&r.user_id.as_uuid()) == Some(&market)
        })
        .collect();
    let ids: Vec<Uuid> = reps.iter().map(|r| r.user_id.as_uuid()).collect();
    let open: Vec<(Uuid, i64)> = sqlx::query_as(
        "select owner_id, count(*) from app.sales_people \
         where studio_id = $1 and owner_id = any($2) and lane <> 'closed' and parked_at is null \
         group by owner_id",
    )
    .bind(studio.as_uuid())
    .bind(&ids)
    .fetch_all(&mut *conn)
    .await?;
    let at_company: Vec<(Uuid, i64)> = match company {
        None => Vec::new(),
        Some(c) => {
            sqlx::query_as(
                "select owner_id, count(*) from app.sales_people \
                 where company_id = $1 and owner_id = any($2) group by owner_id",
            )
            .bind(c)
            .bind(&ids)
            .fetch_all(&mut *conn)
            .await?
        }
    };
    let mut candidates = Vec::with_capacity(reps.len());
    for r in reps {
        let zone = zone_or_default(Some(&r.time_zone), None);
        let away = settings::rep_get::<AwayKey>(conn, r.user_id).await?;
        let takes = settings::rep_get::<TakesKey>(conn, r.user_id).await?;
        candidates.push(Candidate {
            rep: r.user_id.as_uuid(),
            name: r.name.clone(),
            open: open
                .iter()
                .find(|(o, _)| *o == r.user_id.as_uuid())
                .map_or(0, |(_, n)| *n),
            away: is_away(&away, local_day(now, zone)),
            takes: takes.allows(country.as_deref(), segment.as_deref(), list),
            at_company: at_company
                .iter()
                .find(|(o, _)| *o == r.user_id.as_uuid())
                .map_or(0, |(_, n)| *n),
        });
    }
    let Some(to) = pick_rep(&candidates, Some(from)) else {
        return Ok(Reshuffle::NobodyFits);
    };
    let to = UserId(to);

    people::assign_person(conn, None, person, Some(to), now).await?;
    let to_zone = zone_or_default(
        Some(&settings::rep_get::<RepDayKey>(conn, to).await?.time_zone),
        None,
    );
    let today = local_day(now, to_zone);
    let (start, _) = day_bounds(today.succ_opt().unwrap_or(today), to_zone);
    sqlx::query(
        "update app.sales_people set tries = 0, parked_at = null, next_try_at = $2, \
           reshuffled_at = $3, updated_at = $3 where id = $1",
    )
    .bind(person.as_uuid())
    .bind(start)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let text = reshuffle_text(
        tries,
        &name_in(&all_reps, from),
        &name_in(&all_reps, to.as_uuid()),
    );
    owner_entry_text(conn, studio, &[person.as_uuid()], now, &text).await?;
    system_audit(
        conn,
        "sales.owner_changed",
        "sales_person",
        Some(person.as_uuid()),
        json!({
            "from": from,
            "to": to,
            "reason": "no_answer",
            "person_id": person,
            "tries": tries,
        }),
        now,
    )
    .await?;
    people::hint_person(conn, studio, Some(to), person).await?;
    Ok(Reshuffle::Moved {
        from: UserId(from),
        to,
    })
}

// ---------------------------------------------------------------------------------------------
// "Later today"
// ---------------------------------------------------------------------------------------------

/// The follow-up day and time "Later today" sets for a person of `rep` (their zone, working
/// days and the studio's working hours and holidays).
pub async fn later_today(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    now: DateTime<Utc>,
) -> Result<(chrono::NaiveDate, chrono::NaiveTime), sqlx::Error> {
    let delay = settings::get::<LaterTodayKey>(conn, studio).await?;
    let (_, hours) = retry::rule_and_hours(conn, studio).await?;
    let rep_day = settings::rep_get::<RepDayKey>(conn, rep).await?;
    let zone = zone_or_default(Some(&rep_day.time_zone), None);
    let (days, _) = retry::working_days(conn, Some(rep), local_day(now, zone)).await?;
    Ok(later_rule(
        now,
        zone,
        &hours,
        delay.hours.clamp(1, 8),
        |d| days.is_working(d),
    ))
}

// ---------------------------------------------------------------------------------------------
// The closer
// ---------------------------------------------------------------------------------------------

/// After a status change from `from` to `to` (any context): when the lead reached DC and a
/// closer is set who does not own them yet, ask for the move. Returns whether a job was added.
pub async fn ask_closer(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    from: &str,
    to: &str,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    if !goes_to_closer(from, to) {
        return Ok(false);
    }
    let market = markets::person_market(conn, person)
        .await?
        .unwrap_or(Market::India);
    let Some(closer) = settings::get::<CloserKey>(conn, studio)
        .await?
        .for_market(market)
    else {
        return Ok(false);
    };
    let owner: Option<Option<Uuid>> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
            .bind(person.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    if owner.flatten() == Some(closer) {
        return Ok(false);
    }
    jobs::enqueue(
        conn,
        studio,
        CLOSER_JOB,
        &json!({ "person_id": person }),
        &format!("{CLOSER_JOB}:{person}:{}", now.timestamp_micros()),
        now,
    )
    .await
}

/// Give a lead at DC (with their company) to the closer of the lead's market (one per market,
/// 22 Dec 2026). Call it in the system context.
/// Nothing when no closer is set, the closer is no longer in sales, the lead has left DC, or
/// the closer owns them already. The rep who booked the meeting (the actor of the latest move
/// to MS, else the rep who had the lead) is kept as `sdr_id`; the lead is due today on the
/// closer's Today. Returns the closer when the lead moved.
pub async fn to_closer(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<Option<UserId>, sqlx::Error> {
    let market = markets::person_market(conn, person)
        .await?
        .unwrap_or(Market::India);
    let Some(closer) = settings::get::<CloserKey>(conn, studio)
        .await?
        .for_market(market)
    else {
        return Ok(None);
    };
    let Some(rep) = access::sales_reps(conn, studio)
        .await?
        .into_iter()
        .find(|r| r.user_id.as_uuid() == closer)
    else {
        return Ok(None);
    };
    // Had a meeting: a meeting time on the lead, or a meeting booked through the portal that
    // Google confirmed (the timeline line says "after the meeting" only then; a reservation
    // Google never confirmed is no meeting: sdr #8, round 4).
    let row: Option<(String, Option<Uuid>, Option<Uuid>, bool)> = sqlx::query_as(
        "select p.status, p.owner_id, p.company_id, \
           (p.meeting_at is not null or exists (select 1 from app.sales_meetings m \
              where m.person_id = p.id and m.state = 'booked' \
                and m.confirmed_at is not null)) \
         from app.sales_people p \
         where p.id = $1 and p.studio_id = $2 for update of p",
    )
    .bind(person.as_uuid())
    .bind(studio.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((status, owner, company, had_meeting)) = row else {
        return Ok(None);
    };
    if status != domain::sales::followups::DISCOVERY_DONE || owner == Some(closer) {
        return Ok(None);
    }
    let booked_by: Option<Uuid> = sqlx::query_scalar(
        "select actor_id from app.sales_timeline \
         where person_id = $1 and kind in ('status', 'call') and data ->> 'to' = 'MS' \
           and (data ->> 'from') is distinct from 'MS' and actor_id is not null \
         order by at desc, id desc limit 1",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let sdr = booked_by.or(owner);
    people::assign_person(conn, None, person, Some(rep.user_id), now).await?;
    let zone = zone_or_default(Some(&rep.time_zone), None);
    // Due today on the closer's Today, as a call: the SDR's own next action (an email, a reply
    // waited for, a later day) is not the closer's (sdr #3, round 4).
    sqlx::query(
        "update app.sales_people set sdr_id = coalesce($2, sdr_id), \
           follow_up_on = $3, follow_up_time = null, follow_up_action = 'call', \
           waiting_for = null, updated_at = $4 where id = $1",
    )
    .bind(person.as_uuid())
    .bind(sdr)
    .bind(local_day(now, zone))
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let moved: Vec<Uuid> = match company {
        Some(c) => {
            sqlx::query_scalar("select id from app.sales_people where company_id = $1")
                .bind(c)
                .fetch_all(&mut *conn)
                .await?
        }
        None => vec![person.as_uuid()],
    };
    owner_entry_text(
        conn,
        studio,
        &moved,
        now,
        &closer_text(&rep.name, had_meeting),
    )
    .await?;
    system_audit(
        conn,
        "sales.owner_changed",
        "sales_person",
        Some(person.as_uuid()),
        json!({
            "from": owner,
            "to": closer,
            "reason": "closer",
            "person_id": person,
            "sdr": sdr,
        }),
        now,
    )
    .await?;
    people::hint_person(conn, studio, Some(rep.user_id), person).await?;
    Ok(Some(rep.user_id))
}
