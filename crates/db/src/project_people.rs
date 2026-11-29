//! The client-side people of a project: who is on it, who is invited, and the client roles an
//! inviter may hand out. Studio and client audiences get separate rows: the client rows carry no
//! contact details and no invitation ids (ruling R21).

use chrono::{DateTime, Utc};
use domain::ids::{InvitationId, ProjectId, RoleId, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{AuditEntry, record};

/// Where someone stands on the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonStatus {
    Active,
    /// Invited, and the invitation is still valid.
    Invited,
    /// Invited, but the invitation ran out before they signed in.
    Expired,
    /// Invited, but the invitation was withdrawn.
    Withdrawn,
}

impl PersonStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            PersonStatus::Active => "active",
            PersonStatus::Invited => "invited",
            PersonStatus::Expired => "expired",
            PersonStatus::Withdrawn => "withdrawn",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioPersonRow {
    pub user_id: UserId,
    pub name: String,
    pub email: Option<String>,
    pub phone: Option<String>,
    pub role_id: RoleId,
    pub role_name: String,
    pub status: PersonStatus,
    /// The live (not accepted, not revoked) invitation, when there is one.
    pub invitation: Option<(InvitationId, DateTime<Utc>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientPersonRow {
    pub name: String,
    pub role_name: String,
    pub status: PersonStatus,
}

type Raw = (
    Uuid,
    String,
    Option<String>,
    Option<String>,
    Uuid,
    String,
    String,
    Option<Uuid>,
    Option<DateTime<Utc>>,
);

async fn raw_rows(conn: &mut PgConnection, project: ProjectId) -> Result<Vec<Raw>, sqlx::Error> {
    sqlx::query_as(
        "select u.id, u.display_name, u.email::text, u.phone, r.id, r.name, pm.status, i.id, i.expires_at \
         from app.project_members pm \
         join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id \
         join app.roles r on r.id = pm.role_id and r.studio_id = pm.studio_id \
         left join lateral ( \
             select i.id, i.expires_at from app.invitations i \
             where i.user_id = pm.user_id and i.project_id = pm.project_id \
               and i.accepted_at is null and i.revoked_at is null \
             order by i.created_at desc limit 1) i on true \
         where pm.project_id = $1 and pm.role_id is not null and pm.status <> 'removed' \
           and u.status <> 'deactivated' \
         order by pm.status, lower(u.display_name), u.id",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await
}

fn status_of(member: &str, invitation_expiry: Option<DateTime<Utc>>, now: DateTime<Utc>) -> PersonStatus {
    match (member, invitation_expiry) {
        ("active", _) => PersonStatus::Active,
        (_, Some(expires)) if expires > now => PersonStatus::Invited,
        (_, Some(_)) => PersonStatus::Expired,
        _ => PersonStatus::Withdrawn,
    }
}

pub async fn list_studio(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<Vec<StudioPersonRow>, sqlx::Error> {
    Ok(raw_rows(conn, project)
        .await?
        .into_iter()
        .map(|(user, name, email, phone, role, role_name, member, inv, expires)| {
            let status = status_of(&member, expires, now);
            StudioPersonRow {
                user_id: UserId(user),
                name,
                email,
                phone,
                role_id: RoleId(role),
                role_name,
                status,
                invitation: match (status, inv, expires) {
                    (PersonStatus::Active, ..) => None,
                    (_, Some(id), Some(at)) => Some((InvitationId(id), at)),
                    _ => None,
                },
            }
        })
        .collect())
}

/// The same people for a client inviter: names, roles and status only.
pub async fn list_client(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<Vec<ClientPersonRow>, sqlx::Error> {
    Ok(raw_rows(conn, project)
        .await?
        .into_iter()
        // A withdrawn invitation is the studio's business, not the client's.
        .filter(|row| status_of(&row.6, row.8, now) != PersonStatus::Withdrawn)
        .map(|(_, name, _, _, _, role_name, member, _, expires)| ClientPersonRow {
            name,
            role_name,
            status: status_of(&member, expires, now),
        })
        .collect())
}

/// The client-side roles, built-in first, with their capability keys.
pub async fn client_roles(
    conn: &mut PgConnection,
) -> Result<Vec<(RoleId, String, Vec<String>)>, sqlx::Error> {
    let rows: Vec<(Uuid, String, Vec<String>)> = sqlx::query_as(
        "select r.id, r.name, coalesce(array_agg(rc.cap_key order by rc.cap_key) filter (where rc.cap_key is not null), '{}') \
         from app.roles r left join app.role_capabilities rc on rc.role_id = r.id \
         where r.side = 'client' \
         group by r.id, r.name, r.is_builtin, r.builtin_key, r.created_at \
         order by not r.is_builtin, r.builtin_key, r.created_at, r.id",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, caps)| (RoleId(id), name, caps))
        .collect())
}

/// Take a client person off the project: they lose access at once, and a live invitation to it
/// is withdrawn. `false` when they are not a client-side person of this project.
pub async fn remove(
    conn: &mut PgConnection,
    project: ProjectId,
    user: UserId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let changed = sqlx::query(
        "update app.project_members set status = 'removed' \
         where project_id = $1 and user_id = $2 and role_id is not null and status <> 'removed'",
    )
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if changed == 0 {
        return Ok(false);
    }
    sqlx::query(
        "update app.invitations set revoked_at = $3 \
         where project_id = $1 and user_id = $2 and accepted_at is null and revoked_at is null",
    )
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "project_member.removed",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: serde_json::json!({ "user": user }),
            at: now,
        },
    )
    .await?;
    Ok(true)
}
