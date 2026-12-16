//! The project's client contact (Plan 6 S2): one studio person the client sees as "Your contact",
//! with an Email button. (No WhatsApp: owner override of 1 Dec 2026.)
//!
//! - Clients read it only through `app.project_contact()`, which returns a name and an email and
//!   never an id. With no eligible contact named, it falls back to whoever started the project,
//!   then an Admin (UX review 11.1, migration 0102), so the client always sees a person.
//! - The studio reads and sets the id (`projects.contact_user_id`).

use domain::ids::{ProjectId, UserId};
use domain::principal::Principal;
use sqlx::PgConnection;
use uuid::Uuid;

/// What a client may see of the contact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactRow {
    pub name: String,
    pub email: Option<String>,
}

/// The studio person a client of the project sees (`app.project_contact`: the contact, else the
/// project's starter, else an Admin).
pub async fn for_client(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<ContactRow>, sqlx::Error> {
    let row: Option<(String, Option<String>)> =
        sqlx::query_as("select display_name, email from app.project_contact($1)")
            .bind(project.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(row.map(|(name, email)| ContactRow { name, email }))
}

/// The studio person each project the caller can see shows its client (the named contact, else
/// the project's starter, else an Admin: migration 0102), with the person's id: what decides
/// whether a client may read who recorded a decision (only the contact, whom it knows by name).
/// The id never leaves the API. One statement.
pub async fn recording_contacts(
    conn: &mut PgConnection,
    projects: &[ProjectId],
) -> Result<std::collections::HashMap<Uuid, (UserId, String)>, sqlx::Error> {
    let ids: Vec<Uuid> = projects.iter().map(|p| p.as_uuid()).collect();
    let rows: Vec<(Uuid, Uuid, String)> =
        sqlx::query_as("select project_id, user_id, display_name from app.project_contact_ids($1)")
            .bind(&ids)
            .fetch_all(conn)
            .await?;
    Ok(rows
        .into_iter()
        .map(|(p, u, name)| (p, (UserId(u), name)))
        .collect())
}

/// The studio's view of the current contact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioContact {
    pub user_id: UserId,
    pub name: String,
    /// The account is active (not deactivated).
    pub active: bool,
    /// Still allowed to be a contact (active, studio, not a freelancer, can post notes).
    pub eligible: bool,
}

pub async fn current(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<StudioContact>, sqlx::Error> {
    let row: Option<(Uuid, String, String, bool)> = sqlx::query_as(
        "select u.id, u.display_name, u.status, app.contact_eligible(u.id, u.studio_id) \
         from app.projects p join app.users u on u.id = p.contact_user_id and u.studio_id = p.studio_id \
         where p.id = $1",
    )
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(id, name, status, eligible)| StudioContact {
        user_id: UserId(id),
        name,
        active: status == "active",
        eligible,
    }))
}

/// Active, non-freelancer studio users who may post notes, by name.
pub async fn candidates(conn: &mut PgConnection) -> Result<Vec<(UserId, String)>, sqlx::Error> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select u.id, u.display_name from app.users u \
         where u.side = 'studio' and app.contact_eligible(u.id, u.studio_id) \
         order by u.display_name, u.id",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|(id, n)| (UserId(id), n)).collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetOutcome {
    Set { before: Option<UserId> },
    NotFound,
    NotEligible,
}

/// Set (or clear, with `None`) the contact. Locks the project row first. `eligible` is checked
/// on the chosen person's loaded principal (`domain::can` for `studio_note.post` on the project);
/// the database also insists on an active, non-freelancer studio user.
pub async fn set(
    conn: &mut PgConnection,
    project: ProjectId,
    to: Option<UserId>,
    clock: &dyn domain::clock::Clock,
    eligible: impl Fn(&Principal) -> bool,
) -> Result<SetOutcome, sqlx::Error> {
    let locked: Option<(Option<Uuid>, Uuid)> = sqlx::query_as(
        "select contact_user_id, studio_id from app.projects where id = $1 for update",
    )
    .bind(project.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((before, studio)) = locked else {
        return Ok(SetOutcome::NotFound);
    };
    if let Some(user) = to {
        let ok: bool = sqlx::query_scalar("select app.contact_eligible($1, $2)")
            .bind(user.as_uuid())
            .bind(studio)
            .fetch_one(&mut *conn)
            .await?;
        if !ok {
            return Ok(SetOutcome::NotEligible);
        }
        let principal = crate::principal_loader::load_principal(conn, user, clock).await?;
        if !principal.as_ref().is_some_and(&eligible) {
            return Ok(SetOutcome::NotEligible);
        }
    }
    sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
        .bind(project.as_uuid())
        .bind(to.map(|u| u.as_uuid()))
        .execute(conn)
        .await?;
    Ok(SetOutcome::Set {
        before: before.map(UserId),
    })
}

/// Active client members of the project whose accounts are active ("a client login").
pub async fn client_logins(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.project_members pm \
         join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id \
         where pm.project_id = $1 and pm.status = 'active' and u.side = 'client' and u.status = 'active'",
    )
    .bind(project.as_uuid())
    .fetch_one(conn)
    .await
}
