//! Undo an import: remove the people it made that nobody has touched (no call, no entry of
//! their own on the timeline, nothing a rep changed by hand). A finished import and one that
//! failed half-way can both be undone.

use chrono::{DateTime, Utc};
use domain::sales::live::SalesTopic;
use sqlx::PgConnection;
use uuid::Uuid;

use super::jobs::ImportJob;
use crate::sales::live;

/// What an undo did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Undone {
    /// People removed (made by the import, never contacted).
    pub removed: i64,
    /// People made by the import who stay: someone called, wrote or noted them since.
    pub kept: i64,
    /// Companies the import made that are gone with their people.
    pub companies_removed: i64,
}

/// Remove the people this job created that have no call, nothing on their timeline but what the
/// import and an assignment put there, and no field or number a rep changed by hand. People it only found again are left as they are
/// (what was filled in is not taken back). Marks the job `undone`.
pub async fn undo(
    conn: &mut PgConnection,
    job: &ImportJob,
    now: DateTime<Utc>,
) -> Result<Undone, sqlx::Error> {
    super::write::lock_imports(&mut *conn, job.studio()).await?;
    let (created, removable) = split(conn, job.id).await?;
    // The decisions made in this import's review are forgotten with it.
    sqlx::query("delete from app.sales_import_memory where job_id = $1")
        .bind(job.id)
        .execute(&mut *conn)
        .await?;
    let removed = sqlx::query("delete from app.sales_people where id = any($1)")
        .bind(&removable)
        .execute(&mut *conn)
        .await?
        .rows_affected() as i64;
    let made: Vec<Uuid> =
        sqlx::query_scalar("select company_id from app.sales_import_companies where job_id = $1")
            .bind(job.id)
            .fetch_all(&mut *conn)
            .await?;
    let companies_removed = i64::from(
        sqlx::query_scalar::<_, i32>("select app.company_delete_unused($1)")
            .bind(&made)
            .fetch_one(&mut *conn)
            .await?,
    );
    sqlx::query(
        "update app.sales_import_jobs set state = 'undone', finished_at = coalesce(finished_at, $2) \
         where id = $1",
    )
    .bind(job.id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    live::hint_all(conn, job.studio(), SalesTopic::Board, None).await?;
    Ok(Undone {
        removed,
        kept: created.len() as i64 - removed,
        companies_removed,
    })
}

/// The people the job made, and which of them nobody has touched.
async fn split(conn: &mut PgConnection, job: Uuid) -> Result<(Vec<Uuid>, Vec<Uuid>), sqlx::Error> {
    let created: Vec<Uuid> = sqlx::query_scalar(
        "select person_id from app.sales_people_imports where job_id = $1 and created",
    )
    .bind(job)
    .fetch_all(&mut *conn)
    .await?;
    let removable: Vec<Uuid> = sqlx::query_scalar(
        "select p.id from app.sales_people p where p.id = any($1) \
           and cardinality(p.hand_edited) = 0 \
           and not exists (select 1 from app.sales_calls c where c.person_id = p.id) \
           and not exists (select 1 from app.sales_timeline t where t.person_id = p.id \
                           and t.kind <> 'owner' and t.ref_id is distinct from $2)",
    )
    .bind(&created)
    .bind(job)
    .fetch_all(&mut *conn)
    .await?;
    Ok((created, removable))
}

/// What an undo would do now: `(removable, kept)`.
pub async fn preview(conn: &mut PgConnection, job: &ImportJob) -> Result<(i64, i64), sqlx::Error> {
    let (created, removable) = split(conn, job.id).await?;
    Ok((
        removable.len() as i64,
        (created.len() - removable.len()) as i64,
    ))
}

/// People of the job, in id order after `after`; `created` picks the made or the found-again.
pub async fn people(
    conn: &mut PgConnection,
    job: Uuid,
    created: bool,
    after: Option<Uuid>,
    limit: i64,
) -> Result<Vec<PersonLine>, sqlx::Error> {
    sqlx::query_as(
        "select p.id, p.name, c.name as company_name, p.status, p.owner_id, \
           (select ph.e164 from app.sales_phones ph where ph.person_id = p.id \
            order by ph.is_main desc, ph.created_at, ph.id limit 1) as phone \
         from app.sales_people_imports pi \
         join app.sales_people p on p.id = pi.person_id \
         left join app.companies c on c.id = p.company_id \
         where pi.job_id = $1 and pi.created = $2 and ($3::uuid is null or pi.person_id > $3) \
         order by pi.person_id limit $4",
    )
    .bind(job)
    .bind(created)
    .bind(after)
    .bind(limit.clamp(1, 200))
    .fetch_all(conn)
    .await
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PersonLine {
    pub id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    pub status: String,
    pub owner_id: Option<Uuid>,
    pub phone: Option<String>,
}
