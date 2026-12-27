//! Build the request [`Principal`] from the database, fresh on every call (no caching), so a
//! capability or membership change applies on the user's next request.

use std::collections::HashMap;

use chrono::NaiveDate;
use domain::capability::{Cap, CapSet};
use domain::clock::{Clock, end_of_day_ist};
use domain::ids::{ProjectId, RoleId, StudioId, UserId};
use domain::principal::{Principal, ProjectScope, RoleGrant, Side};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::users::{AccountStatus, parse_side};

/// Load `user_id`'s principal, or `None` when the user does not exist, is not active
/// (invited or deactivated), is a studio user without a studio role, or is a freelancer whose
/// access ended (`clock.now() > end_of_day_ist(access_ends_on)`).
///
/// `conn` must carry the RLS context of `user_id` (run it inside `db::tx::with_user(pool,
/// user_id, ..)`); without it every row is invisible and the result is `None`.
/// `preview_of` is always `None`; a preview caller sets it.
pub async fn load_principal(
    conn: &mut PgConnection,
    user_id: UserId,
    clock: &dyn Clock,
) -> Result<Option<Principal>, sqlx::Error> {
    let user: Option<(Uuid, String, String)> =
        sqlx::query_as("select studio_id, side, status from app.users where id = $1")
            .bind(user_id.as_uuid())
            .fetch_optional(&mut *conn)
            .await?;
    let Some((studio, side, status)) = user else {
        return Ok(None);
    };
    if AccountStatus::parse(&status) != Some(AccountStatus::Active) {
        return Ok(None);
    }
    let Some(side) = parse_side(&side) else {
        return Ok(None);
    };
    let studio_id = StudioId(studio);

    match side {
        Side::Studio => load_studio(conn, user_id, studio_id, clock).await,
        Side::Client => load_client(conn, user_id, studio_id).await,
    }
}

/// The active project memberships of the users `$1`: (user, project, is a guest, leads the
/// project). "Leads" is the project's creator or its contact.
pub(crate) const MEMBERSHIPS: &str = "select pm.user_id, pm.project_id, pm.guest, \
         coalesce(p.created_by = pm.user_id or p.contact_user_id = pm.user_id, false) \
     from app.project_members pm join app.projects p on p.id = pm.project_id \
     where pm.user_id = any($1) and pm.status = 'active'";

/// What a studio role gives on one project it is on (owner, 23 Dec 2026: audit D1, D2; 26 Dec: B16;
/// 27 Dec: B19).
///
/// - A guest (someone on the project only to QC a draft or for work passed on to them) gets no
///   more than a freelancer would, less brief files ([`crate::roles::GUEST_CAPS`]), and never
///   shares, not even a draft they made themselves (owner, B3; `app.artist_may_share`): the
///   project's Lead shares it.
/// - The Lead's powers ([`crate::roles::LEAD_CAPS`]: sharing, settings, archiving, the plan, the
///   client's decisions and people, extra rounds, rounds not counted, and since B19 the agreed
///   dates, the client-visible note and the watermark) are the Lead's: on a project
///   it reaches only because they are on it, a role holds them only where the person created the
///   project or is its contact. Artists keep full control of their own projects (9 Dec 2026), and
///   keep drafts, comments and tasks on everyone else's. A role that reaches every project (Admin,
///   Lead Artist) is never narrowed.
///
/// `app.current_user_has_project_cap` (migration 0142) decides the same in the database.
pub fn project_grant(role: &RoleGrant, guest: bool, leads: bool) -> RoleGrant {
    if role.scope == ProjectScope::All {
        return role.clone();
    }
    let caps = role
        .caps
        .iter()
        .filter(|c| !guest || crate::roles::GUEST_CAPS.contains(c))
        .filter(|c| !crate::roles::LEAD_CAPS.contains(c) || (leads && !guest))
        .collect();
    RoleGrant {
        role_id: role.role_id,
        caps,
        scope: role.scope,
    }
}

fn caps_from_keys<'a>(keys: impl IntoIterator<Item = &'a str>) -> CapSet {
    // Keys not in the catalogue (none should exist) grant nothing.
    keys.into_iter().filter_map(Cap::from_key).collect()
}

async fn load_studio(
    conn: &mut PgConnection,
    user_id: UserId,
    studio_id: StudioId,
    clock: &dyn Clock,
) -> Result<Option<Principal>, sqlx::Error> {
    let membership: Option<(Uuid, bool, Option<NaiveDate>, Option<String>)> = sqlx::query_as(
        "select m.role_id, m.is_freelancer, m.access_ends_on, r.project_scope \
         from app.studio_memberships m \
         join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id \
         where m.user_id = $1 and m.studio_id = $2 and r.side = 'studio'",
    )
    .bind(user_id.as_uuid())
    .bind(studio_id.as_uuid())
    .fetch_optional(&mut *conn)
    .await?;
    // One role per person (migration 0089): a user with a sales grant has no studio membership
    // and loads with `studio_role: None` and their `sales_role`.
    let Some((role_id, is_freelancer, access_ends_on, scope)) = membership else {
        let sales_role = load_sales_grant(conn, user_id, studio_id).await?;
        return Ok(sales_role.map(|grant| Principal {
            user_id,
            studio_id,
            side: Side::Studio,
            studio_role: None,
            memberships: HashMap::new(),
            preview_of: None,
            sales_role: Some(grant),
        }));
    };
    if is_freelancer {
        match access_ends_on {
            Some(day) if clock.now() <= end_of_day_ist(day) => {}
            _ => return Ok(None),
        }
    }
    let scope = match scope.as_deref() {
        Some("all") => ProjectScope::All,
        Some("assigned") => ProjectScope::Assigned,
        _ => return Ok(None),
    };
    let keys: Vec<String> =
        sqlx::query_scalar("select cap_key from app.role_capabilities where role_id = $1")
            .bind(role_id)
            .fetch_all(&mut *conn)
            .await?;
    let role = RoleGrant {
        role_id: RoleId(role_id),
        caps: caps_from_keys(keys.iter().map(String::as_str)),
        scope,
    };
    let projects: Vec<(Uuid, Uuid, bool, bool)> = sqlx::query_as(MEMBERSHIPS)
        .bind(vec![user_id.as_uuid()])
        .fetch_all(&mut *conn)
        .await?;
    let memberships = projects
        .into_iter()
        .map(|(_, p, guest, leads)| (ProjectId(p), project_grant(&role, guest, leads)))
        .collect();
    Ok(Some(Principal {
        user_id,
        studio_id,
        side: Side::Studio,
        studio_role: Some(role),
        memberships,
        preview_of: None,
        sales_role: None,
    }))
}

/// The user's sales grant (role, its capabilities), if any. Sales roles reach no project; the
/// scope is recorded as `All` (the role row's own scope).
async fn load_sales_grant(
    conn: &mut PgConnection,
    user_id: UserId,
    studio_id: StudioId,
) -> Result<Option<RoleGrant>, sqlx::Error> {
    let rows: Vec<(Uuid, Option<String>)> = sqlx::query_as(
        "select g.role_id, rc.cap_key          from app.sales_grants g          join app.roles r on r.id = g.role_id and r.studio_id = g.studio_id and r.area = 'sales'          left join app.role_capabilities rc on rc.role_id = g.role_id          where g.user_id = $1 and g.studio_id = $2",
    )
    .bind(user_id.as_uuid())
    .bind(studio_id.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let Some((role_id, _)) = rows.first() else {
        return Ok(None);
    };
    Ok(Some(RoleGrant {
        role_id: RoleId(*role_id),
        caps: caps_from_keys(rows.iter().filter_map(|(_, k)| k.as_deref())),
        scope: ProjectScope::All,
    }))
}

async fn load_client(
    conn: &mut PgConnection,
    user_id: UserId,
    studio_id: StudioId,
) -> Result<Option<Principal>, sqlx::Error> {
    let rows: Vec<(Uuid, Uuid, Option<String>)> = sqlx::query_as(
        "select pm.project_id, pm.role_id, rc.cap_key \
         from app.project_members pm \
         join app.roles r on r.id = pm.role_id and r.studio_id = pm.studio_id \
         left join app.role_capabilities rc on rc.role_id = r.id \
         where pm.user_id = $1 and pm.studio_id = $2 and pm.status = 'active' \
           and r.side = 'client'",
    )
    .bind(user_id.as_uuid())
    .bind(studio_id.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let mut memberships: HashMap<ProjectId, RoleGrant> = HashMap::new();
    for (project, role, cap) in rows {
        let grant = memberships
            .entry(ProjectId(project))
            .or_insert_with(|| RoleGrant {
                role_id: RoleId(role),
                caps: CapSet::new(),
                scope: ProjectScope::Assigned,
            });
        if let Some(cap) = cap.as_deref().and_then(Cap::from_key) {
            grant.caps.insert(cap);
        }
    }
    Ok(Some(Principal {
        user_id,
        studio_id,
        side: Side::Client,
        studio_role: None,
        memberships,
        preview_of: None,
        sales_role: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roles::BUILTIN_ROLES;

    fn artist() -> RoleGrant {
        let role = BUILTIN_ROLES.iter().find(|r| r.key == "artist").unwrap();
        RoleGrant {
            role_id: RoleId::new(),
            caps: role.caps().into_iter().collect(),
            scope: ProjectScope::Assigned,
        }
    }

    /// D1 and B16: an artist holds the Lead's powers on the projects they lead (created, or are
    /// the contact of) only; drafts, comments and tasks everywhere they are.
    #[test]
    fn only_the_projects_lead_holds_the_leads_powers() {
        let role = artist();
        let own = project_grant(&role, false, true);
        assert_eq!(own, role, "their own project: everything");
        let other = project_grant(&role, false, false);
        for cap in crate::roles::LEAD_CAPS {
            assert!(
                role.caps.contains(*cap),
                "the built-in Artist holds {cap:?}"
            );
            assert!(!other.caps.contains(*cap), "a colleague's project: {cap:?}");
        }
        for cap in [
            Cap::VersionUpload,
            Cap::CommentCreate,
            Cap::CommentAssign,
            Cap::TaskEdit,
            Cap::TaskAssign,
            Cap::MilestoneEdit,
        ] {
            assert!(other.caps.contains(cap), "nothing else changes: {cap:?}");
        }
        // B19: the agreed dates, the client-visible note and the watermark are the Lead's.
        for cap in [
            Cap::DateChangeRequest,
            Cap::StudioNotePost,
            Cap::WatermarkManage,
        ] {
            assert!(own.caps.contains(cap), "their own project: {cap:?}");
            assert!(!other.caps.contains(cap), "a colleague's project: {cap:?}");
        }
        assert_eq!(
            other.caps.len() + crate::roles::LEAD_CAPS.len(),
            role.caps.len()
        );
        // A role that reaches every project is never narrowed.
        let all = RoleGrant {
            scope: ProjectScope::All,
            ..role.clone()
        };
        assert_eq!(project_grant(&all, true, false), all);
    }

    /// D2: a guest holds what a freelancer would, whatever their role, less brief files, which
    /// the API refuses them (round 6, 6.6).
    #[test]
    fn a_guest_holds_a_freelancers_rights() {
        let guest = project_grant(&artist(), true, true);
        let mut caps: Vec<Cap> = guest.caps.iter().collect();
        caps.sort();
        let mut free = crate::roles::GUEST_CAPS.to_vec();
        free.sort();
        assert_eq!(caps, free);
        assert!(!guest.caps.contains(Cap::BriefUpload));
    }
}
