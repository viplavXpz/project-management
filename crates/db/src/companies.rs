//! Client companies. Studio users only (`project.create` in the API); clients never reach them.

use chrono::{DateTime, Utc};
use sqlx::PgConnection;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Company {
    pub id: Uuid,
    pub name: String,
}

pub async fn list(conn: &mut PgConnection) -> Result<Vec<Company>, sqlx::Error> {
    sqlx::query_as("select id, name from app.client_companies order by lower(name), id")
        .fetch_all(conn)
        .await
}

/// The company with that name (any letter case), if the studio has one.
pub async fn by_name(conn: &mut PgConnection, name: &str) -> Result<Option<Company>, sqlx::Error> {
    sqlx::query_as("select id, name from app.client_companies where lower(name) = lower($1)")
        .bind(name)
        .fetch_optional(conn)
        .await
}

/// Create a company; `None` when the studio already has one with that name (any letter case).
pub async fn create(
    conn: &mut PgConnection,
    name: &str,
    now: DateTime<Utc>,
) -> Result<Option<Company>, sqlx::Error> {
    sqlx::query_as(
        "insert into app.client_companies (id, studio_id, name, created_at) \
         values ($1, app.current_studio_id(), $2, $3) \
         on conflict do nothing returning id, name",
    )
    .bind(Uuid::now_v7())
    .bind(name)
    .bind(now)
    .fetch_optional(conn)
    .await
}
