//! Import lists: their counts, their priority and their names (design 9.2, 10.2).

use chrono::{DateTime, Utc};
use sqlx::PgConnection;
use uuid::Uuid;

/// A list with what it holds.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ListWithCounts {
    pub id: Uuid,
    pub name: String,
    pub priority: i32,
    pub source: String,
    pub created_at: DateTime<Utc>,
    pub people: i64,
    pub unassigned: i64,
    pub called: i64,
    pub meetings: i64,
    /// `india` or `international` (22 Dec 2026).
    pub market: String,
    /// Leads in the list of the other market (they arrived before the list's market changed,
    /// or kept theirs when it did).
    pub other_market: i64,
}

/// Every list of the studio in priority order, with its counts.
pub async fn with_counts(conn: &mut PgConnection) -> Result<Vec<ListWithCounts>, sqlx::Error> {
    sqlx::query_as(
        "select l.id, l.name, l.priority, l.source, l.created_at, \
           count(p.id) as people, \
           count(p.id) filter (where p.owner_id is null) as unassigned, \
           count(p.id) filter (where p.last_call_at is not null) as called, \
           count(p.id) filter (where p.lane = 'meeting') as meetings, \
           l.market, count(p.id) filter (where p.market <> l.market) as other_market \
         from app.sales_lists l \
         left join app.sales_people p on p.list_id = l.id and p.studio_id = l.studio_id \
         where l.studio_id = app.sales_studio_id() \
         group by l.id order by l.priority, l.name, l.id",
    )
    .fetch_all(conn)
    .await
}

/// Put the lists in the order given: priority 10, 20, 30 and so on. Lists not named keep their
/// relative order after the named ones. Returns how many lists were renumbered.
pub async fn set_order(conn: &mut PgConnection, ids: &[Uuid]) -> Result<u64, sqlx::Error> {
    let r = sqlx::query(
        "with ordered as ( \
           select l.id, row_number() over ( \
             order by coalesce(array_position($1::uuid[], l.id), 1000000), l.priority, l.name, l.id \
           ) as rn \
           from app.sales_lists l where l.studio_id = app.sales_studio_id()) \
         update app.sales_lists l set priority = ordered.rn * 10 \
         from ordered where l.id = ordered.id",
    )
    .bind(ids)
    .execute(conn)
    .await?;
    Ok(r.rows_affected())
}

#[derive(Debug, thiserror::Error)]
pub enum RenameError {
    /// No such list (answer 404).
    #[error("not found")]
    NotFound,
    /// Another list has that name (answer 409).
    #[error("name taken")]
    NameTaken,
    #[error(transparent)]
    Db(sqlx::Error),
}

/// Rename a list.
pub async fn rename(conn: &mut PgConnection, id: Uuid, name: &str) -> Result<(), RenameError> {
    match sqlx::query("update app.sales_lists set name = $2 where id = $1")
        .bind(id)
        .bind(name)
        .execute(conn)
        .await
    {
        Ok(r) if r.rows_affected() == 1 => Ok(()),
        Ok(_) => Err(RenameError::NotFound),
        Err(e)
            if e.as_database_error()
                .is_some_and(|d| d.is_unique_violation()) =>
        {
            Err(RenameError::NameTaken)
        }
        Err(e) => Err(RenameError::Db(e)),
    }
}

/// The list of this name, made in `market` when there is none. Returns its id; `None` when a
/// list of that name is of the other market (a list belongs to one market, 22 Dec 2026).
pub async fn ensure(
    conn: &mut PgConnection,
    name: &str,
    source: &str,
    market: domain::sales::market::Market,
    now: DateTime<Utc>,
) -> Result<Option<Uuid>, sqlx::Error> {
    if let Some((id, m)) = sqlx::query_as::<_, (Uuid, String)>(
        "select id, market from app.sales_lists where studio_id = app.sales_studio_id() and name = $1",
    )
    .bind(name)
    .fetch_optional(&mut *conn)
    .await?
    {
        return Ok((m == market.as_str()).then_some(id));
    }
    // New lists go to the end of the order.
    sqlx::query_scalar(
        "insert into app.sales_lists (studio_id, name, priority, source, created_at, market) \
         values (app.sales_studio_id(), $1, \
                 coalesce((select max(priority) from app.sales_lists \
                           where studio_id = app.sales_studio_id()), 0) + 10, $2, $3, $4) \
         returning id",
    )
    .bind(name)
    .bind(source)
    .bind(now)
    .bind(market.as_str())
    .fetch_one(conn)
    .await
    .map(Some)
}
