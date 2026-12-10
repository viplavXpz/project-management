//! The sales team (Sales settings > Team): every active studio-side person with their one role,
//! and "Takes leads" for Admins (migration 0089). Roles themselves are changed in Admin > People
//! (`db::users::set_role`); the old per-person sales role here (`sales.role_changed` in the
//! history) is gone.

use chrono::{DateTime, Utc};
use domain::ids::UserId;
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{self, AuditEntry};

/// An active studio-side person (not a freelancer) and their one role.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct TeamRow {
    pub user_id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub role_id: Option<Uuid>,
    pub role_name: Option<String>,
    /// The built-in key (`admin`, `lead`, `sales_rep`, ...), `None` for a custom role.
    pub role_key: Option<String>,
    /// `studio` or `sales`.
    pub role_area: Option<String>,
    /// Admins only: whether they take leads.
    pub takes_leads: Option<bool>,
}

/// Every active studio-side person of the context's studio who is not a freelancer, by name.
pub async fn team(conn: &mut PgConnection) -> Result<Vec<TeamRow>, sqlx::Error> {
    sqlx::query_as(
        "select u.id as user_id, u.display_name as name, u.email::text as email, \
                coalesce(m.role_id, g.role_id) as role_id, \
                coalesce(r.name, gr.name) as role_name, \
                coalesce(r.builtin_key, gr.builtin_key) as role_key, \
                case when m.role_id is not null then 'studio' \
                     when g.role_id is not null then 'sales' end as role_area, \
                case when r.builtin_key = 'admin' then \
                     exists (select 1 from app.sales_takes_leads t where t.user_id = u.id) \
                end as takes_leads \
         from app.users u \
         left join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id \
         left join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id \
         left join app.sales_grants g on g.user_id = u.id and g.studio_id = u.studio_id \
         left join app.roles gr on gr.id = g.role_id and gr.studio_id = g.studio_id \
         where u.studio_id = app.current_studio_id() and u.side = 'studio' \
           and u.status = 'active' and not coalesce(m.is_freelancer, false) \
         order by u.display_name, u.id",
    )
    .fetch_all(conn)
    .await
}

/// What [`set_takes_leads`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TakesLeads {
    /// Not an active Admin of the context's studio.
    NotFound,
    /// Turning it off would leave them owning open leads they can no longer hold. The caller
    /// rolls the transaction back.
    MoveLeadsFirst,
    Set {
        on: bool,
    },
}

/// Turn "Takes leads" on or off for `user`, an active Admin. Needs `sales.settings` (the
/// database refuses anyone else). Audited as `sales.takes_leads_changed` `{on}` when it changed.
pub async fn set_takes_leads(
    conn: &mut PgConnection,
    actor: UserId,
    user: Uuid,
    on: bool,
    now: DateTime<Utc>,
) -> Result<TakesLeads, sqlx::Error> {
    let admin: bool = sqlx::query_scalar(
        "select exists (select 1 from app.users u \
         join app.studio_memberships m on m.user_id = u.id and m.studio_id = u.studio_id \
         join app.roles r on r.id = m.role_id and r.studio_id = m.studio_id \
         where u.id = $1 and u.studio_id = app.current_studio_id() and u.status = 'active' \
           and r.builtin_key = 'admin' and not m.is_freelancer)",
    )
    .bind(user)
    .fetch_one(&mut *conn)
    .await?;
    if !admin {
        return Ok(TakesLeads::NotFound);
    }
    let changed = if on {
        sqlx::query(
            "insert into app.sales_takes_leads (user_id, studio_id, created_at) \
             values ($1, app.current_studio_id(), $2) on conflict (user_id) do nothing",
        )
        .bind(user)
        .bind(now)
        .execute(&mut *conn)
        .await?
        .rows_affected()
    } else {
        sqlx::query("delete from app.sales_takes_leads where user_id = $1")
            .bind(user)
            .execute(&mut *conn)
            .await?
            .rows_affected()
    };
    if !on && changed > 0 && crate::sales::access::strands_leads(conn, UserId(user)).await? {
        return Ok(TakesLeads::MoveLeadsFirst);
    }
    if changed > 0 {
        audit::record(
            conn,
            AuditEntry {
                actor: Some(actor),
                preview_of: None,
                action: "sales.takes_leads_changed",
                target_type: "user",
                target_id: Some(user),
                data: json!({ "on": on }),
                at: now,
            },
        )
        .await?;
    }
    Ok(TakesLeads::Set { on })
}
