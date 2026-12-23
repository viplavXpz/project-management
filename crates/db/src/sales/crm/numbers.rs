//! Useless numbers (the owner, 23 Dec 2026; migration 0137): the main number after a write to a
//! lead's numbers, closing a lead left with no number to call, and the one-off tidy of the
//! numbers stored before the rule (`phones-tidy`). The rules are `domain::sales::crm::numbers`.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::crm::numbers::{
    LeadState, NO_MOBILE, StoredPhone, TidyCounts, closes_for_no_number, plan_tidy,
};
use domain::sales::ids::SalesPersonId;
use domain::sales::imports::headers::Mapping;
use domain::sales::imports::rows::map_row;
use domain::sales::phone::{PhoneKind, parse_phone};
use domain::sales::status::SetStatus;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::sales::imports::stage::Staged;
use crate::sales::people::{self, SetStatusError};

/// The country a number without `+` is read in.
const DEFAULT_COUNTRY: &str = "IN";

/// After a write to a lead's numbers: a hidden number is never main; with no main, the first
/// number to call becomes it (else the first unreadable one, which a rep may correct); and an
/// open lead left with no number to call is closed as NNF, with its history entry and why
/// ([`closes_for_no_number`]). `emptied`: the write took the lead's last number away. True when
/// the lead was closed.
pub async fn settle(
    conn: &mut PgConnection,
    actor: Option<UserId>,
    person: SalesPersonId,
    emptied: bool,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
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
    let state: Option<(String, bool, bool, bool, bool)> = sqlx::query_as(
        "select p.lane, p.unknown_caller, \
           exists (select 1 from app.sales_phones ph \
                   where ph.person_id = p.id and ph.valid and ph.usable), \
           exists (select 1 from app.sales_phones ph where ph.person_id = p.id and not ph.valid), \
           exists (select 1 from app.sales_phones ph where ph.person_id = p.id) \
         from app.sales_people p where p.id = $1",
    )
    .bind(person.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((lane, unknown_caller, callable, unreadable, any)) = state else {
        return Ok(false);
    };
    if !closes_for_no_number(&lane, unknown_caller, callable, unreadable, any, emptied) {
        return Ok(false);
    }
    close_no_number(conn, actor, person, now).await
}

/// Close a lead as NNF for having no number to call (the normal status write: history entry,
/// why, hints).
async fn close_no_number(
    conn: &mut PgConnection,
    actor: Option<UserId>,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let req = SetStatus {
        code: "NNF".into(),
        lost_reason: Some(NO_MOBILE.into()),
        ..SetStatus::default()
    };
    match people::set_status_by(conn, actor, person, &req, now).await {
        Ok(_) => Ok(true),
        Err(SetStatusError::Db(e)) => Err(e),
        // Not there, or a studio without NNF: nothing to close.
        Err(_) => Ok(false),
    }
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

/// The numbers known to have come in as a company's, as `(person, e164)`: the "Corporate Ph no"
/// of a file row or Apollo's company number, on the rows of every import that made or matched
/// the person (unless the same row also gave it as the person's own), and the company's own
/// number (`companies.phone`) on the people who work there. A number typed by a rep, copied from
/// Twenty or found by Apollo's "Find numbers" before this release says nothing of where it came
/// from.
async fn corporate_numbers(
    conn: &mut PgConnection,
) -> Result<HashSet<(Uuid, String)>, sqlx::Error> {
    let mut out = HashSet::new();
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
            out.insert((person, p.e164));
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
            let row = match Staged::from_json(&data) {
                Some(Staged::Cells(cells)) => map_row(&cells, &mapping, DEFAULT_COUNTRY),
                Some(Staged::Mapped(m)) => *m,
                None => continue,
            };
            if let Some(corp) = row.corporate_phone
                && row.phone.as_ref() != Some(&corp)
            {
                out.insert((person, corp));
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
            corporate: corporate.contains(&(l.person_id, l.e164.clone())),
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
    let leads: Vec<(Uuid, String, String, bool)> = sqlx::query_as(
        "select p.id, p.status, p.lane, p.unknown_caller from app.sales_people p \
         where p.studio_id = $1 \
           and exists (select 1 from app.sales_phones ph where ph.person_id = p.id)",
    )
    .bind(studio.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let leads: Vec<LeadState> = leads
        .into_iter()
        .map(|(person, status, lane, unknown_caller)| LeadState {
            person,
            status,
            lane,
            unknown_caller,
        })
        .collect();
    let plan = plan_tidy(&phones, &leads);
    if dry_run {
        return Ok(plan.counts);
    }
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
        let done = close_no_number(conn, None, SalesPersonId(*person), now).await?;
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
