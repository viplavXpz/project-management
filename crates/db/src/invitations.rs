//! Invitations (studio users and client project members).
//!
//! Inviting creates the invitee's `users` row (status `invited`) with their role rows
//! (`studio_memberships`, or `client_users` + an `invited` `project_members` row) and an
//! `invitations` row, all in the caller's transaction together with the audit entry
//! (ruling R5). There is no token: the invitee accepts by completing a normal sign-in, which
//! matches the pending invitation by (studio, normalised identifier) and flips everything to
//! `active` through `app.auth_accept_invitation` (which also writes `invitation.accepted`).
//!
//! Every function expects a connection inside `db::tx::with_user` for the acting user, so RLS
//! applies. Capability checks are the caller's. Time is supplied by the caller (ruling R8).

use chrono::{DateTime, Duration, NaiveDate, Utc};
use domain::identifier::Identifier;
use domain::ids::{ClientCompanyId, InvitationId, ProjectId, RoleId, UserId};
use domain::principal::{ProjectScope, Side};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{AuditEntry, record};
use crate::users::parse_side;

/// An invitation is valid for 7 days from creation or the last resend.
pub fn ttl() -> Duration {
    Duration::days(7)
}

/// Who performs the change (for the audit entry).
#[derive(Debug, Clone, Copy)]
pub struct Actor {
    pub user: UserId,
    pub preview_of: Option<UserId>,
}

/// A role's side and, for studio roles, the projects it reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoleInfo {
    pub side: Side,
    pub scope: Option<ProjectScope>,
}

pub async fn role_info(
    conn: &mut PgConnection,
    role: RoleId,
) -> Result<Option<RoleInfo>, sqlx::Error> {
    let row: Option<(String, Option<String>)> =
        sqlx::query_as("select side, project_scope from app.roles where id = $1")
            .bind(role.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(row.and_then(|(side, scope)| {
        let scope = match scope.as_deref() {
            None => None,
            Some("all") => Some(ProjectScope::All),
            Some("assigned") => Some(ProjectScope::Assigned),
            Some(_) => return None,
        };
        Some(RoleInfo {
            side: parse_side(&side)?,
            scope,
        })
    }))
}

/// How the invitee is told to sign in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInKind {
    /// Studio staff: Google Workspace.
    Google,
    /// Clients and freelancers: a one-time code by email or WhatsApp.
    Code,
}

/// What the delivery step needs to (re)send an invitation: no secret, only who and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery {
    /// Normalised email or E.164 phone.
    pub identifier: String,
    pub kind: SignInKind,
    pub inviter_name: String,
    /// The invitee's name.
    pub invitee_name: String,
}

impl Delivery {
    pub fn is_email(&self) -> bool {
        self.identifier.contains('@')
    }
}

/// A created, refreshed or resent invitation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issued {
    pub id: InvitationId,
    pub expires_at: DateTime<Utc>,
    pub delivery: Delivery,
}

fn identifier_text(i: &Identifier) -> &str {
    match i {
        Identifier::Email(s) | Identifier::Phone(s) => s,
    }
}

fn contact(i: &Identifier) -> (Option<&str>, Option<&str>) {
    match i {
        Identifier::Email(s) => (Some(s), None),
        Identifier::Phone(s) => (None, Some(s)),
    }
}

/// `(id, side, status)` of the studio user whose email or phone equals the identifier.
async fn find_user(
    conn: &mut PgConnection,
    identifier: &str,
) -> Result<Option<(Uuid, String, String)>, sqlx::Error> {
    // Through a definer function: a client lead must resolve (and conceal) existing accounts
    // exactly like anyone else, although client contexts cannot read other people's rows.
    sqlx::query_as("select id, side, status from app.invite_find_user($1)")
        .bind(identifier)
        .fetch_optional(conn)
        .await
}

async fn insert_user(
    conn: &mut PgConnection,
    side: &str,
    display_name: &str,
    identifier: &Identifier,
) -> Result<Option<Uuid>, sqlx::Error> {
    let (email, phone) = contact(identifier);
    // `on conflict do nothing`: a concurrent invite of the same identifier is not an error (and
    // never aborts the transaction); the caller then finds the other request's user.
    sqlx::query_scalar("select app.invite_insert_user($1, $2, $3, $4)")
        .bind(side)
        .bind(display_name)
        .bind(email)
        .bind(phone)
        .fetch_one(conn)
        .await
}

enum Resolved {
    /// Created by this request.
    New(Uuid),
    /// `(id, side, status)` of a user that already exists (possibly created a moment ago by a
    /// concurrent request).
    Existing(Uuid, String, String),
}

async fn resolve_user(
    conn: &mut PgConnection,
    side: &str,
    display_name: &str,
    identifier: &Identifier,
) -> Result<Option<Resolved>, sqlx::Error> {
    let text = identifier_text(identifier);
    if let Some((id, side, status)) = find_user(conn, text).await? {
        return Ok(Some(Resolved::Existing(id, side, status)));
    }
    if let Some(id) = insert_user(conn, side, display_name, identifier).await? {
        return Ok(Some(Resolved::New(id)));
    }
    // Lost a race: the winner has committed by now (the conflicting insert waited for it).
    Ok(find_user(conn, text)
        .await?
        .map(|(id, side, status)| Resolved::Existing(id, side, status)))
}

/// The not accepted, not revoked invitation of `user` for the given scope, if any (expired
/// ones included: they stay "pending" until superseded or revoked).
async fn pending_for(
    conn: &mut PgConnection,
    user: Uuid,
    project: Option<Uuid>,
) -> Result<Option<(Uuid, DateTime<Utc>)>, sqlx::Error> {
    sqlx::query_as(
        "select id, expires_at from app.invitations \
         where user_id = $1 and project_id is not distinct from $2 \
           and accepted_at is null and revoked_at is null \
         for update",
    )
    .bind(user)
    .bind(project)
    .fetch_optional(conn)
    .await
}

async fn supersede(
    conn: &mut PgConnection,
    invitation: Uuid,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query("update app.invitations set revoked_at = $2 where id = $1")
        .bind(invitation)
        .bind(now)
        .execute(conn)
        .await?;
    Ok(())
}

struct NewInvitation<'a> {
    side: &'a str,
    identifier: &'a str,
    user: Uuid,
    role: RoleId,
    project: Option<ProjectId>,
    invited_by: UserId,
}

async fn insert_invitation(
    conn: &mut PgConnection,
    inv: &NewInvitation<'_>,
    expires_at: DateTime<Utc>,
) -> Result<Option<Uuid>, sqlx::Error> {
    // The unique index admits one pending invitation per invitee and scope; losing a race for
    // it is `None`, not an error.
    sqlx::query_scalar(
        "insert into app.invitations \
         (studio_id, side, identifier, user_id, role_id, project_id, invited_by, expires_at) \
         values (app.current_studio_id(), $1, $2, $3, $4, $5, $6, $7) \
         on conflict do nothing returning id",
    )
    .bind(inv.side)
    .bind(inv.identifier)
    .bind(inv.user)
    .bind(inv.role.as_uuid())
    .bind(inv.project.map(|p| p.as_uuid()))
    .bind(inv.invited_by.as_uuid())
    .bind(expires_at)
    .fetch_optional(conn)
    .await
}

/// The delivery details of an invitation visible to the connection's user.
pub async fn delivery(
    conn: &mut PgConnection,
    invitation: InvitationId,
) -> Result<Option<Delivery>, sqlx::Error> {
    let row: Option<(String, String, bool, String, String)> = sqlx::query_as(
        "select i.identifier, i.side, coalesce(m.is_freelancer, false), inviter.display_name, \
                coalesce(invitee.display_name, '') \
         from app.invitations i \
         left join app.studio_memberships m on m.user_id = i.user_id \
         join app.users inviter on inviter.id = i.invited_by \
         left join app.users invitee on invitee.id = i.user_id \
         where i.id = $1",
    )
    .bind(invitation.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.map(
        |(identifier, side, is_freelancer, inviter_name, invitee_name)| Delivery {
            identifier,
            kind: if side == "studio" && !is_freelancer {
                SignInKind::Google
            } else {
                SignInKind::Code
            },
            inviter_name,
            invitee_name,
        },
    ))
}

async fn issued(
    conn: &mut PgConnection,
    id: Uuid,
    expires_at: DateTime<Utc>,
) -> Result<Option<Issued>, sqlx::Error> {
    let id = InvitationId(id);
    Ok(delivery(conn, id).await?.map(|delivery| Issued {
        id,
        expires_at,
        delivery,
    }))
}

// ---------------------------------------------------------------------------------------------
// Studio invitations
// ---------------------------------------------------------------------------------------------

pub struct StudioInvite<'a> {
    pub display_name: &'a str,
    pub identifier: &'a Identifier,
    pub role_id: RoleId,
    pub is_freelancer: bool,
    pub access_ends_on: Option<NaiveDate>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum StudioOutcome {
    Created(Issued),
    /// The identifier belongs to a user who is not just an invitee without a live invitation.
    AlreadyExists,
    /// A live (unexpired) studio invitation exists for the identifier.
    AlreadyInvited,
}

/// Invite a staff member or freelancer. An invitee whose earlier invitation was revoked or has
/// expired is re-invited on the same `users` row (the old invitation is superseded).
pub async fn create_studio(
    conn: &mut PgConnection,
    actor: Actor,
    inv: &StudioInvite<'_>,
    now: DateTime<Utc>,
) -> Result<StudioOutcome, sqlx::Error> {
    let identifier = identifier_text(inv.identifier);
    let resolved = resolve_user(conn, "studio", inv.display_name, inv.identifier).await?;
    let user = match resolved {
        None => return Ok(StudioOutcome::AlreadyExists),
        Some(Resolved::Existing(id, side, status)) => {
            let reusable = side == "studio"
                && status == "invited"
                && sqlx::query_scalar::<_, bool>(
                    "select exists (select 1 from app.studio_memberships where user_id = $1)",
                )
                .bind(id)
                .fetch_one(&mut *conn)
                .await?;
            if !reusable {
                return Ok(StudioOutcome::AlreadyExists);
            }
            if let Some((pending, expires_at)) = pending_for(conn, id, None).await? {
                if expires_at > now {
                    return Ok(StudioOutcome::AlreadyInvited);
                }
                supersede(conn, pending, now).await?;
            }
            sqlx::query("update app.users set display_name = $2 where id = $1")
                .bind(id)
                .bind(inv.display_name)
                .execute(&mut *conn)
                .await?;
            sqlx::query(
                "update app.studio_memberships \
                 set role_id = $2, is_freelancer = $3, access_ends_on = $4 where user_id = $1",
            )
            .bind(id)
            .bind(inv.role_id.as_uuid())
            .bind(inv.is_freelancer)
            .bind(inv.access_ends_on)
            .execute(&mut *conn)
            .await?;
            id
        }
        Some(Resolved::New(id)) => {
            sqlx::query(
                "insert into app.studio_memberships \
                 (user_id, studio_id, role_id, is_freelancer, access_ends_on) \
                 values ($1, app.current_studio_id(), $2, $3, $4)",
            )
            .bind(id)
            .bind(inv.role_id.as_uuid())
            .bind(inv.is_freelancer)
            .bind(inv.access_ends_on)
            .execute(&mut *conn)
            .await?;
            id
        }
    };

    let expires_at = now + ttl();
    let Some(id) = insert_invitation(
        conn,
        &NewInvitation {
            side: "studio",
            identifier,
            user,
            role: inv.role_id,
            project: None,
            invited_by: actor.user,
        },
        expires_at,
    )
    .await?
    else {
        return Ok(StudioOutcome::AlreadyInvited);
    };
    record(
        conn,
        AuditEntry {
            actor: Some(actor.user),
            preview_of: actor.preview_of,
            action: "invitation.created",
            target_type: "invitation",
            target_id: Some(id),
            data: json!({
                "side": "studio",
                "role_id": inv.role_id,
                "is_freelancer": inv.is_freelancer,
            }),
            at: now,
        },
    )
    .await?;
    match issued(conn, id, expires_at).await? {
        Some(issued) => Ok(StudioOutcome::Created(issued)),
        None => Err(sqlx::Error::RowNotFound),
    }
}

// ---------------------------------------------------------------------------------------------
// Client project invitations
// ---------------------------------------------------------------------------------------------

pub struct ProjectInvite<'a> {
    pub display_name: &'a str,
    pub identifier: &'a Identifier,
    pub role_id: RoleId,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ProjectOutcome {
    Created(Issued),
    /// Nothing was written. A client-side inviter must not learn why, so the caller answers
    /// them exactly as for `Created` (R21a); a studio inviter is told the reason (review S-8).
    Concealed(Concealed),
}

/// Why a project invitation wrote nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Concealed {
    /// The identifier belongs to a studio user.
    IsStaff,
    /// The identifier belongs to a client user of another company.
    OtherCompany,
    /// The identifier belongs to a deactivated user.
    Deactivated,
    /// The person is already an active member of this project.
    AlreadyMember,
    /// The studio took the person off this project; only the studio may bring them back
    /// (review S-9).
    Removed,
    /// A concurrent request created the pending invitation first (it sends the message).
    LostRace,
}

/// Who is inviting: the studio may bring back someone it took off the project, a client-side
/// inviter may not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviterSide {
    Studio,
    Client,
}

/// The company that owns `project`, if the project is visible to the connection's user. Held
/// until the transaction ends, so the project cannot move to another company while a person is
/// being invited into this one.
pub async fn project_company(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<ClientCompanyId>, sqlx::Error> {
    let id: Option<Uuid> = sqlx::query_scalar("select app.hold_project_company($1)")
        .bind(project.as_uuid())
        .fetch_one(conn)
        .await?;
    Ok(id.map(ClientCompanyId))
}

/// Invite a client user to `project` (of `company`) with a client-side role.
///
/// A new identifier gets a new client user of the project's company. An existing active or
/// invited client user of the SAME company gets (or keeps) an `invited` membership of this
/// project and a fresh invitation (any live one for this project is superseded); a person the
/// studio took off the project comes back only when the studio invites them. Anything else is
/// [`ProjectOutcome::Concealed`] with the reason, and writes nothing.
pub async fn create_project(
    conn: &mut PgConnection,
    actor: Actor,
    inviter: InviterSide,
    project: ProjectId,
    company: ClientCompanyId,
    inv: &ProjectInvite<'_>,
    now: DateTime<Utc>,
) -> Result<ProjectOutcome, sqlx::Error> {
    use ProjectOutcome::Concealed as Hidden;
    let identifier = identifier_text(inv.identifier);
    let resolved = resolve_user(conn, "client", inv.display_name, inv.identifier).await?;
    let user = match resolved {
        None => return Ok(Hidden(Concealed::LostRace)),
        Some(Resolved::Existing(id, side, status)) => {
            if side != "client" {
                return Ok(Hidden(Concealed::IsStaff));
            }
            if status == "deactivated" {
                return Ok(Hidden(Concealed::Deactivated));
            }
            let same_company = sqlx::query_scalar::<_, bool>(
                "select exists (select 1 from app.client_users \
                 where user_id = $1 and client_company_id = $2)",
            )
            .bind(id)
            .bind(company.as_uuid())
            .fetch_one(&mut *conn)
            .await?;
            if !same_company {
                return Ok(Hidden(Concealed::OtherCompany));
            }
            let member: Option<String> = sqlx::query_scalar(
                "select status from app.project_members where project_id = $1 and user_id = $2 \
                 for update",
            )
            .bind(project.as_uuid())
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
            match member.as_deref() {
                Some("active") => return Ok(Hidden(Concealed::AlreadyMember)),
                Some("removed") if inviter == InviterSide::Client => {
                    return Ok(Hidden(Concealed::Removed));
                }
                _ => {}
            }
            // Upsert: an `invited` (or, for the studio, `removed`) membership becomes `invited`
            // with this role; an active member is left alone.
            if !insert_member(conn, project, id, inv.role_id).await? {
                return Ok(Hidden(Concealed::AlreadyMember));
            }
            if let Some((pending, _)) = pending_for(conn, id, Some(project.as_uuid())).await? {
                supersede(conn, pending, now).await?;
            }
            id
        }
        Some(Resolved::New(id)) => {
            sqlx::query(
                "insert into app.client_users (user_id, studio_id, client_company_id) \
                 values ($1, app.current_studio_id(), $2)",
            )
            .bind(id)
            .bind(company.as_uuid())
            .execute(&mut *conn)
            .await?;
            insert_member(conn, project, id, inv.role_id).await?;
            id
        }
    };

    let expires_at = now + ttl();
    let Some(id) = insert_invitation(
        conn,
        &NewInvitation {
            side: "client",
            identifier,
            user,
            role: inv.role_id,
            project: Some(project),
            invited_by: actor.user,
        },
        expires_at,
    )
    .await?
    else {
        return Ok(Hidden(Concealed::LostRace));
    };
    record(
        conn,
        AuditEntry {
            actor: Some(actor.user),
            preview_of: actor.preview_of,
            action: "invitation.created",
            target_type: "invitation",
            target_id: Some(id),
            data: json!({
                "side": "client",
                "project_id": project,
                "role_id": inv.role_id,
            }),
            at: now,
        },
    )
    .await?;
    match issued(conn, id, expires_at).await? {
        Some(issued) => Ok(ProjectOutcome::Created(issued)),
        None => Err(sqlx::Error::RowNotFound),
    }
}

/// Make `user` an `invited` member of `project` with `role`, unless they are already an
/// active member. Returns whether the membership is now `invited`.
async fn insert_member(
    conn: &mut PgConnection,
    project: ProjectId,
    user: Uuid,
    role: RoleId,
) -> Result<bool, sqlx::Error> {
    let written: Option<String> = sqlx::query_scalar(
        "insert into app.project_members as pm (project_id, user_id, studio_id, role_id, status)          values ($1, $2, app.current_studio_id(), $3, 'invited')          on conflict (project_id, user_id)          do update set status = 'invited', role_id = excluded.role_id          where pm.status <> 'active'          returning pm.status",
    )
    .bind(project.as_uuid())
    .bind(user)
    .bind(role.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(written.is_some())
}

// ---------------------------------------------------------------------------------------------
// Revoke and resend
// ---------------------------------------------------------------------------------------------

/// A not accepted, not revoked invitation (expired ones included) the connection's user can see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Managed {
    pub id: InvitationId,
    pub side: Side,
    pub project_id: Option<ProjectId>,
    /// The role accepting it gives.
    pub role_id: RoleId,
}

/// Who a pending invitation is for (`None` when the caller cannot see it).
pub async fn invitee_of(
    conn: &mut PgConnection,
    id: InvitationId,
) -> Result<Option<UserId>, sqlx::Error> {
    let user: Option<Uuid> =
        sqlx::query_scalar("select user_id from app.invitations where id = $1")
            .bind(id.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(user.map(UserId))
}

/// The project of a pending invitation (`None` for a studio invitation or an unknown one),
/// without locking anything: the caller locks the project first, then [`find_pending`].
pub async fn pending_project(
    conn: &mut PgConnection,
    id: InvitationId,
) -> Result<Option<ProjectId>, sqlx::Error> {
    let project: Option<Option<Uuid>> = sqlx::query_scalar(
        "select project_id from app.invitations \
         where id = $1 and accepted_at is null and revoked_at is null",
    )
    .bind(id.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(project.flatten().map(ProjectId))
}

/// Lock the pending invitation `id`. Project invitations are returned only for projects the
/// user can see (RLS membership backstop); the capability check is the caller's.
pub async fn find_pending(
    conn: &mut PgConnection,
    id: InvitationId,
) -> Result<Option<Managed>, sqlx::Error> {
    let row: Option<(Uuid, String, Option<Uuid>, Uuid)> = sqlx::query_as(
        "select i.id, i.side, i.project_id, i.role_id from app.invitations i \
         where i.id = $1 and i.accepted_at is null and i.revoked_at is null \
           and (i.project_id is null or i.project_id in (select app.visible_project_ids())) \
         for update",
    )
    .bind(id.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.and_then(|(id, side, project, role)| {
        Some(Managed {
            id: InvitationId(id),
            side: parse_side(&side)?,
            project_id: project.map(ProjectId),
            role_id: RoleId(role),
        })
    }))
}

/// The client invitations of `project` nobody has accepted yet (expired ones included), oldest
/// first: the people a message about the project does not reach.
pub async fn unaccepted(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<(Managed, String)>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "select i.id, i.role_id, u.display_name from app.invitations i \
         join app.users u on u.id = i.user_id and u.status <> 'deactivated' \
         join app.project_members pm on pm.project_id = i.project_id and pm.user_id = i.user_id \
              and pm.status = 'invited' \
         where i.project_id = $1 and i.side = 'client' \
           and i.accepted_at is null and i.revoked_at is null \
         order by i.created_at, i.id for update of i",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, role, name)| {
            (
                Managed {
                    id: InvitationId(id),
                    side: Side::Client,
                    project_id: Some(project),
                    role_id: RoleId(role),
                },
                name,
            )
        })
        .collect())
}

/// The built-in "Client lead" role (who can confirm the plan): the role of a project's first
/// client person unless the studio says otherwise.
pub async fn client_lead_role(conn: &mut PgConnection) -> Result<Option<RoleId>, sqlx::Error> {
    let id: Option<Uuid> = sqlx::query_scalar(
        "select id from app.roles where studio_id = app.current_studio_id() \
           and builtin_key = 'client_lead'",
    )
    .fetch_optional(conn)
    .await?;
    Ok(id.map(RoleId))
}

/// Revoke: the invitation is ignored at sign-in from now on.
pub async fn revoke(
    conn: &mut PgConnection,
    actor: Actor,
    inv: Managed,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    supersede(conn, inv.id.as_uuid(), now).await?;
    record(
        conn,
        AuditEntry {
            actor: Some(actor.user),
            preview_of: actor.preview_of,
            action: "invitation.revoked",
            target_type: "invitation",
            target_id: Some(inv.id.as_uuid()),
            data: json!({}),
            at: now,
        },
    )
    .await
}

/// Reset the expiry to `now + 7 days` and return what is needed to send the same message again.
pub async fn resend(
    conn: &mut PgConnection,
    actor: Actor,
    inv: Managed,
    now: DateTime<Utc>,
) -> Result<Issued, sqlx::Error> {
    let expires_at = now + ttl();
    sqlx::query("update app.invitations set expires_at = $2 where id = $1")
        .bind(inv.id.as_uuid())
        .bind(expires_at)
        .execute(&mut *conn)
        .await?;
    record(
        conn,
        AuditEntry {
            actor: Some(actor.user),
            preview_of: actor.preview_of,
            action: "invitation.resent",
            target_type: "invitation",
            target_id: Some(inv.id.as_uuid()),
            data: json!({}),
            at: now,
        },
    )
    .await?;
    match issued(conn, inv.id.as_uuid(), expires_at).await? {
        Some(issued) => Ok(issued),
        None => Err(sqlx::Error::RowNotFound),
    }
}

// ---------------------------------------------------------------------------------------------
// Throttling and role bounds
// ---------------------------------------------------------------------------------------------

/// Invitation requests one inviter may make per hour, concealed attempts included.
pub const MAX_REQUESTS_PER_HOUR: i32 = 30;
/// Invitation deliveries (including resends) per target identifier per 24 hours, across inviters.
pub const MAX_DELIVERIES_PER_DAY: i32 = 3;

/// Count one invitation request by the context user. `false`: over the hourly cap (nothing is
/// recorded then). Counts every attempt, whatever its target or outcome, so the answer depends
/// only on the inviter.
pub async fn reserve_request(
    conn: &mut PgConnection,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.invite_reserve_request($1, $2, $3)")
        .bind(now)
        .bind(MAX_REQUESTS_PER_HOUR)
        .bind(Duration::hours(1))
        .fetch_one(conn)
        .await
}

/// Reserve one message to `identifier`. `false`: the per-target daily cap is used up, so the
/// caller silently skips the send (the response must not differ).
pub async fn reserve_delivery(
    conn: &mut PgConnection,
    identifier: &str,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.invite_reserve_delivery($1, $2, $3, $4)")
        .bind(identifier)
        .bind(now)
        .bind(MAX_DELIVERIES_PER_DAY)
        .bind(Duration::hours(24))
        .fetch_one(conn)
        .await
}

/// The capability keys of a role visible to the connection's user.
pub async fn role_caps(conn: &mut PgConnection, role: RoleId) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar("select cap_key from app.role_capabilities where role_id = $1")
        .bind(role.as_uuid())
        .fetch_all(conn)
        .await
}
