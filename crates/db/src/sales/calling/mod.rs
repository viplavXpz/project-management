//! Calling (lane C): the calls' provider side, the reps' softphones, callbacks as received, each
//! call's own state, recordings and incoming calls. The shared call record functions are in
//! [`super::calls`].

pub mod inbound;
pub mod recordings;
pub mod softphones;

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesCallId;
use domain::sales::live::SalesTopic;
use sqlx::PgConnection;
use uuid::Uuid;

use super::calls::{CALL_COLS, CallRow};

/// How long a second press of Call on the same number is the same call.
pub const SAME_CALL_SECS: i64 = 10;
/// A call with no result after this long no longer counts as in progress.
pub const IN_PROGRESS_HOURS: i64 = 4;

/// Serialise call starts of one rep (transaction-scoped): two presses at once see each other.
pub async fn lock_rep(conn: &mut PgConnection, rep: UserId) -> Result<(), sqlx::Error> {
    sqlx::query(
        "select pg_advisory_xact_lock(hashtextextended('sales_call_start:' || $1::text, 0))",
    )
    .bind(rep.as_uuid())
    .execute(conn)
    .await?;
    Ok(())
}

/// The rep's outgoing call to `e164` started in the last [`SAME_CALL_SECS`] (not a start that
/// failed before the provider placed it).
pub async fn recent_start(
    conn: &mut PgConnection,
    rep: UserId,
    e164: &str,
    now: DateTime<Utc>,
) -> Result<Option<CallRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {CALL_COLS} from app.sales_calls \
         where rep_id = $1 and number_e164 = $2 and direction = 'out' and source = 'browser' \
           and started_at > $3 and started_at <= $4 \
           and (coalesce(result, '') <> 'failed' or provider_call_id is not null) \
         order by started_at desc limit 1"
    ))
    .bind(rep.as_uuid())
    .bind(e164)
    .bind(now - chrono::Duration::seconds(SAME_CALL_SECS))
    .bind(now)
    .fetch_optional(conn)
    .await
}

/// Whether the rep has a call with no result yet (started in the last few hours), and the
/// person of their oldest finished call still waiting for its wrap-up.
pub async fn rep_open_calls(
    conn: &mut PgConnection,
    rep: UserId,
    now: DateTime<Utc>,
) -> Result<(bool, Option<Uuid>), sqlx::Error> {
    let (busy, pending): (bool, Option<Uuid>) = sqlx::query_as(
        "select exists (select 1 from app.sales_calls where rep_id = $1 and wrapped_up_at is null \
                          and result is null and started_at > $2), \
                (select person_id from app.sales_calls where rep_id = $1 and wrapped_up_at is null \
                   and result is not null and person_id is not null \
                 order by started_at limit 1)",
    )
    .bind(rep.as_uuid())
    .bind(now - chrono::Duration::hours(IN_PROGRESS_HOURS))
    .fetch_one(conn)
    .await?;
    Ok((busy, pending))
}

/// The provider's id for a call it placed (and its raw answer).
pub async fn set_provider_call(
    conn: &mut PgConnection,
    id: SalesCallId,
    provider_call_id: Option<&str>,
    raw: &serde_json::Value,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_calls set provider_call_id = coalesce(provider_call_id, $2), \
           provider_raw = coalesce(provider_raw, '{}'::jsonb) || jsonb_build_object('start', $3::jsonb) \
         where id = $1",
    )
    .bind(id.as_uuid())
    .bind(provider_call_id)
    .bind(raw)
    .execute(conn)
    .await?;
    Ok(())
}

/// Forget a call the provider refused to place (it never rang anyone).
pub async fn discard(conn: &mut PgConnection, id: SalesCallId) -> Result<(), sqlx::Error> {
    sqlx::query("delete from app.sales_calls where id = $1 and result is null")
        .bind(id.as_uuid())
        .execute(conn)
        .await?;
    Ok(())
}

/// The rep's finished calls not wrapped up yet, oldest first.
pub async fn pending_wrap_up(
    conn: &mut PgConnection,
    rep: UserId,
) -> Result<Vec<CallRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {CALL_COLS} from app.sales_calls \
         where rep_id = $1 and wrapped_up_at is null and result is not null \
           and person_id is not null \
         order by started_at limit 20"
    ))
    .bind(rep.as_uuid())
    .fetch_all(conn)
    .await
}

/// The call the provider knows as `provider_call_id`.
pub async fn by_provider_id(
    conn: &mut PgConnection,
    studio: StudioId,
    provider: &str,
    provider_call_id: &str,
) -> Result<Option<CallRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {CALL_COLS} from app.sales_calls \
         where studio_id = $1 and provider = $2 and provider_call_id = $3"
    ))
    .bind(studio.as_uuid())
    .bind(provider)
    .bind(provider_call_id)
    .fetch_optional(conn)
    .await
}

/// Store a provider callback as received (system context).
pub async fn store_event(
    conn: &mut PgConnection,
    studio: StudioId,
    provider: &str,
    provider_call_id: Option<&str>,
    body: &serde_json::Value,
    at: DateTime<Utc>,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar(
        "insert into app.sales_call_events (studio_id, provider, provider_call_id, received_at, body) \
         values ($1, $2, $3, $4, $5) returning id",
    )
    .bind(studio.as_uuid())
    .bind(provider)
    .bind(provider_call_id)
    .bind(at)
    .bind(body)
    .fetch_one(conn)
    .await
}

/// One `app.sales_call_state` row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct CallState {
    pub call_id: Uuid,
    pub studio_id: Uuid,
    pub ring_steps: Option<serde_json::Value>,
    pub ring_attempt: i32,
    pub ring_marker: Option<String>,
    pub rung_user_id: Option<Uuid>,
    pub rung_at: Option<DateTime<Utc>>,
    pub rung_step: Option<serde_json::Value>,
    pub recording: String,
    pub updated_at: DateTime<Utc>,
}

const STATE_COLS: &str = "call_id, studio_id, ring_steps, ring_attempt, ring_marker, rung_user_id, \
     rung_at, rung_step, recording, updated_at";

/// The call's state (a default row when it has none yet).
pub async fn state(
    conn: &mut PgConnection,
    call: SalesCallId,
) -> Result<Option<CallState>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {STATE_COLS} from app.sales_call_state where call_id = $1"
    ))
    .bind(call.as_uuid())
    .fetch_optional(conn)
    .await
}

/// The call's state, created when missing, locked for this transaction.
pub async fn state_for_update(
    conn: &mut PgConnection,
    call: SalesCallId,
    studio: StudioId,
    now: DateTime<Utc>,
) -> Result<CallState, sqlx::Error> {
    sqlx::query(
        "insert into app.sales_call_state (call_id, studio_id, updated_at) values ($1, $2, $3) \
         on conflict (call_id) do nothing",
    )
    .bind(call.as_uuid())
    .bind(studio.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    sqlx::query_as(&format!(
        "select {STATE_COLS} from app.sales_call_state where call_id = $1 for update"
    ))
    .bind(call.as_uuid())
    .fetch_one(conn)
    .await
}

/// Set the call's recording state (`none`, `waiting`, `ready`, `failed`, `purged`).
pub async fn set_recording(
    conn: &mut PgConnection,
    call: SalesCallId,
    studio: StudioId,
    recording: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.sales_call_state (call_id, studio_id, recording, updated_at) \
         values ($1, $2, $3, $4) \
         on conflict (call_id) do update set recording = excluded.recording, updated_at = excluded.updated_at",
    )
    .bind(call.as_uuid())
    .bind(studio.as_uuid())
    .bind(recording)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    // A Calls tab left open shows the change (the rep's, and the lead's), as a call's result does.
    let rep: Option<Option<Uuid>> =
        sqlx::query_scalar("select rep_id from app.sales_calls where id = $1")
            .bind(call.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    if let Some(Some(rep)) = rep {
        super::live::hint_user(
            conn,
            studio,
            UserId(rep),
            SalesTopic::Calls,
            Some(call.as_uuid()),
        )
        .await?;
    }
    super::live::hint_all(conn, studio, SalesTopic::Calls, Some(call.as_uuid())).await
}

/// A call as the person's Calls tab lists it.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct CallListRow {
    pub id: Uuid,
    pub rep_id: Option<Uuid>,
    pub rep_name: Option<String>,
    pub direction: String,
    pub source: String,
    pub number_e164: String,
    pub result: Option<String>,
    pub started_at: DateTime<Utc>,
    pub duration_s: Option<i32>,
    pub talk_s: Option<i32>,
    /// `ready`, `waiting` or `none`.
    pub recording: String,
}

/// The person's calls, newest first, before `before` (a page).
pub async fn person_calls(
    conn: &mut PgConnection,
    person: Uuid,
    before: Option<(DateTime<Utc>, Uuid)>,
    limit: i64,
) -> Result<Vec<CallListRow>, sqlx::Error> {
    let (at, id) = before.unzip();
    sqlx::query_as(
        "select c.id, c.rep_id, u.display_name as rep_name, c.direction, c.source, c.number_e164, \
                c.result, c.started_at, c.duration_s, c.talk_s, \
                case when exists (select 1 from app.sales_attachments a \
                                  where a.kind = 'recording' and a.ref_id = c.id) then 'ready' \
                     when s.recording = 'waiting' then 'waiting' \
                     else 'none' end as recording \
         from app.sales_calls c \
         left join app.sales_call_state s on s.call_id = c.id \
         left join app.users u on u.id = c.rep_id \
         where c.person_id = $1 and ($2::timestamptz is null or (c.started_at, c.id) < ($2, $3)) \
         order by c.started_at desc, c.id desc limit $4",
    )
    .bind(person)
    .bind(at)
    .bind(id)
    .bind(limit)
    .fetch_all(conn)
    .await
}
