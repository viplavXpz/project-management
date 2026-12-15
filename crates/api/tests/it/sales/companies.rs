//! Lane A, task A1: companies, assignment and the status settings through the API.

use axum::http::{Method, StatusCode};
use db::sales::testing as fx;
use domain::clock::Clock;
use serde_json::json;
use sqlx::PgPool;

use super::people::{person_of, send, setup};
use crate::common::*;

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn adding_a_person_to_my_company_makes_them_mine(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let anita = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876500001",
    )
    .await;
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{anita}"),
        None,
    )
    .await;
    let company = d["company_id"].as_str().unwrap().to_string();
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Another KDM", "company_id": company, "phones": [{ "raw": "98765 00077" }] })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    // The lead may add someone too: they go to the pool (15 Dec: a company has no owner).
    let (st, b2) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Lead's KDM", "company_id": company })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    for (id, want) in [(&b["id"], Some(w.rep_a.as_uuid())), (&b2["id"], None)] {
        let owner: Option<uuid::Uuid> =
            sqlx::query_scalar("select owner_id from app.sales_people where id = $1::uuid")
                .bind(id.as_str().unwrap())
                .fetch_one(&h.db.admin)
                .await
                .unwrap();
        assert_eq!(owner, want);
    }
    // The company page lists rep A's two in full and the pool's one by name only.
    let (st, c) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/companies/{company}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(c["people"].as_array().unwrap().len(), 2);
    assert_eq!(
        c["also_here"],
        json!([{ "name": "Lead's KDM", "job_title": null, "rep_name": null }])
    );
    assert_eq!(c["name"], "Brightleaf");
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{anita}"),
        None,
    )
    .await;
    assert_eq!(d["colleagues"].as_array().unwrap().len(), 1);
    // The other rep cannot see or touch it.
    let (st, _) = send(
        &h,
        w.rep_b,
        Method::GET,
        &format!("/api/sales/companies/{company}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = send(
        &h,
        w.rep_b,
        Method::PATCH,
        &format!("/api/sales/companies/{company}"),
        Some(json!({ "updated_at": c["updated_at"], "name": "Mine now" })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn companies_are_listed_searched_paged_and_edited(pool: PgPool) {
    let (h, w) = setup(pool).await;
    person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf Appliances",
        "Anita Rao",
        "UNKNOWN",
        "+919876500001",
    )
    .await;
    person_of(
        &h,
        &w,
        w.rep_a,
        "Lumen Audio",
        "Rohan Shah",
        "UNKNOWN",
        "+919876500002",
    )
    .await;
    person_of(
        &h,
        &w,
        w.rep_b,
        "Nord Home",
        "Priya Nair",
        "UNKNOWN",
        "+919876500003",
    )
    .await;
    let (_, l) = send(&h, w.rep_a, Method::GET, "/api/sales/companies", None).await;
    let n: Vec<_> = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(n, ["Brightleaf Appliances", "Lumen Audio"]);
    assert_eq!(l["items"][0]["people_count"], 1);
    let (_, l) = send(
        &h,
        w.rep_a,
        Method::GET,
        "/api/sales/companies?q=lumen",
        None,
    )
    .await;
    assert_eq!(l["items"].as_array().unwrap().len(), 1);
    let (_, l) = send(
        &h,
        w.rep_a,
        Method::GET,
        "/api/sales/companies?limit=1",
        None,
    )
    .await;
    assert_eq!(l["items"].as_array().unwrap().len(), 1);
    let cursor = l["next_cursor"].as_str().unwrap();
    let (_, l2) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/companies?limit=1&cursor={cursor}"),
        None,
    )
    .await;
    assert_eq!(l2["items"][0]["name"], "Lumen Audio");
    assert!(l2["next_cursor"].is_null());
    let (_, all) = send(&h, w.lead, Method::GET, "/api/sales/companies", None).await;
    assert_eq!(all["items"].as_array().unwrap().len(), 3);
    assert_eq!(all["items"][2]["rep_count"], 1);
    // Create, then edit with the stamp.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/companies",
        Some(json!({ "name": " Kavi  Skincare ", "website": "kavi.example", "country": "in" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let uri = format!("/api/sales/companies/{}", b["id"].as_str().unwrap());
    let (_, c) = send(&h, w.rep_a, Method::GET, &uri, None).await;
    assert_eq!(
        (c["name"].as_str(), c["country"].as_str()),
        (Some("Kavi Skincare"), Some("IN"))
    );
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/companies",
        Some(json!({ "name": "kavi skincare" })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::CONFLICT, Some("duplicate"))
    );
    h.clock.set(h.clock.now() + chrono::Duration::minutes(1));
    let (st, c2) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({ "updated_at": c["updated_at"], "segment": "Beauty", "website": "" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{c2}");
    assert_eq!(c2["segment"], "Beauty");
    assert!(c2["website"].is_null());
    h.clock.set(h.clock.now() + chrono::Duration::minutes(1));
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({ "updated_at": c["updated_at"], "segment": "Stale" })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::CONFLICT, Some("stale"))
    );
}

async fn owners(h: &Harness, ids: &[&str]) -> Vec<Option<uuid::Uuid>> {
    let mut out = Vec::new();
    for id in ids {
        out.push(
            sqlx::query_scalar("select owner_id from app.sales_people where id = $1::uuid")
                .bind(id)
                .fetch_one(&h.db.admin)
                .await
                .unwrap(),
        );
    }
    out
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assign_moves_company_and_people_and_needs_the_capability(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let (company, people) = {
        let mut c = h.db.admin.acquire().await.unwrap();
        let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
            .await
            .unwrap();
        let mut ids = Vec::new();
        for (i, n) in ["Anita", "Rohan", "Priya"].iter().enumerate() {
            let p = fx::person(&mut c, co, n, "UNKNOWN", Some(&format!("+91987650010{i}")))
                .await
                .unwrap();
            ids.push(p.to_string());
        }
        (co, ids)
    };
    let body = json!({ "company_ids": [company], "to": w.rep_b });
    // A rep may not assign: 404, nothing moves.
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/assign",
        Some(body.clone()),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let refs: Vec<&str> = people.iter().map(String::as_str).collect();
    assert!(
        owners(&h, &refs)
            .await
            .iter()
            .all(|o| *o == Some(w.rep_a.as_uuid()))
    );
    // The lead may.
    let (st, r) = send(&h, w.lead, Method::POST, "/api/sales/assign", Some(body)).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["companies"], 1);
    assert!(
        owners(&h, &refs)
            .await
            .iter()
            .all(|o| *o == Some(w.rep_b.as_uuid()))
    );
    let (_, a) = send(&h, w.rep_a, Method::GET, "/api/sales/people", None).await;
    let (_, b) = send(&h, w.rep_b, Method::GET, "/api/sales/people", None).await;
    assert_eq!(
        (
            a["items"].as_array().unwrap().len(),
            b["items"].as_array().unwrap().len()
        ),
        (0, 3)
    );
    let n: i64 = sqlx::query_scalar("select count(*) from app.sales_timeline where kind = 'owner'")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 3);
    // A person with no company moves alone.
    let alone = {
        let mut c = h.db.admin.acquire().await.unwrap();
        fx::person_alone(&mut c, w.studio, Some(w.rep_b), "Solo", "UNKNOWN", None)
            .await
            .unwrap()
    };
    let (st, _) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/assign",
        Some(json!({ "person_ids": [alone], "to": w.rep_a })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        owners(&h, &[&alone.to_string()]).await,
        [Some(w.rep_a.as_uuid())]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assign_only_to_a_rep_or_nobody_and_within_limits(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let alone = {
        let mut c = h.db.admin.acquire().await.unwrap();
        fx::person_alone(&mut c, w.studio, Some(w.rep_a), "Solo", "UNKNOWN", None)
            .await
            .unwrap()
    };
    // Not to an artist, an Admin (not a rep), or someone unknown.
    for to in [
        w.artist.to_string(),
        w.admin.to_string(),
        uuid::Uuid::now_v7().to_string(),
    ] {
        let (st, b) = send(
            &h,
            w.lead,
            Method::POST,
            "/api/sales/assign",
            Some(json!({ "person_ids": [alone], "to": to })),
        )
        .await;
        assert_eq!(
            (st, b["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("not_a_rep")),
            "{to}"
        );
    }
    assert_eq!(
        owners(&h, &[&alone.to_string()]).await,
        [Some(w.rep_a.as_uuid())]
    );
    // An unknown record answers 404 and moves nothing.
    let (st, _) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/assign",
        Some(json!({ "person_ids": [alone, uuid::Uuid::now_v7()], "to": w.rep_b })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(
        owners(&h, &[&alone.to_string()]).await,
        [Some(w.rep_a.as_uuid())]
    );
    // Nothing to move, and too many.
    let (st, b) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/assign",
        Some(json!({ "to": w.rep_b })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("nothing_to_assign"))
    );
    let many: Vec<String> = (0..501).map(|_| uuid::Uuid::now_v7().to_string()).collect();
    let (st, b) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/assign",
        Some(json!({ "person_ids": many, "to": w.rep_b })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("too_many"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assign_to_null_returns_them_to_the_pool(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876500001",
    )
    .await;
    let (_, d) = send(
        &h,
        w.lead,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    let (st, _) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/assign",
        Some(json!({ "company_ids": [d["company_id"]], "to": null })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(owners(&h, &[&p.to_string()]).await, [None]);
    // The rep no longer sees them; the lead finds them in the pool.
    let (_, a) = send(&h, w.rep_a, Method::GET, "/api/sales/people", None).await;
    assert!(a["items"].as_array().unwrap().is_empty());
    let (_, pool_list) = send(
        &h,
        w.lead,
        Method::GET,
        "/api/sales/people?unassigned=true",
        None,
    )
    .await;
    assert_eq!(pool_list["items"].as_array().unwrap().len(), 1);
}
