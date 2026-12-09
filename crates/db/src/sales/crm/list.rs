//! Paged, filtered reads of people and companies, and the person page's extras. All filtering,
//! searching and ordering happen in SQL; every search term and filter value is a bound parameter.

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use domain::sales::crm::search::phone_digits;
use domain::sales::ids::{SalesCompanyId, SalesPersonId};
use sqlx::{PgConnection, Postgres, QueryBuilder};
use uuid::Uuid;

/// Most rows of a page.
pub const MAX_LIMIT: i64 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FollowUp {
    Late,
    Today,
    Future,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OwnerFilter {
    #[default]
    Any,
    Is(Uuid),
    Unassigned,
}

#[derive(Debug, Clone, Default)]
pub struct PersonFilter {
    /// Escaped search words (`domain::sales::crm::search::terms`).
    pub terms: Vec<String>,
    pub status: Option<String>,
    pub lane: Option<String>,
    pub list_id: Option<Uuid>,
    pub country: Option<String>,
    pub owner: OwnerFilter,
    pub follow_up: Option<FollowUp>,
    pub parked: Option<bool>,
    /// The caller's today (follow-up dates are calendar days).
    pub today: Option<NaiveDate>,
}

/// Where the next page starts: the previous page's last (lower-cased name, id).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cursor {
    pub key: String,
    pub id: Uuid,
}

/// One row of the People list.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PersonItem {
    pub id: Uuid,
    pub name: String,
    pub job_title: Option<String>,
    pub company_id: Option<Uuid>,
    pub company_name: Option<String>,
    pub status: String,
    pub lane: String,
    pub follow_up_on: Option<NaiveDate>,
    pub follow_up_time: Option<NaiveTime>,
    pub main_phone: Option<String>,
    pub country: Option<String>,
    pub time_zone: Option<String>,
    pub tries: i32,
    pub parked: bool,
    pub last_activity_at: Option<DateTime<Utc>>,
    pub owner_id: Option<Uuid>,
    /// Sort key (lower-cased name); the next cursor is made from the last row's.
    pub sort_key: String,
}

fn page_limit(limit: i64) -> i64 {
    limit.clamp(1, MAX_LIMIT)
}

/// A page of people. `limit + 1` rows are read to know whether another page follows.
pub async fn people(
    conn: &mut PgConnection,
    f: &PersonFilter,
    after: Option<&Cursor>,
    limit: i64,
) -> Result<(Vec<PersonItem>, Option<Cursor>), sqlx::Error> {
    let limit = page_limit(limit);
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new(
        "select p.id, p.name, p.job_title, p.company_id, c.name as company_name, p.status, p.lane, \
           p.follow_up_on, p.follow_up_time, \
           (select ph.e164 from app.sales_phones ph where ph.person_id = p.id and ph.is_main limit 1) as main_phone, \
           p.country::text as country, p.time_zone, p.tries, (p.parked_at is not null) as parked, \
           p.last_activity_at, p.owner_id, lower(p.name) as sort_key \
         from app.sales_people p left join app.sales_companies c on c.id = p.company_id \
         where true",
    );
    for term in &f.terms {
        let like = format!("%{term}%");
        q.push(" and p.id in (select id from app.sales_people where lower(name) like ")
            .push_bind(like.clone())
            .push(
                " escape '\\' union select id from app.sales_people where lower(email::text) like ",
            )
            .push_bind(like.clone())
            .push(
                " escape '\\' union select p2.id from app.sales_people p2 \
             join app.sales_companies c2 on c2.id = p2.company_id where lower(c2.name) like ",
            )
            .push_bind(like)
            .push(" escape '\\'");
        if let Some(digits) = phone_digits(term) {
            q.push(" union select person_id from app.sales_phones where e164 like ")
                .push_bind(format!("%{digits}%"));
        }
        q.push(")");
    }
    if let Some(s) = &f.status {
        q.push(" and p.status = ").push_bind(s.clone());
    }
    if let Some(l) = &f.lane {
        q.push(" and p.lane = ").push_bind(l.clone());
    }
    if let Some(l) = f.list_id {
        q.push(" and p.list_id = ").push_bind(l);
    }
    if let Some(c) = &f.country {
        q.push(" and p.country = ").push_bind(c.clone());
    }
    match f.owner {
        OwnerFilter::Any => {}
        OwnerFilter::Is(o) => {
            q.push(" and p.owner_id = ").push_bind(o);
        }
        OwnerFilter::Unassigned => {
            q.push(" and p.owner_id is null");
        }
    }
    if let (Some(fu), Some(today)) = (f.follow_up, f.today) {
        match fu {
            FollowUp::Late => q.push(" and p.follow_up_on < ").push_bind(today),
            FollowUp::Today => q.push(" and p.follow_up_on = ").push_bind(today),
            FollowUp::Future => q.push(" and p.follow_up_on > ").push_bind(today),
            FollowUp::None => q.push(" and p.follow_up_on is null"),
        };
    }
    match f.parked {
        Some(true) => {
            q.push(" and p.parked_at is not null");
        }
        Some(false) => {
            q.push(" and p.parked_at is null");
        }
        None => {}
    }
    if let Some(c) = after {
        q.push(" and (lower(p.name), p.id) > (")
            .push_bind(c.key.clone())
            .push(", ")
            .push_bind(c.id)
            .push(")");
    }
    q.push(" order by lower(p.name), p.id limit ")
        .push_bind(limit + 1);
    let mut rows: Vec<PersonItem> = q.build_query_as().fetch_all(conn).await?;
    let next = if rows.len() as i64 > limit {
        rows.truncate(limit as usize);
        rows.last().map(|r| Cursor {
            key: r.sort_key.clone(),
            id: r.id,
        })
    } else {
        None
    };
    Ok((rows, next))
}

/// One row of the Companies list.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct CompanyItem {
    pub id: Uuid,
    pub name: String,
    pub website: Option<String>,
    pub location: Option<String>,
    pub country: Option<String>,
    pub segment: Option<String>,
    pub sub_segment: Option<String>,
    pub owner_id: Option<Uuid>,
    pub client_company_id: Option<Uuid>,
    pub people_count: i64,
    pub sort_key: String,
}

/// A page of companies, by name.
pub async fn companies(
    conn: &mut PgConnection,
    terms: &[String],
    owner: OwnerFilter,
    after: Option<&Cursor>,
    limit: i64,
) -> Result<(Vec<CompanyItem>, Option<Cursor>), sqlx::Error> {
    let limit = page_limit(limit);
    let mut q: QueryBuilder<Postgres> = QueryBuilder::new(
        "select c.id, c.name, c.website, c.location, c.country::text as country, c.segment, \
           c.sub_segment, c.owner_id, c.client_company_id, \
           (select count(*) from app.sales_people p where p.company_id = c.id) as people_count, \
           lower(c.name) as sort_key \
         from app.sales_companies c where true",
    );
    for term in terms {
        q.push(" and lower(c.name) like ")
            .push_bind(format!("%{term}%"))
            .push(" escape '\\'");
    }
    match owner {
        OwnerFilter::Any => {}
        OwnerFilter::Is(o) => {
            q.push(" and c.owner_id = ").push_bind(o);
        }
        OwnerFilter::Unassigned => {
            q.push(" and c.owner_id is null");
        }
    }
    if let Some(c) = after {
        q.push(" and (lower(c.name), c.id) > (")
            .push_bind(c.key.clone())
            .push(", ")
            .push_bind(c.id)
            .push(")");
    }
    q.push(" order by lower(c.name), c.id limit ")
        .push_bind(limit + 1);
    let mut rows: Vec<CompanyItem> = q.build_query_as().fetch_all(conn).await?;
    let next = if rows.len() as i64 > limit {
        rows.truncate(limit as usize);
        rows.last().map(|r| Cursor {
            key: r.sort_key.clone(),
            id: r.id,
        })
    } else {
        None
    };
    Ok((rows, next))
}

/// Someone else at the same company.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Colleague {
    pub id: Uuid,
    pub name: String,
    pub job_title: Option<String>,
    pub status: String,
    pub main_phone: Option<String>,
}

/// The other people at a company (at most 200, by name), optionally leaving `except` out.
pub async fn company_people(
    conn: &mut PgConnection,
    company: SalesCompanyId,
    except: Option<SalesPersonId>,
) -> Result<Vec<Colleague>, sqlx::Error> {
    sqlx::query_as(
        "select p.id, p.name, p.job_title, p.status, \
           (select ph.e164 from app.sales_phones ph where ph.person_id = p.id and ph.is_main limit 1) as main_phone \
         from app.sales_people p \
         where p.company_id = $1 and ($2::uuid is null or p.id <> $2) \
         order by lower(p.name), p.id limit 200",
    )
    .bind(company.as_uuid())
    .bind(except.map(|p| p.as_uuid()))
    .fetch_all(conn)
    .await
}

/// The person page's extras: company and list names, the number of calls.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PersonExtras {
    pub company_name: Option<String>,
    pub list_name: Option<String>,
    pub calls: i64,
}

pub async fn person_extras(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<Option<PersonExtras>, sqlx::Error> {
    sqlx::query_as(
        "select c.name as company_name, l.name as list_name, \
           (select count(*) from app.sales_calls k where k.person_id = p.id) as calls \
         from app.sales_people p \
         left join app.sales_companies c on c.id = p.company_id \
         left join app.sales_lists l on l.id = p.list_id \
         where p.id = $1",
    )
    .bind(person.as_uuid())
    .fetch_optional(conn)
    .await
}
