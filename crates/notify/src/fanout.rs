//! Fan-out (D1, D3-D10): each claimed outbox row becomes, in **one transaction**, the in-app
//! notices of its events and one send per person per channel, with preferences, opt-outs,
//! quiet hours and batching applied; then the row is marked done, fenced by its lease. A
//! crash replays the row and the unique keys make the replay a no-op.

use chrono::{DateTime, Duration, Utc};
use db::notify_side::{Contact, contacts};
use domain::ids::{ProjectId, StudioId, UserId};
use domain::notify::catalogue::{Category, Channel, EventKey, Quiet, SourceRef, route, spec};
use domain::notify::quiet;
use domain::notify::wording::{Composed, EventFacts, compose};
use domain::principal::Side;
use serde::Serialize;
use serde_json::{Value, json};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::NotifyError;
use crate::config::NotifierConfig;
use crate::facts::{self, Loaded};
use crate::outbox::{self, OutboxRow};
use crate::recipients::{self, Who};

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct FanoutReport {
    pub claimed: u32,
    pub notices: u32,
    pub sends: u32,
    pub skipped: u32,
    pub merged: u32,
}

impl FanoutReport {
    pub fn add(&mut self, o: FanoutReport) {
        self.claimed += o.claimed;
        self.notices += o.notices;
        self.sends += o.sends;
        self.skipped += o.skipped;
        self.merged += o.merged;
    }
}

/// A batched send stays open to new items while it goes later than this (Concurrency rule 3:
/// the delivery claim only takes sends that are due, so the two never overlap).
pub const BATCH_OPEN_MARGIN_SECS: i64 = 30;

/// Reminders are one message per person per day (owner ruling, gate): the day's scan writes
/// all its rows at once, and their sends gather in one batch for this long.
pub const REMINDER_BATCH_MINUTES: u32 = 5;

/// The batch window of `event` in minutes (0 = not batched).
pub fn batch_minutes(event: EventKey) -> u32 {
    match event {
        EventKey::Reminder => REMINDER_BATCH_MINUTES,
        e => spec(e).batch_minutes,
    }
}

/// The batch a send of `event` to `user` joins: per (event, person, project) for batched
/// events, and per (person, IST day) for reminders, whatever the project.
pub fn batch_key(
    event: EventKey,
    user: UserId,
    project: Option<ProjectId>,
    at: DateTime<Utc>,
) -> Option<String> {
    match event {
        EventKey::Reminder => Some(format!(
            "reminder:{user}:{}",
            domain::planning::today_ist(at)
        )),
        e if spec(e).batch_minutes > 0 => Some(format!(
            "{}:{user}:{}",
            e.as_str(),
            project.map_or_else(|| "-".to_string(), |p| p.to_string())
        )),
        _ => None,
    }
}

/// D12 (owner, 23 Dec 2026): the comments a client adds to an open round within this many minutes
/// are one message and one in-app notice per person.
pub const ROUND_ADDED_BATCH_MINUTES: u32 = 15;

/// The batch a send of `loaded` to `user` joins, and its window in minutes: the event's
/// (`batch_key`, `batch_minutes`), or for comments added to a round, per (person, round) for
/// [`ROUND_ADDED_BATCH_MINUTES`].
pub fn batching(
    event: EventKey,
    loaded: &Loaded,
    user: UserId,
    row: &OutboxRow,
) -> (Option<String>, u32) {
    if matches!(
        loaded.facts,
        EventFacts::FeedbackArrived { added: true, .. }
    ) {
        return (
            row.subject_id
                .map(|round| format!("round_added:{user}:{round}")),
            ROUND_ADDED_BATCH_MINUTES,
        );
    }
    // D15: the evening-before due-day reminders of a client behind IST are their own message,
    // never part of the morning's.
    if let EventFacts::Reminder { due_on, .. } = &loaded.facts
        && row.data.get("early").and_then(Value::as_bool) == Some(true)
    {
        return (
            Some(format!("reminder:{user}:{due_on}:early")),
            REMINDER_BATCH_MINUTES,
        );
    }
    (
        batch_key(event, user, loaded.project, row.at),
        batch_minutes(event),
    )
}

/// "Lou", "Lou and Riya", "Lou, Riya and Sam".
fn and_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The facts of the comments added to a round, grouped (D12): every addition's changes, by
/// whoever added them, in the order they came.
fn round_added_facts(facts: &EventFacts, items: &[Value]) -> EventFacts {
    let mut f = facts.clone();
    if let EventFacts::FeedbackArrived {
        changes,
        client_name,
        added: true,
        ..
    } = &mut f
        && !items.is_empty()
    {
        *changes = items
            .iter()
            .filter_map(|i| i.pointer("/item/changes").and_then(Value::as_u64))
            .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
            .fold(0_u32, u32::saturating_add);
        let mut names: Vec<String> = vec![];
        for name in items
            .iter()
            .filter_map(|i| i.pointer("/item/by").and_then(Value::as_str))
        {
            if !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
        if !names.is_empty() {
            *client_name = and_list(&names);
        }
    }
    f
}

/// Join the open in-app notice of `batch_key` (D12): one notice per person for the comments
/// added to a round within its window, its words recounted, unread again, and dated now, so the
/// bell lists it with the newest (round 2, 4.3; the update is a live hint, as an insert is). The
/// window runs from the notice's first addition (its outbox row), never from the latest. `None`
/// when there is none open (the caller writes a new one).
#[allow(clippy::too_many_arguments)]
async fn merge_into_notice(
    conn: &mut PgConnection,
    row: &OutboxRow,
    user: UserId,
    batch_key: &str,
    window: u32,
    loaded: &Loaded,
    side: Side,
    first_name: &str,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("notify_batch:{batch_key}:in_app"))
        .execute(&mut *conn)
        .await?;
    let open: Option<(Uuid, Option<Value>)> = sqlx::query_as(
        "select n.id, n.batch_items from app.notifications n \
         join app.notify_outbox o on o.id = n.outbox_id \
         where n.user_id = $1 and n.batch_key = $2 and n.outbox_id <> $3 \
           and o.at > $4 - make_interval(mins => $5) \
         order by o.at desc limit 1 for update of n",
    )
    .bind(user.as_uuid())
    .bind(batch_key)
    .bind(row.id)
    .bind(row.at)
    .bind(i32::try_from(window).unwrap_or(i32::MAX))
    .fetch_optional(&mut *conn)
    .await?;
    let Some((id, items)) = open else {
        return Ok(None);
    };
    let mut items: Vec<Value> = items
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default();
    for item in &loaded.batch_items {
        let key = item.get("key");
        match items.iter().position(|i| i.get("key") == key) {
            Some(at) => items[at] = item.clone(),
            None => items.push(item.clone()),
        }
    }
    let count = u32::try_from(items.len()).unwrap_or(u32::MAX).max(1);
    let composed = compose(
        &round_added_facts(&loaded.facts, &items),
        side,
        first_name,
        count,
    );
    sqlx::query(
        "update app.notifications set title = $2, body = $3, batch_items = $4, read_at = null, \
           created_at = greatest(created_at, $5) \
         where id = $1",
    )
    .bind(id)
    .bind(clip(&composed.title, 500))
    .bind(clip(&composed.body, 4000))
    .bind(Value::Array(items))
    .bind(row.at)
    .execute(conn)
    .await?;
    Ok(Some(id))
}

/// Claim up to `limit` outbox rows and fan each out. A row that fails is handed back with its
/// error (and given up after `outbox::MAX_ATTEMPTS`).
pub async fn fanout_once(
    db: &PgPool,
    cfg: &NotifierConfig,
    now: DateTime<Utc>,
    limit: i64,
) -> Result<FanoutReport, NotifyError> {
    let rows = outbox::claim(db, now, limit).await?;
    let mut report = FanoutReport {
        claimed: u32::try_from(rows.len()).unwrap_or(u32::MAX),
        ..FanoutReport::default()
    };
    for row in rows {
        match process(db, cfg, &row, now).await {
            Ok(Some(r)) => report.add(r),
            Ok(None) => {
                tracing::warn!(outbox = %row.id, "outbox lease lost; another notifier has the row")
            }
            Err(e) => {
                tracing::warn!(outbox = %row.id, action = %row.action, "fan-out failed: {e}");
                outbox::release_failed(db, &row, now, &e.to_string()).await?;
            }
        }
    }
    Ok(report)
}

/// The routing view of a row.
fn source_ref(row: &OutboxRow) -> Option<SourceRef<'_>> {
    Some(match row.source.as_str() {
        "audit" => SourceRef::Audit {
            action: &row.action,
            data: &row.data,
        },
        "history" => SourceRef::History {
            kind: &row.action,
            recorded: row.on_behalf.is_some(),
            actor_side: row.actor_side.unwrap_or(Side::Studio),
        },
        "alert" => SourceRef::Scan {
            key: EventKey::AdminAlert,
        },
        "test" => SourceRef::Scan {
            key: EventKey::Test,
        },
        "inbound" => SourceRef::Scan {
            key: EventKey::WhatsAppReply,
        },
        "scan" => SourceRef::Scan {
            key: row
                .data
                .get("event")
                .and_then(Value::as_str)
                .and_then(EventKey::parse)?,
        },
        _ => return None,
    })
}

async fn process(
    db: &PgPool,
    cfg: &NotifierConfig,
    row: &OutboxRow,
    now: DateTime<Utc>,
) -> Result<Option<FanoutReport>, sqlx::Error> {
    let mut tx = db.begin().await?;
    if !outbox::lock_if_mine(&mut tx, row).await? {
        return Ok(None);
    }
    let mut report = FanoutReport::default();
    if let Some(source) = source_ref(row) {
        let events = route(source);
        let project = if events.is_empty() {
            None
        } else {
            facts::resolve_project(&mut tx, row).await?
        };
        let paused = email_paused(&mut tx, row.studio).await?;
        answered_request(&mut tx, row).await?;
        for event in events {
            if let Some(loaded) = facts::load(&mut tx, event, row, project).await? {
                fan_event(&mut tx, cfg, row, event, &loaded, paused, now, &mut report).await?;
            }
        }
    }
    outbox::mark_done_in(&mut tx, row, now, None).await?;
    tx.commit().await?;
    Ok(Some(report))
}

/// QA-5: once a date-change request is answered, its notices stop asking for an answer.
async fn answered_request(conn: &mut PgConnection, row: &OutboxRow) -> Result<(), sqlx::Error> {
    let body = match row.action.as_str() {
        "date_change.approved" => "This request was approved.",
        "date_change.declined" => "This request was declined.",
        _ => return Ok(()),
    };
    let Some(request) = row.subject_id else {
        return Ok(());
    };
    sqlx::query(
        "update app.notifications n set body = $3 from app.notify_outbox o \
         where o.id = n.outbox_id and o.studio_id = $1 and o.action = 'date_change.requested' \
           and o.subject_id = $2 and n.event = 'date_change_requested'",
    )
    .bind(row.studio.as_uuid())
    .bind(request)
    .bind(body)
    .execute(conn)
    .await?;
    Ok(())
}

/// Whether notification email is paused studio-wide (D15).
pub async fn email_paused(conn: &mut PgConnection, studio: StudioId) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.notify_channel_state where studio_id = $1 \
           and channel = 'email' and paused_at is not null \
           and (resumed_at is null or resumed_at < paused_at))",
    )
    .bind(studio.as_uuid())
    .fetch_one(conn)
    .await
}

/// Why email is not used for a person, or `None` when it is. A studio-wide pause is not a
/// skip: the send is held until an Admin resumes email (C-14 ruling), then re-checked.
pub fn email_skip(
    live: bool,
    c: &Contact,
    category: Option<Category>,
    ignore_mute: bool,
) -> Option<&'static str> {
    if !ignore_mute && category.is_some_and(|cat| !c.pref(cat, Channel::Email)) {
        return Some("muted");
    }
    if c.email.is_none() {
        return Some("no_address");
    }
    if c.email_suppressed {
        return Some("suppressed");
    }
    if !live {
        return Some("channel_off");
    }
    None
}

/// Why WhatsApp is not used for a person (D6, D16), or `None` when it is.
pub fn whatsapp_skip(
    live: bool,
    c: &Contact,
    category: Option<Category>,
    ignore_mute: bool,
) -> Option<&'static str> {
    if !ignore_mute && category.is_some_and(|cat| !c.pref(cat, Channel::WhatsApp)) {
        return Some("muted");
    }
    if c.whatsapp_opted_out {
        return Some("opted_out");
    }
    if c.phone.is_none() {
        return Some("no_address");
    }
    if c.whatsapp_unreachable {
        return Some("unreachable");
    }
    if !c.whatsapp_informed {
        return Some("no_consent");
    }
    if !live {
        return Some("channel_off");
    }
    None
}

/// D5 and SPEC-2: for a category that keeps one channel ("recorded for you"), a mute never leaves
/// the person with no way of hearing about it. `channel` is muted for the person, but when the
/// other external channel cannot reach them either (WhatsApp off or STOP, no number, email
/// suppressed, no address, a channel switched off), the mute does not hold: the message goes on
/// the channel they muted rather than to no one.
pub fn last_channel_overrides_mute(
    email_live: bool,
    whatsapp_live: bool,
    c: &Contact,
    category: Option<Category>,
    channel: Channel,
) -> bool {
    let Some(category) = category.filter(|cat| cat.keeps_one_channel()) else {
        return false;
    };
    match channel {
        Channel::Email => whatsapp_skip(whatsapp_live, c, Some(category), false).is_some(),
        Channel::WhatsApp => email_skip(email_live, c, Some(category), false).is_some(),
        Channel::InApp => false,
    }
}

/// The composed message as stored on a send until it is final.
pub fn payload(composed: &Composed, first_name: &str, project: Option<&Value>) -> Value {
    json!({
        "title": composed.title,
        "body": composed.body,
        "email_subject": composed.email_subject,
        "email_text": composed.email_text,
        "email_html": composed.email_html,
        "whatsapp": composed.whatsapp.as_ref().map(|w| json!({
            "template": w.template,
            "params": w.params,
        })),
        "first_name": first_name,
        "project": project,
    })
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max - 1).collect();
        out.push('…');
        out
    }
}

/// Insert the notice (or find it on a replay). Returns its id and whether it is new.
#[allow(clippy::too_many_arguments)]
async fn notice(
    conn: &mut PgConnection,
    row: &OutboxRow,
    event: EventKey,
    category: Option<Category>,
    user: UserId,
    project: Option<ProjectId>,
    composed: &Composed,
    target: &str,
    batch_key: Option<&str>,
    batch_items: Option<&Value>,
) -> Result<(Uuid, bool), sqlx::Error> {
    let inserted: Option<Uuid> = sqlx::query_scalar(
        "insert into app.notifications \
           (studio_id, outbox_id, user_id, event, category, project_id, title, body, target, batch_key, created_at, batch_items) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12) \
         on conflict (outbox_id, event, user_id) do nothing returning id",
    )
    .bind(row.studio.as_uuid())
    .bind(row.id)
    .bind(user.as_uuid())
    .bind(event.as_str())
    .bind(category.map(Category::as_str))
    .bind(project.map(|p| p.as_uuid()))
    .bind(clip(&composed.title, 500))
    .bind(clip(&composed.body, 4000))
    .bind(target)
    .bind(batch_key)
    .bind(row.at)
    .bind(batch_items)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(id) = inserted {
        return Ok((id, true));
    }
    let id: Uuid = sqlx::query_scalar(
        "select id from app.notifications where outbox_id = $1 and event = $2 and user_id = $3",
    )
    .bind(row.id)
    .bind(event.as_str())
    .bind(user.as_uuid())
    .fetch_one(conn)
    .await?;
    Ok((id, false))
}

/// Whether `user` already heard about this subject from another outbox row (re-shares; a
/// round's audit row written twice): a message of an earlier row is going or went, or an
/// earlier row left a notice and none of its messages was cancelled. A subject whose earlier
/// messages were all cancelled (unshared before they went, C-2) is announced again.
async fn already_announced(
    conn: &mut PgConnection,
    row: &OutboxRow,
    event: EventKey,
    user: UserId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "with earlier as (select o.id from app.notify_outbox o \
                          where o.id <> $3 and o.studio_id = $4 and o.action = $5 \
                            and o.subject_id = $6) \
         select exists (select 1 from app.notify_sends s \
                        where s.outbox_id in (select id from earlier) and s.user_id = $1 \
                          and s.event = $2 \
                          and s.status in ('held', 'queued', 'sending', 'sent', 'delivered')) \
             or (exists (select 1 from app.notifications n \
                         where n.outbox_id in (select id from earlier) and n.user_id = $1 \
                           and n.event = $2) \
                 and not exists (select 1 from app.notify_sends s \
                                 where s.outbox_id in (select id from earlier) \
                                   and s.user_id = $1 and s.event = $2 \
                                   and s.status = 'cancelled'))",
    )
    .bind(user.as_uuid())
    .bind(event.as_str())
    .bind(row.id)
    .bind(row.studio.as_uuid())
    .bind(&row.action)
    .bind(row.subject_id)
    .fetch_one(conn)
    .await
}

/// The days a reminder message is worded for: the studio's IST day and the recipient's own
/// calendar day at the same instant (NOTIFY-2, NOTIFY-16).
#[derive(Debug, Clone, Copy)]
pub struct DayCtx<'a> {
    pub origin: &'a str,
    /// The studio's calendar now (a reminder counts its late days on it).
    pub calendar: &'a crate::waiting::StudioCalendar,
    pub today: chrono::NaiveDate,
    pub local_today: chrono::NaiveDate,
    /// Past 18:00 IST on `today` (audit D15).
    pub after_deadline: bool,
}

impl<'a> DayCtx<'a> {
    /// The days at `at` for a person whose stored zone is `tz` (IST when unknown).
    pub fn at(
        origin: &'a str,
        calendar: &'a crate::waiting::StudioCalendar,
        tz: Option<&str>,
        at: DateTime<Utc>,
    ) -> Self {
        DayCtx {
            origin,
            calendar,
            today: domain::planning::today_ist(at),
            local_today: at.with_timezone(&quiet::time_zone(tz)).date_naive(),
            after_deadline: domain::notify::wording::past_ist_deadline(at),
        }
    }
}

/// A new send row (skipped when `skip` is set). `true` when inserted (not a replay).
pub(crate) struct NewSend<'a> {
    pub studio: StudioId,
    pub outbox: Option<Uuid>,
    pub notice: Option<Uuid>,
    pub event: EventKey,
    pub user: UserId,
    pub channel: Channel,
    pub category: Option<Category>,
    pub project: Option<ProjectId>,
    pub key: String,
    pub skip: Option<&'static str>,
    pub send_after: DateTime<Utc>,
    /// The send is held for quiet hours (`held`), else `queued`.
    pub held: bool,
    pub batch_key: Option<&'a str>,
    pub batch_items: Value,
    /// How many items `batch_items` holds (1 unless a merged batch's fallback, NOTIFY-14).
    pub batch_count: i32,
    pub fallback_of: Option<Uuid>,
    pub payload: &'a Value,
    pub now: DateTime<Utc>,
}

/// Insert a send; returns its id when it was inserted (`None` on a replay).
pub(crate) async fn insert_send(
    conn: &mut PgConnection,
    s: NewSend<'_>,
) -> Result<Option<Uuid>, sqlx::Error> {
    let (status, payload, final_at) = match s.skip {
        Some(_) => ("skipped", None, Some(s.now)),
        None if s.held => ("held", Some(s.payload), None),
        None => ("queued", Some(s.payload), None),
    };
    sqlx::query_scalar(
        "insert into app.notify_sends \
           (studio_id, outbox_id, notice_id, event, user_id, channel, category, project_id, \
            idempotency_key, status, skip_reason, send_after, batch_key, batch_items, fallback_of, \
            payload, final_at, batch_count) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18) \
         on conflict (idempotency_key) do nothing returning id",
    )
    .bind(s.studio.as_uuid())
    .bind(s.outbox)
    .bind(s.notice)
    .bind(s.event.as_str())
    .bind(s.user.as_uuid())
    .bind(s.channel.as_str())
    .bind(s.category.map(Category::as_str))
    .bind(s.project.map(|p| p.as_uuid()))
    .bind(&s.key)
    .bind(status)
    .bind(s.skip)
    .bind(s.send_after)
    .bind(if s.skip.is_some() { None } else { s.batch_key })
    .bind(&s.batch_items)
    .bind(s.fallback_of)
    .bind(payload)
    .bind(final_at)
    .bind(s.batch_count.max(1))
    .fetch_optional(conn)
    .await
}

/// What colleagues said when they passed on the work of a batch, each once.
pub fn notes_of(items: &[Value]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for note in items.iter().filter_map(|i| i.get("note")?.as_str()) {
        if !out.iter().any(|n| n == note) {
            out.push(note.to_string());
        }
    }
    out
}

/// The payload of a batch holding `items` (`count` of them) for one recipient: the counted
/// form of the event, or for reminders the day's list (one message per person per day).
#[allow(clippy::too_many_arguments)]
fn batch_payload(
    loaded: &Loaded,
    side: Side,
    first_name: &str,
    items: &[Value],
    count: i32,
    project_json: Option<&Value>,
    days: DayCtx<'_>,
) -> Value {
    if matches!(loaded.facts, EventFacts::Reminder { .. }) {
        let composed = crate::reminders::compose_batch(
            items,
            first_name,
            days.origin,
            days.today,
            days.local_today,
            days.after_deadline,
            &days.calendar.cal(),
        );
        // Several projects: the footer names none.
        let one_project = items
            .iter()
            .map(|i| i.get("project_id"))
            .collect::<std::collections::HashSet<_>>()
            .len()
            == 1;
        return payload(
            &composed,
            first_name,
            if one_project { project_json } else { None },
        );
    }
    let mut facts = round_added_facts(&loaded.facts, items);
    if let EventFacts::AssignedToYou { notes, .. } = &mut facts {
        *notes = notes_of(items);
    }
    let composed = compose(
        &facts,
        side,
        first_name,
        u32::try_from(count).unwrap_or(u32::MAX),
    );
    payload(&composed, first_name, project_json)
}

/// Serialise every writer of one batch (person, event or day, channel): two notifiers fanning
/// out rows for the same person cannot both open a batch (C-9).
async fn lock_batch(
    conn: &mut PgConnection,
    batch_key: &str,
    channel: Channel,
) -> Result<(), sqlx::Error> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("notify_batch:{batch_key}:{}", channel.as_str()))
        .execute(conn)
        .await?;
    Ok(())
}

/// Join an open batch of `channel` (D10): `Some(true)` merged, `Some(false)` the item was
/// already in it (a replay, or the same task or comment again: its entry is replaced with the
/// latest, C-12), `None` no open batch.
#[allow(clippy::too_many_arguments)]
async fn merge_into_batch(
    conn: &mut PgConnection,
    batch_key: &str,
    channel: Channel,
    new: &[Value],
    loaded: &Loaded,
    side: Side,
    first_name: &str,
    project_json: Option<&Value>,
    now: DateTime<Utc>,
    days: DayCtx<'_>,
) -> Result<Option<bool>, sqlx::Error> {
    let open: Option<(Uuid, Value)> = sqlx::query_as(
        "select id, batch_items from app.notify_sends \
         where batch_key = $1 and channel = $2 and status in ('held', 'queued') \
           and ($5 or send_after > $3 + make_interval(secs => $4)) \
         order by created_at desc limit 1 for update",
    )
    .bind(batch_key)
    .bind(channel.as_str())
    .bind(now)
    .bind(BATCH_OPEN_MARGIN_SECS as f64)
    // A day's reminders stay one message while it has not gone, however late the scan's rows
    // are fanned out (NOTIFY-10): the claim takes a send only by flipping it to `sending`.
    .bind(matches!(loaded.facts, EventFacts::Reminder { .. }))
    .fetch_optional(&mut *conn)
    .await?;
    let Some((id, items)) = open else {
        return Ok(None);
    };
    let mut items: Vec<Value> = items.as_array().cloned().unwrap_or_default();
    let mut merged = false;
    for item in new {
        let key = item.get("key").cloned().unwrap_or(Value::Null);
        match items.iter().position(|i| i.get("key") == Some(&key)) {
            Some(at) => items[at] = item.clone(),
            None => {
                items.push(item.clone());
                merged = true;
            }
        }
    }
    let count = i32::try_from(items.len()).unwrap_or(i32::MAX).max(1);
    sqlx::query(
        "update app.notify_sends set batch_count = $2, batch_items = $3, \
           payload = $4, updated_at = now() where id = $1",
    )
    .bind(id)
    .bind(count)
    .bind(Value::Array(items.clone()))
    .bind(batch_payload(
        loaded,
        side,
        first_name,
        &items,
        count,
        project_json,
        days,
    ))
    .execute(conn)
    .await?;
    Ok(Some(merged))
}

/// The idempotency key of a send: `{outbox row}:{event}:{user}:{channel}`. Events announced
/// once per subject are deduplicated by [`already_announced`] under the subject's lock, so a
/// subject announced again after its first messages were cancelled gets keys of its own (C-2).
pub fn send_key(row: &OutboxRow, event: EventKey, user: UserId, channel: Channel) -> String {
    format!("{}:{}:{user}:{}", row.id, event.as_str(), channel.as_str())
}

#[allow(clippy::too_many_arguments)]
async fn fan_event(
    conn: &mut PgConnection,
    cfg: &NotifierConfig,
    row: &OutboxRow,
    event: EventKey,
    loaded: &Loaded,
    paused: bool,
    now: DateTime<Utc>,
    report: &mut FanoutReport,
) -> Result<(), sqlx::Error> {
    let spec = spec(event);
    let mut users = recipients::resolve(
        conn,
        row.studio,
        loaded.project,
        &loaded.who,
        &loaded.exclude,
        now,
    )
    .await?;
    if users.is_empty() && loaded.else_client_all {
        users = recipients::resolve(
            conn,
            row.studio,
            loaded.project,
            &[Who::ClientAll],
            &loaded.exclude,
            now,
        )
        .await?;
    }
    if users.is_empty() {
        return Ok(());
    }
    let dedupe = loaded.dedupe_by_subject && row.subject_id.is_some();
    if dedupe {
        // Serialise the rows of one subject, so two notifiers cannot both announce it.
        sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(format!(
                "notify:{}:{}:{}",
                row.action,
                row.subject_id.unwrap_or_default(),
                event.as_str()
            ))
            .execute(&mut *conn)
            .await?;
    }
    // The project label rides in the payload: batch recounts and the email footer need it.
    let project_json = loaded
        .facts
        .project()
        .map(|project| json!({"code": project.code, "name": project.name}));
    let mut inbox_done = false;
    let calendar = crate::waiting::studio_calendar(conn, row.studio).await?;
    for c in contacts(conn, &users, now).await? {
        // S-8: a message speaks to one side; anyone else resolved by mistake hears nothing.
        if spec.audience.is_some_and(|a| a != c.side) {
            continue;
        }
        if dedupe && already_announced(conn, row, event, c.user).await? {
            continue;
        }
        // Given or taken back within 30 seconds (Undo): neither "is yours" nor "is no longer
        // yours" is said.
        if matches!(event, EventKey::AssignedToYou | EventKey::NoLongerYours)
            && outbox::undone(conn, row, c.user).await?
        {
            continue;
        }
        let side = spec.audience.unwrap_or(c.side);
        let first = c.first_name().to_string();
        let batch_count = i32::try_from(loaded.batch_items.len().max(1)).unwrap_or(i32::MAX);
        let composed = compose(
            &loaded.facts,
            side,
            &first,
            u32::try_from(batch_count).unwrap_or(1),
        );
        let (batch_key, window) = batching(event, loaded, c.user, row);
        let days = DayCtx::at(&cfg.app_origin, &calendar, c.tz.as_deref(), row.at.max(now));
        let grouped = matches!(
            loaded.facts,
            EventFacts::FeedbackArrived { added: true, .. }
        );
        let joined = match batch_key.as_deref() {
            Some(bk) if spec.in_app && grouped => {
                merge_into_notice(conn, row, c.user, bk, window, loaded, side, &first).await?
            }
            _ => None,
        };
        let notice_id = if let Some(id) = joined {
            Some(id)
        } else if spec.in_app {
            let items = grouped.then(|| json!(loaded.batch_items));
            let (id, new) = notice(
                conn,
                row,
                event,
                spec.category,
                c.user,
                loaded.project,
                &composed,
                &loaded.target,
                batch_key.as_deref(),
                items.as_ref(),
            )
            .await?;
            if new {
                report.notices += 1;
            }
            Some(id)
        } else {
            None
        };

        // C-1: quiet hours from when the send could go at the earliest (its batch window, and
        // never before now: a backlog row fanned out at night waits for the morning).
        let base = crate::reminders::early_evening(row, c.tz.as_deref())
            .unwrap_or(row.at + Duration::minutes(i64::from(window)))
            .max(now);
        let send_after = match spec.quiet {
            Quiet::Hold => quiet::release_at(base, quiet::time_zone(c.tz.as_deref())),
            Quiet::Bypass => base,
        };
        let held = send_after > base;
        let body = match (&loaded.facts, loaded.batch_items.first()) {
            // A reminder's payload is the day's list from the start (one item so far).
            (EventFacts::Reminder { .. }, Some(item)) => batch_payload(
                loaded,
                side,
                &first,
                std::slice::from_ref(item),
                1,
                project_json.as_ref(),
                days,
            ),
            _ => payload(&composed, &first, project_json.as_ref()),
        };
        // No notice to follow (the digest): the message carries the page its button opens.
        let mut body = body;
        if !spec.in_app
            && let Some(o) = body.as_object_mut()
        {
            o.insert("open".into(), json!(loaded.target));
        }
        let batch_items = json!(loaded.batch_items);

        let last_channel = |channel| {
            last_channel_overrides_mute(
                cfg.email_live,
                cfg.whatsapp_live,
                &c,
                spec.category,
                channel,
            )
        };
        let mut channels: Vec<(Channel, Option<&'static str>)> = vec![];
        let quietly = loaded.in_app_only.contains(&c.user);
        if spec.email && !loaded.inbox && !quietly {
            channels.push((
                Channel::Email,
                email_skip(
                    cfg.email_live,
                    &c,
                    spec.category,
                    spec.ignores_mutes || last_channel(Channel::Email),
                ),
            ));
        }
        if spec.whatsapp.is_some() && composed.whatsapp.is_some() && !quietly {
            channels.push((
                Channel::WhatsApp,
                whatsapp_skip(
                    cfg.whatsapp_live,
                    &c,
                    spec.category,
                    spec.ignores_mutes || last_channel(Channel::WhatsApp),
                ),
            ));
        }
        // S3: a WhatsApp reply nobody is the contact for goes to the studio inbox, once.
        if loaded.inbox && !inbox_done && cfg.reply_to.is_some() {
            inbox_done = true;
            // A pause holds the inbox copy too (C-14).
            let skip = if !cfg.email_live {
                Some("channel_off")
            } else {
                None
            };
            let mut inbox_body = body.clone();
            if let Some(o) = inbox_body.as_object_mut() {
                o.insert("inbox".into(), Value::Bool(true));
            }
            let inserted = insert_send(
                conn,
                NewSend {
                    studio: row.studio,
                    outbox: Some(row.id),
                    notice: notice_id,
                    event,
                    user: c.user,
                    channel: Channel::Email,
                    category: spec.category,
                    project: loaded.project,
                    key: format!("{}:{}:inbox:email", row.id, event.as_str()),
                    skip,
                    send_after: row.at.max(now),
                    held: paused,
                    batch_key: None,
                    batch_items: json!([]),
                    batch_count: 1,
                    fallback_of: None,
                    payload: &inbox_body,
                    now,
                },
            )
            .await?;
            match (inserted, skip) {
                (Some(_), Some(_)) => report.skipped += 1,
                (Some(_), None) => report.sends += 1,
                (None, _) => {}
            }
        }
        let mut email_active = false;
        for (channel, skip) in channels {
            if skip.is_none()
                && let Some(bk) = batch_key.as_deref()
            {
                lock_batch(conn, bk, channel).await?;
            }
            if skip.is_none()
                && !loaded.batch_items.is_empty()
                && let Some(bk) = batch_key.as_deref()
                && let Some(merged) = merge_into_batch(
                    conn,
                    bk,
                    channel,
                    &loaded.batch_items,
                    loaded,
                    side,
                    &first,
                    project_json.as_ref(),
                    now,
                    days,
                )
                .await?
            {
                if merged {
                    report.merged += 1;
                }
                email_active |= channel == Channel::Email;
                continue;
            }
            let key = send_key(row, event, c.user, channel);
            // C-14: while notification email is paused, email waits (held), never skipped.
            let held = held || (channel == Channel::Email && paused);
            let inserted = insert_send(
                conn,
                NewSend {
                    studio: row.studio,
                    outbox: Some(row.id),
                    notice: notice_id,
                    event,
                    user: c.user,
                    channel,
                    category: spec.category,
                    project: loaded.project,
                    key: key.clone(),
                    skip,
                    send_after,
                    held,
                    batch_key: batch_key.as_deref(),
                    batch_items: batch_items.clone(),
                    batch_count,
                    fallback_of: None,
                    payload: &body,
                    now,
                },
            )
            .await?;
            match (inserted, skip) {
                (Some(_), Some(_)) => report.skipped += 1,
                (Some(_), None) => report.sends += 1,
                (None, _) => {}
            }
            if channel == Channel::Email && skip.is_none() {
                email_active = true;
            }
            // D7: a WhatsApp skip (other than a mute) falls back to email at once. Not a
            // delivery failure, so the email mute stands (C-3 ruling); only an email that would
            // go is written.
            if channel == Channel::WhatsApp
                && let (Some(wa_id), Some(reason)) = (inserted, skip)
                && reason != "muted"
                && !email_active
                && email_skip(
                    cfg.email_live,
                    &c,
                    spec.category,
                    spec.ignores_mutes || last_channel(Channel::Email),
                )
                .is_none()
            {
                let email = None;
                // A batched event's fallback joins the person's open email batch.
                if let Some(bk) = batch_key.as_deref() {
                    lock_batch(conn, bk, Channel::Email).await?;
                }
                if !loaded.batch_items.is_empty()
                    && let Some(bk) = batch_key.as_deref()
                    && let Some(merged) = merge_into_batch(
                        conn,
                        bk,
                        Channel::Email,
                        &loaded.batch_items,
                        loaded,
                        side,
                        &first,
                        project_json.as_ref(),
                        now,
                        days,
                    )
                    .await?
                {
                    if merged {
                        report.merged += 1;
                    }
                    continue;
                }
                let fb = insert_send(
                    conn,
                    NewSend {
                        studio: row.studio,
                        outbox: Some(row.id),
                        notice: notice_id,
                        event,
                        user: c.user,
                        channel: Channel::Email,
                        category: spec.category,
                        project: loaded.project,
                        key: format!("{key}:email"),
                        skip: email,
                        send_after,
                        held: held || paused,
                        batch_key: batch_key.as_deref(),
                        batch_items: batch_items.clone(),
                        batch_count,
                        fallback_of: Some(wa_id),
                        payload: &body,
                        now,
                    },
                )
                .await?;
                if fb.is_some() {
                    report.sends += 1;
                }
            }
        }
    }
    Ok(())
}
