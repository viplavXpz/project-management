//! CRM feedback, 14 Dec: the next action rides on the follow-up (what to do, what we wait for).
//! A status change keeps it by default; a closed status removes it by default.

use axum::http::{Method, StatusCode};
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::people::{person_of, send, setup};
use crate::common::*;

/// Give `p` a next action straight in the database: Email, due long ago (so Today lists it as
/// due whatever the clock), waiting for a reply.
async fn with_next_action(h: &Harness, p: SalesPersonId) {
    sqlx::query(
        "update app.sales_people set status = 'CB', follow_up_on = date '2020-01-06', \
         follow_up_action = 'email', waiting_for = 'A reply to my email' where id = $1",
    )
    .bind(p.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
}

/// (follow_up_on, follow_up_action, waiting_for)
async fn next_of(
    h: &Harness,
    p: SalesPersonId,
) -> (Option<String>, Option<String>, Option<String>) {
    sqlx::query_as(
        "select follow_up_on::text, follow_up_action, waiting_for from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

async fn status(h: &Harness, who: UserId, p: SalesPersonId, body: Value) -> (StatusCode, Value) {
    send(
        h,
        who,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        Some(body),
    )
    .await
}

fn in_today(body: &Value, p: SalesPersonId) -> bool {
    body["sections"].as_array().unwrap().iter().any(|s| {
        s["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["person_id"] == json!(p))
    })
}

const KEPT: (Option<&str>, Option<&str>, Option<&str>) = (
    Some("2020-01-06"),
    Some("email"),
    Some("A reply to my email"),
);

fn owned(
    t: &(Option<String>, Option<String>, Option<String>),
) -> (Option<&str>, Option<&str>, Option<&str>) {
    (t.0.as_deref(), t.1.as_deref(), t.2.as_deref())
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_status_without_follow_up_keeps_a_due_next_action_on_today(pool: PgPool) {
    // Review focus 4.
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
    with_next_action(&h, p).await;
    let (st, b) = status(&h, w.rep_a, p, json!({ "code": "DC" })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(owned(&next_of(&h, p).await), KEPT);
    let (st, today) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    assert_eq!(st, StatusCode::OK);
    assert!(in_today(&today, p), "{today}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_status_menu_can_remove_the_next_action(pool: PgPool) {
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
    with_next_action(&h, p).await;
    let (st, b) = status(
        &h,
        w.rep_a,
        p,
        json!({ "code": "DC", "keep_next_action": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(next_of(&h, p).await, (None, None, None));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_closed_status_removes_the_next_action_unless_kept(pool: PgPool) {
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
    with_next_action(&h, p).await;
    let (st, b) = status(&h, w.rep_a, p, json!({ "code": "IRRELEVANT" })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(next_of(&h, p).await, (None, None, None));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn waiting_for_too_long_is_422_and_nothing_changes(pool: PgPool) {
    // Review focus 5.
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
    with_next_action(&h, p).await;
    let (st, b) = status(
        &h,
        w.rep_a,
        p,
        json!({ "code": "CB", "follow_up_on": "2030-01-07", "waiting_for": "x".repeat(201) }),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(b["error"], "waiting_for_too_long");
    assert_eq!(owned(&next_of(&h, p).await), KEPT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_follow_up_status_saves_the_action_and_what_we_wait_for(pool: PgPool) {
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
    let (st, b) = status(
        &h,
        w.rep_a,
        p,
        json!({ "code": "CB", "follow_up_on": "2030-01-07", "follow_up_action": "whatsapp",
                "waiting_for": "Brief or references" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        next_of(&h, p).await,
        (
            Some("2030-01-07".into()),
            Some("whatsapp".into()),
            Some("Brief or references".into())
        )
    );
    // Without an action: a call.
    status(
        &h,
        w.rep_a,
        p,
        json!({ "code": "CB", "follow_up_on": "2030-01-08" }),
    )
    .await;
    assert_eq!(next_of(&h, p).await.1.as_deref(), Some("call"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_connected_wrap_up_saves_the_action_and_what_we_wait_for(pool: PgPool) {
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
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        Some(json!({ "source": "phone", "connected": true,
            "status": { "code": "CB", "follow_up_on": "2030-01-07", "follow_up_action": "email",
                        "waiting_for": "Costing approval or PO" } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        next_of(&h, p).await,
        (
            Some("2030-01-07".into()),
            Some("email".into()),
            Some("Costing approval or PO".into())
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bulk_close_clears_next_actions_and_a_bulk_status_keeps_them(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let a = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876501234",
    )
    .await;
    let b = person_of(
        &h,
        &w,
        w.rep_a,
        "Greenfield",
        "Bina Shah",
        "UNKNOWN",
        "+919876501235",
    )
    .await;
    with_next_action(&h, a).await;
    with_next_action(&h, b).await;
    sqlx::query("update app.sales_people set status = 'FP' where id = $1")
        .bind(a.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let to_fok = json!({ "ids": [a], "change": { "kind": "status", "code": "FOK" } });
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people/bulk",
        Some(to_fok.clone()),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(owned(&next_of(&h, a).await), KEPT);
    // From Call back it is given up, and the next action goes (the owner, 29 Dec).
    with_next_action(&h, a).await;
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people/bulk",
        Some(to_fok),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(next_of(&h, a).await, (None, None, None));
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people/bulk",
        Some(json!({ "ids": [b], "change": { "kind": "status", "code": "IRRELEVANT" } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(next_of(&h, b).await, (None, None, None));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_waiting_for_list_has_its_defaults_and_can_be_edited(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let (st, b) = send(&h, w.rep_a, Method::GET, "/api/sales/statuses", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        b["waiting_for"],
        json!([
            "A reply to my email",
            "Meeting date confirmation",
            "Brief or references",
            "Costing approval or PO",
            "Files or documents"
        ])
    );
    let (st, mut s) = send(&h, w.lead, Method::GET, "/api/sales/settings/lead", None).await;
    assert_eq!(st, StatusCode::OK, "{s}");
    s["waiting_for"] = json!(["Signed NDA", "A reply to my email"]);
    let (st, saved) = send(&h, w.lead, Method::PUT, "/api/sales/settings/lead", Some(s)).await;
    assert_eq!(st, StatusCode::OK, "{saved}");
    assert_eq!(
        saved["waiting_for"],
        json!(["Signed NDA", "A reply to my email"])
    );
    let (_, b) = send(&h, w.rep_a, Method::GET, "/api/sales/statuses", None).await;
    assert_eq!(
        b["waiting_for"],
        json!(["Signed NDA", "A reply to my email"])
    );
}

// ---- Task 6: Set next action on its own, a new lead's next action, Today and the table ----

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn set_next_action_changes_only_the_follow_up_and_writes_one_entry(pool: PgPool) {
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
    let (_, before) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    let activity = before["last_activity_at"].clone();
    let (st, after) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/people/{p}"),
        Some(
            json!({ "updated_at": before["updated_at"], "follow_up_on": "2030-01-10",
                     "follow_up_action": "email", "waiting_for": "A reply to my email" }),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{after}");
    assert_eq!(after["status"], "UNKNOWN");
    assert_eq!(after["follow_up_action"], "email");
    assert_eq!(after["waiting_for"], "A reply to my email");
    assert_eq!(after["last_activity_at"], activity);
    let (_, page) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}/timeline"),
        None,
    )
    .await;
    let first = &page["items"][0];
    assert_eq!(first["kind"], "next_action");
    assert_eq!(
        first["summary"],
        "Next action: Email on Thu 10 Jan · waiting for a reply to my email"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_closed_lead_cannot_get_a_next_action(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "IRRELEVANT",
        "+919876501234",
    )
    .await;
    sqlx::query("update app.sales_people set lane = 'closed' where id = $1")
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (_, before) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/people/{p}"),
        Some(
            json!({ "updated_at": before["updated_at"], "follow_up_on": "2030-01-10",
                     "follow_up_action": "call" }),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(b["error"], "lead_closed");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_lead_can_start_with_a_next_action(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(
            json!({ "name": "Kiran Mehta", "company_name": "Northwind", "phones": [],
                     "next_action": { "on": "2030-01-10", "action": "email",
                                      "waiting_for": "A reply to my email" } }),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let id = b["id"].as_str().unwrap();
    let (_, p) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{id}"),
        None,
    )
    .await;
    assert_eq!(
        (
            p["follow_up_on"].clone(),
            p["follow_up_action"].clone(),
            p["waiting_for"].clone()
        ),
        (
            json!("2030-01-10"),
            json!("email"),
            json!("A reply to my email")
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_due_email_action_is_listed_on_today_with_its_action(pool: PgPool) {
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
    with_next_action(&h, p).await;
    let (_, today) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    let item = today["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["items"].as_array().unwrap().iter())
        .find(|i| i["person_id"] == json!(p))
        .expect("on Today")
        .clone();
    assert_eq!(item["follow_up_action"], "email");
    assert_eq!(item["waiting_for"], "A reply to my email");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_people_list_carries_the_next_action_and_filters_by_waiting_for(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let a = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876501234",
    )
    .await;
    person_of(
        &h,
        &w,
        w.rep_a,
        "Greenfield",
        "Bina Shah",
        "UNKNOWN",
        "+919876501235",
    )
    .await;
    with_next_action(&h, a).await;
    let f = urlencoding("waiting_for:contains:reply");
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people?f={f}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let items = b["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{b}");
    assert_eq!(items[0]["follow_up_action"], "email");
}

fn urlencoding(s: &str) -> String {
    s.bytes()
        .map(|c| match c {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (c as char).to_string(),
            _ => format!("%{c:02X}"),
        })
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn clearing_the_date_in_bulk_clears_the_next_action(pool: PgPool) {
    // Review finding 6: a cleared follow-up leaves no action or waiting-for behind.
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "NC",
        "+919876501234",
    )
    .await;
    with_next_action(&h, p).await;
    // NC needs no follow-up, so its date can be cleared.
    sqlx::query("update app.sales_people set status = 'NC' where id = $1")
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people/bulk",
        Some(json!({ "ids": [p], "change": { "kind": "follow_up", "follow_up_on": null, "follow_up_time": null } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(next_of(&h, p).await, (None, None, None));
}
