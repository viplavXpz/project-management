//! What arrives on the shared WhatsApp number for a sales person (design §8.4). Runs in the
//! sales system context ([`crate::sales::with_system`]): the webhook has no signed-in user.
//!
//! The webhook handler turns Meta's events into the neutral inputs here (this crate does not
//! know the notifier's types) and then runs the portal's own handling unchanged, except that a
//! number that belongs to a sales person and to no portal user is not forwarded to the studio.

use chrono::{DateTime, Utc};
use domain::ids::StudioId;
use domain::sales::chat::refusal::{
    STOPPED_MARKETING, STOPPED_MARKETING_CODE, refusal_message, stopped_marketing,
};
use domain::sales::ids::SalesPersonId;
use domain::sales::inbox::Channel;
use domain::sales::live::SalesTopic;
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::messages;
use crate::sales::{inbox, jobs, live, people, timeline};

/// A person's message, as read from Meta's webhook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundMessage {
    pub wa_message_id: String,
    /// `+<digits>`.
    pub from_e164: String,
    /// Meta's type: `text`, `image`, `document`, `audio`, `video`, `sticker`, `button`, ...
    pub kind: String,
    /// The text, or the caption of a picture or document; empty when there is none.
    pub text: String,
    pub media_id: Option<String>,
    pub mime_type: Option<String>,
    pub file_name: Option<String>,
    /// When Meta says the person sent it; falls back to the time we received it.
    pub sent_at: Option<DateTime<Utc>>,
}

/// What the sales side did with an incoming message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SalesHandled {
    /// The number belongs to a sales person.
    pub sales_person: bool,
    /// The number also belongs to a portal user (a client, or staff): the studio gets it too.
    pub portal_user: bool,
    /// Saved as a new message (a repeat delivery is not).
    pub stored: bool,
}

impl SalesHandled {
    pub const NOT_SALES: SalesHandled = SalesHandled {
        sales_person: false,
        portal_user: false,
        stored: false,
    };

    /// Whether the studio should also be told (the portal's own handling runs). A number that is
    /// only a sales person's stays in the sales thread.
    pub fn forward_to_studio(&self) -> bool {
        !self.sales_person || self.portal_user
    }
}

/// The placeholder body of a message that is a picture, document or the like.
pub fn media_placeholder(kind: &str) -> &'static str {
    match kind {
        "image" => "(picture)",
        "document" => "(document)",
        "video" => "(video)",
        "audio" | "voice" => "(voice note)",
        "sticker" => "(sticker)",
        "location" => "(location)",
        "contacts" => "(contact card)",
        _ => "(a message we cannot show)",
    }
}

/// Handle one incoming message. `stop` says the text is a STOP reply (the portal's own rule).
pub async fn sales_inbound(
    conn: &mut PgConnection,
    studio: StudioId,
    m: &InboundMessage,
    stop: bool,
    now: DateTime<Utc>,
) -> Result<SalesHandled, sqlx::Error> {
    // A number two reps' people share is nobody's guess: it goes to the sales lead's person
    // for that number, never to whichever rep touched theirs last.
    let (person, rep) = match people::match_phone(conn, studio, &m.from_e164).await? {
        people::PhoneMatch::Nobody => return Ok(SalesHandled::NOT_SALES),
        people::PhoneMatch::One(o) => (o.person, o.owner),
        people::PhoneMatch::Shared => (
            people::shared_number_person(conn, studio, &m.from_e164, now).await?,
            None,
        ),
    };
    let portal_user: bool = sqlx::query_scalar("select app.sales_wa_portal_user($1)")
        .bind(&m.from_e164)
        .fetch_one(&mut *conn)
        .await?;
    let at = m.sent_at.map(|t| t.min(now)).unwrap_or(now);
    let body = if !m.text.trim().is_empty() {
        m.text.clone()
    } else if m.kind == "text" || m.kind == "button" {
        String::new()
    } else {
        media_placeholder(&m.kind).to_string()
    };
    let media = m.media_id.as_deref().filter(|_| {
        matches!(
            m.kind.as_str(),
            "image" | "document" | "video" | "audio" | "voice" | "sticker"
        )
    });

    let inserted: Option<Uuid> = sqlx::query_scalar(
        "insert into app.sales_wa_messages \
           (studio_id, person_id, direction, body, status, at, wa_message_id) \
         values ($1, $2, 'in', $3, 'delivered', $4, $5) \
         on conflict (studio_id, wa_message_id) where wa_message_id is not null do nothing \
         returning id",
    )
    .bind(studio.as_uuid())
    .bind(person.as_uuid())
    .bind(&body)
    .bind(at)
    .bind(&m.wa_message_id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(message_id) = inserted else {
        // The same delivery again: nothing new for anyone.
        return Ok(SalesHandled {
            sales_person: true,
            portal_user,
            stored: false,
        });
    };
    sqlx::query(
        "update app.sales_people set last_activity_at = greatest(last_activity_at, $2) where id = $1",
    )
    .bind(person.as_uuid())
    .bind(at)
    .execute(&mut *conn)
    .await?;

    if stop {
        // Everyone in the book with this number is told no more (the number is the person).
        let ids: Vec<Uuid> = sqlx::query_scalar(
            "update app.sales_people p set whatsapp_opt_out = true, updated_at = $3 \
             where p.studio_id = $1 and not p.whatsapp_opt_out and exists ( \
               select 1 from app.sales_phones ph \
               where ph.studio_id = $1 and ph.person_id = p.id and ph.e164 = $2) \
             returning p.id",
        )
        .bind(studio.as_uuid())
        .bind(&m.from_e164)
        .bind(now)
        .fetch_all(&mut *conn)
        .await?;
        for id in ids {
            timeline::add(
                conn,
                studio,
                &NewEntry {
                    person: SalesPersonId(id),
                    at: now,
                    actor: None,
                    kind: EntryKind::WhatsApp,
                    summary: "Replied STOP. No more WhatsApp messages.".into(),
                    data: json!({ "opt_out": true }),
                    ref_id: Some(message_id),
                },
            )
            .await?;
        }
    } else {
        inbox::raise(conn, person, Channel::WhatsApp, at, &preview(&body)).await?;
    }

    if let Some(media_id) = media {
        jobs::enqueue(
            conn,
            studio,
            "chat.fetch_media",
            &json!({
                "message_id": message_id,
                "person_id": person.as_uuid(),
                "media_id": media_id,
                "mime_type": m.mime_type,
                "file_name": m.file_name,
            }),
            &format!("chat.fetch_media:{message_id}"),
            now,
        )
        .await?;
    }

    // An open thread refreshes: the rep, and the sales lead.
    if let Some(rep) = rep {
        live::hint_user(
            conn,
            studio,
            rep,
            SalesTopic::Person,
            Some(person.as_uuid()),
        )
        .await?;
    }
    live::hint_all(conn, studio, SalesTopic::Person, Some(person.as_uuid())).await?;
    Ok(SalesHandled {
        sales_person: true,
        portal_user,
        stored: true,
    })
}

fn preview(body: &str) -> String {
    body.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Meta's delivery status for a message of ours: `true` when it was one of ours (and is applied).
/// A failure shows the rep plain words.
pub async fn sales_status(
    conn: &mut PgConnection,
    studio: StudioId,
    wa_message_id: &str,
    status: &str,
    error_code: Option<i64>,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let error = (status == "failed").then(|| refusal_message(error_code).to_string());
    let found =
        messages::apply_status(conn, studio, wa_message_id, status, error.as_deref(), now).await?;
    if found {
        if let Some(why) = error.as_deref() {
            crate::sales::reminders::delivery_failed(conn, studio, wa_message_id, why, now).await?;
        }
        let row: Option<(Uuid, Uuid, Option<Uuid>)> = sqlx::query_as(
            "select m.id, m.person_id, p.owner_id from app.sales_wa_messages m \
             join app.sales_people p on p.id = m.person_id \
             where m.studio_id = $1 and m.wa_message_id = $2",
        )
        .bind(studio.as_uuid())
        .bind(wa_message_id)
        .fetch_optional(&mut *conn)
        .await?;
        // Meta's 131050: they stopped marketing messages from us. Opted out as B14 (B18).
        if status == "failed"
            && stopped_marketing(error_code)
            && let Some((message, person, _)) = row
        {
            opt_out_stopped_marketing(conn, studio, SalesPersonId(person), message, now).await?;
        }
        if let Some((_, person, Some(owner))) = row {
            live::hint_user(
                conn,
                studio,
                domain::ids::UserId(owner),
                SalesTopic::Person,
                Some(person),
            )
            .await?;
        }
    }
    Ok(found)
}

/// A send Meta refused or failed with 131050 ("this person stopped marketing messages from
/// you"): B18 (the owner, 26 Dec) treats it as B14's signal. Everyone in the book with the
/// person's main number (and the person) is opted out of WhatsApp, each with one history line
/// for that message: Meta repeating the status, after a rep turned WhatsApp back on (B6), writes
/// and changes nothing. Runs in the sales system context (the number may be another rep's lead).
/// Returns who was opted out.
pub async fn opt_out_stopped_marketing(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    message: Uuid,
    now: DateTime<Utc>,
) -> Result<Vec<SalesPersonId>, sqlx::Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "update app.sales_people p set whatsapp_opt_out = true, updated_at = $4 \
         where p.studio_id = $1 and not p.whatsapp_opt_out \
           and p.id = any(array[$2::uuid] || array( \
             select ph.person_id from app.sales_phones ph \
             join app.sales_phones main on main.studio_id = $1 and main.person_id = $2 \
               and main.is_main and main.e164 = ph.e164 \
             where ph.studio_id = $1)) \
           and not exists (select 1 from app.sales_timeline t \
             where t.person_id = p.id and t.kind = 'whatsapp' and t.ref_id = $3 \
               and t.data ? 'wa_error') \
         returning p.id",
    )
    .bind(studio.as_uuid())
    .bind(person.as_uuid())
    .bind(message)
    .bind(now)
    .fetch_all(&mut *conn)
    .await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let who = SalesPersonId(id);
        timeline::add(
            conn,
            studio,
            &NewEntry {
                person: who,
                at: now,
                actor: None,
                kind: EntryKind::WhatsApp,
                summary: STOPPED_MARKETING.into(),
                data: json!({ "opt_out": true, "wa_error": STOPPED_MARKETING_CODE }),
                ref_id: Some(message),
            },
        )
        .await?;
        let owner = people::person(conn, who).await?.and_then(|p| p.owner());
        people::hint_person(conn, studio, owner, who).await?;
        out.push(who);
    }
    Ok(out)
}

/// A status nobody has claimed (not a portal send, not a saved sales message): keep it a while
/// for a sales message still being saved.
pub async fn park_status(
    conn: &mut PgConnection,
    studio: StudioId,
    wa_message_id: &str,
    status: &str,
    error_code: Option<i64>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let error = (status == "failed").then(|| refusal_message(error_code).to_string());
    messages::park_status(conn, studio, wa_message_id, status, error.as_deref(), now).await
}

/// Pending early statuses older than `before` are dropped (a status for a message we never
/// saved). Returns how many.
pub async fn purge_pending(
    conn: &mut PgConnection,
    before: DateTime<Utc>,
) -> Result<u64, sqlx::Error> {
    Ok(
        sqlx::query("delete from app.sales_wa_pending_status where at < $1")
            .bind(before)
            .execute(conn)
            .await?
            .rows_affected(),
    )
}
