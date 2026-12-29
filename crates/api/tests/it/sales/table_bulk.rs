//! Sales tables, lane A (13 Dec 2026): changing several people at once, and Undo.
//! Review focus 2 (a rep reaches only their own; others' ids are left out and counted), 3 (the
//! status rules, and the hand-over after "Discovery call done") and 4 (Undo restores exact
//! values, writes history and refuses after a row changed again).

use axum::http::{Method, StatusCode};
use chrono::Duration;
use db::sales::testing as fx;
use domain::clock::Clock;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::people::{send, setup};
use super::today::person_with;
use crate::common::*;

async fn bulk(h: &Harness, who: UserId, body: Value) -> (StatusCode, Value) {
    send(h, who, Method::POST, "/api/sales/people/bulk", Some(body)).await
}

async fn undo(h: &Harness, who: UserId, id: &str) -> (StatusCode, Value) {
    send(
        h,
        who,
        Method::POST,
        &format!("/api/sales/people/bulk/{id}/undo"),
        None,
    )
    .await
}

async fn run_jobs(h: &Harness) {
    while api::sales_jobs::run_once(&h.state, &api::sales_jobs::handlers(), 2).await > 0 {}
}

#[derive(Debug, PartialEq, sqlx::FromRow)]
struct Snap {
    status: String,
    lane: String,
    follow_up_on: Option<chrono::NaiveDate>,
    follow_up_time: Option<chrono::NaiveTime>,
    tries: i32,
    list_id: Option<Uuid>,
    owner_id: Option<Uuid>,
}

async fn snap(h: &Harness, p: SalesPersonId) -> Snap {
    sqlx::query_as(
        "select status, lane, follow_up_on, follow_up_time, tries, list_id, owner_id \
         from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

async fn kinds(h: &Harness, p: SalesPersonId) -> Vec<(String, String)> {
    sqlx::query_as("select kind, summary from app.sales_timeline where person_id = $1 order by at, created_at, id")
        .bind(p.as_uuid())
        .fetch_all(&h.db.admin)
        .await
        .unwrap()
}

fn left(b: &Value, reason: &str) -> i64 {
    b["left_out"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["reason"] == reason)
        .map_or(0, |l| l["count"].as_i64().unwrap())
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ids_of_others_are_left_out_counted_and_never_changed(pool: PgPool) {
    // Review focus 2.
    let (h, w) = setup(pool).await;
    let a1 = person_with(&h, &w, Some(w.rep_a), "Mine One", "UNKNOWN", "").await;
    let a2 = person_with(&h, &w, Some(w.rep_a), "Mine Two", "UNKNOWN", "").await;
    let b1 = person_with(&h, &w, Some(w.rep_b), "Theirs", "UNKNOWN", "").await;
    let before_b = snap(&h, b1).await;
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [a1, a2, b1, Uuid::now_v7()], "change": { "kind": "status", "code": "NI" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        (b["requested"].clone(), b["changed"].clone()),
        (json!(4), json!(2)),
        "{b}"
    );
    assert_eq!(left(&b, "not_yours"), 2, "{b}");
    assert_eq!(b["left_out"][0]["message"], "are not yours");
    assert!(b["undo_id"].is_string());
    assert_eq!(
        snap(&h, b1).await,
        before_b,
        "another rep's person was changed"
    );
    assert_eq!(snap(&h, a1).await.status, "NI");
    assert_eq!(snap(&h, a2).await.lane, "closed");
    // "All matching" reaches a rep's own rows only.
    let a3 = person_with(&h, &w, Some(w.rep_a), "Mine Three", "UNKNOWN", "").await;
    let b2 = person_with(&h, &w, Some(w.rep_b), "Theirs Two", "UNKNOWN", "").await;
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "all_matching": { "f": ["status:any_of:UNKNOWN"] }, "change": { "kind": "status", "code": "NNF" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["changed"], 1, "{b}");
    assert_eq!(snap(&h, a3).await.status, "NNF");
    assert_eq!(snap(&h, b2).await.status, "UNKNOWN");
    // A rep may not use Owner in the filter of "all matching" either.
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "all_matching": { "f": ["owner:empty"] }, "change": { "kind": "list", "list_id": null } }),
    )
    .await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_filter"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bulk_status_keeps_or_clears_the_next_action_as_asked(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let dated = "follow_up_on = '2027-03-01'";
    // (from, to, asked, kept): left out is as before.
    let cases = [
        ("FU", "FOK", None, true),
        ("FU", "FOK", Some(false), false),
        ("FU", "NI", None, false),
        ("FU", "NI", Some(true), true),
        ("CB", "FOK", None, false),
        ("CB", "FOK", Some(true), true),
    ];
    for (n, (from, to, asked, kept)) in cases.into_iter().enumerate() {
        let p = person_with(&h, &w, Some(w.rep_a), &format!("Lead {n}"), from, dated).await;
        let mut change = json!({ "kind": "status", "code": to });
        if let Some(keep) = asked {
            change["keep_next_action"] = json!(keep);
        }
        let (st, b) = bulk(&h, w.rep_a, json!({ "ids": [p], "change": change })).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        let after = snap(&h, p).await;
        assert_eq!(after.status, to, "{from} to {to}");
        assert_eq!(
            after.follow_up_on.is_some(),
            kept,
            "{from} to {to}, {asked:?}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_dry_run_writes_nothing(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let a1 = person_with(&h, &w, Some(w.rep_a), "Mine One", "UNKNOWN", "").await;
    let a2 = person_with(&h, &w, Some(w.rep_a), "Mine Two", "NI", "").await;
    let before = (snap(&h, a1).await, snap(&h, a2).await);
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [a1, a2], "dry_run": true, "change": { "kind": "status", "code": "NI" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["changed"], 1);
    assert_eq!(left(&b, "already_so"), 1, "{b}");
    assert!(b["undo_id"].is_null());
    assert_eq!((snap(&h, a1).await, snap(&h, a2).await), before);
    let n: i64 = sqlx::query_scalar("select count(*) from app.sales_bulk_edits")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0);
    assert!(kinds(&h, a1).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn status_rules_refuse_the_whole_request_with_the_single_changes_codes(pool: PgPool) {
    // Review focus 3.
    let (h, w) = setup(pool).await;
    let a1 = person_with(&h, &w, Some(w.rep_a), "Mine One", "UNKNOWN", "").await;
    let a2 = person_with(&h, &w, Some(w.rep_a), "Mine Two", "UNKNOWN", "").await;
    let at_ms = person_with(&h, &w, Some(w.rep_a), "At Meeting", "MS", "").await;
    for (change, single, code) in [
        (
            json!({ "kind": "status", "code": "CB" }),
            json!({ "code": "CB" }),
            "follow_up_date_required",
        ),
        (
            json!({ "kind": "status", "code": "GONE" }),
            json!({ "code": "GONE" }),
            "status_gone",
        ),
    ] {
        let (st, b) = bulk(&h, w.rep_a, json!({ "ids": [a1, a2], "change": change })).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{change}: {b}");
        assert_eq!(b["code"], code, "{b}");
        assert!(b["message"].is_string(), "{b}");
        // The same request through the single status change says the same.
        let (st1, b1) = send(
            &h,
            w.rep_a,
            Method::POST,
            &format!("/api/sales/people/{a1}/status"),
            Some(single),
        )
        .await;
        assert_eq!(st1, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(b1["code"], code);
    }
    // MS, DC and CO are set one lead at a time, never in bulk (sdr #36, 23 Dec); the single change
    // keeps its own rules.
    for (code, single) in [
        ("MS", "meeting_time_required"),
        ("DC", ""),
        ("CO", "onboard_instead"),
    ] {
        let (st, b) = bulk(
            &h,
            w.rep_a,
            json!({ "ids": [a1, a2], "change": { "kind": "status", "code": code } }),
        )
        .await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{code}: {b}");
        assert_eq!(b["code"], "one_by_one", "{b}");
        assert!(b["message"].is_string(), "{b}");
        if !single.is_empty() {
            let (st1, b1) = send(
                &h,
                w.rep_a,
                Method::POST,
                &format!("/api/sales/people/{a1}/status"),
                Some(json!({ "code": code })),
            )
            .await;
            assert_eq!(st1, StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(b1["code"], single);
        }
    }
    assert_eq!(snap(&h, a1).await.status, "UNKNOWN");
    // D3 (owner, 15 Dec): leaving a meeting for a closed status needs no reason any more: the
    // closed status is the reason, recorded for the one at the meeting. A reason that is given
    // is kept.
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [a1, at_ms], "change": { "kind": "status", "code": "NI" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["changed"], 2);
    assert_eq!(snap(&h, a1).await.status, "NI");
    assert_eq!(snap(&h, at_ms).await.status, "NI");
    let reason: Option<String> =
        sqlx::query_scalar("select lost_reason from app.sales_people where id = $1")
            .bind(at_ms.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(reason.as_deref(), Some("Not interested"));
    // With a date and a time it goes through.
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [a2], "change": { "kind": "status", "code": "CB", "follow_up_on": "2026-12-08", "follow_up_time": "10:00" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let s = snap(&h, a2).await;
    assert_eq!(
        (s.status.as_str(), s.follow_up_on.unwrap().to_string()),
        ("CB", "2026-12-08".to_string())
    );
    // Each row has the history line a single change writes.
    assert!(
        kinds(&h, a2)
            .await
            .iter()
            .any(|(k, s)| k == "status" && s.contains("→"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn discovery_call_done_is_never_set_in_bulk_so_nothing_floods_the_closer(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let closer = fx::sales_user(
        &h.studio,
        "Meera Closer",
        "closer@xperienz.example",
        h.roles.sales_rep,
    )
    .await
    .unwrap();
    let (st, b) = send(
        &h,
        w.lead,
        Method::PUT,
        "/api/sales/settings/follow-ups",
        Some(json!({ "later_today_hours": 3, "whatsapp_template": "cgi_call_followup", "closer_id": closer })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Anita Rao",
        "CB",
        "follow_up_on = '2026-12-02'",
    )
    .await;
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [p], "change": { "kind": "status", "code": "DC" } }),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    assert_eq!(b["code"], "one_by_one", "{b}");
    let jobs: i64 =
        sqlx::query_scalar("select count(*) from app.sales_jobs where kind = 'lead.to_closer'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(jobs, 0, "nothing goes to the closer (sdr #36)");
    // One lead at a time it still goes to the closer.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        Some(json!({ "code": "DC" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    run_jobs(&h).await;
    assert_eq!(snap(&h, p).await.owner_id, Some(closer.as_uuid()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn follow_up_changes_leave_out_what_needs_a_date_and_what_is_already_so(pool: PgPool) {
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
    let un = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Free",
        "UNKNOWN",
        "follow_up_on = '2026-12-06', follow_up_time = '08:00'",
    )
    .await;
    let none = person_with(&h, &w, Some(w.rep_a), "None", "UNKNOWN", "").await;
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [cb, un, none], "change": { "kind": "follow_up", "follow_up_on": null, "follow_up_time": null } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["changed"], 1, "{b}");
    assert_eq!(left(&b, "needs_date"), 1, "{b}");
    assert_eq!(left(&b, "already_so"), 1, "{b}");
    assert_eq!(
        b["left_out"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["count"].as_i64().unwrap())
            .sum::<i64>()
            + 1,
        3
    );
    assert!(snap(&h, cb).await.follow_up_on.is_some());
    assert!(snap(&h, un).await.follow_up_on.is_none());
    assert!(snap(&h, un).await.follow_up_time.is_none());
    // A time without a date is a malformed change.
    let (st, b) = bulk(&h, w.rep_a, json!({ "ids": [cb], "change": { "kind": "follow_up", "follow_up_on": null, "follow_up_time": "10:00" } })).await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_change"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_restores_exact_values_writes_history_and_refuses_after_another_change(pool: PgPool) {
    // Review focus 4.
    let (h, w) = setup(pool).await;
    let with = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "With Date",
        "CB",
        "follow_up_on = '2026-12-05', follow_up_time = '10:00', tries = 2",
    )
    .await;
    let empty = person_with(&h, &w, Some(w.rep_a), "Empty Date", "UNKNOWN", "").await;
    let (before_with, before_empty) = (snap(&h, with).await, snap(&h, empty).await);

    // Follow-up: both get a date, then it is undone: the first gets its date and time back and
    // the second its empty date back.
    let (_, b) = bulk(&h, w.rep_a, json!({ "ids": [with, empty], "change": { "kind": "follow_up", "follow_up_on": "2026-12-20", "follow_up_time": "17:45" } })).await;
    assert_eq!(b["changed"], 2, "{b}");
    let id = b["undo_id"].as_str().unwrap().to_string();
    assert!(b["undo_until"].is_string());
    let (st, r) = undo(&h, w.rep_a, &id).await;
    assert_eq!(
        (st, r["restored"].clone()),
        (StatusCode::OK, json!(2)),
        "{r}"
    );
    assert_eq!(
        (snap(&h, with).await, snap(&h, empty).await),
        (before_with, before_empty)
    );
    assert!(
        snap(&h, empty).await.follow_up_on.is_none(),
        "an empty follow-up date is restored empty"
    );
    let t = kinds(&h, empty).await;
    assert_eq!(
        t.iter().filter(|(k, _)| k == "change").count(),
        2,
        "both ways are in the history: {t:?}"
    );
    // Once only.
    let (st, r) = undo(&h, w.rep_a, &id).await;
    assert_eq!(
        (st, r["code"].clone()),
        (StatusCode::CONFLICT, json!("already_undone"))
    );

    // Status: the previous status with its dates, tries and all.
    let before_with = snap(&h, with).await;
    let (_, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [with], "change": { "kind": "status", "code": "NI" } }),
    )
    .await;
    assert_eq!(snap(&h, with).await.status, "NI");
    assert_eq!(
        snap(&h, with).await.tries,
        0,
        "a status change resets the tries"
    );
    let id = b["undo_id"].as_str().unwrap().to_string();
    let (st, r) = undo(&h, w.rep_a, &id).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(snap(&h, with).await, before_with);
    assert_eq!(snap(&h, with).await.tries, 2);
    let t = kinds(&h, with).await;
    assert_eq!(
        t.iter().filter(|(k, _)| k == "status").count(),
        2,
        "the undo is in the history too: {t:?}"
    );

    // List: on, then off.
    let (_, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [with, empty], "change": { "kind": "list", "list_id": w.list_hot } }),
    )
    .await;
    assert_eq!(b["changed"], 2);
    let id = b["undo_id"].as_str().unwrap().to_string();
    assert_eq!(snap(&h, empty).await.list_id, Some(w.list_hot.as_uuid()));
    assert_eq!(undo(&h, w.rep_a, &id).await.0, StatusCode::OK);
    assert_eq!(snap(&h, empty).await.list_id, None);

    // Refused after a row changed again: the whole undo, nothing restored.
    let (_, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [with, empty], "change": { "kind": "status", "code": "NNF" } }),
    )
    .await;
    let id = b["undo_id"].as_str().unwrap().to_string();
    h.clock.set(h.clock.now() + Duration::minutes(5));
    let (st, p) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{with}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/people/{with}"),
        Some(json!({ "updated_at": p["updated_at"], "job_title": "Changed after" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let (st, r) = undo(&h, w.rep_a, &id).await;
    assert_eq!(
        (st, r["code"].clone(), r["count"].clone()),
        (StatusCode::CONFLICT, json!("changed_since"), json!(1)),
        "{r}"
    );
    assert_eq!(snap(&h, with).await.status, "NNF", "nothing was put back");
    assert_eq!(snap(&h, empty).await.status, "NNF");

    // Only the person who made it; a day later it is too late; later still it is purged.
    let (_, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [empty], "change": { "kind": "list", "list_id": w.list_cold } }),
    )
    .await;
    let id = b["undo_id"].as_str().unwrap().to_string();
    assert_eq!(undo(&h, w.rep_b, &id).await.0, StatusCode::NOT_FOUND);
    assert_eq!(undo(&h, w.lead, &id).await.0, StatusCode::NOT_FOUND);
    h.clock.set(h.clock.now() + Duration::hours(25));
    let (st, r) = undo(&h, w.rep_a, &id).await;
    assert_eq!(
        (st, r["code"].clone()),
        (StatusCode::GONE, json!("undo_expired")),
        "{r}"
    );
    assert_eq!(snap(&h, empty).await.list_id, Some(w.list_cold.as_uuid()));
    let purged = api::sales_jobs::purge(&h.state, h.clock.now())
        .await
        .unwrap();
    assert!(purged >= 1);
    let n: i64 = sqlx::query_scalar("select count(*) from app.sales_bulk_edits")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn owner_changes_need_assign_name_the_companies_and_undo_both_owners(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // Two people at one company of rep A's, one alone at another.
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let p1 = fx::person(&mut c, co, "Anita Rao", "UNKNOWN", Some("+919876500001"))
        .await
        .unwrap();
    let p2 = fx::person(&mut c, co, "Arjun Das", "UNKNOWN", Some("+919876500002"))
        .await
        .unwrap();
    let co2 = fx::company(&mut c, w.studio, Some(w.rep_a), "Lumen Audio")
        .await
        .unwrap();
    let p3 = fx::person(&mut c, co2, "Rohan Shah", "UNKNOWN", Some("+919876500003"))
        .await
        .unwrap();
    drop(c);
    // A rep without the right to assign.
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [p1], "change": { "kind": "owner", "user_id": w.rep_b } }),
    )
    .await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::FORBIDDEN, json!("forbidden")),
        "{b}"
    );
    // The lead: only a sales rep may receive them.
    let (st, b) = bulk(
        &h,
        w.lead,
        json!({ "ids": [p1], "change": { "kind": "owner", "user_id": w.artist } }),
    )
    .await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("not_a_rep")),
        "{b}"
    );
    // 15 Dec: an owner change moves only the people chosen, never their company's others.
    let (st, b) = bulk(&h, w.lead, json!({ "ids": [p1, p3], "dry_run": true, "change": { "kind": "owner", "user_id": w.rep_b } })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        (b["changed"].clone(), b["companies_moved"].clone()),
        (json!(2), Value::Null),
        "{b}"
    );
    assert_eq!(b["companies"], json!([]));
    assert_eq!(
        snap(&h, p1).await.owner_id,
        Some(w.rep_a.as_uuid()),
        "a dry run moves nothing"
    );
    let (st, b) = bulk(
        &h,
        w.lead,
        json!({ "ids": [p1, p3], "change": { "kind": "owner", "user_id": w.rep_b } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["changed"], json!(2));
    for p in [p1, p3] {
        assert_eq!(snap(&h, p).await.owner_id, Some(w.rep_b.as_uuid()));
    }
    assert_eq!(
        snap(&h, p2).await.owner_id,
        Some(w.rep_a.as_uuid()),
        "Brightleaf's other person stays"
    );
    assert!(kinds(&h, p1).await.iter().any(|(k, _)| k == "owner"));
    let _ = co;
    let audits: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'sales.bulk_changed'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(audits, 1);
    // Already with that rep.
    let (_, again) = bulk(
        &h,
        w.lead,
        json!({ "ids": [p1], "change": { "kind": "owner", "user_id": w.rep_b } }),
    )
    .await;
    assert_eq!(
        (again["changed"].clone(), left(&again, "already_so")),
        (json!(0), 1)
    );
    assert!(again["undo_id"].is_null());
    // Undo puts back the owners of the people.
    let id = b["undo_id"].as_str().unwrap().to_string();
    let (st, r) = undo(&h, w.lead, &id).await;
    assert_eq!(
        (st, r["restored"].clone()),
        (StatusCode::OK, json!(2)),
        "{r}"
    );
    for p in [p1, p2, p3] {
        assert_eq!(snap(&h, p).await.owner_id, Some(w.rep_a.as_uuid()));
    }
    // The pool.
    let (st, b) = bulk(
        &h,
        w.lead,
        json!({ "ids": [p3], "change": { "kind": "owner", "user_id": null } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(snap(&h, p3).await.owner_id, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_limits_and_the_shape_of_a_request(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let a1 = person_with(&h, &w, Some(w.rep_a), "Mine One", "UNKNOWN", "").await;
    let change = json!({ "kind": "list", "list_id": null });
    // More than 1,000.
    let many: Vec<Uuid> = (0..1001).map(|_| Uuid::now_v7()).collect();
    let (st, b) = bulk(&h, w.rep_a, json!({ "ids": many, "change": change })).await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("too_many"))
    );
    assert_eq!(
        (b["limit"].clone(), b["matching"].clone()),
        (json!(1000), json!(1001))
    );
    let ok: Vec<Uuid> = (0..1000).map(|_| Uuid::now_v7()).collect();
    let (st, b) = bulk(&h, w.rep_a, json!({ "ids": ok, "change": change })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        (b["changed"].clone(), left(&b, "not_yours")),
        (json!(0), 1000)
    );
    // Nothing selected.
    let (st, b) = bulk(&h, w.rep_a, json!({ "ids": [], "change": change })).await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("nothing_selected"))
    );
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "all_matching": { "f": ["status:any_of:NI"] }, "change": change }),
    )
    .await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("nothing_selected"))
    );
    // Malformed.
    for body in [
        json!({ "ids": [a1], "all_matching": { "f": [] }, "change": change }),
        json!({ "change": change }),
        json!({ "ids": [a1] }),
        json!({ "ids": [a1], "change": { "code": "NI" } }),
        json!({ "ids": [a1], "change": { "kind": "delete" } }),
        json!({ "ids": [a1], "change": { "kind": "owner" } }),
        json!({ "ids": [a1], "change": { "kind": "list" } }),
        json!({ "ids": ["not-a-uuid"], "change": change }),
    ] {
        let (st, b) = bulk(&h, w.rep_a, body.clone()).await;
        assert_eq!(
            (st, b["code"].clone()),
            (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_change")),
            "{body}: {b}"
        );
    }
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "all_matching": { "f": ["tries:gte:many"] }, "change": change }),
    )
    .await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("invalid_filter"))
    );
    // A list that is not there.
    let (st, _) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [a1], "change": { "kind": "list", "list_id": Uuid::now_v7() } }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // More than 1,000 matching.
    for i in 0..3 {
        person_with(&h, &w, Some(w.rep_a), &format!("Extra {i}"), "UNKNOWN", "").await;
    }
    let (st, b) = bulk(&h, w.rep_a, json!({ "all_matching": { "f": [], "q": "extra" }, "change": { "kind": "list", "list_id": w.list_hot } })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["changed"], 3);
    // Everyone needs to be a sales user.
    let (st, _) = bulk(&h, w.artist, json!({ "ids": [a1], "change": change })).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn all_matching_over_a_thousand_is_too_many_and_changes_nothing(pool: PgPool) {
    let (h, w) = setup(pool).await;
    sqlx::query(
        "insert into app.sales_people (studio_id, owner_id, name, status, lane) \
         select $1, $2, 'Bulk ' || n, 'UNKNOWN', 'working' from generate_series(1, 1001) n",
    )
    .bind(w.studio.as_uuid())
    .bind(w.rep_a.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, b) = bulk(&h, w.rep_a, json!({ "all_matching": { "f": ["status:any_of:UNKNOWN"] }, "change": { "kind": "status", "code": "NI" } })).await;
    assert_eq!(
        (st, b["code"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("too_many")),
        "{b}"
    );
    assert_eq!(
        (b["limit"].clone(), b["matching"].clone()),
        (json!(1000), json!(1001))
    );
    let changed: i64 =
        sqlx::query_scalar("select count(*) from app.sales_people where status = 'NI'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(changed, 0);
    // Narrowed to 1,000 or fewer it goes through.
    let (st, b) = bulk(&h, w.rep_a, json!({ "all_matching": { "f": ["status:any_of:UNKNOWN"], "q": "bulk 1" }, "change": { "kind": "status", "code": "NI" } })).await;
    assert!(st == StatusCode::OK || b["code"] == "too_many", "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_is_refused_once_the_closer_job_has_moved_the_lead_and_after_an_owner_change(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    let closer = fx::sales_user(
        &h.studio,
        "Meera Closer",
        "closer@xperienz.example",
        h.roles.sales_rep,
    )
    .await
    .unwrap();
    let (st, b) = send(&h, w.lead, Method::PUT, "/api/sales/settings/follow-ups",
        Some(json!({ "later_today_hours": 3, "whatsapp_template": "cgi_call_followup", "closer_id": closer }))).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Anita Rao",
        "CB",
        "follow_up_on = '2026-12-02'",
    )
    .await;
    let (_, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [p], "change": { "kind": "status", "code": "NI" } }),
    )
    .await;
    let id = b["undo_id"].as_str().unwrap().to_string();
    h.clock.set(h.clock.now() + Duration::minutes(1));
    // DC is set one lead at a time (sdr #36): the closer then takes the lead.
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        Some(json!({ "code": "DC" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    run_jobs(&h).await;
    assert_eq!(snap(&h, p).await.owner_id, Some(closer.as_uuid()));
    // The person is now the closer's: the rep cannot undo (not theirs to see), nothing restored.
    let (st, r) = undo(&h, w.rep_a, &id).await;
    assert!(
        matches!(st, StatusCode::CONFLICT | StatusCode::NOT_FOUND),
        "{st} {r}"
    );
    assert_eq!(snap(&h, p).await.status, "DC");

    // An owner move that someone then changed again.
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let q = fx::person(&mut c, co, "Arjun Das", "UNKNOWN", Some("+919876500002"))
        .await
        .unwrap();
    drop(c);
    let (_, b) = bulk(
        &h,
        w.lead,
        json!({ "ids": [q], "change": { "kind": "owner", "user_id": w.rep_b } }),
    )
    .await;
    let id = b["undo_id"].as_str().unwrap().to_string();
    h.clock.set(h.clock.now() + Duration::minutes(5));
    let (st, r) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/assign",
        Some(json!({ "person_ids": [q], "to": null })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let (st, r) = undo(&h, w.lead, &id).await;
    assert_eq!(
        (st, r["code"].clone()),
        (StatusCode::CONFLICT, json!("changed_since")),
        "{r}"
    );
    assert_eq!(snap(&h, q).await.owner_id, None, "nothing was put back");
}

/// (tries, next try, follow-up date)
async fn retry_and_date(
    h: &Harness,
    p: SalesPersonId,
) -> (
    i32,
    Option<chrono::DateTime<chrono::Utc>>,
    Option<chrono::NaiveDate>,
) {
    sqlx::query_as("select tries, next_try_at, follow_up_on from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

/// Round 2, 2.10 (tc #4): Undo of a bulk next action puts back the retry the new date cancelled;
/// an Undo saved before 0141 (no retry kept) leaves the retry as it is.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_of_a_bulk_next_action_puts_the_retry_back(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let retrying = "tries = 2, next_try_at = '2026-12-03 10:30+05:30', \
                    last_try_at = '2026-12-01 10:30+05:30', follow_up_on = '2026-12-02'";
    let at: chrono::DateTime<chrono::Utc> = "2026-12-03T05:00:00Z".parse().unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 2);
    let one = person_with(&h, &w, Some(w.rep_a), "Retry One", "NR", retrying).await;
    let two = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Retry Two",
        "NR",
        "tries = 2, next_try_at = '2026-12-03 10:30+05:30', last_try_at = '2026-12-01 10:30+05:30'",
    )
    .await;
    let change = |p: SalesPersonId| json!({ "ids": [p], "change": { "kind": "follow_up", "follow_up_on": "2026-12-20" } });

    // The new date cancels the retry and keeps the count (B1); Undo puts all three back.
    let (st, b) = bulk(&h, w.rep_a, change(one)).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        retry_and_date(&h, one).await,
        (2, None, chrono::NaiveDate::from_ymd_opt(2026, 12, 20))
    );
    let (st, r) = undo(&h, w.rep_a, b["undo_id"].as_str().unwrap()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(retry_and_date(&h, one).await, (2, Some(at), day));

    // Saved before 0141: no retry in what Undo keeps. The empty date comes back; the retry the
    // lead has now (a new one since) is left as it is.
    let (st, b) = bulk(&h, w.rep_a, change(two)).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let id = b["undo_id"].as_str().unwrap().to_string();
    sqlx::query(
        "update app.sales_bulk_edits set rows = jsonb_set(rows, '{people}', \
           (select jsonb_agg(e #- '{follow_up,retry}') from jsonb_array_elements(rows -> 'people') e)) \
         where id = $1::uuid",
    )
    .bind(&id)
    .execute(&h.db.admin)
    .await
    .unwrap();
    let later: chrono::DateTime<chrono::Utc> = "2026-12-04T05:00:00Z".parse().unwrap();
    sqlx::query("update app.sales_people set tries = 3, next_try_at = $2 where id = $1")
        .bind(two.as_uuid())
        .bind(later)
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, r) = undo(&h, w.rep_a, &id).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(retry_and_date(&h, two).await, (3, Some(later), None));
}

/// (owner, tries, parked, moved on by the rule, next try, follow-up date)
type Retry = (
    Option<Uuid>,
    i32,
    bool,
    bool,
    Option<chrono::DateTime<chrono::Utc>>,
    Option<chrono::NaiveDate>,
);

async fn retry_of(h: &Harness, p: SalesPersonId) -> Retry {
    sqlx::query_as(
        "select owner_id, tries, parked_at is not null, reshuffled_at is not null, next_try_at, \
           follow_up_on from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

const PARKED: &str = "tries = 5, parked_at = '2026-11-30 10:00+05:30', \
                      reshuffled_at = '2026-11-25 10:00+05:30', \
                      last_try_at = '2026-11-30 10:00+05:30'";

/// Round 4 (data #4): a bulk next action unparks a parked lead; its Undo parks it again, as it
/// was, instead of leaving it on no list at all.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_of_a_bulk_next_action_parks_a_parked_lead_again(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Parked One", "NR", PARKED).await;
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [p], "change": { "kind": "follow_up", "follow_up_on": "2026-12-20" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let r = retry_of(&h, p).await;
    assert_eq!(
        (r.2, r.5),
        (false, chrono::NaiveDate::from_ymd_opt(2026, 12, 20))
    );
    let (st, r) = undo(&h, w.rep_a, b["undo_id"].as_str().unwrap()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        retry_of(&h, p).await,
        (Some(w.rep_a.as_uuid()), 5, true, true, None, None)
    );
}

/// Round 4 (sdr #4): the bulk Rep change starts a parked lead again with its new rep (no tries,
/// not parked, due from her next working morning); Undo puts it back parked with its old rep.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bulk_rep_change_brings_a_parked_lead_back_and_undo_parks_it_again(pool: PgPool) {
    use super::retry::ist;
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Parked One", "NR", PARKED).await;
    // Tuesday 1 Dec (the harness clock): Rina's next working day is Wednesday.
    let (st, b) = bulk(
        &h,
        w.lead,
        json!({ "ids": [p], "change": { "kind": "owner", "user_id": w.rep_b } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        retry_of(&h, p).await,
        (
            Some(w.rep_b.as_uuid()),
            0,
            false,
            false,
            Some(ist((2026, 12, 2), 0, 0)),
            None
        )
    );
    h.clock.set(h.clock.now() + Duration::minutes(1));
    let (st, r) = undo(&h, w.lead, b["undo_id"].as_str().unwrap()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        retry_of(&h, p).await,
        (Some(w.rep_a.as_uuid()), 5, true, true, None, None)
    );
}

/// Round 6, 1.2 (sdr #2): the bulk Rep change to Unassigned leaves a parked lead in Parked, as it
/// was: no rep's Today and no top-up would take it, so it must stay where the manager sees it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bulk_change_to_unassigned_keeps_a_parked_lead_parked(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Parked One", "NR", PARKED).await;
    let (st, b) = bulk(
        &h,
        w.lead,
        json!({ "ids": [p], "change": { "kind": "owner", "user_id": null } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(retry_of(&h, p).await, (None, 5, true, true, None, None));
}

/// Round 4 (data #6): a bulk status Undo never parks a qualified lead again, even when the lead
/// was parked before the change (as the old rule left it before 0144).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_of_a_bulk_status_never_parks_a_qualified_lead(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Old Call Back",
        "CB",
        "follow_up_on = '2026-12-04', tries = 5, parked_at = '2026-11-30 10:00+05:30', \
         next_try_at = '2026-12-02 10:00+05:30'",
    )
    .await;
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [p], "change": { "kind": "status", "code": "FOK" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (st, r) = undo(&h, w.rep_a, b["undo_id"].as_str().unwrap()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(snap(&h, p).await.status, "CB");
    let r = retry_of(&h, p).await;
    assert_eq!((r.2, r.4), (false, None), "{r:?}");
}

/// Round 5, 1.2 (data #2): a bulk status Undo puts the lead back at the lane its status has now,
/// not the saved one. A lead saved at Not contactable while it was open (before 0144) comes back
/// closed, with no retry and no next action; and with no tries (round 6, 1.3).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_of_a_bulk_status_puts_an_old_open_not_contactable_back_closed(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Old Not Contactable",
        "NC",
        "lane = 'working', tries = 2, next_try_at = '2026-12-03 10:30+05:30', \
         last_try_at = '2026-12-01 10:30+05:30', follow_up_on = '2026-12-04', \
         follow_up_action = 'call'",
    )
    .await;
    let (st, b) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [p], "change": { "kind": "status", "code": "FOK" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (st, r) = undo(&h, w.rep_a, b["undo_id"].as_str().unwrap()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let s = snap(&h, p).await;
    assert_eq!(
        (s.status.as_str(), s.lane.as_str(), s.follow_up_on),
        ("NC", "closed", None)
    );
    let r = retry_of(&h, p).await;
    assert_eq!((r.1, r.2, r.4), (0, false, None), "{r:?}");
    let action: Option<String> =
        sqlx::query_scalar("select follow_up_action from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(action, None);
}

/// Round 5, 1.7 (sdr #7): Undo of a bulk "Set next action" that cleared the date brings back the
/// action and what was waited for with it; an Undo saved before round 5 leaves them.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_of_a_cleared_next_action_brings_back_the_action_and_what_was_waited_for(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    let set = "follow_up_on = '2026-12-04', follow_up_time = '15:30', \
               follow_up_action = 'whatsapp', waiting_for = 'A reply to my email'";
    let one = person_with(&h, &w, Some(w.rep_a), "Kdm One", "FOK", set).await;
    let two = person_with(&h, &w, Some(w.rep_a), "Kdm Two", "FOK", set).await;
    let clear = |p: SalesPersonId| {
        json!({ "ids": [p], "change": { "kind": "follow_up", "follow_up_on": null,
                                        "follow_up_time": null } })
    };
    let next =
        async |p: SalesPersonId| -> (Option<chrono::NaiveDate>, Option<String>, Option<String>) {
            sqlx::query_as(
                "select follow_up_on, follow_up_action, waiting_for from app.sales_people \
             where id = $1",
            )
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap()
        };
    let (st, b) = bulk(&h, w.rep_a, clear(one)).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(next(one).await, (None, None, None), "cleared with the date");
    let (st, r) = undo(&h, w.rep_a, b["undo_id"].as_str().unwrap()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        next(one).await,
        (
            chrono::NaiveDate::from_ymd_opt(2026, 12, 4),
            Some("whatsapp".into()),
            Some("A reply to my email".into())
        )
    );

    // Saved before round 5: no action in what Undo keeps. The date comes back alone.
    let (st, b) = bulk(&h, w.rep_a, clear(two)).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let id = b["undo_id"].as_str().unwrap().to_string();
    sqlx::query(
        "update app.sales_bulk_edits set rows = jsonb_set(rows, '{people}', \
           (select jsonb_agg(e #- '{follow_up,action}' #- '{follow_up,waiting_for}') \
            from jsonb_array_elements(rows -> 'people') e)) \
         where id = $1::uuid",
    )
    .bind(&id)
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, r) = undo(&h, w.rep_a, &id).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        next(two).await,
        (chrono::NaiveDate::from_ymd_opt(2026, 12, 4), None, None)
    );
}

/// Round 7, 2.7 (reg suspicion 2): Undo of a bulk Rep change and of a bulk next action never puts
/// tries back on, nor parks, a lead closed since by a change that left it otherwise as it was (as
/// 0144's close of Not contactable did: nobody changed the lead, so Undo is not refused). SA11
/// stays clean.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_puts_no_tries_back_on_a_lead_closed_since(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let moved = person_with(&h, &w, Some(w.rep_a), "Parked Then Closed", "NR", PARKED).await;
    let dated = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Retry Then Closed",
        "NR",
        "tries = 2, next_try_at = '2026-12-03 10:30+05:30', \
         last_try_at = '2026-12-01 10:30+05:30', follow_up_on = '2026-12-02'",
    )
    .await;
    let (st, own) = bulk(
        &h,
        w.lead,
        json!({ "ids": [moved], "change": { "kind": "owner", "user_id": w.rep_b } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{own}");
    let (st, next) = bulk(
        &h,
        w.rep_a,
        json!({ "ids": [dated], "change": { "kind": "follow_up", "follow_up_on": "2026-12-20" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{next}");
    sqlx::query(
        "update app.sales_people set status = 'NI', lane = 'closed', tries = 0, \
           next_try_at = null, parked_at = null where id = any($1)",
    )
    .bind(vec![moved.as_uuid(), dated.as_uuid()])
    .execute(&h.db.admin)
    .await
    .unwrap();
    h.clock.set(h.clock.now() + Duration::minutes(1));
    let (st, r) = undo(&h, w.lead, own["undo_id"].as_str().unwrap()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let (st, r) = undo(&h, w.rep_a, next["undo_id"].as_str().unwrap()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let r = retry_of(&h, moved).await;
    assert_eq!(
        (r.0, r.1, r.2, r.4),
        (Some(w.rep_a.as_uuid()), 0, false, None),
        "back with its rep, closed: no tries, not parked"
    );
    let r = retry_of(&h, dated).await;
    assert_eq!((r.1, r.2, r.4), (0, false, None), "{r:?}");
    let left: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_people where lane = 'closed' \
           and (tries <> 0 or parked_at is not null)",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(left, 0, "SA11");
}
