//! Delivery records of outbound messages (`app.message_deliveries`, migration 0014).
//!
//! Writes go through SECURITY DEFINER functions (they run off the request path, often before
//! sign-in). Reads of invitation deliveries run under the caller's RLS context: only the
//! deliveries of invitations the caller can see are visible.

use std::collections::HashSet;

use domain::ids::{InvitationId, StudioId};
use sqlx::PgExecutor;
use uuid::Uuid;

/// What a message is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// A sign-in code, in this studio.
    SignInCode(StudioId),
    /// An invitation (its studio is the invitation's own).
    Invitation(InvitationId),
}

/// The state after one attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Not sent yet (a failed attempt that will be retried).
    Queued,
    Sent,
    /// Given up.
    Failed,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Queued => "queued",
            Status::Sent => "sent",
            Status::Failed => "failed",
        }
    }
}

/// Start recording one send; returns the delivery id.
pub async fn start<'e>(
    ex: impl PgExecutor<'e>,
    purpose: Purpose,
    channel: &str,
) -> Result<Uuid, sqlx::Error> {
    let (studio, name, invitation) = match purpose {
        Purpose::SignInCode(studio) => (Some(studio.0), "sign_in_code", None),
        Purpose::Invitation(id) => (None, "invitation", Some(id.as_uuid())),
    };
    sqlx::query_scalar("select app.delivery_start($1, $2, $3, $4)")
        .bind(studio)
        .bind(name)
        .bind(channel)
        .bind(invitation)
        .fetch_one(ex)
        .await
}

/// Record one attempt and the resulting status.
pub async fn attempt<'e>(
    ex: impl PgExecutor<'e>,
    id: Uuid,
    status: Status,
    error_code: Option<&str>,
    provider_message_id: Option<&str>,
) -> Result<(), sqlx::Error> {
    sqlx::query("select app.delivery_attempt($1, $2, $3, $4)")
        .bind(id)
        .bind(status.as_str())
        .bind(error_code)
        .bind(provider_message_id)
        .execute(ex)
        .await?;
    Ok(())
}

/// Of `ids`, the invitations whose most recent delivery failed (visible ones only).
pub async fn failed_invitations<'e>(
    ex: impl PgExecutor<'e>,
    ids: &[InvitationId],
) -> Result<HashSet<InvitationId>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let ids: Vec<Uuid> = ids.iter().map(|i| i.as_uuid()).collect();
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select distinct on (d.invitation_id) d.invitation_id, d.status
         from app.message_deliveries d
         where d.invitation_id = any($1)
         order by d.invitation_id, d.id desc",
    )
    .bind(&ids)
    .fetch_all(ex)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|(_, s)| s == "failed")
        .map(|(id, _)| InvitationId(id))
        .collect())
}
