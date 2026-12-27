//! Email threads and messages with known people, and send reservations (`Idempotency-Key`).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ThreadRow {
    pub id: Uuid,
    pub person_id: Uuid,
    pub rep_id: Uuid,
    pub gmail_thread_id: String,
    pub subject: String,
    pub last_at: DateTime<Utc>,
}

const THREAD_COLS: &str = "id, person_id, rep_id, gmail_thread_id, subject, last_at";

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct MessageRow {
    pub id: Uuid,
    pub thread_id: Uuid,
    pub direction: String,
    pub gmail_message_id: String,
    pub rfc_message_id: Option<String>,
    pub from_addr: String,
    pub to_addrs: Vec<String>,
    pub at: DateTime<Utc>,
    pub snippet: String,
    pub body_text: String,
    pub has_attachments: bool,
}

const MESSAGE_COLS: &str = "id, thread_id, direction, gmail_message_id, rfc_message_id, from_addr, \
     to_addrs, at, snippet, body_text, has_attachments";

/// A message to keep.
#[derive(Debug, Clone)]
pub struct NewMessage<'a> {
    pub direction: &'a str,
    pub gmail_message_id: &'a str,
    pub rfc_message_id: Option<&'a str>,
    pub from_addr: &'a str,
    pub to_addrs: &'a [String],
    pub at: DateTime<Utc>,
    pub snippet: &'a str,
    pub body_text: &'a str,
    pub has_attachments: bool,
}

/// The CRM thread of `(rep, gmail thread, person)`, made when new; `last_at` moves forward.
pub async fn upsert_thread(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    rep: UserId,
    gmail_thread_id: &str,
    subject: &str,
    at: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "insert into app.sales_email_threads (studio_id, person_id, rep_id, gmail_thread_id, subject, last_at) \
         values ($1, $2, $3, $4, $5, $6) \
         on conflict (rep_id, gmail_thread_id, person_id) do update set \
           last_at = greatest(app.sales_email_threads.last_at, excluded.last_at), \
           subject = case when app.sales_email_threads.subject = '' then excluded.subject \
                          else app.sales_email_threads.subject end \
         returning id",
    )
    .bind(studio.as_uuid())
    .bind(person.as_uuid())
    .bind(rep.as_uuid())
    .bind(gmail_thread_id)
    .bind(subject.chars().take(300).collect::<String>())
    .bind(at)
    .fetch_one(conn)
    .await
}

/// Keep a message in a thread. `None` when it is already kept.
pub async fn insert_message(
    conn: &mut PgConnection,
    studio: StudioId,
    thread: Uuid,
    m: &NewMessage<'_>,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "insert into app.sales_email_messages (studio_id, thread_id, direction, gmail_message_id, \
           rfc_message_id, from_addr, to_addrs, at, snippet, body_text, has_attachments) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11) \
         on conflict (thread_id, gmail_message_id) do nothing returning id",
    )
    .bind(studio.as_uuid())
    .bind(thread)
    .bind(m.direction)
    .bind(m.gmail_message_id)
    .bind(m.rfc_message_id)
    .bind(m.from_addr)
    .bind(m.to_addrs)
    .bind(m.at)
    .bind(m.snippet.chars().take(300).collect::<String>())
    .bind(m.body_text.chars().take(100_000).collect::<String>())
    .bind(m.has_attachments)
    .fetch_optional(conn)
    .await
}

/// A person's threads, newest first.
pub async fn threads_for(
    conn: &mut PgConnection,
    person: SalesPersonId,
    limit: i64,
) -> Result<Vec<ThreadRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {THREAD_COLS} from app.sales_email_threads where person_id = $1 \
         order by last_at desc, id desc limit $2"
    ))
    .bind(person.as_uuid())
    .bind(limit.clamp(1, 200))
    .fetch_all(conn)
    .await
}

/// The messages of `threads`, oldest first, at most `per_thread` (the newest) of each.
pub async fn messages_of(
    conn: &mut PgConnection,
    threads: &[Uuid],
    per_thread: i64,
) -> Result<Vec<MessageRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {MESSAGE_COLS} from ( \
           select m.*, row_number() over (partition by thread_id order by at desc, id desc) as n \
           from app.sales_email_messages m where thread_id = any($1)) x \
         where n <= $2 order by thread_id, at, id"
    ))
    .bind(threads)
    .bind(per_thread)
    .fetch_all(conn)
    .await
}

pub async fn thread(conn: &mut PgConnection, id: Uuid) -> Result<Option<ThreadRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {THREAD_COLS} from app.sales_email_threads where id = $1"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
}

/// The RFC `Message-ID` of a thread's newest message that has one (to reply to it).
pub async fn last_rfc_id(
    conn: &mut PgConnection,
    thread: Uuid,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "select rfc_message_id from app.sales_email_messages \
         where thread_id = $1 and rfc_message_id is not null order by at desc, id desc limit 1",
    )
    .bind(thread)
    .fetch_optional(conn)
    .await
}

/// Is this Gmail message already kept for `rep`?
pub async fn have_message(
    conn: &mut PgConnection,
    rep: UserId,
    gmail_message_id: &str,
) -> Result<bool, sqlx::Error> {
    let ids = [gmail_message_id.to_string()];
    Ok(!have_messages(conn, rep, &ids).await?.is_empty())
}

/// Which of these Gmail messages are already kept for `rep`: one query for a whole check, on
/// the `gmail_message_id` index (0147; round 6, 3.3: it was a transaction and a scan per id).
pub async fn have_messages(
    conn: &mut PgConnection,
    rep: UserId,
    gmail_message_ids: &[String],
) -> Result<HashSet<String>, sqlx::Error> {
    if gmail_message_ids.is_empty() {
        return Ok(HashSet::new());
    }
    let found: Vec<String> = sqlx::query_scalar(
        "select distinct m.gmail_message_id from app.sales_email_messages m \
           join app.sales_email_threads t on t.id = m.thread_id \
           where t.rep_id = $1 and m.gmail_message_id = any($2)",
    )
    .bind(rep.as_uuid())
    .bind(gmail_message_ids)
    .fetch_all(conn)
    .await?;
    Ok(found.into_iter().collect())
}

/// The addresses of the people `rep` owns (lower case), most recently active first, at most
/// `limit`. Only mail with these addresses is kept from the rep's mailbox.
pub async fn known_addresses(
    conn: &mut PgConnection,
    rep: UserId,
    limit: i64,
) -> Result<HashMap<String, SalesPersonId>, sqlx::Error> {
    let rows: Vec<(String, Uuid)> = sqlx::query_as(
        "select lower(email::text), id from app.sales_people \
         where owner_id = $1 and email is not null and email <> '' \
         order by last_activity_at desc nulls last, id limit $2",
    )
    .bind(rep.as_uuid())
    .bind(limit)
    .fetch_all(conn)
    .await?;
    let mut out = HashMap::with_capacity(rows.len());
    for (email, id) in rows {
        out.entry(email).or_insert(SalesPersonId(id));
    }
    Ok(out)
}

/// Which of `addresses` belong to people `rep` owns in `studio` (lower case → person; the most
/// recently active one when two share an address). Looked up in the database through the
/// address index, so every one of the rep's people counts, not only the most recent ones.
pub async fn people_by_addresses(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    addresses: &[String],
) -> Result<HashMap<String, SalesPersonId>, sqlx::Error> {
    if addresses.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(String, Uuid)> = sqlx::query_as(
        "select lower(email::text), id from app.sales_people \
         where studio_id = $1 and email = any($3::public.citext[]) and owner_id = $2 \
         order by last_activity_at desc nulls last, id",
    )
    .bind(studio.as_uuid())
    .bind(rep.as_uuid())
    .bind(addresses)
    .fetch_all(conn)
    .await?;
    let mut out = HashMap::with_capacity(rows.len());
    for (email, id) in rows {
        out.entry(email).or_insert(SalesPersonId(id));
    }
    Ok(out)
}

/// The address bounced: no more email to this person.
pub async fn set_bounced(
    conn: &mut PgConnection,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let n = sqlx::query(
        "update app.sales_people set email_bounced = true, updated_at = $2 \
         where id = $1 and not email_bounced",
    )
    .bind(person.as_uuid())
    .bind(now)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(n > 0)
}

/// What a send reservation found.
#[derive(Debug, Clone, PartialEq)]
pub enum Reservation {
    /// Ours: go ahead and send.
    New,
    /// The same key is being sent right now.
    InProgress,
    /// Already sent: the first answer.
    Done(serde_json::Value),
}

/// Reserve `(rep, key)` before sending. Committed on its own so a second request sees it.
pub async fn reserve_send(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    key: &str,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<Reservation, sqlx::Error> {
    let inserted = sqlx::query(
        "insert into app.sales_email_sends (rep_id, idempotency_key, studio_id, person_id, state, created_at) \
         values ($1, $2, $3, $4, 'sending', $5) on conflict do nothing",
    )
    .bind(rep.as_uuid())
    .bind(key)
    .bind(studio.as_uuid())
    .bind(person.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if inserted == 1 {
        return Ok(Reservation::New);
    }
    let (state, answer): (String, Option<serde_json::Value>) = sqlx::query_as(
        "select state, answer from app.sales_email_sends where rep_id = $1 and idempotency_key = $2",
    )
    .bind(rep.as_uuid())
    .bind(key)
    .fetch_one(conn)
    .await?;
    Ok(match (state.as_str(), answer) {
        ("sent", Some(a)) => Reservation::Done(a),
        _ => Reservation::InProgress,
    })
}

pub async fn finish_send(
    conn: &mut PgConnection,
    rep: UserId,
    key: &str,
    answer: &serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_email_sends set state = 'sent', answer = $3 \
         where rep_id = $1 and idempotency_key = $2",
    )
    .bind(rep.as_uuid())
    .bind(key)
    .bind(answer)
    .execute(conn)
    .await?;
    Ok(())
}

/// Hold the rep's sends to the person for the rest of the transaction: two Sends at once check
/// for each other one after the other.
pub async fn lock_sends(
    conn: &mut PgConnection,
    rep: UserId,
    person: SalesPersonId,
) -> Result<(), sqlx::Error> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended('sales-send:' || $1::text || ':' || $2::text, 0))")
        .bind(rep.as_uuid())
        .bind(person.as_uuid())
        .execute(conn)
        .await?;
    Ok(())
}

/// Whether another send of `rep` to `person` (another key) is still going and began after
/// `since`: a second Send then waits (review of 17 Dec: a send that outlived its request must not
/// go twice). A send that never finished (the process stopped mid-send) stops counting at
/// `since`.
pub async fn sending_to(
    conn: &mut PgConnection,
    rep: UserId,
    person: SalesPersonId,
    key: &str,
    since: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.sales_email_sends \
         where rep_id = $1 and person_id = $2 and idempotency_key <> $3 \
           and state = 'sending' and created_at > $4)",
    )
    .bind(rep.as_uuid())
    .bind(person.as_uuid())
    .bind(key)
    .bind(since)
    .fetch_one(conn)
    .await
}

/// The send failed: free the key so the rep can try again.
pub async fn drop_send(conn: &mut PgConnection, rep: UserId, key: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "delete from app.sales_email_sends where rep_id = $1 and idempotency_key = $2 and state = 'sending'",
    )
    .bind(rep.as_uuid())
    .bind(key)
    .execute(conn)
    .await?;
    Ok(())
}
