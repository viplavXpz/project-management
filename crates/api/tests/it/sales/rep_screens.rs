//! The sales redesign, Part 3 (the rep's screens): what the lead page, Today and the timeline
//! need from the server (R2 section B).

use axum::http::{Method, StatusCode};
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::people::{person_of, send, setup};
use super::retry::ist;
use crate::common::*;

const TUE: (i32, u32, u32) = (2026, 12, 8);

async fn get_person(h: &Harness, who: domain::ids::UserId, p: SalesPersonId) -> Value {
    let (st, b) = send(h, who, Method::GET, &format!("/api/sales/people/{p}"), None).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b
}

async fn wrap(h: &Harness, who: domain::ids::UserId, p: SalesPersonId, body: Value) -> Value {
    let (st, b) = send(
        h,
        who,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        Some(body),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_lead_page_has_the_last_note_the_try_limit_the_status_by_name_and_the_meeting(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    h.clock.set(ist(TUE, 10, 0));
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
    let b = get_person(&h, w.rep_a, p).await;
    assert!(b["last_note"].is_null(), "{b}");
    assert_eq!(b["status"], "UNKNOWN");
    // UX review 2.4: the shown code of "New lead" is NEW; its key stays UNKNOWN.
    assert_eq!(b["status_code"], "NEW");
    assert_eq!(b["status_label"], "New lead");
    // The studio's retry rule: five tries by default.
    assert_eq!(b["tries_max"], 5);
    assert!(b["meeting_id"].is_null());

    // A note is the last note.
    let (st, _) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/notes"),
        Some(json!({ "text": "Prefers mornings" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let b = get_person(&h, w.rep_a, p).await;
    assert_eq!(b["last_note"]["text"], "Prefers mornings", "{b}");
    assert_eq!(b["last_note"]["by"], "Ravi Rep");
    assert!(b["last_note"]["at"].is_string());

    // A wrap-up's remark, later, is the newer one; a wrap-up without one leaves it.
    h.clock.set(ist(TUE, 11, 0));
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": true, "remark": "Send the deck",
                "status": { "code": "CB", "follow_up_on": "2026-12-09" } }),
    )
    .await;
    h.clock.set(ist(TUE, 12, 0));
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    let b = get_person(&h, w.rep_a, p).await;
    assert_eq!(b["last_note"]["text"], "Send the deck", "{b}");
    assert_eq!(b["status_code"], "CB");
    assert_eq!(b["status_label"], "Call back");

    // A changed retry rule is the page's limit.
    sqlx::query(
        "insert into app.sales_settings (studio_id, key, value) values ($1, 'day.retry', $2) \
         on conflict (studio_id, key) do update set value = excluded.value",
    )
    .bind(w.studio.as_uuid())
    .bind(json!({ "max_tries": 3, "gap_working_days": 1, "alternate_half_day": true }))
    .execute(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(get_person(&h, w.rep_a, p).await["tries_max"], 3);

    // A booked meeting gives its id (to move or cancel it).
    let at = ist((2026, 12, 10), 15, 0);
    let m: uuid::Uuid = sqlx::query_scalar(
        "insert into app.sales_meetings (studio_id, person_id, rep_id, at, minutes, created_at) \
         values ($1, $2, $3, $4, 30, now()) returning id",
    )
    .bind(w.studio.as_uuid())
    .bind(p.as_uuid())
    .bind(w.rep_a.as_uuid())
    .bind(at)
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    sqlx::query("update app.sales_people set meeting_at = $2 where id = $1")
        .bind(p.as_uuid())
        .bind(at)
        .execute(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(get_person(&h, w.rep_a, p).await["meeting_id"], json!(m));
    // A cancelled one is not.
    sqlx::query("update app.sales_meetings set state = 'cancelled' where id = $1")
        .bind(m)
        .execute(&h.db.admin)
        .await
        .unwrap();
    assert!(get_person(&h, w.rep_a, p).await["meeting_id"].is_null());
}

fn today_item<'a>(body: &'a Value, name: &str) -> &'a Value {
    super::today::item(body, name)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn today_rows_carry_the_last_note_and_the_status_and_done_today_lists_who_was_called(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    h.clock.set(ist(TUE, 9, 0));
    let a = person_of(
        &h,
        &w,
        w.rep_a,
        "Alpha Co",
        "Asha Alpha",
        "CB",
        "+919876500001",
    )
    .await;
    let b = person_of(
        &h,
        &w,
        w.rep_a,
        "Beta Co",
        "Bala Beta",
        "CB",
        "+919876500002",
    )
    .await;
    let c = person_of(
        &h,
        &w,
        w.rep_a,
        "Gamma Co",
        "Gita Gamma",
        "CB",
        "+919876500003",
    )
    .await;
    sqlx::query("update app.sales_people set follow_up_on = '2026-12-07' where id = any($1)")
        .bind(vec![a.as_uuid(), b.as_uuid(), c.as_uuid()])
        .execute(&h.db.admin)
        .await
        .unwrap();
    send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{c}/notes"),
        Some(json!({ "text": "Asked for a call after lunch\nSecond line" })),
    )
    .await;

    let (st, t) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    assert_eq!(st, StatusCode::OK, "{t}");
    assert_eq!(t["called_today"], 0);
    assert_eq!(t["target"], 50);
    let gita = today_item(&t, "Gita Gamma");
    // One line only.
    assert_eq!(gita["last_note"], "Asked for a call after lunch", "{gita}");
    assert_eq!(gita["status"], "CB");
    assert_eq!(gita["status_code"], "CB");
    assert_eq!(gita["status_label"], "Call back");
    assert!(today_item(&t, "Asha Alpha")["last_note"].is_null());
    assert_eq!(t["done_today"], json!([]));

    // Two wrap-ups, an hour apart.
    h.clock.set(ist(TUE, 10, 0));
    wrap(
        &h,
        w.rep_a,
        a,
        json!({ "source": "phone", "connected": true,
                "status": { "code": "FP", "follow_up_on": "2026-12-20", "follow_up_time": "11:30:00" } }),
    )
    .await;
    h.clock.set(ist(TUE, 11, 0));
    wrap(
        &h,
        w.rep_a,
        b,
        json!({ "source": "phone", "connected": true,
                "status": { "code": "NI", "lost_reason": "No budget" } }),
    )
    .await;

    let (_, t) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    assert_eq!(t["called_today"], 2);
    let done = t["done_today"].as_array().unwrap();
    let names: Vec<&str> = done.iter().map(|d| d["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Bala Beta", "Asha Alpha"], "newest first: {t}");
    assert_eq!(done[0]["company_name"], "Beta Co");
    assert_eq!(done[0]["status"], "NI");
    assert_eq!(done[0]["status_code"], "NI");
    assert_eq!(done[0]["status_label"], "Not interested");
    assert_eq!(done[0]["person_id"], json!(b));
    assert!(done[0]["at"].is_string());
    assert_eq!(done[1]["status_label"], "Future prospect");
    assert_eq!(done[1]["follow_up_on"], "2026-12-20");
    assert_eq!(done[1]["follow_up_time"], "11:30:00");

    // The lead sees the same list on the rep's day; another rep has none.
    let (_, t) = send(
        &h,
        w.lead,
        Method::GET,
        &format!("/api/sales/today?rep_id={}", w.rep_a),
        None,
    )
    .await;
    assert_eq!(t["done_today"].as_array().unwrap().len(), 2);
    let (_, t) = send(&h, w.rep_b, Method::GET, "/api/sales/today", None).await;
    assert_eq!(t["done_today"], json!([]));

    // The next day starts empty.
    h.clock.set(ist((2026, 12, 9), 9, 0));
    let (_, t) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    assert_eq!(t["done_today"], json!([]));
    assert_eq!(t["called_today"], 0);
}

async fn timeline(h: &Harness, who: domain::ids::UserId, p: SalesPersonId) -> Vec<Value> {
    let (st, t) = send(
        h,
        who,
        Method::GET,
        &format!("/api/sales/people/{p}/timeline"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{t}");
    t["items"].as_array().unwrap().clone()
}

async fn old_entry(
    h: &Harness,
    w: &db::sales::testing::SalesWorld,
    p: SalesPersonId,
    at: &str,
    kind: &str,
    summary: &str,
    data: Value,
) {
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, kind, summary, data) \
         values ($1, $2, $3::timestamptz, $4, $5, $6)",
    )
    .bind(w.studio.as_uuid())
    .bind(p.as_uuid())
    .bind(at)
    .bind(kind)
    .bind(summary)
    .bind(data)
    .execute(&h.db.admin)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_timeline_gives_status_changes_by_name_and_keeps_the_words_they_were_written_with(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    h.clock.set(ist(TUE, 10, 0));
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
    // Entries written before the tool stored names: codes only.
    old_entry(
        &h,
        &w,
        p,
        "2026-12-01 10:00+05:30",
        "status",
        "UNKNOWN → CB",
        json!({ "from": "UNKNOWN", "to": "CB" }),
    )
    .await;
    old_entry(
        &h,
        &w,
        p,
        "2026-12-02 10:00+05:30",
        "call",
        "NR. No answer, attempt 1.",
        json!({ "from": "CB", "to": "NR", "connected": false }),
    )
    .await;
    old_entry(
        &h,
        &w,
        p,
        "2026-12-03 10:00+05:30",
        "status",
        "NR → GONE",
        json!({ "from": "NR", "to": "GONE" }),
    )
    .await;

    // A change now stores the names it was made with.
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        Some(json!({ "code": "FP", "follow_up_on": "2026-12-20" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    h.clock.set(ist(TUE, 11, 0));
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": true, "remark": "Liked it",
                "status": { "code": "CB", "follow_up_on": "2026-12-21" } }),
    )
    .await;

    // The studio renames two statuses afterwards.
    sqlx::query(
        "update app.sales_statuses set label = case code when 'CB' then 'Ring back' \
           when 'FP' then 'Later prospect' end \
         where studio_id = $1 and code in ('CB', 'FP')",
    )
    .bind(w.studio.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();

    let items = timeline(&h, w.rep_a, p).await;
    let lines: Vec<(&str, &str, &str, &str)> = items
        .iter()
        .map(|i| {
            (
                i["kind"].as_str().unwrap(),
                i["summary"].as_str().unwrap(),
                i["from_label"].as_str().unwrap_or("-"),
                i["to_label"].as_str().unwrap_or("-"),
            )
        })
        .collect();
    assert_eq!(
        lines,
        [
            // Written with the names of the day.
            (
                "call",
                "Call back. Liked it",
                "Future prospect",
                "Call back"
            ),
            (
                "status",
                "New lead → Future prospect",
                "New lead",
                "Future prospect"
            ),
            // Codes only: today's names, "a removed status" for one that is gone.
            (
                "status",
                "No response → a removed status",
                "No response",
                "a removed status"
            ),
            (
                "call",
                "No response. No answer, attempt 1.",
                "Ring back",
                "No response"
            ),
            ("status", "New lead → Ring back", "New lead", "Ring back"),
        ],
        "{items:?}"
    );
    // The keys stay in the data.
    assert_eq!(items[0]["data"]["to"], "CB");
    assert_eq!(items[1]["data"]["from"], "UNKNOWN");
}
