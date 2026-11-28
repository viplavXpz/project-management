//! Project reads. Every function expects a connection carrying the caller's RLS context
//! (run it inside `db::tx::with_user`), so rows the caller cannot see are simply absent.
//!
//! Studio and client audiences have separate row types and separate queries: the client
//! queries never select `code`, the company or any member, so the data is removed rather
//! than hidden by the serializer.

use domain::ids::ProjectId;
use sqlx::PgConnection;
use uuid::Uuid;

/// A project as studio users see it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct StudioProject {
    pub id: Uuid,
    pub code: String,
    pub name: String,
    pub client_company_name: String,
}

/// A project as client users see it: id and name only.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ClientProject {
    pub id: Uuid,
    pub name: String,
}

const STUDIO_SELECT: &str = "select p.id, p.code, p.name, c.name as client_company_name \
     from app.projects p \
     join app.client_companies c on c.id = p.client_company_id and c.studio_id = p.studio_id";

pub async fn list_studio(conn: &mut PgConnection) -> Result<Vec<StudioProject>, sqlx::Error> {
    sqlx::query_as(&format!("{STUDIO_SELECT} order by p.name, p.id"))
        .fetch_all(conn)
        .await
}

pub async fn get_studio(
    conn: &mut PgConnection,
    id: ProjectId,
) -> Result<Option<StudioProject>, sqlx::Error> {
    sqlx::query_as(&format!("{STUDIO_SELECT} where p.id = $1"))
        .bind(id.as_uuid())
        .fetch_optional(conn)
        .await
}

pub async fn list_client(conn: &mut PgConnection) -> Result<Vec<ClientProject>, sqlx::Error> {
    sqlx::query_as("select id, name from app.projects order by name, id")
        .fetch_all(conn)
        .await
}

pub async fn get_client(
    conn: &mut PgConnection,
    id: ProjectId,
) -> Result<Option<ClientProject>, sqlx::Error> {
    sqlx::query_as("select id, name from app.projects where id = $1")
        .bind(id.as_uuid())
        .fetch_optional(conn)
        .await
}
