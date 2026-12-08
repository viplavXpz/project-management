//! Call records (contract C4). Lane C owns the provider side; lane A the wrap-up.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::{SalesCallId, SalesPersonId};
use domain::sales::live::SalesTopic;
use domain::sales::wrapup::CallSource;
use sqlx::PgConnection;
use uuid::Uuid;

use super::live;

/// One `app.sales_calls` row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct CallRow {
    pub id: Uuid,
    pub studio_id: Uuid,
    pub person_id: Option<Uuid>,
    /// `None` only for an incoming call that reached no rep.
    pub rep_id: Option<Uuid>,
    pub direction: String,
    pub source: String,
    pub number_e164: String,
    pub result: Option<String>,
    pub started_at: DateTime<Utc>,
    pub answered_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub duration_s: Option<i32>,
    pub talk_s: Option<i32>,
    pub provider: Option<String>,
    pub provider_call_id: Option<String>,
    pub provider_raw: Option<serde_json::Value>,
    pub wrapped_up_at: Option<DateTime<Utc>>,
    pub timeline_id: Option<Uuid>,
    pub transcript: Option<String>,
    pub ai_suggestion: Option<serde_json::Value>,
    pub twenty_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub const CALL_COLS: &str = "id, studio_id, person_id, rep_id, direction, source, number_e164, result, \
     started_at, answered_at, ended_at, duration_s, talk_s, provider, provider_call_id, \
     provider_raw, wrapped_up_at, timeline_id, transcript, ai_suggestion, twenty_id, created_at";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Out,
    In,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::Out => "out",
            Direction::In => "in",
        }
    }
}

/// Results a call can end with.
pub const RESULTS: [&str; 6] = [
    "answered",
    "no_answer",
    "busy",
    "declined",
    "failed",
    "missed",
];

#[derive(Debug, Clone, PartialEq)]
pub struct NewCall {
    pub studio: StudioId,
    pub person: Option<SalesPersonId>,
    pub rep: UserId,
    pub direction: Direction,
    pub source: CallSource,
    pub number_e164: String,
    pub provider: Option<String>,
    pub provider_call_id: Option<String>,
    pub started_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CallResult {
    /// One of [`RESULTS`].
    pub result: String,
    pub answered_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub duration_s: Option<i32>,
    pub talk_s: Option<i32>,
    pub provider_raw: Option<serde_json::Value>,
}

/// Start a call record. Moves the person's `last_call_at` forward.
pub async fn start(conn: &mut PgConnection, new: &NewCall) -> Result<SalesCallId, sqlx::Error> {
    let id: Uuid = sqlx::query_scalar(
        "insert into app.sales_calls (studio_id, person_id, rep_id, direction, source, number_e164, \
           provider, provider_call_id, started_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, $9) returning id",
    )
    .bind(new.studio.as_uuid())
    .bind(new.person.map(|p| p.as_uuid()))
    .bind(new.rep.as_uuid())
    .bind(new.direction.as_str())
    .bind(new.source.as_str())
    .bind(&new.number_e164)
    .bind(&new.provider)
    .bind(&new.provider_call_id)
    .bind(new.started_at)
    .fetch_one(&mut *conn)
    .await?;
    if let Some(person) = new.person {
        sqlx::query(
            "update app.sales_people set last_call_at = greatest(last_call_at, $2) where id = $1",
        )
        .bind(person.as_uuid())
        .bind(new.started_at)
        .execute(&mut *conn)
        .await?;
    }
    live::hint_user(conn, new.studio, new.rep, SalesTopic::Calls, Some(id)).await?;
    Ok(SalesCallId(id))
}

/// Record a call's outcome. Idempotent, and never moves a call backwards: an answered call
/// stays answered, times and lengths are only filled or extended (the provider's record may
/// arrive more than once, and late). `RowNotFound` when the call is not visible.
pub async fn finish(
    conn: &mut PgConnection,
    id: SalesCallId,
    result: &CallResult,
) -> Result<(), sqlx::Error> {
    if !RESULTS.contains(&result.result.as_str()) {
        return Err(sqlx::Error::Protocol(format!(
            "unknown call result {}",
            result.result
        )));
    }
    let row: Option<(Uuid, Option<Uuid>)> = sqlx::query_as(
        "update app.sales_calls set \
           result = case when result = 'answered' then result else $2 end, \
           answered_at = coalesce(answered_at, $3), \
           ended_at = coalesce(ended_at, $4), \
           duration_s = greatest(duration_s, $5), \
           talk_s = greatest(talk_s, $6), \
           provider_raw = coalesce($7, provider_raw) \
         where id = $1 returning studio_id, rep_id",
    )
    .bind(id.as_uuid())
    .bind(&result.result)
    .bind(result.answered_at)
    .bind(result.ended_at)
    .bind(result.duration_s)
    .bind(result.talk_s)
    .bind(&result.provider_raw)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((studio, rep)) = row else {
        return Err(sqlx::Error::RowNotFound);
    };
    let studio = StudioId(studio);
    if let Some(rep) = rep {
        live::hint_user(
            conn,
            studio,
            UserId(rep),
            SalesTopic::Calls,
            Some(id.as_uuid()),
        )
        .await?;
    }
    live::hint_all(conn, studio, SalesTopic::Calls, Some(id.as_uuid())).await
}

/// The call, when visible.
pub async fn get(conn: &mut PgConnection, id: SalesCallId) -> Result<Option<CallRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {CALL_COLS} from app.sales_calls where id = $1"
    ))
    .bind(id.as_uuid())
    .fetch_optional(conn)
    .await
}

/// Mark the call wrapped up by the timeline entry `timeline_id`. The first wrap-up wins.
pub async fn mark_wrapped_up(
    conn: &mut PgConnection,
    id: SalesCallId,
    timeline_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let n = sqlx::query(
        "update app.sales_calls set wrapped_up_at = coalesce(wrapped_up_at, $3), \
           timeline_id = coalesce(timeline_id, $2) where id = $1",
    )
    .bind(id.as_uuid())
    .bind(timeline_id)
    .bind(now)
    .execute(conn)
    .await?;
    if n.rows_affected() == 0 {
        return Err(sqlx::Error::RowNotFound);
    }
    Ok(())
}
