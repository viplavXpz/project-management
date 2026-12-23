//! Incoming calls (design §8.3): the call row the provider's first request creates, its ring
//! state, the caller's card, and the unassigned lead an unknown caller becomes.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::{SalesCallId, SalesPersonId};
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::sales::calls::{CALL_COLS, CallRow};
use crate::sales::{people, timeline};

/// The name an unknown caller's new person gets (followed by the number).
pub const UNKNOWN_CALLER: &str = "Unknown caller";

/// Who is calling, for the ring card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    pub person_id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    pub status: String,
    pub last_note: Option<String>,
}

type CallerRow = (Uuid, String, Option<String>, String, Option<String>);

/// The ring card's facts about `person`.
pub async fn caller(conn: &mut PgConnection, person: Uuid) -> Result<Option<Caller>, sqlx::Error> {
    let row: Option<CallerRow> = sqlx::query_as(
        "select p.id, p.name, c.name, p.status, \
                (select t.summary from app.sales_timeline t \
                 where t.person_id = p.id and t.kind = 'note' order by t.at desc limit 1) \
         from app.sales_people p left join app.companies c on c.id = p.company_id \
         where p.id = $1",
    )
    .bind(person)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(
        |(person_id, name, company_name, status, last_note)| Caller {
            person_id,
            name,
            company_name,
            status,
            last_note,
        },
    ))
}

/// The incoming call the provider knows as `provider_call_id`: created at its first request
/// (system context; no rep until someone takes it), found again at the next ones. `true` when
/// it was created now.
pub async fn incoming_call(
    conn: &mut PgConnection,
    studio: StudioId,
    provider: &str,
    provider_call_id: &str,
    from_e164: &str,
    person: Option<SalesPersonId>,
    now: DateTime<Utc>,
) -> Result<(CallRow, bool), sqlx::Error> {
    let made: Option<CallRow> = sqlx::query_as(&format!(
        "insert into app.sales_calls (studio_id, person_id, rep_id, direction, source, number_e164, \
           provider, provider_call_id, started_at) \
         values ($1, $2, null, 'in', 'browser', $3, $4, $5, $6) \
         on conflict (studio_id, provider, provider_call_id) do nothing returning {CALL_COLS}"
    ))
    .bind(studio.as_uuid())
    .bind(person.map(|p| p.as_uuid()))
    .bind(from_e164)
    .bind(provider)
    .bind(provider_call_id)
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(row) = made {
        if let Some(p) = person {
            sqlx::query(
                "update app.sales_people set last_call_at = greatest(last_call_at, $2) where id = $1",
            )
            .bind(p.as_uuid())
            .bind(now)
            .execute(&mut *conn)
            .await?;
        }
        return Ok((row, true));
    }
    let row: CallRow = sqlx::query_as(&format!(
        "select {CALL_COLS} from app.sales_calls \
         where studio_id = $1 and provider = $2 and provider_call_id = $3"
    ))
    .bind(studio.as_uuid())
    .bind(provider)
    .bind(provider_call_id)
    .fetch_one(conn)
    .await?;
    Ok((row, false))
}

/// Store the ring order (first request only) and the step offered now.
#[allow(clippy::too_many_arguments)]
pub async fn set_ring(
    conn: &mut PgConnection,
    call: SalesCallId,
    steps: &serde_json::Value,
    attempt: i32,
    marker: &str,
    rung: Option<UserId>,
    step: Option<&serde_json::Value>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_call_state set ring_steps = coalesce(ring_steps, $2), ring_attempt = $3, \
           ring_marker = $4, rung_user_id = $5, rung_step = $6, \
           rung_at = case when $5::uuid is null then rung_at else $7 end, updated_at = $7 \
         where call_id = $1",
    )
    .bind(call.as_uuid())
    .bind(steps)
    .bind(attempt)
    .bind(marker)
    .bind(rung.map(|u| u.as_uuid()))
    .bind(step)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Who took the incoming call, and how (`browser`, or `phone` for their own mobile).
pub async fn taken_by(
    conn: &mut PgConnection,
    call: SalesCallId,
    rep: UserId,
    source: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_calls set rep_id = $2, source = $3 where id = $1 and rep_id is null",
    )
    .bind(call.as_uuid())
    .bind(rep.as_uuid())
    .bind(source)
    .execute(conn)
    .await?;
    Ok(())
}

/// The unassigned lead of an unknown number: the one made at an earlier call, or a new one
/// named "Unknown caller +91…" with that number (system context). One per number: calls from
/// the same number at the same moment wait for each other. A number of a known person is that
/// person; a number shared between reps goes to its [`people::shared_number_person`].
pub async fn unknown_caller(
    conn: &mut PgConnection,
    studio: StudioId,
    e164: &str,
    country: Option<&str>,
    time_zone: Option<&str>,
    now: DateTime<Utc>,
) -> Result<SalesPersonId, sqlx::Error> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended('sales_unknown_caller:' || $1, 0))")
        .bind(e164)
        .execute(&mut *conn)
        .await?;
    match people::match_phone(conn, studio, e164).await? {
        people::PhoneMatch::One(owner) => return Ok(owner.person),
        // Two reps' people have it: the sales lead's to sort out, never a lead a rep claims.
        people::PhoneMatch::Shared => {
            return people::shared_number_person(conn, studio, e164, now).await;
        }
        people::PhoneMatch::Nobody => {}
    }
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_people (studio_id, name, status, lane, country, time_zone, \
           data_source, unknown_caller, created_at, updated_at) \
         values ($1, $2, 'FU', 'working', $3, $4, 'Incoming call', true, $5, $5) \
         returning id",
    )
    .bind(studio.as_uuid())
    .bind(format!("{UNKNOWN_CALLER} {e164}"))
    .bind(country)
    .bind(time_zone)
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    // An office line that rings us is kept (the caller is found by it again) but is no number to
    // call back (the owner, 23 Dec).
    let class = domain::sales::phone::classify_phone(e164, true, false);
    sqlx::query(
        "insert into app.sales_phones (studio_id, person_id, e164, is_main, raw, created_at, \
           usable, kind) \
         values ($1, $2, $3, $5, $3, $4, $5, $6)",
    )
    .bind(studio.as_uuid())
    .bind(id)
    .bind(e164)
    .bind(now)
    .bind(class.usable)
    .bind(class.kind.as_str())
    .execute(conn)
    .await?;
    Ok(SalesPersonId(id))
}

/// Link the call to its person (an unknown caller's new lead).
pub async fn link_person(
    conn: &mut PgConnection,
    call: SalesCallId,
    person: SalesPersonId,
) -> Result<(), sqlx::Error> {
    sqlx::query("update app.sales_calls set person_id = $2 where id = $1 and person_id is null")
        .bind(call.as_uuid())
        .bind(person.as_uuid())
        .execute(conn)
        .await?;
    Ok(())
}

/// The missed call on the person's timeline.
pub async fn missed_entry(
    conn: &mut PgConnection,
    studio: StudioId,
    person: SalesPersonId,
    call: &CallRow,
) -> Result<Uuid, sqlx::Error> {
    timeline::add(
        conn,
        studio,
        &NewEntry {
            person,
            at: call.started_at,
            actor: None,
            kind: EntryKind::Call,
            summary: "Missed call".into(),
            data: json!({ "call_id": call.id, "direction": "in", "number": call.number_e164 }),
            ref_id: Some(call.id),
        },
    )
    .await
}
