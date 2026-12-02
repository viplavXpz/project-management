//! Server-side sessions (SECURITY DEFINER functions; `xp_app` has no table access).
//! Only SHA-256 hashes of session tokens are stored or passed here.

use chrono::{DateTime, Utc};
use domain::ids::{RoleId, StudioId, UserId};
use sqlx::PgExecutor;
use uuid::Uuid;

/// A session to create.
#[derive(Debug, Clone)]
pub struct NewSession<'a> {
    pub studio_id: StudioId,
    /// The signed-in user; for a preview session, the Admin (ruling R6).
    pub user_id: UserId,
    /// SHA-256 of the session token.
    pub token_hash: &'a [u8],
    pub now: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub user_agent: Option<&'a str>,
    /// The previewed user, for a preview session.
    pub preview_target: Option<UserId>,
}

/// Create a session for an active user of the studio (errors otherwise); returns its id.
pub async fn create<'e>(ex: impl PgExecutor<'e>, s: NewSession<'_>) -> Result<Uuid, sqlx::Error> {
    create_with_role(ex, s, None).await
}

/// A preview as a role: `s.preview_target` is the Admin themself and `role` the studio role the
/// app is read as (SPEC-6).
pub async fn create_with_role<'e>(
    ex: impl PgExecutor<'e>,
    s: NewSession<'_>,
    role: Option<RoleId>,
) -> Result<Uuid, sqlx::Error> {
    sqlx::query_scalar("select app.auth_create_session($1, $2, $3, $4, $5, $6, $7, $8)")
        .bind(s.studio_id.as_uuid())
        .bind(s.user_id.as_uuid())
        .bind(s.token_hash)
        .bind(s.now)
        .bind(s.expires_at)
        .bind(s.user_agent)
        .bind(s.preview_target.map(|u| u.as_uuid()))
        .bind(role.map(|r| r.as_uuid()))
        .fetch_one(ex)
        .await
}

/// An unexpired session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionRow {
    pub session_id: Uuid,
    pub studio_id: StudioId,
    /// The signed-in user; for a preview, the Admin.
    pub user_id: UserId,
    pub preview_target: Option<UserId>,
    /// A role preview: the studio role the Admin reads the app as.
    pub preview_role: Option<RoleId>,
    pub expires_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
}

type SessionTuple = (
    Uuid,
    Uuid,
    Uuid,
    Option<Uuid>,
    DateTime<Utc>,
    DateTime<Utc>,
    Option<Uuid>,
);

/// The session with this token hash that is unexpired at `now`.
pub async fn find<'e>(
    ex: impl PgExecutor<'e>,
    token_hash: &[u8],
    now: DateTime<Utc>,
) -> Result<Option<SessionRow>, sqlx::Error> {
    let row: Option<SessionTuple> = sqlx::query_as(
        "select session_id, studio_id, user_id, preview_target_id, expires_at, last_seen_at, preview_role_id \
         from app.auth_find_session($1, $2)",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(ex)
    .await?;
    Ok(row.map(
        |(session_id, studio, user, preview, expires_at, last_seen_at, role)| SessionRow {
            session_id,
            studio_id: StudioId(studio),
            user_id: UserId(user),
            preview_target: preview.map(UserId),
            preview_role: role.map(RoleId),
            expires_at,
            last_seen_at,
        },
    ))
}

/// Move `last_seen_at` (and the user's `last_active_at`) forward to `now`. Throttling is the
/// caller's job.
pub async fn touch<'e>(
    ex: impl PgExecutor<'e>,
    session_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("select app.auth_touch_session($1, $2)")
        .bind(session_id)
        .bind(now)
        .execute(ex)
        .await?;
    Ok(())
}

/// Delete the session with this token hash. Returns whether one existed.
pub async fn delete<'e>(ex: impl PgExecutor<'e>, token_hash: &[u8]) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.auth_delete_session($1)")
        .bind(token_hash)
        .fetch_one(ex)
        .await
}

/// Delete every session of `user` and every preview session targeting them, within the
/// context user's studio (needs `app.user_id`; see `db::tx::with_user`). Returns how many.
pub async fn revoke_for_user<'e>(
    ex: impl PgExecutor<'e>,
    user: UserId,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar("select app.revoke_user_sessions($1)")
        .bind(user.as_uuid())
        .fetch_one(ex)
        .await
}
