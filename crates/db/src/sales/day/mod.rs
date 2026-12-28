//! The rep's day (lane B): the two seams other lanes call (contract C4), the retry rule and the
//! parked list, Today, sharing out fresh leads, and cover for leave.

pub mod cover;
pub mod retry;
pub mod team;
pub mod today;
pub mod topup;

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::day::retry::{Retry, next_try};
use domain::sales::day::{local_day, same_half_day, zone_or_default};
use domain::sales::ids::SalesPersonId;
use domain::sales::status::{Lane, counts_tries};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::sales::people;

/// The person's retry state after an attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttemptOutcome {
    pub tries: i32,
    pub next_try_at: Option<DateTime<Utc>>,
    pub parked: bool,
    /// The tries ran out for the first time with this rep: a move to another rep was asked for
    /// (`followups::reshuffle`, run by a job; parked meanwhile, and for good when nobody fits).
    pub moving_on: bool,
}

/// (tries, owner, zone, country, parked at, reshuffled at, status, lane, next try, last try)
type AttemptRow = (
    i32,
    Option<Uuid>,
    Option<String>,
    Option<String>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    String,
    String,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
);

/// How a call's outcome left the lead, for [`record_call`] (B1, the owner, 24 Dec).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CallOutcome<'a> {
    pub connected: bool,
    /// The status before the call: it alone decides whether a miss is a try (tc #1). A lead
    /// nobody had reached counts the miss whatever the rep then sets; a lead someone qualified
    /// does not, even when the rep logs this miss as No response (from then on it is at NR).
    pub before: &'a str,
    /// The lead was closed before the call (round 6, 1.1: sdr #1, sdr #4). Its status then counts
    /// no try, whatever it is (Not contactable included): the lane after the write does not
    /// decide it. A miss that reopens it at an untouched status (No response) is a fresh start:
    /// try 1, and the retry the rule plans (or the day the rep set); one that reopens it at any
    /// other status (Call back on a Not interested lead) counts none.
    pub before_closed: bool,
    /// The outcome closed the lead: there is nothing left to try.
    pub closed: bool,
    /// The outcome set a next-action date (a call-back): that is what happens next, so the miss
    /// counts but no retry is planned (the count is kept; it still parks when this miss runs its
    /// tries out, B9). A lead already parked comes out of Parked with it (data #5, round 3): the
    /// day the rep set brings it back to Today, and its next miss parks it again.
    pub dated: bool,
    /// When the call was made. The half-day of the try and `last_try_at` go by it, so Change
    /// outcome the next morning judges the call by its own time, not the edit's (round 4, 1.5);
    /// the next retry is still planned from now.
    pub at: DateTime<Utc>,
}

/// Called by the wrap-up after every call (design §9.1). Connected: tries back to 0, no retry
/// date, out of Parked. Not connected: one more try, and the next try by the studio's retry
/// rule (the person's zone and working hours, the owner's working days and the studio's
/// holidays); the last try parks the lead. A miss on someone already parked counts, and they
/// stay parked. The first time a person's tries run out they move by themselves to another
/// rep: the park asks for it (a `day.reshuffle` job, see [`crate::sales::followups`]); a person
/// moved before stays parked. `RowNotFound` when the person is not visible.
///
/// Only an untouched lead counts tries (sdr #1, the owner, 23 Dec: UNKNOWN, FU, NR, NC,
/// [`counts_tries`]): a miss on a lead someone qualified (CB, MB, MS, FP, DC, CO...) is recorded
/// (`last_try_at`) but leaves its tries, retry and park as they are, so it never leaves its rep;
/// the team board tells the sales manager when its calls keep going unanswered. And at most one
/// try counts per lead per half-day (D11): a second miss in the same morning or afternoon on the
/// person's clock is recorded the same way. A miss that is no try never leaves a qualified lead
/// parked or with a retry date (data #2 and #5, round 3). The status read is the one the lead has
/// now: [`record_call`] judges by the status before the call. A closed lead (Not contactable, or
/// any status in the closed lane) counts no try and keeps no retry or park, whatever its status
/// (round 5, 1.1): the miss is only on record.
pub async fn record_attempt(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    connected: bool,
    now: DateTime<Utc>,
) -> Result<AttemptOutcome, sqlx::Error> {
    attempt(conn, studio, person, connected, None, now).await
}

/// [`record_attempt`] for a call whose outcome may have changed the status (the wrap-up): the
/// miss is a try when the lead was untouched *before* the call (B1, the owner, 24 Dec; tc #1). An
/// untouched lead the rep then moves on (Call back on a day, Mail brochure) counts the try and
/// keeps its count, with no retry planned, out of Parked (a qualified lead is never parked); one
/// the outcome closes counts none.
pub async fn record_call(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    call: CallOutcome<'_>,
    now: DateTime<Utc>,
) -> Result<AttemptOutcome, sqlx::Error> {
    attempt(conn, studio, person, call.connected, Some(call), now).await
}

async fn attempt(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    connected: bool,
    call: Option<CallOutcome<'_>>,
    now: DateTime<Utc>,
) -> Result<AttemptOutcome, sqlx::Error> {
    let row: Option<AttemptRow> = sqlx::query_as(
        "select tries, owner_id, time_zone, country::text, parked_at, reshuffled_at, status, \
           lane, next_try_at, last_try_at \
         from app.sales_people where id = $1 for update",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let (
        tries,
        owner,
        zone,
        country,
        parked_at,
        reshuffled_at,
        status,
        lane,
        next_try_at,
        last_try_at,
    ) = row.ok_or(sqlx::Error::RowNotFound)?;
    let owner = owner.map(UserId);
    let zone = zone_or_default(zone.as_deref(), country.as_deref());
    // When the call was made: a fresh call now, an earlier one when its outcome is changed.
    let at = call.map_or(now, |c| c.at);
    // Whether the miss is a try: judged on the status before the call when the caller knows it.
    // A lead closed now (Not contactable since 0144, or any status an Admin moved to the closed
    // lane) has nothing left to try: no try, no retry, no park (round 5, 1.1).
    let open = lane != Lane::Closed.as_str();
    let (counts, untouched_now, dated, fresh) = match call {
        None => (counts_tries(&status), counts_tries(&status), false, false),
        Some(c) => {
            // A closed lead the miss reopens at an untouched status starts again (round 6, 1.1).
            let fresh = c.before_closed && open && counts_tries(&status);
            (
                (counts_tries(c.before) && !c.before_closed && !c.closed) || fresh,
                counts_tries(&status),
                c.dated,
                fresh,
            )
        }
    };
    let (counts, untouched_now) = (counts && open, untouched_now && open);
    // A fresh start counts from nothing: the tries a closed lead may still carry, and its last
    // half-day, are not this lead's any more.
    let tries = if fresh { 0 } else { tries };
    // A miss that is not a try: the call is on record and the count stays. A lead someone has
    // qualified keeps no retry and is never parked (nothing would ever move it on), and a day the
    // outcome set is what happens next.
    let kept = untouched_now && !dated;
    let not_a_try = || AttemptOutcome {
        tries,
        next_try_at: next_try_at.filter(|_| kept),
        parked: parked_at.is_some() && kept,
        moving_on: false,
    };
    let outcome = if connected {
        AttemptOutcome {
            tries: 0,
            next_try_at: None,
            parked: false,
            moving_on: false,
        }
    } else if !counts || (tries > 0 && last_try_at.is_some_and(|t| same_half_day(t, at, zone))) {
        // A qualified lead, or a second miss in the same half-day.
        not_a_try()
    } else {
        let tries_after = tries.saturating_add(1);
        if !untouched_now {
            // Moved on by this outcome (B1): the try counts, and the lead stays with its rep, on
            // its Today (a qualified lead is never parked: nothing would ever move it on).
            AttemptOutcome {
                tries: tries_after,
                next_try_at: None,
                parked: false,
                moving_on: false,
            }
        } else if parked_at.is_some() {
            // Out of Parked when the rep set a day to try again (data #5).
            AttemptOutcome {
                tries: tries_after,
                next_try_at: None,
                parked: !dated,
                moving_on: false,
            }
        } else {
            let (rule, hours) = retry::rule_and_hours(conn, studio).await?;
            let (days, _) = retry::working_days(conn, owner, local_day(now, zone)).await?;
            let after = u8::try_from(tries_after).unwrap_or(u8::MAX);
            // Retries off (hotfix, 28 Dec): the try is on record, nothing more. No next try, no
            // park and no hand-on: the lead stays with its rep.
            let planned = rule
                .enabled
                .then(|| next_try(&rule, after, now, zone, &hours, |d| days.is_working(d)));
            match planned {
                None => AttemptOutcome {
                    tries: tries_after,
                    next_try_at: None,
                    parked: false,
                    moving_on: false,
                },
                Some(Retry::At(at)) => AttemptOutcome {
                    tries: tries_after,
                    // A call-back set by the outcome is what happens next: no retry as well.
                    next_try_at: (!dated).then_some(at),
                    parked: false,
                    moving_on: false,
                },
                Some(Retry::Park) => AttemptOutcome {
                    tries: tries_after,
                    next_try_at: None,
                    parked: true,
                    moving_on: reshuffled_at.is_none() && owner.is_some(),
                },
            }
        }
    };
    sqlx::query(
        "update app.sales_people set tries = $2, next_try_at = $3, last_try_at = $4, \
           parked_at = case when $5 then coalesce(parked_at, $6) end, updated_at = $6 \
         where id = $1",
    )
    .bind(person.as_uuid())
    .bind(outcome.tries)
    .bind(outcome.next_try_at)
    .bind(at)
    .bind(outcome.parked)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    if outcome.moving_on {
        crate::sales::followups::ask_reshuffle(conn, studio, person, now).await?;
    }
    people::hint_person(conn, studio, owner, person).await?;
    Ok(outcome)
}

/// The person after `after` in the rep's Today order (sections in order, inside working hours
/// first), skipping people already worked for now (called or tried after they came into their
/// section: [`today::TodayData::worked`]; a call-back promised for later today is still to make)
/// and calls held back for calling hours. When `after` is no longer on the list (the wrap-up just
/// took them off), the first person not yet worked.
pub async fn next_in_today(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    after: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<Option<SalesPersonId>, sqlx::Error> {
    let data = today::build(conn, studio, rep, now, today::SECTION_CAP).await?;
    let done = data.worked_ids();
    // A call held back for calling hours is not the next one to make.
    let data_ref = &data;
    let held: std::collections::HashSet<Uuid> = data
        .ordered(now)
        .into_iter()
        .flat_map(|(key, _, rows)| {
            rows.into_iter()
                .filter(move |r| data_ref.calls_from(key, r, now).is_some())
                .map(|r| r.person_id)
        })
        .collect();
    let walk = data.walk(now);
    let open = |id: &&Uuid| **id != after.as_uuid() && !done.contains(*id) && !held.contains(*id);
    let next = match walk.iter().position(|id| *id == after.as_uuid()) {
        Some(i) => walk[i + 1..]
            .iter()
            .find(open)
            .or_else(|| walk[..i].iter().find(open)),
        None => walk.iter().find(open),
    };
    Ok(next.copied().map(SalesPersonId))
}
