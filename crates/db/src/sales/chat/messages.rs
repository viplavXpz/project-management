//! The WhatsApp thread of a person: reading it, sending into it, and the delivery ticks.

use chrono::{DateTime, Utc};
use domain::ids::StudioId;
use domain::sales::ids::SalesPersonId;
use sqlx::PgConnection;
use uuid::Uuid;

/// One `app.sales_wa_messages` row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct MessageRow {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub person_id: Uuid,
    pub direction: String,
    pub body: String,
    pub template: Option<String>,
    pub attachment_id: Option<Uuid>,
    pub wa_message_id: Option<String>,
    pub status: String,
    pub error: Option<String>,
    pub sent_by: Option<Uuid>,
    pub at: DateTime<Utc>,
}

pub const MESSAGE_COLS: &str = "id, studio_id, person_id, direction, body, template, attachment_id, wa_message_id, status, error, sent_by, at";

/// A page of the thread, newest first: the messages before `before` (a message id of the same
/// thread) when given. The page is `limit` long (1 to 200).
pub async fn page(
    conn: &mut PgConnection,
    person: SalesPersonId,
    before: Option<Uuid>,
    limit: i64,
) -> Result<Vec<MessageRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {MESSAGE_COLS} from app.sales_wa_messages m \
         where m.person_id = $1 \
           and ($2::uuid is null or (m.at, m.id) < \
                (select b.at, b.id from app.sales_wa_messages b where b.id = $2 and b.person_id = $1)) \
         order by m.at desc, m.id desc limit $3"
    ))
    .bind(person.as_uuid())
    .bind(before)
    .bind(limit.clamp(1, 200))
    .fetch_all(conn)
    .await
}

/// The time of the person's newest incoming message (it opens the 24-hour window).
pub async fn last_inbound_at(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    sqlx::query_scalar(
        "select max(at) from app.sales_wa_messages where person_id = $1 and direction = 'in'",
    )
    .bind(person.as_uuid())
    .fetch_one(conn)
    .await
}

/// An outgoing message about to be sent.
#[derive(Debug, Clone)]
pub struct NewOut<'a> {
    pub studio: StudioId,
    pub person: SalesPersonId,
    pub rep: domain::ids::UserId,
    pub idem_key: Option<&'a str>,
    pub template: Option<&'a str>,
    pub body: &'a str,
    pub now: DateTime<Utc>,
}

/// The saved message, and whether it was already there (the same Idempotency-Key again).
#[derive(Debug, Clone)]
pub struct Begun {
    pub message: MessageRow,
    pub replay: bool,
}

/// Save the outgoing message as `queued` before anything goes to Meta, so a repeated press with
/// the same key finds it and sends nothing more.
pub async fn begin_send(conn: &mut PgConnection, new: &NewOut<'_>) -> Result<Begun, sqlx::Error> {
    let inserted: Option<MessageRow> = sqlx::query_as(&format!(
        "insert into app.sales_wa_messages \
           (studio_id, person_id, direction, body, template, status, sent_by, at, idem_key) \
         values ($1, $2, 'out', $3, $4, 'queued', $5, $6, $7) \
         on conflict (studio_id, sent_by, idem_key) where idem_key is not null do nothing \
         returning {MESSAGE_COLS}"
    ))
    .bind(new.studio.as_uuid())
    .bind(new.person.as_uuid())
    .bind(new.body)
    .bind(new.template)
    .bind(new.rep.as_uuid())
    .bind(new.now)
    .bind(new.idem_key)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(message) = inserted {
        return Ok(Begun {
            message,
            replay: false,
        });
    }
    let message: MessageRow = sqlx::query_as(&format!(
        "select {MESSAGE_COLS} from app.sales_wa_messages \
         where studio_id = $1 and sent_by = $2 and idem_key = $3"
    ))
    .bind(new.studio.as_uuid())
    .bind(new.rep.as_uuid())
    .bind(new.idem_key)
    .fetch_one(conn)
    .await?;
    Ok(Begun {
        message,
        replay: true,
    })
}

/// Meta took the message: it is `sent`, and any delivery status that came early is applied. An
/// early 131050 failure opts the person out as a late one does (B18; round 6, 4.2). In a rep's
/// own transaction that reaches only the leads the rep may change: the caller finishes it in the
/// sales system context.
pub async fn complete_send(
    conn: &mut PgConnection,
    message: Uuid,
    wa_message_id: &str,
) -> Result<MessageRow, sqlx::Error> {
    sqlx::query(
        "update app.sales_wa_messages set wa_message_id = $2, status = 'sent' where id = $1",
    )
    .bind(message)
    .bind(wa_message_id)
    .execute(&mut *conn)
    .await?;
    // A status can reach us before we have saved the id Meta gave: take the furthest one.
    let early: Vec<(String, Option<String>, DateTime<Utc>)> = sqlx::query_as(
        "delete from app.sales_wa_pending_status \
         where studio_id = (select studio_id from app.sales_wa_messages where id = $1) \
           and wa_message_id = $2 returning status, error, at",
    )
    .bind(message)
    .bind(wa_message_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut stopped_at = None;
    for (status, error, at) in early {
        apply_to_message(conn, message, &status, error.as_deref(), at).await?;
        if status == "failed"
            && domain::sales::chat::refusal::says_stopped_marketing(error.as_deref())
        {
            stopped_at = Some(at);
        }
    }
    let row: MessageRow = sqlx::query_as(&format!(
        "select {MESSAGE_COLS} from app.sales_wa_messages where id = $1"
    ))
    .bind(message)
    .fetch_one(&mut *conn)
    .await?;
    if let Some(at) = stopped_at {
        super::inbound::opt_out_stopped_marketing(
            conn,
            StudioId(row.studio_id),
            SalesPersonId(row.person_id),
            message,
            at,
        )
        .await?;
    }
    Ok(row)
}

/// Meta refused (or could not be reached): the message stays in the thread as failed, with a
/// reason in plain words.
pub async fn fail_send(
    conn: &mut PgConnection,
    message: Uuid,
    error: &str,
) -> Result<MessageRow, sqlx::Error> {
    sqlx::query_as(&format!(
        "update app.sales_wa_messages set status = 'failed', error = $2 where id = $1 \
         returning {MESSAGE_COLS}"
    ))
    .bind(message)
    .bind(error)
    .fetch_one(conn)
    .await
}

/// Whether the person already has an outgoing message on the same calendar day (in `zone`) as
/// `now`, apart from `except`: the timeline notes only the first of a day.
pub async fn has_earlier_out_today(
    conn: &mut PgConnection,
    person: SalesPersonId,
    except: Uuid,
    zone: &str,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.sales_wa_messages m \
           where m.person_id = $1 and m.direction = 'out' and m.id <> $2 and m.status <> 'failed' \
             and ((m.at) at time zone $3::text)::date = ($4::timestamptz at time zone $3::text)::date)",
    )
    .bind(person.as_uuid())
    .bind(except)
    .bind(zone)
    .bind(now)
    .fetch_one(conn)
    .await
}

/// A delivery status of ours from Meta (`sent`, `delivered`, `read`, `failed`) for a message we
/// have saved. A status only moves a message forward. Returns whether a message of ours was
/// found.
pub async fn apply_status(
    conn: &mut PgConnection,
    studio: StudioId,
    wa_message_id: &str,
    status: &str,
    error: Option<&str>,
    at: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    if !matches!(status, "sent" | "delivered" | "read" | "failed") {
        return Ok(false);
    }
    let found: Option<Uuid> = sqlx::query_scalar(
        "select id from app.sales_wa_messages where studio_id = $1 and wa_message_id = $2",
    )
    .bind(studio.as_uuid())
    .bind(wa_message_id)
    .fetch_optional(&mut *conn)
    .await?;
    match found {
        Some(id) => {
            apply_to_message(conn, id, status, error, at).await?;
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Keep a status for a message not saved yet (Meta can be faster than our own write); it is
/// applied when the message is saved ([`complete_send`]).
pub async fn park_status(
    conn: &mut PgConnection,
    studio: StudioId,
    wa_message_id: &str,
    status: &str,
    error: Option<&str>,
    at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    if !matches!(status, "sent" | "delivered" | "read" | "failed") {
        return Ok(());
    }
    sqlx::query(
        "insert into app.sales_wa_pending_status (studio_id, wa_message_id, status, error, at)          values ($1, $2, $3, $4, $5) on conflict do nothing",
    )
    .bind(studio.as_uuid())
    .bind(wa_message_id)
    .bind(status)
    .bind(error)
    .bind(at)
    .execute(conn)
    .await?;
    Ok(())
}

async fn apply_to_message(
    conn: &mut PgConnection,
    id: Uuid,
    status: &str,
    error: Option<&str>,
    _at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    // queued < sent < delivered < read; failed ends a message that is not yet delivered, and
    // nothing moves a failed one.
    sqlx::query(
        "update app.sales_wa_messages set             status = $2::text, error = case when $2::text = 'failed' then $3 else error end          where id = $1 and direction = 'out' and status <> 'failed' and (             ($2::text = 'failed' and status in ('queued', 'sent'))             or ($2::text <> 'failed'                 and (case $2::text when 'sent' then 1 when 'delivered' then 2 else 3 end)                   > (case status when 'queued' then 0 when 'sent' then 1 when 'delivered' then 2 else 3 end)))",
    )
    .bind(id)
    .bind(status)
    .bind(error)
    .execute(conn)
    .await?;
    Ok(())
}

/// Tie a downloaded picture or document to its message.
pub async fn set_attachment(
    conn: &mut PgConnection,
    message: Uuid,
    attachment: Uuid,
) -> Result<(), sqlx::Error> {
    sqlx::query("update app.sales_wa_messages set attachment_id = $2 where id = $1")
        .bind(message)
        .bind(attachment)
        .execute(conn)
        .await?;
    Ok(())
}

/// One message by id, when visible.
pub async fn get(conn: &mut PgConnection, id: Uuid) -> Result<Option<MessageRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {MESSAGE_COLS} from app.sales_wa_messages where id = $1"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await
}
