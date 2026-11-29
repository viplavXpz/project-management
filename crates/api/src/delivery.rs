//! Sending a message off the request path with a delivery record and bounded retries
//! (review O-13).
//!
//! Each send gets an `app.message_deliveries` row (queued → sent / failed, attempts, the
//! provider's error code). A transient failure (network, throttling, 5xx) is retried up to
//! [`MAX_ATTEMPTS`] times in all, waiting `base`, then `4 × base`; a rejection is final. Nothing
//! here logs or stores the recipient or the message.

use std::future::Future;
use std::time::Duration;

use db::deliveries::{self, Purpose, Status};
use providers::{ProviderMessageId, Result as SendResult};
use sqlx::PgPool;
use uuid::Uuid;

use crate::ops;

/// Attempts per message, the first included.
pub const MAX_ATTEMPTS: u32 = 3;

/// Spawn the send as a tracked background task (shutdown waits for it, within its grace).
pub fn spawn<F, Fut>(db: PgPool, purpose: Purpose, channel: &'static str, base: Duration, send: F)
where
    F: FnMut() -> Fut + Send + 'static,
    Fut: Future<Output = SendResult<ProviderMessageId>> + Send,
{
    ops::background().spawn(async move {
        deliver(&db, purpose, channel, base, send).await;
    });
}

/// Send with retries and record each attempt. Returns the final status.
pub async fn deliver<F, Fut>(
    db: &PgPool,
    purpose: Purpose,
    channel: &'static str,
    base: Duration,
    mut send: F,
) -> Status
where
    F: FnMut() -> Fut,
    Fut: Future<Output = SendResult<ProviderMessageId>>,
{
    let what = match purpose {
        Purpose::SignInCode(_) => "sign-in code",
        Purpose::Invitation(_) => "invitation",
    };
    // A record that cannot be written must not stop the message itself.
    let id = match deliveries::start(db, purpose, channel).await {
        Ok(id) => Some(id),
        Err(e) => {
            tracing::warn!(channel, error = %e, "could not record a {what} delivery");
            None
        }
    };
    let mut delay = base;
    for attempt in 1..=MAX_ATTEMPTS {
        match send().await {
            Ok(message_id) => {
                record(db, id, Status::Sent, None, Some(&message_id.0)).await;
                if attempt > 1 {
                    tracing::info!(channel, attempt, "{what} delivered after a retry");
                }
                return Status::Sent;
            }
            Err(e) => {
                let last = attempt == MAX_ATTEMPTS || !e.is_transient();
                let status = if last { Status::Failed } else { Status::Queued };
                record(db, id, status, Some(&e.to_string()), None).await;
                if last {
                    tracing::warn!(channel, attempt, error = %e, "{what} delivery failed");
                    return Status::Failed;
                }
                tracing::info!(channel, attempt, error = %e, "{what} delivery failed; retrying");
                tokio::time::sleep(delay).await;
                delay *= 4;
            }
        }
    }
    Status::Failed
}

async fn record(
    db: &PgPool,
    id: Option<Uuid>,
    status: Status,
    error: Option<&str>,
    message_id: Option<&str>,
) {
    let Some(id) = id else { return };
    if let Err(e) = deliveries::attempt(db, id, status, error, message_id).await {
        tracing::warn!(error = %e, "could not record a delivery attempt");
    }
}
