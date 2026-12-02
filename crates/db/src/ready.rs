//! "I'm done" (UX redesign S1): a client member tells the client leads they finished commenting.
//! Only between client people: nothing goes to the audit log or the history, which the studio
//! reads (`app.notify_client_ready`, migration 0043, writes the message itself).

use chrono::{DateTime, Utc};
use domain::ids::{ProjectId, UserId, VersionId};
use domain::review::client_may_comment;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::review_core::review_facts;
use crate::versions::{Outcome, lock_media_project};

/// The client leads other than the caller, by name: active people who can send or approve
/// whatever the project's send mode (`app.client_leads`). Client context only.
pub async fn leads(
    conn: &mut PgConnection,
    project: ProjectId,
) -> Result<Vec<(UserId, String)>, sqlx::Error> {
    let rows: Vec<(Uuid, String)> =
        sqlx::query_as("select user_id, name from app.client_leads($1)")
            .bind(project.as_uuid())
            .fetch_all(conn)
            .await?;
    Ok(rows.into_iter().map(|(id, n)| (UserId(id), n)).collect())
}

/// When the caller last told their leads about `version`.
pub async fn last_told(
    conn: &mut PgConnection,
    version: VersionId,
    me: UserId,
) -> Result<Option<DateTime<Utc>>, sqlx::Error> {
    sqlx::query_scalar(
        "select told_at from app.ready_notices where version_id = $1 and user_id = $2",
    )
    .bind(version.as_uuid())
    .bind(me.as_uuid())
    .fetch_optional(conn)
    .await
}

/// Who said "I'm done" on `version` and wrote nothing unsent since (client context): someone who
/// started another comment is writing again.
pub async fn done_people(
    conn: &mut PgConnection,
    version: VersionId,
) -> Result<Vec<(UserId, String)>, sqlx::Error> {
    let rows: Vec<(Uuid, Option<String>)> = sqlx::query_as(
        "select r.user_id, u.display_name from app.ready_notices r \
         left join app.users u on u.id = r.user_id \
         where r.version_id = $1 and not exists ( \
             select 1 from app.comments c where c.version_id = r.version_id \
               and c.author_id = r.user_id and c.side = 'client' and c.status = 'pending' \
               and c.deleted_at is null and c.updated_at > r.done_at) \
         order by lower(u.display_name), r.user_id",
    )
    .bind(version.as_uuid())
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, n)| {
            let name = n.unwrap_or_else(|| crate::comments::FORMER_MEMBER.to_string());
            (UserId(id), name)
        })
        .collect())
}

/// Tell the client leads; `Done(false)` when the caller did in the last 12 hours. Refusals: those
/// of `client_may_comment`, and `no_client_lead` when nobody else at the client can act on it.
/// The caller holds `comment.create`.
pub async fn tell(
    conn: &mut PgConnection,
    project: ProjectId,
    version: VersionId,
    now: DateTime<Utc>,
) -> Result<Outcome<bool>, sqlx::Error> {
    if lock_media_project(conn, project).await?.is_none() {
        return Ok(Outcome::NotFound);
    }
    let belongs: bool = sqlx::query_scalar(
        "select exists (select 1 from app.versions where id = $1 and project_id = $2)",
    )
    .bind(version.as_uuid())
    .bind(project.as_uuid())
    .fetch_one(&mut *conn)
    .await?;
    let (true, Some(facts)) = (belongs, review_facts(conn, version).await?) else {
        return Ok(Outcome::NotFound);
    };
    if let Err(code) = client_may_comment(&facts) {
        return Ok(Outcome::Refused(code));
    }
    if leads(conn, project).await?.is_empty() {
        return Ok(Outcome::Refused("no_client_lead"));
    }
    let told: bool = sqlx::query_scalar("select app.notify_client_ready($1, $2)")
        .bind(version.as_uuid())
        .bind(now)
        .fetch_one(conn)
        .await?;
    Ok(Outcome::Done(told))
}
