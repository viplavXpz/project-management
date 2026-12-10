//! The wrap-up after a call (design §8.2), in one transaction: the call, the status, the retry
//! state and one timeline entry. Whatever refuses, nothing is saved.

use chrono::{DateTime, Duration, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::crm::wrapup::{WrapUpError, plan, summary_text};
use domain::sales::ids::{SalesCallId, SalesPersonId};
use domain::sales::status::{Lane, StatusError, apply_status, plain_change};
use domain::sales::timeline::{EntryKind, NewEntry};
use domain::sales::wrapup::{CallSource, WrapUp};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::status::{StatusFail, check_reason, write_status};
use crate::sales::calls::{self, CallResult, Direction, NewCall};
use crate::sales::{day, people, timeline};

/// A repeat of the same phone-call wrap-up inside this window is the same click sent twice.
const SAME_CLICK: Duration = Duration::seconds(60);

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
}

fn valid_e164(s: &str) -> bool {
    let b = s.as_bytes();
    (8..=16).contains(&b.len())
        && b[0] == b'+'
        && b[1] != b'0'
        && b[1..].iter().all(u8::is_ascii_digit)
}

/// Wrap up a call. `actor` is the rep (or the lead) saving the card.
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
    let row: Option<(String, Option<Uuid>)> =
        sqlx::query_as("select status, owner_id from app.sales_people where id = $1 for update")
            .bind(person.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let Some((current, owner)) = row else {
        return Err(WrapUpFail::NotFound);
    };
    // Visibility is decided here, once: a covering rep keeps the covered person to the end of
    // this wrap-up even when the new follow-up or retry falls after the cover.
    super::status::hold_cover(conn, person).await?;
    let mut plan = plan(&current, w)?;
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
    if let Some(req) = &plan.status {
        plain_change(&current, &req.code)?;
        let def = people::status_def(conn, &req.code)
            .await?
            .ok_or(StatusError::UnknownStatus)?;
        check_reason(&current, &def, req)?;
        status_write = Some(apply_status(&def, req)?);
    }
    let after = status_write
        .as_ref()
        .map_or(current.as_str(), |s| s.code.as_str())
        .to_string();

    // The call.
    let main_phone: Option<String> = sqlx::query_scalar(
        "select e164 from app.sales_phones where person_id = $1 and is_main and valid limit 1",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let number = w
        .number_e164
        .as_deref()
        .map(str::trim)
        .filter(|n| valid_e164(n))
        .map(str::to_string)
        .or(main_phone);
    let fingerprint = format!(
        "{}|{}|{}|{}",
        w.connected,
        after,
        plan.remark.as_deref().unwrap_or(""),
        number.as_deref().unwrap_or("")
    );
    let call_id = match w.call_id {
        Some(call) => call,
        None => {
            if w.source != CallSource::Phone {
                return Err(WrapUpFail::CallRequired);
            }
            let again: bool = sqlx::query_scalar(
                "select exists (select 1 from app.sales_timeline \
                 where person_id = $1 and kind = 'call' and actor_id = $2 and at > $3 \
                   and data ->> 'fp' = $4)",
            )
            .bind(person.as_uuid())
            .bind(actor.as_uuid())
            .bind(now - SAME_CLICK)
            .bind(&fingerprint)
            .fetch_one(&mut *conn)
            .await?;
            if again {
                return Err(WrapUpFail::AlreadyWrappedUp);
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
    let outcome = day::record_attempt(conn, studio, person, w.connected, now).await?;
    // A lead reaching DC goes to the closer, when one is set.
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
                "lost_reason": lost_reason,
                "fp": fingerprint,
            }),
            ref_id: Some(call_id.as_uuid()),
        },
    )
    .await?;
    calls::mark_wrapped_up(conn, SalesCallId(call_id.as_uuid()), entry, now).await?;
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
    })
}
