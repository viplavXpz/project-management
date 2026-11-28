//! Pre-login user lookups (SECURITY DEFINER functions; no RLS context needed).
//!
//! Identifiers passed here must already be normalised with
//! `domain::identifier::normalise_identifier`: the email match is case-insensitive (citext) but
//! the pending-invitation match is exact text.

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{InvitationId, ProjectId, RoleId, StudioId, UserId};
use domain::principal::Side;
use sqlx::PgExecutor;
use uuid::Uuid;

/// `app.users.status`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountStatus {
    Invited,
    Active,
    Deactivated,
}

impl AccountStatus {
    pub(crate) fn parse(s: &str) -> Option<Self> {
        match s {
            "invited" => Some(Self::Invited),
            "active" => Some(Self::Active),
            "deactivated" => Some(Self::Deactivated),
            _ => None,
        }
    }
}

pub(crate) fn parse_side(s: &str) -> Option<Side> {
    match s {
        "studio" => Some(Side::Studio),
        "client" => Some(Side::Client),
        _ => None,
    }
}

/// A user matched by identifier (any side, any status: the caller decides eligibility).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserLookup {
    pub user_id: UserId,
    pub side: Side,
    pub status: AccountStatus,
    pub is_freelancer: bool,
    pub access_ends_on: Option<NaiveDate>,
}

type LookupRow = (Uuid, String, String, bool, Option<NaiveDate>);

fn lookup_from_row(row: LookupRow) -> Option<UserLookup> {
    let (id, side, status, is_freelancer, access_ends_on) = row;
    Some(UserLookup {
        user_id: UserId(id),
        side: parse_side(&side)?,
        status: AccountStatus::parse(&status)?,
        is_freelancer,
        access_ends_on,
    })
}

/// The only studio (ruling R7); errors unless exactly one exists.
pub async fn single_studio_id<'e>(ex: impl PgExecutor<'e>) -> Result<StudioId, sqlx::Error> {
    let id: Uuid = sqlx::query_scalar("select app.auth_single_studio_id()")
        .fetch_one(ex)
        .await?;
    Ok(StudioId(id))
}

/// The user of `studio` whose email or phone equals the normalised `identifier`.
pub async fn find_by_identifier<'e>(
    ex: impl PgExecutor<'e>,
    studio: StudioId,
    identifier: &str,
) -> Result<Option<UserLookup>, sqlx::Error> {
    let row: Option<LookupRow> = sqlx::query_as(
        "select user_id, side, status, is_freelancer, access_ends_on \
         from app.auth_find_user_by_identifier($1, $2) limit 1",
    )
    .bind(studio.as_uuid())
    .bind(identifier)
    .fetch_optional(ex)
    .await?;
    Ok(row.and_then(lookup_from_row))
}

/// A pending (not accepted, not revoked, unexpired at `now`) invitation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingInvitation {
    pub invitation_id: InvitationId,
    pub side: Side,
    pub user_id: UserId,
    pub role_id: RoleId,
    pub project_id: Option<ProjectId>,
    pub expires_at: DateTime<Utc>,
}

type InvitationRow = (Uuid, String, Uuid, Uuid, Option<Uuid>, DateTime<Utc>);

/// Pending invitations of `studio` for the normalised `identifier` at `now`, oldest first.
pub async fn find_pending_invitations<'e>(
    ex: impl PgExecutor<'e>,
    studio: StudioId,
    identifier: &str,
    now: DateTime<Utc>,
) -> Result<Vec<PendingInvitation>, sqlx::Error> {
    let rows: Vec<InvitationRow> = sqlx::query_as(
        "select invitation_id, side, user_id, role_id, project_id, expires_at \
         from app.auth_find_pending_invitation($1, $2, $3)",
    )
    .bind(studio.as_uuid())
    .bind(identifier)
    .bind(now)
    .fetch_all(ex)
    .await?;
    Ok(rows
        .into_iter()
        .filter_map(|(id, side, user, role, project, expires_at)| {
            Some(PendingInvitation {
                invitation_id: InvitationId(id),
                side: parse_side(&side)?,
                user_id: UserId(user),
                role_id: RoleId(role),
                project_id: project.map(ProjectId),
                expires_at,
            })
        })
        .collect())
}

/// Accept a pending invitation at `now` (activates an invited user and the project
/// membership). Returns whether it was accepted. Call only after the invitee proved the
/// identifier.
pub async fn accept_invitation<'e>(
    ex: impl PgExecutor<'e>,
    invitation: InvitationId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.auth_accept_invitation($1, $2)")
        .bind(invitation.as_uuid())
        .bind(now)
        .fetch_one(ex)
        .await
}

/// The display name of a user visible in the connection's RLS context.
pub async fn display_name(
    conn: &mut sqlx::PgConnection,
    user: domain::ids::UserId,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar("select display_name from app.users where id = $1")
        .bind(user.as_uuid())
        .fetch_optional(conn)
        .await
}

/// The studio user bound to Google account `sub` (any side, any status; the caller decides).
pub async fn find_by_google_sub<'e>(
    ex: impl PgExecutor<'e>,
    studio: StudioId,
    sub: &str,
) -> Result<Option<UserLookup>, sqlx::Error> {
    let row: Option<LookupRow> = sqlx::query_as(
        "select user_id, side, status, is_freelancer, access_ends_on          from app.auth_find_user_by_google_sub($1, $2) limit 1",
    )
    .bind(studio.as_uuid())
    .bind(sub)
    .fetch_optional(ex)
    .await?;
    Ok(row.and_then(lookup_from_row))
}

/// Bind Google account `sub` to a studio-side, non-freelancer, non-deactivated user that has
/// none yet. Never overwrites an existing binding. Returns whether it bound.
pub async fn bind_google_sub<'e>(
    ex: impl PgExecutor<'e>,
    user: UserId,
    sub: &str,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.auth_bind_google_sub($1, $2)")
        .bind(user.as_uuid())
        .bind(sub)
        .fetch_one(ex)
        .await
}

/// Deactivate `user` at `now`: set `status = 'deactivated'` and `deactivated_at`, delete every
/// session of the user (and every preview of them) and write a `user.deactivated` audit event
/// by the context user.
///
/// `conn` must be inside `db::tx::with_user` for the acting user, so that RLS applies and the
/// session revocation (a context-bound definer function) knows the studio. The capability
/// check (`users.manage`) and the last-admin guard are the caller's (Task 9).
///
/// Returns whether the user was newly deactivated (`false` when already deactivated, not
/// visible to the acting user, or no user context is set). Sessions are revoked either way.
/// Time is the injected clock's (ruling R8), hence `now`.
pub async fn deactivate(
    conn: &mut sqlx::PgConnection,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let changed: Option<Uuid> = sqlx::query_scalar(
        "update app.users set status = 'deactivated', deactivated_at = $2          where id = $1 and status <> 'deactivated' returning id",
    )
    .bind(user.as_uuid())
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    crate::sessions::revoke_for_user(&mut *conn, user).await?;
    if changed.is_some() {
        sqlx::query(
            "insert into app.audit_events              (studio_id, actor_user_id, action, target_type, target_id, data, at)              select app.current_studio_id(), app.current_user_id(), 'user.deactivated', 'user', $1,                     '{}'::jsonb, $2",
        )
        .bind(user.as_uuid())
        .bind(now)
        .execute(&mut *conn)
        .await?;
    }
    Ok(changed.is_some())
}
