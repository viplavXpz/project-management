//! "Find numbers and emails" (Apollo, migration 0098): the press, its leads, its Apollo requests
//! and what comes back. A press is made in the sales lead's context; the job and the webhook
//! work in the sales system context (`super::super::with_system`).
//!
//! Nothing is fetched twice: a lead with a working email is not asked for one (one that bounced
//! is, unless a rep typed it: round 4, 9.7), a lead with a valid
//! number (or already waiting for one, or queued in a running press) is not asked for a
//! number, and each batch checks again just before it goes to Apollo.
//!
//! Round 5: a lead marked do-not-contact after the press is never sent (5.5). Round 6 (5.7,
//! widening round 5's 5.4): a lead whose answer from Apollo was refused (the address that bounced,
//! however spelt, or one another lead already has) is not asked for an email again until its
//! email changes (`apollo_refused_email`, 0148).

use chrono::{DateTime, Duration, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use domain::sales::imports::fetch::FoundNumber;
use domain::sales::imports::fetch::{BATCH, MAX_PER_PRESS, NUMBER_WAIT_HOURS, STALE_AFTER_MINUTES};
use domain::sales::imports::rows::clean_email;
use domain::sales::live::SalesTopic;
use domain::sales::market::Market;
use domain::sales::phone::{classify_phone, indian_unreachable, parse_phone};
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::sales::crm::numbers::{self, Settled};
use crate::sales::{live, people, timeline};

/// Whose leads a press takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// The leads an import brought in (created or found again).
    Import(Uuid),
    /// Leads ticked in the People table.
    People(Vec<Uuid>),
}

/// One lead of a press and what it is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lead {
    pub person_id: Uuid,
    pub want_email: bool,
    pub want_phone: bool,
}

/// What a press would take.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Eligible {
    /// Leads of the target the caller can see.
    pub considered: i64,
    /// Left out: no Apollo id (they came from a file), nothing Apollo can match them by surely
    /// (no person id and no LinkedIn address: imported before 16 Dec, import the list again; or
    /// added by hand with no LinkedIn), or do-not-contact. A lead added by hand (no import) is
    /// found by its LinkedIn address alone (Add lead, 17 Dec).
    pub skipped: i64,
    /// Leads that need something, past the first [`MAX_PER_PRESS`] (an import's next press).
    pub more: i64,
    pub need_email: i64,
    pub need_phone: i64,
    /// The leads taken, in order (at most [`MAX_PER_PRESS`]).
    pub leads: Vec<Lead>,
}

/// The leads of `target` a press would take, as the caller sees them. `want_phone` false:
/// emails only.
pub async fn eligible(
    conn: &mut PgConnection,
    target: &Target,
    want_phone: bool,
    now: DateTime<Utc>,
) -> Result<Eligible, sqlx::Error> {
    let (import, ids): (Option<Uuid>, Option<Vec<Uuid>>) = match target {
        Target::Import(id) => (Some(*id), None),
        Target::People(ids) => (None, Some(ids.clone())),
    };
    let rows: Vec<(Uuid, bool, bool, bool)> = sqlx::query_as(
        "with target as ( \
           select p.id, p.name, p.email, p.email_bounced, p.hand_edited, p.apollo_id, \
             p.apollo_person_id, p.linkedin_url, p.do_not_contact, p.apollo_refused_email \
           from app.sales_people p \
           where ($1::uuid is not null \
                  and p.id in (select pi.person_id from app.sales_people_imports pi where pi.job_id = $1)) \
              or ($2::uuid[] is not null and p.id = any($2)) \
         ) \
         select t.id, \
           (not t.do_not_contact and ( \
              (t.apollo_id is not null and btrim(t.apollo_id) <> '' \
               and (btrim(coalesce(t.apollo_person_id, '')) <> '' \
                    or btrim(coalesce(t.linkedin_url, '')) <> '')) \
              or (btrim(coalesce(t.linkedin_url, '')) <> '' \
                  and not exists (select 1 from app.sales_people_imports pi \
                                  where pi.person_id = t.id)))), \
           (app.sales_email_missing(t.email, t.email_bounced) \
            and (t.email is null or not ('email' = any(t.hand_edited))) \
            and not app.sales_apollo_refused(t.email, t.apollo_refused_email) and not exists ( \
              select 1 from app.sales_apollo_fetch_people fp \
              join app.sales_apollo_fetches f on f.id = fp.fetch_id \
              where fp.person_id = t.id and f.state = 'running' and f.heartbeat_at > $5 \
                and fp.sent_at is null and fp.want_email)), \
           ($3 and not exists (select 1 from app.sales_phones ph where ph.person_id = t.id and ph.valid and ph.usable) \
              and not exists ( \
                select 1 from app.sales_apollo_fetch_people fp \
                where fp.person_id = t.id and fp.phone_state = 'waiting' and fp.phone_until > $4) \
              and not exists ( \
                select 1 from app.sales_apollo_fetch_people fp \
                join app.sales_apollo_fetches f on f.id = fp.fetch_id \
                where fp.person_id = t.id and f.state = 'running' and f.heartbeat_at > $5 \
                  and fp.sent_at is null and fp.want_phone)) \
         from target t order by t.name, t.id",
    )
    .bind(import)
    .bind(ids)
    .bind(want_phone)
    .bind(now)
    .bind(now - Duration::minutes(STALE_AFTER_MINUTES))
    .fetch_all(conn)
    .await?;
    let mut out = Eligible {
        considered: rows.len() as i64,
        ..Eligible::default()
    };
    for (id, usable, need_email, need_phone) in rows {
        if !usable {
            out.skipped += 1;
            continue;
        }
        if !need_email && !need_phone {
            continue;
        }
        if out.leads.len() >= MAX_PER_PRESS {
            out.more += 1;
            continue;
        }
        out.need_email += i64::from(need_email);
        out.need_phone += i64::from(need_phone);
        out.leads.push(Lead {
            person_id: id,
            want_email: need_email,
            want_phone: need_phone,
        });
    }
    Ok(out)
}

/// Store a press and its leads; returns its id. Call after [`lock_presses`] and [`eligible`]
/// in the same transaction.
pub async fn create(
    conn: &mut PgConnection,
    studio: StudioId,
    by: UserId,
    import_job_id: Option<Uuid>,
    want_phone: bool,
    leads: &[Lead],
    now: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_apollo_fetches \
           (studio_id, import_job_id, started_by, want_phone, total, created_at, heartbeat_at) \
         values ($1, $2, $3, $4, $5, $6, $6) returning id",
    )
    .bind(studio.as_uuid())
    .bind(import_job_id)
    .bind(by.as_uuid())
    .bind(want_phone)
    .bind(leads.len() as i32)
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    let persons: Vec<Uuid> = leads.iter().map(|l| l.person_id).collect();
    let emails: Vec<bool> = leads.iter().map(|l| l.want_email).collect();
    let phones: Vec<bool> = leads.iter().map(|l| l.want_phone).collect();
    sqlx::query(
        "insert into app.sales_apollo_fetch_people \
           (fetch_id, person_id, studio_id, n, want_email, want_phone) \
         select $1, u.person_id, $2, u.n::int, u.want_email, u.want_phone \
         from unnest($3::uuid[], $4::bool[], $5::bool[]) with ordinality \
           as u(person_id, want_email, want_phone, n)",
    )
    .bind(id)
    .bind(studio.as_uuid())
    .bind(&persons)
    .bind(&emails)
    .bind(&phones)
    .execute(conn)
    .await?;
    Ok(id)
}

/// One press at a time per studio is being made (two presses on the same leads would both
/// count them as needing something).
pub async fn lock_presses(conn: &mut PgConnection, studio: StudioId) -> Result<(), sqlx::Error> {
    sqlx::query(
        "select pg_advisory_xact_lock(hashtextextended('sales_apollo_press:' || $1::text, 0))",
    )
    .bind(studio.as_uuid())
    .execute(conn)
    .await?;
    Ok(())
}

/// A press as stored.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct FetchRow {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub import_job_id: Option<Uuid>,
    pub started_by: Uuid,
    pub want_phone: bool,
    pub state: String,
    pub stop_reason: Option<String>,
    pub total: i32,
    pub done: i32,
    pub emails_found: i32,
    pub numbers_asked: i32,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

const FETCH_COLS: &str = "id, studio_id, import_job_id, started_by, want_phone, state, stop_reason, \
     total, done, emails_found, numbers_asked, created_at, finished_at";

pub async fn get(conn: &mut PgConnection, id: Uuid) -> Result<Option<FetchRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {FETCH_COLS} from app.sales_apollo_fetches where id = $1"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// A lead of the next batch, with what Apollo is told to match it by.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct BatchLead {
    pub person_id: Uuid,
    pub want_email: bool,
    pub want_phone: bool,
    /// Apollo's person id ("": only a contact id is known; Apollo then goes by LinkedIn alone).
    pub apollo_person_id: String,
    pub name: String,
    pub company: Option<String>,
    pub website: Option<String>,
    pub linkedin_url: Option<String>,
}

/// The next leads (at most [`BATCH`]) still to go to Apollo, each checked again: an email or a
/// valid number that arrived meanwhile drops that part, a lead marked do-not-contact since the
/// press (5.5), or whose last answer from Apollo was refused (5.7), drops out, and a lead left
/// wanting nothing is counted done without a call. A batch is all leads that want a number or all
/// that do not (Apollo reveals numbers for a whole request, and charges for each): those that want
/// one go first. Empty: none left.
pub async fn next_batch(
    conn: &mut PgConnection,
    fetch_id: Uuid,
    now: DateTime<Utc>,
) -> Result<Vec<BatchLead>, sqlx::Error> {
    loop {
        let rows: Vec<BatchLead> = sqlx::query_as(
            "select fp.person_id, \
               fp.want_email and not p.do_not_contact \
                 and app.sales_email_missing(p.email, p.email_bounced) \
                 and (p.email is null or not ('email' = any(p.hand_edited))) \
                 and not app.sales_apollo_refused(p.email, p.apollo_refused_email) as want_email, \
               fp.want_phone and not p.do_not_contact and not exists ( \
                 select 1 from app.sales_phones ph where ph.person_id = p.id and ph.valid and ph.usable) as want_phone, \
               coalesce(p.apollo_person_id, '') as apollo_person_id, p.name, \
               c.name as company, c.website, p.linkedin_url \
             from app.sales_apollo_fetch_people fp \
             join app.sales_people p on p.id = fp.person_id \
             left join app.companies c on c.id = p.company_id \
             where fp.fetch_id = $1 and fp.sent_at is null \
             order by (fp.want_phone and not exists ( \
                 select 1 from app.sales_phones ph where ph.person_id = p.id and ph.valid and ph.usable)) desc, \
               fp.n \
             limit $2",
        )
        .bind(fetch_id)
        .bind(BATCH as i64)
        .fetch_all(&mut *conn)
        .await?;
        if rows.is_empty() {
            return Ok(rows);
        }
        let (keep, drop): (Vec<BatchLead>, Vec<BatchLead>) = rows
            .into_iter()
            .partition(|r| (r.want_email || r.want_phone) && matchable(r));
        if !drop.is_empty() {
            let ids: Vec<Uuid> = drop.iter().map(|r| r.person_id).collect();
            sqlx::query(
                "update app.sales_apollo_fetch_people set sent_at = $3 \
                 where fetch_id = $1 and person_id = any($2)",
            )
            .bind(fetch_id)
            .bind(&ids)
            .bind(now)
            .execute(&mut *conn)
            .await?;
            sqlx::query(
                "update app.sales_apollo_fetches set done = done + $2, heartbeat_at = $3 where id = $1",
            )
            .bind(fetch_id)
            .bind(ids.len() as i32)
            .bind(now)
            .execute(&mut *conn)
            .await?;
        }
        if let Some(first) = keep.first() {
            let phones = first.want_phone;
            return Ok(keep
                .into_iter()
                .filter(|l| l.want_phone == phones)
                .collect());
        }
    }
}

/// Apollo can be told who the lead is surely: by its person id, or else by its LinkedIn address
/// alone (never by name and company, which can match a namesake).
fn matchable(l: &BatchLead) -> bool {
    !l.apollo_person_id.trim().is_empty()
        || l.linkedin_url
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty())
}

/// Take a batch for Apollo, just before the call: its leads count as sent (never sent again,
/// whatever happens to the call) and done. With `token_hash` (the call asks for numbers), a
/// request keeps only the token's SHA-256, and the leads that want a number wait for it from
/// now on (so a webhook that beats the answer still finds them).
pub async fn claim(
    conn: &mut PgConnection,
    studio: StudioId,
    fetch_id: Uuid,
    leads: &[BatchLead],
    token_hash: Option<&[u8]>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let all: Vec<Uuid> = leads.iter().map(|l| l.person_id).collect();
    sqlx::query(
        "update app.sales_apollo_fetch_people set sent_at = $3 \
         where fetch_id = $1 and person_id = any($2)",
    )
    .bind(fetch_id)
    .bind(&all)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "update app.sales_apollo_fetches set done = done + $2, heartbeat_at = $3 where id = $1",
    )
    .bind(fetch_id)
    .bind(all.len() as i32)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    let Some(token_hash) = token_hash else {
        return Ok(());
    };
    let persons: Vec<Uuid> = leads
        .iter()
        .filter(|l| l.want_phone)
        .map(|l| l.person_id)
        .collect();
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_apollo_requests (studio_id, fetch_id, token_hash, created_at, expires_at) \
         values ($1, $2, $3, $4, $5) returning id",
    )
    .bind(studio.as_uuid())
    .bind(fetch_id)
    .bind(token_hash)
    .bind(now)
    .bind(now + Duration::hours(NUMBER_WAIT_HOURS))
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query(
        "update app.sales_apollo_fetch_people \
         set request_id = $3, phone_state = 'waiting', phone_until = $4 \
         where fetch_id = $1 and person_id = any($2)",
    )
    .bind(fetch_id)
    .bind(&persons)
    .bind(id)
    .bind(now + Duration::hours(NUMBER_WAIT_HOURS))
    .execute(conn)
    .await?;
    Ok(())
}

/// Give a taken batch back: Apollo surely did not do it (busy, not reachable, refused before
/// doing anything). Its leads go again later, or are free for another press.
pub async fn release(
    conn: &mut PgConnection,
    fetch_id: Uuid,
    leads: &[BatchLead],
) -> Result<(), sqlx::Error> {
    let all: Vec<Uuid> = leads.iter().map(|l| l.person_id).collect();
    sqlx::query(
        "update app.sales_apollo_fetch_people \
         set sent_at = null, request_id = null, phone_state = null, phone_until = null \
         where fetch_id = $1 and person_id = any($2)",
    )
    .bind(fetch_id)
    .bind(&all)
    .execute(&mut *conn)
    .await?;
    sqlx::query("update app.sales_apollo_fetches set done = greatest(done - $2, 0) where id = $1")
        .bind(fetch_id)
        .bind(all.len() as i32)
        .execute(conn)
        .await?;
    Ok(())
}

/// Apollo's answer for one lead of a batch: the person it matched, and their email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub apollo_person_id: String,
    pub email: Option<String>,
}

/// Write what a batch's answer brought (the batch was [`claim`]ed): an email fills a missing
/// email (empty, or one that bounced and no rep typed: round 4, 9.7; never a working one, never
/// the same address again, and never one another lead already has), and clears "won't share";
/// a lead that asked for a number and was matched goes on waiting
/// for it, one not matched has none. `answers` lines up with `leads`; `asked_phone`: the call
/// asked for numbers.
pub async fn record_answer(
    conn: &mut PgConnection,
    fetch: &FetchRow,
    leads: &[BatchLead],
    answers: &[Option<Answer>],
    asked_phone: bool,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let studio = StudioId(fetch.studio_id);
    let mut emails = 0;
    let mut waiting = 0;
    // In id order, each lead's row locked first: the lock order of every write to a lead's
    // numbers, so two batches (or a batch and a wrap-up) never wait on each other in a ring.
    let mut order: Vec<usize> = (0..leads.len()).collect();
    order.sort_by_key(|&i| leads[i].person_id);
    for i in order {
        let lead = &leads[i];
        lock_person(conn, lead.person_id).await?;
        let answer = answers.get(i).cloned().flatten();
        let mut email_found = false;
        if lead.want_email
            && let Some(email) = answer
                .as_ref()
                .and_then(|a| a.email.as_deref())
                .and_then(clean_email)
        {
            // Never an email another lead of the studio already has (normalised, 0123): two
            // leads with one email would make every later import of it a doubt.
            let owner: Option<Option<Uuid>> = sqlx::query_scalar(
                "update app.sales_people p set email = $2, email_bounced = false, \
                   email_wont_share_at = null, updated_at = $3 \
                 where p.id = $1 and app.sales_email_missing(p.email, p.email_bounced) \
                   and not ('email' = any(p.hand_edited)) \
                   and p.email is distinct from $2::text::public.citext \
                   and app.sales_email_key(p.email::text) is distinct from app.sales_email_key($2) \
                   and not exists (select 1 from app.sales_people_by_keys( \
                                     array[app.sales_email_key($2)], '{}'::text[], '{}'::text[]) o \
                                   where o <> p.id) \
                 returning p.owner_id",
            )
            .bind(lead.person_id)
            .bind(&email)
            .bind(now)
            .fetch_optional(&mut *conn)
            .await?;
            if let Some(owner) = owner {
                email_found = true;
                emails += 1;
                found_line(conn, studio, fetch, lead.person_id, "email", now).await?;
                people::hint_person(
                    conn,
                    studio,
                    owner.map(UserId),
                    SalesPersonId(lead.person_id),
                )
                .await?;
            } else {
                // Refused: the address that bounced (however spelt: round 6, 5.7), or one another
                // lead has. Remember the answer (round 5, 5.4, widened), so no later press asks
                // (and pays) for it again until the lead's email changes, and say so on the lead.
                // A lead that no longer wants an email (a rep typed one meanwhile) is left alone.
                let marked: Option<(Option<Uuid>, bool)> = sqlx::query_as(
                    "update app.sales_people p \
                     set apollo_refused_email = app.sales_email_digest(p.email::text) || ':' \
                                                || app.sales_email_digest($2) \
                     where p.id = $1 and app.sales_email_missing(p.email, p.email_bounced) \
                       and not ('email' = any(p.hand_edited)) \
                       and app.sales_email_key($2) is not null \
                       and not app.sales_apollo_refused(p.email, p.apollo_refused_email) \
                     returning p.owner_id, \
                       app.sales_email_key(p.email::text) is not distinct from app.sales_email_key($2)",
                )
                .bind(lead.person_id)
                .bind(&email)
                .fetch_optional(&mut *conn)
                .await?;
                if let Some((owner, bounced)) = marked {
                    refused_line(conn, studio, fetch, lead.person_id, bounced, now).await?;
                    people::hint_person(
                        conn,
                        studio,
                        owner.map(UserId),
                        SalesPersonId(lead.person_id),
                    )
                    .await?;
                }
            }
        }
        let asked = lead.want_phone && asked_phone;
        if asked && answer.is_some() {
            waiting += 1;
        }
        // Not matched: no number will come. (A webhook that came first has already decided.)
        sqlx::query(
            "update app.sales_apollo_fetch_people \
             set apollo_person_id = $3, email_found = $4, \
                 phone_state = case when $5 and phone_state = 'waiting' then 'none' \
                                    else phone_state end \
             where fetch_id = $1 and person_id = $2",
        )
        .bind(fetch.id)
        .bind(lead.person_id)
        .bind(answer.as_ref().map(|a| a.apollo_person_id.clone()))
        .bind(email_found)
        .bind(asked && answer.is_none())
        .execute(&mut *conn)
        .await?;
        // No number will come: a lead left with only office lines closes now.
        if asked && answer.is_none() {
            numbers::settle(conn, None, SalesPersonId(lead.person_id), false, now).await?;
        }
    }
    sqlx::query(
        "update app.sales_apollo_fetches \
         set emails_found = emails_found + $2, numbers_asked = numbers_asked + $3, \
             heartbeat_at = $4 \
         where id = $1",
    )
    .bind(fetch.id)
    .bind(emails)
    .bind(waiting)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    live::hint_all(conn, studio, SalesTopic::Board, None).await
}

/// "Found through Apollo: email" (or number) on the lead's history, by whoever pressed.
async fn found_line(
    conn: &mut PgConnection,
    studio: StudioId,
    fetch: &FetchRow,
    person: Uuid,
    what: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    timeline::add(
        conn,
        studio,
        &NewEntry {
            person: SalesPersonId(person),
            at: now,
            actor: Some(UserId(fetch.started_by)),
            kind: EntryKind::Import,
            summary: format!("Found through Apollo: {what}"),
            data: json!({ "apollo_fetch_id": fetch.id, "found": what }),
            ref_id: Some(fetch.id),
        },
    )
    .await
    .map(|_| ())
}

/// The line a lead gets when Apollo's only address for it is the one that bounced (round 5, 5.4).
pub const BOUNCED_ONLY_LINE: &str = "Apollo only has the address that bounced";

/// The line a lead gets when Apollo's address for it is already another lead's (round 6, 5.7).
pub const TAKEN_LINE: &str = "Apollo's email for this lead is already on another lead";

/// [`BOUNCED_ONLY_LINE`] (`bounced`) or [`TAKEN_LINE`] on the lead's history, by whoever pressed.
async fn refused_line(
    conn: &mut PgConnection,
    studio: StudioId,
    fetch: &FetchRow,
    person: Uuid,
    bounced: bool,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let (summary, data) = if bounced {
        (
            BOUNCED_ONLY_LINE,
            json!({ "apollo_fetch_id": fetch.id, "bounced_only": true }),
        )
    } else {
        (
            TAKEN_LINE,
            json!({ "apollo_fetch_id": fetch.id, "email_taken": true }),
        )
    };
    timeline::add(
        conn,
        studio,
        &NewEntry {
            person: SalesPersonId(person),
            at: now,
            actor: Some(UserId(fetch.started_by)),
            kind: EntryKind::Import,
            summary: summary.to_string(),
            data,
            ref_id: Some(fetch.id),
        },
    )
    .await
    .map(|_| ())
}

/// Stop a press before the end: `out_of_credits`, `key_refused`, `not_set_up` or `failed`.
pub async fn stop(
    conn: &mut PgConnection,
    fetch_id: Uuid,
    reason: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let studio: Option<Uuid> = sqlx::query_scalar(
        "update app.sales_apollo_fetches set state = 'stopped', stop_reason = $2, finished_at = $3 \
         where id = $1 and state = 'running' returning studio_id",
    )
    .bind(fetch_id)
    .bind(reason)
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    match studio {
        Some(s) => live::hint_all(conn, StudioId(s), SalesTopic::Board, None).await,
        None => Ok(()),
    }
}

/// A press still `running` whose job showed no sign of life for [`STALE_AFTER_MINUTES`] (it reads
/// as stopped, and its unsent leads are free for another press) is stopped as `failed` now:
/// its job, only late, must not go on sending leads another press may hold (review of the lead
/// page, minor 2). `true` when it was stale.
pub async fn stop_if_stale(
    conn: &mut PgConnection,
    fetch_id: Uuid,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let studio: Option<Uuid> = sqlx::query_scalar(
        "update app.sales_apollo_fetches set state = 'stopped', stop_reason = 'failed', \
         finished_at = $2 where id = $1 and state = 'running' and heartbeat_at <= $3 \
         returning studio_id",
    )
    .bind(fetch_id)
    .bind(now)
    .bind(now - Duration::minutes(STALE_AFTER_MINUTES))
    .fetch_optional(&mut *conn)
    .await?;
    match studio {
        Some(s) => {
            live::hint_all(conn, StudioId(s), SalesTopic::Board, None).await?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Every lead went to Apollo: the press is done (its numbers may still be on their way).
pub async fn finish(
    conn: &mut PgConnection,
    fetch_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let studio: Option<Uuid> = sqlx::query_scalar(
        "update app.sales_apollo_fetches set state = 'done', finished_at = $2 \
         where id = $1 and state = 'running' returning studio_id",
    )
    .bind(fetch_id)
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    match studio {
        Some(s) => live::hint_all(conn, StudioId(s), SalesTopic::Board, None).await,
        None => Ok(()),
    }
}

/// The request a webhook token belongs to, while the token is known and not expired. Apollo may
/// send a batch's numbers in several calls (one a person, or again after a failure), so a token
/// works until it expires; its first use is noted (`used_at`).
pub async fn find_request(
    conn: &mut PgConnection,
    token_hash: &[u8],
    now: DateTime<Utc>,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "update app.sales_apollo_requests set used_at = coalesce(used_at, $2) \
         where token_hash = $1 and expires_at > $2 returning id",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(conn)
    .await
}

/// What a webhook did: leads given a number, of those the leads the rule had closed for having
/// no mobile that are back in play, and leads it named that still wait (nothing new or readable
/// for them, or only office lines).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NumbersApplied {
    pub found: usize,
    pub reopened: usize,
    pub still_waiting: usize,
}

#[derive(sqlx::FromRow)]
struct Waiting {
    fetch_id: Uuid,
    started_by: Uuid,
    person_id: Uuid,
    /// The person Apollo matched (from its answer), else the one the import kept.
    apollo_person_id: Option<String>,
    lead_person_id: Option<String>,
    country: Option<String>,
    owner_id: Option<Uuid>,
}

/// Add the numbers of a webhook to the waiting leads of one request that it names, and only to
/// them: each valid number not already on the lead is added, the first mobile becomes the main
/// number when the lead has no valid main number (an unreadable main one steps down). A
/// landline, toll-free or company number is stored as not usable, never main (the owner, 23
/// Dec); a lead it leaves with only such numbers is not closed while it waits ([`end_waits`]
/// closes it when the wait ends with no mobile). A mobile puts back a lead the rule had closed.
/// A call is never the whole answer (Apollo may send one call a person, or again): a lead it
/// does not name, or names with no mobile, keeps waiting, and "no number" is left to the
/// 24-hour wait.
pub async fn apply_numbers(
    conn: &mut PgConnection,
    studio: StudioId,
    request_id: Uuid,
    numbers: &[(String, Vec<FoundNumber>)],
    now: DateTime<Utc>,
) -> Result<NumbersApplied, sqlx::Error> {
    let waiting: Vec<Waiting> = sqlx::query_as(
        "select fp.fetch_id, f.started_by, fp.person_id, fp.apollo_person_id, \
           p.apollo_person_id as lead_person_id, \
           p.country::text as country, p.owner_id \
         from app.sales_apollo_fetch_people fp \
         join app.sales_apollo_fetches f on f.id = fp.fetch_id \
         join app.sales_people p on p.id = fp.person_id \
         where fp.request_id = $1 and fp.phone_state = 'waiting' \
         order by fp.person_id, fp.fetch_id",
    )
    .bind(request_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut out = NumbersApplied::default();
    for w in waiting {
        let named: Vec<&(String, Vec<FoundNumber>)> = numbers
            .iter()
            .filter(|(id, _)| {
                Some(id) == w.apollo_person_id.as_ref() || Some(id) == w.lead_person_id.as_ref()
            })
            .collect();
        if named.is_empty() {
            continue;
        }
        // The lead's row before its numbers (the order of the wrap-up and the settle).
        lock_person(conn, w.person_id).await?;
        let theirs: Vec<&FoundNumber> = named.iter().flat_map(|(_, n)| n).collect();
        let (mut added, mut usable, mut left_out) = (0, 0, false);
        for found in theirs {
            let Ok(phone) = parse_phone(&found.raw, w.country.as_deref()) else {
                continue;
            };
            // An Indian landline or customer-care number is not stored (29 Dec).
            if indian_unreachable(&phone.e164, Market::India).is_some() {
                left_out = true;
                continue;
            }
            let class = classify_phone(&phone.e164, true, found.corporate);
            // An unreadable main number steps down for the first mobile.
            if class.usable {
                sqlx::query(
                    "update app.sales_phones set is_main = false \
                     where person_id = $1 and is_main and not valid \
                       and not exists (select 1 from app.sales_phones x where x.person_id = $1 and x.e164 = $2)",
                )
                .bind(w.person_id)
                .bind(&phone.e164)
                .execute(&mut *conn)
                .await?;
            }
            let inserted = sqlx::query(
                "insert into app.sales_phones (studio_id, person_id, e164, is_main, raw, created_at, \
                   usable, kind) \
                 select $1, $2, $3, \
                   $6 and not exists (select 1 from app.sales_phones m \
                                      where m.person_id = $2 and m.is_main), \
                   $4, $5, $6, $7 \
                 where not exists (select 1 from app.sales_phones x where x.person_id = $2 and x.e164 = $3)",
            )
            .bind(studio.as_uuid())
            .bind(w.person_id)
            .bind(&phone.e164)
            .bind(&found.raw)
            .bind(now)
            .bind(class.usable)
            .bind(class.kind.as_str())
            .execute(&mut *conn)
            .await?
            .rows_affected();
            added += inserted;
            if class.usable {
                usable += inserted;
            }
        }
        // Remembered for [`end_waits`]: nothing of these is stored to close the lead by.
        if left_out {
            sqlx::query(
                "update app.sales_apollo_fetch_people set left_out_numbers = true \
                 where fetch_id = $1 and person_id = $2",
            )
            .bind(w.fetch_id)
            .bind(w.person_id)
            .execute(&mut *conn)
            .await?;
        }
        if added == 0 {
            out.still_waiting += 1;
            continue;
        }
        // Only office lines: kept, hidden; the lead waits on for a mobile in a later call, and
        // is not closed while it waits (the owner, 23 Dec).
        if usable == 0 {
            numbers::settle(conn, None, SalesPersonId(w.person_id), false, now).await?;
            sqlx::query("update app.sales_people set updated_at = $2 where id = $1")
                .bind(w.person_id)
                .bind(now)
                .execute(&mut *conn)
                .await?;
            out.still_waiting += 1;
            people::hint_person(
                conn,
                studio,
                w.owner_id.map(UserId),
                SalesPersonId(w.person_id),
            )
            .await?;
            continue;
        }
        sqlx::query(
            "update app.sales_apollo_fetch_people set phone_state = 'found' \
             where fetch_id = $1 and person_id = $2",
        )
        .bind(w.fetch_id)
        .bind(w.person_id)
        .execute(&mut *conn)
        .await?;
        // The mobile is main; a lead the rule had closed for having none is back in play.
        if numbers::settle(conn, None, SalesPersonId(w.person_id), false, now).await?
            == Settled::Reopened
        {
            out.reopened += 1;
        }
        out.found += 1;
        sqlx::query("update app.sales_people set updated_at = $2 where id = $1")
            .bind(w.person_id)
            .bind(now)
            .execute(&mut *conn)
            .await?;
        timeline::add(
            conn,
            studio,
            &NewEntry {
                person: SalesPersonId(w.person_id),
                at: now,
                actor: Some(UserId(w.started_by)),
                kind: EntryKind::Import,
                summary: "Found through Apollo: number".into(),
                data: json!({ "apollo_fetch_id": w.fetch_id, "found": "number" }),
                ref_id: Some(w.fetch_id),
            },
        )
        .await?;
        people::hint_person(
            conn,
            studio,
            w.owner_id.map(UserId),
            SalesPersonId(w.person_id),
        )
        .await?;
    }
    live::hint_all(conn, studio, SalesTopic::Board, None).await?;
    Ok(out)
}

/// A press with where its numbers stand.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct FetchView {
    #[sqlx(flatten)]
    pub fetch: FetchRow,
    pub numbers_found: i64,
    pub numbers_waiting: i64,
    pub numbers_none: i64,
}

/// `$2` is now, `$3` the time before which a running press with no sign of life has died.
const VIEW_SQL: &str = "select f.id, f.studio_id, f.import_job_id, f.started_by, f.want_phone, \
       case when f.state = 'running' and f.heartbeat_at <= $3 then 'stopped' else f.state end \
         as state, \
       case when f.state = 'running' and f.heartbeat_at <= $3 then 'failed' else f.stop_reason end \
         as stop_reason, \
       f.total, f.done, f.emails_found, f.numbers_asked, f.created_at, f.finished_at, \
       count(fp.person_id) filter (where fp.phone_state = 'found') as numbers_found, \
       count(fp.person_id) filter (where fp.phone_state = 'waiting' and fp.phone_until > $2) \
         as numbers_waiting, \
       count(fp.person_id) filter (where fp.phone_state = 'none' \
         or (fp.phone_state = 'waiting' and fp.phone_until <= $2)) as numbers_none \
     from app.sales_apollo_fetches f \
     left join app.sales_apollo_fetch_people fp on fp.fetch_id = f.id";

pub async fn view(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<FetchView>, sqlx::Error> {
    sqlx::query_as(&format!("{VIEW_SQL} where f.id = $1 group by f.id"))
        .bind(id)
        .bind(now)
        .bind(now - Duration::minutes(STALE_AFTER_MINUTES))
        .fetch_optional(conn)
        .await
}

/// The newest press of an import's leads.
pub async fn latest_for_import(
    conn: &mut PgConnection,
    import_id: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<FetchView>, sqlx::Error> {
    sqlx::query_as(&format!(
        "{VIEW_SQL} where f.import_job_id = $1 group by f.id order by f.created_at desc, f.id desc limit 1"
    ))
    .bind(import_id)
    .bind(now)
    .bind(now - Duration::minutes(STALE_AFTER_MINUTES))
    .fetch_optional(conn)
    .await
}

/// Where the lead's number from Apollo stands, for the Details tab: `waiting` ("Number on its
/// way from Apollo"), `none` ("Apollo found no number": nothing came within 24 hours, and the
/// lead still has no valid number), or nothing to say.
pub async fn number_wait(
    conn: &mut PgConnection,
    person: Uuid,
    now: DateTime<Utc>,
) -> Result<Option<String>, sqlx::Error> {
    let state: Option<Option<String>> = sqlx::query_scalar(
        "select case \
           when fp.phone_state = 'waiting' and fp.phone_until > $2 then 'waiting' \
           when fp.phone_state in ('waiting', 'none') and not exists ( \
             select 1 from app.sales_phones ph where ph.person_id = $1 and ph.valid and ph.usable) then 'none' \
         end \
         from app.sales_apollo_fetch_people fp \
         where fp.person_id = $1 and fp.phone_state is not null \
         order by fp.sent_at desc nulls last, fp.fetch_id desc limit 1",
    )
    .bind(person)
    .bind(now)
    .fetch_optional(conn)
    .await?;
    Ok(state.flatten())
}

/// End the waits for Apollo's numbers that ran out (24 hours, [`NUMBER_WAIT_HOURS`]; Apollo's
/// webhook address expires with them): each reads "Apollo found no number", and a lead it
/// leaves with only office lines is closed as NNF (the owner, 23 Dec). In the sales system
/// context of `studio`, from the recurring job. Returns how many leads were closed.
pub async fn end_waits(
    conn: &mut PgConnection,
    studio: StudioId,
    now: DateTime<Utc>,
) -> Result<usize, sqlx::Error> {
    let ended: Vec<Uuid> = sqlx::query_scalar(
        "select distinct person_id from app.sales_apollo_fetch_people \
         where studio_id = $1 and phone_state = 'waiting' and phone_until <= $2 \
         order by person_id",
    )
    .bind(studio.as_uuid())
    .bind(now)
    .fetch_all(&mut *conn)
    .await?;
    let mut closed = 0;
    // In id order, each lead's row locked before its waits (the order of a webhook's numbers).
    for person in ended {
        lock_person(conn, person).await?;
        sqlx::query(
            "update app.sales_apollo_fetch_people set phone_state = 'none' \
             where person_id = $1 and phone_state = 'waiting' and phone_until <= $2",
        )
        .bind(person)
        .bind(now)
        .execute(&mut *conn)
        .await?;
        // Office lines that were not stored (29 Dec) count as before: the lead closes. A lead
        // Apollo sent nothing for stays as it is.
        let left_out: bool = sqlx::query_scalar(
            "select exists (select 1 from app.sales_apollo_fetch_people \
             where person_id = $1 and left_out_numbers)",
        )
        .bind(person)
        .fetch_one(&mut *conn)
        .await?;
        if numbers::settle(conn, None, SalesPersonId(person), left_out, now).await?
            == Settled::Closed
        {
            closed += 1;
        }
    }
    Ok(closed)
}

/// Lock a lead's row: the first lock any write to its numbers takes.
async fn lock_person(conn: &mut PgConnection, person: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("select id from app.sales_people where id = $1 for update")
        .bind(person)
        .execute(conn)
        .await?;
    Ok(())
}
