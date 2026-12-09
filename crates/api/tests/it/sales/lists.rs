//! Sales CRM lane F: the lists imports make, their counts and their priority (design 9.2).

use axum::http::{Method, StatusCode};
use db::sales::testing as fx;
use domain::clock::Clock;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::imports::setup;

fn names(v: &Value) -> Vec<&str> {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lists_come_in_priority_order_with_their_counts(pool: PgPool) {
    let l = setup(pool).await;
    let mut c = l.h.db.admin.acquire().await.unwrap();
    // Hot list: one unassigned person, one owned and called, one in a meeting.
    let co = fx::company(&mut c, l.w.studio, Some(l.w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let owned = fx::person(&mut c, co, "Owned Person", "UNKNOWN", Some("+919876500101"))
        .await
        .unwrap();
    let meeting = fx::person(&mut c, co, "Meeting Person", "MS", Some("+919876500102"))
        .await
        .unwrap();
    let loose = fx::person_alone(
        &mut c,
        l.w.studio,
        None,
        "Loose Person",
        "UNKNOWN",
        Some("+919876500103"),
    )
    .await
    .unwrap();
    for p in [owned, meeting, loose] {
        sqlx::query("update app.sales_people set list_id = $2 where id = $1")
            .bind(p.as_uuid())
            .bind(l.w.list_hot.as_uuid())
            .execute(&mut *c)
            .await
            .unwrap();
    }
    fx::call(&mut c, owned, l.w.rep_a, "answered", l.h.clock.now())
        .await
        .unwrap();
    sqlx::query("update app.sales_people set last_call_at = $2 where id = $1")
        .bind(owned.as_uuid())
        .bind(l.h.clock.now())
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);

    let (st, v) = l.get("/api/sales/lists", &l.lead).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(
        names(&v),
        ["Hot list", "Cold list"],
        "priority 10, then 100"
    );
    let hot = &v["items"][0];
    assert_eq!(hot["people"], 3);
    assert_eq!(hot["unassigned"], 1);
    assert_eq!(hot["called"], 1);
    assert_eq!(hot["meetings"], 1);
    assert_eq!(v["items"][1]["people"], 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ordering_lists_changes_priority_and_only_the_lead_may(pool: PgPool) {
    let l = setup(pool).await;
    let hot = l.w.list_hot.to_string();
    let cold = l.w.list_cold.to_string();
    // A third list, as an import makes it (after the others).
    let v = l
        .import("bulk.csv", super::imports::big_csv(3), "Third", false)
        .await;
    assert_eq!(v["list_name"], "Third");
    let (_, v) = l.get("/api/sales/lists", &l.lead).await;
    assert_eq!(names(&v), ["Hot list", "Cold list", "Third"]);
    let third = v["items"][2]["id"].as_str().unwrap().to_string();

    let (st, v) = l
        .call(
            Method::PUT,
            "/api/sales/lists/order",
            &l.lead,
            Some(json!({ "ids": [third, cold, hot] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(names(&v), ["Third", "Cold list", "Hot list"]);
    let priorities: Vec<i64> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["priority"].as_i64().unwrap())
        .collect();
    assert_eq!(priorities, [10, 20, 30]);
    // A list left out keeps its place after the named ones.
    let (_, v) = l
        .call(
            Method::PUT,
            "/api/sales/lists/order",
            &l.lead,
            Some(json!({ "ids": [hot] })),
        )
        .await;
    assert_eq!(names(&v), ["Hot list", "Third", "Cold list"]);
    let priorities: Vec<i64> = v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["priority"].as_i64().unwrap())
        .collect();
    assert_eq!(priorities, [10, 20, 30]);

    // A rep, an artist: not found, and nothing moved.
    for who in [l.w.rep_a, l.w.artist] {
        let s = l.h.session_for(who).await;
        let (st, _) = l
            .call(
                Method::PUT,
                "/api/sales/lists/order",
                &s,
                Some(json!({ "ids": [cold, hot] })),
            )
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, _) = l.get("/api/sales/lists", &s).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }
    let (_, v) = l.get("/api/sales/lists", &l.lead).await;
    assert_eq!(names(&v), ["Hot list", "Third", "Cold list"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_list_can_be_renamed_but_not_to_another_lists_name(pool: PgPool) {
    let l = setup(pool).await;
    let hot = l.w.list_hot.to_string();
    let uri = format!("/api/sales/lists/{hot}");
    let (st, _) = l
        .call(
            Method::PATCH,
            &uri,
            &l.lead,
            Some(json!({ "name": "  Warm   list " })),
        )
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, v) = l.get("/api/sales/lists", &l.lead).await;
    assert_eq!(names(&v), ["Warm list", "Cold list"]);
    let (st, e) = l
        .call(
            Method::PATCH,
            &uri,
            &l.lead,
            Some(json!({ "name": "Cold list" })),
        )
        .await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("name_taken"))
    );
    let (st, _) = l
        .call(Method::PATCH, &uri, &l.lead, Some(json!({ "name": "   " })))
        .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = l
        .call(
            Method::PATCH,
            &format!("/api/sales/lists/{}", uuid::Uuid::now_v7()),
            &l.lead,
            Some(json!({ "name": "Nobody's" })),
        )
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // A rep may not rename.
    let rep = l.h.session_for(l.w.rep_a).await;
    let (st, _) = l
        .call(Method::PATCH, &uri, &rep, Some(json!({ "name": "Mine" })))
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}
