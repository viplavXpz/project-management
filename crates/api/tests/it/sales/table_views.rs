//! Sales tables, lane A (13 Dec 2026): saved views. Limits, names, sharing with the team (needs
//! the sales settings right), the team's starting view, the view last used, and Review focus 5:
//! a view naming a column that is gone, or a filter value that is gone, opens cleaned and says so.

use axum::http::{Method, StatusCode};
use domain::ids::UserId;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::people::{send, setup};
use crate::common::*;

async fn req(
    h: &Harness,
    who: UserId,
    m: Method,
    uri: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    send(h, who, m, uri, body).await
}

fn doc() -> Value {
    json!({ "columns": [{ "id": "name", "width": 220 }, { "id": "status" }, { "id": "follow_up", "width": 140 }],
            "sort": "follow_up:asc", "filters": ["country:any_of:IN,AE", "follow_up:late"] })
}

async fn make(h: &Harness, who: UserId, name: &str, team: bool) -> (StatusCode, Value) {
    req(
        h,
        who,
        Method::POST,
        "/api/sales/views",
        Some(json!({ "table": "people", "name": name, "view": doc(), "team": team })),
    )
    .await
}

async fn list(h: &Harness, who: UserId, table: &str) -> Value {
    let (st, b) = req(
        h,
        who,
        Method::GET,
        &format!("/api/sales/views?table={table}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_person_saves_lists_renames_and_deletes_their_own_views(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let (st, v) = make(&h, w.rep_a, "Dubai, not called", false).await;
    assert_eq!(st, StatusCode::CREATED, "{v}");
    assert_eq!(
        (
            v["team"].clone(),
            v["mine"].clone(),
            v["can_edit"].clone(),
            v["starts_here"].clone()
        ),
        (json!(false), json!(true), json!(true), json!(false))
    );
    assert_eq!(v["table"], "people");
    assert_eq!(v["view"]["sort"], "follow_up:asc");
    assert_eq!(v["view"]["columns"][0]["width"], 220);
    assert!(v["dropped"].as_array().unwrap().is_empty());
    let id = v["id"].as_str().unwrap().to_string();
    // A second one goes last; the list is the person's own, by position.
    let (_, v2) = make(&h, w.rep_a, "Second", false).await;
    assert_eq!(v2["position"], 1);
    let l = list(&h, w.rep_a, "people").await;
    let names: Vec<&str> = l["views"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Dubai, not called", "Second"]);
    assert!(l["team"].as_array().unwrap().is_empty());
    assert!(l["last_view_id"].is_null() && l["team_start_id"].is_null());
    // Other tables and other people see none of them.
    assert!(
        list(&h, w.rep_a, "companies").await["views"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        list(&h, w.rep_b, "people").await["views"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // Rename and re-save.
    let (st, r) = req(&h, w.rep_a, Method::PATCH, &format!("/api/sales/views/{id}"),
        Some(json!({ "name": "  Renamed ", "view": { "columns": [{ "id": "company" }], "sort": null, "filters": [] } }))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["name"], "Renamed");
    // `name` is always first.
    assert_eq!(r["view"]["columns"][0]["id"], "name");
    assert_eq!(r["view"]["columns"][1]["id"], "company");
    // Delete.
    let (st, _) = req(
        &h,
        w.rep_a,
        Method::DELETE,
        &format!("/api/sales/views/{id}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    assert_eq!(
        list(&h, w.rep_a, "people").await["views"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let (st, _) = req(
        &h,
        w.rep_a,
        Method::DELETE,
        &format!("/api/sales/views/{id}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn names_and_the_thirty_view_limit(pool: PgPool) {
    let (h, w) = setup(pool).await;
    for bad in ["", "   ", &"x".repeat(61)] {
        let (st, b) = make(&h, w.rep_a, bad, false).await;
        assert_eq!(
            (st, b["code"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_name")),
            "{bad:?}"
        );
    }
    assert_eq!(
        make(&h, w.rep_a, &"x".repeat(60), false).await.0,
        StatusCode::CREATED
    );
    let (st, b) = make(&h, w.rep_a, &"X".repeat(60), false).await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::CONFLICT, json!("name_taken")),
        "a repeat without regard to case: {b}"
    );
    // Another person may use the same name.
    assert_eq!(
        make(&h, w.rep_b, &"x".repeat(60), false).await.0,
        StatusCode::CREATED
    );
    // Thirty per person per table: the 31st is refused; other tables and people are not.
    for i in 1..30 {
        assert_eq!(
            make(&h, w.rep_a, &format!("View {i}"), false).await.0,
            StatusCode::CREATED,
            "{i}"
        );
    }
    let (st, b) = make(&h, w.rep_a, "One too many", false).await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("too_many_views")),
        "{b}"
    );
    assert_eq!(
        b["message"],
        "You already have 30 views here. Delete one first."
    );
    let (st, _) = req(&h, w.rep_a, Method::POST, "/api/sales/views",
        Some(json!({ "table": "companies", "name": "Fine", "view": { "columns": [{ "id": "name" }], "sort": null, "filters": [] } }))).await;
    assert_eq!(st, StatusCode::CREATED);
    // A rename onto an existing name is refused.
    let l = list(&h, w.rep_a, "people").await;
    let id = l["views"][1]["id"].as_str().unwrap();
    let (st, b) = req(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/views/{id}"),
        Some(json!({ "name": "view 2" })),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bad_view_is_refused_on_write_with_words(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let post = |view: Value, table: &str| {
        let (h, who) = (&h, w.rep_a);
        let body = json!({ "table": table, "name": "Bad", "view": view });
        async move { req(h, who, Method::POST, "/api/sales/views", Some(body)).await }
    };
    for (view, table) in [
        (json!({ "columns": [{ "id": "nothing" }] }), "people"),
        (json!({ "columns": [{ "id": "owner" }] }), "people"),
        (json!({ "columns": [{ "id": "has_email" }] }), "people"),
        (
            json!({ "columns": [{ "id": "name" }, { "id": "name" }] }),
            "people",
        ),
        (
            json!({ "columns": [{ "id": "name", "width": 30 }] }),
            "people",
        ),
        (
            json!({ "columns": [{ "id": "name", "width": 900 }] }),
            "people",
        ),
        (json!({ "columns": [], "sort": "their_time:asc" }), "people"),
        (json!({ "columns": [], "sort": "name:asc" }), "today"),
        (
            json!({ "columns": [], "filters": ["tries:gte:many"] }),
            "people",
        ),
        (
            json!({ "columns": [], "filters": ["owner:empty"] }),
            "people",
        ),
        (json!({ "columns": [{ "id": "tries" }] }), "companies"),
        (json!({ "columns": [] }), "projects"),
    ] {
        let (st, b) = post(view.clone(), table).await;
        assert_eq!(
            (st, b["code"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_view")),
            "{view} {table}: {b}"
        );
        assert!(b["message"].as_str().is_some_and(|m| !m.is_empty()));
    }
    let many: Vec<String> = (0..13).map(|_| "parked:no".to_string()).collect();
    let (st, _) = post(json!({ "columns": [], "filters": many }), "people").await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    let cols: Vec<Value> = (0..41).map(|_| json!({ "id": "name" })).collect();
    let (st, _) = post(json!({ "columns": cols }), "people").await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    // Today: columns and filters, no sort. Why now became Status (23 Dec 2026): an older page
    // that still sends it saves Status.
    let (st, b) = post(json!({ "columns": [{ "id": "name" }, { "id": "why_now" }], "sort": null, "filters": ["tries:gte:2"] }), "today").await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["view"]["columns"][1]["id"], "status", "{b}");
    // The lead may use their own columns.
    let (st, _) = req(&h, w.lead, Method::POST, "/api/sales/views",
        Some(json!({ "table": "people", "name": "Owners", "view": { "columns": [{ "id": "owner" }], "sort": "owner:asc", "filters": [] } }))).await;
    assert_eq!(st, StatusCode::CREATED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn team_views_need_the_settings_right_and_one_starts_everyone(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // A rep cannot share.
    let (st, b) = make(&h, w.rep_a, "Mine", true).await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::FORBIDDEN, json!("forbidden")),
        "{b}"
    );
    // The lead shares two; everyone reads them, only the lead saves over them.
    let (st, t1) = make(&h, w.lead, "Team one", true).await;
    assert_eq!(st, StatusCode::CREATED, "{t1}");
    assert_eq!(
        (t1["team"].clone(), t1["can_edit"].clone()),
        (json!(true), json!(true))
    );
    let (_, t2) = make(&h, w.lead, "Team two", true).await;
    let (id1, id2) = (t1["id"].as_str().unwrap(), t2["id"].as_str().unwrap());
    let l = list(&h, w.rep_a, "people").await;
    assert_eq!(l["team"].as_array().unwrap().len(), 2);
    assert!(l["team"][0]["can_edit"] == false && l["team"][0]["mine"] == false);
    assert!(l["views"].as_array().unwrap().is_empty());
    for (m, body) in [
        (Method::PATCH, Some(json!({ "name": "Hijack" }))),
        (Method::PATCH, Some(json!({ "view": doc() }))),
        (Method::PATCH, Some(json!({ "starts_here": true }))),
        (Method::DELETE, None),
    ] {
        let (st, b) = req(
            &h,
            w.rep_a,
            m.clone(),
            &format!("/api/sales/views/{id1}"),
            body,
        )
        .await;
        assert_eq!(
            (st, b["code"].clone()),
            (StatusCode::FORBIDDEN, json!("forbidden")),
            "{m}: {b}"
        );
    }
    // A rep may use a team view and save a copy.
    let (st, _) = make(&h, w.rep_a, "Team one", false).await;
    assert_eq!(st, StatusCode::CREATED);
    // The starting view: one per table.
    let (st, r) = req(
        &h,
        w.lead,
        Method::PATCH,
        &format!("/api/sales/views/{id1}"),
        Some(json!({ "starts_here": true })),
    )
    .await;
    assert_eq!(
        (st, r["starts_here"].clone()),
        (StatusCode::OK, json!(true)),
        "{r}"
    );
    assert_eq!(list(&h, w.rep_b, "people").await["team_start_id"], id1);
    req(
        &h,
        w.lead,
        Method::PATCH,
        &format!("/api/sales/views/{id2}"),
        Some(json!({ "starts_here": true })),
    )
    .await;
    let l = list(&h, w.rep_b, "people").await;
    assert_eq!(l["team_start_id"], id2);
    assert_eq!(
        l["team"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|v| v["starts_here"] == true)
            .count(),
        1
    );
    // Another table has its own.
    assert!(list(&h, w.rep_b, "companies").await["team_start_id"].is_null());
    // Only a team view can start people.
    let (_, mine) = make(&h, w.lead, "Personal", false).await;
    let mid = mine["id"].as_str().unwrap();
    let (st, b) = req(
        &h,
        w.lead,
        Method::PATCH,
        &format!("/api/sales/views/{mid}"),
        Some(json!({ "starts_here": true })),
    )
    .await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_view")),
        "{b}"
    );
    // Sharing a personal view with the team, and taking it back.
    let (st, r) = req(
        &h,
        w.lead,
        Method::PATCH,
        &format!("/api/sales/views/{mid}"),
        Some(json!({ "team": true })),
    )
    .await;
    assert_eq!(
        (st, r["team"].clone()),
        (StatusCode::OK, json!(true)),
        "{r}"
    );
    assert_eq!(
        list(&h, w.rep_a, "people").await["team"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    let (st, r) = req(
        &h,
        w.lead,
        Method::PATCH,
        &format!("/api/sales/views/{mid}"),
        Some(json!({ "team": false })),
    )
    .await;
    assert_eq!(
        (st, r["team"].clone(), r["mine"].clone()),
        (StatusCode::OK, json!(false), json!(true)),
        "{r}"
    );
    // A rep cannot share their own either.
    let l = list(&h, w.rep_a, "people").await;
    let own = l["views"][0]["id"].as_str().unwrap();
    let (st, _) = req(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/views/{own}"),
        Some(json!({ "team": true })),
    )
    .await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    // Deleting the starting view clears it.
    let (st, _) = req(
        &h,
        w.lead,
        Method::DELETE,
        &format!("/api/sales/views/{id2}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    assert!(list(&h, w.rep_b, "people").await["team_start_id"].is_null());
    // Thirty team views too, separately.
    for i in 0..29 {
        assert_eq!(
            make(&h, w.lead, &format!("T{i}"), true).await.0,
            StatusCode::CREATED
        );
    }
    let (st, b) = make(&h, w.lead, "T last", true).await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("too_many_views")),
        "{b}"
    );
    assert_eq!(b["message"], "The team already has 30 views here.");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn nobody_reads_or_changes_someone_elses_personal_view(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let (_, v) = make(&h, w.rep_a, "Private", false).await;
    let id = v["id"].as_str().unwrap();
    for (m, body) in [
        (Method::PATCH, Some(json!({ "name": "Mine now" }))),
        (Method::DELETE, None),
    ] {
        for who in [w.rep_b, w.lead] {
            let (st, _) = req(
                &h,
                who,
                m.clone(),
                &format!("/api/sales/views/{id}"),
                body.clone(),
            )
            .await;
            assert_eq!(st, StatusCode::NOT_FOUND, "{m}");
        }
    }
    let (st, _) = req(
        &h,
        w.rep_b,
        Method::PUT,
        "/api/sales/views/last",
        Some(json!({ "table": "people", "view_id": id })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // Someone with no sales use at all: not found.
    let (st, _) = req(
        &h,
        w.artist,
        Method::GET,
        "/api/sales/views?table=people",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, b) = req(
        &h,
        w.rep_a,
        Method::GET,
        "/api/sales/views?table=projects",
        None,
    )
    .await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_view"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_view_last_used_is_remembered_and_a_deleted_one_reads_as_none(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let (_, v) = make(&h, w.rep_a, "Mine", false).await;
    let (_, t) = make(&h, w.lead, "Team", true).await;
    let (id, tid) = (v["id"].as_str().unwrap(), t["id"].as_str().unwrap());
    let put = |who: UserId, table: &str, view: Value| {
        let h = &h;
        let body = json!({ "table": table, "view_id": view });
        async move {
            req(h, who, Method::PUT, "/api/sales/views/last", Some(body))
                .await
                .0
        }
    };
    assert_eq!(
        put(w.rep_a, "people", json!(id)).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(list(&h, w.rep_a, "people").await["last_view_id"], id);
    // Only this person's: rep B has none.
    assert!(list(&h, w.rep_b, "people").await["last_view_id"].is_null());
    // A team view; null is the built-in view.
    assert_eq!(
        put(w.rep_a, "people", json!(tid)).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(list(&h, w.rep_a, "people").await["last_view_id"], tid);
    assert_eq!(
        put(w.rep_a, "people", Value::Null).await,
        StatusCode::NO_CONTENT
    );
    assert!(list(&h, w.rep_a, "people").await["last_view_id"].is_null());
    // The view must be of that table.
    assert_eq!(
        put(w.rep_a, "companies", json!(id)).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        put(w.rep_a, "nowhere", Value::Null).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    // A deleted one reads as none.
    put(w.rep_a, "people", json!(id)).await;
    req(
        &h,
        w.rep_a,
        Method::DELETE,
        &format!("/api/sales/views/{id}"),
        None,
    )
    .await;
    assert!(list(&h, w.rep_a, "people").await["last_view_id"].is_null());
}

/// The owner's rule C (23 Dec 2026): Today's Why now column became Status. A view saved with it
/// opens with Status in its place, its width kept, and nothing said to be dropped.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_today_view_with_why_now_opens_with_status(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let stored = json!({
        "columns": [{ "id": "name" }, { "id": "company" }, { "id": "why_now", "width": 260 }, { "id": "last_note" }],
        "sort": null,
        "filters": ["tries:gte:1"]
    });
    sqlx::query(
        "insert into app.sales_views (studio_id, owner_id, table_name, name, view) values ($1, $2, 'today', 'Old', $3)",
    )
    .bind(w.studio.as_uuid())
    .bind(w.rep_a.as_uuid())
    .bind(&stored)
    .execute(&h.db.admin)
    .await
    .unwrap();
    let l = list(&h, w.rep_a, "today").await;
    let v = &l["views"][0];
    let cols: Vec<&str> = v["view"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(cols, ["name", "company", "status", "last_note"], "{v}");
    assert_eq!(v["view"]["columns"][2]["width"], 260);
    assert!(v["dropped"].as_array().unwrap().is_empty(), "{v}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_view_naming_what_is_gone_opens_cleaned_and_says_so(pool: PgPool) {
    // Review focus 5: a column that no longer exists, a status that was deleted, a rep who left.
    let (h, w) = setup(pool).await;
    let gone_rep = Uuid::now_v7();
    let stored = json!({
        "columns": [{ "id": "name" }, { "id": "gone_column" }, { "id": "owner" }, { "id": "status" }],
        "sort": "gone_column:desc",
        "filters": [
            "status:any_of:CB,DELETED_STATUS",
            "status:any_of:DELETED_STATUS",
            format!("owner:any_of:{gone_rep},_none"),
            "gone_column:contains:x",
            "tries:gte:many",
            "country:any_of:IN"
        ]
    });
    for (owner, name) in [(Some(w.lead), "Lead's"), (Some(w.rep_a), "Rep's")] {
        sqlx::query(
            "insert into app.sales_views (studio_id, owner_id, table_name, name, view) values ($1, $2, 'people', $3, $4)",
        )
        .bind(w.studio.as_uuid())
        .bind(owner.map(|o| o.as_uuid()))
        .bind(name)
        .bind(&stored)
        .execute(&h.db.admin)
        .await
        .unwrap();
    }
    let l = list(&h, w.lead, "people").await;
    let v = &l["views"][0];
    let cols: Vec<&str> = v["view"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        cols,
        ["name", "owner", "status"],
        "the unknown column is dropped: {v}"
    );
    assert!(v["view"]["sort"].is_null());
    let filters: Vec<&str> = v["view"]["filters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    assert_eq!(
        filters,
        [
            "status:any_of:CB",
            "owner:any_of:_none",
            "country:any_of:IN"
        ],
        "{v}"
    );
    let dropped = v["dropped"].as_array().unwrap();
    let has = |kind: &str, reason: &str| {
        dropped
            .iter()
            .any(|d| d["kind"] == kind && d["reason"] == reason)
    };
    assert!(
        has("column", "unknown_column") && has("sort", "unknown_column"),
        "{dropped:?}"
    );
    assert!(
        has("filter", "unknown_value")
            && has("filter", "unknown_column")
            && has("filter", "invalid"),
        "{dropped:?}"
    );
    // A rep opening a view with Owner in it loses that column, and the filter on it.
    let l = list(&h, w.rep_a, "people").await;
    let v = &l["views"][0];
    let cols: Vec<&str> = v["view"]["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(cols, ["name", "status"], "{v}");
    assert!(
        v["dropped"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["reason"] == "not_allowed")
    );
    // A read never rewrites the stored view.
    let after: Value =
        sqlx::query_scalar("select view from app.sales_views where name = 'Lead''s'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(after, stored);
    // A rep removed from sales is dropped from a filter the same way.
    let (st, _) = req(
        &h,
        w.lead,
        Method::GET,
        "/api/sales/people?f=owner:any_of:_none",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
}
