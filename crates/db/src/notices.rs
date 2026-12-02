//! In-app notices, notification settings, time zone and WhatsApp consent (Plan 7), on the
//! request side: every function runs on an `xp_app` connection inside `db::tx::with_user`, and
//! row-level security limits it to the context user's own rows.

use chrono::{DateTime, Utc};
use domain::ids::{NoticeId, ProjectId};
use domain::notify::catalogue::{Category, Channel, EventKey};
use sqlx::PgConnection;
use uuid::Uuid;

/// One in-app notice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: NoticeId,
    pub event: EventKey,
    /// `None` only for the test message.
    pub category: Option<Category>,
    pub project: Option<ProjectId>,
    pub title: String,
    pub body: String,
    pub batch_key: Option<String>,
    pub created_at: DateTime<Utc>,
    pub read_at: Option<DateTime<Utc>>,
}

type NoticeRow = (
    Uuid,
    String,
    Option<String>,
    Option<Uuid>,
    String,
    String,
    Option<String>,
    DateTime<Utc>,
    Option<DateTime<Utc>>,
);

fn notice(row: NoticeRow) -> Option<Notice> {
    let (id, event, category, project, title, body, batch_key, created_at, read_at) = row;
    Some(Notice {
        id: NoticeId(id),
        event: EventKey::parse(&event)?,
        category: category.as_deref().and_then(Category::parse),
        project: project.map(ProjectId),
        title,
        body,
        batch_key,
        created_at,
        read_at,
    })
}

/// The context user's notices, newest first, after the notice `before` (keyset paging), at
/// most `limit`, optionally one category. In a `preview` an Admin reads as the person: what
/// client people told each other ("I'm done", S1) is left out.
pub async fn page(
    conn: &mut PgConnection,
    before: Option<NoticeId>,
    limit: i64,
    category: Option<Category>,
    preview: bool,
) -> Result<Vec<Notice>, sqlx::Error> {
    let rows: Vec<NoticeRow> = sqlx::query_as(
        "select n.id, n.event, n.category, n.project_id, n.title, n.body, n.batch_key, \
                n.created_at, n.read_at \
         from app.notifications n \
         where n.user_id = app.current_user_id() \
           and ($2::text is null or n.category = $2)            and not ($4 and n.event = 'client_ready') \
           and ($1::uuid is null or (n.created_at, n.id) < \
                (select b.created_at, b.id from app.notifications b where b.id = $1)) \
         order by n.created_at desc, n.id desc \
         limit $3",
    )
    .bind(before.map(|b| b.as_uuid()))
    .bind(category.map(Category::as_str))
    .bind(limit.clamp(0, 200))
    .bind(preview)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().filter_map(notice).collect())
}

/// How many of the context user's notices are unread (as [`page`] shows them).
pub async fn unread_count(conn: &mut PgConnection, preview: bool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.notifications \
         where user_id = app.current_user_id() and read_at is null            and not ($1 and event = 'client_ready')",
    )
    .bind(preview)
    .fetch_one(conn)
    .await
}

/// Mark the context user's notices read: these ids, or all when `None`. Returns how many
/// changed (already-read notices and other people's are untouched).
pub async fn mark_read(
    conn: &mut PgConnection,
    ids: Option<&[NoticeId]>,
    now: DateTime<Utc>,
) -> Result<u64, sqlx::Error> {
    let ids: Option<Vec<Uuid>> = ids.map(|ids| ids.iter().map(|i| i.as_uuid()).collect());
    let done = sqlx::query(
        "update app.notifications set read_at = $2 \
         where user_id = app.current_user_id() and read_at is null \
           and ($1::uuid[] is null or id = any($1))",
    )
    .bind(ids)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(done.rows_affected())
}

/// Where a notice leads (`/n/{id}`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeTarget {
    /// App path, always starting with `/`.
    pub path: String,
    /// The project the caller must be able to open; `None` for personal targets.
    pub project: Option<ProjectId>,
    /// The caller is the notice's recipient (only then is it marked read).
    pub mine: bool,
    /// The recipient is on the caller's side (gate S-6: only then may another person's notice
    /// be followed).
    pub same_side: bool,
}

/// The target of any notice in the caller's studio, or `None`. The caller must still check
/// that the caller may open `project` (else the identical 404).
pub async fn link_target(
    conn: &mut PgConnection,
    id: NoticeId,
) -> Result<Option<NoticeTarget>, sqlx::Error> {
    let row: Option<(String, Option<Uuid>, bool, bool)> = sqlx::query_as(
        "select target, project_id, mine, same_side from app.notify_notice_target($1)",
    )
    .bind(id.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(path, project, mine, same_side)| NoticeTarget {
        path,
        project: project.map(ProjectId),
        mine,
        same_side,
    }))
}

/// The context user's explicit switches (no entry = on).
pub async fn prefs(conn: &mut PgConnection) -> Result<Vec<(Category, Channel, bool)>, sqlx::Error> {
    let rows: Vec<(String, String, bool)> = sqlx::query_as(
        "select category, channel, enabled from app.notify_prefs \
         where user_id = app.current_user_id() order by category, channel",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(c, ch, on)| Some((Category::parse(&c)?, Channel::parse(&ch)?, on)))
        .collect())
}

/// Set one switch of the context user. In-app is not switchable (the caller refuses it);
/// "at least one channel" (D5) is checked by the caller.
pub async fn set_pref(
    conn: &mut PgConnection,
    category: Category,
    channel: Channel,
    on: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.notify_prefs (user_id, studio_id, category, channel, enabled, updated_at) \
         values (app.current_user_id(), app.current_studio_id(), $1, $2, $3, now()) \
         on conflict (user_id, category, channel) do update \
         set enabled = excluded.enabled, updated_at = now()",
    )
    .bind(category.as_str())
    .bind(channel.as_str())
    .bind(on)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeZoneSource {
    Browser,
    Manual,
}

impl TimeZoneSource {
    pub fn as_str(self) -> &'static str {
        match self {
            TimeZoneSource::Browser => "browser",
            TimeZoneSource::Manual => "manual",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "browser" => Some(TimeZoneSource::Browser),
            "manual" => Some(TimeZoneSource::Manual),
            _ => None,
        }
    }
}

/// Where a WhatsApp consent change came from (`whatsapp_consent.source`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsentSource {
    Portal,
    WhatsAppReply,
    Admin,
}

impl ConsentSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ConsentSource::Portal => "portal",
            ConsentSource::WhatsAppReply => "whatsapp_reply",
            ConsentSource::Admin => "admin",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "portal" => Some(ConsentSource::Portal),
            "whatsapp_reply" => Some(ConsentSource::WhatsAppReply),
            "admin" => Some(ConsentSource::Admin),
            _ => None,
        }
    }
}

/// The context user's notification profile (defaults when no row exists).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Profile {
    pub time_zone: Option<String>,
    pub time_zone_source: Option<TimeZoneSource>,
    pub whatsapp_opted_out_at: Option<DateTime<Utc>>,
    pub whatsapp_opt_out_source: Option<ConsentSource>,
    pub whatsapp_informed_at: Option<DateTime<Utc>>,
    pub whatsapp_unreachable_at: Option<DateTime<Utc>>,
    pub whatsapp_unreachable_phone: Option<String>,
    pub email_suppressed_at: Option<DateTime<Utc>>,
    /// `bounce` | `complaint`.
    pub email_suppressed_reason: Option<String>,
    pub email_suppressed_address: Option<String>,
}

type ProfileRow = (
    Option<String>,
    Option<String>,
    Option<DateTime<Utc>>,
    Option<String>,
    Option<DateTime<Utc>>,
    Option<DateTime<Utc>>,
    Option<String>,
    Option<DateTime<Utc>>,
    Option<String>,
    Option<String>,
);

pub async fn profile(conn: &mut PgConnection) -> Result<Profile, sqlx::Error> {
    let row: Option<ProfileRow> = sqlx::query_as(
        "select time_zone, time_zone_source, whatsapp_opted_out_at, whatsapp_opt_out_source, \
                whatsapp_informed_at, whatsapp_unreachable_at, whatsapp_unreachable_phone, \
                email_suppressed_at, email_suppressed_reason, email_suppressed_address::text \
         from app.notify_profiles where user_id = app.current_user_id()",
    )
    .fetch_optional(conn)
    .await?;
    Ok(row.map_or_else(Profile::default, |r| Profile {
        time_zone: r.0,
        time_zone_source: r.1.as_deref().and_then(TimeZoneSource::parse),
        whatsapp_opted_out_at: r.2,
        whatsapp_opt_out_source: r.3.as_deref().and_then(ConsentSource::parse),
        whatsapp_informed_at: r.4,
        whatsapp_unreachable_at: r.5,
        whatsapp_unreachable_phone: r.6,
        email_suppressed_at: r.7,
        email_suppressed_reason: r.8,
        email_suppressed_address: r.9,
    }))
}

/// Store the context user's time zone (the caller validated `tz`).
pub async fn set_time_zone(
    conn: &mut PgConnection,
    tz: &str,
    source: TimeZoneSource,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.notify_profiles (user_id, studio_id, time_zone, time_zone_source, updated_at) \
         values (app.current_user_id(), app.current_studio_id(), $1, $2, now()) \
         on conflict (user_id) do update \
         set time_zone = excluded.time_zone, time_zone_source = excluded.time_zone_source, \
             updated_at = now()",
    )
    .bind(tz)
    .bind(source.as_str())
    .execute(conn)
    .await?;
    Ok(())
}

async fn append_consent(
    conn: &mut PgConnection,
    event: &str,
    source: ConsentSource,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.whatsapp_consent (studio_id, user_id, event, source, at) \
         values (app.current_studio_id(), app.current_user_id(), $1, $2, $3)",
    )
    .bind(event)
    .bind(source.as_str())
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Turn the context user's WhatsApp on or off (all categories) and append the consent
/// change. Returns whether anything changed (no row is appended for a no-op). The portal can
/// only record `ConsentSource::Portal` (the RLS insert check); STOP replies go through
/// `app.notify_whatsapp_event`.
pub async fn set_whatsapp(
    conn: &mut PgConnection,
    on: bool,
    source: ConsentSource,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let currently_off: bool = sqlx::query_scalar(
        "select coalesce((select whatsapp_opted_out_at is not null from app.notify_profiles \
                          where user_id = app.current_user_id()), false)",
    )
    .fetch_one(&mut *conn)
    .await?;
    if currently_off != on {
        return Ok(false);
    }
    sqlx::query(
        "insert into app.notify_profiles \
             (user_id, studio_id, whatsapp_opted_out_at, whatsapp_opt_out_source, updated_at) \
         values (app.current_user_id(), app.current_studio_id(), $1, $2, now()) \
         on conflict (user_id) do update \
         set whatsapp_opted_out_at = excluded.whatsapp_opted_out_at, \
             whatsapp_opt_out_source = excluded.whatsapp_opt_out_source, updated_at = now()",
    )
    .bind(if on { None } else { Some(now) })
    .bind(if on { None } else { Some(source.as_str()) })
    .execute(&mut *conn)
    .await?;
    append_consent(conn, if on { "opted_in" } else { "opted_out" }, source, now).await?;
    Ok(true)
}

/// Record that the first-sign-in WhatsApp notice was shown to the context user (once).
/// Returns whether this was the first time.
pub async fn mark_informed(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let first = sqlx::query(
        "insert into app.notify_profiles (user_id, studio_id, whatsapp_informed_at, updated_at) \
         values (app.current_user_id(), app.current_studio_id(), $1, now()) \
         on conflict (user_id) do update \
         set whatsapp_informed_at = excluded.whatsapp_informed_at, updated_at = now() \
         where app.notify_profiles.whatsapp_informed_at is null",
    )
    .bind(now)
    .execute(&mut *conn)
    .await?
    .rows_affected()
        > 0;
    if first {
        append_consent(conn, "informed", ConsentSource::Portal, now).await?;
    }
    Ok(first)
}

/// "Send me a test message": queue a test outbox row for the context user. `false` when
/// three were queued in the hour before `now` (`429 too_many_tests`).
pub async fn enqueue_test(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.notify_enqueue_test($1)")
        .bind(now)
        .fetch_one(conn)
        .await
}

/// The context user's own email address and phone (E.164), for the settings page.
pub async fn contact(
    conn: &mut PgConnection,
) -> Result<(Option<String>, Option<String>), sqlx::Error> {
    sqlx::query_as("select email::text, phone from app.users where id = app.current_user_id()")
        .fetch_one(conn)
        .await
}
