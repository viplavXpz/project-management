//! The outbox (D1): rows written in business transactions, claimed with `for update skip
//! locked` and a lease, processed once, marked done fenced by the lease token.

use chrono::{DateTime, Duration, Utc};
use domain::ids::{ProjectId, StudioId, UserId};
use domain::principal::Side;
use serde_json::Value;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

/// How long a claim holds a row before another notifier may take it.
pub const LEASE_SECS: i64 = 120;
/// After this many failed passes a row is given up (marked done with its error), so one bad
/// row can never block the queue.
pub const MAX_ATTEMPTS: i32 = 5;

/// One claimed outbox row.
#[derive(Debug, Clone)]
pub struct OutboxRow {
    pub id: Uuid,
    pub studio: StudioId,
    /// `audit | history | scan | alert | test | inbound`.
    pub source: String,
    pub source_id: Option<String>,
    /// The audit action, history kind, or scan/alert/test/inbound key.
    pub action: String,
    pub project: Option<ProjectId>,
    pub actor: Option<UserId>,
    /// History rows only.
    pub actor_side: Option<Side>,
    pub on_behalf: Option<Uuid>,
    pub subject_type: Option<String>,
    pub subject_id: Option<Uuid>,
    pub data: Value,
    pub at: DateTime<Utc>,
    pub dedupe_key: Option<String>,
    pub lease_token: Uuid,
    pub attempts: i32,
}

type Raw = (
    Uuid,
    Uuid,
    String,
    Option<String>,
    String,
    Option<Uuid>,
    Option<Uuid>,
    Option<String>,
    Option<Uuid>,
    Option<String>,
    Option<Uuid>,
    Value,
    DateTime<Utc>,
    Option<String>,
    Option<Uuid>,
    i32,
);

const COLUMNS: &str = "id, studio_id, source, source_id, action, project_id, actor_id, actor_side, \
     on_behalf_id, subject_type, subject_id, data, at, dedupe_key, lease_token, attempts";

fn row(r: Raw) -> OutboxRow {
    OutboxRow {
        id: r.0,
        studio: StudioId(r.1),
        source: r.2,
        source_id: r.3,
        action: r.4,
        project: r.5.map(ProjectId),
        actor: r.6.map(UserId),
        actor_side: r.7.as_deref().and_then(|s| match s {
            "client" => Some(Side::Client),
            "studio" => Some(Side::Studio),
            _ => None,
        }),
        on_behalf: r.8,
        subject_type: r.9,
        subject_id: r.10,
        data: r.11,
        at: r.12,
        dedupe_key: r.13,
        lease_token: r.14.unwrap_or_default(),
        attempts: r.15,
    }
}

/// Claim up to `limit` rows: pending ones and leased ones whose lease expired, oldest first.
/// Commits the lease before returning, so the caller processes outside this transaction.
pub async fn claim(
    db: &PgPool,
    now: DateTime<Utc>,
    limit: i64,
) -> Result<Vec<OutboxRow>, sqlx::Error> {
    let token = Uuid::now_v7();
    let rows: Vec<Raw> = sqlx::query_as(&format!(
        "update app.notify_outbox set status = 'leased', lease_token = $1, \
           lease_expires_at = $2 + make_interval(secs => $4), attempts = attempts + 1 \
         where id in (select id from app.notify_outbox \
                      where status = 'pending' or (status = 'leased' and lease_expires_at < $2) \
                      order by created_at, id limit $3 for update skip locked) \
         returning {COLUMNS}"
    ))
    .bind(token)
    .bind(now)
    .bind(limit)
    .bind(LEASE_SECS as f64)
    .fetch_all(db)
    .await?;
    let mut out: Vec<OutboxRow> = rows.into_iter().map(row).collect();
    out.sort_by_key(|r| r.id);
    Ok(out)
}

/// One row by id, whatever its state (S3 recomposes a failed WhatsApp send's email from it;
/// rows are kept 30 days). The lease token is empty.
pub async fn load(conn: &mut PgConnection, id: Uuid) -> Result<Option<OutboxRow>, sqlx::Error> {
    let r: Option<Raw> = sqlx::query_as(&format!(
        "select {COLUMNS} from app.notify_outbox where id = $1"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await?;
    Ok(r.map(row))
}

/// Lock the row in `conn`'s transaction if this claim still holds it (fencing).
pub async fn lock_if_mine(conn: &mut PgConnection, r: &OutboxRow) -> Result<bool, sqlx::Error> {
    let found: Option<Uuid> = sqlx::query_scalar(
        "select id from app.notify_outbox where id = $1 and status = 'leased' and lease_token = $2 \
         for update",
    )
    .bind(r.id)
    .bind(r.lease_token)
    .fetch_optional(conn)
    .await?;
    Ok(found.is_some())
}

/// Mark the row done in `conn`'s transaction, fenced by the lease token.
pub async fn mark_done_in(
    conn: &mut PgConnection,
    r: &OutboxRow,
    now: DateTime<Utc>,
    error: Option<&str>,
) -> Result<bool, sqlx::Error> {
    let n = sqlx::query(
        "update app.notify_outbox set status = 'done', lease_token = null, lease_expires_at = null, \
           done_at = $3, last_error = coalesce($4, last_error) \
         where id = $1 and status = 'leased' and lease_token = $2",
    )
    .bind(r.id)
    .bind(r.lease_token)
    .bind(now)
    .bind(error.map(|e| e.chars().take(2000).collect::<String>()))
    .execute(conn)
    .await?
    .rows_affected();
    Ok(n == 1)
}

/// [`mark_done_in`] on its own connection. `false` when the lease was lost.
pub async fn mark_done(
    db: &PgPool,
    r: &OutboxRow,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let mut conn = db.acquire().await?;
    mark_done_in(&mut conn, r, now, None).await
}

/// Processing failed: record the error and hand the row back (pending), or give it up after
/// [`MAX_ATTEMPTS`]. Fenced by the lease token.
pub async fn release_failed(
    db: &PgPool,
    r: &OutboxRow,
    now: DateTime<Utc>,
    error: &str,
) -> Result<(), sqlx::Error> {
    let error: String = error.chars().take(2000).collect();
    if r.attempts >= MAX_ATTEMPTS {
        tracing::error!(outbox = %r.id, action = %r.action, "giving up an outbox row: {error}");
        let mut conn = db.acquire().await?;
        mark_done_in(&mut conn, r, now, Some(&error)).await?;
        return Ok(());
    }
    sqlx::query(
        "update app.notify_outbox set status = 'pending', lease_token = null, lease_expires_at = null, \
           last_error = $3 \
         where id = $1 and status = 'leased' and lease_token = $2",
    )
    .bind(r.id)
    .bind(r.lease_token)
    .bind(error)
    .execute(db)
    .await?;
    Ok(())
}

/// When a claimed row's lease runs out.
pub fn lease_expiry(now: DateTime<Utc>) -> DateTime<Utc> {
    now + Duration::seconds(LEASE_SECS)
}
