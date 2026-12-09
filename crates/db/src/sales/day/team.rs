//! Giving and taking sales roles (foundation review I6, lane B's task B9). Only someone who
//! holds `users.manage` and every capability of the role may write a grant; the database
//! refuses anyone else (`app.sales_may_grant`).

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::audit::{self, AuditEntry};

/// The two sales roles that can be given.
pub const ROLES: [&str; 2] = ["sales_rep", "sales_lead"];

/// An active studio-side person and their sales role (a built-in key), if any.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct TeamRow {
    pub user_id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub role: Option<String>,
}

/// Every active studio-side person of the context's studio, by name.
pub async fn team(conn: &mut PgConnection) -> Result<Vec<TeamRow>, sqlx::Error> {
    sqlx::query_as(
        "select u.id as user_id, u.display_name as name, u.email::text as email, \
                r.builtin_key as role \
         from app.users u \
         left join app.sales_grants g on g.user_id = u.id \
         left join app.roles r on r.id = g.role_id \
         where u.studio_id = app.current_studio_id() and u.side = 'studio' and u.status = 'active' \
         order by u.display_name, u.id",
    )
    .fetch_all(conn)
    .await
}

/// What [`set_role`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoleChange {
    /// No such active studio-side person, or the context may not give or take the role.
    NotFound,
    Changed {
        from: Option<String>,
        to: Option<String>,
    },
}

fn refused(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .and_then(|d| d.code())
        .is_some_and(|c| c == "42501")
}

/// Give `user` the sales role `role` (a key of [`ROLES`]), or take it away (`None`). Audited
/// as `sales.role_changed` with the old and new roles.
pub async fn set_role(
    conn: &mut PgConnection,
    actor: UserId,
    user: Uuid,
    role: Option<&str>,
    now: DateTime<Utc>,
) -> Result<RoleChange, sqlx::Error> {
    let found: Option<Uuid> = sqlx::query_scalar(
        "select id from app.users where id = $1 and studio_id = app.current_studio_id() \
         and side = 'studio' and status = 'active'",
    )
    .bind(user)
    .fetch_optional(&mut *conn)
    .await?;
    if found.is_none() {
        return Ok(RoleChange::NotFound);
    }
    let from: Option<String> = sqlx::query_scalar(
        "select r.builtin_key from app.sales_grants g join app.roles r on r.id = g.role_id \
         where g.user_id = $1",
    )
    .bind(user)
    .fetch_optional(&mut *conn)
    .await?
    .flatten();
    let had_grant: bool =
        sqlx::query_scalar("select exists (select 1 from app.sales_grants where user_id = $1)")
            .bind(user)
            .fetch_one(&mut *conn)
            .await?;
    if from.as_deref() == role && (role.is_some() || !had_grant) {
        return Ok(RoleChange::Changed {
            from: from.clone(),
            to: from,
        });
    }
    match role {
        None => {
            let gone = sqlx::query("delete from app.sales_grants where user_id = $1")
                .bind(user)
                .execute(&mut *conn)
                .await?;
            if gone.rows_affected() == 0 {
                return Ok(RoleChange::NotFound);
            }
            // No longer in sales: their Google grant, if any, is revoked and forgotten.
            let studio: Uuid = sqlx::query_scalar("select app.current_studio_id()")
                .fetch_one(&mut *conn)
                .await?;
            let job = crate::sales::google::connections::FORGET_JOB;
            crate::sales::jobs::enqueue(
                conn,
                StudioId(studio),
                job,
                &json!({ "user_id": user }),
                &format!("{job}:{user}:{}", now.timestamp_micros()),
                now,
            )
            .await?;
        }
        Some(key) => {
            let role_id: Option<Uuid> = sqlx::query_scalar(
                "select id from app.roles where studio_id = app.current_studio_id() \
                 and builtin_key = $1 and area = 'sales'",
            )
            .bind(key)
            .fetch_optional(&mut *conn)
            .await?;
            let Some(role_id) = role_id else {
                return Ok(RoleChange::NotFound);
            };
            // A refusal aborts the statement; a savepoint keeps the transaction usable.
            sqlx::query("savepoint sales_role")
                .execute(&mut *conn)
                .await?;
            let written = sqlx::query(
                "insert into app.sales_grants (user_id, studio_id, role_id, created_at) \
                 values ($1, app.current_studio_id(), $2, $3) \
                 on conflict (user_id) do update set role_id = excluded.role_id",
            )
            .bind(user)
            .bind(role_id)
            .bind(now)
            .execute(&mut *conn)
            .await;
            match written {
                Ok(_) => {
                    sqlx::query("release savepoint sales_role")
                        .execute(&mut *conn)
                        .await?;
                }
                Err(e) if refused(&e) => {
                    sqlx::query("rollback to savepoint sales_role")
                        .execute(&mut *conn)
                        .await?;
                    return Ok(RoleChange::NotFound);
                }
                Err(e) => return Err(e),
            }
        }
    }
    let to = role.map(str::to_string);
    audit::record(
        conn,
        AuditEntry {
            actor: Some(actor),
            preview_of: None,
            action: "sales.role_changed",
            target_type: "user",
            target_id: Some(user),
            data: json!({ "from": from, "to": to }),
            at: now,
        },
    )
    .await?;
    Ok(RoleChange::Changed { from, to })
}
