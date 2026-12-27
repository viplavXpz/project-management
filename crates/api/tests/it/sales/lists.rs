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
    // A third list, as an import makes it (on top of the others since 27 Dec).
    let v = l
        .import("bulk.csv", super::imports::big_csv(3), "Third", false)
        .await;
    assert_eq!(v["list_name"], "Third");
    let (_, v) = l.get("/api/sales/lists", &l.lead).await;
    assert_eq!(names(&v), ["Third", "Hot list", "Cold list"]);
    let third = v["items"][0]["id"].as_str().unwrap().to_string();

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

// ------------------------------------------------------------------------------------------
// The Imports page, 27 Dec 2026: new lists on top, fresh left, used up, archived
// ------------------------------------------------------------------------------------------

fn item<'a>(v: &'a Value, name: &str) -> &'a Value {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == name)
        .unwrap_or_else(|| panic!("{name}: {v}"))
}

/// `n` made-up people with Indian mobiles, their emails starting `prefix`.
fn sheet(prefix: &str, first: usize, n: usize) -> Vec<u8> {
    let mut out = String::from("KDM Name,Contact No,Email Id,Company name\n");
    for i in 0..n {
        out.push_str(&format!(
            "{prefix} Person {i},+91 98760 {:05},{prefix}{i}@lists.example,{prefix} Company {i}\n",
            first + i
        ));
    }
    out.into_bytes()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_list_goes_on_top_and_a_list_added_to_keeps_its_place(pool: PgPool) {
    let l = setup(pool).await;
    let hot = l.w.list_hot.to_string();
    let cold = l.w.list_cold.to_string();
    l.import("a.csv", sheet("alpha", 100, 3), "Alpha", false)
        .await;
    let (_, v) = l.get("/api/sales/lists", &l.lead).await;
    assert_eq!(names(&v), ["Alpha", "Hot list", "Cold list"], "{v}");
    assert_eq!(item(&v, "Alpha")["priority"], 0, "10 below the top list");
    let alpha = item(&v, "Alpha")["id"].as_str().unwrap().to_string();

    // Moved to the bottom, then added to: it keeps its place.
    let (st, v) = l
        .call(
            Method::PUT,
            "/api/sales/lists/order",
            &l.lead,
            Some(json!({ "ids": [hot, cold, alpha] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let v = l
        .import("b.csv", sheet("beta", 200, 2), "Alpha", false)
        .await;
    assert_eq!(v["list_name"], "Alpha", "{v}");
    let (_, v) = l.get("/api/sales/lists", &l.lead).await;
    assert_eq!(names(&v), ["Hot list", "Cold list", "Alpha"], "{v}");
    assert_eq!(item(&v, "Alpha")["people"], 5);

    // Another new list goes above every list, the used-up ones too.
    l.import("c.csv", sheet("gamma", 300, 1), "Gamma", false)
        .await;
    let (_, v) = l.get("/api/sales/lists", &l.lead).await;
    assert_eq!(
        names(&v),
        ["Gamma", "Hot list", "Cold list", "Alpha"],
        "{v}"
    );
    assert_eq!(item(&v, "Gamma")["priority"], 0);
}

/// Hot list: two fresh leads, and one of each kind the pool leaves out.
async fn mixed_hot_list(l: &super::imports::Lane) {
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let hot = l.w.list_hot.as_uuid();
    let mut made = Vec::new();
    let kinds: [(&str, &str, Option<&str>); 8] = [
        ("Fresh One", "UNKNOWN", Some("+919876500201")),
        ("Fresh Two", "FU", Some("+919876500202")),
        ("Owned One", "UNKNOWN", Some("+919876500203")),
        ("Closed One", "NI", Some("+919876500204")),
        ("Barred One", "UNKNOWN", Some("+919876500205")),
        ("Parked One", "UNKNOWN", Some("+919876500206")),
        ("Numberless One", "UNKNOWN", None),
        ("Caller One", "UNKNOWN", Some("+919876500208")),
    ];
    for (name, status, phone) in kinds {
        let p = fx::person_alone(&mut c, l.w.studio, None, name, status, phone)
            .await
            .unwrap();
        sqlx::query("update app.sales_people set list_id = $2 where id = $1")
            .bind(p.as_uuid())
            .bind(hot)
            .execute(&mut *c)
            .await
            .unwrap();
        made.push(p);
    }
    sqlx::query("update app.sales_people set owner_id = $2 where id = $1")
        .bind(made[2].as_uuid())
        .bind(l.w.rep_b.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    for (i, set) in [
        (4, "do_not_contact = true"),
        (5, "parked_at = now()"),
        (7, "unknown_caller = true"),
    ] {
        sqlx::query(&format!("update app.sales_people set {set} where id = $1"))
            .bind(made[i].as_uuid())
            .execute(&mut *c)
            .await
            .unwrap();
    }
}

/// Hand rep A up to ten fresh leads now (system context, as the job does). Answers how many of
/// the Hot list's people rep A then holds.
async fn top_up_rep_a(l: &super::imports::Lane) -> i64 {
    super::topup::set_day(&l.h, &l.w, l.w.rep_a, json!({ "target": 10 })).await;
    let studio = l.w.studio;
    let now = super::retry::ist((2026, 12, 8), 9, 0);
    db::sales::with_system(&l.h.db.app, studio, async |c| {
        db::sales::day::topup::top_up(c, studio, &[l.w.rep_a], now, false).await
    })
    .await
    .unwrap();
    sqlx::query_scalar("select count(*) from app.sales_people where owner_id = $1 and list_id = $2")
        .bind(l.w.rep_a.as_uuid())
        .bind(l.w.list_hot.as_uuid())
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fresh_left_is_what_the_top_up_hands_out_and_a_list_with_none_is_used_up(pool: PgPool) {
    let l = setup(pool).await;
    mixed_hot_list(&l).await;
    let (st, v) = l.get("/api/sales/lists", &l.lead).await;
    assert_eq!(st, StatusCode::OK, "{v}");
    let hot = item(&v, "Hot list");
    assert_eq!(hot["people"], 8);
    assert_eq!(hot["fresh_left"], 2, "{hot}");
    assert!(hot["unassigned"].as_i64().unwrap() > 2, "{hot}");
    assert_eq!(hot["section"], "order");
    assert_eq!(hot["archived_at"], Value::Null);
    // An empty list has nothing to hand out: used up.
    assert_eq!(item(&v, "Cold list")["section"], "used_up");
    assert_eq!(item(&v, "Cold list")["fresh_left"], 0);

    // The top-up hands out exactly the leads counted.
    assert_eq!(top_up_rep_a(&l).await, 2);
    let (_, v) = l.get("/api/sales/lists", &l.lead).await;
    let hot = item(&v, "Hot list");
    assert_eq!(hot["fresh_left"], 0, "{hot}");
    assert_eq!(hot["section"], "used_up");
    let priority = hot["priority"].clone();

    // A fresh lead again (an SDR's lead back in the pool): back in the order by itself, with
    // the priority it had.
    sqlx::query(
        "update app.sales_people set owner_id = null where list_id = $1 and name = 'Fresh One'",
    )
    .bind(l.w.list_hot.as_uuid())
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let (_, v) = l.get("/api/sales/lists", &l.lead).await;
    let hot = item(&v, "Hot list");
    assert_eq!(hot["section"], "order", "{hot}");
    assert_eq!(hot["fresh_left"], 1);
    assert_eq!(hot["priority"], priority);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_archived_list_hands_out_nothing_and_comes_back_in_its_place(pool: PgPool) {
    let l = setup(pool).await;
    mixed_hot_list(&l).await;
    let hot = l.w.list_hot.to_string();
    let (st, _) = l
        .call(
            Method::POST,
            &format!("/api/sales/lists/{hot}/archive"),
            &l.lead,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, v) = l.get("/api/sales/lists", &l.lead).await;
    let item_hot = item(&v, "Hot list");
    assert_eq!(item_hot["section"], "archived", "{item_hot}");
    assert!(item_hot["archived_at"].is_string());
    assert_eq!(item_hot["priority"], 10, "its place is kept");
    assert_eq!(
        l.count("select count(*) from app.audit_events where action = 'sales.list_archived'")
            .await,
        1
    );
    // The lead board's fresh count leaves its people out too.
    let studio = l.w.studio;
    let fresh = db::sales::with_system(&l.h.db.app, studio, async |c| {
        db::sales::lead::board::fresh_pool(c, studio).await
    })
    .await
    .unwrap();
    assert_eq!(fresh, 0);

    // Nothing is handed out from it.
    assert_eq!(top_up_rep_a(&l).await, 0);

    // A rep may not archive or bring back; an unknown list is not found.
    let rep = l.h.session_for(l.w.rep_a).await;
    for path in ["archive", "unarchive"] {
        let (st, _) = l
            .call(
                Method::POST,
                &format!("/api/sales/lists/{hot}/{path}"),
                &rep,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{path}");
        let (st, _) = l
            .call(
                Method::POST,
                &format!("/api/sales/lists/{}/{path}", uuid::Uuid::now_v7()),
                &l.lead,
                None,
            )
            .await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{path}");
    }

    // Unarchived: back in the order at its place, and its leads go out again.
    let (st, _) = l
        .call(
            Method::POST,
            &format!("/api/sales/lists/{hot}/unarchive"),
            &l.lead,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let (_, v) = l.get("/api/sales/lists", &l.lead).await;
    assert_eq!(names(&v), ["Hot list", "Cold list"]);
    assert_eq!(item(&v, "Hot list")["section"], "order");
    assert_eq!(item(&v, "Hot list")["archived_at"], Value::Null);
    assert_eq!(top_up_rep_a(&l).await, 2);
}
