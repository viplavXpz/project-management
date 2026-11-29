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

/// Pool options for the runtime `xp_app` pool.
///
/// Every new connection gets [`SESSION_SETTINGS`]. Every connection runs `RESET app.user_id`
/// when it is returned to the pool, so even a session-level setting (which `db::tx::with_user`
/// never makes; its setting is transaction-local) can never carry one request's RLS context
/// into the next. A connection whose reset fails is closed instead of being reused.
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
            Box::pin(async move { Ok(conn.execute("RESET app.user_id").await.is_ok()) })
        })
}
