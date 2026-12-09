//! Transactions carrying the row-level-security user context.

use domain::ids::UserId;
use sqlx::{PgConnection, PgPool};

tokio::task_local! {
    /// Set by the preview middleware (layer 3 of read-only enforcement, Task 10).
    static READ_ONLY: bool;
}

/// Run `fut` with every [`with_user`] transaction inside it opened `READ ONLY`.
///
/// Used for the whole of a preview request, so that even a handler that forgot its own checks
/// cannot write: Postgres itself refuses (SQLSTATE `25006`). The flag is task-local, so it
/// never leaks to other requests or to the pooled connection afterwards.
pub fn run_read_only<F: std::future::Future>(
    fut: F,
) -> impl std::future::Future<Output = F::Output> {
    READ_ONLY.scope(true, fut)
}

fn read_only_scope() -> bool {
    READ_ONLY.try_with(|v| *v).unwrap_or(false)
}

tokio::task_local! {
    /// Set for a request the AI helper replays for a confirmed card line.
    static VIA_ASSISTANT: bool;
}

/// Run `fut` with every transaction given a user context inside it ([`set_local_user`]) marked
/// `app.via_assistant = 'on'`, so each audit entry it writes is marked "via the helper"
/// (`audit_events.via_assistant`, whose default reads the setting: `db::audit::record` and the
/// definer functions that write entries themselves alike). Task-local, like [`run_read_only`].
pub fn run_via_assistant<F: std::future::Future>(
    fut: F,
) -> impl std::future::Future<Output = F::Output> {
    VIA_ASSISTANT.scope(true, fut)
}

fn via_assistant_scope() -> bool {
    VIA_ASSISTANT.try_with(|v| *v).unwrap_or(false)
}

/// Run `f` inside a transaction whose RLS context is `user_id`.
///
/// The context is set with `set_config('app.user_id', …, true)`, i.e. transaction-local: it
/// disappears at commit or rollback, so a pooled connection never carries a previous user's
/// context into its next use. The transaction commits when `f` returns `Ok` and rolls back when
/// it returns `Err`. Inside [`run_read_only`] the transaction is `READ ONLY`.
///
/// Every row a user cannot see is simply absent inside `f` (callers map "no row" to 404).
pub async fn with_user<T, E, F>(pool: &PgPool, user_id: UserId, f: F) -> Result<T, E>
where
    F: AsyncFnOnce(&mut PgConnection) -> Result<T, E>,
    E: From<sqlx::Error>,
{
    run(pool, user_id, read_only_scope(), f).await
}

/// [`with_user`] that is always `READ ONLY`, regardless of [`run_read_only`].
pub async fn with_user_read_only<T, E, F>(pool: &PgPool, user_id: UserId, f: F) -> Result<T, E>
where
    F: AsyncFnOnce(&mut PgConnection) -> Result<T, E>,
    E: From<sqlx::Error>,
{
    run(pool, user_id, true, f).await
}

async fn run<T, E, F>(pool: &PgPool, user_id: UserId, read_only: bool, f: F) -> Result<T, E>
where
    F: AsyncFnOnce(&mut PgConnection) -> Result<T, E>,
    E: From<sqlx::Error>,
{
    let mut tx = pool.begin().await?;
    if read_only {
        // Must precede every other statement of the transaction.
        sqlx::query("set transaction read only")
            .execute(&mut *tx)
            .await?;
    }
    set_local_user(&mut tx, user_id).await?;
    match f(&mut tx).await {
        Ok(value) => {
            tx.commit().await?;
            Ok(value)
        }
        Err(err) => {
            // Rollback failure is not more useful to the caller than the original error; the
            // connection is discarded by sqlx if the rollback cannot complete.
            let _ = tx.rollback().await;
            Err(err)
        }
    }
}

/// Set the transaction-local RLS context on a connection that is already inside a transaction.
///
/// Outside a transaction the setting would only last for the single implicit statement, so
/// prefer [`with_user`]; this exists for callers that must manage the transaction themselves.
/// Inside [`run_via_assistant`] it also marks the transaction `app.via_assistant`.
pub async fn set_local_user(conn: &mut PgConnection, user_id: UserId) -> Result<(), sqlx::Error> {
    if via_assistant_scope() {
        sqlx::query(
            "select set_config('app.user_id', $1, true), set_config('app.via_assistant', 'on', true)",
        )
        .bind(user_id.to_string())
        .execute(conn)
        .await?;
        return Ok(());
    }
    sqlx::query("select set_config('app.user_id', $1, true)")
        .bind(user_id.to_string())
        .execute(conn)
        .await?;
    Ok(())
}
