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
    let projects: Vec<Uuid> = sqlx::query_scalar(
        "select project_id from app.project_members where user_id = $1 and status = 'active'",
    )
    .bind(user_id.as_uuid())
    .fetch_all(&mut *conn)
    .await?;
    let memberships = projects
        .into_iter()
        .map(|p| (ProjectId(p), role.clone()))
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
