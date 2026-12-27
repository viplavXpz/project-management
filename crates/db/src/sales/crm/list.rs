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
    /// The rep who booked the meeting, when the lead went to the closer.
    pub sdr_id: Option<Uuid>,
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
           p.last_activity_at, p.owner_id, p.sdr_id, lower(p.name) as sort_key \
         from app.sales_people p left join app.companies c on c.id = p.company_id \
         where true",
    );
    // Name, email, company name or part of a number: matched through the trigram indexes by a
    // definer function (under row-level security LIKE cannot use them; migration 0064), which
    // answers only people the caller may see.
    for term in &f.terms {
        q.push(" and p.id in (select app.sales_people_search_ids(")
            .push_bind(format!("%{term}%"))
            .push(", ")
            .push_bind(phone_digits(term))
            .push("))");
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

/// Someone else at the same company.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Colleague {
    pub id: Uuid,
    pub name: String,
    pub job_title: Option<String>,
    pub status: String,
    pub main_phone: Option<String>,
    /// The person's next follow-up day.
    pub follow_up_on: Option<chrono::NaiveDate>,
}

/// The other people at a company (at most 200, by name), optionally leaving `except` out.
pub async fn company_people(
    conn: &mut PgConnection,
    company: SalesCompanyId,
    except: Option<SalesPersonId>,
) -> Result<Vec<Colleague>, sqlx::Error> {
    sqlx::query_as(
        "select p.id, p.name, p.job_title, p.status, p.follow_up_on, \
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

/// One person at a company with who owns them and whether they are being worked or parked.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct CompanyPersonRow {
    pub id: Uuid,
    pub name: String,
    pub job_title: Option<String>,
    pub status: String,
    pub main_phone: Option<String>,
    pub follow_up_on: Option<chrono::NaiveDate>,
    /// The rep who owns the person (none: nobody yet).
    pub owner_name: Option<String>,
    /// `working`, `meeting`, `closed` ... (the status's lane).
    pub lane: String,
    pub parked: bool,
}

/// The people at a company the caller sees (at most 200, by name), with owner, lane and parked.
pub async fn company_people_owned(
    conn: &mut PgConnection,
    company: SalesCompanyId,
) -> Result<Vec<CompanyPersonRow>, sqlx::Error> {
    sqlx::query_as(
        "select p.id, p.name, p.job_title, p.status, p.follow_up_on, \
           (select ph.e164 from app.sales_phones ph where ph.person_id = p.id and ph.is_main limit 1) as main_phone, \
           (select u.display_name from app.users u where u.id = p.owner_id) as owner_name, \
           p.lane, (p.parked_at is not null) as parked \
         from app.sales_people p \
         where p.company_id = $1 \
         order by lower(p.name), p.id limit 200",
    )
    .bind(company.as_uuid())
    .fetch_all(conn)
    .await
}

/// A company's people still to work, as the Companies list counts them (not parked, stage not
/// closed), among the people the caller may see.
pub async fn company_open_leads(
    conn: &mut PgConnection,
    company: SalesCompanyId,
) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar(
        "select count(*) from app.sales_people p \
         where p.company_id = $1 and p.parked_at is null and p.lane <> 'closed'",
    )
    .bind(company.as_uuid())
    .fetch_one(conn)
    .await
}

/// The person page's extras: company and list names, the number of calls, the headline and
/// when the lead was added.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct PersonExtras {
    pub company_name: Option<String>,
    pub list_name: Option<String>,
    pub calls: i64,
    pub headline: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub async fn person_extras(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<Option<PersonExtras>, sqlx::Error> {
    sqlx::query_as(
        "select c.name as company_name, l.name as list_name, \
           (select count(*) from app.sales_calls k where k.person_id = p.id) as calls, \
           p.headline, p.created_at \
         from app.sales_people p \
         left join app.companies c on c.id = p.company_id \
         left join app.sales_lists l on l.id = p.list_id \
         where p.id = $1",
    )
    .bind(person.as_uuid())
    .fetch_optional(conn)
    .await
}

/// The newest note or wrap-up remark of a person, with who wrote it.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct LastNote {
    pub person_id: Uuid,
    pub text: String,
    pub at: DateTime<Utc>,
    pub by: Option<String>,
}

/// The last note of each of `people` the context sees: the newest timeline note, or the remark
/// of the newest wrap-up that had one. People with neither are absent.
pub async fn last_notes(
    conn: &mut PgConnection,
    people: &[Uuid],
) -> Result<std::collections::HashMap<Uuid, LastNote>, sqlx::Error> {
    if people.is_empty() {
        return Ok(std::collections::HashMap::new());
    }
    let rows: Vec<LastNote> = sqlx::query_as(
        "select p.id as person_id, n.text, n.at, u.display_name as by \
         from unnest($1::uuid[]) as p (id) \
         cross join lateral ( \
             select case when t.kind = 'note' then t.summary else btrim(t.data ->> 'remark') end as text, \
                    t.at, t.actor_id \
             from app.sales_timeline t \
             where t.person_id = p.id \
               and (t.kind = 'note' \
                    or (t.kind = 'call' and coalesce(btrim(t.data ->> 'remark'), '') <> '')) \
             order by t.at desc, t.id desc limit 1) n \
         left join app.users u on u.id = n.actor_id",
    )
    .bind(people)
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(|r| (r.person_id, r)).collect())
}

/// The distinct countries of the people the context sees, in order.
pub async fn countries_in_use(conn: &mut PgConnection) -> Result<Vec<String>, sqlx::Error> {
    sqlx::query_scalar(
        "select distinct country::text from app.sales_people \
         where country is not null and studio_id = app.sales_studio_id() order by 1",
    )
    .fetch_all(conn)
    .await
}

/// The company facts the lead page's brief shows beside what `people::company`
/// reads: Apollo's free facts (0104).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct CompanyFacts {
    pub linkedin_url: Option<String>,
    pub phone: Option<String>,
    pub founded_year: Option<i16>,
    pub naics_code: Option<String>,
    pub sic_code: Option<String>,
}

/// The company's facts, or `None` when the context may not see the company.
pub async fn company_facts(
    conn: &mut PgConnection,
    company: SalesCompanyId,
) -> Result<Option<CompanyFacts>, sqlx::Error> {
    sqlx::query_as(
        "select linkedin_url, phone, founded_year, naics_code, sic_code \
         from app.companies where id = $1",
    )
    .bind(company.as_uuid())
    .fetch_optional(conn)
    .await
}

/// The person's newest call entry (a wrap-up, a logged outcome, a missed call), with the call's
/// own result and talk time when there was a call row.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct LastCall {
    pub at: DateTime<Utc>,
    pub connected: Option<bool>,
    /// The status it left the lead in, by name (as the entry stored it).
    pub outcome: Option<String>,
    pub result: Option<String>,
    pub talk_s: Option<i32>,
    pub direction: Option<String>,
}

pub async fn last_call(
    conn: &mut PgConnection,
    person: SalesPersonId,
) -> Result<Option<LastCall>, sqlx::Error> {
    sqlx::query_as(
        "select t.at, (t.data ->> 'connected')::boolean as connected, \
                nullif(btrim(coalesce(t.data ->> 'to_label', t.data ->> 'to')), '') as outcome, \
                k.result, k.talk_s, k.direction \
         from app.sales_timeline t \
         left join app.sales_calls k on k.id = t.ref_id \
         where t.person_id = $1 and t.kind = 'call' \
         order by t.at desc, t.id desc limit 1",
    )
    .bind(person.as_uuid())
    .fetch_optional(conn)
    .await
}

/// Something sent to the person (a brochure, an email, a WhatsApp message), newest first.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub struct Sent {
    pub at: DateTime<Utc>,
    /// The timeline kind: `email` or `whatsapp`.
    pub kind: String,
    pub summary: String,
    pub brochure: bool,
    /// The template's files the email carried (`data.files`, since 17 Dec).
    pub files: Vec<String>,
}

/// The newest `limit` things the studio sent the person, from the timeline.
pub async fn recent_sends(
    conn: &mut PgConnection,
    person: SalesPersonId,
    limit: i64,
) -> Result<Vec<Sent>, sqlx::Error> {
    sqlx::query_as(
        "select t.at, t.kind, t.summary, coalesce((t.data ->> 'brochure')::boolean, false) as brochure, \
                coalesce(array(select jsonb_array_elements_text( \
                    case when jsonb_typeof(t.data -> 'files') = 'array' then t.data -> 'files' \
                         else '[]'::jsonb end)), '{}') as files \
         from app.sales_timeline t \
         where t.person_id = $1 and t.kind in ('email', 'whatsapp') \
           and t.data ->> 'direction' = 'out' \
         order by t.at desc, t.id desc limit $2",
    )
    .bind(person.as_uuid())
    .bind(limit)
    .fetch_all(conn)
    .await
}

/// The person's booked meeting: the one at their meeting time, else the next one ahead. Only a
/// booking Google confirmed (round 3, 5.2): a reservation whose answer never came is not one.
pub async fn booked_meeting(
    conn: &mut PgConnection,
    person: SalesPersonId,
    now: DateTime<Utc>,
) -> Result<Option<Uuid>, sqlx::Error> {
    sqlx::query_scalar(
        "select m.id from app.sales_meetings m join app.sales_people p on p.id = m.person_id \
         where m.person_id = $1 and m.state = 'booked' and m.confirmed_at is not null \
           and (m.at = p.meeting_at or m.at >= $2) \
         order by (m.at = p.meeting_at) desc nulls last, m.at limit 1",
    )
    .bind(person.as_uuid())
    .bind(now)
    .fetch_optional(conn)
    .await
}
