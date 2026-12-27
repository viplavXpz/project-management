//! The wrap-up after a call (design §8.2), in one transaction: the call, the status, the retry
//! state and one timeline entry. Whatever refuses, nothing is saved.

use chrono::{DateTime, Duration, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::crm::wrapup::{CALL_BACK, WrapUpError, plan, summary_text};
use domain::sales::day::{half_day_start, local_day, same_half_day, zone_or_default};
use domain::sales::ids::{SalesCallId, SalesPersonId};
use domain::sales::status::{
    Lane, SetStatus, StatusError, apply_status, is_no_answer, missed_call_back, missed_next_action,
    plain_change, spend_on_answer, spent_call_back,
};
use domain::sales::timeline::{EntryKind, NewEntry};
use domain::sales::wrapup::{CallSource, WrapUp};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::numbers;
use super::status::{StatusFail, change_status, with_reason, write_status};
use crate::sales::calls::{self, CallResult, Direction, NewCall};
use crate::sales::people::Before;
use crate::sales::{day, people, timeline};

#[derive(Debug, thiserror::Error)]
pub enum WrapUpFail {
    /// The person or the call is not there, or not the caller's to see (404).
    #[error("not found")]
    NotFound,
    /// This call was already wrapped up (409).
    #[error("already_wrapped_up")]
    AlreadyWrappedUp,
    #[error("{0}")]
    Plan(#[from] WrapUpError),
    #[error("{0}")]
    Status(#[from] StatusFail),
    /// A browser call must name its call (422).
    #[error("call_required")]
    CallRequired,
    /// A phone call needs a number: none sent and none on the person (422).
    #[error("number_required")]
    NumberRequired,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl From<StatusError> for WrapUpFail {
    fn from(e: StatusError) -> Self {
        WrapUpFail::Status(StatusFail::Status(e))
    }
}

/// What the wrap-up answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrapUpDone {
    pub next_person: Option<SalesPersonId>,
    pub tries: i32,
    pub next_try_at: Option<DateTime<Utc>>,
    pub parked: bool,
    /// The tries ran out for the first time: the person moves to another rep (when one fits).
    pub moving_on: bool,
    /// The follow-up the person has after the call (the day and time "Later today" chose).
    pub follow_up_on: Option<chrono::NaiveDate>,
    pub follow_up_time: Option<chrono::NaiveTime>,
    /// The same "Call from my phone" press saved again: nothing was written, this is the lead as
    /// the first save left it.
    pub replayed: bool,
    /// The lead has no mobile number, so this outcome closed it as No number found (an untouched
    /// status with only office lines: the owner, 23 Dec).
    pub closed_no_mobile: bool,
}

/// The number a call is put on: the main number, else (a lead left with only office lines,
/// which the rep is not stopped from saving: they reach it through the office) the first number
/// that reads as one. One query for the wrap-up and a status set by hand.
async fn call_number(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "select e164 from app.sales_phones where person_id = $1 and valid \
         order by (is_main and usable) desc, usable desc, created_at, id limit 1",
    )
    .bind(person.as_uuid())
    .fetch_optional(conn)
    .await
}

/// The phone call this press already saved, if any: its key, scoped to the rep.
async fn saved_press(conn: &mut PgConnection, rep: UserId, key: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.sales_calls \
         where rep_id = $1 and client_key = $2 and wrapped_up_at is not null)",
    )
    .bind(rep.as_uuid())
    .bind(key)
    .fetch_one(conn)
    .await
}

/// The answer to a press saved before: the lead as it is now, nothing written.
async fn replay(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<WrapUpDone, WrapUpFail> {
    type Row = (
        i32,
        Option<DateTime<Utc>>,
        bool,
        Option<chrono::NaiveDate>,
        Option<chrono::NaiveTime>,
        bool,
    );
    let (tries, next_try_at, parked, follow_up_on, follow_up_time, closed_no_mobile): Row =
        sqlx::query_as(
            "select tries, next_try_at, parked_at is not null, follow_up_on, follow_up_time, \
               status = 'NNF' and lost_reason is not distinct from $2 \
             from app.sales_people where id = $1",
        )
        .bind(person.as_uuid())
        .bind(domain::sales::crm::numbers::NO_MOBILE)
        .fetch_one(&mut *conn)
        .await?;
    let next = day::next_in_today(conn, studio, actor, person, now).await?;
    Ok(WrapUpDone {
        next_person: next,
        tries,
        next_try_at,
        parked,
        moving_on: false,
        follow_up_on,
        follow_up_time,
        replayed: true,
        closed_no_mobile,
    })
}

fn valid_e164(s: &str) -> bool {
    let b = s.as_bytes();
    (8..=16).contains(&b.len())
        && b[0] == b'+'
        && b[1] != b'0'
        && b[1..].iter().all(u8::is_ascii_digit)
}

/// How long after a call through the portal a status set by hand is taken to be about it.
const SAME_CALL_MINUTES: i64 = 30;

/// When `actor`'s latest call to `person` started, if it was in the last 30 minutes: a status
/// set now is about that call, which is already on record.
pub async fn recent_call(
    conn: &mut PgConnection,
    person: SalesPersonId,
    actor: UserId,
    now: DateTime<Utc>,
) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    sqlx::query_scalar(
        "select max(started_at) from app.sales_calls \
         where person_id = $1 and rep_id = $2 and started_at > $3",
    )
    .bind(person.as_uuid())
    .bind(actor.as_uuid())
    .bind(now - Duration::minutes(SAME_CALL_MINUTES))
    .fetch_one(conn)
    .await
}

/// A lead someone has qualified: open, at a status that counts no tries (CB, MB, MS, FP, DC...).
/// A miss never changes its status. The open-lead test is [`people::may_retry`]'s (round 5, 1.1).
fn qualified(status: &str, lane: &str) -> bool {
    !people::may_retry(status, lane) && lane != Lane::Closed.as_str()
}

/// An outcome set by hand on one lead (Log outcome on the lead page, a table cell). Reps call
/// from their own phones and only set the status, so a change of status is saved as that call
/// (the owner, 22 Dec): it goes through [`wrap_up`] as "Call from my phone", not answered for a
/// no-answer status and answered for any other, with the call's history entry, record and try.
///
/// It is a plain [`change_status`], with no call, when an answered status stays as it was (a new
/// date from the table's cell or Set next action), when the lead has no main number to call, or
/// when the actor has a call to them in the last 30 minutes (that call is already on record). The
/// same answered status saved with Log outcome (`req.log_outcome`) is the rep's call from their
/// phone, so it is a call like a changed one (round 4, 1.3: B12, D11). A no-answer status set
/// again (NR on a lead at NR, after another try from the rep's phone) is a call and a try, so the
/// lead moves on to its next try and, in the end, parks; so is MS logged within 30 minutes of the rep booking the meeting
/// (the booking already set MS, but the call it came of is not on record yet). Bulk changes and
/// the system's own do not come through here. The history entry of a change with no call says so
/// (`no_call`), so My numbers does not count it.
///
/// An open no-answer status (No response) on a lead someone has qualified (DC, CB, MB, FP...) is
/// an unanswered call and nothing more (sdr #1, round 3): the status stays, as the No answer form keeps it, so the lead
/// never drops to NR, parks and goes to another rep. A closed lead (NI, NNF, Lost...) set to No
/// response reopens at NR, as before round 3 (round 4, 1.4), as a fresh start: try 1 and the
/// rule's retry, so it is on its rep's Today (round 6, 1.1). "Later today" (`req.later_today`, a
/// CB) gets its day and time from the server's own rule on either path (sdr #5). Either way, an untouched
/// lead with only office lines then closes as NNF ([`numbers::settle`]): true when it did.
pub async fn status_by_hand(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    person: SalesPersonId,
    req: &SetStatus,
    now: DateTime<Utc>,
) -> Result<bool, WrapUpFail> {
    // Locked, so that two saves at once make one call.
    let row: Option<(String, String, Option<Uuid>)> = sqlx::query_as(
        "select status, lane, owner_id from app.sales_people where id = $1 for update",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let (current, current_lane, owner) = row.ok_or(WrapUpFail::NotFound)?;
    // A meeting status on a lead with a booked meeting takes the booking's time (round 7, 1.2).
    let booked = people::with_booked_time(conn, person, req, now).await?;
    let req = booked.as_ref().unwrap_or(req);
    if req.later_today && req.code != CALL_BACK {
        return Err(WrapUpError::LaterTodayOtherStatus.into());
    }
    let connected = !is_no_answer(&req.code);
    let since = now - Duration::minutes(SAME_CALL_MINUTES);
    // The actor's latest call to them in the last 30 minutes, if any.
    let last_call = recent_call(conn, person, actor, now).await?;
    let called = last_call.is_some();
    // An open no-answer status (No response; Not contactable where an Admin made it open) on a
    // qualified lead (open, at a status that counts no tries): the miss is recorded (unless a
    // call is on record already), and the status stays. A closed lead is not qualified: it goes
    // on and reopens (round 4, 1.4). A closed no-answer status (Not contactable) closes it.
    if !connected
        && qualified(&current, &current_lane)
        && people::status_def(conn, &req.code)
            .await?
            .is_some_and(|d| d.lane != Lane::Closed)
    {
        if !called && let Some(number) = call_number(conn, person).await? {
            let w = WrapUp {
                call_id: None,
                source: CallSource::Phone,
                connected: false,
                number_e164: Some(number),
                status: None,
                remark: None,
                later_today: false,
                client_key: None,
            };
            let done = wrap_up(conn, studio, actor, person, &w, now).await?;
            return Ok(done.closed_no_mobile);
        }
        return Ok(false);
    }
    // NR again after NR is another unanswered try; CB again after CB only moves the date, unless
    // it is saved with Log outcome (round 4, 1.3). MS logged just after this rep booked the
    // meeting (the booking set MS) is the call it came of.
    let booked_now = current == req.code
        && connected
        && sqlx::query_scalar::<_, bool>(
            "select exists (select 1 from app.sales_timeline \
             where person_id = $1 and actor_id = $2 and kind = 'meeting' and at > $3)",
        )
        .bind(person.as_uuid())
        .bind(actor.as_uuid())
        .bind(since)
        .fetch_one(&mut *conn)
        .await?;
    let new_outcome = current != req.code || !connected || booked_now || req.log_outcome;
    if new_outcome
        && !called
        && let Some(number) = call_number(conn, person).await?
    {
        let w = WrapUp {
            call_id: None,
            source: CallSource::Phone,
            connected,
            number_e164: Some(number),
            status: Some(req.clone()),
            remark: None,
            later_today: req.later_today,
            client_key: None,
        };
        let done = wrap_up(conn, studio, actor, person, &w, now).await?;
        return Ok(done.closed_no_mobile);
    }
    // "Later today" with no call: the same rule as after a call, on the clock of the rep whose
    // Today it lands on.
    let mut req = req.clone();
    // An answered outcome with no follow-up spends a call due today or earlier (round 7, 1.1).
    if connected
        && (current != req.code || req.log_outcome)
        && let Some(before) = people::before_of(conn, person).await?
    {
        spend_on_connected(conn, person, &before, &mut req, now).await?;
    }
    if req.later_today {
        let rep = owner.map_or(actor, UserId);
        let (on, at) = crate::sales::followups::later_today(conn, studio, rep, now).await?;
        req.follow_up_on = Some(on);
        req.follow_up_time = Some(at);
    }
    let change = change_status(conn, actor, person, &req, now).await?;
    people::mark_no_call(conn, change.timeline_id).await?;
    // An answered outcome answers the lead's reply too (audit 23 Dec): up to the start of a call
    // on record (tc #6, sdr #10), so a reply that came after the call still waits. Saved with Log
    // outcome it is the rep's call from their phone, so it answers every reply up to now (B11, the
    // owner, 25 Dec); a new date from the table's cell or Set next action answers none.
    if connected
        && let Some(upto) = if req.log_outcome {
            Some(now)
        } else {
            last_call
        }
    {
        crate::sales::inbox::clear_replies(conn, person, upto).await?;
    }
    // Said to be unanswered just after an answered call: no second call, but the lead must not
    // be left with no next try. A call still to be wrapped up will set it.
    if change.from != change.to && called && !connected {
        // A lead the change closed (Not contactable) has nothing left to try (round 5, 1.1).
        let stranded: bool = sqlx::query_scalar(
            "select exists (select 1 from app.sales_people \
               where id = $1 and next_try_at is null and parked_at is null \
                 and lane <> 'closed') \
             and not exists (select 1 from app.sales_calls \
               where person_id = $1 and rep_id = $2 and started_at > $3 \
                 and wrapped_up_at is null)",
        )
        .bind(person.as_uuid())
        .bind(actor.as_uuid())
        .bind(since)
        .fetch_one(&mut *conn)
        .await?;
        if stranded {
            let outcome = day::record_attempt(conn, studio, person, false, now).await?;
            if outcome.parked || outcome.moving_on {
                people::mark_handed_on(conn, change.timeline_id).await?;
            }
        }
    }
    // An untouched lead with no number to call is not left open (the owner, 23 Dec).
    let settled = numbers::settle(conn, Some(actor), person, false, now).await?;
    Ok(settled == numbers::Settled::Closed)
}

/// A call logged by hand as unanswered, when the rep already had an unanswered one to the same
/// lead in this half-day, logged by hand or made through the portal: kept, but not counted again
/// (D11, the owner, 23 Dec: at most one counted try per lead per half-day). The half-day is the
/// lead's, as for its tries (`day::record_attempt`), so the two never disagree (data #2, sdr #11).
/// Every count of dials reads `counted`. `at` is when the call was made (Change outcome can turn
/// an earlier call into a miss: data #7, round 3). Only a call logged by hand is uncounted: a call
/// made through the portal always counts (round 4, 1.5).
pub(super) async fn uncount_repeat(
    conn: &mut PgConnection,
    actor: UserId,
    person: SalesPersonId,
    call: SalesCallId,
    at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let (zone, country): (Option<String>, Option<String>) =
        sqlx::query_as("select time_zone, country::text from app.sales_people where id = $1")
            .bind(person.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    let since = half_day_start(at, zone_or_default(zone.as_deref(), country.as_deref()));
    sqlx::query(
        "update app.sales_calls set counted = false where id = $1 and source = 'phone' \
           and exists ( \
           select 1 from app.sales_calls e where e.person_id = $2 and e.rep_id = $3 \
             and e.id <> $1 and e.direction = 'out' and e.counted \
             and e.result is distinct from 'answered' and e.started_at >= $4 \
             and e.started_at <= $5)",
    )
    .bind(call.as_uuid())
    .bind(person.as_uuid())
    .bind(actor.as_uuid())
    .bind(since)
    .bind(at)
    .execute(conn)
    .await?;
    Ok(())
}

/// A plain miss on an open lead nobody has reached, on or after the day of its call-back: that
/// call was the call-back, so the day is dropped and the retry rule takes over (round 4, 1.1).
/// `before` is the lead before the call, `at` when the call was made (the lead's today and
/// half-day are judged by it). A miss that is no try (a second one in the lead's half-day, D11)
/// leaves the call-back as it is (round 5, 1.5): it would plan no retry either, and the lead
/// would drop off every Today with nothing planned. A closed lead has no call-back to spend.
pub(super) async fn spend_due_call_back(
    conn: &mut PgConnection,
    person: SalesPersonId,
    before: &Before,
    connected: bool,
    req: &mut SetStatus,
    at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if connected
        || !people::may_retry(&before.status, &before.lane)
        || before.follow_up_on.is_none()
    {
        return Ok(());
    }
    let (zone, country): (Option<String>, Option<String>) =
        sqlx::query_as("select time_zone, country::text from app.sales_people where id = $1")
            .bind(person.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    let zone = zone_or_default(zone.as_deref(), country.as_deref());
    // The same test as the try's own (`day::record_call`): a second miss in the half-day.
    if before.tries > 0
        && before
            .last_try_at
            .is_some_and(|t| same_half_day(t, at, zone))
    {
        return Ok(());
    }
    let today = local_day(at, zone);
    if spent_call_back(
        &before.status,
        connected,
        req,
        before.follow_up_on,
        before.follow_up_action.as_deref(),
        today,
    ) {
        req.keep_next_action = Some(false);
    }
    Ok(())
}

/// An answered call to a status with no follow-up (FOK, DC without a closer...): a call due on or
/// before the lead's today was this call, so it is spent (round 7, 1.1; the booking's rule of
/// round 6, 3.8). `before` is the lead before the call.
pub(super) async fn spend_on_connected(
    conn: &mut PgConnection,
    person: SalesPersonId,
    before: &Before,
    req: &mut SetStatus,
    at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if before.follow_up_on.is_none() {
        return Ok(());
    }
    let Some(def) = people::status_def(conn, &req.code).await? else {
        return Ok(());
    };
    let (zone, country): (Option<String>, Option<String>) =
        sqlx::query_as("select time_zone, country::text from app.sales_people where id = $1")
            .bind(person.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
    let today = local_day(at, zone_or_default(zone.as_deref(), country.as_deref()));
    spend_on_answer(
        &def,
        req,
        before.follow_up_on,
        before.follow_up_action.as_deref(),
        today,
    );
    Ok(())
}

/// Wrap up a call. `actor` is the rep (or the lead) saving the card. An untouched working lead
/// with only office lines (no number to call) is saved, then closes as NNF
/// ([`numbers::settle`]); a lead moved on stays open, followed up by email.
pub async fn wrap_up(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    person: SalesPersonId,
    w: &WrapUp,
    now: DateTime<Utc>,
) -> Result<WrapUpDone, WrapUpFail> {
    // One wrap-up of a person at a time; also the visibility check: an invisible person is 404
    // before anything else is touched.
    let row: Option<(String, String, Option<Uuid>)> = sqlx::query_as(
        "select status, lane, owner_id from app.sales_people where id = $1 for update",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((current, current_lane, owner)) = row else {
        return Err(WrapUpFail::NotFound);
    };
    // The same press sent twice (a double click, a retry after a reload): the first save stands.
    if w.source == CallSource::Phone
        && let Some(key) = w.client_key
        && saved_press(conn, actor, key).await?
    {
        return replay(conn, studio, actor, person, now).await;
    }
    // Visibility is decided here, once: a covering rep keeps the covered person to the end of
    // this wrap-up even when the new follow-up or retry falls after the cover.
    super::status::hold_cover(conn, person).await?;
    // The lead as it was, so this outcome can be changed or undone (CRM feedback, 14 Dec).
    let snapshot = people::before_of(conn, person).await?;
    let mut plan = plan(&current, w)?;
    // "Call back on…" after a miss on a lead nobody has reached: it stays at, or goes back to, No
    // response with that day (B9, the owner, 25 Dec; Not contactable too, round 6, 1.1).
    if let Some(kept) = plan
        .status
        .as_ref()
        .and_then(|s| missed_call_back(&current, w.connected, s))
    {
        plan.status = Some(kept);
    }
    // "Call back on…" after a miss on a lead someone has qualified: only the next action is set;
    // the status, its meeting and the meeting's reminders stay (round 4, 1.2).
    let next_only = match &plan.status {
        Some(s) if !w.connected => people::status_def(conn, &current)
            .await?
            .and_then(|d| missed_next_action(&d, false, s)),
        _ => None,
    };
    // A plain miss on the day of the call-back spends it (round 4, 1.1); so does an answer to a
    // status with no follow-up (round 7, 1.1).
    if let Some(req) = plan.status.as_mut()
        && let Some(before) = &snapshot
    {
        spend_due_call_back(conn, person, before, w.connected, req, now).await?;
        if w.connected {
            spend_on_connected(conn, person, before, req, now).await?;
        }
    }
    // A meeting status on a lead with a booked meeting takes the booking's time (round 7, 1.2).
    if let Some(req) = plan.status.as_mut()
        && let Some(timed) = people::with_booked_time(conn, person, req, now).await?
    {
        *req = timed;
    }
    // "Later today": a call-back a few hours on, on the clock of the rep whose Today it lands on.
    if plan.later_today
        && let Some(cb) = plan.status.as_mut()
    {
        let rep = owner.map_or(actor, UserId);
        let (on, at) = crate::sales::followups::later_today(conn, studio, rep, now).await?;
        cb.follow_up_on = Some(on);
        cb.follow_up_time = Some(at);
    }

    // A named call must be this person's and not yet wrapped up (before anything is judged).
    if let Some(call) = w.call_id {
        let known: Option<(Option<Uuid>, Option<DateTime<Utc>>)> = sqlx::query_as(
            "select person_id, wrapped_up_at from app.sales_calls where id = $1 for update",
        )
        .bind(call.as_uuid())
        .fetch_optional(&mut *conn)
        .await?;
        let Some((call_person, wrapped)) = known else {
            return Err(WrapUpFail::NotFound);
        };
        if call_person != Some(person.as_uuid()) {
            return Err(WrapUpFail::NotFound);
        }
        if wrapped.is_some() {
            return Err(WrapUpFail::AlreadyWrappedUp);
        }
    }

    // Validate the status before anything is written.
    let mut status_write = None;
    if let Some(sw) = next_only {
        status_write = Some(sw);
    } else if let Some(req) = &plan.status {
        plain_change(&current, &req.code)?;
        let def = people::status_def(conn, &req.code)
            .await?
            .ok_or(StatusError::UnknownStatus)?;
        let req = with_reason(&current, &def, req)?;
        let mut sw = apply_status(&def, &req)?;
        // The meeting lane's time and next action, as written, so the entry says so (round 7).
        people::settle_meeting(conn, person, &mut sw, now).await?;
        // A lead nobody had reached that the rep moves on after a miss keeps its count (B1, the
        // owner, 24 Dec): the new status does not start its tries again, the miss is one more. A
        // closed lead (Not contactable) the miss reopens starts again (round 5, 1.1).
        if !w.connected && people::may_retry(&current, &current_lane) && sw.lane != Lane::Closed {
            sw.reset_retry = false;
        }
        status_write = Some(sw);
        // Mail brochure and Meeting scheduled need the client's email: the one typed in the
        // outcome form is saved with this wrap-up (owner's decision, 23 Dec).
        crate::sales::email::take_email(conn, person, &req, now)
            .await
            .map_err(StatusFail::from)?;
    }
    let after = status_write
        .as_ref()
        .map_or(current.as_str(), |s| s.code.as_str())
        .to_string();

    let main_phone = call_number(conn, person).await?;
    let number = w
        .number_e164
        .as_deref()
        .map(str::trim)
        .filter(|n| valid_e164(n))
        .map(str::to_string)
        .or(main_phone);
    let call_id = match w.call_id {
        Some(call) => call,
        None => {
            if w.source != CallSource::Phone {
                return Err(WrapUpFail::CallRequired);
            }
            let number = number.clone().ok_or(WrapUpFail::NumberRequired)?;
            let call = calls::start(
                conn,
                &NewCall {
                    studio,
                    person: Some(person),
                    rep: actor,
                    direction: Direction::Out,
                    source: CallSource::Phone,
                    number_e164: number,
                    provider: None,
                    provider_call_id: None,
                    started_at: now,
                },
            )
            .await?;
            calls::finish(
                conn,
                call,
                &CallResult {
                    result: if w.connected { "answered" } else { "no_answer" }.into(),
                    answered_at: w.connected.then_some(now),
                    ended_at: Some(now),
                    duration_s: None,
                    talk_s: None,
                    provider_raw: None,
                },
            )
            .await?;
            if let Some(key) = w.client_key {
                sqlx::query("update app.sales_calls set client_key = $2 where id = $1")
                    .bind(call.as_uuid())
                    .bind(key)
                    .execute(&mut *conn)
                    .await?;
            }
            if !w.connected {
                uncount_repeat(conn, actor, person, call, now).await?;
            }
            call
        }
    };

    // The status, the retry state, the one timeline entry.
    if let Some(sw) = &status_write {
        write_status(conn, person, sw, &current, now)
            .await
            .map_err(|e| {
                // Removed while this wrap-up waited for it (the removal holds its row).
                if super::status::is_status_gone(&e) {
                    WrapUpFail::from(StatusError::UnknownStatus)
                } else {
                    WrapUpFail::Db(e)
                }
            })?;
    }
    let outcome = day::record_call(
        conn,
        studio,
        person,
        day::CallOutcome {
            connected: w.connected,
            before: &current,
            before_closed: current_lane == Lane::Closed.as_str(),
            closed: status_write
                .as_ref()
                .is_some_and(|s| s.lane == Lane::Closed && s.code != current),
            dated: status_write
                .as_ref()
                .is_some_and(|s| s.follow_up_on.is_some()),
            at: now,
        },
        now,
    )
    .await?;
    // A connected call answers the lead's reply, up to the call's start (audit 23 Dec).
    if w.connected {
        let started: DateTime<Utc> =
            sqlx::query_scalar("select started_at from app.sales_calls where id = $1")
                .bind(call_id.as_uuid())
                .fetch_one(&mut *conn)
                .await?;
        crate::sales::inbox::clear_replies(conn, person, started).await?;
    }
    // A lead reaching DC goes to the closer, when one is set.
    let asked_closer =
        crate::sales::followups::ask_closer(conn, studio, person, &current, &after, now).await?;
    // The names of the day go with the entry: a later rename leaves it as it was written.
    let names = people::status_names(conn).await?;
    let (from_label, to_label) = (names.label(&current), names.label(&after));
    let summary = summary_text(
        &to_label,
        w.connected,
        plan.remark.as_deref(),
        outcome.tries,
    );
    // A close carries its reason, so Numbers count it as "not going ahead" (review finding C3).
    let lost_reason = status_write
        .as_ref()
        .filter(|s| s.lane == Lane::Closed && s.code != current)
        .and_then(|s| s.lost_reason.clone());
    let entry = timeline::add(
        conn,
        studio,
        &NewEntry {
            person,
            at: now,
            actor: Some(actor),
            kind: EntryKind::Call,
            summary,
            data: json!({
                "connected": w.connected,
                "source": w.source.as_str(),
                "from": current,
                "to": after,
                "from_label": from_label,
                "to_label": to_label,
                "remark": plan.remark,
                "follow_up_on": status_write.as_ref().and_then(|s| s.follow_up_on),
                "follow_up_time": status_write.as_ref().and_then(|s| s.follow_up_time),
                "follow_up_action": status_write
                    .as_ref()
                    .and_then(|s| s.follow_up_action.map(|a| a.as_str())),
                "waiting_for": status_write.as_ref().and_then(|s| s.waiting_for.clone()),
                "meeting_at": status_write.as_ref().and_then(|s| s.meeting_at),
                "lost_reason": lost_reason,
                "attempt": outcome.tries,
                "before": snapshot,
                "handed_on": asked_closer || outcome.parked || outcome.moving_on,
            }),
            ref_id: Some(call_id.as_uuid()),
        },
    )
    .await?;
    calls::mark_wrapped_up(conn, SalesCallId(call_id.as_uuid()), entry, now).await?;
    // An untouched lead with no number to call is not left open (the owner, 23 Dec).
    let settled = numbers::settle(conn, Some(actor), person, false, now).await?;
    people::hint_person(conn, studio, owner.map(UserId), person).await?;
    let next = day::next_in_today(conn, studio, actor, person, now).await?;
    Ok(WrapUpDone {
        next_person: next,
        tries: outcome.tries,
        next_try_at: outcome.next_try_at,
        parked: outcome.parked,
        moving_on: outcome.moving_on,
        follow_up_on: status_write.as_ref().and_then(|s| s.follow_up_on),
        follow_up_time: status_write.as_ref().and_then(|s| s.follow_up_time),
        replayed: false,
        closed_no_mobile: settled == numbers::Settled::Closed,
    })
}
