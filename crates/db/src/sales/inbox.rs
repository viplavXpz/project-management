//! Inbox flags on the person (contract C4): one `needs_*_at` per channel.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use domain::sales::inbox::Channel;
use domain::sales::live::SalesTopic;
use sqlx::PgConnection;
use uuid::Uuid;

use super::live;

/// Flag `person` as waiting on `ch` since `at`: the oldest wait orders the Inbox, the newest is
/// what Done compares with. With a short preview.
/// Live hint `sales_inbox` to the owner and the sales lead. `RowNotFound` when not visible.
pub async fn raise(
    conn: &mut PgConnection,
    person: SalesPersonId,
    ch: Channel,
    at: DateTime<Utc>,
    preview: &str,
) -> Result<(), sqlx::Error> {
    let col = ch.column();
    let last = ch.last_column();
    let preview: String = preview.chars().take(200).collect();
    let row: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(&format!(
        "update app.sales_people set {col} = least({col}, $2), {last} = greatest({last}, $2), \
           needs_preview = $3 where id = $1 returning studio_id, owner_id"
    ))
    .bind(person.as_uuid())
    .bind(at)
    .bind(preview)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((studio, owner)) = row else {
        return Err(sqlx::Error::RowNotFound);
    };
    hint(conn, StudioId(studio), owner, person).await
}

/// Clear `ch` for `person` if its newest wait is no later than `seen_at` (compare-and-swap: a
/// message that arrived after what the rep read keeps the row). Returns whether it cleared.
pub async fn clear(
    conn: &mut PgConnection,
    person: SalesPersonId,
    ch: Channel,
    seen_at: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let col = ch.column();
    let last = ch.last_column();
    let row: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(&format!(
        "update app.sales_people set {col} = null, {last} = null, \
           needs_preview = case when num_nonnulls(needs_whatsapp_at, needs_email_at, needs_call_at) = 1 \
                                then null else needs_preview end \
         where id = $1 and {col} is not null and coalesce({last}, {col}) <= $2 \
         returning studio_id, owner_id"
    ))
    .bind(person.as_uuid())
    .bind(seen_at)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((studio, owner)) = row else {
        return Ok(false);
    };
    hint(conn, StudioId(studio), owner, person).await?;
    Ok(true)
}

/// A connected call, or an answered outcome set by hand, answers the lead's reply (audit 23 Dec:
/// a lead who replied and was then called stayed first under Replied, its call-back date never
/// shown): the WhatsApp and email flags whose newest message is no later than `seen_at` are
/// cleared, as Done does. A missed call keeps its own flag. True when it cleared one.
pub async fn clear_replies(
    conn: &mut PgConnection,
    person: SalesPersonId,
    seen_at: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let whatsapp = clear(conn, person, Channel::WhatsApp, seen_at).await?;
    let email = clear(conn, person, Channel::Email, seen_at).await?;
    Ok(whatsapp || email)
}

async fn hint(
    conn: &mut PgConnection,
    studio: StudioId,
    owner: Option<Uuid>,
    person: SalesPersonId,
) -> Result<(), sqlx::Error> {
    if let Some(owner) = owner {
        live::hint_user(
            conn,
            studio,
            UserId(owner),
            SalesTopic::Inbox,
            Some(person.as_uuid()),
        )
        .await?;
        // A colleague covering for the owner now has the reply too (audit 23 Dec): their Inbox
        // and their Today (under Replied).
        let covers: Vec<Uuid> = sqlx::query_scalar(
            "select covering_rep from app.sales_cover \
             where studio_id = $1 and covered_rep = $2 and active",
        )
        .bind(studio.as_uuid())
        .bind(owner)
        .fetch_all(&mut *conn)
        .await?;
        for c in covers {
            live::hint_user(
                conn,
                studio,
                UserId(c),
                SalesTopic::Inbox,
                Some(person.as_uuid()),
            )
            .await?;
            live::hint_user(conn, studio, UserId(c), SalesTopic::Today, None).await?;
        }
    }
    live::hint_all(conn, studio, SalesTopic::Inbox, Some(person.as_uuid())).await
}
