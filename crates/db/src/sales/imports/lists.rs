//! Import lists: their counts, their priority and their names (design 9.2, 10.2).
//!
//! The Imports page (the owner, 27 Dec 2026) shows three groups, all from [`with_counts`]: the
//! calling order (lists with fresh leads left to hand out), "Used up" (none left, by the top-up
//! pool's own conditions, so an empty list is used up too) and "Archived". The group is worked
//! out on every read, never stored: a used-up list that gets fresh leads again is back in the
//! order by itself. Its priority is never touched on the way down or back, so it returns at the
//! place it had among the lists around it (the page reorders the lists in the order by swapping
//! the slots they hold, leaving the used-up and archived lists' slots where they are). A new list
//! goes to the very top; a list that is added to keeps its place.

use chrono::{DateTime, Utc};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::sales::day::topup::fresh_lead;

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
    /// Leads the top-up could still hand out, by the pool's own conditions (any market).
    pub fresh_left: i64,
    /// When the list was archived; `None` while it is not.
    pub archived_at: Option<DateTime<Utc>>,
}

/// Where a list shows on the Imports page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListSection {
    /// In the calling order: fresh leads are left to hand out.
    Order,
    /// Nothing left to hand out (an empty list too). Back in the order once it has fresh leads.
    UsedUp,
    /// Archived: out of the order, hands out nothing.
    Archived,
}

impl ListSection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Order => "order",
            Self::UsedUp => "used_up",
            Self::Archived => "archived",
        }
    }
}

impl ListWithCounts {
    /// The list's group: archived first, then used up when no fresh lead is left.
    pub fn section(&self) -> ListSection {
        if self.archived_at.is_some() {
            ListSection::Archived
        } else if self.fresh_left == 0 {
            ListSection::UsedUp
        } else {
            ListSection::Order
        }
    }
}

/// Every list of the studio in priority order (archived and used-up lists too, in their places),
/// with its counts. One grouped query: the fresh count is a filter on the same join.
pub async fn with_counts(conn: &mut PgConnection) -> Result<Vec<ListWithCounts>, sqlx::Error> {
    sqlx::query_as(concat!(
        "select l.id, l.name, l.priority, l.source, l.created_at, \
           count(p.id) as people, \
           count(p.id) filter (where p.owner_id is null) as unassigned, \
           count(p.id) filter (where p.last_call_at is not null) as called, \
           count(p.id) filter (where p.lane = 'meeting') as meetings, \
           l.market, count(p.id) filter (where p.market <> l.market) as other_market, \
           count(p.id) filter (where ",
        fresh_lead!(),
        ") as fresh_left, \
           l.archived_at \
         from app.sales_lists l \
         left join app.sales_people p on p.list_id = l.id and p.studio_id = l.studio_id \
         where l.studio_id = app.sales_studio_id() \
         group by l.id order by l.priority, l.name, l.id",
    ))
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

/// Archive a list (`true`) or bring it back (`false`). Its priority stays, so an unarchived list
/// returns to its place. Archiving again keeps the first time. `false` when there is no such list.
pub async fn set_archived(
    conn: &mut PgConnection,
    id: Uuid,
    archived: bool,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let r = sqlx::query(
        "update app.sales_lists \
         set archived_at = case when $2 then coalesce(archived_at, $3) end \
         where id = $1 and studio_id = app.sales_studio_id()",
    )
    .bind(id)
    .bind(archived)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(r.rows_affected() == 1)
}

/// The list of this name, made in `market` at the top of the order when there is none (a list
/// that is there keeps its place). Returns its id; `None` when a list of that name is of the
/// other market (a list belongs to one market, 22 Dec 2026).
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
    // New lists go to the top of the order (the owner, 27 Dec 2026): above every list, used-up
    // and archived ones too, so none of them comes back above it.
    sqlx::query_scalar(
        "insert into app.sales_lists (studio_id, name, priority, source, created_at, market) \
         values (app.sales_studio_id(), $1, \
                 coalesce((select min(priority) from app.sales_lists \
                           where studio_id = app.sales_studio_id()), 20) - 10, $2, $3, $4) \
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
