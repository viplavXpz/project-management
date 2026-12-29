//! Useless numbers (the owner, 23 Dec 2026; migration 0137): the main number after a write to a
//! lead's numbers, closing a lead left with no number to call, and the one-off tidy of the
//! numbers stored before the rule (`phones-tidy`). The rules are `domain::sales::crm::numbers`.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::crm::numbers::{
    BACK_IN_PLAY, BACK_WHY, LeadState, NO_MOBILE, RULE_NO_MOBILE, StoredPhone, TidyCounts,
    closes_for_no_number, plan_tidy, reopens,
};
use domain::sales::ids::SalesPersonId;
use domain::sales::imports::headers::Mapping;
use domain::sales::imports::rows::map_row;
use domain::sales::market::Market;
use domain::sales::phone::{PhoneKind, UnreachableReason, indian_unreachable, parse_phone};
use domain::sales::status::{Lane, SetStatus};
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::sales::imports::stage::Staged;
use crate::sales::people::{self, Before, SetStatusError};
use crate::sales::timeline;

/// The country a number without `+` is read in.
const DEFAULT_COUNTRY: &str = "IN";

/// What [`settle`] did to the lead.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Settled {
    #[default]
    Unchanged,
    /// Closed as NNF: no number to call is left.
    Closed,
    /// The rule had closed it, and a mobile came: back as it was before ([`reopen`]).
    Reopened,
}

/// After a write to a lead's numbers, in the writer's transaction: a hidden number is never
/// main; with no main, the first number to call becomes it (else the first unreadable one, which
/// a rep may correct); an open lead left with no number to call is closed as NNF, with its
/// history entry and why ([`closes_for_no_number`]), unless it waits for Apollo's numbers; and a
/// lead the rule closed that has a number to call again is put back ([`reopens`]). `emptied`:
/// the write took the lead's last number away.
///
/// The lead's row is locked first, so the decision sees every number a concurrent write
/// committed.
pub async fn settle(
    conn: &mut PgConnection,
    actor: Option<UserId>,
    person: SalesPersonId,
    emptied: bool,
    now: DateTime<Utc>,
) -> Result<Settled, sqlx::Error> {
    settle_as(conn, actor, person, emptied, false, now).await
}

/// [`settle`] after the actor removed one of the lead's numbers: a close it makes is marked
/// `emptied`, the rep having taken away the last number to call (D13), which is all the team
/// board counts (data #3). A close of a lead with only office lines after a call, a status or a
/// bulk Undo is not.
pub async fn settle_removed(
    conn: &mut PgConnection,
    actor: Option<UserId>,
    person: SalesPersonId,
    emptied: bool,
    now: DateTime<Utc>,
) -> Result<Settled, sqlx::Error> {
    settle_as(conn, actor, person, emptied, true, now).await
}

async fn settle_as(
    conn: &mut PgConnection,
    actor: Option<UserId>,
    person: SalesPersonId,
    emptied: bool,
    removed: bool,
    now: DateTime<Utc>,
) -> Result<Settled, sqlx::Error> {
    let locked: Option<Uuid> =
        sqlx::query_scalar("select id from app.sales_people where id = $1 for update")
            .bind(person.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    if locked.is_none() {
        return Ok(Settled::Unchanged);
    }
    sqlx::query(
        "update app.sales_phones set is_main = false \
         where person_id = $1 and is_main and valid and not usable",
    )
    .bind(person.as_uuid())
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "update app.sales_phones set is_main = true where id = \
           (select id from app.sales_phones where person_id = $1 and (usable or not valid) \
            order by (valid and usable) desc, created_at, id limit 1) \
         and not exists (select 1 from app.sales_phones where person_id = $1 and is_main)",
    )
    .bind(person.as_uuid())
    .execute(&mut *conn)
    .await?;
    let state: Option<(String, String, bool, bool, bool, bool, bool)> = sqlx::query_as(
        "select p.status, p.lane, p.unknown_caller, \
           exists (select 1 from app.sales_phones ph \
                   where ph.person_id = p.id and ph.valid and ph.usable), \
           exists (select 1 from app.sales_phones ph where ph.person_id = p.id and not ph.valid), \
           exists (select 1 from app.sales_phones ph where ph.person_id = p.id), \
           exists (select 1 from app.sales_apollo_fetch_people fp \
                   where fp.person_id = p.id and fp.phone_state = 'waiting' \
                     and fp.phone_until > $2) \
         from app.sales_people p where p.id = $1",
    )
    .bind(person.as_uuid())
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((status, lane, unknown_caller, callable, unreadable, any, waiting)) = state else {
        return Ok(Settled::Unchanged);
    };
    if callable {
        if status == "NNF" && lane == "closed" {
            return reopen(conn, actor, person, now).await;
        }
        return Ok(Settled::Unchanged);
    }
    if !closes_for_no_number(
        &status,
        &lane,
        unknown_caller,
        callable,
        unreadable,
        any,
        emptied,
        waiting,
    ) {
        return Ok(Settled::Unchanged);
    }
    Ok(
        if close_no_number(conn, actor, person, removed, now).await? {
            Settled::Closed
        } else {
            Settled::Unchanged
        },
    )
}

/// Close a lead as NNF for having no number to call (the normal status write: history entry,
/// why, hints). The entry is marked as the rule's ([`RULE_NO_MOBILE`]: only such a close is put
/// back by a mobile) and as no call (My numbers does not count it); `removed`: as made by taking
/// away the last number to call (`emptied`, D13).
async fn close_no_number(
    conn: &mut PgConnection,
    actor: Option<UserId>,
    person: SalesPersonId,
    removed: bool,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let req = SetStatus {
        code: "NNF".into(),
        lost_reason: Some(NO_MOBILE.into()),
        ..SetStatus::default()
    };
    match people::set_status_by(conn, actor, person, &req, now).await {
        Ok(change) => {
            sqlx::query("update app.sales_timeline set data = data || $2 where id = $1")
                .bind(change.timeline_id)
                .bind(if removed {
                    json!({ "rule": RULE_NO_MOBILE, "no_call": true, "emptied": true })
                } else {
                    json!({ "rule": RULE_NO_MOBILE, "no_call": true })
                })
                .execute(&mut *conn)
                .await?;
            Ok(true)
        }
        Err(SetStatusError::Db(e)) => Err(e),
        // Not there, or a studio without NNF: nothing to close.
        Err(_) => Ok(false),
    }
}

/// Put back a lead at NNF that now has a number to call, when the rule closed it: its latest
/// change of status is the rule's close (a call logged on the closed lead that left it at NNF
/// does not count) (marked [`RULE_NO_MOBILE`]) and its why still the rule's. It goes
/// back as that close found it (the entry's `before`; FU when there is none, or its status is
/// gone), with a history entry "A mobile number was added: back in play". NNF set by a person or
/// an import stays.
async fn reopen(
    conn: &mut PgConnection,
    actor: Option<UserId>,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<Settled, sqlx::Error> {
    let latest: Option<(Uuid, Option<Uuid>, Option<String>, serde_json::Value)> = sqlx::query_as(
        "select p.studio_id, p.owner_id, p.lost_reason, \
           coalesce((select t.data from app.sales_timeline t \
                     where t.person_id = p.id \
                       and (t.kind = 'status' \
                            or (t.kind = 'call' and t.data->>'from' is distinct from t.data->>'to')) \
                     order by t.at desc, t.id desc limit 1), '{}'::jsonb) \
         from app.sales_people p where p.id = $1",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((studio, owner, why, entry)) = latest else {
        return Ok(Settled::Unchanged);
    };
    let by_rule =
        entry["rule"].as_str() == Some(RULE_NO_MOBILE) && why.as_deref() == Some(NO_MOBILE);
    if !reopens("NNF", "closed", true, by_rule) {
        return Ok(Settled::Unchanged);
    }
    let defs = people::statuses(conn).await?;
    let open = |code: &str| {
        defs.iter()
            .find(|d| d.code == code && d.lane != Lane::Closed)
            .cloned()
    };
    let before: Option<Before> = serde_json::from_value(entry["before"].clone()).ok();
    let back = match before {
        Some(b) if b.lane != "closed" && open(&b.status).is_some() => b,
        _ => {
            let Some(fu) = open("FU") else {
                // A studio with no FU: left closed.
                return Ok(Settled::Unchanged);
            };
            Before {
                status: fu.code,
                lane: fu.lane.as_str().into(),
                follow_up_on: None,
                follow_up_time: None,
                follow_up_action: None,
                waiting_for: None,
                meeting_at: None,
                meeting_remarks: None,
                lost_reason: None,
                tries: 0,
                next_try_at: None,
                parked_at: None,
                last_try_at: None,
            }
        }
    };
    people::restore(conn, person, &back, now).await?;
    let names = people::status_names(conn).await?;
    let studio = StudioId(studio);
    timeline::add(
        conn,
        studio,
        &NewEntry {
            person,
            at: now,
            actor,
            kind: EntryKind::Status,
            summary: BACK_IN_PLAY.into(),
            data: json!({
                "from": "NNF",
                "to": back.status,
                "from_label": names.label("NNF"),
                "to_label": names.label(&back.status),
                "why": BACK_WHY,
                "reopened": true,
                "no_call": true,
            }),
            ref_id: None,
        },
    )
    .await?;
    people::hint_person(conn, studio, owner.map(UserId), person).await?;
    Ok(Settled::Reopened)
}

#[derive(sqlx::FromRow)]
struct PhoneLine {
    id: Uuid,
    person_id: Uuid,
    e164: String,
    valid: bool,
    usable: bool,
    kind: Option<String>,
    is_main: bool,
    created_at: DateTime<Utc>,
}

/// One number of a person, as E.164 when it reads as one (stored rows may hold it as written).
fn e164_of(text: &str) -> String {
    parse_phone(text, Some(DEFAULT_COUNTRY)).map_or_else(|_| text.trim().to_string(), |p| p.e164)
}

/// The numbers known to have come in as a company's, as `(person, e164)` → whether that is
/// known only because the number equals the company's own phone (a guess, counted apart on the
/// dry run):
/// - the "Corporate Ph no" of a file row, unless the same row also gave it as the person's own;
/// - Apollo's company number on an Apollo row, and the person's number on it when it is the
///   company's (compared as numbers: an import before 23 Dec took the organisation's phone
///   written another way for the person's; a guess);
/// - the company's own number (`companies.phone`) on the people who work there (a guess);
///
/// on the rows of every import that made or matched the person. A number typed by a rep,
/// copied from Twenty or found by Apollo's "Find numbers" before this release says nothing of
/// where it came from.
async fn corporate_numbers(
    conn: &mut PgConnection,
) -> Result<HashMap<(Uuid, String), bool>, sqlx::Error> {
    let mut out: HashMap<(Uuid, String), bool> = HashMap::new();
    // A number known for sure stays known for sure.
    let mut note = |person: Uuid, e164: String, guess: bool| {
        let g = out.entry((person, e164)).or_insert(guess);
        *g = *g && guess;
    };
    let companies: Vec<(Uuid, String, Option<String>)> = sqlx::query_as(
        "select p.id, c.phone, coalesce(p.country, c.country)::text \
         from app.sales_people p join app.companies c on c.id = p.company_id \
         where c.phone is not null and btrim(c.phone) <> ''",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (person, phone, country) in companies {
        let country = country.as_deref().unwrap_or(DEFAULT_COUNTRY);
        if let Ok(p) = parse_phone(&phone, Some(country)) {
            note(person, p.e164, true);
        }
    }
    let jobs: Vec<(Uuid, Option<serde_json::Value>)> =
        sqlx::query_as("select id, mapping from app.sales_import_jobs")
            .fetch_all(&mut *conn)
            .await?;
    for (job, mapping) in jobs {
        let mapping: Mapping = mapping
            .and_then(|m| serde_json::from_value(m).ok())
            .unwrap_or_default();
        let rows: Vec<(Uuid, serde_json::Value)> = sqlx::query_as(
            "select person_id, data from app.sales_import_rows \
             where job_id = $1 and person_id is not null and outcome in ('created', 'merged')",
        )
        .bind(job)
        .fetch_all(&mut *conn)
        .await?;
        for (person, data) in rows {
            let (row, apollo) = match Staged::from_json(&data) {
                Some(Staged::Cells(cells)) => (map_row(&cells, &mapping, DEFAULT_COUNTRY), false),
                Some(Staged::Mapped(m)) => (*m, true),
                None => continue,
            };
            let Some(corp) = row.corporate_phone.as_deref().map(e164_of) else {
                continue;
            };
            let own = row.phone.as_deref().map(e164_of);
            if own.as_deref() != Some(corp.as_str()) {
                note(person, corp, false);
            } else if apollo {
                note(person, corp, true);
            }
        }
    }
    Ok(out)
}

/// The one-off tidy of every number of the context studio (system context): classify each with
/// the phone plan (see [`plan_tidy`]), move the main number off the hidden ones, and close the
/// open leads left with only hidden numbers as NNF (no actor: the tool's own change). With
/// `dry_run` nothing is written. Running it again changes nothing.
pub async fn tidy(
    conn: &mut PgConnection,
    studio: StudioId,
    dry_run: bool,
    now: DateTime<Utc>,
) -> Result<TidyCounts, sqlx::Error> {
    let corporate = corporate_numbers(conn).await?;
    let lines: Vec<PhoneLine> = sqlx::query_as(
        "select id, person_id, e164, valid, usable, kind, is_main, created_at \
         from app.sales_phones where studio_id = $1 order by person_id, created_at, id",
    )
    .bind(studio.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let phones: Vec<StoredPhone> = lines
        .into_iter()
        .map(|l| StoredPhone {
            corporate: corporate.contains_key(&(l.person_id, l.e164.clone())),
            company_match: corporate
                .get(&(l.person_id, l.e164.clone()))
                .copied()
                .unwrap_or(false),
            id: l.id,
            person: l.person_id,
            e164: l.e164,
            valid: l.valid,
            usable: l.usable,
            kind: l.kind.as_deref().and_then(PhoneKind::parse),
            is_main: l.is_main,
            created_at: l.created_at,
        })
        .collect();
    let leads: Vec<(Uuid, String, String, bool, bool)> = sqlx::query_as(
        "select p.id, p.status, p.lane, p.unknown_caller, \
           exists (select 1 from app.sales_apollo_fetch_people fp \
                   where fp.person_id = p.id and fp.phone_state = 'waiting' \
                     and fp.phone_until > $2) \
         from app.sales_people p \
         where p.studio_id = $1 \
           and exists (select 1 from app.sales_phones ph where ph.person_id = p.id)",
    )
    .bind(studio.as_uuid())
    .bind(now)
    .fetch_all(&mut *conn)
    .await?;
    let leads: Vec<LeadState> = leads
        .into_iter()
        .map(
            |(person, status, lane, unknown_caller, waiting)| LeadState {
                person,
                status,
                lane,
                unknown_caller,
                waiting,
            },
        )
        .collect();
    let plan = plan_tidy(&phones, &leads);
    if dry_run {
        return Ok(plan.counts);
    }
    // The rows of every lead it changes, in id order, before any of their numbers: the lock order
    // of the wrap-up and the settle, so the tidy never waits on a rep's save the other way round.
    let person_of: HashMap<Uuid, Uuid> = phones.iter().map(|p| (p.id, p.person)).collect();
    let mut touched: Vec<Uuid> = plan
        .classify
        .iter()
        .map(|(id, _)| id)
        .chain(&plan.main_off)
        .chain(&plan.main_on)
        .filter_map(|id| person_of.get(id).copied())
        .chain(plan.close.iter().copied())
        .collect();
    touched.sort();
    touched.dedup();
    sqlx::query("select id from app.sales_people where id = any($1) order by id for update")
        .bind(&touched)
        .execute(&mut *conn)
        .await?;
    for (id, class) in &plan.classify {
        sqlx::query("update app.sales_phones set usable = $2, kind = $3 where id = $1")
            .bind(id)
            .bind(class.usable)
            .bind(class.kind.as_str())
            .execute(&mut *conn)
            .await?;
    }
    // Off first: one main number a person (sales_phones_one_main).
    sqlx::query("update app.sales_phones set is_main = false where id = any($1)")
        .bind(&plan.main_off)
        .execute(&mut *conn)
        .await?;
    sqlx::query("update app.sales_phones set is_main = true where id = any($1)")
        .bind(&plan.main_on)
        .execute(&mut *conn)
        .await?;
    let mut closed: HashMap<Uuid, bool> = HashMap::new();
    for person in &plan.close {
        let done = close_no_number(conn, None, SalesPersonId(*person), false, now).await?;
        closed.insert(*person, done);
    }
    let mut counts = plan.counts;
    // A lead that could not be closed (none should) is not counted as closed.
    if closed.values().any(|d| !d) {
        let leads: HashMap<Uuid, &LeadState> = leads.iter().map(|l| (l.person, l)).collect();
        for (person, _) in closed.iter().filter(|(_, d)| !**d) {
            if let Some(l) = leads.get(person)
                && let Some(n) = counts.closed_by_status.get_mut(&l.status)
            {
                *n -= 1;
            }
        }
        counts.closed_by_status.retain(|_, n| *n > 0);
    }
    Ok(counts)
}

/// One number the clean-up of 29 Dec matches: ids and the number, never a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreachable {
    pub person: Uuid,
    pub e164: String,
    pub reason: UnreachableReason,
}

/// What [`remove_unreachable`] found and did (or, on a dry run, would do).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnreachableReport {
    pub matched: Vec<Unreachable>,
    /// Numbers and leads in the studio before and after.
    pub numbers: (i64, i64),
    pub leads: (i64, i64),
    pub mains_set: u64,
    /// Leads left with no number and no history: deleted.
    pub deleted: Vec<Uuid>,
    /// Leads left with no number that have a call, meeting, email or WhatsApp: kept.
    pub kept: Vec<Uuid>,
}

/// The one-off removal of the Indian landline and customer-care numbers already stored
/// ([`indian_unreachable`]), in the context studio (system context): deletes those numbers,
/// gives a lead whose main one went another main number, and deletes the leads left with no
/// number that have no call, meeting, email or WhatsApp. The caller's transaction makes it all
/// or nothing; with `dry_run` it does the same work, so the counts are exact, and the caller
/// rolls it back.
pub async fn remove_unreachable(
    conn: &mut PgConnection,
    studio: StudioId,
) -> Result<UnreachableReport, sqlx::Error> {
    const COUNTS: &str = "select \
         (select count(*) from app.sales_phones where studio_id = $1), \
         (select count(*) from app.sales_people where studio_id = $1)";
    let before: (i64, i64) = sqlx::query_as(COUNTS)
        .bind(studio.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
    let lines: Vec<(Uuid, Uuid, String, String)> = sqlx::query_as(
        "select ph.id, ph.person_id, ph.e164, p.market from app.sales_phones ph \
         join app.sales_people p on p.id = ph.person_id \
         where ph.studio_id = $1 order by ph.person_id, ph.created_at, ph.id",
    )
    .bind(studio.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let mut report = UnreachableReport::default();
    let mut ids = Vec::new();
    for (id, person, e164, market) in lines {
        let market = Market::parse(&market).unwrap_or(Market::India);
        if let Some(reason) = indian_unreachable(&e164, market) {
            ids.push(id);
            report.matched.push(Unreachable {
                person,
                e164,
                reason,
            });
        }
    }
    let mut people: Vec<Uuid> = report.matched.iter().map(|m| m.person).collect();
    people.sort();
    people.dedup();
    // The leads' rows before their numbers: the lock order of the wrap-up and the settle.
    sqlx::query("select id from app.sales_people where id = any($1) order by id for update")
        .bind(&people)
        .execute(&mut *conn)
        .await?;
    sqlx::query("delete from app.sales_phones where id = any($1)")
        .bind(&ids)
        .execute(&mut *conn)
        .await?;
    report.mains_set = sqlx::query(
        "update app.sales_phones set is_main = true where id in ( \
           select distinct on (ph.person_id) ph.id from app.sales_phones ph \
           where ph.person_id = any($1) and (ph.usable or not ph.valid) \
             and not exists (select 1 from app.sales_phones m \
                             where m.person_id = ph.person_id and m.is_main) \
           order by ph.person_id, (ph.valid and ph.usable) desc, ph.created_at, ph.id)",
    )
    .bind(&people)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    let left: Vec<(Uuid, bool)> = sqlx::query_as(
        "select p.id, \
           (p.meeting_at is not null \
            or exists (select 1 from app.sales_calls x where x.person_id = p.id) \
            or exists (select 1 from app.sales_timeline x \
                       where x.person_id = p.id and x.kind = 'call') \
            or exists (select 1 from app.sales_meetings x where x.person_id = p.id) \
            or exists (select 1 from app.sales_email_threads x where x.person_id = p.id) \
            or exists (select 1 from app.sales_email_sends x where x.person_id = p.id) \
            or exists (select 1 from app.sales_wa_messages x where x.person_id = p.id)) \
         from app.sales_people p \
         where p.id = any($1) \
           and not exists (select 1 from app.sales_phones ph where ph.person_id = p.id) \
         order by p.id",
    )
    .bind(&people)
    .fetch_all(&mut *conn)
    .await?;
    for (person, history) in left {
        if history {
            report.kept.push(person);
        } else {
            report.deleted.push(person);
        }
    }
    sqlx::query("delete from app.sales_people where id = any($1)")
        .bind(&report.deleted)
        .execute(&mut *conn)
        .await?;
    let after: (i64, i64) = sqlx::query_as(COUNTS)
        .bind(studio.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
    report.numbers = (before.0, after.0);
    report.leads = (before.1, after.1);
    Ok(report)
}

/// [`remove_unreachable`] in its own transaction, rolled back on a dry run.
pub async fn run_remove_unreachable(
    pool: &sqlx::PgPool,
    studio: StudioId,
    dry_run: bool,
) -> Result<UnreachableReport, sqlx::Error> {
    let mut tx = pool.begin().await?;
    crate::sales::set_local_system(&mut tx, studio).await?;
    let report = remove_unreachable(&mut tx, studio).await?;
    if dry_run {
        tx.rollback().await?;
    } else {
        tx.commit().await?;
    }
    Ok(report)
}
