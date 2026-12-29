//! Changing several people at once, and Undo. Every row goes through the same function as the
//! single edit (the status rules and history of `change_status`, the follow-up and list
//! functions of `crm::write`, the company move of `people::assign_person`), all in the caller's
//! transaction: it saves all or none. Rows the caller cannot see are left out and counted, never
//! named, never changed. The values before are kept in `app.sales_bulk_edits` for a day.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, NaiveDate, NaiveTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::{SalesCompanyId, SalesPersonId};
use domain::sales::status::{
    Lane, SetStatus, StatusDef, StatusError, apply_status, plain_change, set_one_by_one,
};
use domain::sales::timeline::{EntryKind, NewEntry};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{self, AuditEntry};
use crate::sales::crm::status::{StatusFail, change_status, with_reason};
use crate::sales::crm::write;
use crate::sales::{people, timeline};

/// Most rows one bulk change touches.
pub const MAX_ROWS: usize = 1_000;
/// How long Undo works.
pub const UNDO_HOURS: i64 = 24;

#[derive(Debug, Clone, Copy)]
pub struct BulkActor {
    pub user: UserId,
    pub studio: StudioId,
}

/// The one change of a bulk request.
#[derive(Debug, Clone)]
pub enum Change {
    Status(SetStatus),
    FollowUp {
        on: Option<NaiveDate>,
        time: Option<NaiveTime>,
    },
    /// A sales rep, or `None` for the pool.
    Owner(Option<Uuid>),
    List(Option<Uuid>),
}

impl Change {
    pub fn kind(&self) -> &'static str {
        match self {
            Change::Status(_) => "status",
            Change::FollowUp { .. } => "follow_up",
            Change::Owner(_) => "owner",
            Change::List(_) => "list",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeftOut {
    /// `not_yours`, `already_so`, `needs_date` or `needs_email` (Mail brochure or Meeting
    /// scheduled on a lead with no email: set one by one, with the email).
    pub reason: &'static str,
    pub count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CompanyMove {
    pub id: Uuid,
    pub name: String,
    /// People at the company who would change owner.
    pub people: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub requested: usize,
    pub changed: usize,
    pub left_out: Vec<LeftOut>,
    pub undo_id: Option<Uuid>,
    pub undo_until: Option<DateTime<Utc>>,
    /// Owner changes only.
    pub companies_moved: Option<usize>,
    /// Owner changes asked with `dry_run`: the first 20 companies.
    pub companies: Vec<CompanyMove>,
}

#[derive(Debug, thiserror::Error)]
pub enum BulkFail {
    /// A status change the single status change would refuse (same codes).
    #[error("{0}")]
    Status(#[from] StatusFail),
    /// `list_id` names no list (404).
    #[error("list not found")]
    ListNotFound,
    /// Meeting scheduled, Discovery call done and Company onboarded are set one lead at a time,
    /// never in bulk (sdr #36, 23 Dec): each counts in the team's numbers and a DC goes to the
    /// closer; the same rule as moving people off a removed status ([`set_one_by_one`]).
    #[error("one_by_one")]
    OneByOne,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct Row {
    id: Uuid,
    status: String,
    lane: String,
    follow_up_on: Option<NaiveDate>,
    follow_up_time: Option<NaiveTime>,
    follow_up_action: Option<String>,
    waiting_for: Option<String>,
    meeting_at: Option<DateTime<Utc>>,
    meeting_remarks: Option<String>,
    lost_reason: Option<String>,
    tries: i32,
    next_try_at: Option<DateTime<Utc>>,
    parked_at: Option<DateTime<Utc>>,
    reshuffled_at: Option<DateTime<Utc>>,
    list_id: Option<Uuid>,
    owner_id: Option<Uuid>,
    /// The client's email is missing (`app.sales_email_missing`).
    email_missing: bool,
}

async fn load_rows(conn: &mut PgConnection, ids: &[Uuid]) -> Result<Vec<Row>, sqlx::Error> {
    sqlx::query_as(
        "select id, status, lane, follow_up_on, follow_up_time, follow_up_action, waiting_for, \
                meeting_at, meeting_remarks, lost_reason, tries, next_try_at, parked_at, \
                reshuffled_at, list_id, owner_id, \
                app.sales_email_missing(email, email_bounced) as email_missing \
         from app.sales_people where id = any($1) order by id for update",
    )
    .bind(ids)
    .fetch_all(conn)
    .await
}

// What is kept for Undo.

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StatusState {
    status: String,
    lane: String,
    follow_up_on: Option<NaiveDate>,
    follow_up_time: Option<NaiveTime>,
    /// The next action (CRM feedback, 14 Dec); absent in an undo saved before it.
    #[serde(default)]
    follow_up_action: Option<String>,
    #[serde(default)]
    waiting_for: Option<String>,
    meeting_at: Option<DateTime<Utc>>,
    meeting_remarks: Option<String>,
    lost_reason: Option<String>,
    tries: i32,
    next_try_at: Option<DateTime<Utc>>,
    parked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FollowUpState {
    on: Option<NaiveDate>,
    time: Option<NaiveTime>,
    /// The retry the new date cancelled (sdr #11), put back by Undo; absent in an undo saved
    /// before 0141.
    #[serde(default)]
    retry: Option<(i32, Option<DateTime<Utc>>)>,
    /// When the lead was parked (none: it was not), put back by Undo: a new date unparks it
    /// (data #4, round 4). Absent (`None`) in an undo saved before round 4, which leaves it.
    #[serde(default, deserialize_with = "present")]
    parked: Option<Option<DateTime<Utc>>>,
    /// The next action and what was waited for (a cleared date clears both), put back by Undo
    /// with the date (round 5, 1.7). Absent (`None`) in an undo saved before round 5, which
    /// leaves them as the date's Undo does.
    #[serde(default, deserialize_with = "present")]
    action: Option<Option<String>>,
    #[serde(default, deserialize_with = "present")]
    waiting_for: Option<Option<String>>,
}

/// A field that is there, `null` included, is `Some` (absent is the default, `None`).
fn present<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ListState {
    list_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OwnerState {
    owner_id: Option<Uuid>,
    /// A parked lead's retry, which the move cleared (sdr #4, round 4), put back by Undo.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parked: Option<ParkedState>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ParkedState {
    tries: i32,
    next_try_at: Option<DateTime<Utc>>,
    parked_at: DateTime<Utc>,
    reshuffled_at: Option<DateTime<Utc>>,
}

/// Is `r` a parked lead a move hands to its new rep afresh ([`people::unpark_moved`])?
fn parked_open(r: &Row) -> bool {
    r.parked_at.is_some() && r.lane != "closed"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedPerson {
    id: Uuid,
    /// The person's `updated_at` after the change: Undo is refused when it moved.
    after: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<StatusState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    follow_up: Option<FollowUpState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    list: Option<ListState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<OwnerState>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedCompany {
    id: Uuid,
    owner_id: Option<Uuid>,
    after: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    people: Vec<SavedPerson>,
    #[serde(default)]
    companies: Vec<SavedCompany>,
}

fn change_json(c: &Change) -> serde_json::Value {
    match c {
        Change::Status(s) => {
            json!({ "kind": "status", "code": s.code, "follow_up_on": s.follow_up_on,
            "follow_up_time": s.follow_up_time, "meeting_at": s.meeting_at,
            "meeting_remarks": s.meeting_remarks, "lost_reason": s.lost_reason,
            "keep_next_action": s.keep_next_action })
        }
        Change::FollowUp { on, time } => {
            json!({ "kind": "follow_up", "follow_up_on": on, "follow_up_time": time })
        }
        Change::Owner(u) => json!({ "kind": "owner", "user_id": u }),
        Change::List(l) => json!({ "kind": "list", "list_id": l }),
    }
}

fn summarize(counts: &[(&'static str, usize)]) -> Vec<LeftOut> {
    counts
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(r, n)| LeftOut {
            reason: r,
            count: *n,
        })
        .collect()
}

async fn updated_at_of(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, DateTime<Utc>>, sqlx::Error> {
    let rows: Vec<(Uuid, DateTime<Utc>)> =
        sqlx::query_as("select id, updated_at from app.sales_people where id = any($1)")
            .bind(ids)
            .fetch_all(conn)
            .await?;
    Ok(rows.into_iter().collect())
}

async fn company_updated_at(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, (DateTime<Utc>, Option<Uuid>)>, sqlx::Error> {
    let rows: Vec<(Uuid, DateTime<Utc>, Option<Uuid>)> =
        sqlx::query_as("select id, updated_at, null::uuid from app.companies where id = any($1)")
            .bind(ids)
            .fetch_all(conn)
            .await?;
    Ok(rows.into_iter().map(|(i, u, o)| (i, (u, o))).collect())
}

/// Apply `change` to the people `ids` (at most [`MAX_ROWS`], the caller checks), or, with
/// `dry_run`, only say what would happen. Whole-request refusals (a status rule, an unknown
/// list) are `Err` and nothing is written; the caller's transaction rolls back on any `Err`.
/// The owner change needs the right to assign and a rep as `to`: the caller checks both.
pub async fn apply(
    conn: &mut PgConnection,
    actor: BulkActor,
    ids: &[Uuid],
    change: &Change,
    dry_run: bool,
    now: DateTime<Utc>,
) -> Result<Outcome, BulkFail> {
    let mut wanted: Vec<Uuid> = ids.to_vec();
    wanted.sort();
    wanted.dedup();
    let requested = wanted.len();
    let rows = load_rows(conn, &wanted).await?;
    let not_yours = requested - rows.len();

    let mut already = 0usize;
    let mut needs_date = 0usize;
    let mut needs_email = 0usize;
    let mut todo: Vec<&Row> = Vec::new();

    // The whole-request rules first: they do not depend on the person (a status needing a
    // date), so one refusal reads as one sentence.
    let def: Option<StatusDef> = match change {
        Change::Status(req) => {
            if set_one_by_one(&req.code) {
                return Err(BulkFail::OneByOne);
            }
            let def = people::status_def(conn, &req.code)
                .await?
                .ok_or(StatusFail::Status(StatusError::UnknownStatus))?;
            apply_status(&def, req).map_err(StatusFail::from)?;
            Some(def)
        }
        Change::List(Some(l)) => {
            let there: bool =
                sqlx::query_scalar("select exists (select 1 from app.sales_lists where id = $1)")
                    .bind(l)
                    .fetch_one(&mut *conn)
                    .await?;
            if !there {
                return Err(BulkFail::ListNotFound);
            }
            None
        }
        _ => None,
    };
    let needs: HashMap<String, bool> = match change {
        Change::FollowUp { on: None, .. } => people::statuses(conn)
            .await?
            .into_iter()
            .map(|d| (d.code, d.needs_follow_up))
            .collect(),
        _ => HashMap::new(),
    };

    for r in &rows {
        match change {
            Change::Status(req) => {
                let def = def.as_ref().expect("def");
                plain_change(&r.status, &req.code).map_err(StatusFail::from)?;
                let req = with_reason(&r.status, def, req)?;
                let w = apply_status(def, &req).map_err(StatusFail::from)?;
                let same = r.status == w.code
                    && r.follow_up_on == w.follow_up_on
                    && r.follow_up_time == w.follow_up_time
                    && w.meeting_at.is_none()
                    && (w.lost_reason.is_none() || w.lost_reason == r.lost_reason);
                if same {
                    already += 1;
                } else if r.email_missing && domain::sales::email::needs_email(&w.code) {
                    // Mail brochure and Meeting scheduled need the client's email (owner's
                    // decision, 23 Dec): such a lead is left out and counted, the rest change.
                    needs_email += 1;
                } else {
                    todo.push(r);
                }
            }
            Change::FollowUp { on, time } => {
                if on.is_none() && needs.get(&r.status).copied().unwrap_or(false) {
                    needs_date += 1;
                } else {
                    let time = if on.is_some() { *time } else { None };
                    if (r.follow_up_on, r.follow_up_time) == (*on, time) {
                        already += 1;
                    } else {
                        todo.push(r);
                    }
                }
            }
            Change::Owner(to) => {
                if r.owner_id == *to {
                    already += 1;
                } else {
                    todo.push(r);
                }
            }
            Change::List(l) => {
                if r.list_id == *l {
                    already += 1;
                } else {
                    todo.push(r);
                }
            }
        }
    }

    let mut outcome = Outcome {
        requested,
        changed: todo.len(),
        left_out: summarize(&[
            ("not_yours", not_yours),
            ("already_so", already),
            ("needs_date", needs_date),
            ("needs_email", needs_email),
        ]),
        undo_id: None,
        undo_until: None,
        companies_moved: None,
        companies: Vec::new(),
    };

    // People, not companies, move (15 Dec): an owner change moves only the people chosen.
    if dry_run || todo.is_empty() {
        return Ok(outcome);
    }

    // Keep the values before.
    let mut saved = Saved::default();
    let mut before_people: Vec<SavedPerson> = Vec::new();
    let placeholder = now;
    for r in &todo {
        let mut p = SavedPerson {
            id: r.id,
            after: placeholder,
            status: None,
            follow_up: None,
            list: None,
            owner: None,
        };
        match change {
            Change::Status(_) => {
                p.status = Some(StatusState {
                    status: r.status.clone(),
                    lane: r.lane.clone(),
                    follow_up_on: r.follow_up_on,
                    follow_up_time: r.follow_up_time,
                    follow_up_action: r.follow_up_action.clone(),
                    waiting_for: r.waiting_for.clone(),
                    meeting_at: r.meeting_at,
                    meeting_remarks: r.meeting_remarks.clone(),
                    lost_reason: r.lost_reason.clone(),
                    tries: r.tries,
                    next_try_at: r.next_try_at,
                    parked_at: r.parked_at,
                });
            }
            Change::FollowUp { .. } => {
                p.follow_up = Some(FollowUpState {
                    on: r.follow_up_on,
                    time: r.follow_up_time,
                    retry: Some((r.tries, r.next_try_at)),
                    parked: Some(r.parked_at),
                    action: Some(r.follow_up_action.clone()),
                    waiting_for: Some(r.waiting_for.clone()),
                });
            }
            Change::List(_) => p.list = Some(ListState { list_id: r.list_id }),
            Change::Owner(_) => {
                p.owner = Some(OwnerState {
                    owner_id: r.owner_id,
                    parked: match r.parked_at {
                        Some(parked_at) if parked_open(r) => Some(ParkedState {
                            tries: r.tries,
                            next_try_at: r.next_try_at,
                            parked_at,
                            reshuffled_at: r.reshuffled_at,
                        }),
                        _ => None,
                    },
                })
            }
        }
        before_people.push(p);
    }
    // Each row through the single edit's own function.
    let mut not_writable = 0usize;
    let mut written: HashSet<Uuid> = HashSet::new();
    for r in &todo {
        let person = SalesPersonId(r.id);
        match change {
            Change::Status(req) => {
                // An email is one lead's: never written to many at once.
                let req = SetStatus {
                    email: None,
                    ..req.clone()
                };
                let change = change_status(conn, actor.user, person, &req, now).await?;
                // A change of many at once is no call with anyone (My numbers), and no outcome
                // the numbers count (sdr #36): marked as the bulk change's.
                people::mark_no_call(conn, change.timeline_id).await?;
                sqlx::query(
                    "update app.sales_timeline set data = data || '{\"bulk\": true}'::jsonb \
                     where id = $1",
                )
                .bind(change.timeline_id)
                .execute(&mut *conn)
                .await?;
                // To an untouched status with only office lines: the no-mobile rule closes it.
                crate::sales::crm::numbers::settle(conn, Some(actor.user), person, false, now)
                    .await?;
                written.insert(r.id);
            }
            Change::FollowUp { on, time } => {
                write::set_follow_up(conn, actor.user, person, *on, *time, now).await?;
                written.insert(r.id);
            }
            Change::List(l) => {
                write::set_list(conn, actor.user, person, *l, now).await?;
                written.insert(r.id);
            }
            Change::Owner(to) => {
                match people::assign_person(conn, Some(actor.user), person, to.map(UserId), now)
                    .await
                {
                    Ok(()) => {
                        written.insert(r.id);
                    }
                    Err(sqlx::Error::RowNotFound) => not_writable += 1,
                    Err(e) => return Err(e.into()),
                }
            }
        }
    }
    if not_writable > 0 {
        outcome.changed -= not_writable;
        let mut counts: Vec<(&'static str, usize)> = vec![
            ("not_yours", not_yours + not_writable),
            ("already_so", already),
            ("needs_date", needs_date),
            ("needs_email", needs_email),
        ];
        counts.retain(|(_, n)| *n > 0);
        outcome.left_out = summarize(&counts);
    }
    if written.is_empty() {
        return Ok(outcome);
    }
    // A parked lead given to another rep starts again with them (sdr #4, round 4). One set to
    // nobody stays in Parked (round 6, 1.2: no rep's Today and no top-up would take it).
    if let Change::Owner(Some(_)) = change {
        let parked: Vec<Uuid> = todo
            .iter()
            .filter(|r| parked_open(r) && written.contains(&r.id))
            .map(|r| r.id)
            .collect();
        people::unpark_moved(conn, &parked, now).await?;
    }

    // Keep the times after, so Undo can tell whether a row changed again.
    let wanted_ids: Vec<Uuid> = before_people
        .iter()
        .filter(|p| written.contains(&p.id))
        .map(|p| p.id)
        .collect();
    let after = updated_at_of(conn, &wanted_ids).await?;
    for mut p in before_people {
        if !written.contains(&p.id) {
            continue;
        }
        if let Some(a) = after.get(&p.id) {
            p.after = *a;
            saved.people.push(p);
        }
    }
    let expires = now + Duration::hours(UNDO_HOURS);
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_bulk_edits (studio_id, user_id, at, expires_at, kind, change, \
           requested, changed, rows) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning id",
    )
    .bind(actor.studio.as_uuid())
    .bind(actor.user.as_uuid())
    .bind(now)
    .bind(expires)
    .bind(change.kind())
    .bind(change_json(change))
    .bind(requested as i32)
    .bind(outcome.changed as i32)
    .bind(serde_json::to_value(&saved).unwrap_or_else(|_| json!({})))
    .fetch_one(&mut *conn)
    .await?;
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor.user),
            preview_of: None,
            action: "sales.bulk_changed",
            target_type: "sales_bulk_edit",
            target_id: Some(id),
            data: json!({ "change": change_json(change), "requested": requested,
                          "changed": outcome.changed,
                          "left_out": outcome.left_out.iter()
                              .map(|l| json!({ "reason": l.reason, "count": l.count }))
                              .collect::<Vec<_>>() }),
            at: now,
        },
    )
    .await?;
    outcome.undo_id = Some(id);
    outcome.undo_until = Some(expires);
    Ok(outcome)
}

#[derive(Debug, thiserror::Error)]
pub enum UndoFail {
    /// Not the caller's bulk edit (404).
    #[error("not found")]
    NotFound,
    /// A day has passed (410 `undo_expired`).
    #[error("undo_expired")]
    Expired,
    /// Already put back (409 `already_undone`).
    #[error("already_undone")]
    AlreadyUndone,
    /// Some of the rows changed again (409 `changed_since`): the count.
    #[error("changed_since")]
    ChangedSince(usize),
    /// A status the rows had has been removed since (422 `status_gone`).
    #[error("status_gone")]
    StatusGone,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

#[derive(Debug, sqlx::FromRow)]
struct EditRow {
    kind: String,
    changed: i32,
    expires_at: DateTime<Utc>,
    undone_at: Option<DateTime<Utc>>,
    rows: serde_json::Value,
}

/// Put back every row of a bulk change, exactly, with a history entry each. All or nothing: it
/// is refused when any row changed again since.
pub async fn undo(
    conn: &mut PgConnection,
    actor: BulkActor,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<usize, UndoFail> {
    let edit: EditRow = sqlx::query_as(
        "select kind, changed, expires_at, undone_at, rows from app.sales_bulk_edits \
         where id = $1 and user_id = $2 for update",
    )
    .bind(id)
    .bind(actor.user.as_uuid())
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(UndoFail::NotFound)?;
    if edit.undone_at.is_some() {
        return Err(UndoFail::AlreadyUndone);
    }
    if edit.expires_at < now {
        return Err(UndoFail::Expired);
    }
    let saved: Saved = serde_json::from_value(edit.rows).unwrap_or_default();
    let ids: Vec<Uuid> = saved.people.iter().map(|p| p.id).collect();
    let now_people = updated_at_of(conn, &ids).await?;
    let cids: Vec<Uuid> = saved.companies.iter().map(|c| c.id).collect();
    let now_companies = company_updated_at(conn, &cids).await?;
    let mut since = saved
        .people
        .iter()
        .filter(|p| now_people.get(&p.id) != Some(&p.after))
        .count();
    since += saved
        .companies
        .iter()
        .filter(|c| now_companies.get(&c.id).map(|x| x.0) != Some(c.after))
        .count();
    if since > 0 {
        return Err(UndoFail::ChangedSince(since));
    }

    let statuses = people::status_names(conn).await?;
    let mut restored = 0usize;
    match edit.kind.as_str() {
        "owner" => {
            let in_company: HashSet<Uuid> = {
                let rows: Vec<Uuid> = sqlx::query_scalar(
                    "select id from app.sales_people where company_id = any($1)",
                )
                .bind(&cids)
                .fetch_all(&mut *conn)
                .await?;
                rows.into_iter().collect()
            };
            for c in &saved.companies {
                people::assign_company(
                    conn,
                    Some(actor.user),
                    SalesCompanyId(c.id),
                    c.owner_id.map(UserId),
                    now,
                )
                .await?;
            }
            for p in &saved.people {
                if in_company.contains(&p.id) {
                    continue;
                }
                if let Some(o) = &p.owner {
                    people::assign_person(
                        conn,
                        Some(actor.user),
                        SalesPersonId(p.id),
                        o.owner_id.map(UserId),
                        now,
                    )
                    .await?;
                    // Parked again with its old rep, as it was: only where the lead may be
                    // now (round 7, 2.7). One closed since keeps no tries and isn't parked
                    // (SA11); one at a status that counts no tries has no retry (SA1-SA3).
                    if let Some(k) = &o.parked {
                        let (status, lane) = status_now(conn, p.id).await?.unwrap_or_default();
                        let (next_try_at, parked_at) =
                            people::retry_fits(&status, &lane, k.next_try_at, Some(k.parked_at));
                        sqlx::query(
                            "update app.sales_people set tries = $2, next_try_at = $3, \
                               parked_at = $4, reshuffled_at = $5 where id = $1",
                        )
                        .bind(p.id)
                        .bind(people::tries_fit(&lane, k.tries))
                        .bind(next_try_at)
                        .bind(parked_at)
                        .bind(k.reshuffled_at)
                        .execute(&mut *conn)
                        .await?;
                    }
                }
            }
            // The rows that were asked for, not their company's other people.
            restored = usize::try_from(edit.changed).unwrap_or(0);
        }
        _ => {
            for p in &saved.people {
                let person = SalesPersonId(p.id);
                if let Some(s) = &p.status {
                    let current: Option<String> = sqlx::query_scalar(
                        "select status from app.sales_people where id = $1 for update",
                    )
                    .bind(p.id)
                    .fetch_optional(&mut *conn)
                    .await?;
                    let Some(current) = current else { continue };
                    // The status's lane now, not the saved one (round 5, 1.2): a status moved to
                    // the closed lane since (Not contactable by 0144) comes back closed, with no
                    // retry and no next action.
                    let lane = people::lane_now(conn, person, &s.status, &s.lane).await?;
                    let closed_since = lane == Lane::Closed.as_str() && s.lane != lane;
                    // No retry and not parked at a status that counts no tries (data #6).
                    let (next_try_at, parked_at) =
                        people::retry_fits(&s.status, &lane, s.next_try_at, s.parked_at);
                    // And no tries when closed (round 6, 1.3).
                    let tries = people::tries_fit(&lane, s.tries);
                    let (follow_up_on, follow_up_time, follow_up_action, waiting_for) =
                        if closed_since {
                            (None, None, None, None)
                        } else {
                            (
                                s.follow_up_on,
                                s.follow_up_time,
                                s.follow_up_action.clone(),
                                s.waiting_for.clone(),
                            )
                        };
                    sqlx::query(
                        "update app.sales_people set status = $2, lane = $3, follow_up_on = $4, \
                           follow_up_time = $5, meeting_at = $6, meeting_remarks = $7, \
                           lost_reason = $8, tries = $9, next_try_at = $10, parked_at = $11, \
                           updated_at = $12, follow_up_action = $13, waiting_for = $14 \
                         where id = $1",
                    )
                    .bind(p.id)
                    .bind(&s.status)
                    .bind(&lane)
                    .bind(follow_up_on)
                    .bind(follow_up_time)
                    .bind(s.meeting_at)
                    .bind(&s.meeting_remarks)
                    .bind(&s.lost_reason)
                    .bind(tries)
                    .bind(next_try_at)
                    .bind(parked_at)
                    .bind(now)
                    .bind(&follow_up_action)
                    .bind(&waiting_for)
                    .execute(&mut *conn)
                    .await
                    .map_err(|e| {
                        if crate::sales::crm::status::is_status_gone(&e) {
                            UndoFail::StatusGone
                        } else {
                            UndoFail::Db(e)
                        }
                    })?;
                    crate::sales::reminders::sync_person(conn, person, now).await?;
                    let from_label = statuses.label(&current);
                    let to_label = statuses.label(&s.status);
                    timeline::add(
                        conn,
                        actor.studio,
                        &NewEntry {
                            person,
                            at: now,
                            actor: Some(actor.user),
                            kind: EntryKind::Status,
                            summary: if current == s.status {
                                to_label.clone()
                            } else {
                                format!("{from_label} → {to_label}")
                            },
                            data: json!({ "from": current, "to": s.status,
                                          "from_label": from_label, "to_label": to_label,
                                          "follow_up_on": follow_up_on,
                                          "follow_up_time": follow_up_time,
                                          "undo_of": id }),
                            ref_id: None,
                        },
                    )
                    .await?;
                    crate::sales::crm::numbers::settle(conn, Some(actor.user), person, false, now)
                        .await?;
                    restored += 1;
                } else if let Some(f) = &p.follow_up {
                    write::set_follow_up(conn, actor.user, person, f.on, f.time, now).await?;
                    // The action and what was waited for come back with the date (round 5, 1.7):
                    // a cleared date had cleared them.
                    if f.on.is_some() && (f.action.is_some() || f.waiting_for.is_some()) {
                        sqlx::query(
                            "update app.sales_people set \
                               follow_up_action = case when $4 then $2 else follow_up_action end, \
                               waiting_for = case when $5 then $3 else waiting_for end \
                             where id = $1",
                        )
                        .bind(p.id)
                        .bind(f.action.clone().flatten())
                        .bind(f.waiting_for.clone().flatten())
                        .bind(f.action.is_some())
                        .bind(f.waiting_for.is_some())
                        .execute(&mut *conn)
                        .await?;
                    }
                    // The retry the date had cancelled comes back with the old date, and a lead
                    // the date unparked is parked again (data #4, round 4); only where the lead
                    // may have them (SA1-SA3).
                    if let Some((tries, next)) = f.retry {
                        let (status, lane) = status_now(conn, p.id).await?.unwrap_or_default();
                        let fits = people::may_retry(&status, &lane);
                        // No tries back on a lead closed since (round 7, 2.7: SA11).
                        let tries = people::tries_fit(&lane, tries);
                        sqlx::query(
                            "update app.sales_people set tries = $2, \
                               next_try_at = case when $5 then $3 end, \
                               parked_at = case when not $5 then null \
                                                when $6 then $4 else parked_at end \
                             where id = $1",
                        )
                        .bind(p.id)
                        .bind(tries)
                        .bind(next)
                        .bind(f.parked.flatten())
                        .bind(fits)
                        .bind(f.parked.is_some())
                        .execute(&mut *conn)
                        .await?;
                    }
                    restored += 1;
                } else if let Some(l) = &p.list {
                    write::set_list(conn, actor.user, person, l.list_id, now).await?;
                    restored += 1;
                }
            }
        }
    }
    sqlx::query("update app.sales_bulk_edits set undone_at = $2 where id = $1")
        .bind(id)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor.user),
            preview_of: None,
            action: "sales.bulk_undone",
            target_type: "sales_bulk_edit",
            target_id: Some(id),
            data: json!({ "kind": edit.kind, "restored": restored }),
            at: now,
        },
    )
    .await?;
    Ok(restored)
}

/// The status and lane of the lead `id` now (none when it is gone).
async fn status_now(
    conn: &mut PgConnection,
    id: Uuid,
) -> Result<Option<(String, String)>, sqlx::Error> {
    sqlx::query_as("select status, lane from app.sales_people where id = $1")
        .bind(id)
        .fetch_optional(conn)
        .await
}

/// Delete the bulk edits whose day is over (the sales jobs' hourly purge, which runs with no
/// person's context: a definer function). Returns how many.
pub async fn purge_expired(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("select app.sales_bulk_edit_purge($1)")
        .bind(now)
        .fetch_one(conn)
        .await
}
