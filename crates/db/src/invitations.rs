//! Invitations (studio users, sales-only people and client project members).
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
//!
//! Invitations are by email (30 Dec 2026: sign-in codes go by email only). A phone number given
//! alongside goes on the invitee's record when it can, for the invitation's WhatsApp copy; it is
//! never what the invitation is matched by. Older invitations by phone alone keep working. When
//! the email is new but the phone belongs to an invited person without an email (someone invited
//! by phone before), a studio inviter's invitation is that person's, and their record gets the
//! email: they can then sign in with it.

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
    /// A sales-area role (sales CRM): held through a sales grant, never a studio membership.
    pub sales: bool,
}

pub async fn role_info(
    conn: &mut PgConnection,
    role: RoleId,
) -> Result<Option<RoleInfo>, sqlx::Error> {
    let row: Option<(String, Option<String>, bool)> =
        sqlx::query_as("select side, project_scope, area = 'sales' from app.roles where id = $1")
            .bind(role.as_uuid())
            .fetch_optional(conn)
            .await?;
    Ok(row.and_then(|(side, scope, sales)| {
        let scope = match scope.as_deref() {
            None => None,
            Some("all") => Some(ProjectScope::All),
            Some("assigned") => Some(ProjectScope::Assigned),
            Some(_) => return None,
        };
        Some(RoleInfo {
            side: parse_side(&side)?,
            scope,
            sales,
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
    /// Normalised email or E.164 phone (older invitations): what the invitee signs in with.
    pub identifier: String,
    /// The invitee's phone (E.164), when the caller may know it: an email invitation also goes
    /// there as a WhatsApp copy.
    pub phone: Option<String>,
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

/// The phone that goes with an email invitation (none with an invitation by phone).
fn phone_beside<'a>(i: &Identifier, phone: Option<&'a str>) -> Option<&'a str> {
    match i {
        Identifier::Email(_) => phone,
        Identifier::Phone(_) => None,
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
    phone: Option<&str>,
) -> Result<Option<Uuid>, sqlx::Error> {
    let (email, phone) = match identifier {
        Identifier::Email(e) => (Some(e.as_str()), phone),
        Identifier::Phone(p) => (None, Some(p.as_str())),
    };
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

/// The invitee, and what their record is to get once the invitation goes ahead.
struct Found {
    resolved: Resolved,
    /// The email to put on an invited person found by their phone.
    add_email: Option<String>,
    /// The phone to put on an invited person who has none.
    add_phone: Option<String>,
    /// The phone given is (or will be) on the invitee's record: the WhatsApp copy goes there.
    phone_theirs: bool,
}

impl Found {
    fn plain(resolved: Resolved) -> Found {
        Found {
            resolved,
            add_email: None,
            add_phone: None,
            phone_theirs: false,
        }
    }
}

/// `(email is null, phone is null)` of a user the caller can read (studio side only).
async fn missing_contact(
    conn: &mut PgConnection,
    user: Uuid,
) -> Result<Option<(bool, bool)>, sqlx::Error> {
    sqlx::query_as("select email is null, phone is null from app.users where id = $1")
        .bind(user)
        .fetch_optional(conn)
        .await
}

/// Who `identifier` (with `phone` beside an email) invites. `studio_inviter`: the inviter is on
/// the studio side, so they can read people's records and complete an invited person's missing
/// email or phone. A client-side inviter never changes anyone else's record.
async fn resolve_user(
    conn: &mut PgConnection,
    side: &str,
    display_name: &str,
    identifier: &Identifier,
    phone: Option<&str>,
    studio_inviter: bool,
) -> Result<Option<Found>, sqlx::Error> {
    let text = identifier_text(identifier);
    let phone = phone_beside(identifier, phone);
    let holder = match phone {
        Some(p) => find_user(conn, p).await?,
        None => None,
    };
    let phone_holder = holder.as_ref().map(|(id, _, _)| *id);
    if let Some((id, side, status)) = find_user(conn, text).await? {
        let mut found = Found::plain(Resolved::Existing(id, side, status.clone()));
        found.phone_theirs = phone_holder == Some(id);
        // A free phone completes an invited person's record (never an account in use).
        if let Some(p) = phone
            && phone_holder.is_none()
            && studio_inviter
            && status == "invited"
            && missing_contact(conn, id)
                .await?
                .is_some_and(|(_, no_phone)| no_phone)
        {
            found.add_phone = Some(p.to_string());
            found.phone_theirs = true;
        }
        return Ok(Some(found));
    }
    // A new email, and the phone of someone invited by phone alone: the same person.
    if let (Identifier::Email(email), Some((holder, holder_side, status))) = (identifier, holder)
        && studio_inviter
        && status == "invited"
        && missing_contact(conn, holder)
            .await?
            .is_some_and(|(no_email, _)| no_email)
    {
        return Ok(Some(Found {
            resolved: Resolved::Existing(holder, holder_side, status),
            add_email: Some(email.clone()),
            add_phone: None,
            phone_theirs: true,
        }));
    }
    // Someone else's phone stays theirs: the new person is made without it.
    let new_phone = phone.filter(|_| phone_holder.is_none());
    if let Some(id) = insert_user(conn, side, display_name, identifier, new_phone).await? {
        let mut found = Found::plain(Resolved::New(id));
        found.phone_theirs = new_phone.is_some();
        return Ok(Some(found));
    }
    // Lost a race: the winner has committed by now (the conflicting insert waited for it).
    if let Some((id, side, status)) = find_user(conn, text).await? {
        let mut found = Found::plain(Resolved::Existing(id, side, status));
        if let Some(p) = phone {
            found.phone_theirs = find_user(conn, p).await?.is_some_and(|(h, _, _)| h == id);
        }
        return Ok(Some(found));
    }
    // The race was for the phone alone: the person is made without it.
    if new_phone.is_some()
        && let Some(id) = insert_user(conn, side, display_name, identifier, None).await?
    {
        return Ok(Some(Found::plain(Resolved::New(id))));
    }
    Ok(None)
}

/// Complete an invited person's record with what [`resolve_user`] found missing. Only where the
/// field is still empty and nobody else holds the value, so a concurrent change wins quietly.
async fn complete_contact(
    conn: &mut PgConnection,
    user: Uuid,
    found: &Found,
) -> Result<(), sqlx::Error> {
    if let Some(email) = &found.add_email {
        sqlx::query(
            "update app.users u set email = $2::public.citext \
             where u.id = $1 and u.email is null and u.status = 'invited' \
               and not exists (select 1 from app.users o \
                               where o.email operator(public.=) $2::public.citext)",
        )
        .bind(user)
        .bind(email)
        .execute(&mut *conn)
        .await?;
    }
    if let Some(phone) = &found.add_phone {
        sqlx::query(
            "update app.users u set phone = $2 \
             where u.id = $1 and u.phone is null and u.status = 'invited' \
               and not exists (select 1 from app.users o where o.phone = $2)",
        )
        .bind(user)
        .bind(phone)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// The invitation's delivery, with the phone given when it is the invitee's (a client-side
/// inviter cannot read the invitee's record, so it is not there yet).
fn with_phone(mut issued: Issued, found_phone: Option<&str>, theirs: bool) -> Issued {
    if theirs && let Some(p) = found_phone {
        issued.delivery.phone = Some(p.to_string());
    }
    issued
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
    let row: Option<(String, String, bool, String, String, Option<String>)> = sqlx::query_as(
        "select i.identifier, i.side, coalesce(m.is_freelancer, false), inviter.display_name, \
                coalesce(invitee.display_name, ''), invitee.phone \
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
        |(identifier, side, is_freelancer, inviter_name, invitee_name, phone)| Delivery {
            identifier,
            phone,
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
    /// What they sign in with: an email (older invitations: a phone).
    pub identifier: &'a Identifier,
    /// A phone (E.164) beside the email: kept on their record when it can be, and sent the
    /// invitation's WhatsApp copy.
    pub phone: Option<&'a str>,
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
    let Some(found) = resolve_user(
        conn,
        "studio",
        inv.display_name,
        inv.identifier,
        inv.phone,
        true,
    )
    .await?
    else {
        return Ok(StudioOutcome::AlreadyExists);
    };
    let user = match &found.resolved {
        Resolved::Existing(id, side, status) => {
            let id = *id;
            let expired = match reuse_invitee(conn, id, side, status, Kind::Studio, now).await? {
                Reuse::AlreadyExists => return Ok(StudioOutcome::AlreadyExists),
                Reuse::AlreadyInvited => return Ok(StudioOutcome::AlreadyInvited),
                Reuse::Yes { expired } => expired,
            };
            if let Some(pending) = expired {
                supersede(conn, pending, now).await?;
            }
            complete_contact(conn, id, &found).await?;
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
        Resolved::New(id) => {
            let id = *id;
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
        Some(issued) => Ok(StudioOutcome::Created(with_phone(
            issued,
            phone_beside(inv.identifier, inv.phone),
            found.phone_theirs,
        ))),
        None => Err(sqlx::Error::RowNotFound),
    }
}

/// Which grant a staff invitation gives: a studio membership, or a sales grant alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Studio,
    Sales,
}

/// What an existing user is to a new staff invitation.
enum Reuse {
    /// Re-invite on the same `users` row; `expired` is a pending invitation that ran out (to be
    /// superseded).
    Yes { expired: Option<Uuid> },
    /// The person has a live staff invitation (of either kind).
    AlreadyInvited,
    /// The person has an account (or an invitation of the other kind that ran out or was
    /// withdrawn: the other grant cannot be switched by inviting again).
    AlreadyExists,
}

/// Whether an existing user may be invited again with a grant of `kind`. Writes nothing.
async fn reuse_invitee(
    conn: &mut PgConnection,
    id: Uuid,
    side: &str,
    status: &str,
    kind: Kind,
    now: DateTime<Utc>,
) -> Result<Reuse, sqlx::Error> {
    if side != "studio" || status != "invited" {
        return Ok(Reuse::AlreadyExists);
    }
    let has_membership: bool = sqlx::query_scalar(
        "select exists (select 1 from app.studio_memberships where user_id = $1)",
    )
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    let pending = pending_for(conn, id, None).await?;
    if pending.is_some_and(|(_, expires_at)| expires_at > now) {
        return Ok(Reuse::AlreadyInvited);
    }
    // A sales-only invitee has no studio membership (their sales grant is the other row).
    let same_kind = match kind {
        Kind::Studio => has_membership,
        Kind::Sales => !has_membership,
    };
    if !same_kind {
        return Ok(Reuse::AlreadyExists);
    }
    Ok(Reuse::Yes {
        expired: pending.map(|(p, _)| p),
    })
}

// ---------------------------------------------------------------------------------------------
// Sales-only invitations (sales CRM): a person who will only use sales
// ---------------------------------------------------------------------------------------------

pub struct SalesInvite<'a> {
    pub display_name: &'a str,
    /// A Workspace email (staff sign in with Google; the caller checks the domain).
    pub identifier: &'a Identifier,
    /// A sales-area role (the caller checks the area and [`may_give_sales_role`]).
    pub role_id: RoleId,
}

#[derive(Debug, PartialEq, Eq)]
pub enum SalesOutcome {
    Created(Issued),
    /// The identifier belongs to someone with an account (or a studio invitee).
    AlreadyExists,
    /// A live staff invitation exists for the identifier.
    AlreadyInvited,
    /// Inviting again would change a sales grant the actor may not give or take. Nothing written.
    RoleExceedsActor,
}

/// Whether the connection's user may give or take the sales role `role`: `users.manage` and
/// every capability of the role, held through the studio role or their own sales grant
/// (`app.sales_may_grant`, the rule the `sales_grants` policies enforce).
pub async fn may_give_sales_role(
    conn: &mut PgConnection,
    role: RoleId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.sales_may_grant($1)")
        .bind(role.as_uuid())
        .fetch_one(conn)
        .await
}

/// A sales role the connection's user may give.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SalesRoleChoice {
    pub id: RoleId,
    pub name: String,
    pub builtin_key: Option<String>,
}

/// The studio's sales roles the connection's user may give: Sales rep, Sales lead, then any
/// custom sales roles by name.
pub async fn sales_roles_to_give(
    conn: &mut PgConnection,
) -> Result<Vec<SalesRoleChoice>, sqlx::Error> {
    let rows: Vec<(Uuid, String, Option<String>)> = sqlx::query_as(
        "select r.id, r.name, r.builtin_key from app.roles r \
         where r.studio_id = app.current_studio_id() and r.area = 'sales' \
           and app.sales_may_grant(r.id) \
         order by array_position(array['sales_rep', 'sales_lead'], r.builtin_key) nulls last, \
                  r.name, r.id",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, builtin_key)| SalesRoleChoice {
            id: RoleId(id),
            name,
            builtin_key,
        })
        .collect())
}

/// Invite a person who will only use sales: a studio-side `users` row (status `invited`) with a
/// sales grant and no studio membership. Accepting it (Google sign-in) activates the user, who
/// then loads with `studio_role: None`. An invitee whose earlier sales invitation was revoked or
/// has expired is re-invited on the same row (the old invitation is superseded, the grant takes
/// the new role).
pub async fn create_sales(
    conn: &mut PgConnection,
    actor: Actor,
    inv: &SalesInvite<'_>,
    now: DateTime<Utc>,
) -> Result<SalesOutcome, sqlx::Error> {
    let identifier = identifier_text(inv.identifier);
    let resolved = resolve_user(conn, "studio", inv.display_name, inv.identifier, None, true)
        .await?
        .map(|f| f.resolved);
    let user = match resolved {
        None => return Ok(SalesOutcome::AlreadyExists),
        Some(Resolved::Existing(id, side, status)) => {
            let expired = match reuse_invitee(conn, id, &side, &status, Kind::Sales, now).await? {
                Reuse::AlreadyExists => return Ok(SalesOutcome::AlreadyExists),
                Reuse::AlreadyInvited => return Ok(SalesOutcome::AlreadyInvited),
                Reuse::Yes { expired } => expired,
            };
            // First, so that a refusal writes nothing: the policy hides a grant the actor may
            // not take, and then no row changes.
            if !put_sales_grant(conn, id, inv.role_id, now).await? {
                return Ok(SalesOutcome::RoleExceedsActor);
            }
            if let Some(pending) = expired {
                supersede(conn, pending, now).await?;
            }
            sqlx::query("update app.users set display_name = $2 where id = $1")
                .bind(id)
                .bind(inv.display_name)
                .execute(&mut *conn)
                .await?;
            id
        }
        Some(Resolved::New(id)) => {
            sqlx::query(
                "insert into app.sales_grants (user_id, studio_id, role_id, created_at) \
                 values ($1, app.current_studio_id(), $2, $3)",
            )
            .bind(id)
            .bind(inv.role_id.as_uuid())
            .bind(now)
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
        return Ok(SalesOutcome::AlreadyInvited);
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
                "area": "sales",
                "role_id": inv.role_id,
            }),
            at: now,
        },
    )
    .await?;
    match issued(conn, id, expires_at).await? {
        Some(issued) => Ok(SalesOutcome::Created(issued)),
        None => Err(sqlx::Error::RowNotFound),
    }
}

/// Set an invitee's sales grant to `role` (insert, or change the one they have). `false` when
/// their grant is one the actor may not change (nothing written).
async fn put_sales_grant(
    conn: &mut PgConnection,
    user: Uuid,
    role: RoleId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let exists: bool =
        sqlx::query_scalar("select exists (select 1 from app.sales_grants where user_id = $1)")
            .bind(user)
            .fetch_one(&mut *conn)
            .await?;
    if exists {
        let changed = sqlx::query("update app.sales_grants set role_id = $2 where user_id = $1")
            .bind(user)
            .bind(role.as_uuid())
            .execute(&mut *conn)
            .await?;
        return Ok(changed.rows_affected() == 1);
    }
    sqlx::query(
        "insert into app.sales_grants (user_id, studio_id, role_id, created_at) \
         values ($1, app.current_studio_id(), $2, $3)",
    )
    .bind(user)
    .bind(role.as_uuid())
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(true)
}

// ---------------------------------------------------------------------------------------------
// Client project invitations
// ---------------------------------------------------------------------------------------------

pub struct ProjectInvite<'a> {
    pub display_name: &'a str,
    /// What they sign in with: an email (older invitations: a phone).
    pub identifier: &'a Identifier,
    /// A phone (E.164) beside the email, as for [`StudioInvite::phone`].
    pub phone: Option<&'a str>,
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
    let Some(found) = resolve_user(
        conn,
        "client",
        inv.display_name,
        inv.identifier,
        inv.phone,
        inviter == InviterSide::Studio,
    )
    .await?
    else {
        return Ok(Hidden(Concealed::LostRace));
    };
    let user = match &found.resolved {
        Resolved::Existing(id, side, status) => {
            let id = *id;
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
            complete_contact(conn, id, &found).await?;
            id
        }
        Resolved::New(id) => {
            let id = *id;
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
        Some(issued) => Ok(ProjectOutcome::Created(with_phone(
            issued,
            phone_beside(inv.identifier, inv.phone),
            found.phone_theirs,
        ))),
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

/// A pending studio invitation for a person who already has an account (a freelancer made a
/// staff member): it lets them link Google at their first staff sign-in, which needs one for
/// exactly their email. Any earlier pending invitation of theirs is superseded. Nothing is sent.
pub async fn issue_staff_link(
    conn: &mut PgConnection,
    actor: UserId,
    user: UserId,
    email: &str,
    role: RoleId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    if let Some((pending, _)) = pending_for(conn, user.as_uuid(), None).await? {
        supersede(conn, pending, now).await?;
    }
    Ok(insert_invitation(
        conn,
        &NewInvitation {
            side: "studio",
            identifier: email,
            user: user.as_uuid(),
            role,
            project: None,
            invited_by: actor,
        },
        now + ttl(),
    )
    .await?
    .is_some())
}
