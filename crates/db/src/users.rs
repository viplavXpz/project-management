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
        "select user_id, side, status, is_freelancer, access_ends_on \
         from app.auth_find_user_by_google_sub($1, $2) limit 1",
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

/// Lock the projects `user` has work on, uploaded files to or is a member of, in id order: before the user's row, as
/// every writer does (a hand-over locks the person it gives work to after the project).
pub(crate) async fn lock_projects_of(
    conn: &mut sqlx::PgConnection,
    user: UserId,
) -> Result<(), sqlx::Error> {
    let projects: Vec<Uuid> = sqlx::query_scalar(
        "select project_id from app.project_members where user_id = $1 \
         union select project_id from app.milestone_assignees where user_id = $1 \
         union select project_id from app.tasks where assignee_user_id = $1 \
         union select project_id from app.comment_assignments where assignee_id = $1 \
         union select project_id from app.qc_requests where checker_id = $1 and state = 'asked' \
         union select project_id from app.files where uploaded_by = $1",
    )
    .bind(user.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    crate::milestones::lock_projects(conn, &projects).await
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
    // Everything that depends on the acting user's studio runs BEFORE the status change: when
    // the acting user deactivates themselves, `app.current_studio_id()` is null afterwards, so
    // the audit entry and the session revocation would silently fail or write nothing.
    // The projects whose people or assignments change are locked first, in id order, as every
    // planning write does (review S3-3); the user row after them, and without blocking the key
    // share an assignment insert takes on it (`for no key update`).
    lock_projects_of(conn, user).await?;
    crate::history::set_write_time(conn, now).await?;
    let previous: Option<String> =
        sqlx::query_scalar("select status from app.users where id = $1 for no key update")
            .bind(user.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let newly = previous.as_deref().filter(|s| *s != "deactivated");
    if let Some(previous) = newly {
        sqlx::query(
            "insert into app.audit_events \
             (studio_id, actor_user_id, action, target_type, target_id, data, at) \
             select app.current_studio_id(), app.current_user_id(), 'user.deactivated', 'user', $1, \
             jsonb_build_object('before', jsonb_build_object('status', $3::text), \
             'after', jsonb_build_object('status', 'deactivated')), $2",
        )
        .bind(user.as_uuid())
        .bind(now)
        .bind(previous)
        .execute(&mut *conn)
        .await?;
    }
    crate::sessions::revoke_for_user(&mut *conn, user).await?;
    if newly.is_some() {
        // Also on archived projects (XSEC-1): a person's access can always be ended.
        crate::review_core::allow_access_removal(conn).await?;
        remove_assignments(conn, user, now, "deactivated").await?;
        end_studio_memberships(conn, user).await?;
    }
    if newly.is_some() {
        sqlx::query(
            "update app.users set status = 'deactivated', deactivated_at = $2 \
             where id = $1 and status <> 'deactivated'",
        )
        .bind(user.as_uuid())
        .bind(now)
        .execute(&mut *conn)
        .await?;
    }
    Ok(newly.is_some())
}

/// A deactivated person keeps no work (review F-11): their milestone, task and comment assignments
/// are removed (a comment is then the Lead's to give, `comment.unassigned` in the audit), so no screen keeps a hidden id that every later save would refuse. Audited as
/// `user.assignments_removed` (by the context user) when there was anything to remove.
async fn remove_assignments(
    conn: &mut sqlx::PgConnection,
    user: UserId,
    now: DateTime<Utc>,
    reason: &str,
) -> Result<(), sqlx::Error> {
    let milestones: Vec<Uuid> = sqlx::query_scalar(
        "delete from app.milestone_assignees where user_id = $1 returning milestone_id",
    )
    .bind(user.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let tasks: Vec<Uuid> = sqlx::query_scalar(
        "update app.tasks set assignee_user_id = null where assignee_user_id = $1 returning id",
    )
    .bind(user.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    // After the user's row is locked: also work a hand-over gave them a moment ago, on a project
    // that was not theirs when the projects were locked. Taking it away never waits for a project.
    let comments: Vec<(Uuid, Uuid)> = sqlx::query_as(
        "delete from app.comment_assignments where assignee_id = $1 \
         returning project_id, comment_id",
    )
    .bind(user.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    for (project, comment) in comments {
        crate::audit::record(
            conn,
            crate::audit::AuditEntry {
                actor: None,
                preview_of: None,
                action: "comment.unassigned",
                target_type: "comment",
                target_id: Some(comment),
                data: serde_json::json!({
                    "project": project,
                    // Also what links the project to the person for an erasure.
                    "user": user,
                    "before": { "assignee": user },
                    "after": { "assignee": null },
                    "reason": reason,
                }),
                at: now,
            },
        )
        .await?;
    }
    if milestones.is_empty() && tasks.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "insert into app.audit_events \
         (studio_id, actor_user_id, action, target_type, target_id, data, at) \
         select app.current_studio_id(), app.current_user_id(), 'user.assignments_removed', 'user', $1, \
                jsonb_build_object('milestones', $2::uuid[], 'tasks', $3::uuid[]), $4",
    )
    .bind(user.as_uuid())
    .bind(&milestones)
    .bind(&tasks)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// End the studio project memberships that gave a deactivated person access to assigned
/// projects (review S3-8): with their assignments gone they have no business there, and a
/// reactivation must not bring the access back by itself.
async fn end_studio_memberships(
    conn: &mut sqlx::PgConnection,
    user: UserId,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "update app.project_members set status = 'removed' \
         where user_id = $1 and role_id is null and status = 'active'",
    )
    .bind(user.as_uuid())
    .execute(conn)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Administration (Task 9). Run inside `db::tx::with_user` for the acting Admin.
// ---------------------------------------------------------------------------------------------

/// One row of the Admin's user list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminUserRow {
    pub id: UserId,
    pub display_name: String,
    pub side: Side,
    /// Studio-side users only (client roles live on project memberships): their one role, a
    /// studio membership or a sales grant (migration 0089).
    pub role_id: Option<RoleId>,
    pub role_name: Option<String>,
    /// Where [`Self::role_id`] is held.
    pub role_area: Option<crate::roles::RoleArea>,
    pub status: AccountStatus,
    pub last_active_at: Option<DateTime<Utc>>,
    pub is_freelancer: bool,
    pub access_ends_on: Option<NaiveDate>,
    /// The newest invitation that is neither accepted nor revoked.
    pub pending_invitation_id: Option<InvitationId>,
    /// How to tell two people with the same name apart (Admin view only).
    pub email: Option<String>,
    pub phone: Option<String>,
}

type AdminUserTuple = (
    Uuid,
    String,
    String,
    Option<Uuid>,
    Option<String>,
    String,
    Option<DateTime<Utc>>,
    bool,
    Option<NaiveDate>,
    Option<Uuid>,
    Option<String>,
    Option<String>,
    Option<String>,
);

const ADMIN_USER_SELECT: &str = "select u.id, u.display_name, u.side, \
     coalesce(m.role_id, g.role_id), coalesce(r.name, gr.name), u.status, \
     u.last_active_at, coalesce(m.is_freelancer, false), m.access_ends_on, \
     (select i.id from app.invitations i where i.user_id = u.id \
        and i.accepted_at is null and i.revoked_at is null \
      order by i.created_at desc, i.id desc limit 1), \
     u.email::text, u.phone, \
     case when m.role_id is not null then 'studio' when g.role_id is not null then 'sales' end \
     from app.users u \
     left join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id \
     left join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id \
     left join app.sales_grants g on g.user_id = u.id and g.studio_id = u.studio_id \
     left join app.roles gr on gr.id = g.role_id and gr.studio_id = g.studio_id \
     where u.studio_id = app.current_studio_id()";

fn admin_user_from_row(t: AdminUserTuple) -> Result<AdminUserRow, sqlx::Error> {
    let (
        id,
        display_name,
        side,
        role_id,
        role_name,
        status,
        last,
        freelancer,
        ends,
        pending,
        email,
        phone,
        role_area,
    ) = t;
    Ok(AdminUserRow {
        id: UserId(id),
        display_name,
        side: parse_side(&side).ok_or_else(|| sqlx::Error::Protocol("unknown user side".into()))?,
        role_id: role_id.map(RoleId),
        role_name,
        role_area: role_area.as_deref().and_then(crate::roles::RoleArea::parse),
        status: AccountStatus::parse(&status)
            .ok_or_else(|| sqlx::Error::Protocol("unknown user status".into()))?,
        last_active_at: last,
        is_freelancer: freelancer,
        access_ends_on: ends,
        pending_invitation_id: pending.map(InvitationId),
        email,
        phone,
    })
}

/// Every user of the studio, by name.
pub async fn list_admin(conn: &mut sqlx::PgConnection) -> Result<Vec<AdminUserRow>, sqlx::Error> {
    let sql = format!("{ADMIN_USER_SELECT} order by u.display_name, u.id");
    let rows: Vec<AdminUserTuple> = sqlx::query_as(&sql).fetch_all(conn).await?;
    rows.into_iter().map(admin_user_from_row).collect()
}

/// One user of the studio (`None` when unknown or in another studio).
pub async fn get_admin(
    conn: &mut sqlx::PgConnection,
    id: UserId,
) -> Result<Option<AdminUserRow>, sqlx::Error> {
    let sql = format!("{ADMIN_USER_SELECT} and u.id = $1");
    let row: Option<AdminUserTuple> = sqlx::query_as(&sql)
        .bind(id.as_uuid())
        .fetch_optional(conn)
        .await?;
    row.map(admin_user_from_row).transpose()
}

/// Whether the user ever got in: they signed in at least once, or accepted an invitation.
/// A user who was deactivated before accepting must not be activated by reactivation.
pub async fn ever_active(conn: &mut sqlx::PgConnection, id: UserId) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select u.last_active_at is not null \
            or exists (select 1 from app.invitations i \
                       where i.user_id = u.id and i.accepted_at is not null) \
         from app.users u where u.id = $1",
    )
    .bind(id.as_uuid())
    .fetch_one(conn)
    .await
}

/// Delete an invitee who never got in (status `invited`, never signed in, no accepted
/// invitation), with their invitations, memberships and assignments. Through
/// `app.admin_delete_invitee` (studio contexts only). Returns whether it deleted.
pub async fn delete_invitee(
    conn: &mut sqlx::PgConnection,
    user: UserId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.admin_delete_invitee($1)")
        .bind(user.as_uuid())
        .fetch_one(conn)
        .await
}

/// What became of deleting an invitee.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteeDeletion {
    Deleted,
    /// Not an invitee who never got in.
    NotDeletable,
}

/// [`delete_invitee`] under the locks of the invitee's projects (id order). Allowed even when
/// they are the last one able to act on what waits for the client there (Plan 3B D8): the
/// studio records the client's decision instead.
pub async fn delete_invitee_checked(
    conn: &mut sqlx::PgConnection,
    user: UserId,
    _now: DateTime<Utc>,
) -> Result<InviteeDeletion, sqlx::Error> {
    // A change of who is on the invitee's projects and what is assigned there: under those
    // projects' locks, all in id order (review S3-3).
    let projects: Vec<Uuid> = sqlx::query_scalar(
        "select project_id from app.project_members \
         where user_id = $1 and role_id is not null and status in ('active', 'invited') \
         union select project_id from app.milestone_assignees where user_id = $1 \
         union select project_id from app.tasks where assignee_user_id = $1",
    )
    .bind(user.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    crate::milestones::lock_projects(conn, &projects).await?;
    Ok(if delete_invitee(conn, user).await? {
        InviteeDeletion::Deleted
    } else {
        InviteeDeletion::NotDeletable
    })
}

/// Give a studio user another studio role. Returns whether a membership was updated. QC requests
/// they can no longer check end with it (migration 0049), so their projects are locked first.
pub async fn set_studio_role(
    conn: &mut sqlx::PgConnection,
    user: UserId,
    role: RoleId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    lock_projects_of(conn, user).await?;
    crate::history::set_write_time(conn, now).await?;
    let res = sqlx::query(
        "update app.studio_memberships set role_id = $2 \
         where user_id = $1 and studio_id = app.current_studio_id()",
    )
    .bind(user.as_uuid())
    .bind(role.as_uuid())
    .execute(conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

/// Give a studio-side person their one role (migration 0089): a studio role is a studio
/// membership, a sales role a sales grant, never both. Moving from one area to the other
/// takes the old one away:
/// - leaving the studio side ends what hung off the studio role, as a deactivation does
///   (milestone, task and comment assignments, places on assigned projects; QC requests they
///   were checking go back by trigger), under their projects' locks;
/// - leaving sales is told in the answer: the caller queues the Google "forget" job
///   ([`forget_google`]) unless they still take leads (an Admin who takes leads).
///
/// The caller checks who may give the role (`users.manage`, the role within their own, and
/// `app.sales_may_grant` for a sales role) and that a freelancer never gets a sales role.
pub async fn set_role(
    conn: &mut sqlx::PgConnection,
    user: UserId,
    role: RoleId,
    area: crate::roles::RoleArea,
    now: DateTime<Utc>,
) -> Result<RoleSwap, sqlx::Error> {
    use crate::roles::RoleArea;
    let found: Option<(bool, bool)> = sqlx::query_as(
        "select exists (select 1 from app.studio_memberships m where m.user_id = u.id), \
                exists (select 1 from app.sales_grants g where g.user_id = u.id) \
         from app.users u \
         where u.id = $1 and u.studio_id = app.current_studio_id() and u.side = 'studio'",
    )
    .bind(user.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((member, granted)) = found else {
        return Ok(RoleSwap::NotFound);
    };
    match area {
        RoleArea::Studio if member => {
            return Ok(if set_studio_role(conn, user, role, now).await? {
                RoleSwap::Changed { left_sales: false }
            } else {
                RoleSwap::NotFound
            });
        }
        RoleArea::Studio => {
            if granted {
                sqlx::query("delete from app.sales_grants where user_id = $1")
                    .bind(user.as_uuid())
                    .execute(&mut *conn)
                    .await?;
            }
            sqlx::query(
                "insert into app.studio_memberships (user_id, studio_id, role_id) \
                 values ($1, app.current_studio_id(), $2)",
            )
            .bind(user.as_uuid())
            .bind(role.as_uuid())
            .execute(&mut *conn)
            .await?;
        }
        RoleArea::Sales if granted => {
            sqlx::query("update app.sales_grants set role_id = $2 where user_id = $1")
                .bind(user.as_uuid())
                .bind(role.as_uuid())
                .execute(&mut *conn)
                .await?;
        }
        RoleArea::Sales => {
            if member {
                lock_projects_of(conn, user).await?;
                crate::history::set_write_time(conn, now).await?;
                // Also on archived projects (XSEC-1), as for a deactivation.
                crate::review_core::allow_access_removal(conn).await?;
                remove_assignments(conn, user, now, "role_changed").await?;
                end_studio_memberships(conn, user).await?;
                sqlx::query("delete from app.studio_memberships where user_id = $1")
                    .bind(user.as_uuid())
                    .execute(&mut *conn)
                    .await?;
            }
            sqlx::query(
                "insert into app.sales_grants (user_id, studio_id, role_id, created_at) \
                 values ($1, app.current_studio_id(), $2, $3)",
            )
            .bind(user.as_uuid())
            .bind(role.as_uuid())
            .bind(now)
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(RoleSwap::Changed {
        left_sales: granted && area == RoleArea::Studio,
    })
}

/// What [`set_role`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleSwap {
    /// Not a studio-side person of the context's studio.
    NotFound,
    /// `left_sales`: a sales role was given up for a studio role.
    Changed { left_sales: bool },
}

/// Queue the job that revokes `user`'s Google connection, if any, and forgets it: they no
/// longer use sales.
pub async fn forget_google(
    conn: &mut sqlx::PgConnection,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    let studio: Uuid = sqlx::query_scalar("select app.current_studio_id()")
        .fetch_one(&mut *conn)
        .await?;
    let job = crate::sales::google::connections::FORGET_JOB;
    crate::sales::jobs::enqueue(
        conn,
        domain::ids::StudioId(studio),
        job,
        &serde_json::json!({ "user_id": user }),
        &format!("{job}:{user}:{}", now.timestamp_micros()),
        now,
    )
    .await?;
    Ok(())
}

/// Deactivated -> active (the caller has checked the user was active before).
pub async fn reactivate(conn: &mut sqlx::PgConnection, user: UserId) -> Result<bool, sqlx::Error> {
    let res = sqlx::query(
        "update app.users set status = 'active', deactivated_at = null \
         where id = $1 and status = 'deactivated'",
    )
    .bind(user.as_uuid())
    .execute(conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

/// Move a freelancer's end date. Returns whether a freelancer membership was updated.
pub async fn set_access_end(
    conn: &mut sqlx::PgConnection,
    user: UserId,
    ends_on: NaiveDate,
) -> Result<bool, sqlx::Error> {
    let res = sqlx::query(
        "update app.studio_memberships set access_ends_on = $2 \
         where user_id = $1 and studio_id = app.current_studio_id() and is_freelancer",
    )
    .bind(user.as_uuid())
    .bind(ends_on)
    .execute(conn)
    .await?;
    Ok(res.rows_affected() > 0)
}

/// The last day a freelancer can sign in (`None` for anyone else).
pub async fn access_ends_on(
    conn: &mut sqlx::PgConnection,
    user: UserId,
) -> Result<Option<chrono::NaiveDate>, sqlx::Error> {
    Ok(sqlx::query_scalar(
        "select access_ends_on from app.studio_memberships where user_id = $1 and is_freelancer",
    )
    .bind(user.as_uuid())
    .fetch_optional(conn)
    .await?
    .flatten())
}

/// What [`make_staff`] or [`make_freelancer`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaffChange {
    Done,
    /// Not a studio-side person of the context's studio.
    NotFound,
    NotAFreelancer,
    AlreadyAFreelancer,
    /// Staff sign in with Google, which needs an email.
    EmailRequired,
    /// They would keep open sales leads they can no longer hold.
    MoveLeadsFirst,
}

/// Make a freelancer a staff member, in the caller's transaction: the freelancer marks go, the
/// role is given (studio or sales, [`set_role`]), a pending studio invitation for their email
/// lets them link Google at their first staff sign-in, their sessions end, and it is audited
/// (`user.made_staff`). Nothing is sent to them. The caller checks who may give the role.
pub async fn make_staff(
    conn: &mut sqlx::PgConnection,
    actor: UserId,
    user: UserId,
    role: RoleId,
    area: crate::roles::RoleArea,
    now: DateTime<Utc>,
) -> Result<StaffChange, sqlx::Error> {
    let Some(before) = get_admin(conn, user).await? else {
        return Ok(StaffChange::NotFound);
    };
    if before.side != Side::Studio {
        return Ok(StaffChange::NotFound);
    }
    if !before.is_freelancer {
        return Ok(StaffChange::NotAFreelancer);
    }
    let Some(email) = before.email.clone().filter(|e| !e.trim().is_empty()) else {
        return Ok(StaffChange::EmailRequired);
    };
    sqlx::query(
        "update app.studio_memberships set is_freelancer = false, access_ends_on = null \
         where user_id = $1 and studio_id = app.current_studio_id()",
    )
    .bind(user.as_uuid())
    .execute(&mut *conn)
    .await?;
    if set_role(conn, user, role, area, now).await? == RoleSwap::NotFound {
        return Ok(StaffChange::NotFound);
    }
    crate::invitations::issue_staff_link(conn, actor, user, &email, role, now).await?;
    crate::sessions::revoke_for_user(&mut *conn, user).await?;
    crate::audit::record(
        conn,
        crate::audit::AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "user.made_staff",
            target_type: "user",
            target_id: Some(user.as_uuid()),
            data: serde_json::json!({
                "before": { "role_id": before.role_id, "role_name": before.role_name,
                            "access_ends_on": before.access_ends_on },
                "after": { "role_id": role },
            }),
            at: now,
        },
    )
    .await?;
    Ok(StaffChange::Done)
}

/// Make a staff member a freelancer until `access_ends_on`, in the caller's transaction: the
/// role (a studio role a freelancer may hold: the caller checks), the freelancer marks, the
/// Google connection forgotten (they sign in with a code now), their sessions ended, audited
/// (`user.made_freelancer`). [`StaffChange::MoveLeadsFirst`] when they would keep open leads:
/// the caller then rolls back.
pub async fn make_freelancer(
    conn: &mut sqlx::PgConnection,
    actor: UserId,
    user: UserId,
    role: RoleId,
    access_ends_on: NaiveDate,
    now: DateTime<Utc>,
) -> Result<StaffChange, sqlx::Error> {
    let Some(before) = get_admin(conn, user).await? else {
        return Ok(StaffChange::NotFound);
    };
    if before.side != Side::Studio {
        return Ok(StaffChange::NotFound);
    }
    if before.is_freelancer {
        return Ok(StaffChange::AlreadyAFreelancer);
    }
    if set_role(conn, user, role, crate::roles::RoleArea::Studio, now).await?
        == RoleSwap::NotFound
    {
        return Ok(StaffChange::NotFound);
    }
    sqlx::query(
        "update app.studio_memberships set is_freelancer = true, access_ends_on = $2 \
         where user_id = $1 and studio_id = app.current_studio_id()",
    )
    .bind(user.as_uuid())
    .bind(access_ends_on)
    .execute(&mut *conn)
    .await?;
    if crate::sales::access::strands_leads(conn, user).await? {
        return Ok(StaffChange::MoveLeadsFirst);
    }
    forget_google(conn, user, now).await?;
    crate::sessions::revoke_for_user(&mut *conn, user).await?;
    crate::audit::record(
        conn,
        crate::audit::AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "user.made_freelancer",
            target_type: "user",
            target_id: Some(user.as_uuid()),
            data: serde_json::json!({
                "before": { "role_id": before.role_id, "role_name": before.role_name },
                "after": { "role_id": role, "access_ends_on": access_ends_on },
            }),
            at: now,
        },
    )
    .await?;
    Ok(StaffChange::Done)
}
