//! Lane A, task A1: people through the API.

use axum::http::{Method, StatusCode};
use db::sales::testing::{self as fx, SalesWorld};
use domain::clock::Clock;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

/// A harness with the sales world of the test helpers.
pub(super) async fn setup(pool: PgPool) -> (Harness, SalesWorld) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    drop(c);
    (h, w)
}

pub(super) async fn send(
    h: &Harness,
    who: UserId,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let s = h.session_for(who).await;
    let res = h.call(method, uri, Some(&s), body).await;
    let status = res.status();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, json)
}

/// A company of `owner` with one person and a main number.
pub(super) async fn person_of(
    h: &Harness,
    w: &SalesWorld,
    owner: UserId,
    company: &str,
    name: &str,
    status: &str,
    phone: &str,
) -> SalesPersonId {
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(owner), company)
        .await
        .unwrap();
    fx::person(&mut c, co, name, status, Some(phone))
        .await
        .unwrap()
}

fn names(b: &Value) -> Vec<String> {
    let mut n: Vec<String> = b["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_string())
        .collect();
    n.sort();
    n
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_lists_only_their_people(pool: PgPool) {
    let (h, w) = setup(pool).await;
    person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876500001",
    )
    .await;
    person_of(
        &h,
        &w,
        w.rep_b,
        "Lumen Audio",
        "Rohan Shah",
        "UNKNOWN",
        "+919876500002",
    )
    .await;
    let (st, a) = send(&h, w.rep_a, Method::GET, "/api/sales/people", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(names(&a), ["Anita Rao"]);
    // A rep sees neither owner ids nor names.
    assert!(a["items"][0]["owner_id"].is_null() && a["items"][0]["owner_name"].is_null());
    assert_eq!(a["items"][0]["company_name"], "Brightleaf");
    assert_eq!(a["items"][0]["main_phone"], "+919876500001");
    // The lead sees both, with owners.
    let (_, l) = send(&h, w.lead, Method::GET, "/api/sales/people", None).await;
    assert_eq!(l["items"].as_array().unwrap().len(), 2);
    assert_eq!(l["items"][0]["owner_name"], "Ravi Rep");
    // The lead filters by owner.
    let uri = format!("/api/sales/people?owner_id={}", w.rep_b);
    let (_, l) = send(&h, w.lead, Method::GET, &uri, None).await;
    assert_eq!(names(&l), ["Rohan Shah"]);
    // A rep asking for another rep's people gets nothing, not an error.
    let (st, r) = send(&h, w.rep_a, Method::GET, &uri, None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(r["items"].as_array().unwrap().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn filters_combine(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // The harness clock is 2026-12-01 09:00 UTC: today in Kolkata is 1 December.
    let late = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "CB",
        "+919876500001",
    )
    .await;
    let today = person_of(&h, &w, w.rep_a, "Lumen", "Anita Das", "CB", "+919876500002").await;
    let other = person_of(&h, &w, w.rep_a, "Nord", "Rohan Shah", "CB", "+919876500003").await;
    person_of(
        &h,
        &w,
        w.rep_a,
        "Kavi",
        "Anita Nair",
        "UNKNOWN",
        "+919876500004",
    )
    .await;
    sqlx::query("update app.sales_people set follow_up_on = '2026-11-28' where id = any($1)")
        .bind(vec![late.as_uuid(), other.as_uuid()])
        .execute(&h.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.sales_people set follow_up_on = '2026-12-01' where id = $1")
        .bind(today.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let get = |q: &'static str| {
        let h = &h;
        async move {
            let uri = format!("/api/sales/people?{q}");
            let (st, b) = send(h, w.rep_a, Method::GET, &uri, None).await;
            assert_eq!(st, StatusCode::OK, "{uri}");
            names(&b)
        }
    };
    assert_eq!(get("status=CB&follow_up=late&q=anita").await, ["Anita Rao"]);
    assert_eq!(get("follow_up=today").await, ["Anita Das"]);
    assert_eq!(get("follow_up=none").await, ["Anita Nair"]);
    assert_eq!(get("follow_up=late").await.len(), 2);
    assert_eq!(get("q=anita").await.len(), 3);
    assert_eq!(get("q=anita%20nair").await, ["Anita Nair"]);
    // By company name, by part of a number, by status.
    assert_eq!(get("q=nord").await, ["Rohan Shah"]);
    assert_eq!(get("q=500003").await, ["Rohan Shah"]);
    assert_eq!(get("status=UNKNOWN").await, ["Anita Nair"]);
    assert_eq!(get("lane=working").await.len(), 4);
    // A bad value is a 400 or 422, never a 500.
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::GET,
        "/api/sales/people?follow_up=soon",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::GET,
        "/api/sales/people?limit=101",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn search_text_with_wildcards_quotes_or_length_neither_errors_nor_matches_everything(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876500001",
    )
    .await;
    person_of(
        &h,
        &w,
        w.rep_a,
        "100% Pure",
        "Rohan Shah",
        "UNKNOWN",
        "+919876500002",
    )
    .await;
    let count = |q: String| {
        let h = &h;
        async move {
            let uri = format!("/api/sales/people?q={q}");
            let (st, b) = send(h, w.rep_a, Method::GET, &uri, None).await;
            assert_eq!(st, StatusCode::OK, "{uri}");
            b["items"].as_array().unwrap().len()
        }
    };
    // A bare % or _ matches only what really holds one.
    assert_eq!(count("%25".into()).await, 1);
    assert_eq!(count("_".into()).await, 0);
    assert_eq!(count("%25%25%25".into()).await, 0);
    assert_eq!(count("O%27Brien".into()).await, 0);
    assert_eq!(
        count("%22%3B%20drop%20table%20app.sales_people%3B--".into()).await,
        0
    );
    assert_eq!(count("x".repeat(200)).await, 0);
    assert_eq!(count("%5C".into()).await, 0);
    assert_eq!(count("100%25".into()).await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn paging_walks_every_row_once(pool: PgPool) {
    let (h, w) = setup(pool).await;
    {
        let mut c = h.db.admin.acquire().await.unwrap();
        for i in 0..250 {
            // Names repeat in pairs so the cursor must break ties by id.
            let name = format!("Person {:03}", i / 2);
            fx::person_alone(&mut c, w.studio, Some(w.rep_a), &name, "UNKNOWN", None)
                .await
                .unwrap();
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut cursor: Option<String> = None;
    let mut pages = 0;
    loop {
        let mut uri = "/api/sales/people?limit=100".to_string();
        if let Some(c) = &cursor {
            uri.push_str(&format!("&cursor={c}"));
        }
        let (st, b) = send(&h, w.rep_a, Method::GET, &uri, None).await;
        assert_eq!(st, StatusCode::OK);
        pages += 1;
        for p in b["items"].as_array().unwrap() {
            assert!(
                seen.insert(p["id"].as_str().unwrap().to_string()),
                "a row came twice"
            );
        }
        match b["next_cursor"].as_str() {
            Some(c) => cursor = Some(c.to_string()),
            None => break,
        }
    }
    assert_eq!((pages, seen.len()), (3, 250));
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::GET,
        "/api/sales/people?cursor=not-a-cursor",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn create_normalises_phones_and_sets_country_and_zone(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let body = json!({
        "name": "  Anita   Rao ", "company_name": "Brightleaf Appliances",
        "job_title": "Head of Marketing", "email": "Anita@Brightleaf.example",
        "phones": [{ "raw": "98765 01234", "is_main": true }, { "raw": "+44 7911 123456" }],
    });
    let (st, b) = send(&h, w.rep_a, Method::POST, "/api/sales/people", Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let id = b["id"].as_str().unwrap().to_string();
    let (st, p) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{id}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(p["name"], "Anita Rao");
    assert_eq!(p["country"], "IN");
    assert_eq!(p["time_zone"], "Asia/Kolkata");
    assert_eq!(p["email"], "anita@brightleaf.example");
    assert_eq!(p["company_name"], "Brightleaf Appliances");
    assert_eq!(p["main_phone"], "+919876501234");
    let phones = p["phones"].as_array().unwrap();
    assert_eq!(phones.len(), 2);
    assert_eq!(phones[0]["e164"], "+919876501234");
    assert!(phones[0]["is_main"].as_bool().unwrap() && !phones[1]["is_main"].as_bool().unwrap());
    // The creating rep owns the new company and the person.
    let owner: Option<uuid::Uuid> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1::uuid")
            .bind(&id)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(owner, Some(w.rep_a.as_uuid()));
    // Who added the company (a company has no owner since 15 Dec).
    let company_owner: Option<uuid::Uuid> = sqlx::query_scalar(
        "select s.added_by from app.companies c join app.company_sales s on s.company_id = c.id \
         where c.name = 'Brightleaf Appliances'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(company_owner, Some(w.rep_a.as_uuid()));
    // A second person at the same company name joins it; no second company.
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(json!({
            "name": "Rohan Shah", "company_name": "brightleaf   appliances",
            "phones": [{ "raw": "98765 01299" }],
        })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let n: i64 = sqlx::query_scalar("select count(*) from app.companies")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 1);
    // A UK-only person gets GB and London.
    let (_, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Tom Hill", "phones": [{ "raw": "+44 7400 123456" }] })),
    )
    .await;
    let (_, p) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{}", b["id"].as_str().unwrap()),
        None,
    )
    .await;
    assert_eq!(
        (p["country"].as_str(), p["time_zone"].as_str()),
        (Some("GB"), Some("Europe/London"))
    );
    // The lead creating a person leaves them in the pool.
    let (_, b) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Pool Person" })),
    )
    .await;
    let owner: Option<uuid::Uuid> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1::uuid")
            .bind(b["id"].as_str().unwrap())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(owner, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn create_with_a_bad_number_keeps_it_as_invalid_text(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Sana Iqbal", "phones": [{ "raw": "1234567" }, { "raw": "   " }] })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let (_, p) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{}", b["id"].as_str().unwrap()),
        None,
    )
    .await;
    let phones = p["phones"].as_array().unwrap();
    assert_eq!(phones.len(), 1);
    assert_eq!(phones[0]["e164"], "1234567");
    assert_eq!(phones[0]["valid"], false);
    // A name is needed; an email must look like one; too many numbers are refused.
    let many: Vec<Value> = (0..11)
        .map(|i| json!({ "raw": format!("9876500{i:03}") }))
        .collect();
    for (body, code) in [
        (json!({ "name": "  " }), "invalid_name"),
        (json!({ "name": "A", "email": "nope" }), "invalid_email"),
        (json!({ "name": "A", "phones": many }), "too_many_phones"),
        (
            json!({ "name": "A", "company_name": "B", "company_id": uuid::Uuid::nil() }),
            "one_company",
        ),
    ] {
        let (st, b) = send(&h, w.rep_a, Method::POST, "/api/sales/people", Some(body)).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(b["code"], code);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn duplicate_of_my_own_person_names_it(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let mine = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876501234",
    )
    .await;
    // By number.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Anita R", "phones": [{ "raw": "98765 01234" }] })),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(b["code"], "duplicate");
    assert_eq!(b["id"], mine.to_string());
    // By email, in another letter case.
    sqlx::query("update app.sales_people set email = 'anita@brightleaf.example' where id = $1")
        .bind(mine.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Anita R", "email": "ANITA@brightleaf.example" })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::CONFLICT, Some("duplicate"))
    );
    // Nothing was created.
    let n: i64 = sqlx::query_scalar("select count(*) from app.sales_people")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn duplicate_of_another_reps_person_reveals_nothing(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let theirs = person_of(
        &h,
        &w,
        w.rep_b,
        "Lumen Audio",
        "Rohan Shah",
        "UNKNOWN",
        "+919876500002",
    )
    .await;
    sqlx::query("update app.sales_people set email = 'rohan@lumen.example' where id = $1")
        .bind(theirs.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    for body in [
        json!({ "name": "Rohan S", "phones": [{ "raw": "98765 00002" }] }),
        json!({ "name": "Rohan S", "email": "Rohan@Lumen.example" }),
    ] {
        let (st, b) = send(&h, w.rep_a, Method::POST, "/api/sales/people", Some(body)).await;
        assert_eq!(st, StatusCode::CONFLICT);
        assert_eq!(b["code"], "with_sales_team");
        assert!(b.get("id").is_none(), "no id: {b}");
        let text = b.to_string();
        assert!(
            !text.contains("Rohan")
                && !text.contains("Lumen")
                && !text.contains(&theirs.to_string())
        );
    }
    // Naming a company they do not see by id is a plain 404.
    let (_, l) = send(&h, w.lead, Method::GET, "/api/sales/companies", None).await;
    let their_company = l["items"][0]["id"].as_str().unwrap().to_string();
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Someone New", "company_id": their_company })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // A company another rep works (15 Dec): rep A may place their own person there; no second
    // company is made, and rep B's people stay hidden.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Someone New", "company_name": "lumen audio" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let lumens: i64 =
        sqlx::query_scalar("select count(*) from app.companies where lower(name) = 'lumen audio'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(lumens, 1);
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/companies",
        Some(json!({ "name": "Lumen Audio" })),
    )
    .await;
    // Rep A works it now: "Add company" names it rather than making a second one.
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::CONFLICT, Some("duplicate"))
    );
    let n: i64 = sqlx::query_scalar("select count(*) from app.sales_people")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 2, "rep B's person and rep A's new one");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_creates_at_once_make_one_person(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let sa = h.session_for(w.rep_a).await;
    let sb = h.session_for(w.rep_b).await;
    let body = json!({ "name": "Priya Nair", "phones": [{ "raw": "98765 01234" }] });
    let (a, b) = tokio::join!(
        h.call(
            Method::POST,
            "/api/sales/people",
            Some(&sa),
            Some(body.clone())
        ),
        h.call(
            Method::POST,
            "/api/sales/people",
            Some(&sb),
            Some(body.clone())
        ),
    );
    let mut statuses = [a.status(), b.status()];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::CREATED, StatusCode::CONFLICT]);
    let n: i64 =
        sqlx::query_scalar("select count(*) from app.sales_phones where e164 = '+919876501234'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(n, 1);
    let n: i64 = sqlx::query_scalar("select count(*) from app.sales_people")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn patch_with_a_stale_updated_at_is_refused(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876501234",
    )
    .await;
    let uri = format!("/api/sales/people/{p}");
    let (_, d) = send(&h, w.rep_a, Method::GET, &uri, None).await;
    let read_at = d["updated_at"].clone();
    h.clock.set(h.clock.now() + chrono::Duration::minutes(5));
    let (st, d2) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({
            "updated_at": read_at, "job_title": "Head of Marketing", "email": "Anita@Example.com",
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{d2}");
    assert_eq!(d2["job_title"], "Head of Marketing");
    assert_eq!(d2["email"], "anita@example.com");
    // A second edit from the old copy is refused and changes nothing.
    h.clock.set(h.clock.now() + chrono::Duration::minutes(5));
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({ "updated_at": read_at, "job_title": "CEO" })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::CONFLICT, Some("stale"))
    );
    let (_, d3) = send(&h, w.rep_a, Method::GET, &uri, None).await;
    assert_eq!(d3["job_title"], "Head of Marketing");
    // With the fresh stamp, a field clears with an empty text.
    let (st, d4) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({ "updated_at": d3["updated_at"], "job_title": "" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert!(d4["job_title"].is_null());
    // Bad values are refused.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({ "updated_at": d4["updated_at"], "country": "India" })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_country"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_company_moved_while_the_page_was_open_makes_the_next_save_404(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876501234",
    )
    .await;
    let uri = format!("/api/sales/people/{p}");
    let (_, d) = send(&h, w.rep_a, Method::GET, &uri, None).await;
    let company = d["company_id"].as_str().unwrap().to_string();
    let (st, _) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/assign",
        Some(json!({ "company_ids": [company], "to": w.rep_b })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    h.clock.set(h.clock.now() + chrono::Duration::minutes(1));
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({ "updated_at": d["updated_at"], "job_title": "x" })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fu_is_saved_without_a_date(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "NR",
        "+919876501234",
    )
    .await;
    let (st, d) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        Some(json!({ "code": "FU" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{d}");
    let (status, on): (String, Option<String>) =
        sqlx::query_as("select status, follow_up_on::text from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!((status.as_str(), on), ("FU", None));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn status_cb_without_a_date_is_422_and_changes_nothing(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876501234",
    )
    .await;
    let uri = format!("/api/sales/people/{p}/status");
    for (code, expect) in [
        ("CB", "follow_up_date_required"),
        ("MS", "meeting_time_required"),
        ("WAT", "status_gone"),
    ] {
        let (st, b) = send(
            &h,
            w.rep_a,
            Method::POST,
            &uri,
            Some(json!({ "code": code })),
        )
        .await;
        assert_eq!(
            (st, b["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(expect))
        );
    }
    let (status, tl): (String, i64) = sqlx::query_as(
        "select p.status, (select count(*) from app.sales_timeline where person_id = p.id) \
         from app.sales_people p where p.id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!((status.as_str(), tl), ("UNKNOWN", 0));
    // With a date it works and the person page shows it.
    let (st, d) = send(
        &h,
        w.rep_a,
        Method::POST,
        &uri,
        Some(json!({ "code": "CB", "follow_up_on": "2026-12-04", "follow_up_time": "15:30:00" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(
        (d["status"].as_str(), d["follow_up_on"].as_str()),
        (Some("CB"), Some("2026-12-04"))
    );
    assert_eq!(d["lane"], "working");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn leaving_ms_for_ni_records_the_status_as_the_reason(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "MS",
        "+919876501234",
    )
    .await;
    // D3 (owner, 15 Dec): the closed status is the reason. Leaving a meeting for "Not
    // interested" asks for nothing more and records the status's name as the reason.
    let uri = format!("/api/sales/people/{p}/status");
    let (st, d) = send(
        &h,
        w.rep_a,
        Method::POST,
        &uri,
        Some(json!({ "code": "NI" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(
        (
            d["status"].as_str(),
            d["lane"].as_str(),
            d["lost_reason"].as_str()
        ),
        (Some("NI"), Some("closed"), Some("Not interested"))
    );
    // A reason that is given (an older screen, the bulk API) is kept.
    let p2 = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf Two",
        "Asha Menon",
        "MS",
        "+919876501236",
    )
    .await;
    let (st, d) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p2}/status"),
        Some(json!({ "code": "NI", "lost_reason": "Budget" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(
        (
            d["status"].as_str(),
            d["lane"].as_str(),
            d["lost_reason"].as_str()
        ),
        (Some("NI"), Some("closed"), Some("Budget"))
    );
    // Company onboarded is not a plain status change (onboarding sets it, review finding P4);
    // leaving a plain status for a closed one needs no reason.
    let q = person_of(
        &h,
        &w,
        w.rep_a,
        "Lumen",
        "Rohan Shah",
        "MS",
        "+919876501235",
    )
    .await;
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{q}/status"),
        Some(json!({ "code": "CO" })),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    let r = person_of(&h, &w, w.rep_a, "Nord", "Priya Nair", "CB", "+919876501236").await;
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{r}/status"),
        Some(json!({ "code": "NI" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_note_lands_on_the_timeline_newest_first(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876501234",
    )
    .await;
    let uri = format!("/api/sales/people/{p}/notes");
    let (st, n1) = send(
        &h,
        w.rep_a,
        Method::POST,
        &uri,
        Some(json!({ "text": "  First note " })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(
        (
            n1["kind"].as_str(),
            n1["summary"].as_str(),
            n1["actor_name"].as_str()
        ),
        (Some("note"), Some("First note"), Some("Ravi Rep"))
    );
    h.clock.set(h.clock.now() + chrono::Duration::hours(1));
    send(
        &h,
        w.rep_a,
        Method::POST,
        &uri,
        Some(json!({ "text": "Second note" })),
    )
    .await;
    h.clock.set(h.clock.now() + chrono::Duration::hours(1));
    send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        Some(json!({ "code": "DC" })),
    )
    .await;
    let (st, t) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}/timeline"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let kinds: Vec<_> = t["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| (i["kind"].as_str().unwrap(), i["summary"].as_str().unwrap()))
        .collect();
    assert_eq!(
        kinds,
        [
            ("call", "Discovery call done."),
            ("note", "Second note"),
            ("note", "First note")
        ]
    );
    // Paging by `before`.
    let (_, t) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}/timeline?limit=2"),
        None,
    )
    .await;
    assert_eq!(t["items"].as_array().unwrap().len(), 2);
    let before = t["next_before"].as_str().unwrap().replace('+', "%2B");
    let (_, t) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}/timeline?limit=2&before={before}"),
        None,
    )
    .await;
    assert_eq!(t["items"].as_array().unwrap().len(), 1);
    assert!(t["next_before"].is_null());
    // The note updates the person's last activity.
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    assert!(d["last_activity_at"].is_string());
    // An empty note is refused.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        &uri,
        Some(json!({ "text": "   " })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("empty_note"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn phones_can_be_added_changed_and_removed(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876501234",
    )
    .await;
    let base = format!("/api/sales/people/{p}/phones");
    let (st, extra) = send(
        &h,
        w.rep_a,
        Method::POST,
        &base,
        Some(json!({ "raw": "+44 7911 123456" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(
        (extra["e164"].as_str(), extra["is_main"].as_bool()),
        (Some("+447911123456"), Some(false))
    );
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        &base,
        Some(json!({ "raw": "+44 7911 123456" })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::CONFLICT, Some("phone_exists"))
    );
    let id = extra["id"].as_str().unwrap();
    let (st, m) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("{base}/{id}"),
        Some(json!({ "is_main": true })),
    )
    .await;
    assert_eq!((st, m["is_main"].as_bool()), (StatusCode::OK, Some(true)));
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    assert_eq!(d["main_phone"], "+447911123456");
    let mains = d["phones"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["is_main"].as_bool().unwrap())
        .count();
    assert_eq!(mains, 1);
    // Removing the main one promotes the other.
    let (st, _) = send(&h, w.rep_a, Method::DELETE, &format!("{base}/{id}"), None).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    assert_eq!(d["main_phone"], "+919876501234");
    let (st, _) = send(&h, w.rep_a, Method::DELETE, &format!("{base}/{id}"), None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn another_reps_person_is_404_on_every_route(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let theirs = person_of(
        &h,
        &w,
        w.rep_b,
        "Lumen Audio",
        "Rohan Shah",
        "UNKNOWN",
        "+919876500002",
    )
    .await;
    let phone: uuid::Uuid =
        sqlx::query_scalar("select id from app.sales_phones where person_id = $1")
            .bind(theirs.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let base = format!("/api/sales/people/{theirs}");
    let junk = || Some(json!({ "garbage": true }));
    let calls: Vec<(Method, String, Option<Value>)> = vec![
        (Method::GET, base.clone(), None),
        (Method::PATCH, base.clone(), junk()),
        (
            Method::PATCH,
            base.clone(),
            Some(json!({ "updated_at": "2026-12-01T09:00:00Z", "name": "Hacked" })),
        ),
        (Method::POST, format!("{base}/phones"), junk()),
        (
            Method::POST,
            format!("{base}/phones"),
            Some(json!({ "raw": "98765 00099" })),
        ),
        (Method::PATCH, format!("{base}/phones/{phone}"), junk()),
        (Method::DELETE, format!("{base}/phones/{phone}"), None),
        (Method::POST, format!("{base}/status"), junk()),
        (
            Method::POST,
            format!("{base}/status"),
            Some(json!({ "code": "DC" })),
        ),
        (Method::GET, format!("{base}/timeline"), None),
        (
            Method::POST,
            format!("{base}/notes"),
            Some(json!({ "text": "hi" })),
        ),
        (
            Method::POST,
            format!("{base}/wrap-up"),
            Some(json!({ "source": "phone", "connected": false })),
        ),
        (Method::POST, format!("{base}/wrap-up"), junk()),
    ];
    for (m, uri, body) in calls {
        let (st, b) = send(&h, w.rep_a, m.clone(), &uri, body).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{m} {uri}");
        assert_eq!(b["error"], "not_found");
    }
    // Nothing of theirs changed.
    let (name, status, tl, calls): (String, String, i64, i64) = sqlx::query_as(
        "select p.name, p.status, (select count(*) from app.sales_timeline where person_id = p.id), \
         (select count(*) from app.sales_calls where person_id = p.id) \
         from app.sales_people p where p.id = $1",
    )
    .bind(theirs.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (name.as_str(), status.as_str(), tl, calls),
        ("Rohan Shah", "UNKNOWN", 0, 0)
    );
    // The lead may do all of it.
    let (st, _) = send(&h, w.lead, Method::GET, &base, None).await;
    assert_eq!(st, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn statuses_come_with_the_lost_reasons(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let (st, b) = send(&h, w.rep_a, Method::GET, "/api/sales/statuses", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b["statuses"].as_array().unwrap().len(), 21);
    assert_eq!(b["statuses"][0]["code"], "UNKNOWN");
    let quick = b["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["quick_button"].as_bool().unwrap())
        .count();
    assert_eq!(quick, 6);
    assert_eq!(b["lost_reasons"][0], "Budget");
    // Not for a studio artist.
    let (st, _) = send(&h, w.artist, Method::GET, "/api/sales/statuses", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn search_on_a_big_table_answers_quickly(pool: PgPool) {
    let (h, w) = setup(pool).await;
    {
        let mut c = h.db.admin.acquire().await.unwrap();
        sqlx::query(
            "insert into app.sales_people (studio_id, owner_id, name, email) \
             select $1, $2, 'Person ' || i, 'p' || i || '@example.com' from generate_series(1, 20000) i",
        )
        .bind(w.studio.as_uuid())
        .bind(w.rep_a.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
        sqlx::query("analyze app.sales_people")
            .execute(&mut *c)
            .await
            .unwrap();
    }
    let started = std::time::Instant::now();
    let (st, b) = send(
        &h,
        w.lead,
        Method::GET,
        "/api/sales/people?q=person%2019999",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b["items"].as_array().unwrap().len(), 1);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_cannot_add_another_reps_number_to_their_own_person(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // Rep B's lead has the number.
    person_of(
        &h,
        &w,
        w.rep_b,
        "Lumen Audio",
        "Rohan Shah",
        "CB",
        "+919876501234",
    )
    .await;
    let mine = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876509999",
    )
    .await;
    let my_other = person_of(
        &h,
        &w,
        w.rep_a,
        "Kestrel",
        "Kiran Das",
        "UNKNOWN",
        "+919876508888",
    )
    .await;
    let base = format!("/api/sales/people/{mine}/phones");
    // Adding it, even as the main number: taken, and nothing about whose.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        &base,
        Some(json!({ "raw": "+91 98765 01234", "is_main": true })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::CONFLICT, Some("with_sales_team")),
        "{b}"
    );
    assert!(b.get("id").is_none(), "{b}");
    // Changing an own number to it: the same.
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{mine}"),
        None,
    )
    .await;
    let phone_id = d["phones"][0]["id"].as_str().unwrap().to_string();
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("{base}/{phone_id}"),
        Some(json!({ "raw": "09876501234" })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::CONFLICT, Some("with_sales_team")),
        "{b}"
    );
    // Another of the rep's own people's numbers: named, as at create.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        &base,
        Some(json!({ "raw": "+919876508888" })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str(), b["id"].as_str()),
        (
            StatusCode::CONFLICT,
            Some("duplicate"),
            Some(my_other.to_string().as_str())
        ),
        "{b}"
    );
    // Writing the same number again in another spelling is still fine.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("{base}/{phone_id}"),
        Some(json!({ "raw": "+91 98765 09999" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    // Nothing was written: the number is still on rep B's lead only.
    let holders: i64 =
        sqlx::query_scalar("select count(*) from app.sales_phones where e164 = '+919876501234'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(holders, 1);
}

/// (owner, tries, parked, moved on by the rule, next try)
async fn retry_row(
    h: &Harness,
    p: SalesPersonId,
) -> (
    Option<uuid::Uuid>,
    i32,
    bool,
    bool,
    Option<chrono::DateTime<chrono::Utc>>,
) {
    sqlx::query_as(
        "select owner_id, tries, parked_at is not null, reshuffled_at is not null, next_try_at \
         from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

/// Round 4 (sdr #4): the manager's "Move to…" on a parked lead starts it again with the new
/// rep, as Parked's "Bring back" does: no tries, not parked, free to move on again, and on the
/// new rep's Today from her next working morning.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_a_parked_lead_puts_it_on_the_new_reps_today(pool: PgPool) {
    use super::retry::ist;
    use super::today::names;
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "NR",
        "+919876501234",
    )
    .await;
    // Parked with Ravi after five misses; the rule had moved it once already.
    sqlx::query(
        "update app.sales_people set tries = 5, parked_at = '2026-12-05 10:00+05:30', \
           reshuffled_at = '2026-12-01 10:00+05:30', last_try_at = '2026-12-05 10:00+05:30' \
         where id = $1",
    )
    .bind(p.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    // Saturday 5 Dec: Rina's next working day is Monday 7 Dec.
    h.clock.set(ist((2026, 12, 5), 15, 0));
    let (st, r) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/assign",
        Some(json!({ "person_ids": [p], "to": w.rep_b })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        retry_row(&h, p).await,
        (
            Some(w.rep_b.as_uuid()),
            0,
            false,
            false,
            Some(ist((2026, 12, 7), 0, 0))
        )
    );
    h.clock.set(ist((2026, 12, 7), 10, 0));
    let (st, today) = send(&h, w.rep_b, Method::GET, "/api/sales/today", None).await;
    assert_eq!(st, StatusCode::OK, "{today}");
    assert_eq!(names(&today, "retry"), ["Anita Rao"], "{today}");

    // A lead that is not parked keeps its tries and retry when it moves.
    let q = person_of(
        &h,
        &w,
        w.rep_a,
        "Lumen Audio",
        "Arjun Das",
        "NR",
        "+919876501235",
    )
    .await;
    let next: chrono::DateTime<chrono::Utc> = "2026-12-08T05:00:00Z".parse().unwrap();
    sqlx::query("update app.sales_people set tries = 2, next_try_at = $2 where id = $1")
        .bind(q.as_uuid())
        .bind(next)
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, r) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/assign",
        Some(json!({ "person_ids": [q], "to": w.rep_b })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        retry_row(&h, q).await,
        (Some(w.rep_b.as_uuid()), 2, false, false, Some(next))
    );
}

/// Round 6, 1.2 (sdr #2): Assign to nobody leaves a parked lead in Parked, as it was: no rep's
/// Today and no morning top-up would ever take it, so it stays where the sales manager sees it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assigning_a_parked_lead_to_nobody_keeps_it_parked(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "NR",
        "+919876501234",
    )
    .await;
    sqlx::query(
        "update app.sales_people set tries = 5, parked_at = '2026-11-30 10:00+05:30', \
           reshuffled_at = '2026-11-25 10:00+05:30', last_try_at = '2026-11-30 10:00+05:30' \
         where id = $1",
    )
    .bind(p.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, r) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/assign",
        Some(json!({ "person_ids": [p], "to": null })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(retry_row(&h, p).await, (None, 5, true, true, None));
}

/// Round 4 (data #6): undoing an outcome whose snapshot has a qualified lead parked (taken
/// before 0144 cleared such leads, with no history entry) puts the lead back unparked and with
/// no retry.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undoing_an_outcome_never_parks_a_qualified_lead_again(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "FOK",
        "+919876501234",
    )
    .await;
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        Some(json!({ "code": "CB", "follow_up_on": "2026-12-04" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let entry: uuid::Uuid = sqlx::query_scalar(
        "select id from app.sales_timeline where person_id = $1 and kind in ('status', 'call') \
         and data ? 'before'",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    // The snapshot as the old rule left the lead: parked at FOK with a retry.
    sqlx::query(
        "update app.sales_timeline set data = jsonb_set(data, '{before}', data -> 'before' \
           || '{\"tries\": 5, \"parked_at\": \"2026-11-30T05:00:00Z\", \
                \"next_try_at\": \"2026-12-02T05:00:00Z\"}'::jsonb) where id = $1",
    )
    .bind(entry)
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::DELETE,
        &format!("/api/sales/timeline/{entry}"),
        None,
    )
    .await;
    assert!(st.is_success(), "{st} {r}");
    let (status, parked, next): (String, bool, Option<chrono::DateTime<chrono::Utc>>) =
        sqlx::query_as(
            "select status, parked_at is not null, next_try_at from app.sales_people \
             where id = $1",
        )
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!((status.as_str(), parked, next), ("FOK", false, None));
}
