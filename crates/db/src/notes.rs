//! The one-line studio note on a project. Each post is a row; the newest is current, and an
//! empty body clears the note.

use chrono::{DateTime, Utc};
use domain::ids::{ProjectId, UserId};
use sqlx::PgConnection;

/// Post a note (at most 200 characters; the database enforces it). An empty body clears it.
pub async fn post(
    conn: &mut PgConnection,
    project: ProjectId,
    body: &str,
    by: UserId,
    now: DateTime<Utc>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.studio_notes (studio_id, project_id, body, posted_by, posted_at) \
         values (app.current_studio_id(), $1, $2, $3, $4)",
    )
    .bind(project.as_uuid())
    .bind(body)
    .bind(by.as_uuid())
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// The current note of every project the caller can see, keyed by project id.
pub async fn current_all(
    conn: &mut PgConnection,
) -> Result<std::collections::HashMap<uuid::Uuid, (String, DateTime<Utc>)>, sqlx::Error> {
    let rows: Vec<(uuid::Uuid, String, DateTime<Utc>)> = sqlx::query_as(
        "select distinct on (project_id) project_id, body, posted_at from app.studio_notes \
         order by project_id, posted_at desc, id desc",
    )
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|(_, body, _)| !body.is_empty())
        .map(|(project, body, at)| (project, (body, at)))
        .collect())
}

/// The current note and when it was posted, if there is one.
pub async fn current(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Option<(String, DateTime<Utc>)>, sqlx::Error> {
    let latest: Option<(String, DateTime<Utc>)> = sqlx::query_as(
        "select body, posted_at from app.studio_notes where project_id = $1 \
         order by posted_at desc, id desc limit 1",
    )
    .bind(project.as_uuid())
    .fetch_optional(conn)
    .await?;
    Ok(latest.filter(|(body, _)| !body.is_empty()))
}
