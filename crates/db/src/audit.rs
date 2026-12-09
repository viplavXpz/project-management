//! Append-only audit trail (`app.audit_events`).
//!
//! Entries are written inside the same transaction as the change they describe (use the
//! connection of `db::tx::with_user`), so a change and its audit entry commit or roll back
//! together. The studio comes from the RLS context; the instant comes from the injected clock
//! (ruling R8), hence `at`.
//!
//! An entry written while the AI helper applies a card line is marked `via_assistant`: the
//! column's default reads the transaction setting `app.via_assistant`, which `db::tx` sets for
//! such a request (`tx::run_via_assistant`), so no writer passes it.

use chrono::{DateTime, Utc};
use domain::ids::UserId;
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct AuditEntry {
    /// The acting user (the previewed user's id is never used: see `preview_of`).
    pub actor: Option<UserId>,
    /// The real Admin behind a preview session (ruling R6).
    pub preview_of: Option<UserId>,
    /// Dotted action key, e.g. `invitation.created`.
    pub action: &'static str,
    pub target_type: &'static str,
    pub target_id: Option<Uuid>,
    /// Structured detail. Must not contain secrets, codes or tokens.
    pub data: serde_json::Value,
    pub at: DateTime<Utc>,
}

/// Append `entry` in the studio of the connection's RLS context. Fails (no row) without a
/// context, so an entry can never land in another studio.
pub async fn record(conn: &mut PgConnection, entry: AuditEntry) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.audit_events \
         (studio_id, actor_user_id, preview_of, action, target_type, target_id, data, at) \
         values (app.current_studio_id(), $1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(entry.actor.map(|u| u.as_uuid()))
    .bind(entry.preview_of.map(|u| u.as_uuid()))
    .bind(entry.action)
    .bind(entry.target_type)
    .bind(entry.target_id)
    .bind(entry.data)
    .bind(entry.at)
    .execute(conn)
    .await?;
    Ok(())
}
