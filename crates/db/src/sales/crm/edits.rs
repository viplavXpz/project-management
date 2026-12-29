//! Edit and delete your own history entries (CRM feedback, 14 Dec), "like Slack": no time limit,
//! only the author, nobody else's (the sales lead and Admins included).
//!
//! - A note: its text is edited; it can be deleted.
//! - An outcome (a call's wrap-up or a logged status change): its note is always editable. The
//!   latest one can also be changed (status, Answered or No answer) or deleted, which puts the
//!   lead back as it was just before it (`data.before`), when nothing changed the lead since.
//! - A call the browser phone made really rang: its outcome can be changed, never deleted.
//! - Anything else (email, WhatsApp, meeting, import, owner move, next action) is not edited.
//!
//! A deleted note or outcome is gone from the history; an audit entry written in the same
//! transaction keeps its words ([`trace_deleted`]).

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::crm::wrapup::{plan, summary_text};
use domain::sales::ids::{SalesCallId, SalesPersonId};
use domain::sales::status::{
    Lane, SetStatus, StatusError, apply_status, missed_call_back, missed_next_action, plain_change,
};
use domain::sales::wrapup::{CallSource, WrapUp};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use super::status::{StatusFail, with_reason};
use crate::audit::{self, AuditEntry};
use crate::sales::day;
use crate::sales::people::{self, Before};
use crate::sales::timeline::{ENTRY_COLS, EntryRow};

/// Why an edit or a delete is refused.
#[derive(Debug, thiserror::Error)]
pub enum EditFail {
    /// Not there, or not the caller's to see (404).
    #[error("not found")]
    NotFound,
    /// Someone else's entry (403 `not_your_entry`).
    #[error("not_your_entry")]
    NotYours,
    /// This kind of entry, or this change of it, cannot be made (409 `cannot_edit`).
    #[error("cannot_edit")]
    CannotEdit,
    /// A browser call's outcome is changed, never deleted (409 `real_call`).
    #[error("real_call")]
    RealCall,
    /// The lead was closed by the no-mobile rule, which a rep cannot undo (409
    /// `closed_by_rule`): it comes back when a mobile number is added.
    #[error("closed_by_rule")]
    ClosedByRule,
    #[error("{0}")]
    Status(#[from] StatusFail),
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

impl From<StatusError> for EditFail {
    fn from(e: StatusError) -> Self {
        EditFail::Status(StatusFail::Status(e))
    }
}

/// The kinds a later entry blocks undo with: they changed the lead the snapshot would put back.
/// Meeting-reminder entries (`data.reminder`) are of these kinds but change nothing of the lead.
const CHANGES_THE_LEAD: &str =
    "('call', 'status', 'next_action', 'meeting', 'owner', 'onboarded', 'change')";

/// One entry (row security keeps it to what the caller sees).
pub async fn entry(conn: &mut PgConnection, id: Uuid) -> Result<Option<EntryRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {ENTRY_COLS} from app.sales_timeline where id = $1"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
}

fn is_outcome(e: &EntryRow) -> bool {
    matches!(e.kind.as_str(), "call" | "status")
}

fn mine(e: &EntryRow, actor: UserId) -> bool {
    e.actor_id == Some(actor.as_uuid())
}

/// Why the latest-outcome changes (status, result, delete) are not offered for `e`, or `None`
/// when they are: `no_snapshot`, `later_change`, `not_yours`, `handed_on`, `by_rule` (the
/// no-mobile rule's close: only a mobile number puts it back).
pub async fn undo_block(
    conn: &mut PgConnection,
    e: &EntryRow,
    actor: UserId,
) -> Result<Option<&'static str>, sqlx::Error> {
    if !mine(e, actor) {
        return Ok(Some("not_yours"));
    }
    if !is_outcome(e) || e.data.get("before").is_none_or(Value::is_null) {
        return Ok(Some("no_snapshot"));
    }
    if e.data.get("rule").is_some_and(|r| !r.is_null()) {
        return Ok(Some("by_rule"));
    }
    if e.data["handed_on"] == json!(true) {
        return Ok(Some("handed_on"));
    }
    let owner: Option<Option<Uuid>> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
            .bind(e.person_id)
            .fetch_optional(&mut *conn)
            .await?;
    if owner.flatten() != Some(actor.as_uuid()) {
        return Ok(Some("not_yours"));
    }
    let later: bool = sqlx::query_scalar(&format!(
        "select exists (select 1 from app.sales_timeline \
         where person_id = $1 and (at, id) > ($2, $3) and kind in {CHANGES_THE_LEAD} \
           and data->>'reminder' is distinct from 'true')"
    ))
    .bind(e.person_id)
    .bind(e.at)
    .bind(e.id)
    .fetch_one(conn)
    .await?;
    Ok(later.then_some("later_change"))
}

/// The earlier text of an edited entry, kept for audit (`data.edits`, never sent to the page).
fn with_edit(data: &Value, old: &str, now: DateTime<Utc>) -> Value {
    let mut d = data.clone();
    if !d.is_object() {
        d = json!({});
    }
    let mut edits = d["edits"].as_array().cloned().unwrap_or_default();
    edits.push(json!({ "at": now, "text": old }));
    d["edits"] = Value::Array(edits);
    d
}

async fn rewrite(
    conn: &mut PgConnection,
    id: Uuid,
    summary: &str,
    data: &Value,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_timeline set summary = $2, data = $3, edited_at = $4 where id = $1",
    )
    .bind(id)
    .bind(summary)
    .bind(data)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// The attempt a call outcome's summary names: stored from 14 Dec, read from the words before.
fn attempt_of(e: &EntryRow) -> i32 {
    if let Some(n) = e.data["attempt"].as_i64() {
        return i32::try_from(n).unwrap_or(0);
    }
    e.summary
        .split("attempt ")
        .nth(1)
        .and_then(|t| t.split('.').next())
        .and_then(|n| n.trim().parse().ok())
        .unwrap_or(0)
}

/// Edit the note of your own note or outcome. `text` is already cleaned (not empty).
pub async fn edit_text(
    conn: &mut PgConnection,
    actor: UserId,
    e: &EntryRow,
    text: &str,
    now: DateTime<Utc>,
) -> Result<(), EditFail> {
    if !mine(e, actor) {
        return Err(EditFail::NotYours);
    }
    match e.kind.as_str() {
        "note" => {
            let data = with_edit(&e.data, &e.summary, now);
            rewrite(conn, e.id, text, &data, now).await?;
        }
        "call" => {
            let old = e.data["remark"].as_str().unwrap_or("").to_string();
            let mut data = with_edit(&e.data, &old, now);
            data["remark"] = json!(text);
            let to_label = e.data["to_label"].as_str().unwrap_or("").to_string();
            let connected = e.data["connected"].as_bool().unwrap_or(false);
            // The tries in the words stay as they were written.
            let summary = summary_text(&to_label, connected, Some(text), attempt_of(e));
            rewrite(conn, e.id, &summary, &data, now).await?;
        }
        _ => return Err(EditFail::CannotEdit),
    }
    Ok(())
}

/// The trace a deleted entry leaves (who, which lead, and the words), written before the delete.
async fn trace_deleted(
    conn: &mut PgConnection,
    actor: UserId,
    e: &EntryRow,
    action: &'static str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let text = if e.kind == "note" {
        json!(e.summary)
    } else {
        e.data["remark"].clone()
    };
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action,
            target_type: "sales_person",
            target_id: Some(e.person_id),
            data: json!({
                "entry_id": e.id,
                "kind": e.kind,
                "at": e.at,
                "text": text,
                "status": e.data["to"],
                "call_id": e.ref_id.filter(|_| e.kind == "call"),
            }),
            at: now,
        },
    )
    .await
}

/// Delete your own note.
pub async fn delete_note(
    conn: &mut PgConnection,
    actor: UserId,
    e: &EntryRow,
    now: DateTime<Utc>,
) -> Result<(), EditFail> {
    if !mine(e, actor) {
        return Err(EditFail::NotYours);
    }
    if e.kind != "note" {
        return Err(EditFail::CannotEdit);
    }
    trace_deleted(conn, actor, e, "sales.note_deleted", now).await?;
    sqlx::query("delete from app.sales_timeline where id = $1")
        .bind(e.id)
        .execute(conn)
        .await?;
    Ok(())
}

fn before_of_entry(e: &EntryRow) -> Option<Before> {
    serde_json::from_value(e.data.get("before")?.clone()).ok()
}

/// The source of a call outcome's call (`browser` or `phone`).
fn source_of(e: &EntryRow) -> &str {
    e.data["source"].as_str().unwrap_or("phone")
}

/// Delete your latest outcome: the lead goes back as it was before it; a "Call from my phone" call
/// record goes too, so the counts no longer count it.
pub async fn delete_outcome(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    e: &EntryRow,
    now: DateTime<Utc>,
) -> Result<(), EditFail> {
    if !mine(e, actor) {
        return Err(EditFail::NotYours);
    }
    if !is_outcome(e) {
        return Err(EditFail::CannotEdit);
    }
    if e.kind == "call" && source_of(e) == "browser" {
        return Err(EditFail::RealCall);
    }
    lock_person(conn, e.person_id).await?;
    match undo_block(conn, e, actor).await? {
        None => {}
        Some("by_rule") => return Err(EditFail::ClosedByRule),
        Some(_) => return Err(EditFail::CannotEdit),
    }
    let before = before_of_entry(e).ok_or(EditFail::CannotEdit)?;
    let person = SalesPersonId(e.person_id);
    people::restore(conn, person, &before, now).await?;
    trace_deleted(conn, actor, e, "sales.outcome_deleted", now).await?;
    sqlx::query("delete from app.sales_timeline where id = $1")
        .bind(e.id)
        .execute(&mut *conn)
        .await?;
    if e.kind == "call"
        && let Some(call) = e.ref_id
    {
        sqlx::query("delete from app.sales_calls where id = $1")
            .bind(call)
            .execute(&mut *conn)
            .await?;
        sqlx::query(
            "update app.sales_people set last_call_at = \
               (select max(started_at) from app.sales_calls where person_id = $1) where id = $1",
        )
        .bind(e.person_id)
        .execute(&mut *conn)
        .await?;
    }
    // Put back at an untouched status with only office lines: the no-mobile rule closes it.
    super::numbers::settle(conn, Some(actor), person, false, now).await?;
    let owner = owner_of(conn, e.person_id).await?;
    people::hint_person(conn, studio, owner, person).await?;
    Ok(())
}

/// What a change of the latest outcome asks for: the result (a call) and the status.
#[derive(Debug, Clone, Default)]
pub struct ChangeOutcome {
    pub connected: Option<bool>,
    pub status: Option<SetStatus>,
}

/// Change your latest outcome in place (same entry, same time): the lead is put back as it was
/// before it, then the new choice is applied as a fresh outcome would, by the wrap-up's own rules
/// (data #7, round 3): a miss on a lead nobody had reached counts its try and keeps the count
/// whatever status follows (B1), "Call back on…" after such a miss keeps it at No response (B9),
/// and a call changed into a second miss of the half-day is not counted again (D11). After a miss,
/// "Call back on…" on a qualified lead sets only its next action (round 4, 1.2), and a plain miss
/// on the day of a call-back spends it (1.1). The try's half-day is the call's own, not the
/// edit's (1.5).
pub async fn change_outcome(
    conn: &mut PgConnection,
    studio: StudioId,
    actor: UserId,
    e: &EntryRow,
    ch: &ChangeOutcome,
    now: DateTime<Utc>,
) -> Result<(), EditFail> {
    if !mine(e, actor) {
        return Err(EditFail::NotYours);
    }
    if !is_outcome(e) {
        return Err(EditFail::CannotEdit);
    }
    lock_person(conn, e.person_id).await?;
    match undo_block(conn, e, actor).await? {
        None => {}
        Some("by_rule") => return Err(EditFail::ClosedByRule),
        Some(_) => return Err(EditFail::CannotEdit),
    }
    let before = before_of_entry(e).ok_or(EditFail::CannotEdit)?;
    let person = SalesPersonId(e.person_id);
    let is_call = e.kind == "call";
    let connected = ch
        .connected
        .unwrap_or_else(|| e.data["connected"].as_bool().unwrap_or(false));
    // When the call was made: its try is judged by that time, not the edit's (round 4, 1.5).
    let call_at: DateTime<Utc> = match e.ref_id.filter(|_| is_call) {
        Some(call) => sqlx::query_scalar::<_, DateTime<Utc>>(
            "select started_at from app.sales_calls where id = $1",
        )
        .bind(call)
        .fetch_optional(&mut *conn)
        .await?
        .unwrap_or(e.at),
        None => e.at,
    };
    // The choice, as a fresh outcome would make it (review finding 2): the status sent; for a call
    // changed to No answer with none, the wrap-up's own rule (NR from a fresh lead, else no
    // change); otherwise the status the outcome set.
    let mut req: Option<SetStatus> = match (&ch.status, is_call && !connected) {
        (Some(s), true) => Some(missed_call_back(&before.status, false, s).unwrap_or(s.clone())),
        (Some(s), false) => Some(s.clone()),
        (None, true) => {
            plan(
                &before.status,
                &WrapUp {
                    call_id: None,
                    source: CallSource::Phone,
                    connected: false,
                    number_e164: None,
                    status: None,
                    remark: None,
                    later_today: false,
                    client_key: None,
                },
            )
            .map_err(|_| EditFail::CannotEdit)?
            .status
        }
        (None, false) => Some(SetStatus {
            code: e.data["to"].as_str().unwrap_or(&before.status).to_string(),
            follow_up_on: e.data["follow_up_on"].as_str().and_then(|d| d.parse().ok()),
            ..Default::default()
        }),
    };
    // "Call back on…" after a miss on a qualified lead: only the next action (round 4, 1.2).
    let next_only = match (&req, is_call && !connected) {
        (Some(s), true) => people::status_def(conn, &before.status)
            .await?
            .and_then(|d| missed_next_action(&d, false, s)),
        _ => None,
    };
    // A plain miss on the day of the call-back spends it (round 4, 1.1).
    if is_call
        && !connected
        && let Some(r) = req.as_mut()
    {
        super::wrapup::spend_due_call_back(conn, person, &before, false, r, call_at).await?;
    }
    let w = match (&req, next_only) {
        (_, Some(nw)) => Some(nw),
        (Some(req), None) => {
            let def = people::status_def(conn, &req.code)
                .await?
                .ok_or(StatusError::UnknownStatus)?;
            plain_change(&before.status, &req.code)?;
            let req = with_reason(&before.status, &def, req)?;
            let mut w = apply_status(&def, &req)?;
            // A miss on an open lead nobody had reached keeps its count (B1), as in the wrap-up;
            // a closed one the miss reopens starts again (round 5, 1.1).
            if is_call
                && !connected
                && people::may_retry(&before.status, &before.lane)
                && w.lane != Lane::Closed
            {
                w.reset_retry = false;
            }
            // A status chosen in the change: Mail brochure and Meeting scheduled need the client's
            // email, and an email typed with it is saved (owner's decision, 23 Dec).
            if ch.status.is_some() {
                crate::sales::email::take_email(conn, person, &req, now)
                    .await
                    .map_err(StatusFail::from)?;
            }
            Some(w)
        }
        (None, None) => None,
    };
    // Closed before the call, by the status's lane now (round 6, 1.1).
    let before_closed = people::lane_now(conn, person, &before.status, &before.lane).await?
        == Lane::Closed.as_str();
    people::restore(conn, person, &before, now).await?;
    if let Some(w) = &w {
        people::write_status_fields(
            conn,
            person,
            w,
            w.reset_retry && before.status != w.code,
            now,
        )
        .await?;
    }
    let after = w.as_ref().map_or(before.status.clone(), |w| w.code.clone());
    let names = people::status_names(conn).await?;
    let from_label = names.label(&before.status);
    let to_label = names.label(&after);
    let mut data = e.data.clone();
    data["to"] = json!(after);
    data["from_label"] = json!(from_label);
    data["to_label"] = json!(to_label);
    if let Some(w) = &w {
        data["follow_up_on"] = json!(w.follow_up_on);
        data["follow_up_time"] = json!(w.follow_up_time);
        data["follow_up_action"] = json!(w.follow_up_action.map(|a| a.as_str()));
        data["waiting_for"] = json!(w.waiting_for);
        data["meeting_at"] = json!(w.meeting_at);
        // Numbers count "not going ahead" from it (review finding 3).
        data["lost_reason"] =
            json!(w.lost_reason.as_ref().filter(
                |_| w.lane == domain::sales::status::Lane::Closed && w.code != before.status
            ));
    } else {
        data["follow_up_on"] = json!(before.follow_up_on);
        data["lost_reason"] = Value::Null;
    }
    // A change to DC goes to the closer as a fresh outcome would (review finding 4).
    if crate::sales::followups::ask_closer(conn, studio, person, &before.status, &after, now)
        .await?
    {
        data["handed_on"] = json!(true);
    }
    let summary = if is_call {
        // The try is counted again on the lead as it was, judged on the status before the call
        // (B1): a change to No answer counts it, a change to Answered does not.
        let outcome = day::record_call(
            conn,
            studio,
            person,
            day::CallOutcome {
                connected,
                before: &before.status,
                before_closed,
                closed: w
                    .as_ref()
                    .is_some_and(|w| w.lane == Lane::Closed && w.code != before.status),
                dated: w.as_ref().is_some_and(|w| w.follow_up_on.is_some()),
                at: call_at,
            },
            now,
        )
        .await?;
        data["connected"] = json!(connected);
        data["attempt"] = json!(outcome.tries);
        if let Some(call) = e.ref_id {
            sqlx::query(
                // An answered call always counts (a repeat miss of the half-day did not, D11).
                "update app.sales_calls set result = $2, counted = counted or $3, \
                   answered_at = case when $3 then coalesce(answered_at, started_at) else null end \
                 where id = $1",
            )
            .bind(call)
            .bind(if connected { "answered" } else { "no_answer" })
            .bind(connected)
            .execute(&mut *conn)
            .await?;
            // Now a miss: not counted again when the half-day already has one (D11).
            if !connected && e.data["connected"].as_bool() == Some(true) {
                super::wrapup::uncount_repeat(conn, actor, person, SalesCallId(call), call_at)
                    .await?;
            }
        }
        if outcome.parked || outcome.moving_on {
            data["handed_on"] = json!(true);
        }
        summary_text(
            &to_label,
            connected,
            e.data["remark"].as_str(),
            outcome.tries,
        )
    } else if before.status == after {
        to_label.clone()
    } else {
        format!("{from_label} → {to_label}")
    };
    rewrite(conn, e.id, &summary, &data, now).await?;
    // Changed to an untouched status with only office lines: the no-mobile rule closes it.
    super::numbers::settle(conn, Some(actor), person, false, now).await?;
    let owner = owner_of(conn, e.person_id).await?;
    people::hint_person(conn, studio, owner, person).await?;
    Ok(())
}

/// Hold the lead's row while an outcome is undone (one change of a person at a time).
async fn lock_person(conn: &mut PgConnection, person: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("select 1 from app.sales_people where id = $1 for update")
        .bind(person)
        .execute(conn)
        .await?;
    Ok(())
}

async fn owner_of(conn: &mut PgConnection, person: Uuid) -> Result<Option<UserId>, sqlx::Error> {
    let owner: Option<Option<Uuid>> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
            .bind(person)
            .fetch_optional(conn)
            .await?;
    Ok(owner.flatten().map(UserId))
}
