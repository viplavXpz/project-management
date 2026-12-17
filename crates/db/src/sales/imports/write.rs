//! Writing an import, a batch at a time. Every batch is one transaction; every row keeps its
//! outcome, so a batch that was written is never written again.
//!
//! The same row functions serve the review queue (a person's decision on one doubtful row).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use domain::ids::{StudioId, UserId};
use domain::sales::ids::SalesPersonId;
use domain::sales::imports::{
    CompanyWrite, ExistingCompany, ExistingPerson, FieldWrite, LookupIndex, MappedRow, Mapping,
    Plan, PreviewCounts, ReviewReason, SkipReason, company_key, company_matches, map_row,
    merge_company_fields, merge_fields, name_key, plan,
};
use domain::sales::live::SalesTopic;
use domain::sales::phone::zone_for_country;
use domain::sales::status::{Lane, StatusDef, StatusNames};
use domain::sales::timeline::{EntryKind, NewEntry};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use super::BATCH_SIZE;
use super::jobs::{ImportJob, Options};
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
    apollo_id: Option<String>,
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
            apollo_id: r.apollo_id,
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
        }
    }
}

const INDEX_SELECT: &str = "select p.id, p.name, p.email::text as email, p.status, p.owner_id, \
       p.company_id, p.apollo_id, p.job_title, p.linkedin_url, p.location, \
       p.country::text as country, p.time_zone, p.lead_date, p.data_source, p.lead_category, \
       p.list_id, \
       coalesce((select array_agg(ph.e164 order by ph.is_main desc, ph.created_at) \
                 from app.sales_phones ph where ph.person_id = p.id and ph.valid), \
                '{}'::text[]) as phones, \
       exists (select 1 from app.sales_phones ph where ph.person_id = p.id and ph.is_main) as has_main \
     from app.sales_people p";

/// The people already here that any of `rows` could be: by email, by number, by Apollo id.
pub async fn load_index(
    conn: &mut PgConnection,
    studio: StudioId,
    rows: &[MappedRow],
) -> Result<LookupIndex, sqlx::Error> {
    let emails: Vec<String> = rows.iter().filter_map(|r| r.email.clone()).collect();
    let apollo: Vec<String> = rows.iter().filter_map(|r| r.apollo_id.clone()).collect();
    let phones: Vec<String> = rows.iter().filter_map(|r| r.phone.clone()).collect();
    let mut index = LookupIndex::new();
    if emails.is_empty() && apollo.is_empty() && phones.is_empty() {
        return Ok(index);
    }
    // `in (select unnest …)`, not `= any($2)`: a bound array is searched line by line for every
    // row (only a literal one is hashed), 200 case-blind comparisons a person (15 s a batch at
    // 100,000 people); the subquery is hashed once.
    let found: Vec<IndexRow> = sqlx::query_as(&format!(
        "{INDEX_SELECT} where p.studio_id = $1 and ( \
           p.email in (select unnest($2::text[])::public.citext) \
           or p.apollo_id = any($3::text[]) \
           or p.id in (select ph.person_id from app.sales_phones ph \
                       where ph.studio_id = $1 and ph.e164 = any($4::text[])))"
    ))
    .bind(studio.as_uuid())
    .bind(&emails)
    .bind(&apollo)
    .bind(&phones)
    .fetch_all(conn)
    .await?;
    for r in found {
        index.add(r.into());
    }
    Ok(index)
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
    let keep = job.options().keep_without_number;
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
    let mut companies = CompanyCache::new();
    let mut outcomes: Vec<RowOutcome> = Vec::with_capacity(rows.len());
    let mut counts = Counts::default();
    let mut owners: HashSet<Uuid> = HashSet::new();
    let mut touched: Vec<(Uuid, bool)> = Vec::new();
    for (n, row) in &rows {
        let p = plan(row, &index, keep);
        let outcome = apply_plan(conn, &ctx, &mut index, &mut companies, *n, row, p).await?;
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
    sqlx::query(
        "update app.sales_import_rows r set outcome = t.outcome, person_id = t.person_id, \
           reason = t.reason, \
           matches = coalesce(string_to_array(nullif(t.matches, ''), ',')::uuid[], '{}') \
         from unnest($2::int[], $3::text[], $4::uuid[], $5::text[], $6::text[]) \
              as t(n, outcome, person_id, reason, matches) \
         where r.job_id = $1 and r.n = t.n",
    )
    .bind(job)
    .bind(&ns)
    .bind(&kinds)
    .bind(&people)
    .bind(&reasons)
    .bind(&matches)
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
        }),
        Plan::Review(reason) => {
            let matches = index.candidates(row).iter().map(|(p, _)| p.id).collect();
            Ok(RowOutcome {
                n,
                outcome: "review",
                person_id: None,
                reason: Some(reason.as_str().to_string()),
                matches,
            })
        }
        Plan::Create { no_number } => {
            let id = create_person(conn, ctx, index, companies, row, no_number).await?;
            Ok(RowOutcome {
                n,
                outcome: "created",
                person_id: Some(id),
                reason: no_number.then(|| "no_number".to_string()),
                matches: vec![],
            })
        }
        Plan::Merge { person, .. } => {
            merge_into(conn, ctx, index, companies, person, row).await?;
            Ok(RowOutcome {
                n,
                outcome: "merged",
                person_id: Some(person),
                reason: None,
                matches: vec![],
            })
        }
    }
}

fn status_for(ctx: &Ctx<'_>, row: &MappedRow, no_number: bool, has_meeting: bool) -> StatusDef {
    let find = |code: &str| ctx.statuses.iter().find(|d| d.code == code).cloned();
    let fallback = || {
        find("UNKNOWN").unwrap_or(StatusDef {
            code: "UNKNOWN".into(),
            label: "New lead".into(),
            lane: Lane::Working,
            needs_follow_up: false,
            quick_button: false,
            hidden: false,
            position: 0,
        })
    };
    if no_number {
        return find("NNF").unwrap_or_else(fallback);
    }
    match row.status.as_deref().and_then(find) {
        Some(d) if d.code == "MS" && !has_meeting => fallback(),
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
    let nk = name_key(name);
    // Candidates share the start of the name; the key decides.
    let prefix: String = nk
        .split(' ')
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let candidates: Vec<CompanyCandidate> = sqlx::query_as(
        "select c.id, c.name, c.website, c.location, s.segment, s.sub_segment \
         from app.companies c left join app.company_sales s on s.company_id = c.id \
         where c.studio_id = $1 and lower(c.name) like $2 || '%' and c.client_since is null \
         order by c.created_at, c.id limit 100",
    )
    .bind(ctx.job.studio_id)
    .bind(&prefix)
    .fetch_all(&mut *conn)
    .await?;
    for (id, cname, website, location, segment, sub_segment) in candidates {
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
    // A prospect, even when a client has the name: a person merges them, never the machine.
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
pub async fn create_person(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    index: &mut LookupIndex,
    companies: &mut CompanyCache,
    row: &MappedRow,
    no_number: bool,
) -> Result<Uuid, sqlx::Error> {
    let studio = ctx.studio();
    let company = ensure_company(conn, ctx, companies, row).await?;
    let country = row.country();
    // The source's own zone when it gave a real one (Apollo), else the country's.
    let time_zone = row.time_zone.clone().or_else(|| {
        country
            .as_deref()
            .and_then(zone_for_country)
            .map(str::to_string)
    });
    let meeting_at = row.meeting_at(time_zone.as_deref().unwrap_or("Asia/Kolkata"));
    let def = status_for(ctx, row, no_number, meeting_at.is_some());
    let closed = def.lane == Lane::Closed;
    let follow_up_on = (def.needs_follow_up && !closed)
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

    // Numbers: the person's own is the main one, else the company's; the other is kept too.
    let mut phones: Vec<String> = Vec::new();
    let main = row.main_phone().map(str::to_string);
    if let Some(m) = &main {
        add_phone(conn, studio, id, m, true, None, true).await?;
        phones.push(m.clone());
    } else if let Some(raw) = &row.raw_phone {
        add_phone(conn, studio, id, raw, true, Some(raw), false).await?;
    }
    if let (Some(own), Some(corp)) = (&row.phone, &row.corporate_phone)
        && own != corp
    {
        add_phone(conn, studio, id, corp, false, None, true).await?;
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

    index.add(ExistingPerson {
        id,
        name,
        email: row.email.clone(),
        status: def.code,
        owner_id: owner,
        company_id: company,
        apollo_id: row.apollo_id.clone(),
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
        has_main_phone: main.is_some() || row.raw_phone.is_some(),
    });
    Ok(id)
}

async fn add_phone(
    conn: &mut PgConnection,
    studio: StudioId,
    person: Uuid,
    e164: &str,
    main: bool,
    raw: Option<&str>,
    valid: bool,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.sales_phones (studio_id, person_id, e164, is_main, raw, valid, created_at) \
         values ($1, $2, $3, $4, $5, $6, clock_timestamp())",
    )
    .bind(studio.as_uuid())
    .bind(person)
    .bind(e164)
    .bind(main)
    .bind(raw)
    .bind(valid)
    .execute(conn)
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

/// A repeat: fill what is empty (never overwrite), stamp the new list, remember the sighting.
/// Returns the names of the fields that were filled.
pub async fn merge_into(
    conn: &mut PgConnection,
    ctx: &Ctx<'_>,
    index: &mut LookupIndex,
    companies: &mut CompanyCache,
    person: Uuid,
    row: &MappedRow,
) -> Result<Vec<String>, sqlx::Error> {
    let studio = ctx.studio();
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
    if existing.company_id.is_none() && existing.owner_id.is_none() {
        company = ensure_company(conn, ctx, companies, row).await?;
        if company.is_some() {
            filled.push("company".into());
        }
    } else if let (Some(have), Some(name)) = (existing.company_id, row.company_name.as_deref())
        && row.company_facts.is_some()
    {
        // The person's own company is the row's (by name and site): it takes the row's facts
        // where it has none, so an Apollo list imported again fills the companies made before.
        let known: Option<(String, Option<String>)> =
            sqlx::query_as("select name, website from app.companies where id = $1")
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
           job_title = coalesce(nullif(btrim(job_title), ''), $3, job_title), \
           linkedin_url = coalesce(nullif(btrim(linkedin_url), ''), $4, linkedin_url), \
           location = coalesce(nullif(btrim(location), ''), $5, location), \
           country = coalesce(country, $6::text::char(2)), \
           time_zone = coalesce(time_zone, $7), \
           lead_date = coalesce(lead_date, $8), \
           data_source = coalesce(nullif(btrim(data_source), ''), $9, data_source), \
           lead_category = coalesce(nullif(btrim(lead_category), ''), $10, lead_category), \
           apollo_id = coalesce(apollo_id, $11), \
           do_not_contact = do_not_contact or $12, \
           company_id = coalesce(company_id, $13), \
           list_id = $14, updated_at = $15, \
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
    for w in &writes {
        if let FieldWrite::Phone { e164, main } = w {
            add_phone(conn, studio, person, e164, *main, None, true).await?;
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
    Ok(filled)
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
    /// What earlier chunks would have created, so a person twice in the file counts once as new.
    pub seen: HashSet<String>,
    pub issues: HashMap<String, i64>,
    /// The first few row numbers (in the file) behind each issue, so the page can name them.
    pub issue_rows: HashMap<String, Vec<i32>>,
    pub counts: PreviewCounts,
}

/// Count one chunk of staged rows as an import would treat them, writing nothing.
pub async fn count_chunk(
    conn: &mut PgConnection,
    job: &ImportJob,
    mapping: &Mapping,
    options: &Options,
    rows: &[(i32, Staged)],
    state: &mut PreviewState,
) -> Result<(), sqlx::Error> {
    let names = people::status_names(conn).await?;
    let mapped: Vec<MappedRow> = rows
        .iter()
        .map(|(_, s)| map_staged(s, mapping, &names))
        .collect();
    let index = load_index(conn, job.studio(), &mapped).await?;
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
        match plan(row, &index, options.keep_without_number) {
            Plan::Skip(SkipReason::Empty) => c.empty += 1,
            Plan::Skip(SkipReason::NoNumber) => c.no_number += 1,
            Plan::Review(_) => c.review += 1,
            Plan::Merge { .. } => c.repeats += 1,
            Plan::Create { no_number: true } => c.no_number += 1,
            Plan::Create { no_number: false } => {
                if keys.iter().any(|k| state.seen.contains(k)) {
                    c.repeats += 1;
                } else {
                    c.new += 1;
                }
            }
        }
        state.seen.extend(keys);
    }
    Ok(())
}

fn keys_of(row: &MappedRow) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(e) = &row.email {
        keys.push(format!("email:{e}"));
    }
    if let Some(p) = &row.phone {
        keys.push(format!("phone:{p}"));
    }
    if let Some(a) = &row.apollo_id {
        keys.push(format!("apollo:{a}"));
    }
    keys
}

/// A row's review reason as plain words (for the queue).
pub fn reason_words(reason: &str) -> &'static str {
    ReviewReason::parse(reason).map_or("This row needs a look.", ReviewReason::words)
}
