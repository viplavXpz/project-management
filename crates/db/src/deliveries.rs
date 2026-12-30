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

/// How long a delivery may stay `queued` before it counts as failed. The retries of one send
/// take at most a few minutes (two waits of at most 60 s and 240 s, plus the provider
/// timeouts); a row still queued after this was left behind by a process that stopped between
/// two attempts, and nothing will ever retry it (review O3-3).
pub const STALE_QUEUED_MINUTES: i32 = 15;

/// Of `ids`, the invitations whose most recent delivery failed, or is stuck in the queue
/// (visible ones only). An invitation by email goes by WhatsApp too when the person has a
/// phone: the email is the one that counts (they sign in with it), so a WhatsApp copy that
/// failed beside an email that went does not make it "Delivery failed".
pub async fn failed_invitations<'e>(
    ex: impl PgExecutor<'e>,
    ids: &[InvitationId],
) -> Result<HashSet<InvitationId>, sqlx::Error> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let ids: Vec<Uuid> = ids.iter().map(|i| i.as_uuid()).collect();
    let rows: Vec<(Uuid, bool)> = sqlx::query_as(
        "select distinct on (d.invitation_id) d.invitation_id,
                d.status = 'failed'
                or (d.status = 'queued' and d.updated_at < now() - make_interval(mins => $2))
         from app.message_deliveries d
         where d.invitation_id = any($1)
         order by d.invitation_id, d.channel = 'email' desc, d.id desc",
    )
    .bind(&ids)
    .bind(STALE_QUEUED_MINUTES)
    .fetch_all(ex)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|(_, failed)| *failed)
        .map(|(id, _)| InvitationId(id))
        .collect())
}
