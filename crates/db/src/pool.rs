//! Runtime (`xp_app`) connection pool construction.

use sqlx::Executor;
use sqlx::postgres::PgPoolOptions;

/// Pool options for the runtime `xp_app` pool.
///
/// Every connection runs `RESET app.user_id` when it is returned to the pool, so even a
/// session-level setting (which `db::tx::with_user` never makes; its setting is
/// transaction-local) can never carry one request's RLS context into the next. A connection
/// whose reset fails is closed instead of being reused.
pub fn app_pool_options(max_connections: u32) -> PgPoolOptions {
    PgPoolOptions::new()
        .max_connections(max_connections)
        .after_release(|conn, _meta| {
            Box::pin(async move { Ok(conn.execute("RESET app.user_id").await.is_ok()) })
        })
}
