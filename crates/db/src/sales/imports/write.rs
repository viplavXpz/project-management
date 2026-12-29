//! Writing an import, a batch at a time. Every batch is one transaction; every row keeps its
//! outcome, so a batch that was written is never written again.
//!
//! The same row functions serve the review queue (a person's decision on one doubtful row).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use domain::sales::imports::company_moved;
use domain::sales::imports::rows::UNKNOWN_STATUS;
use domain::sales::imports::{
    By, CompanyWrite, Decision, ExistingCompany, ExistingPerson, FieldWrite, LookupIndex,
    MappedRow, Mapping, Plan, PreviewCounts, Remembered, ReviewReason, SkipReason,
    client_company_matches, company_domain, company_key, company_matches, email_key, linkedin_key,
    map_row, merge_company_fields, merge_fields, name_key, person_name_key, plan, remembered_plan,
};
use domain::sales::live::SalesTopic;
use domain::sales::market::Market;
use domain::sales::phone::{classify_phone, indian_unreachable, zone_for_country};
use domain::sales::status::{Lane, StatusDef, StatusNames};
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::BATCH_SIZE;
use super::jobs::ImportJob;
use super::review::PersonBrief;
use super::stage::Staged;
use crate::sales::{live, people, timeline};

/// The country a number written without a country code is read in.
pub const DEFAULT_COUNTRY: &str = "IN";

/// What one row did.
#[derive(Debug, Clone, PartialEq)]
pub struct RowOutcome {
    pub n: i32,
    /// `created`, `merged`, `skipped` or `review`.
    pub outcome: &'static str,
    pub person_id: Option<Uuid>,
    pub reason: Option<String>,
    pub matches: Vec<Uuid>,
    /// Indian landline or customer-care numbers of the row, not stored.
    pub left_out: i32,
}

/// The counters of a batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub created: i32,
    pub merged: i32,
    pub skipped_no_number: i32,
    pub skipped_other: i32,
    pub review: i32,
}

impl Counts {
    fn add(&mut self, o: &RowOutcome) {
        match (o.outcome, o.reason.as_deref()) {
            ("created", _) => self.created += 1,
            ("merged", _) => self.merged += 1,
            ("skipped", Some("no_number")) => self.skipped_no_number += 1,
            ("skipped", _) => self.skipped_other += 1,
            ("review", _) => self.review += 1,
            _ => {}
        }
    }
}

/// What a batch did.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BatchResult {
    /// Rows taken (0: nothing left to do).
    pub rows: usize,
    pub counts: Counts,
}

/// Everything a row write needs to know.
pub struct Ctx<'a> {
    pub job: &'a ImportJob,
    pub now: DateTime<Utc>,
    pub list_id: Uuid,
    pub list_name: String,
    pub actor: Option<UserId>,
    pub statuses: Vec<StatusDef>,
    /// The statuses by key, shown code and name (a status cell is read against them).
    pub names: StatusNames,
    /// The list's market: how a number written without its `+` is read.
    pub market: Market,
}

impl<'a> Ctx<'a> {
    pub async fn load(
        conn: &mut PgConnection,
        job: &'a ImportJob,
        now: DateTime<Utc>,
    ) -> Result<Ctx<'a>, sqlx::Error> {
        let list_id = job
            .list_id
            .ok_or_else(|| sqlx::Error::Protocol("an import was started without a list".into()))?;
        Ok(Ctx {
            job,
            now,
            list_id,
            list_name: job.list_name.clone().unwrap_or_default(),
            actor: job.started_by_user(),
            statuses: people::statuses(conn).await?,
            names: people::status_names(conn).await?,
            market: crate::sales::markets::list_market(conn, list_id)
                .await?
                .unwrap_or(Market::India),
        })
    }

    fn studio(&self) -> StudioId {
        self.job.studio()
    }
}

/// Companies found or made during a batch, by key.
pub type CompanyCache = HashMap<String, Uuid>;

/// Read a staged row through the job's mapping, its status against the studio's `names`.
pub fn map_staged(staged: &Staged, mapping: &Mapping, names: &StatusNames) -> MappedRow {
    let mut row = match staged {
        Staged::Cells(cells) => map_row(cells, mapping, DEFAULT_COUNTRY),
        Staged::Mapped(m) => (**m).clone(),
    };
    row.resolve_status(names);
    row
}

#[derive(sqlx::FromRow)]
struct IndexRow {
    id: Uuid,
    name: String,
    email: Option<String>,
    status: String,
    owner_id: Option<Uuid>,
    company_id: Option<Uuid>,
    company_name: Option<String>,
    company_website: Option<String>,
    apollo_id: Option<String>,
    apollo_person_id: Option<String>,
    job_title: Option<String>,
    linkedin_url: Option<String>,
    location: Option<String>,
    country: Option<String>,
    time_zone: Option<String>,
    lead_date: Option<chrono::NaiveDate>,
    data_source: Option<String>,
    lead_category: Option<String>,
    list_id: Option<Uuid>,
    phones: Vec<String>,
    has_main: bool,
    hand_edited: Vec<String>,
    hand_removed_phones: Vec<String>,
}

impl From<IndexRow> for ExistingPerson {
    fn from(r: IndexRow) -> Self {
        ExistingPerson {
            id: r.id,
            name: r.name,
            email: r.email,
            status: r.status,
            owner_id: r.owner_id,
            company_id: r.company_id,
            company_name: r.company_name,
            company_website: r.company_website,
            apollo_id: r.apollo_id,
            apollo_person_id: r.apollo_person_id,
            job_title: r.job_title,
            linkedin_url: r.linkedin_url,
            location: r.location,
            country: r.country,
            time_zone: r.time_zone,
            lead_date: r.lead_date,
            data_source: r.data_source,
            lead_category: r.lead_category,
            list_id: r.list_id,
            phones: r.phones,
            has_main_phone: r.has_main,
            hand_edited: r.hand_edited,
            removed_phones: r.hand_removed_phones,
        }
    }
}

const INDEX_SELECT: &str = "select p.id, p.name, p.email::text as email, p.status, p.owner_id, \
       p.company_id, (select c.name from app.companies c where c.id = p.company_id) as company_name, \
       (select c.website from app.companies c where c.id = p.company_id) as company_website, \
       p.apollo_id, p.apollo_person_id, p.job_title, p.linkedin_url, p.location, \
       p.country::text as country, p.time_zone, p.lead_date, p.data_source, p.lead_category, \
       p.list_id, \
       coalesce((select array_agg(ph.e164 order by ph.is_main desc, ph.created_at) \
                 from app.sales_phones ph where ph.person_id = p.id and ph.valid), \
                '{}'::text[]) as phones, \
       exists (select 1 from app.sales_phones ph \
               where ph.person_id = p.id and ph.is_main and (ph.usable or not ph.valid)) as has_main, \
       p.hand_edited, p.hand_removed_phones \
     from app.sales_people p";

/// The people already here that any of `rows` could be: by email, LinkedIn address, Apollo
/// ids and number (each normalised, through the key indexes of migration 0123), and by name
/// for the rows that might match a name at a company.
pub async fn load_index(
    conn: &mut PgConnection,
    studio: StudioId,
    rows: &[MappedRow],
) -> Result<LookupIndex, sqlx::Error> {
    let emails: Vec<String> = rows
        .iter()
        .filter_map(|r| r.email.as_deref().and_then(email_key))
        .collect();
    let linkedin: Vec<String> = rows
        .iter()
        .filter_map(|r| r.linkedin_url.as_deref().and_then(linkedin_key))
        .collect();
    let apollo: Vec<String> = rows.iter().filter_map(|r| r.apollo_id.clone()).collect();
    let apollo_person: Vec<String> = rows
        .iter()
        .filter_map(|r| r.apollo_person_id.clone())
        .collect();
    let phones: Vec<String> = rows.iter().filter_map(|r| r.phone.clone()).collect();
    // Names of rows that name a company: the people of that name, at any company (the index
    // compares the company).
    let names: Vec<String> = rows
        .iter()
        .filter(|r| r.company_name.is_some())
        .filter_map(|r| r.name.as_deref())
        .map(person_name_key)
        .filter(|n| !n.is_empty())
        .collect();
    let mut index = LookupIndex::new();
    if emails.is_empty()
        && linkedin.is_empty()
        && apollo.is_empty()
        && apollo_person.is_empty()
        && phones.is_empty()
        && names.is_empty()
    {
        return Ok(index);
    }
    // One indexed lookup per key, joined: each `= any($n)` reads its own index. The keys made
    // by a function are found by the definer function of 0123 (under row security an index on
    // a function is not used), the plain columns directly.
    let found: Vec<IndexRow> = sqlx::query_as(&format!(
        "{INDEX_SELECT} where p.id in ( \
           select k from app.sales_people_by_keys($2::text[], $3::text[], $7::text[]) k \
           union select x.id from app.sales_people x where x.studio_id = $1 \
             and x.apollo_id = any($4::text[]) \
           union select x.id from app.sales_people x where x.studio_id = $1 \
             and x.apollo_person_id = any($5::text[]) \
           union select ph.person_id from app.sales_phones ph where ph.studio_id = $1 \
             and ph.e164 = any($6::text[]))"
    ))
    .bind(studio.as_uuid())
    .bind(&emails)
    .bind(&linkedin)
    .bind(&apollo)
    .bind(&apollo_person)
    .bind(&phones)
    .bind(&names)
    .fetch_all(&mut *conn)
    .await?;
    for r in found {
        index.add(r.into());
    }
    // Which of these emails (the rows', and those of the leads found) are a client's contact:
    // the definer function of 0131 answers the keys only, never whose they are.
    let mut keys: Vec<String> = index.email_keys().cloned().collect();
    keys.extend(emails);
    if !keys.is_empty() {
        let clients: Vec<String> =
            sqlx::query_scalar("select k from app.sales_client_contact_keys($1::text[]) k")
                .bind(&keys)
                .fetch_all(&mut *conn)
                .await?;
        index.set_client_emails(clients);
    }
    Ok(index)
}

/// Remembered review decisions (migration 0124) for these rows, by fingerprint.
pub async fn load_memory(
    conn: &mut PgConnection,
    studio: StudioId,
    rows: &[MappedRow],
) -> Result<HashMap<String, Remembered>, sqlx::Error> {
    let prints: Vec<String> = rows.iter().filter_map(MappedRow::fingerprint).collect();
    if prints.is_empty() {
        return Ok(HashMap::new());
    }
    let found: Vec<(String, String, String, Option<Uuid>)> = sqlx::query_as(
        "select fingerprint, reason, decision, person_id from app.sales_import_memory \
         where studio_id = $1 and fingerprint = any($2::text[])",
    )
    .bind(studio.as_uuid())
    .bind(&prints)
    .fetch_all(conn)
    .await?;
    Ok(found
        .into_iter()
        .filter_map(|(fp, reason, decision, person)| {
            let reason = ReviewReason::parse(&reason)?;
            let decision = Decision::parse(&decision)?;
            Some((
                fp,
                Remembered {
                    decision,
                    reason,
                    person,
                },
            ))
        })
        .collect())
}

/// A row's plan, with what the sales lead decided about it before: a row that would wait for
/// review again is handled as it was then (see [`remembered_plan`]).
pub fn plan_with_memory(
    row: &MappedRow,
    index: &LookupIndex,
    memory: &HashMap<String, Remembered>,
) -> Plan {
    let p = plan(row, index);
    let Plan::Review(reason) = p else {
        return p;
    };
    row.fingerprint()
        .and_then(|fp| memory.get(&fp))
        .and_then(|m| remembered_plan(m, reason, &index.review_matches(row)))
        .unwrap_or(p)
}

/// Serialise the writers of a studio's imports: a batch, a review decision. Two imports of the
/// same file at once then see each other's people instead of both making them (held until the
/// transaction ends).
pub async fn lock_imports(conn: &mut PgConnection, studio: StudioId) -> Result<(), sqlx::Error> {
    sqlx::query("select pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(format!("{studio}:sales-imports"))
        .execute(conn)
        .await?;
    Ok(())
}

/// A failure that belongs to one row's values (a bad value, a broken rule of the table), not to
/// the database: the row waits for review and the import goes on.
pub fn row_failure(e: &sqlx::Error) -> bool {
    // A bad value (22xxx), a missing value, a repeat of a unique value, a check. Not a foreign
    // key (23503): a list or company gone half-way is the import's failure, not the row's.
    matches!(e, sqlx::Error::Database(d)
        if d.code().is_some_and(|c| c.starts_with("22") || matches!(c.as_ref(), "23502" | "23505" | "23514")))
}

/// One person as the index sees them.
pub async fn existing_person(
    conn: &mut PgConnection,
    id: Uuid,
) -> Result<Option<ExistingPerson>, sqlx::Error> {
    let r: Option<IndexRow> = sqlx::query_as(&format!("{INDEX_SELECT} where p.id = $1"))
        .bind(id)
        .fetch_optional(conn)
        .await?;
    Ok(r.map(Into::into))
}

/// Take the next [`BATCH_SIZE`] rows with no outcome, decide each and write it. One call is one
/// transaction (the caller's). `rows == 0` in the result means the job has nothing left.
pub async fn run_batch(
    conn: &mut PgConnection,
    job: &ImportJob,
    now: DateTime<Utc>,
) -> Result<BatchResult, sqlx::Error> {
    lock_imports(&mut *conn, job.studio()).await?;
    let staged: Vec<(i32, serde_json::Value)> = sqlx::query_as(
        "select n, data from app.sales_import_rows where job_id = $1 and outcome is null \
         order by n limit $2 for update skip locked",
    )
    .bind(job.id)
    .bind(BATCH_SIZE)
    .fetch_all(&mut *conn)
    .await?;
    if staged.is_empty() {
        return Ok(BatchResult::default());
    }
    let ctx = Ctx::load(conn, job, now).await?;
    let mapping = job.mapping();
    let rows: Vec<(i32, MappedRow)> = staged
        .iter()
        .map(|(n, v)| {
            let row = match Staged::from_json(v) {
                Some(s) => map_staged(&s, &mapping, &ctx.names),
                None => MappedRow::default(),
            };
            (*n, row)
        })
        .collect();
    let mapped: Vec<MappedRow> = rows.iter().map(|(_, r)| r.clone()).collect();
    let mut index = load_index(conn, ctx.studio(), &mapped).await?;
    let memory = load_memory(conn, ctx.studio(), &mapped).await?;
    let mut companies = CompanyCache::new();
    let mut outcomes: Vec<RowOutcome> = Vec::with_capacity(rows.len());
    let mut counts = Counts::default();
    let mut owners: HashSet<Uuid> = HashSet::new();
    let mut touched: Vec<(Uuid, bool)> = Vec::new();
    for (n, row) in &rows {
        let p = plan_with_memory(row, &index, &memory);
        let mut outcome = apply_row(conn, &ctx, &mut index, &mut companies, *n, row, p).await?;
        outcome.left_out = row.unreachable_numbers(ctx.market) as i32;
        if let Some(pid) = outcome.person_id {
            touched.push((pid, outcome.outcome == "created"));
            if let Some(owner) = index.person(pid).and_then(|e| e.owner_id) {
                owners.insert(owner);
            }
        }
        counts.add(&outcome);
        outcomes.push(outcome);
    }
    save_outcomes(conn, job.id, &outcomes).await?;
    save_touched(conn, job, &touched).await?;
    sqlx::query(
        "update app.sales_import_jobs set done = done + $2, created = created + $3, \
           merged = merged + $4, skipped_no_number = skipped_no_number + $5, \
           skipped_other = skipped_other + $6, review = review + $7 where id = $1",
    )
    .bind(job.id)
    .bind(outcomes.len() as i32)
    .bind(counts.created)
    .bind(counts.merged)
    .bind(counts.skipped_no_number)
    .bind(counts.skipped_other)
    .bind(counts.review)
    .execute(&mut *conn)
    .await?;
    for owner in owners {
        live::hint_user(conn, ctx.studio(), UserId(owner), SalesTopic::Today, None).await?;
    }
    live::hint_all(conn, ctx.studio(), SalesTopic::Board, None).await?;
    Ok(BatchResult {
        rows: outcomes.len(),
        counts,
    })
}

/// Close the job when every row has an outcome. Returns whether it closed.
pub async fn finish_if_done(
    conn: &mut PgConnection,
    job: &ImportJob,
    now: DateTime<Utc>,
) -> Result<bool, sqlx::Error> {
    let left: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_import_rows where job_id = $1 and outcome is null",
    )
    .bind(job.id)
    .fetch_one(&mut *conn)
    .await?;
    if left > 0 {
        return Ok(false);
    }
    let r = sqlx::query(
        "update app.sales_import_jobs set state = 'done', finished_at = $2 \
         where id = $1 and state = 'running'",
    )
    .bind(job.id)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    live::hint_all(conn, job.studio(), SalesTopic::Board, None).await?;
    Ok(r.rows_affected() == 1)
}

async fn save_outcomes(
    conn: &mut PgConnection,
    job: Uuid,
    outcomes: &[RowOutcome],
) -> Result<(), sqlx::Error> {
    let ns: Vec<i32> = outcomes.iter().map(|o| o.n).collect();
    let kinds: Vec<String> = outcomes.iter().map(|o| o.outcome.to_string()).collect();
    let people: Vec<Option<Uuid>> = outcomes.iter().map(|o| o.person_id).collect();
    let reasons: Vec<Option<String>> = outcomes.iter().map(|o| o.reason.clone()).collect();
    let matches: Vec<String> = outcomes
        .iter()
        .map(|o| {
            o.matches
                .iter()
                .map(Uuid::to_string)
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect();
    let left_out: Vec<i32> = outcomes.iter().map(|o| o.left_out).collect();
    sqlx::query(
        "update app.sales_import_rows r set outcome = t.outcome, person_id = t.person_id, \
           reason = t.reason, left_out_numbers = t.left_out, \
           matches = coalesce(string_to_array(nullif(t.matches, ''), ',')::uuid[], '{}') \
         from unnest($2::int[], $3::text[], $4::uuid[], $5::text[], $6::text[], $7::int[]) \
              as t(n, outcome, person_id, reason, matches, left_out) \
         where r.job_id = $1 and r.n = t.n",
    )
    .bind(job)
    .bind(&ns)
    .bind(&kinds)
    .bind(&people)
    .bind(&reasons)
    .bind(&matches)
    .bind(&left_out)
    .execute(conn)
    .await?;
    Ok(())
}

async fn save_touched(
    conn: &mut PgConnection,
    job: &ImportJob,
    touched: &[(Uuid, bool)],
) -> Result<(), sqlx::Error> {
    if touched.is_empty() {
        return Ok(());
    }
    let ids: Vec<Uuid> = touched.iter().map(|(p, _)| *p).collect();
    let created: Vec<bool> = touched.iter().map(|(_, c)| *c).collect();
    sqlx::query(
        "insert into app.sales_people_imports (person_id, job_id, studio_id, created) \
         select t.p, $1, $2, t.c from unnest($3::uuid[], $4::bool[]) as t(p, c) \
         on conflict (person_id, job_id) do nothing",
    )
    .bind(job.id)
    .bind(job.studio_id)
    .bind(&ids)
    .bind(&created)
    .execute(conn)
    .await?;
    Ok(())
}

/// [`apply_plan`] in a savepoint: a row whose values the database refuses waits for review
/// ([`ReviewReason::CreateFailed`]) with nothing of it written, and the import goes on.
async fn apply_row(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    index: &mut LookupIndex,
    companies: &mut CompanyCache,
    n: i32,
    row: &MappedRow,
    p: Plan,
) -> Result<RowOutcome, sqlx::Error> {
    use sqlx::Connection as _;
    let before = companies.clone();
    let mut sp = conn.begin().await?;
    match apply_plan(&mut sp, ctx, index, companies, n, row, p).await {
        Ok(o) => {
            sp.commit().await?;
            Ok(o)
        }
        Err(e) if row_failure(&e) => {
            sp.rollback().await?;
            *companies = before;
            tracing::warn!(job = %ctx.job.id, n, error = %e, "an import row could not be saved");
            Ok(RowOutcome {
                n,
                outcome: "review",
                person_id: None,
                reason: Some(ReviewReason::CreateFailed.as_str().to_string()),
                matches: vec![],
                left_out: 0,
            })
        }
        Err(e) => Err(e),
    }
}

/// Carry out what [`plan`] decided for one row.
pub async fn apply_plan(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    index: &mut LookupIndex,
    companies: &mut CompanyCache,
    n: i32,
    row: &MappedRow,
    p: Plan,
) -> Result<RowOutcome, sqlx::Error> {
    match p {
        Plan::Skip(reason) => Ok(RowOutcome {
            n,
            outcome: "skipped",
            person_id: None,
            reason: Some(reason.as_str().to_string()),
            matches: vec![],
            left_out: 0,
        }),
        Plan::Review(reason) => {
            let matches = index.review_matches(row);
            Ok(RowOutcome {
                n,
                outcome: "review",
                person_id: None,
                reason: Some(reason.as_str().to_string()),
                matches,
                left_out: 0,
            })
        }
        Plan::Create => {
            let id = create_person(conn, ctx, index, companies, row).await?;
            Ok(RowOutcome {
                n,
                outcome: "created",
                person_id: Some(id),
                reason: None,
                matches: vec![],
                left_out: 0,
            })
        }
        Plan::Merge { person, by } => {
            let filled = merge_into(conn, ctx, index, companies, person, row).await?;
            Ok(RowOutcome {
                n,
                outcome: "merged",
                person_id: Some(person),
                reason: Some(merged_reason(by, filled.is_empty())),
                matches: vec![],
                left_out: 0,
            })
        }
    }
}

/// How a merged row is stored: how it was found, and `:nothing_new` when it filled nothing.
pub fn merged_reason(by: By, nothing_new: bool) -> String {
    if nothing_new {
        format!("{}:nothing_new", by.as_str())
    } else {
        by.as_str().to_string()
    }
}

fn status_for(ctx: &Ctx<'_>, row: &MappedRow, has_meeting: bool) -> StatusDef {
    let find = |code: &str| ctx.statuses.iter().find(|d| d.code == code).cloned();
    let fallback = || {
        find("FU").unwrap_or(StatusDef {
            code: "FU".into(),
            label: "Fresh Unqualified Lead".into(),
            lane: Lane::Working,
            needs_follow_up: false,
            quick_button: false,
            hidden: false,
            position: 0,
        })
    };
    match row.status.as_deref().and_then(find) {
        Some(d) if d.code == "MS" && !has_meeting => fallback(),
        // A file that says "New lead" means a fresh lead: those start at FU.
        Some(d) if d.code == "UNKNOWN" => fallback(),
        Some(d) => d,
        None => fallback(),
    }
}

type CompanyCandidate = (
    Uuid,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    bool,
);

/// Find the company of a row or make it. A company that exists is only filled where empty.
pub async fn ensure_company(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    companies: &mut CompanyCache,
    row: &MappedRow,
) -> Result<Option<Uuid>, sqlx::Error> {
    let Some(name) = row.company_name.as_deref() else {
        return Ok(None);
    };
    let key = company_key(name, row.website.as_deref());
    if let Some(id) = companies.get(&key) {
        return Ok(Some(*id));
    }
    // The company's own city (Apollo's organization), else the person's, as before.
    let company_location = row
        .company_facts
        .as_ref()
        .and_then(|f| f.location.clone())
        .or_else(|| row.location.clone());
    // Candidates: the same name once cleaned, or the same site of its own (the keys of 0123);
    // a client only with both (0131), and first; then the same site. `company_matches` (for a
    // client, `client_company_matches`) decides.
    let nk = name_key(name);
    let domain = row.website.as_deref().and_then(company_domain);
    let candidates: Vec<CompanyCandidate> = sqlx::query_as(
        "select c.id, c.name, c.website, c.location, s.segment, s.sub_segment, \
                c.client_since is not null \
         from app.companies c left join app.company_sales s on s.company_id = c.id \
         where c.studio_id = $1 and c.id in (select k from app.sales_companies_by_keys($2, $3) k) \
         order by (c.client_since is not null) desc, \
                  (app.sales_site_domain(c.website) is not distinct from $3) desc, \
                  c.created_at, c.id limit 100",
    )
    .bind(ctx.job.studio_id)
    .bind(&nk)
    .bind(&domain)
    .fetch_all(&mut *conn)
    .await?;
    for (id, cname, website, location, segment, sub_segment, client) in candidates {
        if client {
            // The client's own record stays as the studio wrote it: the person joins it, the
            // file fills nothing there.
            if client_company_matches(&cname, website.as_deref(), name, row.website.as_deref()) {
                companies.insert(key, id);
                return Ok(Some(id));
            }
            continue;
        }
        if !company_matches(&cname, website.as_deref(), name, row.website.as_deref()) {
            continue;
        }
        let existing = ExistingCompany {
            name: cname,
            website,
            location,
            segment,
            sub_segment,
        };
        let writes = merge_company_fields(&existing, row);
        if !writes.is_empty() {
            let (mut w, mut l, mut s, mut ss) = (None, None, None, None);
            for x in writes {
                match x {
                    CompanyWrite::Website(v) => w = Some(v),
                    CompanyWrite::Location(v) => l = Some(company_location.clone().unwrap_or(v)),
                    CompanyWrite::Segment(v) => s = Some(v),
                    CompanyWrite::SubSegment(v) => ss = Some(v),
                }
            }
            // Filled where empty, through the definer function of 0097.
            sqlx::query("select app.company_import_fill($1, $2, $3, $4, $5, $6)")
                .bind(id)
                .bind(w)
                .bind(l)
                .bind(s)
                .bind(ss)
                .bind(ctx.now)
                .execute(&mut *conn)
                .await?;
        }
        fill_company_facts(conn, ctx, id, row).await?;
        companies.insert(key, id);
        return Ok(Some(id));
    }
    // A prospect, even when a client has the name alone: a person merges them.
    let id: Uuid =
        sqlx::query_scalar("select app.company_import_create($1, $2, $3, $4, $5, $6, $7)")
            .bind(name)
            .bind(&row.website)
            .bind(&company_location)
            .bind(
                row.company_facts
                    .as_ref()
                    .and_then(|f| f.country.clone())
                    .or_else(|| row.country()),
            )
            .bind(&row.segment)
            .bind(&row.sub_segment)
            .bind(ctx.now)
            .fetch_one(&mut *conn)
            .await?;
    sqlx::query(
        "insert into app.sales_import_companies (company_id, job_id, studio_id) values ($1, $2, $3) \
         on conflict do nothing",
    )
    .bind(id)
    .bind(ctx.job.id)
    .bind(ctx.job.studio_id)
    .execute(&mut *conn)
    .await?;
    fill_company_facts(conn, ctx, id, row).await?;
    companies.insert(key, id);
    Ok(Some(id))
}

/// The row's company facts (Apollo's free answer) onto the company, each where it has none,
/// through the definer function of 0104.
async fn fill_company_facts(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    company: Uuid,
    row: &MappedRow,
) -> Result<(), sqlx::Error> {
    let Some(f) = row.company_facts.as_ref().filter(|f| !f.is_empty()) else {
        return Ok(());
    };
    sqlx::query("select app.company_import_facts($1, $2, $3, $4, $5, $6, $7, $8, $9)")
        .bind(company)
        .bind(&f.location)
        .bind(&f.country)
        .bind(&f.linkedin_url)
        .bind(&f.phone)
        .bind(f.founded_year.map(i32::from))
        .bind(&f.naics_code)
        .bind(&f.sic_code)
        .bind(ctx.now)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

/// Make a person from a row: their company (found or made), their numbers, a timeline entry,
/// the list. A new person is unassigned, wherever they work: Top up hands people out (15 Dec).
/// The row has a mobile ([`MappedRow::main_phone`]): one without is never made (the owner, 23
/// Dec).
pub async fn create_person(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    index: &mut LookupIndex,
    companies: &mut CompanyCache,
    row: &MappedRow,
) -> Result<Uuid, sqlx::Error> {
    let studio = ctx.studio();
    let company = ensure_company(conn, ctx, companies, row).await?;
    let country = row.country();
    // The source's own zone when it gave a real one (Apollo), else, in the US, Canada and
    // Australia, the main number's area code's (22 Dec 2026), else the country's.
    let by_phone = row
        .main_phone()
        .filter(|_| {
            country
                .as_deref()
                .is_none_or(|c| matches!(c, "US" | "CA" | "AU"))
        })
        .and_then(domain::sales::phone::zone_for_phone)
        .map(str::to_string);
    let time_zone = row.time_zone.clone().or(by_phone).or_else(|| {
        country
            .as_deref()
            .and_then(zone_for_country)
            .map(str::to_string)
    });
    let meeting_at = row.meeting_at(time_zone.as_deref().unwrap_or("Asia/Kolkata"));
    let def = status_for(ctx, row, meeting_at.is_some());
    let closed = def.lane == Lane::Closed;
    // FU asks for no date, but one a file wrote beside "FU" is kept as the next action's day.
    let follow_up_on = ((def.needs_follow_up || row.status.as_deref() == Some("FU")) && !closed)
        .then_some(row.follow_up_date)
        .flatten();
    let name = row.display_name();
    let lead_date = row.lead_date.unwrap_or_else(|| ctx.now.date_naive());
    let (id, owner): (Uuid, Option<Uuid>) = sqlx::query_as(
        "insert into app.sales_people \
           (studio_id, company_id, name, job_title, email, linkedin_url, location, country, \
            time_zone, status, lane, follow_up_on, meeting_at, meeting_remarks, lead_date, \
            data_source, lead_category, list_id, apollo_id, do_not_contact, created_at, updated_at, \
            headline, apollo_person_id) \
         values ($1, $2, $3, $4, $5::text::public.citext, $6, $7, $8::text::char(2), $9, $10, $11, \
                 $12, $13, $14, $15, $16, $17, $18, $19, $20, $21, $21, $22, $23) \
         returning id, owner_id",
    )
    .bind(studio.as_uuid())
    .bind(company)
    .bind(&name)
    .bind(&row.job_title)
    .bind(&row.email)
    .bind(&row.linkedin_url)
    .bind(&row.location)
    .bind(&country)
    .bind(&time_zone)
    .bind(&def.code)
    .bind(def.lane.as_str())
    .bind(follow_up_on)
    .bind(if def.code == "MS" { meeting_at } else { None })
    .bind(&row.meeting_remarks)
    .bind(lead_date)
    .bind(&row.data_source)
    .bind(&row.lead_category)
    .bind(ctx.list_id)
    .bind(&row.apollo_id)
    .bind(row.do_not_contact)
    .bind(ctx.now)
    .bind(&row.headline)
    .bind(&row.apollo_person_id)
    .fetch_one(&mut *conn)
    .await?;

    // Numbers: the person's own mobile is the main one; the company's is kept too, never to be
    // called (the owner, 23 Dec).
    let mut phones: Vec<String> = Vec::new();
    let main = row.main_phone().map(str::to_string);
    let mut has_main = false;
    if let Some(m) = &main {
        has_main = add_phone(conn, ctx, id, m, true, None, true, false).await?;
        phones.push(m.clone());
    } else if let Some(raw) = &row.raw_phone {
        has_main = add_phone(conn, ctx, id, raw, true, Some(raw), false, false).await?;
    }
    if let Some(corp) = &row.corporate_phone
        && row.phone.as_ref() != Some(corp)
        && add_phone(conn, ctx, id, corp, false, None, true, true).await?
    {
        phones.push(corp.clone());
    }

    timeline::add(
        conn,
        studio,
        &NewEntry {
            person: SalesPersonId(id),
            at: ctx.now,
            actor: ctx.actor,
            kind: EntryKind::Import,
            summary: format!("Added from the list {}", ctx.list_name),
            data: json!({ "job_id": ctx.job.id, "list": ctx.list_name, "created": true, "owner_id": owner }),
            ref_id: Some(ctx.job.id),
        },
    )
    .await?;
    add_remarks_note(conn, ctx, id, row).await?;
    add_unknown_status_note(conn, ctx, id, row, &def).await?;

    // The company they joined, as it is called here (not as the row writes it): a later row of
    // the batch is compared with it.
    let (company_name, company_website) = match company {
        Some(c) => sqlx::query_as("select name, website from app.companies where id = $1")
            .bind(c)
            .fetch_optional(&mut *conn)
            .await?
            .unwrap_or((row.company_name.clone(), row.website.clone())),
        None => (None, None),
    };
    index.add(ExistingPerson {
        id,
        name,
        email: row.email.clone(),
        status: def.code,
        owner_id: owner,
        company_id: company,
        company_name,
        company_website,
        apollo_id: row.apollo_id.clone(),
        apollo_person_id: row.apollo_person_id.clone(),
        job_title: row.job_title.clone(),
        linkedin_url: row.linkedin_url.clone(),
        location: row.location.clone(),
        country,
        time_zone,
        lead_date: Some(lead_date),
        data_source: row.data_source.clone(),
        lead_category: row.lead_category.clone(),
        list_id: Some(ctx.list_id),
        phones,
        has_main_phone: has_main,
        hand_edited: vec![],
        removed_phones: vec![],
    });
    Ok(id)
}

/// Store a number of a row, classified (migration 0137): a number of no use (the company's) is
/// never main. An Indian landline or customer-care number is not stored (29 Dec): `false`.
#[allow(clippy::too_many_arguments)]
async fn add_phone(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    person: Uuid,
    e164: &str,
    main: bool,
    raw: Option<&str>,
    valid: bool,
    corporate: bool,
) -> Result<bool, sqlx::Error> {
    if indian_unreachable(e164, ctx.market).is_some() {
        return Ok(false);
    }
    let class = classify_phone(e164, valid, corporate);
    sqlx::query(
        "insert into app.sales_phones (studio_id, person_id, e164, is_main, raw, valid, created_at, \
           usable, kind) \
         values ($1, $2, $3, $4, $5, $6, clock_timestamp(), $7, $8)",
    )
    .bind(ctx.job.studio_id)
    .bind(person)
    .bind(e164)
    .bind(main && (class.usable || !valid))
    .bind(raw)
    .bind(valid)
    .bind(class.usable)
    .bind(class.kind.as_str())
    .execute(conn)
    .await?;
    Ok(true)
}

/// Says on a new lead that the file's status was not one of the studio's, and what it has now.
async fn add_unknown_status_note(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    person: Uuid,
    row: &MappedRow,
    def: &StatusDef,
) -> Result<(), sqlx::Error> {
    let Some(text) = row.status_text.as_deref() else {
        return Ok(());
    };
    if !row.issues.iter().any(|i| i == UNKNOWN_STATUS) {
        return Ok(());
    }
    timeline::add(
        conn,
        ctx.studio(),
        &NewEntry {
            person: SalesPersonId(person),
            at: ctx.now,
            actor: ctx.actor,
            kind: EntryKind::Note,
            summary: format!(
                "The file's status \"{text}\" was not recognised, so this lead starts as {}.",
                def.label
            ),
            data: json!({ "job_id": ctx.job.id, "from_import": true }),
            ref_id: Some(ctx.job.id),
        },
    )
    .await?;
    Ok(())
}

/// The sheet's remarks, kept as a note on the timeline (once per person and text).
async fn add_remarks_note(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    person: Uuid,
    row: &MappedRow,
) -> Result<(), sqlx::Error> {
    let Some(text) = row.remarks.as_deref() else {
        return Ok(());
    };
    let exists: bool = sqlx::query_scalar(
        "select exists (select 1 from app.sales_timeline where person_id = $1 and kind = 'note' \
           and summary = $2)",
    )
    .bind(person)
    .bind(text)
    .fetch_one(&mut *conn)
    .await?;
    if exists {
        return Ok(());
    }
    timeline::add(
        conn,
        ctx.studio(),
        &NewEntry {
            person: SalesPersonId(person),
            at: ctx.now,
            actor: ctx.actor,
            kind: EntryKind::Note,
            summary: text.to_string(),
            data: json!({ "job_id": ctx.job.id, "from_import": true }),
            ref_id: Some(ctx.job.id),
        },
    )
    .await?;
    Ok(())
}

/// A repeat: fill what is empty (never overwrite), remember the sighting. The new list is
/// stamped only on a lead with no rep that is still worked (not closed, not parked): a rep's
/// lead keeps its list (owner, 18 Dec).
/// Returns the names of the fields that were filled. An open lead the row gave only office
/// lines is closed as NNF, and one the rule had closed is back in play with a mobile
/// ([`crate::sales::crm::numbers::settle`]).
pub async fn merge_into(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    index: &mut LookupIndex,
    companies: &mut CompanyCache,
    person: Uuid,
    row: &MappedRow,
) -> Result<Vec<String>, sqlx::Error> {
    let (filled, numbers_added) = merge_fill(conn, ctx, index, companies, person, row).await?;
    if numbers_added {
        settle_merged(conn, ctx, index, person).await?;
    }
    Ok(filled)
}

/// Settle a merged lead's numbers ([`crate::sales::crm::numbers::settle`]), and keep the index
/// up to date with a status that changed.
pub async fn settle_merged(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    index: &mut LookupIndex,
    person: Uuid,
) -> Result<(), sqlx::Error> {
    let settled =
        crate::sales::crm::numbers::settle(conn, ctx.actor, SalesPersonId(person), false, ctx.now)
            .await?;
    if settled != crate::sales::crm::numbers::Settled::Unchanged
        && let Some(fresh) = existing_person(conn, person).await?
    {
        index.add(fresh);
    }
    Ok(())
}

/// [`merge_into`] without the settle of the lead's numbers, for a caller that writes the
/// lead's status after it and settles then (a review's "Merge" that takes the file's status:
/// settled before, the status would put back in play a lead the rule had just closed). Returns
/// the fields filled, and whether numbers were added.
pub async fn merge_fill(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    index: &mut LookupIndex,
    companies: &mut CompanyCache,
    person: Uuid,
    row: &MappedRow,
) -> Result<(Vec<String>, bool), sqlx::Error> {
    let studio = ctx.studio();
    // The lead's row first, before its numbers: the order of the wrap-up and the settle.
    lock_person(conn, person).await?;
    let existing = match index.person(person) {
        Some(p) => p.clone(),
        None => match existing_person(conn, person).await? {
            Some(p) => p,
            None => return Err(sqlx::Error::RowNotFound),
        },
    };
    let writes = merge_fields(&existing, row);
    let (mut email, mut title, mut linkedin, mut location) = (None, None, None, None);
    let (mut country, mut zone, mut lead_date, mut source) = (None, None, None, None);
    let (mut category, mut apollo) = (None, None);
    let mut filled: Vec<String> = Vec::new();
    for w in &writes {
        match w {
            FieldWrite::Email(v) => email = Some(v.clone()),
            FieldWrite::JobTitle(v) => title = Some(v.clone()),
            FieldWrite::LinkedinUrl(v) => linkedin = Some(v.clone()),
            FieldWrite::Location(v) => location = Some(v.clone()),
            FieldWrite::Country(v) => country = Some(v.clone()),
            FieldWrite::TimeZone(v) => zone = Some(v.clone()),
            FieldWrite::LeadDate(v) => lead_date = Some(*v),
            FieldWrite::DataSource(v) => source = Some(v.clone()),
            FieldWrite::LeadCategory(v) => category = Some(v.clone()),
            FieldWrite::ApolloId(v) => apollo = Some(v.clone()),
            FieldWrite::Phone { .. } => {}
        }
        filled.push(field_name(w).to_string());
    }
    // A person with no company and no owner takes the row's company (their owner stays theirs).
    let mut company = None;
    if existing.company_id.is_none()
        && existing.owner_id.is_none()
        && !existing.hand_edited.iter().any(|f| f == "company")
    {
        company = ensure_company(conn, ctx, companies, row).await?;
        if company.is_some() {
            filled.push("company".into());
        }
    } else if let (Some(have), Some(name)) = (existing.company_id, row.company_name.as_deref())
        && row.company_facts.is_some()
    {
        // The person's own company is the row's (by name and site): it takes the row's facts
        // where it has none, so an Apollo list imported again fills the companies made before.
        // Never a client's: its record stays as the studio wrote it.
        let known: Option<(String, Option<String>)> = sqlx::query_as(
            "select name, website from app.companies where id = $1 and client_since is null",
        )
        .bind(have)
        .fetch_optional(&mut *conn)
        .await?;
        if let Some((cname, website)) = known
            && company_matches(&cname, website.as_deref(), name, row.website.as_deref())
        {
            fill_company_facts(conn, ctx, have, row).await?;
        }
    }
    sqlx::query(
        "update app.sales_people set \
           email = coalesce(email, $2::text::public.citext), \
           email_wont_share_at = case when email is null and $2::text is not null then null \
                                      else email_wont_share_at end, \
           job_title = coalesce(nullif(btrim(job_title), ''), $3, job_title), \
           linkedin_url = coalesce(nullif(btrim(linkedin_url), ''), $4, linkedin_url), \
           location = coalesce(nullif(btrim(location), ''), $5, location), \
           country = coalesce(country, $6::text::char(2)), \
           time_zone = coalesce(time_zone, $7), \
           lead_date = coalesce(lead_date, $8), \
           data_source = coalesce(nullif(btrim(data_source), ''), $9, data_source), \
           lead_category = coalesce(nullif(btrim(lead_category), ''), $10, lead_category), \
           apollo_id = coalesce(apollo_id, $11), \
           do_not_contact = case when 'do_not_contact' = any(hand_edited) then do_not_contact \
                                 else do_not_contact or $12 end, \
           company_id = coalesce(company_id, $13), \
           list_id = case when owner_id is null and lane <> 'closed' and parked_at is null \
                          then $14 else list_id end, \
           updated_at = $15, \
           headline = coalesce(nullif(btrim(headline), ''), $16, headline), \
           apollo_person_id = case \
             when apollo_person_id is null and coalesce(apollo_id, $11) = $18 then $17 \
             else apollo_person_id end \
         where id = $1",
    )
    .bind(person)
    .bind(&email)
    .bind(&title)
    .bind(&linkedin)
    .bind(&location)
    .bind(&country)
    .bind(&zone)
    .bind(lead_date)
    .bind(&source)
    .bind(&category)
    .bind(&apollo)
    .bind(row.do_not_contact)
    .bind(company)
    .bind(ctx.list_id)
    .bind(ctx.now)
    .bind(&row.headline)
    // Apollo's person id, only when the lead is that very contact (its contact id is the row's).
    .bind(&row.apollo_person_id)
    .bind(&row.apollo_id)
    .execute(&mut *conn)
    .await?;
    let mut numbers_added = false;
    for w in &writes {
        if let FieldWrite::Phone {
            e164,
            main,
            corporate,
        } = w
        {
            numbers_added |=
                add_phone(conn, ctx, person, e164, *main, None, true, *corporate).await?;
        }
    }
    timeline::add(
        conn,
        studio,
        &NewEntry {
            person: SalesPersonId(person),
            at: ctx.now,
            actor: ctx.actor,
            kind: EntryKind::Import,
            summary: format!("Found again in the list {}", ctx.list_name),
            data: json!({ "job_id": ctx.job.id, "list": ctx.list_name, "created": false, "filled": filled }),
            ref_id: Some(ctx.job.id),
        },
    )
    .await?;
    add_remarks_note(conn, ctx, person, row).await?;
    // The index follows what was written, so a later row of the same file sees it.
    if let Some(fresh) = existing_person(conn, person).await? {
        index.add(fresh);
    }
    people::hint_person(
        conn,
        studio,
        existing.owner_id.map(UserId),
        SalesPersonId(person),
    )
    .await?;
    Ok((filled, numbers_added))
}

/// Lock a lead's row (the first lock any write to its numbers takes, so two writes never wait on
/// each other the other way round).
async fn lock_person(conn: &mut PgConnection, person: Uuid) -> Result<(), sqlx::Error> {
    sqlx::query("select id from app.sales_people where id = $1 for update")
        .bind(person)
        .execute(conn)
        .await?;
    Ok(())
}

fn field_name(w: &FieldWrite) -> &'static str {
    match w {
        FieldWrite::Email(_) => "email",
        FieldWrite::JobTitle(_) => "job_title",
        FieldWrite::LinkedinUrl(_) => "linkedin_url",
        FieldWrite::Location(_) => "location",
        FieldWrite::Country(_) => "country",
        FieldWrite::TimeZone(_) => "time_zone",
        FieldWrite::LeadDate(_) => "lead_date",
        FieldWrite::DataSource(_) => "data_source",
        FieldWrite::LeadCategory(_) => "lead_category",
        FieldWrite::ApolloId(_) => "apollo_id",
        FieldWrite::Phone { .. } => "phone",
    }
}

/// How many row numbers are kept per issue (the page names a few and says how many more).
pub const ISSUE_ROWS_KEPT: usize = 5;

/// What the preview counting needs to carry from chunk to chunk.
#[derive(Debug, Default)]
pub struct PreviewState {
    /// What earlier rows would have created, so a person twice in the file counts once as new:
    /// each key with the company (name, site) the file first had them at.
    pub seen: HashMap<String, (Option<String>, Option<String>)>,
    pub issues: HashMap<String, i64>,
    /// The first few row numbers (in the file) behind each issue, so the page can name them.
    pub issue_rows: HashMap<String, Vec<i32>>,
    pub counts: PreviewCounts,
    /// Repeats by how they were found ("by email").
    pub matched_by: HashMap<&'static str, i64>,
    /// Review rows by reason.
    pub review_reasons: HashMap<&'static str, i64>,
}

/// Count one chunk of staged rows as an import would treat them, writing nothing.
pub async fn count_chunk(
    conn: &mut PgConnection,
    job: &ImportJob,
    mapping: &Mapping,
    rows: &[(i32, Staged)],
    state: &mut PreviewState,
) -> Result<(), sqlx::Error> {
    let names = people::status_names(conn).await?;
    let mapped: Vec<MappedRow> = rows
        .iter()
        .map(|(_, s)| map_staged(s, mapping, &names))
        .collect();
    let index = load_index(conn, job.studio(), &mapped).await?;
    let memory = load_memory(conn, job.studio(), &mapped).await?;
    for (row, (n, _)) in mapped.iter().zip(rows) {
        for i in &row.issues {
            *state.issues.entry(i.clone()).or_default() += 1;
            let seen = state.issue_rows.entry(i.clone()).or_default();
            if seen.len() < ISSUE_ROWS_KEPT {
                seen.push(*n);
            }
        }
        let keys = keys_of(row);
        let c = &mut state.counts;
        let plain = plan(row, &index);
        let p = plan_with_memory(row, &index, &memory);
        if p != plain {
            c.remembered += 1;
        }
        match p {
            Plan::Skip(SkipReason::Empty) => c.empty += 1,
            Plan::Skip(SkipReason::NoNumber) => c.no_number += 1,
            Plan::Skip(SkipReason::DecidedBefore) => {}
            Plan::Review(r) => {
                c.review += 1;
                *state.review_reasons.entry(r.as_str()).or_default() += 1;
            }
            Plan::Merge { person, by } => {
                c.repeats += 1;
                *state.matched_by.entry(by.words()).or_default() += 1;
                if index
                    .person(person)
                    .is_some_and(|e| merge_fields(e, row).is_empty())
                {
                    c.nothing_new += 1;
                }
            }
            Plan::Create => {
                // Twice in the file at two companies: the import asks, as for a known lead (a
                // number alone does not say the person moved).
                let moved = keys
                    .iter()
                    .filter(|k| !k.starts_with("phone:"))
                    .find_map(|k| state.seen.get(k))
                    .is_some_and(|(name, site)| {
                        company_moved(
                            name.as_deref(),
                            site.as_deref(),
                            row.company_name.as_deref(),
                            row.website.as_deref(),
                        )
                    });
                if moved {
                    c.review += 1;
                    *state
                        .review_reasons
                        .entry(ReviewReason::MovedCompany.as_str())
                        .or_default() += 1;
                } else if keys.iter().any(|k| state.seen.contains_key(k)) {
                    c.repeats += 1;
                    c.in_file += 1;
                } else {
                    c.new += 1;
                }
            }
        }
        for k in keys {
            state
                .seen
                .entry(k)
                .or_insert_with(|| (row.company_name.clone(), row.website.clone()));
        }
    }
    Ok(())
}

/// The keys a row is known by in the preview's own memory of the file (normalised as the
/// import compares them).
fn keys_of(row: &MappedRow) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(e) = row
        .email
        .as_deref()
        .filter(|e| !domain::sales::imports::is_role_email(e))
        && let Some(k) = email_key(e)
    {
        keys.push(format!("email:{k}"));
    }
    if let Some(l) = row.linkedin_url.as_deref().and_then(linkedin_key) {
        keys.push(format!("linkedin:{l}"));
    }
    if let Some(p) = &row.phone {
        keys.push(format!("phone:{p}"));
    }
    if let Some(a) = &row.apollo_id {
        keys.push(format!("apollo:{a}"));
    }
    if let Some(a) = &row.apollo_person_id {
        keys.push(format!("apollo_person:{a}"));
    }
    if !row.has_identity()
        && let (Some(n), Some(c)) = (row.name.as_deref(), row.company_name.as_deref())
    {
        keys.push(format!("name:{}|{}", person_name_key(n), name_key(c)));
    }
    keys
}

/// The preview in plain sentences: what is new, found, left out or waits, and why.
pub fn preview_lines(state: &PreviewState) -> Vec<String> {
    let c = &state.counts;
    let mut out = Vec::new();
    let rows = |k: i64| {
        if k == 1 {
            "1 row".to_string()
        } else {
            format!("{k} rows")
        }
    };
    let are = |k: i64| if k == 1 { "is" } else { "are" };
    if c.new > 0 {
        out.push(format!(
            "{} {} new and will be added.",
            rows(c.new),
            are(c.new)
        ));
    }
    let found = c.repeats - c.in_file;
    if found > 0 {
        let mut by: Vec<(&&str, &i64)> = state.matched_by.iter().collect();
        by.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let how = by
            .iter()
            .map(|(w, k)| format!("{k} {w}"))
            .collect::<Vec<_>>()
            .join(", ");
        let filled = found - c.nothing_new;
        let what = match (filled, c.nothing_new) {
            (_, 0) => "they get what they are missing".to_string(),
            (0, _) => "the file adds nothing new to them".to_string(),
            (f, s) => format!("{f} get what they are missing, {s} get nothing new"),
        };
        out.push(format!(
            "{} {} leads you already have ({how}): {what}. Their status, owner and what a rep typed stay as they are.",
            rows(found),
            if found == 1 { "matches" } else { "match" }
        ));
    }
    if c.in_file > 0 {
        out.push(format!(
            "{} {} someone earlier in this file and will be counted once.",
            rows(c.in_file),
            if c.in_file == 1 { "repeats" } else { "repeat" }
        ));
    }
    if c.remembered > 0 {
        out.push(format!(
            "{} {} decided in an earlier import and will be handled the same way.",
            rows(c.remembered),
            if c.remembered == 1 { "was" } else { "were" }
        ));
    }
    if c.no_number > 0 {
        out.push(format!(
            "{} {} no mobile number and will be left out (landline, toll-free and company numbers cannot be called).",
            rows(c.no_number),
            if c.no_number == 1 { "has" } else { "have" }
        ));
    }
    if c.review > 0 {
        let mut why: Vec<(&&str, &i64)> = state.review_reasons.iter().collect();
        why.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let why = why
            .iter()
            .filter_map(|(r, k)| ReviewReason::parse(r).map(|r| format!("{k} {}", r.short())))
            .collect::<Vec<_>>()
            .join(", ");
        out.push(format!(
            "{} will wait for your decision after the import ({why}).",
            rows(c.review)
        ));
    }
    if c.empty > 0 {
        out.push(format!(
            "{} {} empty and will be left out.",
            rows(c.empty),
            are(c.empty)
        ));
    }
    out
}

/// The rows of an import by what happened to them: (outcome, reason, decided by a person,
/// repeats someone earlier in the same file, count, landline or customer-care numbers left out).
pub type OutcomeGroup = (String, Option<String>, bool, bool, i64, i64);

/// What happened to an import's rows, grouped for its summary.
pub async fn outcome_groups(
    conn: &mut PgConnection,
    job: Uuid,
) -> Result<Vec<OutcomeGroup>, sqlx::Error> {
    sqlx::query_as(
        "select r.outcome, r.reason, r.decision is not null as decided, \
           (r.outcome = 'merged' and exists (select 1 from app.sales_people_imports pi \
              where pi.job_id = r.job_id and pi.person_id = r.person_id and pi.created)) as in_file, \
           count(*), coalesce(sum(r.left_out_numbers), 0)::bigint \
         from app.sales_import_rows r where r.job_id = $1 and r.outcome is not null \
         group by 1, 2, 3, 4 order by 1, 2",
    )
    .bind(job)
    .fetch_all(conn)
    .await
}

/// An import's result in plain sentences: what was added, matched (and how), filled, left out
/// and why, and what waits.
pub fn result_lines(groups: &[OutcomeGroup]) -> Vec<String> {
    let rows = |k: i64| {
        if k == 1 {
            "1 row".to_string()
        } else {
            format!("{k} rows")
        }
    };
    let sum = |f: &dyn Fn(&OutcomeGroup) -> bool| -> i64 {
        groups.iter().filter(|g| f(g)).map(|g| g.4).sum()
    };
    let mut out = Vec::new();
    let created = sum(&|g| g.0 == "created" && !g.2);
    let no_number = sum(&|g| g.0 == "created" && !g.2 && g.1.as_deref() == Some("no_number"));
    if created > 0 {
        let extra = if no_number > 0 {
            format!(" ({no_number} without a number, as \u{201c}No number found\u{201d})")
        } else {
            String::new()
        };
        out.push(format!("{} added as new leads{extra}.", rows(created)));
    }
    let auto_merged: Vec<&OutcomeGroup> = groups
        .iter()
        .filter(|g| g.0 == "merged" && !g.2 && !g.3)
        .collect();
    let found: i64 = auto_merged.iter().map(|g| g.4).sum();
    if found > 0 {
        let mut by: HashMap<&str, i64> = HashMap::new();
        let mut nothing_new = 0;
        for g in &auto_merged {
            let reason = g.1.as_deref().unwrap_or("");
            let (key, same) = match reason.split_once(':') {
                Some((k, _)) => (k, true),
                None => (reason, false),
            };
            if same {
                nothing_new += g.4;
            }
            let words = By::parse(key).map_or("by an earlier match", By::words);
            *by.entry(words).or_default() += g.4;
        }
        let mut by: Vec<(&str, i64)> = by.into_iter().collect();
        by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let how = by
            .iter()
            .map(|(w, k)| format!("{k} {w}"))
            .collect::<Vec<_>>()
            .join(", ");
        let filled = found - nothing_new;
        let what = match (filled, nothing_new) {
            (_, 0) => "their empty fields were filled".to_string(),
            (0, _) => "the file had nothing new for them".to_string(),
            (f, s) => format!("{f} had empty fields filled, {s} had nothing new"),
        };
        out.push(format!(
            "{} matched leads you already have ({how}): {what}. Status, owner and what a rep typed were left as they were.",
            rows(found)
        ));
    }
    let in_file = sum(&|g| g.0 == "merged" && !g.2 && g.3);
    if in_file > 0 {
        out.push(format!(
            "{} repeated someone earlier in this file and {} counted once.",
            rows(in_file),
            if in_file == 1 { "was" } else { "were" }
        ));
    }
    let remembered = sum(&|g| !g.2 && g.1.as_deref() == Some(SkipReason::DecidedBefore.as_str()));
    if remembered > 0 {
        out.push(format!(
            "{} left out again, as you decided in an earlier import.",
            rows(remembered)
        ));
    }
    let skipped_no_number =
        sum(&|g| g.0 == "skipped" && !g.2 && g.1.as_deref() == Some("no_number"));
    if skipped_no_number > 0 {
        out.push(format!(
            "Skipped, no mobile: {} (no number, or only landline, toll-free or company numbers).",
            rows(skipped_no_number)
        ));
    }
    let left_out: i64 = groups.iter().map(|g| g.5).sum();
    if left_out > 0 {
        out.push(format!(
            "{left_out} landline or customer-care {} left out.",
            if left_out == 1 { "number" } else { "numbers" }
        ));
    }
    let empty = sum(&|g| g.0 == "skipped" && !g.2 && g.1.as_deref() == Some("empty"));
    if empty > 0 {
        out.push(format!("{} left out for being empty.", rows(empty)));
    }
    let decided = sum(&|g| g.2);
    if decided > 0 {
        out.push(format!("{} decided by you in the review.", rows(decided)));
    }
    let waiting: Vec<&OutcomeGroup> = groups.iter().filter(|g| g.0 == "review").collect();
    let open: i64 = waiting.iter().map(|g| g.4).sum();
    if open > 0 {
        let why = waiting
            .iter()
            .filter_map(|g| {
                g.1.as_deref()
                    .and_then(ReviewReason::parse)
                    .map(|r| format!("{} {}", g.4, r.short()))
            })
            .collect::<Vec<_>>()
            .join(", ");
        out.push(format!("{} waiting for your decision ({why}).", rows(open)));
    }
    out
}

/// A review row's reason as plain words, with both sides read: a moved person's line names the
/// two companies.
pub fn review_words(reason: &str, incoming: &MappedRow, matches: &[PersonBrief]) -> String {
    if ReviewReason::parse(reason) != Some(ReviewReason::MovedCompany) {
        return reason_words(reason).to_string();
    }
    let (Some(p), Some(to)) = (matches.first(), incoming.company_name.as_deref()) else {
        return reason_words(reason).to_string();
    };
    let mut out = match p.company_name.as_deref() {
        Some(from) if name_key(from) == name_key(to) => {
            format!("This lead is at {from} now, as in the file.")
        }
        Some(from) => format!("Moved company: {from} \u{2192} {to}."),
        None => format!("The file has this person at {to}."),
    };
    if incoming
        .status
        .as_deref()
        .is_some_and(|s| s != p.status && !matches!(s, "RE" | "FU" | "UNKNOWN"))
    {
        out.push_str(" The file also has a different status; the lead keeps its own.");
    }
    if incoming.raw_email.is_some() {
        out.push_str(" The email in the file cannot be read and is left out.");
    }
    out
}

/// A row's review reason as plain words (for the queue).
pub fn reason_words(reason: &str) -> &'static str {
    ReviewReason::parse(reason).map_or("This row needs a look.", ReviewReason::words)
}

// ------------------------------------------------------------------------------------------
// An Apollo list read into a preview in the background (round 4, 9.6)
// ------------------------------------------------------------------------------------------

/// Where reading an Apollo list into its preview stands: kept in the staged job's `options`
/// under `apollo_stage` (an Apollo preview has no other options until it starts, and starting
/// writes its options afresh). `false` when the job is not a staged one any more.
pub async fn set_apollo_stage(
    conn: &mut PgConnection,
    job: Uuid,
    stage: &serde_json::Value,
) -> Result<bool, sqlx::Error> {
    let r = sqlx::query(
        "update app.sales_import_jobs \
         set options = options || jsonb_build_object('apollo_stage', $2::jsonb) \
         where id = $1 and state = 'staged' and source = 'apollo'",
    )
    .bind(job)
    .bind(stage)
    .execute(conn)
    .await?;
    Ok(r.rows_affected() == 1)
}

/// Remove the staged rows after row `n`: what a run that was stopped half-way staged past the
/// point its retry starts from (a retry reads those pages again, with the same numbers).
pub async fn drop_staged_after(
    conn: &mut PgConnection,
    job: Uuid,
    n: i32,
) -> Result<(), sqlx::Error> {
    sqlx::query("delete from app.sales_import_rows where job_id = $1 and n > $2")
        .bind(job)
        .bind(n)
        .execute(conn)
        .await?;
    Ok(())
}
