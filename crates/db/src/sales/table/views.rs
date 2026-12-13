//! Saved views (`app.sales_views`) and the view each person used last (`app.sales_view_last`).
//! Row rules do the sharing: a person reads their own views and the team's, writes their own,
//! and writes the team's only with the sales settings right (the API passes that as
//! `can_settings`, and the policy says the same). No view ever grants rows: filters run as the
//! caller.

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::table::view::{Known, MAX_VIEWS};
use serde_json::Value;
use sqlx::PgConnection;
use uuid::Uuid;

/// One `app.sales_views` row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct ViewRow {
    pub id: Uuid,
    /// Null: a team view.
    pub owner_id: Option<Uuid>,
    pub table_name: String,
    pub name: String,
    pub view: Value,
    pub position: i32,
    pub starts_here: bool,
    pub updated_at: DateTime<Utc>,
}

const COLS: &str = "id, owner_id, table_name, name, view, position, starts_here, updated_at";

#[derive(Debug, thiserror::Error)]
pub enum ViewFail {
    /// Not there, or someone else's personal view (404).
    #[error("not found")]
    NotFound,
    /// A team view without the settings right, or sharing without it (403).
    #[error("forbidden")]
    Forbidden,
    /// 30 views of that kind on that table already (422 `too_many_views`).
    #[error("too_many_views")]
    TooMany { team: bool },
    /// The name is in use (409 `name_taken`).
    #[error("name_taken")]
    NameTaken,
    /// `starts_here` on a view that is not a team view (422 `invalid_view`).
    #[error("not a team view")]
    NotTeam,
    #[error(transparent)]
    Db(#[from] sqlx::Error),
}

fn name_clash(e: &sqlx::Error) -> bool {
    e.as_database_error().is_some_and(|d| {
        matches!(
            d.constraint(),
            Some("sales_views_own_name_idx" | "sales_views_team_name_idx")
        )
    })
}

fn map_db(e: sqlx::Error) -> ViewFail {
    if name_clash(&e) {
        ViewFail::NameTaken
    } else {
        ViewFail::Db(e)
    }
}

/// The views of `table` the caller sees: their own by position, then the team's by position.
pub async fn list(conn: &mut PgConnection, table: &str) -> Result<Vec<ViewRow>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COLS} from app.sales_views where table_name = $1 \
         order by (owner_id is null), position, created_at, id"
    ))
    .bind(table)
    .fetch_all(conn)
    .await
}

/// One view the caller sees.
pub async fn get(conn: &mut PgConnection, id: Uuid) -> Result<Option<ViewRow>, sqlx::Error> {
    sqlx::query_as(&format!("select {COLS} from app.sales_views where id = $1"))
        .bind(id)
        .fetch_optional(conn)
        .await
}

/// The view the caller used last on `table`, when it still exists and they still see it.
pub async fn last_view(
    conn: &mut PgConnection,
    user: UserId,
    table: &str,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select v.id from app.sales_view_last l join app.sales_views v on v.id = l.view_id \
         where l.user_id = $1 and l.table_name = $2 and v.table_name = $2",
    )
    .bind(user.as_uuid())
    .bind(table)
    .fetch_optional(conn)
    .await
}

/// Remember (or, with `None`, forget) the view the caller used last. The view must be their
/// own or a team view of that table.
pub async fn set_last(
    conn: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    table: &str,
    view: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<(), ViewFail> {
    if let Some(v) = view {
        let ok: bool = sqlx::query_scalar(
            "select exists (select 1 from app.sales_views where id = $1 and table_name = $2)",
        )
        .bind(v)
        .bind(table)
        .fetch_one(&mut *conn)
        .await?;
        if !ok {
            return Err(ViewFail::NotFound);
        }
    }
    sqlx::query(
        "insert into app.sales_view_last (user_id, studio_id, table_name, view_id, updated_at) \
         values ($1, $2, $3, $4, $5) \
         on conflict (user_id, table_name) do update set view_id = $4, updated_at = $5",
    )
    .bind(user.as_uuid())
    .bind(studio.as_uuid())
    .bind(table)
    .bind(view)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

async fn count_of(
    conn: &mut PgConnection,
    table: &str,
    owner: Option<Uuid>,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.sales_views \
         where table_name = $1 and owner_id is not distinct from $2",
    )
    .bind(table)
    .bind(owner)
    .fetch_one(conn)
    .await
}

async fn name_taken(
    conn: &mut PgConnection,
    table: &str,
    owner: Option<Uuid>,
    name: &str,
    except: Option<Uuid>,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar(
        "select exists (select 1 from app.sales_views \
         where table_name = $1 and owner_id is not distinct from $2 \
           and lower(btrim(name)) = lower(btrim($3)) and ($4::uuid is null or id <> $4))",
    )
    .bind(table)
    .bind(owner)
    .bind(name)
    .bind(except)
    .fetch_one(conn)
    .await
}

async fn next_position(
    conn: &mut PgConnection,
    table: &str,
    owner: Option<Uuid>,
) -> Result<i32, sqlx::Error> {
    sqlx::query_scalar(
        "select coalesce(max(position) + 1, 0) from app.sales_views \
         where table_name = $1 and owner_id is not distinct from $2",
    )
    .bind(table)
    .bind(owner)
    .fetch_one(conn)
    .await
}

/// A new view, last in its list. `team` needs `can_settings`.
#[allow(clippy::too_many_arguments)]
pub async fn create(
    conn: &mut PgConnection,
    studio: StudioId,
    user: UserId,
    table: &str,
    name: &str,
    view: &Value,
    team: bool,
    can_settings: bool,
    now: DateTime<Utc>,
) -> Result<ViewRow, ViewFail> {
    if team && !can_settings {
        return Err(ViewFail::Forbidden);
    }
    let owner = (!team).then(|| user.as_uuid());
    if count_of(conn, table, owner).await? >= MAX_VIEWS {
        return Err(ViewFail::TooMany { team });
    }
    if name_taken(conn, table, owner, name, None).await? {
        return Err(ViewFail::NameTaken);
    }
    let position = next_position(conn, table, owner).await?;
    sqlx::query_as(&format!(
        "insert into app.sales_views (studio_id, owner_id, table_name, name, view, position, \
           created_at, updated_at) values ($1, $2, $3, $4, $5, $6, $7, $7) returning {COLS}"
    ))
    .bind(studio.as_uuid())
    .bind(owner)
    .bind(table)
    .bind(name)
    .bind(view)
    .bind(position)
    .bind(now)
    .fetch_one(conn)
    .await
    .map_err(map_db)
}

/// What a PATCH changes.
#[derive(Debug, Clone, Default)]
pub struct ViewPatch {
    pub name: Option<String>,
    pub view: Option<Value>,
    pub team: Option<bool>,
    pub starts_here: Option<bool>,
    pub position: Option<i32>,
}

/// Change a view the caller sees. Only the owner changes a personal view (anyone else does not
/// see it: `NotFound`); a team view needs `can_settings` (`Forbidden`).
pub async fn update(
    conn: &mut PgConnection,
    user: UserId,
    id: Uuid,
    p: &ViewPatch,
    can_settings: bool,
    now: DateTime<Utc>,
) -> Result<ViewRow, ViewFail> {
    let row = get(conn, id).await?.ok_or(ViewFail::NotFound)?;
    let is_team = row.owner_id.is_none();
    if is_team && !can_settings {
        return Err(ViewFail::Forbidden);
    }
    // A personal view is the caller's alone (row rules hide anyone else's).
    if !is_team && row.owner_id != Some(user.as_uuid()) {
        return Err(ViewFail::NotFound);
    }
    let want_team = p.team.unwrap_or(is_team);
    if want_team != is_team && !can_settings {
        return Err(ViewFail::Forbidden);
    }
    if p.starts_here.is_some() && !can_settings {
        return Err(ViewFail::Forbidden);
    }
    if p.starts_here == Some(true) && !want_team {
        return Err(ViewFail::NotTeam);
    }
    let owner = (!want_team).then(|| user.as_uuid());
    let name = p.name.clone().unwrap_or_else(|| row.name.clone());
    let moved = want_team != is_team;
    if (moved || p.name.is_some())
        && name_taken(conn, &row.table_name, owner, &name, Some(id)).await?
    {
        return Err(ViewFail::NameTaken);
    }
    let mut position = p.position.unwrap_or(row.position);
    if moved {
        if count_of(conn, &row.table_name, owner).await? >= MAX_VIEWS {
            return Err(ViewFail::TooMany { team: want_team });
        }
        if p.position.is_none() {
            position = next_position(conn, &row.table_name, owner).await?;
        }
    }
    let starts_here = if !want_team {
        false
    } else {
        p.starts_here.unwrap_or(row.starts_here)
    };
    if starts_here {
        sqlx::query(
            "update app.sales_views set starts_here = false \
             where table_name = $1 and owner_id is null and starts_here and id <> $2",
        )
        .bind(&row.table_name)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query_as(&format!(
        "update app.sales_views set owner_id = $2, name = $3, view = $4, position = $5, \
           starts_here = $6, updated_at = $7 where id = $1 returning {COLS}"
    ))
    .bind(id)
    .bind(owner)
    .bind(&name)
    .bind(p.view.clone().unwrap_or_else(|| row.view.clone()))
    .bind(position)
    .bind(starts_here)
    .bind(now)
    .fetch_one(conn)
    .await
    .map_err(map_db)
}

/// Delete a view. Same rights as [`update`].
pub async fn delete(
    conn: &mut PgConnection,
    user: UserId,
    id: Uuid,
    can_settings: bool,
) -> Result<(), ViewFail> {
    let row = get(conn, id).await?.ok_or(ViewFail::NotFound)?;
    match row.owner_id {
        None if !can_settings => return Err(ViewFail::Forbidden),
        Some(o) if o != user.as_uuid() => return Err(ViewFail::NotFound),
        _ => {}
    }
    sqlx::query("delete from app.sales_views where id = $1")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// What still exists, for cleaning a view on read. Reps are read only for a caller who sees
/// every owner (a rep's own views cannot name an owner).
pub async fn known_values(
    conn: &mut PgConnection,
    studio: StudioId,
    sees_all: bool,
) -> Result<Known, sqlx::Error> {
    let status: Vec<(String, String)> = sqlx::query_as(
        "select lower(code), lower(short_code) from app.sales_statuses \
         where studio_id = app.sales_studio_id()",
    )
    .fetch_all(&mut *conn)
    .await?;
    let lists: Vec<String> = sqlx::query_scalar("select id::text from app.sales_lists")
        .fetch_all(&mut *conn)
        .await?;
    let reps = if sees_all {
        Some(
            crate::sales::access::sales_reps(conn, studio)
                .await?
                .into_iter()
                .map(|r| r.user_id.as_uuid().to_string())
                .collect(),
        )
    } else {
        None
    };
    Ok(Known {
        statuses: Some(status.into_iter().flat_map(|(a, b)| [a, b]).collect()),
        reps,
        lists: Some(lists.into_iter().collect()),
    })
}
