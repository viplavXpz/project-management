//! Transactions carrying the row-level-security user context.

use domain::ids::UserId;
use sqlx::{PgConnection, PgPool};

/// Run `f` inside a transaction whose RLS context is `user_id`.
///
/// The context is set with `set_config('app.user_id', …, true)`, i.e. transaction-local: it
/// disappears at commit or rollback, so a pooled connection never carries a previous user's
/// context into its next use. The transaction commits when `f` returns `Ok` and rolls back when
/// it returns `Err`.
///
/// Every row a user cannot see is simply absent inside `f` (callers map "no row" to 404).
pub async fn with_user<T, E, F>(pool: &PgPool, user_id: UserId, f: F) -> Result<T, E>
where
    F: AsyncFnOnce(&mut PgConnection) -> Result<T, E>,
    E: From<sqlx::Error>,
{
    let mut tx = pool.begin().await?;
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
pub async fn set_local_user(conn: &mut PgConnection, user_id: UserId) -> Result<(), sqlx::Error> {
    sqlx::query("select set_config('app.user_id', $1, true)")
        .bind(user_id.to_string())
        .execute(conn)
        .await?;
    Ok(())
}
