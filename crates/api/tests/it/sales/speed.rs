//! Wave 2 speed at full size (integration task I3 step 4, design §14). Ignored: run on demand.
//!
//! ```text
//! cargo test -p api --test it sales::speed -- --ignored --nocapture
//! ```
//!
//! Seeds, with set-based SQL, 10 reps, 12,000 companies, 100,000 people (statuses over the three
//! lanes, follow-ups, retries, parked, Inbox waits, main and second numbers), 150,000 calls over a
//! year and a timeline entry per call plus status changes and notes; runs `ANALYZE`; then times
//! the screens through the HTTP API as the users concerned: warmed once, the median of 5 runs.
//! A miss fails the test (the database is then left in place for `EXPLAIN`).

use std::time::Instant;

use axum::http::{Method, StatusCode};
use db::sales::testing as fx;
use domain::ids::UserId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::retry::ist;
use crate::common::*;

const PEOPLE: i64 = 100_000;
const COMPANIES: i64 = 12_000;
const CALLS: i64 = 150_000;
const RUNS: usize = 5;
/// Today in the seed: Tue 8 Dec 2026, 10:00 in India.
const TUE: (i32, u32, u32) = (2026, 12, 8);

const FIRST: &str = "'Anita','Rohan','Priya','Sana','Vikram','Meena','Arjun','Kiran','Leela','Farhan',\
 'Divya','Ishaan','Neha','Omar','Pooja','Rahul','Tara','Usha','Varun','Zoya','Aditi','Bhavesh',\
 'Chitra','Deepak','Esha','Gaurav','Hema','Imran','Jaya','Kunal','Lakshmi','Manoj','Nisha','Pranav',\
 'Ritu','Suresh','Tanvi','Uday','Vidya','Yash','Aman','Bina','Charu','Dev','Ekta','Firoz','Gita','Hari'";
const LAST: &str = "'Rao','Shah','Nair','Iqbal','Bose','Iyer','Das','Menon','Ali','Pillai','Gupta',\
 'Kapoor','Sheikh','Reddy','Verma','Joshi','Patel','Mehta','Khan','Sharma','Singh','Kumar','Jain',\
 'Agarwal','Banerjee','Chopra','Desai','Fernandes','Ghosh','Hegde','Kulkarni','Mishra','Naidu',\
 'Pandey','Saxena','Thakur','Yadav'";
const WORDS: &str = "'Bright','Lumen','Nord','Kavi','Tidal','Orbit','Cedar','Harbor','Northwind','Summit',\
 'Silver','Blue','Green','Golden','Royal','Prime','Urban','Coastal','Metro','Apex','Nova','Zen','Vista',\
 'Pioneer','Lotus','Indus','Ganga','Saffron','Peacock','Monsoon'";
const KINDS: &str = "'Appliances','Audio','Home','Skincare','Watches','Bikes','Interiors','Textiles',\
 'Foods','Motors','Fashion','Labs','Systems','Studios','Realty','Pharma','Beverages','Toys','Tiles','Paints'";

/// The seed: `'{S}'` the studio (a uuid literal), `{REPS}` the ten reps (a Postgres uuid[] literal).
const SEED: &str = r#"
create temp table seed_reps as
    select r.id, r.n from unnest('{REPS}'::uuid[]) with ordinality as r (id, n);

insert into app.sales_lists (studio_id, name, priority, source)
select '{S}', 'Seed list ' || g, 10 * g + 5, 'sheet' from generate_series(1, 8) g;
create temp table seed_lists as
    select id, row_number() over (order by priority, id) as n
    from app.sales_lists where studio_id = '{S}';

create temp table seed_co_raw as
select gen_random_uuid() as id, '{S}'::uuid as studio_id,
       (array[{WORDS}])[1 + g % 30] || ' ' || (array[{KINDS}])[1 + (g / 30) % 20] || ' ' || g as name,
       'https://www.company' || g || '.example' as website, 'Pune, Maharashtra, India' as location,
       case when g % 10 = 0 then 'AE' else 'IN' end as country,
       (array['Retail','FMCG','Auto','Fashion','Tech','Realty'])[1 + g % 6] as segment,
       'Sub ' || (g % 4) as sub_segment,
       r.id as owner_id
from generate_series(1, {COMPANIES}) g
left join seed_reps r on g % 12 <> 0 and r.n = 1 + (g / 12) % 10;
-- One company record (0097): the company, and its sales part with who added it.
insert into app.companies (id, studio_id, name, website, location, country, created_at, updated_at)
select id, studio_id, name, website, location, country::char(2),
       timestamptz '2025-06-01 00:00+00', timestamptz '2025-06-01 00:00+00'
from seed_co_raw;
insert into app.company_sales (company_id, studio_id, segment, sub_segment, added_by, created_at, updated_at)
select id, studio_id, segment, sub_segment, owner_id,
       timestamptz '2025-06-01 00:00+00', timestamptz '2025-06-01 00:00+00'
from seed_co_raw;
create temp table seed_co as
    select id, owner_id, row_number() over (order by id) as n from seed_co_raw;

-- Statuses spread by a hash of the row number (not by g's remainders, which the companies and
-- reps follow): 30% fresh, 10% retrying, 5% parked, 18% with a follow-up, 5% other working,
-- 5% meetings, 27% closed.
insert into app.sales_people
    (studio_id, company_id, owner_id, name, job_title, email, country, status, lane,
     follow_up_on, follow_up_time, meeting_at, lost_reason, tries, last_try_at, next_try_at, parked_at,
     list_id, lead_date, data_source,
     needs_whatsapp_at, needs_whatsapp_last_at, needs_email_at, needs_email_last_at,
     needs_call_at, needs_call_last_at, needs_preview, created_at, updated_at)
select '{S}', co.id, co.owner_id, x.first || ' ' || x.last, 'Head of Sales',
       lower(x.first) || '.' || lower(x.last) || '.' || g || '@company' || co.n || '.example',
       case when g % 10 = 0 then 'AE' else 'IN' end,
       s.status,
       case when s.status = 'MS' then 'meeting'
            when s.status in ('NI','NNF','CO','LO','COLD','IRRELEVANT') then 'closed'
            else 'working' end,
       case when s.status in ('CB','FP','FU','MB') then date '2026-12-08' + (x.h2 % 41 - 20) end,
       case when s.status = 'CB' and x.h2 % 4 = 0 then time '09:00' + (x.h2 % 10) * interval '1 hour' end,
       case when s.status = 'MS' then t.now + (x.h2 % 30 - 10) * interval '1 day' end,
       case when s.status = 'NI' then (array['Budget','No need','Timing'])[1 + x.h2 % 3] end,
       case when s.status = 'NR' then case when x.b < 40 then 1 + x.h2 % 3 else 4 end else 0 end,
       case when s.status = 'NR' then t.now - (1 + x.h2 % 6) * interval '1 day' end,
       case when s.status = 'NR' and x.b < 40 then t.now + (x.h2 % 145 - 72) * interval '1 hour' end,
       case when s.status = 'NR' and x.b >= 40 then t.now - (x.h2 % 30) * interval '1 day' end,
       l.id, date '2026-12-08' - (x.h2 % 400), 'Sheet A',
       case when x.h3 % 200 = 0 then t.now - (x.h2 % 72) * interval '1 hour' end,
       case when x.h3 % 200 = 0 then t.now - (x.h2 % 72) * interval '1 hour' end,
       case when x.h3 % 300 = 1 then t.now - (x.h2 % 48) * interval '1 hour' end,
       case when x.h3 % 300 = 1 then t.now - (x.h2 % 48) * interval '1 hour' end,
       case when x.h3 % 500 = 2 then t.now - (x.h2 % 24) * interval '1 hour' end,
       case when x.h3 % 500 = 2 then t.now - (x.h2 % 24) * interval '1 hour' end,
       case when x.h3 % 200 = 0 or x.h3 % 300 = 1 or x.h3 % 500 = 2 then 'Hello, about the film' end,
       timestamptz '2025-06-01 00:00+00', timestamptz '2025-06-01 00:00+00'
from generate_series(1, {PEOPLE}) g
join seed_co co on co.n = 1 + g % {COMPANIES}
cross join (select timestamptz '2026-12-08 10:00+05:30' as now) t
cross join lateral (
    select (array[{FIRST}])[1 + g % 48] as first,
           (array[{LAST}])[1 + (g / 48) % 37] as last,
           (hashint4(g) & 2147483647) % 100 as b,
           (hashint4(g + 1000003) & 2147483647) as h2,
           (hashint4(g + 2000003) & 2147483647) as h3) x
left join seed_lists l on x.h2 % 7 <> 0 and l.n = 1 + x.h3 % 10
cross join lateral (
    select case when x.b < 30 then 'UNKNOWN' when x.b < 45 then 'NR' when x.b < 55 then 'CB'
                when x.b < 60 then 'FP' when x.b < 63 then 'FU' when x.b < 65 then 'MB'
                when x.b < 67 then 'NC' when x.b = 67 then 'FOK' when x.b = 68 then 'DC'
                when x.b < 74 then 'MS' when x.b < 84 then 'NI' when x.b < 88 then 'NNF'
                when x.b < 90 then 'CO' when x.b < 93 then 'LO' when x.b < 97 then 'COLD'
                else 'IRRELEVANT' end as status) s;

create temp table seed_p as
    select id, row_number() over (order by id) as n, owner_id, status
    from app.sales_people where studio_id = '{S}';

-- A main number for 98% (search by part of it: +9198 then the row number in 8 digits) and a
-- second one for every fifth person.
insert into app.sales_phones (studio_id, person_id, e164, is_main, valid, created_at)
select '{S}', p.id, '+9198' || lpad(p.n::text, 8, '0'), true, true, timestamptz '2025-06-01 00:00+00'
from seed_p p where p.n % 50 <> 0
union all
select '{S}', p.id, '+9120' || lpad(p.n::text, 8, '0'), false, true, timestamptz '2025-06-01 00:00+00'
from seed_p p where p.n % 5 = 0;

-- Calls go to people already worked (never to a fresh lead), by their owner, over the last year;
-- about 400 of them earlier today.
create temp table seed_called as
    select id, owner_id, row_number() over (order by id) as n
    from seed_p where status <> 'UNKNOWN' and owner_id is not null;

insert into app.sales_calls
    (studio_id, person_id, rep_id, direction, source, number_e164, result, started_at, answered_at,
     ended_at, duration_s, talk_s, wrapped_up_at, created_at)
select '{S}', p.id, p.owner_id, case when g % 20 = 0 then 'in' else 'out' end,
       case when g % 3 = 0 then 'phone' else 'browser' end,
       '+9198' || lpad(p.n::text, 8, '0'),
       case when g % 10 < 3 then 'answered' when g % 10 < 8 then 'no_answer' else 'busy' end,
       t.st, case when g % 10 < 3 then t.st + interval '5 seconds' end, t.st + interval '60 seconds',
       60, case when g % 10 < 3 then 45 else 0 end, t.st + interval '2 minutes', t.st
from generate_series(1, {CALLS}) g
cross join (select count(*)::int as k from seed_called) c
join seed_called p on p.n = 1 + (hashint4(g) & 2147483647) % c.k
cross join lateral (
    select timestamptz '2026-12-08 10:00+05:30' - (g % 365) * interval '1 day'
           - (g % 600) * interval '1 minute' as st) t;

-- The timeline: one entry per call (as the wrap-up writes it; 1 in 40 booked a meeting, 1 in 40
-- a discovery call), 20,000 status changes and 30,000 notes.
insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data, ref_id, created_at)
select c.studio_id, c.person_id, c.started_at + interval '2 minutes', c.rep_id, 'call',
       'CB. Call again next week.',
       jsonb_build_object('connected', c.result = 'answered', 'source', c.source, 'from', 'CB',
                          'to', case get_byte(uuid_send(c.id), 15) % 40 when 0 then 'MS'
                                     when 1 then 'DC' else 'CB' end),
       c.id, c.started_at
from app.sales_calls c where c.studio_id = '{S}' and c.person_id is not null;

insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data, created_at)
select '{S}', p.id, t.at, p.owner_id, 'status', 'Status changed',
       jsonb_build_object('from', 'CB',
                          'to', case g % 5 when 0 then 'MS' when 1 then 'DC' when 2 then 'NI' else 'FP' end,
                          'lost_reason', case when g % 5 = 2 then 'Budget' end),
       t.at
from generate_series(1, 20000) g
cross join (select count(*)::int as k from seed_called) c
join seed_called p on p.n = 1 + (hashint4(g + 7) & 2147483647) % c.k
cross join lateral (
    select timestamptz '2026-12-08 09:00+05:30' - (g % 365) * interval '1 day' as at) t;

insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, created_at)
select '{S}', p.id, t.at, p.owner_id, 'note', 'Spoke to the assistant; try after lunch.', t.at
from generate_series(1, 30000) g
cross join (select count(*)::int as k from seed_p) c
join seed_p p on p.n = 1 + (hashint4(g + 11) & 2147483647) % c.k
cross join lateral (
    select timestamptz '2026-12-08 09:30+05:30' - (g % 365) * interval '1 day' as at) t;

update app.sales_people p set last_call_at = c.last, last_activity_at = c.last
from (select person_id, max(started_at) as last from app.sales_calls
      where studio_id = '{S}' and person_id is not null group by person_id) c
where p.id = c.person_id;

drop table seed_reps, seed_lists, seed_co, seed_co_raw, seed_p, seed_called;
"#;

/// One timed screen.
struct Row {
    what: String,
    who: &'static str,
    target_ms: f64,
    median_ms: f64,
    runs: Vec<f64>,
}

/// One request: (milliseconds, status, body).
async fn timed(
    h: &Harness,
    m: Method,
    uri: &str,
    session: &str,
    body: Option<Value>,
) -> (f64, StatusCode, Value) {
    let start = Instant::now();
    let res = h.call(m, uri, Some(session), body).await;
    let status = res.status();
    let bytes = http_body_util::BodyExt::collect(res.into_body())
        .await
        .unwrap()
        .to_bytes();
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    (
        ms,
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn median(runs: &[f64]) -> f64 {
    let mut v = runs.to_vec();
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

/// Warm once, then the median of [`RUNS`] runs of the same GET.
async fn measure_get(
    h: &Harness,
    what: &str,
    who: &'static str,
    session: &str,
    uri: &str,
    target_ms: f64,
) -> Row {
    let (_, st, body) = timed(h, Method::GET, uri, session, None).await;
    assert_eq!(st, StatusCode::OK, "{uri}: {body}");
    let mut runs = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let (ms, st, _) = timed(h, Method::GET, uri, session, None).await;
        assert_eq!(st, StatusCode::OK, "{uri}");
        runs.push(ms);
    }
    Row {
        what: what.into(),
        who,
        target_ms,
        median_ms: median(&runs),
        runs,
    }
}

async fn scalar(h: &Harness, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
#[ignore = "full-size speed check: run on demand (about a minute)"]
async fn the_screens_are_fast_enough_at_full_size(pool: PgPool) {
    let h = harness(pool).await;
    let w = {
        let mut c = h.db.admin.acquire().await.unwrap();
        fx::world_in(&h.studio, &mut c, h.roles).await.unwrap()
    };
    let mut reps: Vec<UserId> = vec![w.rep_a, w.rep_b];
    for i in 3..=10 {
        let rep = h
            .studio
            .sales_staff(
                &format!("Rep {i}"),
                &format!("rep{i}@xperie.nz"),
                w.roles.sales_rep,
            )
            .await
            .unwrap();
        reps.push(rep);
    }
    let rep_ids = reps
        .iter()
        .map(|r| r.to_string())
        .collect::<Vec<_>>()
        .join(",");

    // Seed.
    let started = Instant::now();
    let sql = SEED
        .replace("'{S}'", &format!("'{}'::uuid", w.studio))
        .replace("{REPS}", &format!("{{{rep_ids}}}"))
        .replace("{FIRST}", FIRST)
        .replace("{LAST}", LAST)
        .replace("{WORDS}", WORDS)
        .replace("{KINDS}", KINDS)
        .replace("{PEOPLE}", &PEOPLE.to_string())
        .replace("{COMPANIES}", &COMPANIES.to_string())
        .replace("{CALLS}", &CALLS.to_string());
    let mut c = h.db.admin.acquire().await.unwrap();
    sqlx::raw_sql(&sql).execute(&mut *c).await.unwrap();
    sqlx::raw_sql("analyze").execute(&mut *c).await.unwrap();
    drop(c);
    let seed_s = started.elapsed().as_secs_f64();

    let counts = [
        ("people", "select count(*) from app.sales_people"),
        ("companies", "select count(*) from app.companies"),
        ("calls", "select count(*) from app.sales_calls"),
        ("phones", "select count(*) from app.sales_phones"),
        ("timeline", "select count(*) from app.sales_timeline"),
        (
            "inbox waits",
            "select count(*) from app.sales_people where needs_whatsapp_at is not null \
             or needs_email_at is not null or needs_call_at is not null",
        ),
        (
            "rep A's people",
            &format!(
                "select count(*) from app.sales_people where owner_id = '{}'",
                w.rep_a
            ),
        ),
    ];
    println!("\nSeeded in {seed_s:.1} s:");
    for (name, q) in counts {
        println!("  {name:<16} {:>8}", scalar(&h, q).await);
    }
    assert!(scalar(&h, "select count(*) from app.sales_people").await >= PEOPLE);

    h.clock.set(ist(TUE, 10, 0));
    let rep = h.session_for(w.rep_a).await;
    let lead = h.session_for(w.lead).await;
    let mut rows: Vec<Row> = Vec::new();

    // Today for a rep.
    rows.push(measure_get(&h, "Today", "rep", &rep, "/api/sales/today", 1000.0).await);
    let (_, _, today) = timed(&h, Method::GET, "/api/sales/today", &rep, None).await;
    let sections: Vec<(String, i64)> = today["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["key"].as_str().unwrap().to_string(),
                s["total"].as_i64().unwrap(),
            )
        })
        .collect();
    println!("  rep A's Today: {sections:?}");

    // The next person: the wrap-up's "save and next" (a missed call from the rep's own phone),
    // each run on another person of the due section; and opening that next person.
    let due: Vec<String> = today["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["items"].as_array().unwrap().iter())
        .map(|i| i["person_id"].as_str().unwrap().to_string())
        .take(RUNS + 1)
        .collect();
    assert_eq!(due.len(), RUNS + 1, "Today lists too few people");
    let miss = json!({ "source": "phone", "connected": false });
    let mut runs = Vec::new();
    let mut next_ids = Vec::new();
    for (i, p) in due.iter().enumerate() {
        let uri = format!("/api/sales/people/{p}/wrap-up");
        let (ms, st, body) = timed(&h, Method::POST, &uri, &rep, Some(miss.clone())).await;
        assert_eq!(st, StatusCode::OK, "{uri}: {body}");
        assert!(body["next_person_id"].is_string(), "{body}");
        next_ids.push(body["next_person_id"].as_str().unwrap().to_string());
        if i > 0 {
            runs.push(ms);
        }
    }
    rows.push(Row {
        what: "Next person (wrap-up, save and next)".into(),
        who: "rep",
        target_ms: 300.0,
        median_ms: median(&runs),
        runs,
    });
    let next = &next_ids[0];
    rows.push(
        measure_get(
            &h,
            "Open the next person (person page)",
            "rep",
            &rep,
            &format!("/api/sales/people/{next}"),
            300.0,
        )
        .await,
    );

    // People search: part of a name, part of a number, an email.
    let email: String = sqlx::query_scalar(
        "select email::text from app.sales_people where owner_id = $1 and email is not null \
         order by id limit 1 offset 500",
    )
    .bind(w.rep_a.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    let number: String = sqlx::query_scalar(
        "select right(ph.e164, 7) from app.sales_phones ph join app.sales_people p on p.id = ph.person_id \
         where p.owner_id = $1 and ph.is_main order by p.id limit 1 offset 700",
    )
    .bind(w.rep_a.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    let searches = [
        ("Search: name part \"anita\"", "anita".to_string()),
        ("Search: name part \"sha\"", "sha".to_string()),
        ("Search: number part (7 digits)", number.clone()),
        ("Search: email", email.clone()),
    ];
    for (who, session) in [("rep", &rep), ("lead", &lead)] {
        for (what, q) in &searches {
            let q: String = url::form_urlencoded::byte_serialize(q.as_bytes()).collect();
            let uri = format!("/api/sales/people?q={q}");
            let row = measure_get(&h, what, who, session, &uri, 300.0).await;
            rows.push(row);
        }
    }
    // Check the searches find what they look for.
    let (_, _, found) = timed(
        &h,
        Method::GET,
        &format!(
            "/api/sales/people?q={}",
            url::form_urlencoded::byte_serialize(email.as_bytes()).collect::<String>()
        ),
        &rep,
        None,
    )
    .await;
    assert_eq!(found["items"].as_array().map(Vec::len), Some(1), "{found}");

    // The Inbox count.
    rows.push(
        measure_get(
            &h,
            "Inbox count",
            "rep",
            &rep,
            "/api/sales/inbox/count",
            100.0,
        )
        .await,
    );
    rows.push(
        measure_get(
            &h,
            "Inbox count (all)",
            "lead",
            &lead,
            "/api/sales/inbox/count?filter=all",
            100.0,
        )
        .await,
    );

    // Numbers for 90 days.
    for by in ["week", "rep", "list"] {
        rows.push(
            measure_get(
                &h,
                &format!("Numbers, 90 days, by {by}"),
                "lead",
                &lead,
                &format!("/api/sales/numbers?from=2026-09-10&to=2026-12-08&by={by}"),
                1000.0,
            )
            .await,
        );
    }
    rows.push(
        measure_get(
            &h,
            "Numbers, 90 days (own)",
            "rep",
            &rep,
            "/api/sales/numbers?from=2026-09-10&to=2026-12-08",
            1000.0,
        )
        .await,
    );

    println!("\n| Measure | As | Target | Median | Pass | Runs (ms) |\n|---|---|---|---|---|---|");
    for r in &rows {
        let runs = r
            .runs
            .iter()
            .map(|ms| format!("{ms:.0}"))
            .collect::<Vec<_>>()
            .join(", ");
        println!(
            "| {} | {} | < {:.0} ms | {:.1} ms | {} | {} |",
            r.what,
            r.who,
            r.target_ms,
            r.median_ms,
            if r.median_ms < r.target_ms {
                "pass"
            } else {
                "MISS"
            },
            runs
        );
    }
    let misses: Vec<&str> = rows
        .iter()
        .filter(|r| r.median_ms >= r.target_ms)
        .map(|r| r.what.as_str())
        .collect();
    assert!(misses.is_empty(), "missed: {misses:?}");
}
