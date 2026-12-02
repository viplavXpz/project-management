//! Runtime (`xp_app`) connection pool construction.

use std::time::Duration;

use sqlx::Executor;
use sqlx::postgres::PgPoolOptions;

/// Server-side limits for every runtime connection: a runaway statement is cancelled, and a
/// transaction left open (say, by a stuck request) is ended, so neither can hold locks or a
/// pool slot for long. Both stay below the API's whole-request timeout (30 s by default).
///
/// They are set per connection rather than with `ALTER ROLE xp_app SET ...`: the schema owner
/// that runs migrations has no CREATEROLE, and the migrations themselves must not be limited.
pub const SESSION_SETTINGS: &str =
    "SET statement_timeout = '20s'; SET idle_in_transaction_session_timeout = '30s'";

/// Whether a connection being returned to a pool is outside any transaction, as the server
/// sees it. Sent as a simple query (one protocol message), whose implicit transaction starts at
/// the statement's own start: `now()` and `statement_timestamp()` are then the same instant,
/// while inside a transaction left open they differ. A connection in a failed transaction
/// answers with an error.
///
/// Needed because a request future dropped mid-`BEGIN` (a client gone, the request timeout)
/// leaves the server in a transaction that sqlx does not know about (its rollback-on-drop
/// only covers a transaction whose `BEGIN` completed), so nothing rolls it back (STUDIO-1).
pub async fn is_idle(conn: &mut sqlx::PgConnection) -> Result<bool, sqlx::Error> {
    use sqlx::Row;
    // A plain `&str` with no arguments runs as a simple query; a prepared statement would not
    // do (with Parse, Bind and Execute each restamping `statement_timestamp()`).
    let row = conn
        .fetch_one("select (now() = statement_timestamp())::text")
        .await?;
    Ok(row.try_get::<String, _>(0)? == "true")
}

/// The `after_release` check of every runtime pool: a connection still inside a transaction (or
/// whose state cannot be read) is closed instead of returned to the pool, so a stuck transaction
/// never outlives its request and the server's `idle_in_transaction_session_timeout` is never
/// postponed by pool traffic (STUDIO-1). Returns whether the connection may be reused.
pub async fn release_check(conn: &mut sqlx::PgConnection) -> bool {
    match is_idle(conn).await {
        Ok(true) => true,
        Ok(false) => {
            tracing::warn!("pool: a connection came back inside a transaction; closing it");
            false
        }
        Err(e) => {
            tracing::warn!(error = %e, "pool: a connection came back unusable; closing it");
            false
        }
    }
}

/// Pool options for the runtime `xp_app` pool.
///
/// Every new connection gets [`SESSION_SETTINGS`]. When a connection is returned to the pool,
/// [`release_check`] closes it if it is still inside a transaction (a request cancelled
/// mid-transaction, STUDIO-1); otherwise it runs `RESET app.user_id`, so even a session-level
/// setting (which `db::tx::with_user` never makes; its setting is transaction-local) can never
/// carry one request's RLS context into the next. A connection whose reset fails is closed
/// instead of being reused.
pub fn app_pool_options(max_connections: u32) -> PgPoolOptions {
    PgPoolOptions::new()
        .max_connections(max_connections)
        // A request waits at most this long for a free connection, then fails with a 5xx.
        .acquire_timeout(Duration::from_secs(10))
        .after_connect(|conn, _meta| {
            Box::pin(async move {
                conn.execute(SESSION_SETTINGS).await?;
                Ok(())
            })
        })
        .after_release(|conn, _meta| {
            Box::pin(async move {
                if !release_check(conn).await {
                    return Ok(false);
                }
                Ok(conn.execute("RESET app.user_id").await.is_ok())
            })
        })
}

/// Pool options for the other runtime roles (`xp_worker`, `xp_notifier`, `xp_ops`): the same
/// release guard as [`app_pool_options`], so a connection that comes back inside a transaction is
/// closed rather than reused (STUDIO-1 on every pool). No session settings: a worker job may
/// legitimately run a statement longer than the request path's 20 s, and these roles keep their
/// own server-side limits.
pub fn guarded_pool_options(max_connections: u32, acquire_timeout: Duration) -> PgPoolOptions {
    PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(acquire_timeout)
        .after_release(|conn, _meta| Box::pin(async move { Ok(release_check(conn).await) }))
}
