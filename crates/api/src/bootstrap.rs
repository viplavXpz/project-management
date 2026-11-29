//! First-run setup: the studio, its built-in roles and the first Admin.
//!
//! Run as the schema owner (`xp_migrator`) by the `bootstrap` command. Safe to repeat:
//!
//! - the studio and the six built-in roles are created once (re-seeding keeps edits);
//! - the first Admin is created only while the studio has no Admin at all, as an *invited*
//!   studio user holding the built-in Admin role. They become active when they first sign in
//!   with Google (the callback binds their Google account to this invitation);
//! - if that first Admin has still not signed in and the 7-day invitation has expired, running
//!   again issues a fresh one; otherwise nothing changes.
//!
//! This release serves exactly one studio; a database holding several is refused.

use chrono::{DateTime, Duration, Utc};
use db::roles::seed_builtin_roles;
use domain::identifier::{Identifier, normalise_identifier};
use domain::ids::StudioId;
use sqlx::PgPool;
use uuid::Uuid;

/// Take the lock that serialises concurrent bootstrap runs (any constant will do).
const LOCK_KEY: i64 = 0x7870_626f_6f74;

/// How long the first Admin's invitation lasts, as for every other invitation (spec §9).
fn invitation_ttl() -> Duration {
    Duration::days(7)
}

#[derive(Debug, Clone)]
pub struct BootstrapOptions<'a> {
    pub studio_name: &'a str,
    pub admin_email: &'a str,
    pub admin_name: &'a str,
    /// When set, the Admin's email must belong to this Google Workspace domain.
    pub workspace_domain: Option<&'a str>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The studio's first Admin was invited (and the studio and roles created if needed).
    Created { admin_user_id: Uuid },
    /// Everything was already in place; nothing changed.
    AlreadyBootstrapped,
    /// The first Admin had not signed in and their invitation had expired: a new one was issued.
    InvitationRefreshed,
}

#[derive(Debug, thiserror::Error)]
pub enum BootstrapError {
    #[error("that is not a valid email address")]
    InvalidEmail,
    #[error("the Admin's email is not in the Google Workspace domain")]
    NotInWorkspaceDomain,
    #[error("the database holds more than one studio; this release serves exactly one")]
    MultipleStudios,
    #[error("database error: {0}")]
    Db(#[from] sqlx::Error),
}

fn valid_email(raw: &str) -> Result<String, BootstrapError> {
    match normalise_identifier(raw, "IN") {
        Ok(Identifier::Email(e)) => Ok(e),
        _ => Err(BootstrapError::InvalidEmail),
    }
}

pub async fn run(
    pool: &PgPool,
    opts: &BootstrapOptions<'_>,
    now: DateTime<Utc>,
) -> Result<Outcome, BootstrapError> {
    let email = valid_email(opts.admin_email)?;
    // The setting may list several domains (comma-separated); the admin must be in one of them.
    if let Some(domains) = opts
        .workspace_domain
        .filter(|d| !auth::google::parse_domains(d).is_empty())
    {
        let listed = email
            .rsplit_once('@')
            .is_some_and(|(_, d)| auth::google::domain_listed(domains, d));
        if !listed {
            return Err(BootstrapError::NotInWorkspaceDomain);
        }
    }

    let mut tx = pool.begin().await?;
    sqlx::query("select pg_advisory_xact_lock($1)")
        .bind(LOCK_KEY)
        .execute(&mut *tx)
        .await?;

    let studios: Vec<Uuid> =
        sqlx::query_scalar("select id from app.studios order by created_at, id")
            .fetch_all(&mut *tx)
            .await?;
    let studio = match studios.as_slice() {
        [] => {
            sqlx::query_scalar("insert into app.studios (name) values ($1) returning id")
                .bind(opts.studio_name)
                .fetch_one(&mut *tx)
                .await?
        }
        [only] => *only,
        _ => return Err(BootstrapError::MultipleStudios),
    };

    let roles = seed_builtin_roles(&mut tx, StudioId(studio)).await?;
    let admin_role = roles.admin.as_uuid();

    // Is there already an Admin?
    let existing: Option<(Uuid, String)> = sqlx::query_as(
        "select u.id, u.status from app.users u \
         join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id \
         where u.studio_id = $1 and m.role_id = $2 \
         order by u.created_at, u.id limit 1",
    )
    .bind(studio)
    .bind(admin_role)
    .fetch_optional(&mut *tx)
    .await?;

    let outcome = match existing {
        None => {
            let user: Uuid = sqlx::query_scalar(
                "insert into app.users (studio_id, side, display_name, email, status) \
                 values ($1, 'studio', $2, $3, 'invited') returning id",
            )
            .bind(studio)
            .bind(opts.admin_name)
            .bind(&email)
            .fetch_one(&mut *tx)
            .await?;
            sqlx::query(
                "insert into app.studio_memberships \
                 (user_id, studio_id, role_id, is_freelancer, access_ends_on) \
                 values ($1, $2, $3, false, null)",
            )
            .bind(user)
            .bind(studio)
            .bind(admin_role)
            .execute(&mut *tx)
            .await?;
            invite(&mut tx, studio, user, admin_role, &email, now).await?;
            audit(&mut tx, studio, "bootstrap.first_admin_invited", user, now).await?;
            Outcome::Created {
                admin_user_id: user,
            }
        }
        Some((user, status)) if status == "invited" => {
            let live: bool = sqlx::query_scalar(
                "select exists (select 1 from app.invitations \
                 where user_id = $1 and accepted_at is null and revoked_at is null \
                   and expires_at > $2)",
            )
            .bind(user)
            .bind(now)
            .fetch_one(&mut *tx)
            .await?;
            if live {
                Outcome::AlreadyBootstrapped
            } else {
                // Only one pending invitation may exist per person: withdraw the stale one.
                sqlx::query(
                    "update app.invitations set revoked_at = $2 \
                     where user_id = $1 and accepted_at is null and revoked_at is null",
                )
                .bind(user)
                .bind(now)
                .execute(&mut *tx)
                .await?;
                // The invitation is addressed to the Admin's stored email, not a new argument.
                let stored: String =
                    sqlx::query_scalar("select email::text from app.users where id = $1")
                        .bind(user)
                        .fetch_one(&mut *tx)
                        .await?;
                invite(&mut tx, studio, user, admin_role, &stored, now).await?;
                audit(&mut tx, studio, "bootstrap.invitation_refreshed", user, now).await?;
                Outcome::InvitationRefreshed
            }
        }
        Some(_) => Outcome::AlreadyBootstrapped,
    };

    tx.commit().await?;
    Ok(outcome)
}

async fn invite(
    tx: &mut sqlx::PgConnection,
    studio: Uuid,
    user: Uuid,
    admin_role: Uuid,
    email: &str,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    // The first Admin has nobody to invite them, so they are their own inviter.
    sqlx::query(
        "insert into app.invitations \
         (studio_id, side, identifier, user_id, role_id, project_id, invited_by, expires_at) \
         values ($1, 'studio', $2, $3, $4, null, $3, $5)",
    )
    .bind(studio)
    .bind(email)
    .bind(user)
    .bind(admin_role)
    .bind(now + invitation_ttl())
    .execute(tx)
    .await?;
    Ok(())
}

async fn audit(
    tx: &mut sqlx::PgConnection,
    studio: Uuid,
    action: &str,
    user: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at) \
         values ($1, null, $2, 'user', $3, '{}'::jsonb, $4)",
    )
    .bind(studio)
    .bind(action)
    .bind(user)
    .bind(now)
    .execute(tx)
    .await?;
    Ok(())
}
