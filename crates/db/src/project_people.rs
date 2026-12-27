//! The people of a project: who from the client side is on it or invited, the client roles an
//! inviter may hand out, who can confirm, and the studio people who have access because they
//! are assigned work. Studio and client audiences get separate rows: the client rows carry no
//! contact details and no invitation ids (ruling R21).

use chrono::{DateTime, NaiveDate, Utc};
use domain::ids::{InvitationId, ProjectId, RoleId, UserId};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{AuditEntry, record};
use crate::milestones::{lock_project, lock_projects};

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

    /// Whether the person counts as someone who can act on the project now or after signing in.
    pub fn counts(self) -> bool {
        matches!(self, PersonStatus::Active | PersonStatus::Invited)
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
    /// The person's role holds `plan.confirm`.
    pub can_confirm: bool,
    /// The live (not accepted, not revoked) invitation, when there is one.
    pub invitation: Option<(InvitationId, DateTime<Utc>)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientPersonRow {
    pub name: String,
    pub role_name: String,
    pub status: PersonStatus,
    pub can_confirm: bool,
}

#[derive(sqlx::FromRow)]
struct Raw {
    user_id: Uuid,
    name: String,
    email: Option<String>,
    phone: Option<String>,
    role_id: Uuid,
    role_name: String,
    member: String,
    can_confirm: bool,
    invitation: Option<Uuid>,
    expires_at: Option<DateTime<Utc>>,
    invited_by: Option<Uuid>,
}

/// How a message reaches an active client member (`app.client_channels`): studio callers only.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ClientChannels {
    pub user_id: Uuid,
    pub email: bool,
    pub whatsapp: bool,
    pub time_zone: Option<String>,
}

pub async fn client_channels(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<Vec<ClientChannels>, sqlx::Error> {
    sqlx::query_as("select user_id, email, whatsapp, time_zone from app.client_channels($1, $2)")
        .bind(project.as_uuid())
        .bind(now)
        .fetch_all(conn)
        .await
}

async fn raw_rows(conn: &mut PgConnection, project: ProjectId) -> Result<Vec<Raw>, sqlx::Error> {
    sqlx::query_as(
        "select u.id as user_id, u.display_name as name, u.email::text as email, u.phone, \
                r.id as role_id, r.name as role_name, pm.status as member, \
                exists (select 1 from app.role_capabilities rc \
                        where rc.role_id = r.id and rc.cap_key = 'plan.confirm') as can_confirm, \
                i.id as invitation, i.expires_at, i.invited_by \
         from app.project_members pm \
         join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id \
         join app.roles r on r.id = pm.role_id and r.studio_id = pm.studio_id \
         left join lateral ( \
             select i.id, i.expires_at, i.invited_by from app.invitations i \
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

fn status_of(
    member: &str,
    invitation_expiry: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> PersonStatus {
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
        .map(|r| {
            let status = status_of(&r.member, r.expires_at, now);
            StudioPersonRow {
                user_id: UserId(r.user_id),
                name: r.name,
                email: r.email,
                phone: r.phone,
                role_id: RoleId(r.role_id),
                role_name: r.role_name,
                status,
                can_confirm: r.can_confirm,
                invitation: match (status, r.invitation, r.expires_at) {
                    (PersonStatus::Active, ..) => None,
                    (_, Some(id), Some(at)) => Some((InvitationId(id), at)),
                    _ => None,
                },
            }
        })
        .collect())
}

/// The same people for a client inviter (`viewer`): names, roles and status only.
///
/// Review S-2: a client-side inviter gets the same answer whether an invitation was real or
/// concealed (R21a), so the list must not tell them apart either. People whose pending
/// invitation the viewer sent themselves are therefore left out until they accept: a real
/// invitation and a concealed one both leave the viewer's list unchanged. Invitations sent by
/// the studio or by colleagues are shown as usual.
pub async fn list_client(
    conn: &mut PgConnection,
    project: ProjectId,
    viewer: UserId,
    now: DateTime<Utc>,
) -> Result<Vec<ClientPersonRow>, sqlx::Error> {
    Ok(raw_rows(conn, project)
        .await?
        .into_iter()
        .filter(|r| {
            let status = status_of(&r.member, r.expires_at, now);
            // A withdrawn invitation is the studio's business, not the client's.
            status != PersonStatus::Withdrawn
                && (status == PersonStatus::Active || r.invited_by != Some(viewer.as_uuid()))
        })
        .map(|r| ClientPersonRow {
            status: status_of(&r.member, r.expires_at, now),
            name: r.name,
            role_name: r.role_name,
            can_confirm: r.can_confirm,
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

// ---------------------------------------------------------------------------------------------
// Who can confirm (review P-4 v2, F-16)
// ---------------------------------------------------------------------------------------------

/// Whether a client-side person of the project other than `excluding` holds `cap_key` through
/// their project role and can act on it: an active member, or an invited member whose
/// invitation is unexpired and not withdrawn. Deactivated people never count.
async fn has_holder(
    conn: &mut PgConnection,
    project: ProjectId,
    cap_key: &str,
    now: DateTime<Utc>,
    excluding: Option<UserId>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists ( \
            select 1 from app.project_members pm \
            join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id \
            join app.role_capabilities rc on rc.role_id = pm.role_id and rc.cap_key = $2 \
            where pm.project_id = $1 and pm.role_id is not null and u.status <> 'deactivated' \
              and ($4::uuid is null or pm.user_id <> $4) \
              and (pm.status = 'active' \
                   or (pm.status = 'invited' and exists ( \
                        select 1 from app.invitations i \
                        where i.user_id = pm.user_id and i.project_id = pm.project_id \
                          and i.accepted_at is null and i.revoked_at is null \
                          and i.expires_at > $3))))",
    )
    .bind(project.as_uuid())
    .bind(cap_key)
    .bind(now)
    .bind(excluding.map(|u| u.as_uuid()))
    .fetch_one(conn)
    .await
}

/// Lock the project (see `milestones::lock_project`) before changing who is on it. `false` when
/// the caller cannot see it.
pub async fn lock(conn: &mut PgConnection, project: ProjectId) -> Result<bool, sqlx::Error> {
    Ok(lock_project(conn, project).await?.is_some())
}

/// SQL: the member `pm` reaches every project through their role (a Lead), so no assignment gives
/// or ends their access. Used by the questions asked before someone's access ends (STUDIO-2).
pub(crate) const REACHES_ALL: &str = "exists (select 1 from app.studio_memberships sm \
     join app.roles r on r.id = sm.role_id \
     where sm.user_id = pm.user_id and r.project_scope = 'all')";

/// SQL: the member `pm` is the project's creator or its contact, so its Lead (D1): no assignment
/// gives or ends their access, and moving their last work never takes them off the project (audit
/// 23 Dec, round 3, 3.1). Inside `exists`, so a project with no contact counts as no match.
pub(crate) const LEADS_IT: &str = "exists (select 1 from app.projects lp \
     where lp.id = pm.project_id and pm.user_id in (lp.created_by, lp.contact_user_id))";

/// The studio people whose access to the project comes from their assignments on it: not a role
/// reaching every project, not its creator or contact (they lead it). The caller holds the
/// project lock ([`lock`]): comparing the list before and after a write tells whose access the
/// write ended (STUDIO-2).
pub async fn assigned_members(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar(&format!(
        "select pm.user_id from app.project_members pm \
         where pm.project_id = $1 and pm.role_id is null and pm.status = 'active' \
         and not {REACHES_ALL} and not {LEADS_IT} order by pm.user_id",
    ))
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await
}

/// Whether someone at the client can confirm the plan (`plan.confirm`), counting only active
/// members and invited members with a live, unexpired invitation.
pub async fn has_confirmer(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    has_holder(conn, project, "plan.confirm", now, None).await
}

/// Whether what waits for the client still has someone to act on it once `excluding` is gone
/// (or, with `None`, as things stand now): a sent plan needs a `plan.confirm` holder, a pending
/// date-change request a `date_change.decide` holder. `false` means nobody at the client could
/// act on it in the portal. Information only since Plan 3B (D8): nothing refuses on it; the
/// people screen warns, and the studio records the client's decision.
pub async fn waiting_work_keeps_a_decider(
    conn: &mut PgConnection,
    project: ProjectId,
    now: DateTime<Utc>,
    excluding: Option<UserId>,
) -> Result<bool, sqlx::Error> {
    let (plan_sent, request_pending): (bool, bool) = sqlx::query_as(
        "select exists (select 1 from app.plan_snapshots where project_id = $1 and status = 'sent'), \
                exists (select 1 from app.date_change_requests where project_id = $1 and status = 'pending')",
    )
    .bind(project.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    if plan_sent && !has_holder(conn, project, "plan.confirm", now, excluding).await? {
        return Ok(false);
    }
    if request_pending && !has_holder(conn, project, "date_change.decide", now, excluding).await? {
        return Ok(false);
    }
    Ok(true)
}

/// The projects where `user` is a client-side member (active or invited) and is the last one
/// who can act on what waits there (taking the projects' locks, in id order). Information only
/// (Plan 3B D8): the API turns it into a warning, never a refusal.
pub async fn projects_left_without_decider(
    conn: &mut PgConnection,
    user: UserId,
    now: DateTime<Utc>,
) -> Result<Vec<ProjectId>, sqlx::Error> {
    let projects: Vec<Uuid> = sqlx::query_scalar(
        "select project_id from app.project_members \
         where user_id = $1 and role_id is not null and status in ('active', 'invited')",
    )
    .bind(user.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    // Decided under the project locks, like every change of who is on a project (review S3-3).
    lock_projects(conn, &projects).await?;
    let mut stuck = Vec::new();
    for p in projects.into_iter().map(ProjectId) {
        if !waiting_work_keeps_a_decider(conn, p, now, Some(user)).await? {
            stuck.push(p);
        }
    }
    Ok(stuck)
}

/// One person who is the last one at the client able to act on what waits on a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastDecider {
    pub user: UserId,
    pub project: ProjectId,
    pub project_name: String,
}

/// Who is the last one at the client able to act on what waits (gate C-11, C-1), on `project`
/// or on every project the caller can see: a sent plan waits for a `plan.confirm` holder, a
/// pending date change for a `date_change.decide` holder; someone counts as they do in
/// [`has_holder`] (active, or invited with a live invitation, and not deactivated). A person
/// is listed when they hold a capability something waits for and nobody else on the project
/// holds it. Information only (Plan 3B D8): the people screens warn before such a person
/// goes; the studio then records the client's decisions. Takes no lock.
pub async fn last_deciders(
    conn: &mut PgConnection,
    project: Option<ProjectId>,
    now: DateTime<Utc>,
) -> Result<Vec<LastDecider>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, String)> = sqlx::query_as(
        "with waiting as ( \
             select p.id, p.name, \
                    exists (select 1 from app.plan_snapshots s \
                            where s.project_id = p.id and s.status = 'sent') as plan_sent, \
                    exists (select 1 from app.date_change_requests r \
                            where r.project_id = p.id and r.status = 'pending') as request_pending \
             from app.projects p where $1::uuid is null or p.id = $1), \
         holders as ( \
             select pm.project_id, pm.user_id, \
                    bool_or(rc.cap_key = 'plan.confirm') as confirms, \
                    bool_or(rc.cap_key = 'date_change.decide') as decides \
             from app.project_members pm \
             join app.users u on u.id = pm.user_id and u.studio_id = pm.studio_id \
             join app.role_capabilities rc on rc.role_id = pm.role_id \
                  and rc.cap_key in ('plan.confirm', 'date_change.decide') \
             where pm.role_id is not null and u.status <> 'deactivated' \
               and ($1::uuid is null or pm.project_id = $1) \
               and (pm.status = 'active' \
                    or (pm.status = 'invited' and exists ( \
                         select 1 from app.invitations i \
                         where i.user_id = pm.user_id and i.project_id = pm.project_id \
                           and i.accepted_at is null and i.revoked_at is null \
                           and i.expires_at > $2))) \
             group by pm.project_id, pm.user_id) \
         select h.user_id, w.id, w.name \
         from holders h join waiting w on w.id = h.project_id \
         where (w.plan_sent and h.confirms and not exists ( \
                    select 1 from holders o \
                    where o.project_id = h.project_id and o.user_id <> h.user_id and o.confirms)) \
            or (w.request_pending and h.decides and not exists ( \
                    select 1 from holders o \
                    where o.project_id = h.project_id and o.user_id <> h.user_id and o.decides)) \
         order by lower(w.name), w.id, h.user_id",
    )
    .bind(project.map(|p| p.as_uuid()))
    .bind(now)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(user, project, project_name)| LastDecider {
            user: UserId(user),
            project: ProjectId(project),
            project_name,
        })
        .collect())
}

// ---------------------------------------------------------------------------------------------
// Changing client people
// ---------------------------------------------------------------------------------------------

/// What happened to a change of a client person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonChange {
    Applied,
    /// Not a client-side person of this project.
    NotFound,
}

/// Take a client person off the project: they lose access at once, and a live invitation to it
/// is withdrawn. Allowed even when they are the last one who can act on a sent plan or a
/// pending date change (Plan 3B D8): the studio can record the client's decision instead, and
/// [`waiting_work_keeps_a_decider`] tells the people screen to warn first.
pub async fn remove(
    conn: &mut PgConnection,
    project: ProjectId,
    user: UserId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<PersonChange, sqlx::Error> {
    // A change of who is on the project: under the project lock (review S3-3).
    if lock_project(conn, project).await?.is_none() {
        return Ok(PersonChange::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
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
        return Ok(PersonChange::NotFound);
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
    Ok(PersonChange::Applied)
}

/// Give a client person of the project another client role (review P-7). The live invitation
/// of an invited person follows, since accepting applies the invitation's role. The role's side
/// is the caller's check. Allowed even when it leaves nobody at the client to act on a sent plan
/// or a pending date change (Plan 3B D8).
pub async fn set_role(
    conn: &mut PgConnection,
    project: ProjectId,
    user: UserId,
    role: RoleId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<PersonChange, sqlx::Error> {
    if lock_project(conn, project).await?.is_none() {
        return Ok(PersonChange::NotFound);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    let before: Option<(Uuid, String)> = sqlx::query_as(
        "select r.id, r.name from app.project_members pm \
         join app.roles r on r.id = pm.role_id \
         join app.users u on u.id = pm.user_id \
         where pm.project_id = $1 and pm.user_id = $2 and pm.role_id is not null \
           and pm.status <> 'removed' and u.status <> 'deactivated' \
         for update of pm",
    )
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    let Some((old_role, old_name)) = before else {
        return Ok(PersonChange::NotFound);
    };
    if old_role == role.as_uuid() {
        return Ok(PersonChange::Applied);
    }
    sqlx::query(
        "update app.project_members set role_id = $3 where project_id = $1 and user_id = $2",
    )
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .bind(role.as_uuid())
    .execute(&mut *conn)
    .await?;
    // Through the studio-only definer: xp_app cannot update an invitation's role directly
    // (review S3-4).
    sqlx::query("select app.set_pending_invitation_role($1, $2, $3)")
        .bind(project.as_uuid())
        .bind(user.as_uuid())
        .bind(role.as_uuid())
        .execute(&mut *conn)
        .await?;
    let new_name: String = sqlx::query_scalar("select name from app.roles where id = $1")
        .bind(role.as_uuid())
        .fetch_one(&mut *conn)
        .await?;
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "project_member.role_changed",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: serde_json::json!({
                "user": user,
                "before": { "role_id": old_role, "role_name": old_name },
                "after": { "role_id": role, "role_name": new_name },
            }),
            at: now,
        },
    )
    .await?;
    Ok(PersonChange::Applied)
}

// ---------------------------------------------------------------------------------------------
// Studio people on a project (review P-4)
// ---------------------------------------------------------------------------------------------

/// A studio person on the project: a member (roles that reach only assigned projects), someone
/// given work there whose role reaches every project, or the person who made it (UX 10.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StudioMemberRow {
    pub user_id: UserId,
    pub name: String,
    pub is_freelancer: bool,
    /// The name of their role ("Lead Artist").
    pub role_name: String,
    /// They made the project.
    pub creator: bool,
    /// The client's contact at the studio.
    pub contact: bool,
    /// Their role reaches every project: they have no membership here to remove.
    pub reaches_all: bool,
}

/// The studio people of `project`: whoever made it first, then people whose role reaches every
/// project (the Leads working on it), then the rest by name. Only members (`!reaches_all`) can be
/// taken off by hand.
pub async fn list_studio_members(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<StudioMemberRow>, sqlx::Error> {
    let rows: Vec<(Uuid, String, bool, String, bool, bool, bool)> = sqlx::query_as(
        "with pr as (select created_by, contact_user_id from app.projects where id = $1), \
              people as ( \
                select pm.user_id from app.project_members pm \
                 where pm.project_id = $1 and pm.role_id is null and pm.status = 'active' \
                union select a.user_id from app.milestone_assignees a where a.project_id = $1 \
                union select t.assignee_user_id from app.tasks t \
                 where t.project_id = $1 and t.assignee_user_id is not null \
                union select created_by from pr where created_by is not null) \
         select u.id as user_id, u.display_name as name, m.is_freelancer, r.name as role_name, \
                coalesce(u.id = pr.created_by, false) as creator, \
                coalesce(u.id = pr.contact_user_id, false) as contact, \
                r.project_scope = 'all' as reaches_all \
         from people x \
         join app.users u on u.id = x.user_id \
         join app.studio_memberships m on m.user_id = u.id \
         join app.roles r on r.id = m.role_id \
         cross join pr \
         where u.side = 'studio' and u.status <> 'deactivated' \
           and (r.project_scope = 'all' \
                or exists (select 1 from app.project_members pm \
                           where pm.project_id = $1 and pm.user_id = u.id \
                             and pm.role_id is null and pm.status = 'active')) \
         order by creator desc, reaches_all desc, lower(u.display_name), u.id",
    )
    .bind(project.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(id, name, is_freelancer, role_name, creator, contact, reaches_all)| StudioMemberRow {
                user_id: UserId(id),
                name,
                is_freelancer,
                role_name,
                creator,
                contact,
                reaches_all,
            },
        )
        .collect())
}

/// Who leads `project` for the people working on it (UX 10.9): the client's contact at the
/// studio, else whoever made it; an active studio person, or nobody.
pub async fn lead_of(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<(UserId, String)>, sqlx::Error> {
    let row: Option<(Uuid, String)> = sqlx::query_as(
        "select u.id, u.display_name from app.projects p \
         join app.users u on u.id = coalesce(p.contact_user_id, p.created_by) \
                         and u.studio_id = p.studio_id \
         where p.id = $1 and u.side = 'studio' and u.status = 'active'",
    )
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(row.map(|(id, name)| (UserId(id), name)))
}

/// The running projects `user` leads (UX 12.3): those whose client contact they are, and those they
/// made that have no contact. A freelancer leads none (`app.contact_eligible`).
pub async fn led_by(
    conn: &mut PgConnection,
    user: UserId,
) -> Result<Vec<(ProjectId, String)>, sqlx::Error> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "select p.id, p.name from app.projects p \
         where p.archived_at is null \
           and (p.contact_user_id = $1 or (p.contact_user_id is null and p.created_by = $1)) \
         order by lower(p.name), p.id",
    )
    .bind(user.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|(id, n)| (ProjectId(id), n)).collect())
}

/// Whether `user` leads `project`: they created it or are its client contact (D1, the narrowed
/// `version.share`, `db::principal_loader::MEMBERSHIPS`). Locks the project row (as a change of
/// contact does, `crate::contact::set`), so it cannot change until the caller's transaction ends.
pub async fn leads_project(
    conn: &mut PgConnection,
    project: ProjectId,
    user: UserId,
) -> Result<bool, sqlx::Error> {
    let leads: Option<bool> = sqlx::query_scalar(
        "select coalesce(created_by = $2 or contact_user_id = $2, false) from app.projects \
         where id = $1 for update",
    )
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(leads.unwrap_or(false))
}

/// Whether the caller (the session's user) may take colleagues off `project` (owner, B16, 26 Dec
/// 2026): its Lead, as for the Lead's capabilities (`db::roles::LEAD_CAPS`): a role reaching every
/// project, or the project's creator or contact on it as a full member (not a guest); or whoever
/// manages people. An artist on a colleague's project, who may assign its tasks, may not. The
/// database asks the same (`app.current_user_leads_project`, migration 0145), for a removal by
/// direct write and inside `app.release_or_keep_unassigned` (audit 23 Dec, round 6, 6.1).
pub(crate) async fn caller_leads(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.current_user_leads_project($1)")
        .bind(project.as_uuid())
        .fetch_one(conn)
        .await
}

/// Take a studio person off the project by hand: their membership ends (and with it the access
/// of an assigned-scope role) and their milestone and task assignments on the project go.
/// `false` when they had no studio membership of the project, or when the caller is not the
/// project's Lead (`caller_leads`).
pub async fn remove_studio_member(
    conn: &mut PgConnection,
    project: ProjectId,
    user: UserId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    // Assignments are planning rows: changed under the project lock (review S3-5).
    if lock_project(conn, project).await?.is_none() {
        return Ok(false);
    }
    if !caller_leads(conn, project).await? {
        return Ok(false);
    }
    let now = crate::history::after_lock(conn, project, now).await?;
    let changed = sqlx::query(
        "update app.project_members set status = 'removed' \
         where project_id = $1 and user_id = $2 and role_id is null and status = 'active'",
    )
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if changed == 0 {
        return Ok(false);
    }
    // Also on an archived project (XSEC-2): access can always be taken away.
    crate::review_core::allow_access_removal(conn).await?;
    let milestones =
        sqlx::query("delete from app.milestone_assignees where project_id = $1 and user_id = $2")
            .bind(project.as_uuid())
            .bind(user.as_uuid())
            .execute(&mut *conn)
            .await?
            .rows_affected();
    let tasks = sqlx::query(
        "update app.tasks set assignee_user_id = null where project_id = $1 and assignee_user_id = $2",
    )
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .execute(&mut *conn)
    .await?
    .rows_affected();
    crate::assignments::clear_for_user(conn, project, user, now).await?;
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "project_member.removed",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: serde_json::json!({
                "user": user,
                "side": "studio",
                "milestone_assignments_removed": milestones,
                "task_assignments_removed": tasks,
            }),
            at: now,
        },
    )
    .await?;
    Ok(true)
}

/// THE auto-removal rule (review P-4): once `user` has no milestone and no task assignment
/// left on `project`, their studio membership of it ends, so an assigned-scope person loses
/// access with their last assignment. Call it after any write that may remove an assignment
/// (milestone assignees replaced, a task unassigned, reassigned or deleted, a milestone split or
/// deleted). Does nothing while an assignment remains, and never touches a client membership.
///
/// Two people stay (audit 23 Dec, round 3):
/// - The project's creator or contact (its Lead, D1) is never taken off it this way (3.1).
/// - Someone with review work still open on the project (comments passed on to them, a QC check
///   they were asked for: `app.keeps_as_guest`; not a share they asked for, round 4, 7.2) stays as
///   a guest, with a freelancer's rights again (D2), until `app.release_spent_guests` ends it once
///   that work is done (3.2). Audited as `project_member.guest_added` (reason `review_work_open`).
///
/// Only the project's Lead (`caller_leads`) takes a colleague off it this way (owner, B16; audit
/// 23 Dec, round 6, 6.1): when an artist on a colleague's project reassigns or deletes someone
/// else's last task, that person stays on the project as they are (no guest change either). Their
/// own last assignment ends their own membership as before.
///
/// An ended membership is audited as `project_member.released`. Returns whether one ended.
pub async fn release_if_unassigned(
    conn: &mut PgConnection,
    project: ProjectId,
    user: UserId,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    if user != by && !caller_leads(conn, project).await? {
        return Ok(false);
    }
    let unassigned = format!(
        "pm.project_id = $1 and pm.user_id = $2 and pm.role_id is null and pm.status = 'active' \
         and not exists (select 1 from app.milestone_assignees a \
                         where a.project_id = $1 and a.user_id = $2) \
         and not exists (select 1 from app.tasks t \
                         where t.project_id = $1 and t.assignee_user_id = $2) \
         and not {LEADS_IT}"
    );
    let kept = sqlx::query(&format!(
        "update app.project_members pm set guest = true \
         where {unassigned} and not pm.guest and not {REACHES_ALL} \
           and app.keeps_as_guest($1, pm.user_id)"
    ))
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if kept > 0 {
        record(
            conn,
            AuditEntry {
                actor: Some(by),
                preview_of: None,
                action: "project_member.guest_added",
                target_type: "project",
                target_id: Some(project.as_uuid()),
                data: serde_json::json!({ "user": user, "reason": "review_work_open" }),
                at: now,
            },
        )
        .await?;
        return Ok(false);
    }
    let changed = sqlx::query(&format!(
        "update app.project_members pm set status = 'removed' \
         where {unassigned} and not app.keeps_as_guest($1, pm.user_id)"
    ))
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if changed == 0 {
        return Ok(false);
    }
    crate::assignments::clear_for_user(conn, project, user, now).await?;
    record(
        conn,
        AuditEntry {
            actor: Some(by),
            preview_of: None,
            action: "project_member.released",
            target_type: "project",
            target_id: Some(project.as_uuid()),
            data: serde_json::json!({ "user": user, "reason": "no_assignments_left" }),
            at: now,
        },
    )
    .await?;
    Ok(true)
}

/// Whether every id is a studio user work can be assigned to on `today` (studio-local date):
/// not deactivated, and not a freelancer whose access ended before `today` (review P-3 v2).
pub async fn all_assignable(
    conn: &mut PgConnection,
    users: &[Uuid],
    today: NaiveDate,
) -> Result<bool, sqlx::Error> {
    if users.is_empty() {
        return Ok(true);
    }
    let found: i64 = sqlx::query_scalar(
        "select count(distinct u.id) from app.users u \
         join app.studio_memberships m on m.user_id = u.id \
         where u.id = any($1) and u.side = 'studio' and u.status <> 'deactivated' \
           and not (m.is_freelancer and m.access_ends_on < $2)",
    )
    .bind(users)
    .bind(today)
    .fetch_one(conn)
    .await?;
    let mut distinct = users.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    Ok(usize::try_from(found).unwrap_or(0) == distinct.len())
}
