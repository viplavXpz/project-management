//! Sales tables, lane A (13 Dec 2026): the People, Companies and Today tables through the API:
//! filters of every kind, every sort both ways, paging with equal values, a rep's own rows only,
//! the old parameters, the filter choices, the export and the person edits the cells use.
//!
//! The harness clock is 2026-12-01 09:00 UTC: today for the reps (Kolkata) is 1 December.

use axum::http::{Method, StatusCode};
use db::sales::testing::{self as fx, SalesWorld};
use domain::clock::Clock;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::people::{send, setup};
use super::today::person_with;
use crate::common::*;

fn names_of(b: &Value) -> Vec<String> {
    let mut n: Vec<String> = b["items"]
        .as_array()
        .unwrap_or_else(|| panic!("no items: {b}"))
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect();
    n.sort();
    n
}

fn in_order(b: &Value) -> Vec<String> {
    b["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect()
}

async fn get(h: &Harness, who: UserId, uri: &str) -> (StatusCode, Value) {
    send(h, who, Method::GET, uri, None).await
}

/// The five people the condition tests read, all rep A's.
async fn five(h: &Harness, w: &SalesWorld) {
    let a = Some(w.rep_a);
    let hot = w.list_hot.as_uuid();
    let cold = w.list_cold.as_uuid();
    person_with(
        h,
        w,
        a,
        "Anita Rao",
        "CB",
        &format!(
            "follow_up_on = '2026-11-28', tries = 3, job_title = 'CEO', email = 'anita@x.com', \
             list_id = '{hot}', data_source = 'Apollo', last_call_at = '2026-11-01 10:00+00'"
        ),
    )
    .await;
    person_with(
        h,
        w,
        a,
        "Bharat Das",
        "CB",
        "follow_up_on = '2026-12-01', follow_up_time = '15:30', tries = 0, country = 'AE', \
         last_activity_at = '2026-11-30 10:00+00'",
    )
    .await;
    person_with(
        h,
        w,
        a,
        "Chitra Nair",
        "UNKNOWN",
        &format!("tries = 5, country = null, list_id = '{cold}', data_source = 'Import'"),
    )
    .await;
    person_with(
        h,
        w,
        a,
        "Dev Patel",
        "NI",
        "tries = 1, do_not_contact = true, email_opt_out = true",
    )
    .await;
    person_with(
        h,
        w,
        a,
        "Esha Menon",
        "MS",
        "follow_up_on = '2026-12-05', tries = 2, parked_at = '2026-11-20 10:00+00'",
    )
    .await;
    // Anita has a note.
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, kind, summary) \
         select studio_id, id, '2026-11-20 10:00+00', 'note', 'Hello there' \
         from app.sales_people where name = 'Anita Rao'",
    )
    .execute(&h.db.admin)
    .await
    .unwrap();
}

async fn names_for(h: &Harness, w: &SalesWorld, filters: &[&str]) -> Vec<String> {
    let mut uri = String::from("/api/sales/people?limit=100");
    for f in filters {
        uri.push_str("&f=");
        uri.push_str(f);
    }
    let (st, b) = get(h, w.rep_a, &uri).await;
    assert_eq!(st, StatusCode::OK, "{uri}: {b}");
    names_of(&b)
}

// ---------------------------------------------------------------------------------------------
// Conditions
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_condition_of_every_kind(pool: PgPool) {
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    let (hot, cold) = (w.list_hot.as_uuid(), w.list_cold.as_uuid());
    let all = [
        "Anita Rao",
        "Bharat Das",
        "Chitra Nair",
        "Dev Patel",
        "Esha Menon",
    ];
    let cases: Vec<(String, Vec<&str>)> = vec![
        // text
        (
            "name:contains:RA".into(),
            vec!["Anita Rao", "Bharat Das", "Chitra Nair"],
        ),
        (
            "name:not_contains:ra".into(),
            vec!["Dev Patel", "Esha Menon"],
        ),
        (
            "job_title:empty".into(),
            vec!["Bharat Das", "Chitra Nair", "Dev Patel", "Esha Menon"],
        ),
        ("job_title:not_empty".into(), vec!["Anita Rao"]),
        ("company:contains:anita".into(), vec!["Anita Rao"]),
        ("last_note:contains:hello".into(), vec!["Anita Rao"]),
        (
            "last_note:empty".into(),
            vec!["Bharat Das", "Chitra Nair", "Dev Patel", "Esha Menon"],
        ),
        ("main_number:contains:%2B91%209876".into(), all.to_vec()),
        ("main_number:not_contains:98765".into(), vec![]),
        ("time_zone:contains:kolkata".into(), all.to_vec()),
        // choice
        ("status:any_of:CB".into(), vec!["Anita Rao", "Bharat Das"]),
        ("status:any_of:cb".into(), vec!["Anita Rao", "Bharat Das"]),
        (
            "status:none_of:CB,NI".into(),
            vec!["Chitra Nair", "Esha Menon"],
        ),
        ("status:any_of:GONE".into(), vec![]),
        ("status:none_of:GONE".into(), all.to_vec()),
        ("stage:any_of:closed".into(), vec!["Dev Patel"]),
        (
            "stage:none_of:working".into(),
            vec!["Dev Patel", "Esha Menon"],
        ),
        (
            "country:any_of:IN".into(),
            vec!["Anita Rao", "Dev Patel", "Esha Menon"],
        ),
        (
            "country:any_of:AE,_none".into(),
            vec!["Bharat Das", "Chitra Nair"],
        ),
        ("country:none_of:IN,_none".into(), vec!["Bharat Das"]),
        (
            "country:none_of:IN".into(),
            vec!["Bharat Das", "Chitra Nair"],
        ),
        ("country:empty".into(), vec!["Chitra Nair"]),
        (format!("list:any_of:{hot}"), vec!["Anita Rao"]),
        (
            format!("list:any_of:{hot},{cold}"),
            vec!["Anita Rao", "Chitra Nair"],
        ),
        (
            format!("list:none_of:{hot}"),
            vec!["Bharat Das", "Chitra Nair", "Dev Patel", "Esha Menon"],
        ),
        (
            "list:empty".into(),
            vec!["Bharat Das", "Dev Patel", "Esha Menon"],
        ),
        ("source:any_of:Apollo".into(), vec!["Anita Rao"]),
        (
            "source:empty".into(),
            vec!["Bharat Das", "Dev Patel", "Esha Menon"],
        ),
        // date
        ("follow_up:late".into(), vec!["Anita Rao"]),
        ("follow_up:today".into(), vec!["Bharat Das"]),
        ("follow_up:next_7".into(), vec!["Bharat Das", "Esha Menon"]),
        ("follow_up:last_7".into(), vec!["Anita Rao", "Bharat Das"]),
        ("follow_up:last_30".into(), vec!["Anita Rao", "Bharat Das"]),
        ("follow_up:before:2026-12-01".into(), vec!["Anita Rao"]),
        ("follow_up:after:2026-12-01".into(), vec!["Esha Menon"]),
        (
            "follow_up:between:2026-12-01,2026-12-05".into(),
            vec!["Bharat Das", "Esha Menon"],
        ),
        ("follow_up:empty".into(), vec!["Chitra Nair", "Dev Patel"]),
        ("last_call:before:2026-11-29".into(), vec!["Anita Rao"]),
        (
            "last_call:empty".into(),
            vec!["Bharat Das", "Chitra Nair", "Dev Patel", "Esha Menon"],
        ),
        ("last_activity:last_7".into(), vec!["Bharat Das"]),
        ("added_on:after:2020-01-01".into(), all.to_vec()),
        ("parked_on:before:2026-12-01".into(), vec!["Esha Menon"]),
        // number
        ("tries:gte:3".into(), vec!["Anita Rao", "Chitra Nair"]),
        ("tries:eq:0".into(), vec!["Bharat Das"]),
        ("tries:lte:1".into(), vec!["Bharat Das", "Dev Patel"]),
        ("tries:between:2,3".into(), vec!["Anita Rao", "Esha Menon"]),
        // yes / no
        ("do_not_contact:yes".into(), vec!["Dev Patel"]),
        (
            "do_not_contact:no".into(),
            vec!["Anita Rao", "Bharat Das", "Chitra Nair", "Esha Menon"],
        ),
        ("no_email:yes".into(), vec!["Dev Patel"]),
        ("no_whatsapp:yes".into(), vec![]),
        ("parked:yes".into(), vec!["Esha Menon"]),
        (
            "parked:no".into(),
            vec!["Anita Rao", "Bharat Das", "Chitra Nair", "Dev Patel"],
        ),
        ("has_email:yes".into(), vec!["Anita Rao"]),
        (
            "has_email:no".into(),
            vec!["Bharat Das", "Chitra Nair", "Dev Patel", "Esha Menon"],
        ),
        ("has_number:yes".into(), all.to_vec()),
        ("has_number:no".into(), vec![]),
    ];
    for (f, want) in cases {
        let got = names_for(&h, &w, &[&f]).await;
        assert_eq!(got, want, "f={f}");
    }
    // Filters are ANDed.
    assert_eq!(
        names_for(&h, &w, &["country:any_of:IN", "status:any_of:CB"]).await,
        ["Anita Rao"]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_wrong_filter_or_sort_is_a_422_with_words(pool: PgPool) {
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    for (uri, code) in [
        ("/api/sales/people?f=tries:gte:many", "invalid_filter"),
        ("/api/sales/people?f=nothing:contains:x", "invalid_filter"),
        (
            "/api/sales/people?f=their_time:contains:x",
            "invalid_filter",
        ),
        (
            "/api/sales/people?f=follow_up:between:2026-12-09,2026-12-01",
            "invalid_filter",
        ),
        ("/api/sales/people?f=owner:empty", "invalid_filter"),
        ("/api/sales/people?f=booked_by:empty", "invalid_filter"),
        ("/api/sales/people?sort=their_time:asc", "invalid_sort"),
        ("/api/sales/people?sort=owner:asc", "invalid_sort"),
        ("/api/sales/people?sort=name:sideways", "invalid_sort"),
        ("/api/sales/companies?f=tries:gte:1", "invalid_filter"),
        ("/api/sales/companies?sort=tries:asc", "invalid_sort"),
    ] {
        let (st, b) = get(&h, w.rep_a, uri).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {b}");
        assert_eq!(b["code"], code, "{uri}: {b}");
        assert!(
            b["message"].as_str().is_some_and(|m| !m.is_empty()),
            "{uri}: {b}"
        );
    }
    let (_, b) = get(&h, w.rep_a, "/api/sales/people?f=tries:gte:many").await;
    assert_eq!(b["message"], "Filter 1 (tries): 'many' is not a number.");
    // More than 12 filters.
    let many = (0..13).map(|_| "&f=parked:no").collect::<String>();
    let (st, b) = get(&h, w.rep_a, &format!("/api/sales/people?x=1{many}")).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    // The lead may use Owner.
    let (st, _) = get(
        &h,
        w.lead,
        "/api/sales/people?f=owner:empty&sort=owner:desc",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    // A text over 80 characters.
    let long = "x".repeat(81);
    let (st, _) = get(
        &h,
        w.rep_a,
        &format!("/api/sales/people?f=name:contains:{long}"),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
}

// ---------------------------------------------------------------------------------------------
// Sort and paging
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn each_sort_both_ways_with_empty_values_last(pool: PgPool) {
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    let uri = |s: &str| format!("/api/sales/people?limit=100&sort={s}");
    // Name.
    let (_, b) = get(&h, w.rep_a, &uri("name:asc")).await;
    assert_eq!(
        in_order(&b),
        [
            "Anita Rao",
            "Bharat Das",
            "Chitra Nair",
            "Dev Patel",
            "Esha Menon"
        ]
    );
    let (_, b) = get(&h, w.rep_a, &uri("name:desc")).await;
    assert_eq!(
        in_order(&b),
        [
            "Esha Menon",
            "Dev Patel",
            "Chitra Nair",
            "Bharat Das",
            "Anita Rao"
        ]
    );
    // Follow-up: by date then time; the two with none last in both directions (then by id).
    let (_, up) = get(&h, w.rep_a, &uri("follow_up:asc")).await;
    assert_eq!(
        &in_order(&up)[..3],
        ["Anita Rao", "Bharat Das", "Esha Menon"]
    );
    let (_, down) = get(&h, w.rep_a, &uri("follow_up:desc")).await;
    assert_eq!(
        &in_order(&down)[..3],
        ["Esha Menon", "Bharat Das", "Anita Rao"]
    );
    let tail = |b: &Value| {
        let mut t = in_order(b)[3..].to_vec();
        t.sort();
        t
    };
    assert_eq!(tail(&up), ["Chitra Nair", "Dev Patel"]);
    assert_eq!(tail(&down), ["Chitra Nair", "Dev Patel"]);
    // Country: Bharat AE before the IN people; Chitra (none) last both ways.
    let (_, up) = get(&h, w.rep_a, &uri("country:asc")).await;
    assert_eq!(in_order(&up)[0], "Bharat Das");
    assert_eq!(in_order(&up)[4], "Chitra Nair");
    let (_, down) = get(&h, w.rep_a, &uri("country:desc")).await;
    assert_eq!(in_order(&down)[4], "Chitra Nair");
    // Tries.
    let (_, up) = get(&h, w.rep_a, &uri("tries:asc")).await;
    assert_eq!(
        in_order(&up),
        [
            "Bharat Das",
            "Dev Patel",
            "Esha Menon",
            "Anita Rao",
            "Chitra Nair"
        ]
    );
    let (_, down) = get(&h, w.rep_a, &uri("tries:desc")).await;
    assert_eq!(
        in_order(&down),
        [
            "Chitra Nair",
            "Anita Rao",
            "Esha Menon",
            "Dev Patel",
            "Bharat Das"
        ]
    );
    // Stage: working < meeting < closed.
    let (_, up) = get(&h, w.rep_a, &uri("stage:asc")).await;
    let o = in_order(&up);
    assert_eq!(&o[3..], ["Esha Menon", "Dev Patel"]);
    // Status by its place in the list (New lead, Call back, ..., Meeting scheduled, ..., Not interested).
    let (_, up) = get(&h, w.rep_a, &uri("status:asc")).await;
    assert_eq!(in_order(&up)[0], "Chitra Nair");
    // Every sortable column of People answers both ways, with the same five people.
    for col in [
        "name",
        "company",
        "job_title",
        "status",
        "stage",
        "follow_up",
        "last_note",
        "tries",
        "last_activity",
        "last_call",
        "country",
        "main_number",
        "email",
        "list",
        "source",
        "added_on",
        "parked",
        "parked_on",
        "do_not_contact",
        "no_whatsapp",
        "no_email",
        "linkedin",
        "location",
        "time_zone",
    ] {
        for dir in ["asc", "desc"] {
            let (st, b) = get(&h, w.rep_a, &uri(&format!("{col}:{dir}"))).await;
            assert_eq!(st, StatusCode::OK, "{col}:{dir}: {b}");
            assert_eq!(b["items"].as_array().unwrap().len(), 5, "{col}:{dir}");
        }
    }
    // The lead's own columns.
    for col in ["owner", "booked_by"] {
        for dir in ["asc", "desc"] {
            let (st, b) = get(&h, w.lead, &uri(&format!("{col}:{dir}"))).await;
            assert_eq!(st, StatusCode::OK, "{col}:{dir}: {b}");
        }
    }
}

/// The ids of every page of `uri`, walked by cursor.
async fn walk(h: &Harness, who: UserId, uri: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut cursor: Option<String> = None;
    for _ in 0..50 {
        let u = match &cursor {
            None => uri.to_string(),
            Some(c) => format!("{uri}&cursor={c}"),
        };
        let (st, b) = get(h, who, &u).await;
        assert_eq!(st, StatusCode::OK, "{u}: {b}");
        ids.extend(
            b["items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| p["id"].as_str().unwrap().to_string()),
        );
        match b["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => return ids,
        }
    }
    panic!("the cursor never ended: {uri}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn paging_under_equal_sort_values_repeats_and_skips_nothing(pool: PgPool) {
    // Review focus 1: Status, Owner, empty dates, tries and stage with many equal values.
    let (h, w) = setup(pool).await;
    for i in 0..9 {
        let owner = if i % 2 == 0 { w.rep_a } else { w.rep_b };
        let set = match i % 3 {
            0 => "tries = 2".to_string(),
            1 => "tries = 2, follow_up_on = '2026-12-03'".to_string(),
            _ => "tries = 0, country = null".to_string(),
        };
        let status = if i < 6 { "CB" } else { "UNKNOWN" };
        person_with(&h, &w, Some(owner), &format!("Same {i}"), status, &set).await;
    }
    for sort in [
        "name:asc",
        "name:desc",
        "status:asc",
        "status:desc",
        "stage:asc",
        "owner:asc",
        "owner:desc",
        "follow_up:asc",
        "follow_up:desc",
        "tries:asc",
        "tries:desc",
        "country:asc",
        "country:desc",
        "last_note:asc",
    ] {
        let base = format!("/api/sales/people?sort={sort}");
        let whole = walk(&h, w.lead, &format!("{base}&limit=100")).await;
        assert_eq!(whole.len(), 9, "{sort}");
        let paged = walk(&h, w.lead, &format!("{base}&limit=2")).await;
        assert_eq!(
            paged, whole,
            "{sort}: a row repeated, skipped or moved between pages"
        );
        let mut sorted = paged.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), 9, "{sort}");
    }
    // Companies too: reps and people count are the same for many.
    for sort in [
        "reps:asc",
        "stage:desc",
        "people:desc",
        "country:asc",
        "name:desc",
        "last_activity:asc",
    ] {
        let base = format!("/api/sales/companies?sort={sort}");
        let whole = walk(&h, w.lead, &format!("{base}&limit=100")).await;
        let paged = walk(&h, w.lead, &format!("{base}&limit=2")).await;
        assert_eq!(paged, whole, "{sort}");
        assert_eq!(whole.len(), 9, "{sort}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_cursor_belongs_to_its_sort(pool: PgPool) {
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    let (_, b) = get(&h, w.rep_a, "/api/sales/people?limit=2&sort=tries:asc").await;
    let c = b["next_cursor"].as_str().unwrap().to_string();
    // Another sort, another direction, garbage: 400 invalid_request.
    for uri in [
        format!("/api/sales/people?limit=2&sort=tries:desc&cursor={c}"),
        format!("/api/sales/people?limit=2&sort=name:asc&cursor={c}"),
        format!("/api/sales/people?limit=2&cursor={c}"),
        "/api/sales/people?cursor=not-a-cursor".to_string(),
        "/api/sales/people?cursor=eyJ4IjoxfQ".to_string(),
    ] {
        let (st, b) = get(&h, w.rep_a, &uri).await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{uri}: {b}");
        assert_eq!(b["error"], "invalid_request");
    }
    // The same sort accepts it.
    let (st, _) = get(
        &h,
        w.rep_a,
        &format!("/api/sales/people?limit=2&sort=tries:asc&cursor={c}"),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn total_and_matching_come_on_the_first_page_only(pool: PgPool) {
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    person_with(&h, &w, Some(w.rep_b), "Other Rep", "CB", "").await;
    let (_, b) = get(&h, w.rep_a, "/api/sales/people?limit=2&f=status:any_of:CB").await;
    assert_eq!(b["total"], 5, "{b}");
    assert_eq!(b["matching"], 2, "{b}");
    assert_eq!(b["tries_max"], 5, "{b}");
    let c = b["next_cursor"].as_str();
    assert!(c.is_none(), "two matches fit one page of two: {b}");
    let (_, b) = get(&h, w.rep_a, "/api/sales/people?limit=2").await;
    assert_eq!(
        (b["total"].clone(), b["matching"].clone()),
        (json!(5), json!(5))
    );
    let c = b["next_cursor"].as_str().unwrap().to_string();
    let (_, b) = get(
        &h,
        w.rep_a,
        &format!("/api/sales/people?limit=2&cursor={c}"),
    )
    .await;
    assert!(b["total"].is_null() && b["matching"].is_null(), "{b}");
    // The lead counts everyone; companies count the same way.
    let (_, b) = get(&h, w.lead, "/api/sales/people").await;
    assert_eq!(b["total"], 6);
    let (_, b) = get(&h, w.rep_a, "/api/sales/companies?f=people:gte:1").await;
    assert_eq!(
        (b["total"].clone(), b["matching"].clone()),
        (json!(5), json!(5))
    );
}

// ---------------------------------------------------------------------------------------------
// A rep's own rows only
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_filtering_sorting_counting_and_exporting_reaches_only_their_own(pool: PgPool) {
    // Review focus 2.
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    person_with(
        &h,
        &w,
        Some(w.rep_b),
        "Rohan Shah",
        "CB",
        "tries = 9, follow_up_on = '2026-11-01'",
    )
    .await;
    person_with(&h, &w, Some(w.rep_b), "Rina Shah", "UNKNOWN", "tries = 9").await;
    for uri in [
        "/api/sales/people?limit=100",
        "/api/sales/people?limit=100&f=tries:gte:9",
        "/api/sales/people?limit=100&f=status:any_of:CB&sort=tries:desc",
        "/api/sales/people?limit=100&f=follow_up:late",
        "/api/sales/people?limit=100&q=shah",
        "/api/sales/people?limit=100&f=name:contains:shah",
        &format!("/api/sales/people?limit=100&owner_id={}", w.rep_b),
        &format!("/api/sales/people?limit=100&f=owner:any_of:{}", w.rep_b),
    ] {
        let (st, b) = get(&h, w.rep_a, uri).await;
        if uri.contains("f=owner:") {
            // Owner is not a column of a rep's.
            assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {b}");
            continue;
        }
        // Every other address answers, and never with rep B's people (the old owner_id
        // parameter changes nothing for a rep: it answers nothing, not an error).
        assert_eq!(st, StatusCode::OK, "{uri}: {b}");
        assert!(
            !names_of(&b).iter().any(|n| n.contains("Shah")),
            "{uri}: rep A saw rep B's people: {b}"
        );
        if uri.contains("tries:gte:9") {
            assert_eq!(b["matching"], 0, "{uri}: {b}");
        }
    }
    // Sorting by Owner or Booked by through the API is refused for a rep, on both tables.
    for uri in [
        "/api/sales/people?sort=owner:asc",
        "/api/sales/people?sort=owner:desc",
        "/api/sales/people?sort=booked_by:asc",
        "/api/sales/companies?sort=owner:asc",
    ] {
        let (st, b) = get(&h, w.rep_a, uri).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {b}");
        assert_eq!(b["code"], "invalid_sort", "{uri}");
    }
    // The counts are rep A's alone.
    let (_, b) = get(&h, w.rep_a, "/api/sales/people?f=tries:gte:9").await;
    assert_eq!(
        (b["total"].clone(), b["matching"].clone()),
        (json!(5), json!(0))
    );
    let (_, b) = get(&h, w.lead, "/api/sales/people?f=tries:gte:9").await;
    assert_eq!(
        (b["total"].clone(), b["matching"].clone()),
        (json!(7), json!(2))
    );
    // A rep has no Owner or Booked-by anywhere: not in the rows, the choices or the export.
    let (_, b) = get(&h, w.rep_a, "/api/sales/people?limit=100").await;
    assert!(
        b["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["owner_id"].is_null() && p["sdr_id"].is_null())
    );
    for col in ["owner", "booked_by"] {
        let (st, b) = get(
            &h,
            w.rep_a,
            &format!("/api/sales/people/choices?column={col}"),
        )
        .await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
        assert_eq!(b["code"], "invalid_filter");
    }
    // Export needs the right to see everything: a rep gets Not found.
    for uri in ["/api/sales/people/export", "/api/sales/companies/export"] {
        let (st, _) = get(&h, w.rep_a, uri).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{uri}");
    }
    // The country choices count rep A's rows only.
    let (st, b) = get(&h, w.rep_a, "/api/sales/people/choices?column=country").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let total: i64 = b["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["count"].as_i64().unwrap())
        .sum();
    assert_eq!(total + b["empty_count"].as_i64().unwrap(), 5, "{b}");
    // Companies the same.
    let (_, b) = get(&h, w.rep_a, "/api/sales/companies?limit=100").await;
    assert_eq!(b["items"].as_array().unwrap().len(), 5);
    assert_eq!(b["total"], 5);
}

// ---------------------------------------------------------------------------------------------
// The old parameters
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_old_parameters_answer_as_before(pool: PgPool) {
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    let hot = w.list_hot.as_uuid();
    let q = |p: &str| format!("/api/sales/people?limit=100&{p}");
    for (p, want) in [
        ("status=CB".to_string(), vec!["Anita Rao", "Bharat Das"]),
        ("status=cb".to_string(), vec!["Anita Rao", "Bharat Das"]),
        ("status=NOPE".to_string(), vec![]),
        ("lane=closed".to_string(), vec!["Dev Patel"]),
        ("country=ae".to_string(), vec!["Bharat Das"]),
        (
            "country=nonsense".to_string(),
            vec![
                "Anita Rao",
                "Bharat Das",
                "Chitra Nair",
                "Dev Patel",
                "Esha Menon",
            ],
        ),
        ("follow_up=late".to_string(), vec!["Anita Rao"]),
        ("follow_up=today".to_string(), vec!["Bharat Das"]),
        ("follow_up=future".to_string(), vec!["Esha Menon"]),
        (
            "follow_up=none".to_string(),
            vec!["Chitra Nair", "Dev Patel"],
        ),
        (format!("list_id={hot}"), vec!["Anita Rao"]),
        ("parked=true".to_string(), vec!["Esha Menon"]),
        (
            "parked=false".to_string(),
            vec!["Anita Rao", "Bharat Das", "Chitra Nair", "Dev Patel"],
        ),
        ("q=anita".to_string(), vec!["Anita Rao"]),
        ("status=CB&follow_up=late".to_string(), vec!["Anita Rao"]),
        // Mixed with the new ones: ANDed.
        ("status=CB&f=tries:gte:3".to_string(), vec!["Anita Rao"]),
    ] {
        let (st, b) = get(&h, w.rep_a, &q(&p)).await;
        assert_eq!(st, StatusCode::OK, "{p}: {b}");
        assert_eq!(names_of(&b), want, "{p}");
    }
    let (st, _) = get(&h, w.rep_a, &q("follow_up=sometime")).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    // The lead's unassigned pool and owner filter.
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::person_alone(&mut c, w.studio, None, "Pool Person", "UNKNOWN", None)
        .await
        .unwrap();
    drop(c);
    let (_, b) = get(&h, w.lead, "/api/sales/people?unassigned=true").await;
    assert_eq!(names_of(&b), ["Pool Person"]);
    let (_, b) = get(&h, w.lead, "/api/sales/people?limit=100&f=owner:empty").await;
    assert_eq!(names_of(&b), ["Pool Person"]);
    let (_, b) = get(
        &h,
        w.lead,
        &format!("/api/sales/people?limit=100&owner_id={}", w.rep_a),
    )
    .await;
    assert_eq!(b["items"].as_array().unwrap().len(), 5);
    // Without `limit` the page stays 50, and the old fields are all there.
    let (_, b) = get(&h, w.rep_a, "/api/sales/people").await;
    let first = &b["items"][0];
    for field in [
        "id",
        "name",
        "job_title",
        "company_id",
        "company_name",
        "status",
        "status_code",
        "status_label",
        "lane",
        "follow_up_on",
        "follow_up_time",
        "main_phone",
        "country",
        "time_zone",
        "tries",
        "parked",
        "last_activity_at",
        "owner_id",
        "owner_name",
        "sdr_id",
        "sdr_name",
    ] {
        assert!(
            first.get(field).is_some(),
            "the old field {field} is gone: {first}"
        );
    }
    // New row fields.
    for field in [
        "updated_at",
        "last_note",
        "local_time",
        "inside_hours",
        "email",
        "data_source",
        "added_at",
        "do_not_contact",
    ] {
        assert!(first.get(field).is_some(), "missing {field}: {first}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_old_cursor_still_works_with_the_default_sort(pool: PgPool) {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    let (_, b) = get(&h, w.rep_a, "/api/sales/people?limit=2").await;
    let id = b["items"][1]["id"].as_str().unwrap();
    let old = URL_SAFE_NO_PAD.encode(format!("{id}|bharat das"));
    let (st, b) = get(
        &h,
        w.rep_a,
        &format!("/api/sales/people?limit=2&cursor={old}"),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(in_order(&b), ["Chitra Nair", "Dev Patel"]);
}

// ---------------------------------------------------------------------------------------------
// Companies
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn companies_filter_sort_and_count_open_leads(pool: PgPool) {
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    sqlx::query(
        "update app.companies set website = 'https://a.example' where name = 'Anita Rao Co'",
    )
    .execute(&h.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "update app.company_sales s set segment = 'Audio' from app.companies c \
         where c.id = s.company_id and c.name = 'Anita Rao Co'",
    )
    .execute(&h.db.admin)
    .await
    .unwrap();
    // A company with two people, one closed and one parked: no open leads.
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Zed Films")
        .await
        .unwrap();
    fx::person(&mut c, co, "Zed One", "NI", None).await.unwrap();
    let p2 = fx::person(&mut c, co, "Zed Two", "CB", None).await.unwrap();
    sqlx::query("update app.sales_people set parked_at = now() where id = $1")
        .bind(p2.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let (st, b) = get(
        &h,
        w.rep_a,
        "/api/sales/companies?limit=100&f=open_leads:eq:0",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    // Dev Patel's company has only a closed person too, and Esha Menon's only a parked one
    // (contract R6: open = not parked and not closed).
    assert_eq!(names_of(&b), ["Dev Patel Co", "Esha Menon Co", "Zed Films"]);
    let (_, b) = get(&h, w.rep_a, "/api/sales/companies?limit=100&f=people:gte:2").await;
    assert_eq!(names_of(&b), ["Zed Films"]);
    assert_eq!(b["items"][0]["people_count"], 2);
    assert_eq!(b["items"][0]["open_leads"], 0);
    let (_, b) = get(
        &h,
        w.rep_a,
        "/api/sales/companies?limit=100&f=segment:contains:aud",
    )
    .await;
    assert_eq!(names_of(&b), ["Anita Rao Co"]);
    let (_, b) = get(
        &h,
        w.rep_a,
        "/api/sales/companies?limit=100&f=website:not_empty",
    )
    .await;
    assert_eq!(names_of(&b), ["Anita Rao Co"]);
    let (_, b) = get(
        &h,
        w.rep_a,
        "/api/sales/companies?limit=100&f=country:any_of:IN&sort=people:desc",
    )
    .await;
    assert_eq!(in_order(&b)[0], "Zed Films");
    let (_, b) = get(
        &h,
        w.rep_a,
        "/api/sales/companies?limit=100&f=last_activity:last_7",
    )
    .await;
    assert_eq!(names_of(&b), ["Bharat Das Co"]);
    // A company has no owner since 15 Dec: the Owner column is gone (Reps counts them).
    let (st, b) = get(
        &h,
        w.lead,
        "/api/sales/companies?limit=100&f=owner:any_of:_none",
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    let (st, b) = get(&h, w.rep_a, "/api/sales/companies?sort=owner:asc").await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    // Every sortable column both ways.
    for col in [
        "name",
        "people",
        "open_leads",
        "country",
        "segment",
        "website",
        "location",
        "last_activity",
        "added_on",
    ] {
        for dir in ["asc", "desc"] {
            let (st, b) = get(
                &h,
                w.rep_a,
                &format!("/api/sales/companies?limit=100&sort={col}:{dir}"),
            )
            .await;
            assert_eq!(st, StatusCode::OK, "{col}:{dir}: {b}");
            assert_eq!(b["items"].as_array().unwrap().len(), 6);
        }
    }
}

/// The Companies market tabs (29 Dec): India lists companies with a lead there and companies with
/// no lead at all; a company with leads in both markets is in both.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn companies_by_market_keep_the_empty_ones_under_india(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    for (name, abroad) in [("Both Co", vec![false, true]), ("Away Co", vec![true])] {
        let co = fx::company(&mut c, w.studio, Some(w.rep_a), name)
            .await
            .unwrap();
        for (n, away) in abroad.into_iter().enumerate() {
            let p = fx::person(&mut c, co, &format!("{name} {n}"), "CB", None)
                .await
                .unwrap();
            if away {
                sqlx::query("update app.sales_people set market = 'international' where id = $1")
                    .bind(p.as_uuid())
                    .execute(&mut *c)
                    .await
                    .unwrap();
            }
        }
    }
    fx::company(&mut c, w.studio, Some(w.rep_a), "Empty Co")
        .await
        .unwrap();
    drop(c);
    for (filter, names) in [
        ("any_of:india,_none", vec!["Both Co", "Empty Co"]),
        ("any_of:international", vec!["Away Co", "Both Co"]),
        ("any_of:india", vec!["Both Co"]),
    ] {
        let uri = format!("/api/sales/companies?limit=100&f=market:{filter}");
        let (st, b) = get(&h, w.lead, &uri).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        assert_eq!(names_of(&b), names, "{filter}");
        assert_eq!(b["matching"], names.len(), "{filter}");
    }
}

// ---------------------------------------------------------------------------------------------
// Choices
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_choices_list_only_what_the_caller_sees(pool: PgPool) {
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    person_with(
        &h,
        &w,
        Some(w.rep_b),
        "Rohan Shah",
        "CB",
        "country = 'US', data_source = 'Secret source'",
    )
    .await;
    // A rep: their own countries and lists, with counts and the empty count; the list endpoint
    // for the import right is not needed.
    let (_, b) = get(&h, w.rep_a, "/api/sales/people/choices?column=country").await;
    let codes: Vec<&str> = b["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap())
        .collect();
    assert_eq!(codes, ["AE", "IN"], "{b}");
    assert_eq!(
        (b["has_empty"].clone(), b["empty_count"].clone()),
        (json!(true), json!(1))
    );
    let (_, b) = get(&h, w.rep_a, "/api/sales/people/choices?column=list").await;
    let labels: Vec<&str> = b["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels.len(), 2, "{b}");
    assert_eq!(b["empty_count"], 3);
    let (_, b) = get(&h, w.rep_a, "/api/sales/people/choices?column=source").await;
    let ids: Vec<&str> = b["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["Apollo", "Import"],
        "rep A must not see rep B's source: {b}"
    );
    // The lead: owners include every rep, even with no people.
    let (st, b) = get(&h, w.lead, "/api/sales/people/choices?column=owner").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let owners = b["options"].as_array().unwrap();
    assert!(
        owners
            .iter()
            .any(|o| o["id"] == json!(w.rep_a) && o["count"] == 5)
    );
    assert!(
        owners
            .iter()
            .any(|o| o["id"] == json!(w.rep_b) && o["count"] == 1)
    );
    assert!(owners.iter().all(|o| o["gone"] == false), "{b}");
    // Companies support stage and country only (a company has no owner since 15 Dec).
    let (st, _) = get(
        &h,
        w.lead,
        "/api/sales/people/choices?table=companies&column=stage",
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = get(
        &h,
        w.lead,
        "/api/sales/people/choices?table=companies&column=owner",
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    let (st, b) = get(
        &h,
        w.lead,
        "/api/sales/people/choices?table=companies&column=list",
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    let (st, _) = get(&h, w.lead, "/api/sales/people/choices?column=nothing").await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
}

// ---------------------------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------------------------

async fn get_text(
    h: &Harness,
    who: UserId,
    uri: &str,
) -> (StatusCode, String, axum::http::HeaderMap) {
    let s = h.session_for(who).await;
    let res = h.get(uri, Some(&format!("xp_session={s}"))).await;
    let st = res.status();
    let headers = res.headers().clone();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (st, String::from_utf8_lossy(&bytes).to_string(), headers)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_export_has_labels_neutralises_formulas_and_is_audited(pool: PgPool) {
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    person_with(
        &h,
        &w,
        Some(w.rep_a),
        "=HYPERLINK(\"http://x\")",
        "CB",
        "follow_up_on = '2026-12-09', follow_up_time = '10:15'",
    )
    .await;
    person_with(&h, &w, Some(w.rep_b), "Rohan Shah", "CB", "").await;
    let (st, body, headers) = get_text(
        &h,
        w.lead,
        "/api/sales/people/export?columns=name,job_title,status,follow_up,owner,tries&sort=name:asc&f=status:any_of:CB",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert_eq!(headers["content-type"], "text/csv; charset=utf-8");
    assert_eq!(
        headers["content-disposition"],
        "attachment; filename=\"sales-people-20261201.csv\""
    );
    let text = body.trim_start_matches('\u{feff}');
    let mut lines = text.lines();
    assert_eq!(
        lines.next().unwrap(),
        "\"Name\",\"Job title\",\"Status\",\"Next action\",\"Rep\",\"Tries\""
    );
    // The formula is neutralised, the follow-up has its time, the status is its label, the
    // lead sees every owner.
    assert!(
        text.contains(
            "\"'=HYPERLINK(\"\"http://x\"\")\",\"\",\"Call back\",\"2026-12-09 10:15\",\"Ravi Rep\""
        ),
        "{text}"
    );
    assert!(
        text.contains("\"Rohan Shah\",\"\",\"Call back\",\"\",\"Rina Rep\""),
        "{text}"
    );
    assert_eq!(lines.count(), 4, "{text}");
    // Default columns when none are named; a rep's own columns are refused.
    let (st, body, _) = get_text(&h, w.lead, "/api/sales/people/export").await;
    assert_eq!(st, StatusCode::OK);
    assert!(body.contains(
        "\"Name\",\"Company\",\"Job title\",\"Status\",\"Next action\",\"Last note\",\"Rep\""
    ));
    for bad in ["columns=their_time", "columns=nothing", "columns=name,name"] {
        let (st, b) = get(&h, w.lead, &format!("/api/sales/people/export?{bad}")).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {b}");
        assert_eq!(b["code"], "invalid_columns");
    }
    let (st, b) = get(&h, w.lead, "/api/sales/people/export?f=tries:gte:many").await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_filter"))
    );
    // Companies.
    let (st, body, headers) = get_text(
        &h,
        w.lead,
        "/api/sales/companies/export?columns=name,people,reps&f=people:gte:1",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{body}");
    assert!(
        headers["content-disposition"]
            .to_str()
            .unwrap()
            .contains("sales-companies-20261201.csv")
    );
    assert!(body.contains("\"Name\",\"People\",\"Reps\""));
    // Every export is audited.
    let n: i64 =
        sqlx::query_scalar("select count(*) from app.audit_events where action = 'sales.exported'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(n, 3);
}

// ---------------------------------------------------------------------------------------------
// Today
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn today_takes_filters_inside_each_section_and_no_sort(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let a = Some(w.rep_a);
    person_with(
        &h,
        &w,
        a,
        "Due Many Tries",
        "CB",
        "follow_up_on = '2026-11-30', tries = 3",
    )
    .await;
    person_with(
        &h,
        &w,
        a,
        "Due No Tries",
        "CB",
        "follow_up_on = '2026-11-29', tries = 0",
    )
    .await;
    person_with(
        &h,
        &w,
        a,
        "Timed One",
        "CB",
        "follow_up_on = '2026-12-01', follow_up_time = '16:00', tries = 4",
    )
    .await;
    person_with(&h, &w, a, "Fresh One", "UNKNOWN", "").await;
    let (st, all) = get(&h, w.rep_a, "/api/sales/today").await;
    assert_eq!(st, StatusCode::OK, "{all}");
    assert_eq!(all["filtered"], false);
    let keys: Vec<&str> = all["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["key"].as_str().unwrap())
        .collect();
    // D1: Replied comes first.
    assert_eq!(keys, ["replied", "due", "timed", "retry", "fresh"]);
    let names = |b: &Value, key: &str| -> Vec<String> {
        b["sections"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["key"] == key)
            .unwrap()["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["name"].as_str().unwrap().to_string())
            .collect()
    };
    let unfiltered_due = names(&all, "due");
    assert_eq!(
        unfiltered_due,
        ["Due No Tries", "Due Many Tries"],
        "oldest follow-up first"
    );
    let (st, b) = get(&h, w.rep_a, "/api/sales/today?f=tries:gte:3").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["filtered"], true);
    assert_eq!(names(&b, "due"), ["Due Many Tries"]);
    assert_eq!(names(&b, "timed"), ["Timed One"]);
    assert!(names(&b, "fresh").is_empty());
    let due = b["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "due")
        .unwrap();
    assert_eq!(
        (due["total"].clone(), due["all"].clone()),
        (json!(1), json!(2))
    );
    let fresh = b["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "fresh")
        .unwrap();
    assert_eq!(
        (fresh["total"].clone(), fresh["all"].clone()),
        (json!(0), json!(1))
    );
    // The new fields ride on the items; tries_max at the top.
    assert_eq!(b["tries_max"], 5);
    // Section 1 is "due" (Replied, D1, is first and empty).
    assert_eq!(b["sections"][1]["items"][0]["tries"], 3);
    assert_eq!(b["sections"][1]["items"][0]["lane"], "working");
    // Another rep's data stays out of a rep's Today, filtered or not.
    let (_, other) = get(&h, w.rep_b, "/api/sales/today?f=tries:gte:0").await;
    assert!(
        other["sections"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["items"].as_array().unwrap().is_empty())
    );
    // No sort; Why now is gone (Status since 23 Dec 2026) and has no filter; the lead's own
    // columns are the lead's.
    for (uri, code) in [
        ("/api/sales/today?sort=name:asc", "invalid_sort"),
        ("/api/sales/today?f=why_now:contains:x", "invalid_filter"),
        ("/api/sales/today?f=owner:empty", "invalid_filter"),
        ("/api/sales/today?f=tries:gte:many", "invalid_filter"),
    ] {
        let (st, b) = get(&h, w.rep_a, uri).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {b}");
        assert_eq!(b["code"], code, "{uri}");
    }
    let (st, _) = get(
        &h,
        w.lead,
        &format!("/api/sales/today?rep_id={}&f=owner:any_of:_none", w.rep_a),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
}

// ---------------------------------------------------------------------------------------------
// The cell edits (PATCH of a person)
// ---------------------------------------------------------------------------------------------

async fn detail(h: &Harness, who: UserId, p: SalesPersonId) -> Value {
    let (st, b) = get(h, who, &format!("/api/sales/people/{p}")).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b
}

async fn patch(h: &Harness, who: UserId, p: SalesPersonId, mut body: Value) -> (StatusCode, Value) {
    let d = detail(h, who, p).await;
    body["updated_at"] = d["updated_at"].clone();
    send(
        h,
        who,
        Method::PATCH,
        &format!("/api/sales/people/{p}"),
        Some(body),
    )
    .await
}

async fn timeline_of(h: &Harness, p: SalesPersonId) -> Vec<(String, String)> {
    sqlx::query_as("select kind, summary from app.sales_timeline where person_id = $1 order by at, created_at, id")
        .bind(p.as_uuid())
        .fetch_all(&h.db.admin)
        .await
        .unwrap()
}

async fn company_of(h: &Harness, owner: UserId, name: &str) -> uuid::Uuid {
    let mut c = h.db.admin.acquire().await.unwrap();
    let w_studio: uuid::Uuid = sqlx::query_scalar("select studio_id from app.users where id = $1")
        .bind(owner.as_uuid())
        .fetch_one(&mut *c)
        .await
        .unwrap();
    fx::company(&mut c, domain::ids::StudioId(w_studio), Some(owner), name)
        .await
        .unwrap()
        .as_uuid()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_changes_company_to_one_they_see_or_any_by_name(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Anita Rao", "UNKNOWN", "").await;
    let own = company_of(&h, w.rep_a, "Own Two").await;
    let theirs = company_of(&h, w.rep_b, "Rina Co").await;
    let (st, b) = patch(&h, w.rep_a, p, json!({ "company_id": own })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["company_name"], "Own Two");
    let t = timeline_of(&h, p).await;
    assert!(
        t.iter()
            .any(|(k, s)| k == "change" && s == "Company changed from Anita Rao Co to Own Two"),
        "{t:?}"
    );
    // Another rep's prospect is not theirs to pick by id (they do not see it), and nothing changed.
    let (st, _) = patch(&h, w.rep_a, p, json!({ "company_id": theirs })).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(detail(&h, w.rep_a, p).await["company_name"], "Own Two");
    // A name finds the caller's own company of that name, else makes one that they own.
    let (st, b) = patch(&h, w.rep_a, p, json!({ "company_name": "own two" })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["company_id"], json!(own));
    let (st, b) = patch(&h, w.rep_a, p, json!({ "company_name": "Brand New" })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let new_id = b["company_id"].as_str().unwrap().to_string();
    let owner: Option<uuid::Uuid> =
        sqlx::query_scalar("select added_by from app.company_sales where company_id = $1::uuid")
            .bind(&new_id)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(owner, Some(w.rep_a.as_uuid()));
    // 15 Dec: by name, another rep's company is found (leads at one company go to different
    // reps); the person stays rep A's.
    let (st, b) = patch(&h, w.rep_a, p, json!({ "company_name": "Rina Co" })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["company_id"], json!(theirs));
    assert_eq!(snap_owner(&h, p).await, Some(w.rep_a.as_uuid()));
    // Both at once is a mistake.
    let (st, b) = patch(
        &h,
        w.rep_a,
        p,
        json!({ "company_id": own, "company_name": "X" }),
    )
    .await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("one_company"))
    );
    // null removes the company; the company stays, with nobody at it.
    let (st, b) = patch(&h, w.rep_a, p, json!({ "company_id": null })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert!(b["company_id"].is_null());
    let still: i64 = sqlx::query_scalar("select count(*) from app.companies where id = $1::uuid")
        .bind(&new_id)
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(still, 1, "an emptied company stays");
    assert!(
        timeline_of(&h, p)
            .await
            .iter()
            .any(|(k, s)| k == "change" && s.starts_with("Company removed"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_lead_moving_someone_to_another_reps_company_keeps_their_rep(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Arjun Das", "UNKNOWN", "").await;
    let rinas = company_of(&h, w.rep_b, "Lumen Audio").await;
    let (st, b) = patch(&h, w.lead, p, json!({ "company_id": rinas })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["company_name"], "Lumen Audio");
    // 15 Dec: a person's rep is their own; the company does not decide it.
    assert_eq!(b["owner_id"], json!(w.rep_a), "{b}");
    let t = timeline_of(&h, p).await;
    assert!(
        t.iter()
            .any(|(k, s)| k == "change" && s == "Company changed from Arjun Das Co to Lumen Audio"),
        "{t:?}"
    );
    assert!(!t.iter().any(|(k, _)| k == "owner"), "{t:?}");
    assert_eq!(
        get(&h, w.rep_a, &format!("/api/sales/people/{p}")).await.0,
        StatusCode::OK
    );
}

/// The person's rep, read as the owner.
async fn snap_owner(h: &Harness, p: impl std::fmt::Display) -> Option<uuid::Uuid> {
    sqlx::query_scalar("select owner_id from app.sales_people where id = $1::uuid")
        .bind(p.to_string())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn list_and_follow_up_edits_write_history_and_keep_the_status_rules(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let cb = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Needs Date",
        "CB",
        "follow_up_on = '2026-12-05'",
    )
    .await;
    let un = person_with(&h, &w, Some(w.rep_a), "Free Person", "UNKNOWN", "").await;
    // A list.
    let (st, b) = patch(&h, w.rep_a, un, json!({ "list_id": w.list_hot })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["list_id"], json!(w.list_hot));
    assert!(b["list_name"].is_string());
    let (st, b) = patch(&h, w.rep_a, un, json!({ "list_id": null })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert!(b["list_id"].is_null());
    let t = timeline_of(&h, un).await;
    assert!(
        t.iter()
            .any(|(k, s)| k == "change" && s.starts_with("Added to the list")),
        "{t:?}"
    );
    assert!(
        t.iter()
            .any(|(k, s)| k == "change" && s.starts_with("Taken off the list")),
        "{t:?}"
    );
    let (st, _) = patch(&h, w.rep_a, un, json!({ "list_id": uuid::Uuid::now_v7() })).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // Follow-up date and time.
    let (st, b) = patch(
        &h,
        w.rep_a,
        cb,
        json!({ "follow_up_on": "2026-12-10", "follow_up_time": "09:30" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["follow_up_on"], "2026-12-10");
    assert!(b["follow_up_time"].as_str().unwrap().starts_with("09:30"));
    assert!(
        timeline_of(&h, cb)
            .await
            .iter()
            .any(|(k, s)| k == "change"
                && s == "Next action moved from Sat 5 Dec to Thu 10 Dec 09:30")
    );
    // A status that needs a date refuses to lose it: the same code as the status form.
    let (st, b) = patch(&h, w.rep_a, cb, json!({ "follow_up_on": null })).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    assert_eq!(b["code"], "follow_up_date_required");
    assert_eq!(detail(&h, w.rep_a, cb).await["follow_up_on"], "2026-12-10");
    // One that does not may be cleared, and the time goes with the date.
    let (st, b) = patch(
        &h,
        w.rep_a,
        un,
        json!({ "follow_up_on": "2026-12-04", "follow_up_time": "11:00" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (st, b) = patch(&h, w.rep_a, un, json!({ "follow_up_on": null })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert!(b["follow_up_on"].is_null() && b["follow_up_time"].is_null());
    assert!(
        timeline_of(&h, un)
            .await
            .iter()
            .any(|(_, s)| s.starts_with("Next action removed"))
    );
    // A save from a stale copy is refused.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/people/{un}"),
        Some(json!({ "updated_at": "2020-01-01T00:00:00Z", "list_id": null })),
    )
    .await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::CONFLICT, json!("stale"))
    );
    // Another rep's person: not found, before the body is read.
    let other = person_with(&h, &w, Some(w.rep_b), "Rohan Shah", "UNKNOWN", "").await;
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/people/{other}"),
        Some(json!({ "updated_at": "2020-01-01T00:00:00Z", "list_id": null })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------------------------------------
// Fix wave
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn paging_walks_every_sortable_column_both_ways_with_limit_two(pool: PgPool) {
    // Distinct non-null last notes, duplicated ones and empty ones, so the timestamptz and the
    // lateral (last note) sorts are walked with equal and empty values too.
    let (h, w) = setup(pool).await;
    let mut ids = Vec::new();
    for i in 0..9 {
        let set = match i % 3 {
            0 => "tries = 1, job_title = 'Same', email = 'same@x.com', location = 'Dubai'"
                .to_string(),
            1 => format!(
                "tries = {i}, last_call_at = '2026-11-0{} 10:00+00', last_activity_at = '2026-11-1{} 10:00+00', follow_up_on = '2026-12-0{}'",
                i % 9 + 1,
                i % 9,
                i % 9 + 1
            ),
            _ => "country = null, tries = 0, parked_at = '2026-11-20 10:00+00'".to_string(),
        };
        let p = person_with(
            &h,
            &w,
            Some(if i % 2 == 0 { w.rep_a } else { w.rep_b }),
            &format!("Walker {i}"),
            if i < 5 { "CB" } else { "UNKNOWN" },
            &set,
        )
        .await;
        ids.push(p);
    }
    // Notes: 0-3 distinct, 4-5 the same text, 6-8 none.
    for (i, p) in ids.iter().enumerate().take(6) {
        let text = if i < 4 {
            format!("Note {i}")
        } else {
            "Same note".to_string()
        };
        sqlx::query("insert into app.sales_timeline (studio_id, person_id, at, kind, summary) values ($1, $2, '2026-11-20 10:00+00', 'note', $3)")
            .bind(w.studio.as_uuid())
            .bind(p.as_uuid())
            .bind(text)
            .execute(&h.db.admin)
            .await
            .unwrap();
    }
    let people_cols = [
        "name",
        "company",
        "job_title",
        "status",
        "stage",
        "follow_up",
        "last_note",
        "tries",
        "last_activity",
        "last_call",
        "owner",
        "booked_by",
        "country",
        "main_number",
        "email",
        "list",
        "source",
        "added_on",
        "parked",
        "parked_on",
        "do_not_contact",
        "no_whatsapp",
        "no_email",
        "linkedin",
        "location",
        "time_zone",
    ];
    for col in people_cols {
        for dir in ["asc", "desc"] {
            let base = format!("/api/sales/people?sort={col}:{dir}");
            let whole = walk(&h, w.lead, &format!("{base}&limit=100")).await;
            assert_eq!(whole.len(), 9, "{col}:{dir}");
            let paged = walk(&h, w.lead, &format!("{base}&limit=2")).await;
            assert_eq!(
                paged, whole,
                "{col}:{dir}: a row repeated, skipped or moved between pages"
            );
        }
    }
    for col in [
        "name",
        "people",
        "open_leads",
        "reps",
        "stage",
        "country",
        "segment",
        "website",
        "location",
        "last_activity",
        "added_on",
    ] {
        for dir in ["asc", "desc"] {
            let base = format!("/api/sales/companies?sort={col}:{dir}");
            let whole = walk(&h, w.lead, &format!("{base}&limit=100")).await;
            let paged = walk(&h, w.lead, &format!("{base}&limit=2")).await;
            assert_eq!(whole.len(), 9, "{col}:{dir}");
            assert_eq!(paged, whole, "companies {col}:{dir}");
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_crafted_cursor_and_control_characters_are_refused_not_a_server_error(pool: PgPool) {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let (h, w) = setup(pool).await;
    five(&h, &w).await;
    let id = Uuid::now_v7();
    for (column, value) in [
        ("tries", "not a number"),
        ("last_activity", "yesterday"),
        ("follow_up", "x"),
    ] {
        let c = URL_SAFE_NO_PAD.encode(
            json!({ "column": column, "desc": false, "value": value, "id": id }).to_string(),
        );
        let (st, b) = get(
            &h,
            w.rep_a,
            &format!("/api/sales/people?sort={column}:asc&cursor={c}"),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST, "{column}: {b}");
    }
    // NUL and other control characters in a filter text or the search: 422 in plain words.
    for uri in [
        "/api/sales/people?f=name:contains:a%2500b",
        "/api/sales/people?f=name:contains:a%250Ab",
        "/api/sales/people?q=a%00b",
        "/api/sales/companies?q=a%00b",
        "/api/sales/people?f=source:any_of:a%2500b",
    ] {
        let (st, b) = get(&h, w.rep_a, uri).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{uri}: {b}");
        // A NUL anywhere in the address is refused before any handler, by the shared guard
        // (`security::json_strings`, `bad_characters`, the web words it); other control
        // characters reach the table code, which says so in a sentence.
        assert!(
            b["error"] == "bad_characters"
                || b["message"]
                    .as_str()
                    .is_some_and(|m| m.contains("control characters")),
            "{uri}: {b}"
        );
    }
    // A view name and a closing reason too. (A NUL in a JSON body never gets this far: the shared
    // guard refuses it as `bad_characters`. U+0085, a control character it lets through, does.)
    let (st, b) = send(&h, w.rep_a, Method::POST, "/api/sales/views",
        Some(json!({ "table": "people", "name": "a\u{85}b", "view": { "columns": [], "sort": null, "filters": [] } }))).await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_name"))
    );
    let p = person_with(&h, &w, Some(w.rep_a), "Reasoned", "UNKNOWN", "").await;
    let (st, b) = send(&h, w.rep_a, Method::POST, "/api/sales/people/bulk",
        Some(json!({ "ids": [p], "change": { "kind": "status", "code": "NI", "lost_reason": "no\u{85}budget" } }))).await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_change")),
        "{b}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn today_with_filters_answers_and_a_bad_rep_id_is_still_a_400(pool: PgPool) {
    let (h, w) = setup(pool).await;
    person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Due One",
        "CB",
        "follow_up_on = '2026-11-30', tries = 3",
    )
    .await;
    for uri in [
        "/api/sales/today?f=tries:gte:1",
        "/api/sales/today?f=tries:gte:1&f=parked:no",
        "/api/sales/today?f=name:contains:due%20one",
    ] {
        let (st, b) = get(&h, w.rep_a, uri).await;
        assert_eq!(st, StatusCode::OK, "{uri}: {b}");
    }
    let (st, _) = get(
        &h,
        w.lead,
        "/api/sales/today?rep_id=not-a-uuid&f=tries:gte:1",
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, b) = get(
        &h,
        w.lead,
        &format!("/api/sales/today?rep_id={}&f=tries:gte:1", w.rep_a),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    // Section 1 is "due" (Replied, D1, is first and empty).
    assert_eq!(b["sections"][1]["items"][0]["name"], "Due One");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_cell_edit_does_not_count_as_activity_and_a_new_company_keeps_the_leads_owner(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Anita Rao",
        "UNKNOWN",
        "last_activity_at = '2026-11-01 10:00+00'",
    )
    .await;
    let (st, _) = patch(&h, w.lead, p, json!({ "list_id": w.list_hot })).await;
    assert_eq!(st, StatusCode::OK);
    let (st, _) = patch(&h, w.lead, p, json!({ "follow_up_on": "2026-12-09" })).await;
    assert_eq!(st, StatusCode::OK);
    let at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("select last_activity_at from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        at.to_string(),
        "2026-11-01 10:00:00 UTC",
        "a `change` entry must not bump last activity"
    );
    assert!(
        timeline_of(&h, p)
            .await
            .iter()
            .filter(|(k, _)| k == "change")
            .count()
            >= 2
    );
    // The sales lead giving the lead a NEW company: the lead stays with their rep, so nobody is
    // silently unassigned.
    let (st, b) = patch(&h, w.lead, p, json!({ "company_name": "Brand New Co" })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["owner_id"], json!(w.rep_a), "{b}");
    // A real note still counts as activity.
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/notes"),
        Some(json!({ "text": "hello" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("select last_activity_at from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert!(at.to_string().as_str() > "2026-11-01 10:00:00 UTC");
}

// ---------------------------------------------------------------------------------------------
// Screen-review additions (lane LA, 13 Dec)
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn parked_rows_carry_the_last_note_and_the_board_the_last_call(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Parked Pia",
        "NR",
        "tries = 4, parked_at = '2026-11-30 10:00+00'",
    )
    .await;
    person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Parked Quiet",
        "NR",
        "tries = 4, parked_at = '2026-11-30 11:00+00'",
    )
    .await;
    sqlx::query("insert into app.sales_timeline (studio_id, person_id, at, kind, summary) values ($1, $2, '2026-11-29 10:00+00', 'note', E'Call after Diwali\\nsecond line')")
        .bind(w.studio.as_uuid())
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, b) = get(&h, w.lead, "/api/sales/parked").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let items = b["items"].as_array().unwrap();
    let pia = items.iter().find(|i| i["name"] == "Parked Pia").unwrap();
    assert_eq!(pia["last_note"], "Call after Diwali");
    assert!(items.iter().find(|i| i["name"] == "Parked Quiet").unwrap()["last_note"].is_null());
    // The Team board: the newest call and the pace.
    // Round 6, 9.6: the harness's own time (1 Dec 09:00 UTC), never the wall clock.
    let called_at = h.clock.now() - chrono::Duration::minutes(5);
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::call(&mut c, p, w.rep_a, "answered", called_at)
        .await
        .unwrap();
    drop(c);
    let (st, b) = get(&h, w.lead, "/api/sales/board").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let ravi = b["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "Ravi Rep")
        .unwrap();
    let last: chrono::DateTime<chrono::Utc> = ravi["last_call_at"]
        .as_str()
        .unwrap_or_else(|| panic!("no last_call_at: {ravi}"))
        .parse()
        .unwrap();
    assert_eq!(last, called_at, "{ravi}");
    assert!(ravi.get("expected_called_by_now").is_some(), "{ravi}");
}
