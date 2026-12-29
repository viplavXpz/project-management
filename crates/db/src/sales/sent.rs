//! Emails the reps sent (29 Dec 2026): each lead's count and latest, and the sales lead's
//! "Sent emails" list. A meeting reminder the portal sent by itself counts nowhere. Every query
//! runs as the caller, so row-level security decides which leads' emails are seen.

use std::collections::HashMap;

use chrono::{DateTime, NaiveDate, Utc};
use domain::sales::market::Market;
use sqlx::PgConnection;
use uuid::Uuid;

/// What a lead's row says about the emails sent to them.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LeadMail {
    pub person_id: Uuid,
    pub sent: i64,
    pub last_at: DateTime<Utc>,
    /// The rep who sent the latest.
    pub last_from: String,
    pub last_subject: String,
}

/// The sent emails of these people; one with none is absent.
pub async fn mail_of(
    conn: &mut PgConnection,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, LeadMail>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<LeadMail> = sqlx::query_as(
        "select distinct on (t.person_id) t.person_id, \
                count(*) over (partition by t.person_id) as sent, m.at as last_at, \
                coalesce(u.display_name, m.from_addr) as last_from, t.subject as last_subject \
         from app.sales_email_threads t \
         join app.sales_email_messages m on m.thread_id = t.id \
         left join app.users u on u.id = t.rep_id \
         where t.person_id = any($1) and m.direction = 'out' and not m.reminder \
         order by t.person_id, m.at desc, m.id desc",
    )
    .bind(ids)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.person_id, r)).collect())
}

/// A meeting reminder, just kept: it counts nowhere.
pub async fn mark_reminder(
    conn: &mut PgConnection,
    thread: Uuid,
    gmail_message_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_email_messages set reminder = true \
         where thread_id = $1 and gmail_message_id = $2",
    )
    .bind(thread)
    .bind(gmail_message_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Which sent emails to list.
#[derive(Debug, Clone, Copy, Default)]
pub struct SentFilter {
    pub rep: Option<Uuid>,
    /// IST days, both included.
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub market: Option<Market>,
    pub replied: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SentRow {
    pub id: Uuid,
    pub at: DateTime<Utc>,
    pub rep_id: Uuid,
    pub rep_name: String,
    pub person_id: Uuid,
    pub person_name: String,
    pub company_name: Option<String>,
    pub to_addrs: Vec<String>,
    pub subject: String,
    pub has_attachments: bool,
    /// Sent from Gmail itself and found by the mailbox check; else sent from the portal.
    pub from_gmail: bool,
    /// A message came back in the same thread after it (an automatic reply is none).
    pub replied: bool,
    /// How many match the filters, on every page.
    pub total: i64,
}

/// One page of the sent emails, newest first. A page past the end is empty.
pub async fn list(
    conn: &mut PgConnection,
    f: &SentFilter,
    limit: i64,
    offset: i64,
) -> Result<Vec<SentRow>, sqlx::Error> {
    sqlx::query_as(
        "select x.*, count(*) over () as total from ( \
           select m.id, m.at, t.rep_id, coalesce(u.display_name, m.from_addr) as rep_name, \
                  p.id as person_id, p.name as person_name, c.name as company_name, m.to_addrs, \
                  t.subject, m.has_attachments, \
                  exists (select 1 from app.sales_timeline tl \
                          where tl.person_id = p.id and tl.kind = 'email' and tl.ref_id = m.id \
                            and tl.data ->> 'from_mailbox' = 'true') as from_gmail, \
                  exists (select 1 from app.sales_email_messages r \
                          where r.thread_id = m.thread_id and r.direction = 'in' and r.at > m.at \
                            and not exists (select 1 from app.sales_timeline a \
                                            where a.person_id = p.id and a.kind = 'email' \
                                              and a.ref_id = r.id \
                                              and a.data ->> 'auto_reply' = 'true')) as replied \
           from app.sales_email_messages m \
           join app.sales_email_threads t on t.id = m.thread_id \
           join app.sales_people p on p.id = t.person_id \
           left join app.companies c on c.id = p.company_id \
           left join app.users u on u.id = t.rep_id \
           where m.direction = 'out' and not m.reminder \
             and ($1::uuid is null or t.rep_id = $1) \
             and ($2::date is null or m.at >= $2::timestamp at time zone 'Asia/Kolkata') \
             and ($3::date is null or m.at < ($3::date + 1)::timestamp at time zone 'Asia/Kolkata') \
             and ($4::text is null or p.market = $4) \
         ) x \
         where ($5::boolean is null or x.replied = $5) \
         order by x.at desc, x.id desc limit $6 offset $7",
    )
    .bind(f.rep)
    .bind(f.from)
    .bind(f.to)
    .bind(f.market.map(Market::as_str))
    .bind(f.replied)
    .bind(limit)
    .bind(offset)
    .fetch_all(conn)
    .await
}
