//! The Inbox: reading it, Done and Undo, and Claim (design §8.6). The flags themselves live on
//! the person (`db::sales::inbox::{raise, clear}`); this is the list over them.
//!
//! Unassigned rows are invisible to a rep under row-level security, so the list, the count and
//! Claim are definer functions of migration 0059 that apply the rule themselves: a rep sees
//! their own rows and unassigned ones, the sales lead sees all.

use chrono::{DateTime, Duration, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::chat::InboxFilter;
use domain::sales::chat::inbox::UNDO_SECS;
use domain::sales::ids::SalesPersonId;
use domain::sales::inbox::Channel;
use domain::sales::live::SalesTopic;
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::{Value, json};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{self, AuditEntry};
use crate::sales::{inbox as flags, live, people, timeline};

/// One Inbox row: a person with something waiting.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct InboxRow {
    pub person_id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    pub owner_id: Option<Uuid>,
    pub needs_whatsapp_at: Option<DateTime<Utc>>,
    pub needs_email_at: Option<DateTime<Utc>>,
    pub needs_call_at: Option<DateTime<Utc>>,
    pub needs_whatsapp_last_at: Option<DateTime<Utc>>,
    pub needs_email_last_at: Option<DateTime<Utc>>,
    pub needs_call_last_at: Option<DateTime<Utc>>,
    pub needs_preview: Option<String>,
    pub waiting_since: DateTime<Utc>,
    pub do_not_contact: bool,
    pub whatsapp_opt_out: bool,
    pub main_phone_id: Option<Uuid>,
    pub main_phone: Option<String>,
    pub main_phone_valid: Option<bool>,
}

impl InboxRow {
    /// The waiting channels: (channel, oldest wait, newest wait).
    pub fn channels(&self) -> Vec<(Channel, DateTime<Utc>, DateTime<Utc>)> {
        [
            (
                Channel::WhatsApp,
                self.needs_whatsapp_at,
                self.needs_whatsapp_last_at,
            ),
            (
                Channel::Email,
                self.needs_email_at,
                self.needs_email_last_at,
            ),
            (Channel::Call, self.needs_call_at, self.needs_call_last_at),
        ]
        .into_iter()
        .filter_map(|(c, first, last)| first.map(|f| (c, f, last.unwrap_or(f))))
        .collect()
    }
}

/// A page of the Inbox, oldest waiting first, after the keyset `after` (waiting since, person).
pub async fn list(
    conn: &mut PgConnection,
    filter: InboxFilter,
    channel: Option<Channel>,
    after: Option<(DateTime<Utc>, Uuid)>,
    limit: i64,
) -> Result<Vec<InboxRow>, sqlx::Error> {
    sqlx::query_as(
        "select person_id, name, company_name, owner_id, needs_whatsapp_at, needs_email_at, \
                needs_call_at, needs_whatsapp_last_at, needs_email_last_at, needs_call_last_at, \
                needs_preview, waiting_since, do_not_contact, whatsapp_opt_out, \
                main_phone_id, main_phone, main_phone_valid \
         from app.sales_inbox_rows($1, $2, $3, $4, $5)",
    )
    .bind(filter.as_str())
    .bind(channel.map(Channel::as_str))
    .bind(after.map(|a| a.0))
    .bind(after.map(|a| a.1))
    .bind(limit.clamp(1, 100) as i32)
    .fetch_all(conn)
    .await
}

/// How many rows wait under `filter` (every channel).
pub async fn count(conn: &mut PgConnection, filter: InboxFilter) -> Result<i64, sqlx::Error> {
    let n: i32 = sqlx::query_scalar("select app.sales_inbox_count($1)")
        .bind(filter.as_str())
        .fetch_one(conn)
        .await?;
    Ok(i64::from(n))
}

/// Is this an unassigned row with something waiting (so a rep must claim it first)?
pub async fn claimable(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.sales_inbox_claimable($1)")
        .bind(person.as_uuid())
        .fetch_one(conn)
        .await
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimOutcome {
    /// The caller now owns the person (and the company, with everyone there).
    Claimed {
        moved: Vec<SalesPersonId>,
    },
    /// The caller already owned the row.
    Mine,
    /// Another rep got there first.
    AlreadyClaimed,
    NotFound,
}

/// Claim an unassigned row. One rep wins; a timeline entry and an audit event record it.
pub async fn claim(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<ClaimOutcome, sqlx::Error> {
    let v: Value = sqlx::query_scalar("select app.sales_inbox_claim($1, $2)")
        .bind(person.as_uuid())
        .bind(now)
        .fetch_one(&mut *conn)
        .await?;
    match v["result"].as_str().unwrap_or("not_found") {
        "mine" => Ok(ClaimOutcome::Mine),
        "already_claimed" => Ok(ClaimOutcome::AlreadyClaimed),
        "claimed" => {
            let moved: Vec<SalesPersonId> = v["moved"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x.as_str()?.parse().ok().map(SalesPersonId))
                .collect();
            for p in &moved {
                timeline::add(
                    conn,
                    studio,
                    &NewEntry {
                        person: *p,
                        at: now,
                        actor: Some(rep),
                        kind: EntryKind::Owner,
                        summary: String::new(),
                        data: json!({ "from": null, "to": rep.as_uuid(), "claimed": true }),
                        ref_id: None,
                    },
                )
                .await?;
            }
            audit::record(
                conn,
                AuditEntry {
                    actor: Some(rep),
                    preview_of: None,
                    action: "sales.owner_changed",
                    target_type: "sales_person",
                    target_id: Some(person.as_uuid()),
                    data: json!({ "from": null, "to": rep.as_uuid(), "claimed": true, "people": moved.len() }),
                    at: now,
                },
            )
            .await?;
            live::hint_user(conn, studio, rep, SalesTopic::Inbox, Some(person.as_uuid())).await?;
            live::hint_user(conn, studio, rep, SalesTopic::Today, None).await?;
            live::hint_all(conn, studio, SalesTopic::Inbox, Some(person.as_uuid())).await?;
            live::hint_all(conn, studio, SalesTopic::Board, None).await?;
            Ok(ClaimOutcome::Claimed { moved })
        }
        _ => Ok(ClaimOutcome::NotFound),
    }
}

/// What Done did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    /// The channels it cleared; a channel with a newer wait than `seen_at` is left as it was.
    pub cleared: Vec<Channel>,
    /// Valid for [`UNDO_SECS`]; none when nothing was cleared.
    pub undo_token: Option<Uuid>,
}

/// Clear every waiting channel of `person` whose newest wait is no later than `seen_at`; with
/// `only`, just those channels (the lead page's reply banner names a reply, never the missed
/// call: round 2, 24 Dec). `None`: the person is not visible to the caller.
pub async fn done(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    person: SalesPersonId,
    seen_at: DateTime<Utc>,
    only: Option<&[Channel]>,
    now: DateTime<Utc>,
) -> Result<Option<Done>, sqlx::Error> {
    let Some(p) = people::person(conn, person).await? else {
        return Ok(None);
    };
    // A colleague covering for the owner keeps the lead to the end of this Done, though clearing
    // its last flag takes it out of the cover (audit 23 Dec).
    crate::sales::crm::status::hold_cover(conn, person).await?;
    // Old tokens of this rep are no use any more.
    sqlx::query("delete from app.sales_inbox_undo where user_id = $1 and expires_at < $2")
        .bind(rep.as_uuid())
        .bind(now)
        .execute(&mut *conn)
        .await?;
    let before = [
        (
            Channel::WhatsApp,
            p.needs_whatsapp_at,
            p.needs_whatsapp_last_at,
        ),
        (Channel::Email, p.needs_email_at, p.needs_email_last_at),
        (Channel::Call, p.needs_call_at, p.needs_call_last_at),
    ];
    let mut cleared = Vec::new();
    let mut snapshot = serde_json::Map::new();
    for (ch, first, last) in before {
        let Some(first) = first else { continue };
        if only.is_some_and(|o| !o.contains(&ch)) {
            continue;
        }
        if flags::clear(conn, person, ch, seen_at).await? {
            cleared.push(ch);
            snapshot.insert(
                ch.as_str().to_string(),
                json!({ "at": first, "last": last.unwrap_or(first) }),
            );
        }
    }
    let undo_token = if cleared.is_empty() {
        None
    } else {
        snapshot.insert("preview".into(), json!(p.needs_preview));
        let token: Uuid = sqlx::query_scalar(
            "insert into app.sales_inbox_undo (studio_id, person_id, user_id, snapshot, expires_at) \
             values ($1, $2, $3, $4, $5) returning token",
        )
        .bind(studio.as_uuid())
        .bind(person.as_uuid())
        .bind(rep.as_uuid())
        .bind(Value::Object(snapshot))
        .bind(now + Duration::seconds(UNDO_SECS))
        .fetch_one(&mut *conn)
        .await?;
        Some(token)
    };
    Ok(Some(Done {
        cleared,
        undo_token,
    }))
}

/// What Undo did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Undone {
    /// These channels are waiting again (none when a newer message has raised the row since).
    Restored(Vec<Channel>),
    /// The token is unknown, used, expired, or not this rep's.
    Expired,
}

/// Put back what Done cleared, but only a channel that is still clear and has had no newer
/// incoming message since: a reply that arrived after Done keeps its own flag untouched.
pub async fn undo(
    conn: &mut PgConnection,
    studio: StudioId,
    rep: UserId,
    token: Uuid,
    now: DateTime<Utc>,
) -> Result<Undone, sqlx::Error> {
    let row: Option<(Uuid, Value)> = sqlx::query_as(
        "delete from app.sales_inbox_undo where token = $1 and user_id = $2 and expires_at >= $3 \
         returning person_id, snapshot",
    )
    .bind(token)
    .bind(rep.as_uuid())
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((person, snap)) = row else {
        return Ok(Undone::Expired);
    };
    let mut restored = Vec::new();
    for ch in [Channel::WhatsApp, Channel::Email, Channel::Call] {
        let Some(s) = snap.get(ch.as_str()) else {
            continue;
        };
        let (Some(at), Some(last)) = (
            s["at"]
                .as_str()
                .and_then(|t| t.parse::<DateTime<Utc>>().ok()),
            s["last"]
                .as_str()
                .and_then(|t| t.parse::<DateTime<Utc>>().ok()),
        ) else {
            continue;
        };
        // A WhatsApp message newer than the wait that was cleared means the thread moved on.
        if ch == Channel::WhatsApp {
            let newer: bool = sqlx::query_scalar(
                "select exists (select 1 from app.sales_wa_messages \
                   where person_id = $1 and direction = 'in' and at > $2)",
            )
            .bind(person)
            .bind(last)
            .fetch_one(&mut *conn)
            .await?;
            if newer {
                continue;
            }
        }
        let col = ch.column();
        let lastcol = ch.last_column();
        let n = sqlx::query(&format!(
            "update app.sales_people set {col} = $2, {lastcol} = $3, \
               needs_preview = coalesce(needs_preview, $4) \
             where id = $1 and {col} is null"
        ))
        .bind(person)
        .bind(at)
        .bind(last)
        .bind(snap["preview"].as_str())
        .execute(&mut *conn)
        .await?
        .rows_affected();
        if n > 0 {
            restored.push(ch);
        }
    }
    if !restored.is_empty() {
        let owner: Option<Uuid> =
            sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
                .bind(person)
                .fetch_one(&mut *conn)
                .await?;
        if let Some(owner) = owner {
            live::hint_user(conn, studio, UserId(owner), SalesTopic::Inbox, Some(person)).await?;
        }
        live::hint_all(conn, studio, SalesTopic::Inbox, Some(person)).await?;
    }
    Ok(Undone::Restored(restored))
}
