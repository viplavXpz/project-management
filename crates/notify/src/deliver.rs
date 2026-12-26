//! Delivery (D7, D11-D13, D17): claim due sends with a lease, re-check them, call the
//! provider **outside** any transaction, and write the result fenced by the lease token.
//!
//! **At least once, at most two copies:** neither SES nor the Cloud API deduplicates, so a
//! crash between a provider call and its result write sends the message again once the lease
//! expires (the send returns to `queued` with `lease_lost`).

use std::time::Duration;

use chrono::{DateTime, Utc};
use db::notify_side::{Contact, contacts};
use domain::clock::studio_tz;
use domain::ids::{NoticeId, ProjectId, StudioId, UserId};
use domain::notify::catalogue::{Category, Channel, EventKey, Quiet, spec};
use domain::notify::quiet;
use domain::notify::wording::{EventFacts, ProjectLabel, compose};
use domain::principal::Side;
use futures_util::StreamExt;
use providers::{EmailMessage, ProviderError, TemplateMessage};
use serde::Serialize;
use serde_json::Value;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::NotifyError;
use crate::alerts::{AdminAlert, AlertKind, raise_in};
use crate::config::NotifierConfig;
use crate::fanout::{self, FanoutReport, NewSend, email_paused, email_skip, whatsapp_skip};
use crate::links;
use crate::relevance::{Relevance, assigned_items_left, still_true};
use crate::senders::Senders;

/// How long a delivery claim holds a send, at the least.
pub const LEASE_SECS: i64 = 60;
/// What one send of a pass may take at worst: email is paced at one a second at the slowest
/// setting (`SES_NOTIFY_MAX_PER_SECOND=1`), and provider calls overlap that wait.
pub const LEASE_SECS_PER_SEND: i64 = 2;

/// The lease of a claim of `limit` sends: longer than the pass that delivers them, so no other
/// notifier takes a send back while this one is still calling its provider (C-9).
pub fn lease_secs(limit: i64) -> i64 {
    LEASE_SECS + limit.max(1) * LEASE_SECS_PER_SEND
}
/// Attempts in all before a transient failure becomes final.
pub const MAX_ATTEMPTS: i32 = 6;

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct DeliverReport {
    /// Sends claimed (all outcomes below, and lost leases).
    pub claimed: u32,
    pub sent: u32,
    pub retried: u32,
    pub failed: u32,
    /// Email fallbacks created for WhatsApp sends that did not go (D7).
    pub fell_back: u32,
    pub cancelled: u32,
    pub skipped: u32,
    /// Put back to wait: quiet hours at the recipient's, or email paused (C-1, C-14).
    pub held: u32,
}

impl DeliverReport {
    pub fn add(&mut self, o: DeliverReport) {
        self.claimed += o.claimed;
        self.sent += o.sent;
        self.retried += o.retried;
        self.failed += o.failed;
        self.fell_back += o.fell_back;
        self.cancelled += o.cancelled;
        self.skipped += o.skipped;
        self.held += o.held;
    }
}

/// The wait after the `attempt`-th failed try: 1 min, 5 min, 30 min, 2 h, 6 h; `None` after
/// the sixth (the send fails).
pub fn retry_delay(attempt: u32) -> Option<Duration> {
    let mins = match attempt {
        1 => 1,
        2 => 5,
        3 => 30,
        4 => 120,
        5 => 360,
        _ => return None,
    };
    Some(Duration::from_secs(mins * 60))
}

/// A claimed send.
#[derive(Debug, Clone)]
pub struct SendRow {
    pub id: Uuid,
    pub studio: StudioId,
    pub outbox_id: Option<Uuid>,
    pub notice_id: Option<NoticeId>,
    pub event: EventKey,
    pub user: UserId,
    pub channel: Channel,
    pub category: Option<Category>,
    pub project: Option<ProjectId>,
    pub idempotency_key: String,
    pub send_after: DateTime<Utc>,
    pub batch_key: Option<String>,
    pub batch_count: i32,
    pub batch_items: Value,
    pub fallback_of: Option<Uuid>,
    pub attempts: i32,
    pub lease_token: Uuid,
    pub payload: Value,
    /// What is kept when it waits again or goes another way: without what `payload` says only on
    /// the day of sending (a reminder's contact, whose first name an erasure could not find).
    pub stored: Value,
}

#[derive(sqlx::FromRow)]
struct Raw {
    id: Uuid,
    studio_id: Uuid,
    outbox_id: Option<Uuid>,
    notice_id: Option<Uuid>,
    event: String,
    user_id: Uuid,
    channel: String,
    category: Option<String>,
    project_id: Option<Uuid>,
    idempotency_key: String,
    send_after: DateTime<Utc>,
    batch_key: Option<String>,
    batch_count: i32,
    batch_items: Value,
    fallback_of: Option<Uuid>,
    attempts: i32,
    lease_token: Option<Uuid>,
    payload: Option<Value>,
}

fn send_row(r: Raw) -> Option<SendRow> {
    Some(SendRow {
        id: r.id,
        studio: StudioId(r.studio_id),
        outbox_id: r.outbox_id,
        notice_id: r.notice_id.map(NoticeId),
        event: EventKey::parse(&r.event)?,
        user: UserId(r.user_id),
        channel: Channel::parse(&r.channel)?,
        category: r.category.as_deref().and_then(Category::parse),
        project: r.project_id.map(ProjectId),
        idempotency_key: r.idempotency_key,
        send_after: r.send_after,
        batch_key: r.batch_key,
        batch_count: r.batch_count,
        batch_items: r.batch_items,
        fallback_of: r.fallback_of,
        attempts: r.attempts,
        lease_token: r.lease_token.unwrap_or_default(),
        stored: r.payload.clone().unwrap_or(Value::Null),
        payload: r.payload.unwrap_or(Value::Null),
    })
}

/// Return sends whose lease expired in `sending` to `queued` (`lease_lost`), then claim up to
/// `limit` due sends (`held` or `queued` with `send_after <= now`), committing the lease
/// ([`lease_secs`]). Email of a studio whose notification email is paused stays where it is
/// until an Admin resumes it (C-14).
pub async fn claim_sends(
    db: &PgPool,
    now: DateTime<Utc>,
    limit: i64,
) -> Result<Vec<SendRow>, sqlx::Error> {
    sqlx::query(
        "update app.notify_sends set status = 'queued', lease_token = null, lease_expires_at = null, \
           last_error = 'lease_lost', send_after = least(send_after, $1), updated_at = now() \
         where status = 'sending' and lease_expires_at < $1",
    )
    .bind(now)
    .execute(db)
    .await?;
    let rows: Vec<Raw> = sqlx::query_as(
        "update app.notify_sends set status = 'sending', lease_token = $2, \
           lease_expires_at = $1 + make_interval(secs => $4), attempts = attempts + 1, \
           updated_at = now() \
         where id in (select s.id from app.notify_sends s \
                      where s.status in ('held', 'queued') and s.send_after <= $1 \
                        and not (s.channel = 'email' and exists ( \
                              select 1 from app.notify_channel_state cs \
                              where cs.studio_id = s.studio_id and cs.channel = 'email' \
                                and cs.paused_at is not null \
                                and (cs.resumed_at is null or cs.resumed_at < cs.paused_at))) \
                      order by s.send_after, s.id limit $3 for update skip locked) \
         returning id, studio_id, outbox_id, notice_id, event, user_id, channel, category, \
           project_id, idempotency_key, send_after, batch_key, batch_count, batch_items, \
           fallback_of, attempts, lease_token, payload",
    )
    .bind(now)
    .bind(Uuid::now_v7())
    .bind(limit)
    .bind(lease_secs(limit) as f64)
    .fetch_all(db)
    .await?;
    let mut out: Vec<SendRow> = rows.into_iter().filter_map(send_row).collect();
    out.sort_by_key(|s| (s.send_after, s.id));
    Ok(out)
}

/// How a send ends this pass.
#[derive(Debug, Clone)]
enum Outcome {
    Sent(String),
    /// The provider said yes but gave no message id (round 6, 4.1): sent, not confirmed. Never
    /// sent again and no D7 fallback, as a second copy is the likelier harm.
    SentUnconfirmed(String),
    Retry(DateTime<Utc>, String),
    Failed(String),
    /// Transient failures until the last attempt: failed, and Admins are told (C-10).
    GaveUp(String),
    Cancelled(&'static str),
    Skipped(&'static str),
    /// Not now: quiet hours at the recipient's (C-1), or email paused meanwhile (C-14).
    Held(DateTime<Utc>),
}

/// A send that passed every check and goes to its provider.
struct Ready {
    send: SendRow,
    contact: Contact,
    message: Message,
}

enum Message {
    Email(EmailMessage),
    WhatsApp(TemplateMessage),
}

fn text(v: &Value, k: &str) -> String {
    v.get(k)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// Recompose a batch of assignments whose count changed since it was merged (D11).
fn recount(send: &SendRow, left: &[Value]) -> Value {
    let mut payload = send.payload.clone();
    let project = payload.get("project").cloned().unwrap_or(Value::Null);
    let label = ProjectLabel {
        code: text(&project, "code"),
        name: text(&project, "name"),
    };
    let item = left.first().map(|i| text(i, "item")).unwrap_or_default();
    // Assigned work carries its dates in the batch item (`span: [start, end]`).
    let span = left
        .first()
        .and_then(|i| i.get("span"))
        .and_then(Value::as_array)
        .and_then(|a| {
            let day = |v: Option<&Value>| v?.as_str()?.parse::<chrono::NaiveDate>().ok();
            Some((day(a.first())?, day(a.get(1))?))
        });
    let first = text(&payload, "first_name");
    let n = u32::try_from(left.len()).unwrap_or(u32::MAX);
    let composed = compose(
        &EventFacts::AssignedToYou {
            project: label,
            item,
            span,
            notes: fanout::notes_of(left),
        },
        Side::Studio,
        &first,
        n,
    );
    let fresh = fanout::payload(&composed, &first, Some(&project));
    if let (Some(p), Some(f)) = (payload.as_object_mut(), fresh.as_object()) {
        for (k, v) in f {
            p.insert(k.clone(), v.clone());
        }
    }
    payload
}

/// The list page of a message about several things.
fn list_of(send: &SendRow) -> Option<(&'static str, &'static str)> {
    if send.batch_count > 1 {
        links::list_page(send.event)
    } else {
        None
    }
}

fn build_email(
    cfg: &NotifierConfig,
    send: &SendRow,
    payload: &Value,
    to: &str,
    reply_to: Option<String>,
    signer: Option<&str>,
) -> EmailMessage {
    let origin = &cfg.app_origin;
    // The studio inbox's copy of a WhatsApp reply (S3): no person's notice, mute or link.
    let to_inbox = payload.get("inbox").and_then(Value::as_bool) == Some(true);
    let open = if to_inbox {
        origin.trim_end_matches('/').to_string()
    } else if let Some((_, path)) = list_of(send) {
        // Several things in one message: the button opens the page that lists them all; each line
        // of a reminder email links to its own item (SPEC-9).
        format!("{}{path}", origin.trim_end_matches('/'))
    } else {
        // A message with no notice (the digest) names its own page, else the home page (QA-7).
        send.notice_id.map_or_else(
            || {
                let path = payload
                    .get("open")
                    .and_then(Value::as_str)
                    .filter(|p| p.starts_with('/'))
                    .unwrap_or("/");
                format!("{}{path}", origin.trim_end_matches('/'))
            },
            |n| links::notice_url(origin, n),
        )
    };
    let settings = links::settings_url(origin);
    let sign = signer.map_or_else(String::new, |n| {
        format!("\n\n{}", domain::notify::wording::sign_off(n))
    });
    let text_body = format!(
        "{}\n\nOpen it in the portal: {open}{sign}\n\nNotification settings: {settings}\n",
        text(payload, "email_text")
    );
    let mut stop_url = None;
    let mut headers = vec![];
    // One-click unsubscribe (RFC 8058) for categories people can mute by email.
    if let Some(category) = send.category
        && !to_inbox
        && !spec(send.event).ignores_mutes
        && category.channels().contains(&Channel::Email)
    {
        let url = links::unsubscribe_url(
            origin,
            &cfg.unsubscribe_key,
            send.user,
            category,
            Channel::Email,
        );
        headers.push(("List-Unsubscribe".to_string(), format!("<{url}>")));
        stop_url = Some(url);
        headers.push((
            "List-Unsubscribe-Post".to_string(),
            "List-Unsubscribe=One-Click".to_string(),
        ));
    }
    // The one layout (S2): the title and body as composed, the button to the notice, and a
    // footer that says why the person gets this and how to change or stop it.
    let project_name = payload
        .get("project")
        .map(|p| text(p, "name"))
        .filter(|n| !n.is_empty());
    let mut footer = match project_name {
        _ if to_inbox => {
            "You get this because the studio inbox receives WhatsApp replies.".to_string()
        }
        Some(name) => format!("You get this because you're on {name}."),
        None => "You get this because of your notification settings.".to_string(),
    };
    if !to_inbox {
        footer.push_str(&format!(" Change what you get: {settings}"));
    }
    if let Some(url) = stop_url {
        footer.push_str(&format!(" · Stop these emails: {url}"));
    }
    let html = domain::notify::wording::email_html_signed(
        &text(payload, "title"),
        &text(payload, "body"),
        "Open in the portal",
        &open,
        &footer,
        signer,
    );
    EmailMessage {
        to: to.to_string(),
        subject: text(payload, "email_subject"),
        text: text_body,
        html: Some(html),
        configuration_set: cfg.ses_notify_configuration_set.clone(),
        from: (!cfg.ses_notify_from.is_empty()).then(|| cfg.ses_notify_from.clone()),
        reply_to: reply_to.or_else(|| cfg.reply_to.clone()),
        headers,
    }
}

fn build_whatsapp(
    cfg: &NotifierConfig,
    send: &SendRow,
    payload: &Value,
    to: &str,
) -> Option<TemplateMessage> {
    let wa = payload.get("whatsapp")?;
    let params = wa
        .get("params")?
        .as_array()?
        .iter()
        .map(|p| p.as_str().unwrap_or_default().to_string())
        .collect();
    Some(TemplateMessage {
        to_e164: to.to_string(),
        template: wa.get("template")?.as_str()?.to_string(),
        language: cfg.whatsapp_language.clone(),
        body: params,
        url_suffix: match list_of(send) {
            Some((name, _)) => Some(name.to_string()),
            None => send.notice_id.map(|n| n.to_string()),
        },
    })
}

/// The people messaged on WhatsApp in the rolling 24 h before `now`.
async fn whatsapp_window(
    conn: &mut PgConnection,
    studio: StudioId,
    now: DateTime<Utc>,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select distinct user_id from app.notify_sends where studio_id = $1 and channel = 'whatsapp' \
           and status in ('sent', 'delivered') and sent_at > $2 - interval '24 hours' and sent_at <= $2",
    )
    .bind(studio.as_uuid())
    .bind(now)
    .fetch_all(conn)
    .await
}

/// One admin alert per IST day when the WhatsApp limit is near (D17).
async fn limit_alert(
    conn: &mut PgConnection,
    cfg: &NotifierConfig,
    studio: StudioId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let key = format!(
        "whatsapp_limit:{}",
        now.with_timezone(&studio_tz()).date_naive()
    );
    let raised: bool = sqlx::query_scalar(
        "select exists (select 1 from app.notify_outbox where studio_id = $1 and source = 'alert' \
           and data ->> 'dedupe_key' = $2)",
    )
    .bind(studio.as_uuid())
    .bind(&key)
    .fetch_one(&mut *conn)
    .await?;
    if !raised {
        raise_in(
            conn,
            Some(studio),
            &AdminAlert {
                kind: AlertKind::WhatsAppLimitNear,
                dedupe_key: key,
                title: "WhatsApp daily limit nearly reached".into(),
                detail: format!(
                    "{} people got WhatsApp messages in the last 24 hours (limit {}). New people get email until the window moves on.",
                    cfg.whatsapp_unique_cap(),
                    cfg.daily_unique_limit
                ),
            },
            now,
        )
        .await?;
    }
    Ok(())
}

/// Claim up to `limit` due sends and deliver them (at most `send_concurrency` provider calls at
/// once; email paced to `email_per_second`).
pub async fn deliver_once(
    db: &PgPool,
    s: &Senders,
    cfg: &NotifierConfig,
    now: DateTime<Utc>,
    limit: i64,
) -> Result<DeliverReport, NotifyError> {
    let claimed = claim_sends(db, now, limit).await?;
    let mut report = DeliverReport {
        claimed: u32::try_from(claimed.len()).unwrap_or(u32::MAX),
        ..DeliverReport::default()
    };
    if claimed.is_empty() {
        return Ok(report);
    }
    let email_live = cfg.email_live && s.email_live;
    let whatsapp_live = cfg.whatsapp_live && s.whatsapp_live;

    // Checks, one send after another (the WhatsApp window count must see earlier decisions).
    let mut ready: Vec<Ready> = vec![];
    let mut decided: Vec<(SendRow, Option<Contact>, Outcome)> = vec![];
    {
        let mut conn = db.acquire().await?;
        let mut windows: std::collections::HashMap<StudioId, Vec<Uuid>> = Default::default();
        // Each project's studio person (name to sign with, email for the Reply-To), read once
        // per pass.
        let mut signers: std::collections::HashMap<ProjectId, Option<(String, Option<String>)>> =
            Default::default();
        for mut send in claimed {
            if send.attempts > MAX_ATTEMPTS {
                decided.push((send, None, Outcome::Failed("lease_lost".into())));
                continue;
            }
            // An erasure took its text while another notifier had it (`app.notify_forget_core`).
            if send.payload.is_null() {
                decided.push((send, None, Outcome::Cancelled("privacy")));
                continue;
            }
            match still_true(&mut conn, &send, now, (email_live, whatsapp_live)).await? {
                Relevance::Cancelled(reason) => {
                    decided.push((send, None, Outcome::Cancelled(reason)));
                    continue;
                }
                Relevance::True => {}
            }
            if send.event == EventKey::AssignedToYou && send.batch_count > 1 {
                let left = assigned_items_left(&mut conn, &send).await?;
                if left.len() != usize::try_from(send.batch_count).unwrap_or(0) {
                    send.payload = recount(&send, &left);
                    send.stored = send.payload.clone();
                }
            }
            let Some(contact) = contacts(&mut conn, &[send.user], now).await?.pop() else {
                decided.push((send, None, Outcome::Cancelled("recipient_gone")));
                continue;
            };
            // The day's reminders: only what still waits is said, worded for the day it goes
            // out (a message held or caught up later never says "due today" of yesterday).
            if send.event == EventKey::Reminder {
                let left = crate::reminders::items_left(&mut conn, &send, now).await?;
                if !left.is_empty() {
                    let first = text(&send.payload, "first_name");
                    let calendar = crate::waiting::studio_calendar(&mut conn, send.studio).await?;
                    let days =
                        fanout::DayCtx::at(&cfg.app_origin, &calendar, contact.tz.as_deref(), now);
                    let fresh = crate::reminders::compose_batch(
                        &left,
                        &first,
                        days.origin,
                        days.today,
                        days.local_today,
                        days.after_deadline,
                        &calendar.cal(),
                    );
                    let project = send.payload.get("project").cloned();
                    send.payload = fanout::payload(&fresh, &first, project.as_ref());
                }
            }
            let to_inbox = send.payload.get("inbox").and_then(Value::as_bool) == Some(true);
            // C-1: quiet hours hold every send that falls due at night (a retry, a fallback, a
            // backlog), not only the first; the studio inbox's copy is the studio's.
            if spec(send.event).quiet == Quiet::Hold && !to_inbox {
                let release = quiet::release_at(now, quiet::time_zone(contact.tz.as_deref()));
                if release > now {
                    decided.push((send, Some(contact), Outcome::Held(release)));
                    continue;
                }
            }
            let paused = email_paused(&mut conn, send.studio).await?;
            if paused && send.channel == Channel::Email {
                // Paused after the claim: back to waiting (the claim skips it until resumed).
                decided.push((send, Some(contact), Outcome::Held(now)));
                continue;
            }
            // S3: the studio inbox's copy of a WhatsApp reply goes to `NOTIFY_REPLY_TO`, not to
            // the person it is filed under, so their address and switches do not matter.
            if to_inbox {
                let outcome = match &cfg.reply_to {
                    _ if !email_live => Outcome::Skipped("channel_off"),
                    _ if s.stand_in_email => Outcome::Failed("stand_in_provider".into()),
                    None => Outcome::Failed("no_inbox".into()),
                    Some(to) => {
                        let message =
                            Message::Email(build_email(cfg, &send, &send.payload, to, None, None));
                        ready.push(Ready {
                            send,
                            contact,
                            message,
                        });
                        continue;
                    }
                };
                decided.push((send, Some(contact), outcome));
                continue;
            }
            // Mutes were checked by relevance; here the person's addresses and the switches.
            let skip = match send.channel {
                Channel::Email => email_skip(email_live, &contact, send.category, true),
                Channel::WhatsApp | Channel::InApp => {
                    whatsapp_skip(whatsapp_live, &contact, send.category, true)
                }
            };
            if let Some(reason) = skip {
                decided.push((send, Some(contact), Outcome::Skipped(reason)));
                continue;
            }
            if send.channel == Channel::WhatsApp {
                let window = match windows.get_mut(&send.studio) {
                    Some(w) => w,
                    None => {
                        let w = whatsapp_window(&mut conn, send.studio, now).await?;
                        windows.entry(send.studio).or_insert(w)
                    }
                };
                let known = window.contains(&send.user.as_uuid());
                if !known && window.len() >= usize::try_from(cfg.whatsapp_unique_cap()).unwrap_or(0)
                {
                    limit_alert(&mut conn, cfg, send.studio, now).await?;
                    decided.push((send, Some(contact), Outcome::Skipped("daily_limit")));
                    continue;
                }
                if !known {
                    window.push(send.user.as_uuid());
                }
            }
            let stand_in = match send.channel {
                Channel::Email => s.stand_in_email,
                _ => s.stand_in_whatsapp,
            };
            if stand_in {
                decided.push((
                    send,
                    Some(contact),
                    Outcome::Failed("stand_in_provider".into()),
                ));
                continue;
            }
            // S1-R9 + Plan 6: a client's reply to a project email reaches the project's contact
            // Lead; studio people, and projects without a contact, reply to the studio inbox.
            // UX review 11.6: the same person signs the client's email.
            let signer = match (send.channel, contact.side, send.project) {
                (Channel::Email, Side::Client, Some(p)) => match signers.get(&p) {
                    Some(c) => c.clone(),
                    None => {
                        let c = db::notify_side::project_signer(&mut conn, p).await?;
                        signers.insert(p, c.clone());
                        c
                    }
                },
                _ => None,
            };
            let reply_to = signer.as_ref().and_then(|(_, email)| email.clone());
            let signed_by = signer.as_ref().map(|(name, _)| name.as_str());
            let message = match send.channel {
                Channel::Email => contact.email.as_deref().map(|to| {
                    Message::Email(build_email(
                        cfg,
                        &send,
                        &send.payload,
                        to,
                        reply_to,
                        signed_by,
                    ))
                }),
                _ => contact
                    .phone
                    .as_deref()
                    .and_then(|to| build_whatsapp(cfg, &send, &send.payload, to))
                    .map(Message::WhatsApp),
            };
            match message {
                Some(message) => ready.push(Ready {
                    send,
                    contact,
                    message,
                }),
                None => decided.push((send, Some(contact), Outcome::Failed("no_message".into()))),
            }
        }
    }

    // Provider calls, outside any transaction.
    let calls = futures_util::stream::iter(ready.into_iter().map(|r| async move {
        let result = match &r.message {
            Message::Email(m) => {
                s.pacer.wait(cfg.email_per_second).await;
                s.email.send(m.clone()).await
            }
            Message::WhatsApp(m) => s.whatsapp.send_message(m).await,
        };
        let outcome = match result {
            Ok(id) => Outcome::Sent(id.0),
            Err(e) => failure(&r.send, &e, now),
        };
        (r.send, Some(r.contact), outcome)
    }))
    .buffer_unordered(cfg.send_concurrency.max(1))
    .collect::<Vec<_>>()
    .await;
    decided.extend(calls);

    for (send, contact, outcome) in decided {
        finish(
            db,
            email_live,
            &send,
            contact.as_ref(),
            outcome,
            now,
            &mut report,
        )
        .await?;
    }
    Ok(report)
}

/// A provider error as an outcome: transient errors retry until the sixth attempt. A WhatsApp
/// send is retried only when Meta surely sent nothing (the connection never opened, or "too
/// many requests"); any other transient error (a timeout, a dropped connection, a 5xx, a yes
/// without an id) may come after Meta took the message, so it ends as sent, unconfirmed: no
/// second copy and no email in its place (round 6, 4.1; round 7, 4.1).
fn failure(send: &SendRow, e: &ProviderError, now: DateTime<Utc>) -> Outcome {
    // Provider errors are codes only (the adapters strip message content).
    let code: String = e.to_string().chars().take(500).collect();
    if send.channel == Channel::WhatsApp
        && e.is_transient()
        && !providers::whatsapp::surely_not_sent(e)
    {
        return Outcome::SentUnconfirmed(code);
    }
    if e.is_transient()
        && let Some(wait) = retry_delay(u32::try_from(send.attempts).unwrap_or(u32::MAX))
        && send.attempts < MAX_ATTEMPTS
    {
        let wait = chrono::Duration::from_std(wait).unwrap_or_default();
        return Outcome::Retry(now + wait, code);
    }
    if e.is_transient() {
        return Outcome::GaveUp(code);
    }
    Outcome::Failed(code)
}

/// Write a send's outcome, fenced by its lease token, with the D7 fallback in the same
/// transaction when a WhatsApp send ends without going.
#[allow(clippy::too_many_arguments)]
async fn finish(
    db: &PgPool,
    email_live: bool,
    send: &SendRow,
    contact: Option<&Contact>,
    outcome: Outcome,
    now: DateTime<Utc>,
    report: &mut DeliverReport,
) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    // Erased meanwhile: what this process still holds is not written back, tried again or sent by
    // email instead. What went out went out.
    let erased: Option<bool> = sqlx::query_scalar(
        "select payload is null from app.notify_sends \
         where id = $1 and status = 'sending' and lease_token = $2 for update",
    )
    .bind(send.id)
    .bind(send.lease_token)
    .fetch_optional(&mut *tx)
    .await?;
    let outcome = match outcome {
        Outcome::Sent(id) => Outcome::Sent(id),
        Outcome::SentUnconfirmed(code) => Outcome::SentUnconfirmed(code),
        _ if erased == Some(true) => Outcome::Cancelled("privacy"),
        other => other,
    };
    // (status, provider id, retry at, error, cancel reason, skip reason)
    type Columns<'a> = (
        &'a str,
        Option<&'a str>,
        Option<DateTime<Utc>>,
        Option<&'a str>,
        Option<&'a str>,
        Option<&'a str>,
    );
    let (status, provider_id, retry_at, error, cancel, skip): Columns<'_> = match &outcome {
        Outcome::Sent(id) => ("sent", Some(id.as_str()), None, None, None, None),
        Outcome::SentUnconfirmed(code) => ("sent", None, None, Some(code.as_str()), None, None),
        Outcome::Retry(at, code) => ("queued", None, Some(*at), Some(code.as_str()), None, None),
        Outcome::Failed(code) | Outcome::GaveUp(code) => {
            ("failed", None, None, Some(code.as_str()), None, None)
        }
        Outcome::Cancelled(reason) => ("cancelled", None, None, None, Some(*reason), None),
        Outcome::Skipped(reason) => ("skipped", None, None, None, None, Some(*reason)),
        Outcome::Held(at) => ("held", None, Some(*at), None, None, None),
    };
    let written = sqlx::query(
        "update app.notify_sends set status = $3, \
           provider_message_id = coalesce($4, provider_message_id), \
           send_after = coalesce($5, send_after), \
           last_error = case when $3 = 'sent' then $6 else coalesce($6, last_error) end, \
           cancel_reason = $7, skip_reason = $8, \
           sent_at = case when $3 = 'sent' then $9 else sent_at end, \
           final_at = case when $3 in ('queued', 'held') then null else $9 end, \
           payload = case when $3 in ('queued', 'held') then $10 else null end, \
           attempts = case when $3 = 'held' then greatest(attempts - 1, 0) else attempts end, \
           lease_token = null, lease_expires_at = null, updated_at = now() \
         where id = $1 and status = 'sending' and lease_token = $2",
    )
    .bind(send.id)
    .bind(send.lease_token)
    .bind(status)
    .bind(provider_id)
    .bind(retry_at)
    .bind(error)
    .bind(cancel)
    .bind(skip)
    .bind(now)
    .bind(&send.stored)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if written == 0 {
        // Another notifier took the send after our lease expired: write nothing.
        tracing::warn!(send = %send.id, "send lease lost; result not written");
        return Ok(());
    }
    match &outcome {
        Outcome::Sent(_) | Outcome::SentUnconfirmed(_) => report.sent += 1,
        Outcome::Retry(..) => report.retried += 1,
        Outcome::Held(_) => report.held += 1,
        Outcome::Failed(_) | Outcome::GaveUp(_) => report.failed += 1,
        Outcome::Cancelled(_) => report.cancelled += 1,
        Outcome::Skipped(_) => report.skipped += 1,
    }
    if let Outcome::GaveUp(code) = &outcome {
        delivery_failing(&mut tx, send, code, now).await?;
    }
    // QA-4: what is no longer true leaves the bell too (as S1-R13 at fan-out), unless another
    // message of that notice is going or went.
    if let (Outcome::Cancelled(reason), Some(notice)) = (&outcome, send.notice_id)
        && !matches!(*reason, "muted" | "recipient_gone" | "privacy")
    {
        sqlx::query(
            "delete from app.notifications n where n.id = $1 and not exists ( \
               select 1 from app.notify_sends s where s.notice_id = n.id \
                 and s.status in ('held', 'queued', 'sending', 'sent', 'delivered'))",
        )
        .bind(notice.as_uuid())
        .execute(&mut *tx)
        .await?;
    }
    // D7 with the C-3 ruling: a real delivery failure (the provider failed it, the daily limit)
    // falls back to email despite an email mute; a channel that cannot be used at all (off, no
    // number, no consent, opted out, unreachable) falls back only where email is not muted.
    let fall_back = match &outcome {
        Outcome::Failed(_) | Outcome::GaveUp(_) => Some(true),
        Outcome::Skipped(reason) if *reason == "daily_limit" => Some(true),
        Outcome::Skipped(reason) if *reason != "muted" => Some(false),
        _ => None,
    };
    if send.channel == Channel::WhatsApp
        && let (Some(ignore_mute), Some(c)) = (fall_back, contact)
        && fallback(&mut tx, email_live, send, c, ignore_mute, now).await?
    {
        report.fell_back += 1;
    }
    tx.commit().await?;
    Ok(())
}

/// Admins hear once per channel and day that sends give up after their retries (C-10).
async fn delivery_failing(
    conn: &mut PgConnection,
    send: &SendRow,
    code: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let day = now.with_timezone(&studio_tz()).date_naive();
    raise_in(
        conn,
        Some(send.studio),
        &AdminAlert {
            kind: AlertKind::DeliveryFailing,
            dedupe_key: format!("delivery_failing:{}:{day}", send.channel.as_str()),
            title: format!("{} notifications are failing", channel_name(send.channel)),
            detail: format!(
                "A message failed after {MAX_ATTEMPTS} tries (last error: {}). Check the provider settings and the Notifications admin page.",
                code.chars().take(100).collect::<String>()
            ),
        },
        now,
    )
    .await?;
    Ok(())
}

fn channel_name(c: Channel) -> &'static str {
    match c {
        Channel::Email => "Email",
        Channel::WhatsApp => "WhatsApp",
        Channel::InApp => "In-app",
    }
}

/// D7: an email for a WhatsApp send that did not go, unless the person already has an email
/// for that event that is going or went (an open batch of theirs counts; an old batch that
/// went with the same key does not, C-8). `ignore_mute` for real delivery failures only (C-3);
/// never a suppressed address. Returns whether a fallback was created.
async fn fallback(
    conn: &mut PgConnection,
    email_live: bool,
    wa: &SendRow,
    c: &Contact,
    ignore_mute: bool,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let sibling = format!("{}email", wa.idempotency_key.trim_end_matches("whatsapp"));
    let covered: bool = sqlx::query_scalar(
        "select exists (select 1 from app.notify_sends where user_id = $1 and channel = 'email' \
           and ((status in ('held', 'queued', 'sending', 'sent', 'delivered') \
                 and (idempotency_key = $2 or fallback_of = $3)) \
                or ($4::text is not null and batch_key = $4 \
                    and status in ('held', 'queued', 'sending'))))",
    )
    .bind(wa.user.as_uuid())
    .bind(&sibling)
    .bind(wa.id)
    .bind(wa.batch_key.as_deref())
    .fetch_one(&mut *conn)
    .await?;
    if covered {
        return Ok(false);
    }
    let paused = email_paused(conn, wa.studio).await?;
    // SPEC-2: a category that keeps one channel never loses its only other one to a mute.
    let ignore_mute = ignore_mute || wa.category.is_some_and(Category::keeps_one_channel);
    let skip = email_skip(email_live, c, wa.category, ignore_mute);
    if skip == Some("muted") {
        return Ok(false);
    }
    let inserted = fanout::insert_send(
        conn,
        NewSend {
            studio: wa.studio,
            outbox: wa.outbox_id,
            notice: wa.notice_id.map(|n| n.as_uuid()),
            event: wa.event,
            user: wa.user,
            channel: Channel::Email,
            category: wa.category,
            project: wa.project,
            key: format!("{}:email", wa.idempotency_key),
            skip,
            send_after: now,
            held: paused,
            batch_key: None,
            batch_items: wa.batch_items.clone(),
            // The fallback of a merged batch lists the same items (NOTIFY-14).
            batch_count: wa.batch_count,
            fallback_of: Some(wa.id),
            payload: &wa.stored,
            now,
        },
    )
    .await?;
    Ok(inserted.is_some() && skip.is_none())
}

/// Fan out and deliver until nothing more is due at `now` (the drain test endpoint; the runner
/// calls it on every wake-up).
pub async fn drain(
    db: &PgPool,
    s: &Senders,
    cfg: &NotifierConfig,
    now: DateTime<Utc>,
) -> Result<(FanoutReport, DeliverReport), NotifyError> {
    const BATCH: i64 = 50;
    const MAX_PASSES: usize = 100;
    let mut f = FanoutReport::default();
    for _ in 0..MAX_PASSES {
        let r = fanout::fanout_once(db, cfg, now, BATCH).await?;
        f.add(r);
        if i64::from(r.claimed) < BATCH {
            break;
        }
    }
    // S3: the email fallback of WhatsApp sends Meta's webhook ended as failed.
    crate::webhooks::fallback_failed_whatsapp(db, cfg, now).await?;
    let mut d = DeliverReport::default();
    for _ in 0..MAX_PASSES {
        let r = deliver_once(db, s, cfg, now, BATCH).await?;
        d.add(r);
        // Fallbacks created this pass are due at once: go round until a pass finds nothing.
        if r.claimed == 0 {
            break;
        }
    }
    Ok((f, d))
}
