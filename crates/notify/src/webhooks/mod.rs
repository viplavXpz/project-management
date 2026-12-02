//! Provider webhooks (S3): what SES (through SNS) and Meta tell us after a send.
//!
//! - [`sns`]: verify an SNS message (signature, topic, certificate host), parse SES bounce,
//!   complaint and delivery events, and apply them.
//! - [`meta`]: verify Meta's `X-Hub-Signature-256`, parse status and inbound-message events,
//!   and apply them (STOP opt-out, undeliverable numbers, replies to forward).
//! - [`unsubscribe`]: the one-click unsubscribe token S1 puts in every notification email.
//!
//! Every write goes through the definer functions of migration 0028 (the API verifies the
//! signature first; the webhook has no signed-in user), so this module writes no SQL schema.
//! [`fallback_failed_whatsapp`] is the notifier's half of Meta's `failed` status: the webhook
//! only marks the send failed (and clears its payload), so the email fallback is recomposed
//! from the outbox row.

pub mod meta;
pub mod sns;
pub mod unsubscribe;

use chrono::{DateTime, Utc};
use db::notify_side::contacts;
use domain::ids::{ProjectId, StudioId, UserId};
use domain::notify::catalogue::{Category, Channel, EventKey, spec};
use domain::notify::wording::compose;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::config::NotifierConfig;
use crate::fanout::{self, NewSend, email_paused, email_skip};
use crate::{facts, outbox};

/// Webhook bodies are at most this big (`413` above it).
pub const MAX_BODY: usize = 256 * 1024;

/// Why a webhook was refused. Never echoed to the caller: the answer is a bare status.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum WebhookError {
    /// The signature, topic or certificate did not check out.
    #[error("forged or foreign message")]
    Forged,
    /// The body is not what the provider sends.
    #[error("malformed: {0}")]
    Malformed(&'static str),
    /// The signing certificate could not be fetched or read.
    #[error("certificate: {0}")]
    Certificate(String),
}

/// Constant-time equality of two byte strings (compared through an HMAC, so neither where they
/// differ nor their lengths show in the time taken).
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    use hmac::{Hmac, Mac};
    let digest = |x: &[u8]| {
        let mut m = Hmac::<sha2::Sha256>::new_from_slice(b"notify-webhook-eq").expect("any key");
        m.update(x);
        m.finalize().into_bytes()
    };
    let (da, db) = (digest(a), digest(b));
    let mut diff = 0u8;
    for (x, y) in da.iter().zip(db.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// A failed WhatsApp send's email fallback (D7) for the sends Meta's `failed` webhook ended.
///
/// `app.notify_apply_provider_event` marks the send failed and clears its payload, so the
/// message is recomposed from the outbox row (kept 30 days) as fan-out composed it. Looks at
/// WhatsApp sends that failed with a provider code in the last two days and have neither a
/// fallback nor an email for the same event going or gone (an open batch counts, an old one
/// that went with the same key does not, C-8). Returns the number of fallback emails created
/// (one skipped for a suppressed address is recorded but not counted). A send whose message
/// cannot be recomposed (its subject is gone) gets a `cancelled` marker row (`no_fallback`),
/// so it never blocks the scan again (C-7). A real delivery failure: the email mute is
/// ignored (C-3 ruling). Safe on
/// every tick and from several notifiers: the fallback's idempotency key
/// (`{whatsapp key}:email`) is unique. A batch recomposes from its first item only.
pub async fn fallback_failed_whatsapp(
    db: &PgPool,
    cfg: &NotifierConfig,
    now: DateTime<Utc>,
) -> Result<u32, sqlx::Error> {
    let candidates: Vec<Uuid> = sqlx::query_scalar(
        "select s.id from app.notify_sends s \
         where s.channel = 'whatsapp' and s.status = 'failed' and s.outbox_id is not null \
           and s.final_at > $1 - interval '2 days' \
           and (s.last_error = 'failed' or s.last_error ~ '^[0-9]+$') \
           and not exists (select 1 from app.notify_sends e where e.fallback_of = s.id) \
           and not exists ( \
                select 1 from app.notify_sends e \
                where e.user_id = s.user_id and e.channel = 'email' and e.event = s.event \
                  and ((e.outbox_id = s.outbox_id \
                        and e.status in ('held', 'queued', 'sending', 'sent', 'delivered')) \
                       or (s.batch_key is not null and e.batch_key = s.batch_key \
                           and e.status in ('held', 'queued', 'sending')))) \
         order by s.final_at limit 50",
    )
    .bind(now)
    .fetch_all(db)
    .await?;
    let mut made = 0;
    for id in candidates {
        if recompose_fallback(db, cfg, id, now).await? {
            made += 1;
        }
    }
    Ok(made)
}

/// (studio, user, outbox, notice, event, category, project, key, batch items, batch count)
type SendCols = (
    Uuid,
    Uuid,
    Option<Uuid>,
    Option<Uuid>,
    String,
    Option<String>,
    Option<Uuid>,
    String,
    Value,
    i32,
);

async fn recompose_fallback(
    db: &PgPool,
    cfg: &NotifierConfig,
    send_id: Uuid,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let mut tx = db.begin().await?;
    let wa: Option<SendCols> = sqlx::query_as(
        "select studio_id, user_id, outbox_id, notice_id, event, category, project_id, \
                idempotency_key, batch_items, batch_count \
         from app.notify_sends where id = $1 and status = 'failed' for update skip locked",
    )
    .bind(send_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((studio, user, outbox_id, notice, event, category, project, key, items, count)) = wa
    else {
        return Ok(false);
    };
    let (Some(outbox_id), Some(event)) = (outbox_id, EventKey::parse(&event)) else {
        return Ok(false);
    };
    let (studio, user) = (StudioId(studio), UserId(user));
    let category = category.as_deref().and_then(Category::parse);
    let marker = Marker {
        studio,
        user,
        outbox_id,
        event,
        category,
        project: project.map(ProjectId),
        key: format!("{key}:email"),
        of: send_id,
        now,
    };
    let Some(row) = outbox::load(&mut tx, outbox_id).await? else {
        marker.write(&mut tx).await?;
        tx.commit().await?;
        return Ok(false);
    };
    let project = match facts::resolve_project(&mut tx, &row).await? {
        Some(p) => Some(p),
        None => project.map(ProjectId),
    };
    let Some(loaded) = facts::load(&mut tx, event, &row, project).await? else {
        marker.write(&mut tx).await?;
        tx.commit().await?;
        return Ok(false);
    };
    let Some(contact) = contacts(&mut tx, &[user], now).await?.pop() else {
        marker.write(&mut tx).await?;
        tx.commit().await?;
        return Ok(false);
    };
    let side = spec(event).audience.unwrap_or(contact.side);
    let first = contact.first_name().to_string();
    let composed = compose(
        &loaded.facts,
        side,
        &first,
        u32::try_from(count).unwrap_or(1),
    );
    let project_json = loaded
        .facts
        .project()
        .map(|p| json!({"code": p.code, "name": p.name}));
    let body = fanout::payload(&composed, &first, project_json.as_ref());
    let paused = email_paused(&mut tx, studio).await?;
    let skip = email_skip(cfg.email_live, &contact, category, true);
    let inserted = fanout::insert_send(
        &mut tx,
        NewSend {
            studio,
            outbox: Some(outbox_id),
            notice,
            event,
            user,
            channel: Channel::Email,
            category,
            project,
            key: format!("{key}:email"),
            skip,
            send_after: now,
            held: paused,
            batch_key: None,
            batch_items: items,
            batch_count: count,
            fallback_of: Some(send_id),
            payload: &body,
            now,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(inserted.is_some() && skip.is_none())
}

/// The row that says "no fallback can be made for this failed send" (C-7).
struct Marker {
    studio: StudioId,
    user: UserId,
    outbox_id: Uuid,
    event: EventKey,
    category: Option<Category>,
    project: Option<ProjectId>,
    key: String,
    of: Uuid,
    now: DateTime<Utc>,
}

impl Marker {
    async fn write(&self, conn: &mut sqlx::PgConnection) -> Result<(), sqlx::Error> {
        sqlx::query(
            "insert into app.notify_sends \
               (studio_id, outbox_id, event, user_id, channel, category, project_id, \
                idempotency_key, status, cancel_reason, send_after, fallback_of, final_at) \
             values ($1, $2, $3, $4, 'email', $5, $6, $7, 'cancelled', 'no_fallback', $8, $9, $8) \
             on conflict (idempotency_key) do nothing",
        )
        .bind(self.studio.as_uuid())
        .bind(self.outbox_id)
        .bind(self.event.as_str())
        .bind(self.user.as_uuid())
        .bind(self.category.map(Category::as_str))
        .bind(self.project.map(|p| p.as_uuid()))
        .bind(&self.key)
        .bind(self.now)
        .bind(self.of)
        .execute(conn)
        .await?;
        Ok(())
    }
}
