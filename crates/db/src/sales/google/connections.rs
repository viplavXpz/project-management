//! A rep's Google connection (`app.sales_google_connections`). Tokens arrive and leave sealed;
//! this module never sees them in clear.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

/// One connection row. `Debug` hides the sealed tokens.
#[derive(Clone, PartialEq, sqlx::FromRow)]
pub struct ConnectionRow {
    pub user_id: Uuid,
    pub studio_id: Uuid,
    pub email: String,
    pub scopes: Vec<String>,
    pub refresh_token_enc: Vec<u8>,
    pub access_token_enc: Option<Vec<u8>>,
    pub access_expires_at: Option<DateTime<Utc>>,
    pub history_id: Option<String>,
    pub state: String,
    pub last_error: Option<String>,
    pub connected_at: DateTime<Utc>,
    pub checked_at: Option<DateTime<Utc>>,
}

impl std::fmt::Debug for ConnectionRow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectionRow")
            .field("user_id", &self.user_id)
            .field("email", &self.email)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl ConnectionRow {
    pub fn is_connected(&self) -> bool {
        self.state == STATE_CONNECTED
    }
}

pub const STATE_CONNECTED: &str = "connected";
pub const STATE_NEEDS_RECONNECT: &str = "needs_reconnect";

const COLS: &str = "user_id, studio_id, email, scopes, refresh_token_enc, access_token_enc, \
     access_expires_at, history_id, state, last_error, connected_at, checked_at";

/// What a successful consent stores.
pub struct NewConnection<'a> {
    pub studio: StudioId,
    pub user: UserId,
    pub email: &'a str,
    pub scopes: &'a [String],
    pub refresh_token_enc: &'a [u8],
    pub access_token_enc: &'a [u8],
    pub access_expires_at: DateTime<Utc>,
    pub history_id: Option<&'a str>,
    pub now: DateTime<Utc>,
}

/// The user's connection, or `None` (not connected, or not the context's to see).
pub async fn get(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Option<ConnectionRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_google_connections where user_id = $1"
    ))
    .bind(user.as_uuid())
    .fetch_optional(conn)
    .await
}

/// Store a fresh connection (replacing an older one of the same user): state `connected`.
pub async fn upsert(conn: &mut PgConnection, c: &NewConnection<'_>) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.sales_google_connections \
           (user_id, studio_id, email, scopes, refresh_token_enc, access_token_enc, \
            access_expires_at, history_id, state, last_error, connected_at, checked_at) \
         values ($1, $2, $3, $4, $5, $6, $7, $8, 'connected', null, $9, null) \
         on conflict (user_id) do update set \
           email = excluded.email, scopes = excluded.scopes, \
           refresh_token_enc = excluded.refresh_token_enc, \
           access_token_enc = excluded.access_token_enc, \
           access_expires_at = excluded.access_expires_at, \
           history_id = excluded.history_id, state = 'connected', last_error = null, \
           connected_at = excluded.connected_at, checked_at = null",
    )
    .bind(c.user.as_uuid())
    .bind(c.studio.as_uuid())
    .bind(c.email)
    .bind(c.scopes)
    .bind(c.refresh_token_enc)
    .bind(c.access_token_enc)
    .bind(c.access_expires_at)
    .bind(c.history_id)
    .bind(c.now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Keep a refreshed access token.
pub async fn set_access(
    conn: &mut PgConnection,
    user: UserId,
    access_token_enc: &[u8],
    expires_at: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_google_connections set access_token_enc = $2, access_expires_at = $3 \
         where user_id = $1",
    )
    .bind(user.as_uuid())
    .bind(access_token_enc)
    .bind(expires_at)
    .execute(conn)
    .await?;
    Ok(())
}

/// Google no longer accepts the grant: the rep must connect again. The access token is dropped;
/// `reason` is a fixed category, never a provider message.
pub async fn mark_needs_reconnect(
    conn: &mut PgConnection,
    user: UserId,
    reason: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_google_connections set state = 'needs_reconnect', last_error = $2, \
           access_token_enc = null, access_expires_at = null, checked_at = $3 \
         where user_id = $1",
    )
    .bind(user.as_uuid())
    .bind(reason)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// After a mailbox check: the new history marker (when known) and the time of the check.
pub async fn set_checked(
    conn: &mut PgConnection,
    user: UserId,
    history_id: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.sales_google_connections \
         set history_id = coalesce($2, history_id), checked_at = $3, last_error = null \
         where user_id = $1",
    )
    .bind(user.as_uuid())
    .bind(history_id)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// Forget the connection. True when there was one.
pub async fn delete(conn: &mut PgConnection, user: UserId) -> Result<bool, sqlx::Error> {
    let n = sqlx::query("delete from app.sales_google_connections where user_id = $1")
        .bind(user.as_uuid())
        .execute(conn)
        .await?
        .rows_affected();
    Ok(n > 0)
}

/// The job that revokes a connection at Google and forgets it, once its user no longer uses
/// sales (payload `{ "user_id": … }`; queued when the sales role is taken).
pub const FORGET_JOB: &str = "google.forget";

/// Whether `user` may still have their mailbox read: active, and holding a sales grant with
/// `sales.use` (`app.sales_reps`). A deactivated person, or one whose sales role was taken, is
/// not: the grant was per-rep consent for sales work (design §8.5, review finding S4).
pub async fn uses_sales(conn: &mut PgConnection, user: UserId) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.sales_reps(app.sales_studio_id()) r where r.user_id = $1)",
    )
    .bind(user.as_uuid())
    .fetch_one(conn)
    .await
}

/// Reps of the context's studio whose connection is live and who still use sales (see
/// [`uses_sales`]): the mailbox check, system context.
pub async fn connected_users(conn: &mut PgConnection) -> Result<Vec<UserId>, sqlx::Error> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "select g.user_id from app.sales_google_connections g \
         where g.state = 'connected' \
           and g.user_id in (select r.user_id from app.sales_reps(app.sales_studio_id()) r) \
         order by g.checked_at nulls first, g.user_id",
    )
    .fetch_all(conn)
    .await?;
    Ok(ids.into_iter().map(UserId).collect())
}

/// The signed-in user's own portal address and display name (the connected Google account
/// must have the same address).
pub async fn me(conn: &mut PgConnection, user: UserId) -> Result<(String, String), sqlx::Error> {
    let row: (Option<String>, String) =
        sqlx::query_as("select email::text, display_name from app.users where id = $1")
            .bind(user.as_uuid())
            .fetch_one(conn)
            .await?;
    Ok((row.0.unwrap_or_default(), row.1))
}
