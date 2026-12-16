//! Companies: one record from prospect to client (migration 0097, design "One company record").
//!
//! `app.companies` is the company; `app.company_sales` its sales part (segment, notes, the
//! Twenty id), which only Admins and sales read. Row-level security decides what a context sees;
//! every write goes through a definer function of 0097 that holds the rule. A function's refusal
//! (`company_not_found`, 42501) reads as [`Fail::NotFound`]: never "it exists but not for you".

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::{PgConnection, Postgres, QueryBuilder};
use uuid::Uuid;

use crate::versions::sqlstate_is;

/// A company as anyone who may see it sees it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Company {
    pub id: Uuid,
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    /// `None`: a prospect.
    pub client_since: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    /// The facts of 0103 (Apollo's free answer, or a person's own since 0104).
    pub linkedin_url: Option<String>,
    pub phone: Option<String>,
    pub founded_year: Option<i16>,
    pub naics_code: Option<String>,
    pub sic_code: Option<String>,
}

impl Company {
    pub fn is_client(&self) -> bool {
        self.client_since.is_some()
    }
}

/// The sales part, for Admins and sales only.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CompanySales {
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    pub notes: Option<String>,
    pub twenty_id: Option<String>,
    pub updated_at: DateTime<Utc>,
}

const COMPANY_COLS: &str = "c.id, c.name, c.website, c.location, c.country::text as country, \
     c.client_since, c.created_at, c.updated_at, c.linkedin_url, c.phone, c.founded_year, \
     c.naics_code, c.sic_code";

/// Prospect (no project yet) or client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Prospect,
    Client,
}

impl Stage {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "prospect" => Some(Stage::Prospect),
            "client" => Some(Stage::Client),
            _ => None,
        }
    }
}

/// What a list asks for.
#[derive(Debug, Clone, Default)]
pub struct Filter<'a> {
    pub stage: Option<Stage>,
    /// Part of the name (any letter case).
    pub q: Option<&'a str>,
    /// After this (lower-case name, id), as the previous page ended.
    pub after: Option<(String, Uuid)>,
    pub limit: i64,
}

/// One row of a list.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CompanyItem {
    pub id: Uuid,
    pub name: String,
    pub client_since: Option<DateTime<Utc>>,
    pub location: Option<String>,
    pub country: Option<String>,
    /// How many reps have people there (as far as the caller sees people): sales readers only.
    pub rep_count: i64,
    pub people_count: i64,
}

/// The companies the context sees, by name. Returns the page and, when there is more, the
/// (lower-case name, id) to continue after.
pub async fn list(
    conn: &mut PgConnection,
    f: &Filter<'_>,
) -> Result<(Vec<CompanyItem>, Option<(String, Uuid)>), sqlx::Error> {
    let limit = f.limit.clamp(1, 200);
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new(
        "select c.id, c.name, c.client_since, c.location, c.country::text as country, \
                coalesce(agg.reps, 0) as rep_count, coalesce(agg.people, 0) as people_count \
         from app.companies c \
         left join lateral (select count(distinct p.owner_id) as reps, count(*) as people \
                            from app.sales_people p where p.company_id = c.id) agg on true \
         where true",
    );
    match f.stage {
        Some(Stage::Prospect) => {
            q.push(" and c.client_since is null");
        }
        Some(Stage::Client) => {
            q.push(" and c.client_since is not null");
        }
        None => {}
    }
    if let Some(t) = f.q.map(str::trim).filter(|t| !t.is_empty()) {
        q.push(" and lower(c.name) like ")
            .push_bind(like_of(&t.to_lowercase()))
            .push(" escape '\\'");
    }
    if let Some((name, id)) = &f.after {
        q.push(" and (lower(c.name), c.id) > (")
            .push_bind(name.clone())
            .push(", ")
            .push_bind(*id)
            .push(")");
    }
    q.push(" order by lower(c.name), c.id limit ")
        .push_bind(limit + 1);
    let mut rows: Vec<CompanyItem> = q.build_query_as().fetch_all(conn).await?;
    let next = if rows.len() as i64 > limit {
        rows.truncate(limit as usize);
        rows.last().map(|r| (r.name.to_lowercase(), r.id))
    } else {
        None
    };
    Ok((rows, next))
}

fn like_of(t: &str) -> String {
    let mut out = String::from("%");
    for c in t.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('%');
    out
}

/// The company and, when the caller may read it, its sales part. `None`: not there, or not
/// the caller's to see.
pub async fn get(
    conn: &mut PgConnection,
    id: Uuid,
) -> Result<Option<(Company, Option<CompanySales>)>, sqlx::Error> {
    let company: Option<Company> = sqlx::query_as(&format!(
        "select {COMPANY_COLS} from app.companies c where c.id = $1"
    ))
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(company) = company else {
        return Ok(None);
    };
    let sales: Option<CompanySales> = sqlx::query_as(
        "select segment, sub_segment, notes, twenty_id, updated_at \
         from app.company_sales where company_id = $1",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?;
    Ok(Some((company, sales)))
}

/// Does the caller reach this company through sales (a person of theirs there, one they added,
/// or all of sales)?
pub async fn reaches_through_sales(conn: &mut PgConnection, id: Uuid) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select app.company_visible_to_sales($1)")
        .bind(id)
        .fetch_one(conn)
        .await
}

/// The client with that name (any letter case), if the context sees one.
pub async fn client_by_name(
    conn: &mut PgConnection,
    name: &str,
) -> Result<Option<Company>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COMPANY_COLS} from app.companies c \
         where c.client_since is not null and lower(c.name) = lower(btrim($1))"
    ))
    .bind(name)
    .fetch_optional(conn)
    .await
}

/// Every visible company named `name` (any letter case): clients first, then the oldest.
pub async fn named(conn: &mut PgConnection, name: &str) -> Result<Vec<Company>, sqlx::Error> {
    sqlx::query_as(&format!(
        "select {COMPANY_COLS} from app.companies c where lower(c.name) = lower(btrim($1)) \
         order by c.client_since is null, c.created_at, c.id"
    ))
    .bind(name)
    .fetch_all(conn)
    .await
}

/// Why a write was refused.
#[derive(Debug, thiserror::Error)]
pub enum Fail {
    /// Not there, or not the caller's to change (404).
    #[error("not found")]
    NotFound,
    /// Another client has the name (409 `name_taken`).
    #[error("name_taken")]
    NameTaken,
    /// An empty name (422 `invalid_name`).
    #[error("invalid_name")]
    InvalidName,
    #[error(transparent)]
    Db(sqlx::Error),
}

/// Run one write function inside a savepoint: a refusal (`name_taken`, `company_not_found`)
/// leaves the caller's transaction usable, so it can answer, or look the other company up.
async fn guarded<T, F>(conn: &mut PgConnection, f: F) -> Result<T, Fail>
where
    F: AsyncFnOnce(&mut PgConnection) -> Result<T, sqlx::Error>,
{
    sqlx::query("savepoint company_write")
        .execute(&mut *conn)
        .await?;
    match f(&mut *conn).await {
        Ok(v) => {
            sqlx::query("release savepoint company_write")
                .execute(&mut *conn)
                .await?;
            Ok(v)
        }
        Err(e) => {
            sqlx::query("rollback to savepoint company_write")
                .execute(&mut *conn)
                .await?;
            Err(e.into())
        }
    }
}

impl From<sqlx::Error> for Fail {
    fn from(e: sqlx::Error) -> Self {
        if sqlstate_is(&e, "42501") {
            Fail::NotFound
        } else if sqlstate_is(&e, "23505") {
            Fail::NameTaken
        } else if sqlstate_is(&e, "22023") {
            Fail::InvalidName
        } else {
            Fail::Db(e)
        }
    }
}

/// A new company.
#[derive(Debug, Clone, Default)]
pub struct NewCompany {
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    /// A client from the start (the studio, for a project); else a prospect (sales).
    pub as_client: bool,
}

pub async fn create(
    conn: &mut PgConnection,
    new: &NewCompany,
    now: DateTime<Utc>,
) -> Result<Uuid, Fail> {
    guarded(conn, async |c| {
        sqlx::query_scalar("select app.company_create($1, $2, $3, $4, $5, $6)")
            .bind(&new.name)
            .bind(&new.website)
            .bind(&new.location)
            .bind(&new.country)
            .bind(new.as_client)
            .bind(now)
            .fetch_one(c)
            .await
    })
    .await
}

pub async fn rename(
    conn: &mut PgConnection,
    id: Uuid,
    name: &str,
    now: DateTime<Utc>,
) -> Result<(), Fail> {
    guarded(conn, async |c| {
        sqlx::query("select app.company_rename($1, $2, $3)")
            .bind(id)
            .bind(name)
            .bind(now)
            .execute(c)
            .await
            .map(|_| ())
    })
    .await
}

/// Website, location and country, all three as they should be.
pub async fn set_details(
    conn: &mut PgConnection,
    id: Uuid,
    website: Option<&str>,
    location: Option<&str>,
    country: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), Fail> {
    guarded(conn, async |c| {
        sqlx::query("select app.company_details($1, $2, $3, $4, $5)")
            .bind(id)
            .bind(website)
            .bind(location)
            .bind(country)
            .bind(now)
            .execute(c)
            .await
            .map(|_| ())
    })
    .await
}

/// LinkedIn, switchboard and founded year, all three as they should be (0104).
pub async fn set_facts(
    conn: &mut PgConnection,
    id: Uuid,
    linkedin_url: Option<&str>,
    phone: Option<&str>,
    founded_year: Option<i16>,
    now: DateTime<Utc>,
) -> Result<(), Fail> {
    guarded(conn, async |c| {
        sqlx::query("select app.company_facts_set($1, $2, $3, $4, $5)")
            .bind(id)
            .bind(linkedin_url)
            .bind(phone)
            .bind(founded_year.map(i32::from))
            .bind(now)
            .execute(c)
            .await
            .map(|_| ())
    })
    .await
}

/// Segment, sub-segment and notes, all three as they should be.
pub async fn set_sales(
    conn: &mut PgConnection,
    id: Uuid,
    segment: Option<&str>,
    sub_segment: Option<&str>,
    notes: Option<&str>,
    now: DateTime<Utc>,
) -> Result<(), Fail> {
    guarded(conn, async |c| {
        sqlx::query("select app.company_sales_set($1, $2, $3, $4, $5)")
            .bind(id)
            .bind(segment)
            .bind(sub_segment)
            .bind(notes)
            .bind(now)
            .execute(c)
            .await
            .map(|_| ())
    })
    .await
}

/// Make it a client (once). True when it was a prospect until now.
pub async fn mark_client(
    conn: &mut PgConnection,
    id: Uuid,
    now: DateTime<Utc>,
) -> Result<bool, Fail> {
    guarded(conn, async |c| {
        sqlx::query_scalar("select app.company_mark_client($1, $2)")
            .bind(id)
            .bind(now)
            .fetch_one(c)
            .await
    })
    .await
}

/// Merge `remove` into `keep`; the people moved.
pub async fn merge(
    conn: &mut PgConnection,
    keep: Uuid,
    remove: Uuid,
    now: DateTime<Utc>,
) -> Result<i32, Fail> {
    guarded(conn, async |c| {
        sqlx::query_scalar("select app.company_merge($1, $2, $3)")
            .bind(keep)
            .bind(remove)
            .bind(now)
            .fetch_one(c)
            .await
    })
    .await
}

/// Groups of companies that look like one (same name ignoring letter case and spaces): the
/// sales lead and Admins only (empty for anyone else).
pub async fn duplicates(conn: &mut PgConnection) -> Result<Vec<(String, Vec<Uuid>)>, sqlx::Error> {
    sqlx::query_as("select name_key, ids from app.company_duplicates()")
        .fetch_all(conn)
        .await
}

/// A project as sales sees it: name, stage and delivery date (no way into it).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct SalesProject {
    pub project_id: Uuid,
    pub name: String,
    pub delivery_on: Option<chrono::NaiveDate>,
    /// `setting_up`, `in_production` or `delivered`.
    pub state: String,
}

pub async fn projects_for_sales(
    conn: &mut PgConnection,
    id: Uuid,
) -> Result<Vec<SalesProject>, sqlx::Error> {
    sqlx::query_as("select project_id, name, delivery_on, state from app.company_projects($1)")
        .bind(id)
        .fetch_all(conn)
        .await
}

/// Someone at the company who works with another rep: their name, job title and rep only.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Colleague {
    pub name: String,
    pub job_title: Option<String>,
    pub rep_name: Option<String>,
}

pub async fn colleagues(conn: &mut PgConnection, id: Uuid) -> Result<Vec<Colleague>, sqlx::Error> {
    sqlx::query_as("select name, job_title, rep_name from app.sales_company_colleagues($1)")
        .bind(id)
        .fetch_all(conn)
        .await
}

/// The company a person in sales means by `name` (a client first, then the oldest prospect),
/// whoever works it.
pub async fn find_for_sales(
    conn: &mut PgConnection,
    name: &str,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar("select app.sales_company_find($1)")
        .bind(name)
        .fetch_one(conn)
        .await
}

/// Take the company's lock until the transaction ends (onboarding and merging take it, in id
/// order when two are involved).
pub async fn lock(conn: &mut PgConnection, id: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended('company:' || $1::text, 0))")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// A JSON summary of a company for audit entries.
pub fn audit_data(c: &Company) -> Value {
    serde_json::json!({ "name": c.name, "client": c.is_client() })
}

/// A project of the company as the studio reads it (row-level security decides which): its id,
/// code, name, stage in short (as [`projects_for_sales`]) and delivery date.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct StudioProject {
    pub project_id: Uuid,
    pub code: Option<String>,
    pub name: String,
    pub delivery_on: Option<chrono::NaiveDate>,
    pub state: String,
}

pub async fn projects_for_studio(
    conn: &mut PgConnection,
    id: Uuid,
) -> Result<Vec<StudioProject>, sqlx::Error> {
    sqlx::query_as(
        "select p.id as project_id, p.code, p.name, \
                (select coalesce(m.agreed_date, m.planned_end) from app.milestones m \
                 where m.project_id = p.id and m.kind = 'delivery' \
                 order by m.position desc limit 1) as delivery_on, \
                case \
                    when exists (select 1 from app.milestones m where m.project_id = p.id \
                                   and m.kind = 'delivery' and m.status = 'done') \
                         and exists (select 1 from app.milestones m where m.project_id = p.id \
                                       and m.agreed_date is not null) then 'delivered' \
                    when exists (select 1 from app.milestones m where m.project_id = p.id \
                                   and m.agreed_date is not null) then 'in_production' \
                    else 'setting_up' \
                end as state \
         from app.projects p where p.client_company_id = $1 \
         order by p.created_at desc, p.id",
    )
    .bind(id)
    .fetch_all(conn)
    .await
}
