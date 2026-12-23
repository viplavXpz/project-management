//! The 23 Dec site audit's sales fixes (SUMMARY A1, A7, A8, A9; D11, D13, D17), through the API.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use db::sales::testing as fx;
use domain::clock::Clock;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::people::{person_of, send, setup};
use super::today::person_with;
use crate::common::*;

fn ist(d: (i32, u32, u32), h: u32, m: u32) -> DateTime<Utc> {
    domain::sales::day::local_instant(
        domain::sales::day::zone_or_default(Some("Asia/Kolkata"), None),
        NaiveDate::from_ymd_opt(d.0, d.1, d.2).unwrap(),
        NaiveTime::from_hms_opt(h, m, 0).unwrap(),
    )
}

async fn run_jobs(h: &Harness) {
    while api::sales_jobs::run_once(&h.state, &api::sales_jobs::handlers(), 2).await > 0 {}
}

async fn wrap(h: &Harness, who: UserId, p: SalesPersonId, body: Value) -> (StatusCode, Value) {
    send(
        h,
        who,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        Some(body),
    )
    .await
}

async fn by_hand(h: &Harness, who: UserId, p: SalesPersonId, body: Value) {
    let (st, b) = send(
        h,
        who,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        Some(body),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
}

/// (tries, next try, parked, owner)
async fn retry_of(
    h: &Harness,
    p: SalesPersonId,
) -> (i32, Option<DateTime<Utc>>, bool, Option<uuid::Uuid>) {
    sqlx::query_as(
        "select tries, next_try_at, parked_at is not null, owner_id \
         from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

async fn admin_exec(h: &Harness, sql: &str, p: SalesPersonId) {
    sqlx::query(sql)
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
}

fn board_rep(b: &Value, id: UserId) -> Value {
    b["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rep_id"] == json!(id.to_string()))
        .cloned()
        .unwrap_or_else(|| panic!("no row for {id}: {b}"))
}

async fn board(h: &Harness, who: UserId) -> Value {
    let (st, b) = send(h, who, Method::GET, "/api/sales/board", None).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b
}

// ---------------------------------------------------------------------------------------------
// A1 (sdr #1): a qualified lead is never parked or passed on by unanswered calls
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn five_unanswered_calls_leave_a_qualified_lead_with_its_rep_and_tell_the_manager(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    // Another SDR the lead could have been moved to.
    fx::sales_user(
        &h.studio,
        "Asha SDR",
        "asha.sdr@xperie.nz",
        h.roles.sales_rep,
    )
    .await
    .unwrap();
    let dc = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "DC",
        "+919876501234",
    )
    .await;
    let cb = person_of(
        &h,
        &w,
        w.rep_a,
        "Lumen",
        "Rohan Shah",
        "CB",
        "+919876501235",
    )
    .await;
    admin_exec(
        &h,
        "update app.sales_people set follow_up_on = '2026-12-30' where id = $1",
        cb,
    )
    .await;
    for d in [7, 9, 11, 15, 17] {
        h.clock.set(ist((2026, 12, d), 10, 0));
        for p in [dc, cb] {
            let (st, r) = wrap(
                &h,
                w.rep_a,
                p,
                json!({ "source": "phone", "connected": false }),
            )
            .await;
            assert_eq!(st, StatusCode::OK, "{r}");
            assert_eq!(r["parked"], false, "{r}");
        }
    }
    run_jobs(&h).await;
    for p in [dc, cb] {
        let (tries, next, parked, owner) = retry_of(&h, p).await;
        assert_eq!(
            (tries, next, parked, owner),
            (0, None, false, Some(w.rep_a.as_uuid())),
            "the rep keeps the qualified lead"
        );
    }
    let asked: i64 =
        sqlx::query_scalar("select count(*) from app.sales_jobs where kind = 'day.reshuffle'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(asked, 0, "no move to another rep is asked for");
    let calls: i64 = sqlx::query_scalar("select count(*) from app.sales_calls")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(calls, 10, "every call is still recorded");
    let summary: String = sqlx::query_scalar(
        "select summary from app.sales_timeline where person_id = $1 order by at desc limit 1",
    )
    .bind(dc.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert!(!summary.contains("attempt"), "{summary}");

    // The sales manager sees them on the board.
    let b = board(&h, w.lead).await;
    assert!(
        b["alerts"]
            .as_array()
            .unwrap()
            .contains(&json!({ "kind": "qualified_unanswered", "count": 2, "calls": 5 })),
        "{}",
        b["alerts"]
    );
    // An answered call starts the count again.
    let (st, _) = wrap(
        &h,
        w.rep_a,
        dc,
        json!({ "source": "phone", "connected": true, "status": { "code": "DC" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let b = board(&h, w.lead).await;
    assert!(
        b["alerts"]
            .as_array()
            .unwrap()
            .contains(&json!({ "kind": "qualified_unanswered", "count": 1, "calls": 5 })),
        "{}",
        b["alerts"]
    );
}

// ---------------------------------------------------------------------------------------------
// A9 (sdr #11): a new next action cancels the old retry
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_next_action_by_any_path_cancels_the_old_retry(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let retrying =
        "tries = 2, next_try_at = '2026-12-03 10:30+05:30', last_try_at = '2026-12-01 10:30+05:30'";
    let edited = person_with(&h, &w, Some(w.rep_a), "Edited Lead", "NR", retrying).await;
    let bulked = person_with(&h, &w, Some(w.rep_a), "Bulked Lead", "NR", retrying).await;
    let called = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Called Lead",
        "CB",
        &format!("{retrying}, follow_up_on = '2026-12-02'"),
    )
    .await;

    // The lead page's next action.
    let (_, before) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{edited}"),
        None,
    )
    .await;
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/people/{edited}"),
        Some(
            json!({ "updated_at": before["updated_at"], "follow_up_on": "2026-12-04",
                     "follow_up_action": "call" }),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(retry_of(&h, edited).await.0, 0);
    assert_eq!(retry_of(&h, edited).await.1, None);

    // The bulk bar's next action.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people/bulk",
        Some(json!({ "ids": [bulked], "change": { "kind": "follow_up", "follow_up_on": "2026-12-04" } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (tries, next, _, _) = retry_of(&h, bulked).await;
    assert_eq!((tries, next), (0, None));

    // An outcome with a new day: CB again, on Friday.
    by_hand(
        &h,
        w.rep_a,
        called,
        json!({ "code": "CB", "follow_up_on": "2026-12-04" }),
    )
    .await;
    let (tries, next, _, _) = retry_of(&h, called).await;
    assert_eq!((tries, next), (0, None));
}

// ---------------------------------------------------------------------------------------------
// A7 (sdr #41): a number typed without "+" is read in the lead's country, never as Indian for an
// International lead
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_uk_number_typed_without_plus_is_never_read_as_indian(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let add = async |p: SalesPersonId, raw: &str| {
        send(
            &h,
            w.rep_a,
            Method::POST,
            &format!("/api/sales/people/{p}/phones"),
            Some(json!({ "raw": raw, "is_main": false })),
        )
        .await
    };
    // An International lead in the UK: the UK's.
    let uk = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Oliver Brown",
        "FU",
        "market = 'international', country = 'GB'",
    )
    .await;
    let (st, b) = add(uk, "07911 123456").await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["e164"], "+447911123456");

    // An International lead whose country is not known: refused, asking for the + code.
    let abroad = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Noor Khan",
        "FU",
        "market = 'international', country = null",
    )
    .await;
    sqlx::query(
        "update app.companies set country = null \
         where id = (select company_id from app.sales_people where id = $1)",
    )
    .bind(abroad.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, b) = add(abroad, "07911 123457").await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    assert_eq!(b["code"], "country_code_needed", "{b}");
    assert!(
        b["message"].as_str().unwrap().contains("country code"),
        "{b}"
    );
    let (st, b) = add(abroad, "+44 7911 123457").await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["e164"], "+447911123457");

    // An India lead with no country: Indian, as before.
    let home = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Kavya Iyer",
        "FU",
        "market = 'india', country = null",
    )
    .await;
    sqlx::query(
        "update app.companies set country = null \
         where id = (select company_id from app.sales_people where id = $1)",
    )
    .bind(home.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, b) = add(home, "98765 01299").await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["e164"], "+919876501299");

    // A new lead added by an International SDR, with no country: refused the same way.
    sqlx::query(
        "insert into app.sales_rep_markets (user_id, studio_id, market) \
         values ($1, $2, 'international') \
         on conflict (user_id) do update set market = 'international'",
    )
    .bind(w.rep_b.as_uuid())
    .bind(w.studio.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, b) = send(
        &h,
        w.rep_b,
        Method::POST,
        "/api/sales/people",
        Some(
            json!({ "name": "Liam Smith", "phones": [{ "raw": "07911 123458", "is_main": true }] }),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    assert_eq!(b["code"], "country_code_needed", "{b}");
    // With its country known (the new company's), read there.
    let (st, b) = send(
        &h,
        w.rep_b,
        Method::POST,
        "/api/sales/people",
        Some(
            json!({ "name": "Liam Smith", "company_name": "Smith Interiors",
                     "company": { "country": "GB" },
                     "phones": [{ "raw": "07911 123458", "is_main": true }] }),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let e164: String = sqlx::query_scalar(
        "select e164 from app.sales_phones where person_id = $1::text::uuid and is_main",
    )
    .bind(b["id"].as_str().unwrap())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(e164, "+447911123458");
}

// ---------------------------------------------------------------------------------------------
// A8 (sdr #36): no bulk MS, DC or CO; bulk changes and their Undo count nowhere
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bulk_ms_dc_co_are_refused_and_a_bulk_change_and_its_undo_count_nowhere(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let fresh = person_with(&h, &w, Some(w.rep_a), "Fresh Lead", "FU", "").await;
    for change in [
        json!({ "kind": "status", "code": "MS", "meeting_at": "2026-12-03T05:00:00Z" }),
        json!({ "kind": "status", "code": "DC" }),
        json!({ "kind": "status", "code": "CO" }),
    ] {
        let (st, b) = send(
            &h,
            w.rep_a,
            Method::POST,
            "/api/sales/people/bulk",
            Some(json!({ "ids": [fresh], "change": change })),
        )
        .await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{change}: {b}");
        assert_eq!(b["code"], "one_by_one", "{b}");
        assert!(
            b["message"]
                .as_str()
                .unwrap()
                .contains("one lead at a time")
        );
    }
    let status: String = sqlx::query_scalar("select status from app.sales_people where id = $1")
        .bind(fresh.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "FU");

    // A lead at a meeting and a fresh one closed in bulk, then put back.
    let at_ms = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Meeting Lead",
        "MS",
        "lane = 'meeting', meeting_at = '2026-12-03 10:00+05:30'",
    )
    .await;
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people/bulk",
        Some(json!({ "ids": [at_ms, fresh], "change": { "kind": "status", "code": "NI" } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let undo_id = b["undo_id"].as_str().unwrap().to_string();
    h.clock.set(h.clock.now() + chrono::Duration::minutes(1));
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/bulk/{undo_id}/undo"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");

    // Team numbers: no meeting from the Undo's NI → MS, nothing "not going ahead".
    let (st, n) = send(&h, w.lead, Method::GET, "/api/sales/numbers?by=rep", None).await;
    assert_eq!(st, StatusCode::OK, "{n}");
    assert_eq!(
        (&n["totals"]["meetings"], &n["totals"]["not_going_ahead"]),
        (&json!(0), &json!(0)),
        "{n}"
    );
    assert_eq!(n["reasons"], json!([]), "{n}");
    // The board.
    assert_eq!(
        board_rep(&board(&h, w.lead).await, w.rep_a)["meetings_week"],
        0
    );
    // My numbers.
    let (st, m) = send(&h, w.rep_a, Method::GET, "/api/sales/numbers/rep", None).await;
    assert_eq!(st, StatusCode::OK, "{m}");
    assert_eq!(m["period"]["results"]["meetings_booked"], 0, "{m}");
}

// ---------------------------------------------------------------------------------------------
// D11 (sdr #37): hand-logged dials apart from portal dials; one counted try per half-day
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn hand_logged_calls_are_told_apart_and_a_repeat_in_a_half_day_counts_once(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Sana Iqbal", "FU", "").await;
    // 14:30 in Kolkata: NR by hand, then NR again 40 minutes on (a new call, the same afternoon).
    h.clock.set(ist((2026, 12, 1), 14, 30));
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    h.clock.set(ist((2026, 12, 1), 15, 10));
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    let (tries, _, _, _) = retry_of(&h, p).await;
    assert_eq!(tries, 1, "one counted try this afternoon");
    let counted: Vec<bool> = sqlx::query_scalar(
        "select counted from app.sales_calls where person_id = $1 order by started_at",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(counted, vec![true, false], "both calls are kept");

    // My numbers: one call, logged by hand, one person.
    let (st, m) = send(
        &h,
        w.rep_a,
        Method::GET,
        "/api/sales/numbers/rep?period=today",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{m}");
    let t = &m["period"]["totals"];
    assert_eq!(
        (
            &t["calls"],
            &t["by_hand"],
            &t["via_portal"],
            &t["people_called"]
        ),
        (&json!(1), &json!(1), &json!(0), &json!(1)),
        "{t}"
    );
    assert_eq!(
        (
            &m["report"]["by_hand"],
            &m["report"]["via_portal"],
            &m["report"]["people_called"]
        ),
        (&json!(1), &json!(0), &json!(1)),
        "{m}"
    );
    // The board.
    let r = board_rep(&board(&h, w.lead).await, w.rep_a);
    assert_eq!(
        (
            &r["dials_today"],
            &r["dials_by_hand_today"],
            &r["dials_via_portal_today"],
            &r["called_today"]
        ),
        (&json!(1), &json!(1), &json!(0), &json!(1)),
        "{r}"
    );
    // Team numbers.
    let (_, n) = send(&h, w.lead, Method::GET, "/api/sales/numbers?by=rep", None).await;
    assert_eq!(n["totals"]["dials"], 1, "{n}");

    // The next morning it is a try again.
    h.clock.set(ist((2026, 12, 2), 10, 0));
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    assert_eq!(retry_of(&h, p).await.0, 2);
}

// ---------------------------------------------------------------------------------------------
// D13 (sdr #40): closing a lead by taking away its only mobile is counted per rep
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn removing_the_only_mobile_closes_the_lead_and_the_board_counts_it(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Ira Sen", "FU", "").await;
    let phone: uuid::Uuid =
        sqlx::query_scalar("select id from app.sales_phones where person_id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::DELETE,
        &format!("/api/sales/people/{p}/phones/{phone}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    let status: String = sqlx::query_scalar("select status from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "NNF", "the rule stays");
    let b = board(&h, w.lead).await;
    assert_eq!(board_rep(&b, w.rep_a)["no_number_closes_week"], 1, "{b}");
    assert_eq!(board_rep(&b, w.rep_b)["no_number_closes_week"], 0, "{b}");
}

// ---------------------------------------------------------------------------------------------
// D17: an India lead found again in an International list keeps India, and the import says so
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_india_lead_found_again_in_an_international_list_keeps_india_and_is_told(pool: PgPool) {
    use super::imports::{big_csv, setup as import_setup};
    let l = import_setup(pool).await;
    let first = l.import("india.csv", big_csv(2), "Pune list", false).await;
    assert_eq!(first["created"], 2, "{first}");
    let (st, p) = l.upload(&l.lead, "uk.csv", big_csv(2)).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    let token = p["token"].as_str().unwrap().to_string();
    let (st, s) = l
        .call(
            Method::POST,
            "/api/sales/imports",
            &l.lead,
            Some(json!({ "token": token, "list_name": "UK list", "market": "international" })),
        )
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{s}");
    l.run_jobs().await;
    let (_, v) = l.get(&format!("/api/sales/imports/{token}"), &l.lead).await;
    assert_eq!(v["state"], "done", "{v}");
    assert!(
        v["summary"].as_array().unwrap().contains(&json!(
            "2 leads already belong to the India market and kept it."
        )),
        "{v}"
    );
    assert_eq!(
        l.count("select count(*) from app.sales_people where market = 'india'")
            .await,
        2
    );
}
