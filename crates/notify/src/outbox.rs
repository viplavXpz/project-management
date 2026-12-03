//! The outbox (D1): rows written in business transactions, claimed with `for update skip
//! locked` and a lease, processed once, marked done fenced by the lease token.

use chrono::{DateTime, Duration, Utc};
use domain::ids::{ProjectId, StudioId, UserId};
use domain::notify::undo;
use domain::principal::Side;
use serde_json::Value;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::alerts::{AdminAlert, AlertKind, raise_in};

/// How long a claim holds a row before another notifier may take it.
pub const LEASE_SECS: i64 = 120;
/// After this many failed passes a row is given up (marked done with its error), so one bad
/// row can never block the queue; Admins are told (`delivery_failing`, C-10).
pub const MAX_ATTEMPTS: i32 = 5;

/// The wait before a failed row is claimed again, after its `attempt`-th failure: 1 min,
/// 5 min, 30 min, 2 h (C-10: a failing row is not retried every tick).
pub fn retry_backoff(attempt: i32) -> Duration {
    Duration::minutes(match attempt {
        ..=1 => 1,
        2 => 5,
        3 => 30,
        _ => 120,
    })
}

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

/// The outbox rows that give work to someone or take it away ([`undo`]): they wait
/// [`undo::HOLD_SECS`] before anyone hears of them, so an Undo in that time tells nobody. A
/// change of a task's dates alone does not wait.
const CHANGES_ASSIGNEE: &str = "(action in ('comment.assigned', 'comments.handed_over', 'milestone.assigned', 'qc.requested', 'task.created') \
     or (action = 'task.updated' \
         and data #>> '{before,assignee}' is distinct from data #>> '{after,assignee}'))";

/// Whether a change of who does `row`'s thing concerns `user`: given (`true`) or taken.
fn step_for(action: &str, data: &Value, user: UserId) -> Option<bool> {
    let user = user.to_string();
    let is = |path: &str| data.pointer(path).and_then(Value::as_str) == Some(user.as_str());
    let (given, taken) = if action == "milestone.assigned" {
        (is("/to"), is("/from"))
    } else {
        (is("/after/assignee"), is("/before/assignee"))
    };
    match (given, taken) {
        (true, false) => Some(true),
        (false, true) => Some(false),
        _ => None,
    }
}

/// Whether the change of `row` for `user` was undone, or undoes one, within
/// [`undo::HOLD_SECS`]: then nobody is told of either.
pub async fn undone(
    conn: &mut PgConnection,
    row: &OutboxRow,
    user: UserId,
) -> Result<bool, sqlx::Error> {
    let Some(subject) = row.subject_id else {
        return Ok(false);
    };
    let rows: Vec<(Uuid, String, Value, DateTime<Utc>)> = sqlx::query_as(
        "select id, action, data, at from app.notify_outbox \
         where subject_id = $1 and studio_id = $2 and source = 'audit' \
           and action in ('comment.assigned', 'milestone.assigned', 'task.created', 'task.updated') \
           and at >= $3 and at <= $4 order by at, created_at, id",
    )
    .bind(subject)
    .bind(row.studio.as_uuid())
    .bind(row.at - Duration::minutes(undo::LOOK_BACK_MINUTES))
    .bind(row.at + Duration::seconds(undo::HOLD_SECS))
    .fetch_all(conn)
    .await?;
    let mut ids = Vec::with_capacity(rows.len());
    let mut steps = Vec::with_capacity(rows.len());
    for (id, action, data, at) in rows {
        if let Some(given) = step_for(&action, &data, user) {
            ids.push(id);
            steps.push(undo::Step { at, given });
        }
    }
    let stands = undo::standing(&steps);
    Ok(ids
        .iter()
        .position(|id| *id == row.id)
        .is_some_and(|i| !stands[i]))
}

/// The comments of a hand-over (`comments.handed_over`) that are still news: each judged by its
/// own `comment.assigned` rows, so a part that went there and back within [`undo::HOLD_SECS`] is
/// left out of both messages.
pub async fn standing_comments(
    conn: &mut PgConnection,
    row: &OutboxRow,
) -> Result<Vec<Uuid>, sqlx::Error> {
    let to = row
        .data
        .pointer("/after/assignee")
        .and_then(Value::as_str)
        .and_then(|s| Uuid::parse_str(s).ok());
    let Some(to) = to.map(UserId) else {
        return Ok(vec![]);
    };
    let comments = crate::facts::comments_of(row);
    let rows: Vec<(Uuid, Uuid, String, Value, DateTime<Utc>)> = sqlx::query_as(
        "select id, subject_id, action, data, at from app.notify_outbox \
         where subject_id = any($1) and studio_id = $2 and source = 'audit' \
           and action = 'comment.assigned' and at >= $3 and at <= $4 order by at, created_at, id",
    )
    .bind(&comments)
    .bind(row.studio.as_uuid())
    .bind(row.at - Duration::minutes(undo::LOOK_BACK_MINUTES))
    .bind(row.at + Duration::seconds(undo::HOLD_SECS))
    .fetch_all(conn)
    .await?;
    let mut out = Vec::with_capacity(comments.len());
    for comment in comments {
        let mut steps = Vec::new();
        // The last time it was given to `to` before this row, which is written after it.
        let mut own = None;
        for (id, _, action, data, at) in rows.iter().filter(|r| r.1 == comment) {
            if let Some(given) = step_for(action, data, to) {
                if given && *id < row.id {
                    own = Some(steps.len());
                }
                steps.push(undo::Step { at: *at, given });
            }
        }
        let stands = undo::standing(&steps);
        if own.is_none_or(|i| stands[i]) {
            out.push(comment);
        }
    }
    Ok(out)
}

/// Claim up to `limit` rows: pending ones and leased ones whose lease expired, oldest first.
/// Rows about who does what are claimed once they are [`undo::HOLD_SECS`] old.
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
                      where ((status = 'pending' and (retry_after is null or retry_after <= $2)) \
                             or (status = 'leased' and lease_expires_at < $2)) \
                        and not (at > $2 - make_interval(secs => $5) and {CHANGES_ASSIGNEE}) \
                      order by created_at, id limit $3 for update skip locked) \
         returning {COLUMNS}"
    ))
    .bind(token)
    .bind(now)
    .bind(limit)
    .bind(LEASE_SECS as f64)
    .bind(undo::HOLD_SECS as f64)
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

/// Processing failed: record the error and hand the row back (pending, retried after
/// [`retry_backoff`]), or give it up after [`MAX_ATTEMPTS`] and raise `delivery_failing`
/// (C-10). Fenced by the lease token.
pub async fn release_failed(
    db: &PgPool,
    r: &OutboxRow,
    now: DateTime<Utc>,
    error: &str,
) -> Result<(), sqlx::Error> {
    let error: String = error.chars().take(2000).collect();
    if r.attempts >= MAX_ATTEMPTS {
        tracing::error!(outbox = %r.id, action = %r.action, "giving up an outbox row: {error}");
        let mut tx = db.begin().await?;
        if mark_done_in(&mut tx, r, now, Some(&error)).await? {
            let day = now.with_timezone(&domain::clock::studio_tz()).date_naive();
            raise_in(
                &mut tx,
                Some(r.studio),
                &AdminAlert {
                    kind: AlertKind::DeliveryFailing,
                    dedupe_key: format!("delivery_failing:outbox:{day}"),
                    title: "Notifications could not be prepared".into(),
                    detail: format!(
                        "A change ({}) was given up after {MAX_ATTEMPTS} tries, so nobody was told about it. The notifier log has the error.",
                        r.action.chars().take(80).collect::<String>()
                    ),
                },
                now,
            )
            .await?;
        }
        tx.commit().await?;
        return Ok(());
    }
    sqlx::query(
        "update app.notify_outbox set status = 'pending', lease_token = null, lease_expires_at = null, \
           last_error = $3, retry_after = $4 \
         where id = $1 and status = 'leased' and lease_token = $2",
    )
    .bind(r.id)
    .bind(r.lease_token)
    .bind(error)
    .bind(now + retry_backoff(r.attempts))
    .execute(db)
    .await?;
    Ok(())
}

/// When a claimed row's lease runs out.
pub fn lease_expiry(now: DateTime<Utc>) -> DateTime<Utc> {
    now + Duration::seconds(LEASE_SECS)
}
