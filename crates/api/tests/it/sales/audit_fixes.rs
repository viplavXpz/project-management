//! The 23 Dec site audit's sales fixes (SUMMARY A1, A7, A8, A9; D11, D13, D17), and rounds 2 and
//! 3 of its review (B1, B6, B9), through the API.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use db::sales::testing as fx;
use domain::clock::Clock;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::people::{person_of, send, setup};
use super::today::{names, person_with};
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

    // The sales manager sees them on the board, by name and rep (sdr #5), and on the rep's row.
    let b = board(&h, w.lead).await;
    let alert = unanswered_alert(&b);
    assert_eq!(
        (&alert["count"], &alert["calls"]),
        (&json!(2), &json!(5)),
        "{alert}"
    );
    assert_eq!(
        alert["leads"],
        json!([
            { "person_id": dc, "name": "Anita Rao", "rep_id": w.rep_a, "rep_name": "Ravi Rep" },
            { "person_id": cb, "name": "Rohan Shah", "rep_id": w.rep_a, "rep_name": "Ravi Rep" },
        ])
    );
    assert_eq!(board_rep(&b, w.rep_a)["qualified_unanswered"], 2, "{b}");
    assert_eq!(board_rep(&b, w.rep_b)["qualified_unanswered"], 0, "{b}");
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
    let alert = unanswered_alert(&b);
    assert_eq!(alert["count"], 1, "{alert}");
    assert_eq!(alert["leads"][0]["name"], "Rohan Shah", "{alert}");
    assert_eq!(board_rep(&b, w.rep_a)["qualified_unanswered"], 1, "{b}");
}

fn unanswered_alert(b: &Value) -> Value {
    b["alerts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "qualified_unanswered")
        .cloned()
        .unwrap_or_else(|| panic!("no alert: {}", b["alerts"]))
}

// ---------------------------------------------------------------------------------------------
// A9 (sdr #11): a new next action cancels the old retry; the count of tries stays (B1, 24 Dec)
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
    assert_eq!(retry_of(&h, edited).await.0, 2);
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
    assert_eq!((tries, next), (2, None));

    // An outcome with a new day: CB again, on Friday.
    by_hand(
        &h,
        w.rep_a,
        called,
        json!({ "code": "CB", "follow_up_on": "2026-12-04" }),
    )
    .await;
    let (tries, next, _, _) = retry_of(&h, called).await;
    assert_eq!((tries, next), (2, None));
}

// ---------------------------------------------------------------------------------------------
// Round 2, 2.7 (data #4): only a new day or time cancels the retry
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn changing_only_the_action_or_what_we_wait_for_keeps_the_retry(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Waiting Lead",
        "NR",
        "tries = 2, next_try_at = '2026-12-03 10:30+05:30', last_try_at = '2026-12-01 10:30+05:30', \
         follow_up_on = '2026-12-04', follow_up_action = 'call'",
    )
    .await;
    let patch = async |body: Value| {
        let (_, before) = send(
            &h,
            w.rep_a,
            Method::GET,
            &format!("/api/sales/people/{p}"),
            None,
        )
        .await;
        let mut body = body;
        body["updated_at"] = before["updated_at"].clone();
        let (st, b) = send(
            &h,
            w.rep_a,
            Method::PATCH,
            &format!("/api/sales/people/{p}"),
            Some(body),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{b}");
    };
    let retrying: DateTime<Utc> = "2026-12-03T05:00:00Z".parse().unwrap();
    // The dialog sends the same date with a new action, then with what we wait for.
    patch(json!({ "follow_up_on": "2026-12-04", "follow_up_action": "email" })).await;
    assert_eq!(retry_of(&h, p).await.1, Some(retrying));
    patch(json!({ "follow_up_on": "2026-12-04", "waiting_for": "Budget" })).await;
    assert_eq!(retry_of(&h, p).await.1, Some(retrying));
    assert_eq!(retry_of(&h, p).await.0, 2);
    // A new day cancels it, and keeps the count (B1).
    patch(json!({ "follow_up_on": "2026-12-05" })).await;
    assert_eq!(retry_of(&h, p).await.0, 2);
    assert_eq!(retry_of(&h, p).await.1, None);
}

// ---------------------------------------------------------------------------------------------
// Round 2, 2.1 (tc #1; B1, the owner, 24 Dec): a miss is a try by the status before the call
// Round 3, B9 (the owner, 25 Dec): "Call back on…" after a miss keeps a lead nobody reached at NR
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_untouched_lead_the_rep_calls_back_after_a_miss_stays_nr_with_the_day(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let fresh = person_with(&h, &w, Some(w.rep_a), "Fresh Lead", "FU", "").await;
    h.clock.set(ist((2026, 12, 7), 10, 0));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        fresh,
        json!({ "source": "phone", "connected": false,
                "status": { "code": "CB", "follow_up_on": "2026-12-08" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    // One try, and no retry: the day the rep set is what happens next.
    assert_eq!(
        (&r["tries"], &r["next_try_at"]),
        (&json!(1), &Value::Null),
        "{r}"
    );
    let (tries, next, parked, owner) = retry_of(&h, fresh).await;
    assert_eq!(
        (tries, next, parked, owner),
        (1, None, false, Some(w.rep_a.as_uuid()))
    );
    assert_eq!(
        status_and_day(&h, fresh).await,
        ("NR".to_string(), NaiveDate::from_ymd_opt(2026, 12, 8)),
        "nobody has reached the lead: it stays at No response, with the day"
    );
    let summary: String = sqlx::query_scalar(
        "select summary from app.sales_timeline where person_id = $1 order by at desc limit 1",
    )
    .bind(fresh.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert!(summary.contains("attempt 1"), "{summary}");
    // A lead at its last try, given a day the same way: the try counts and it still parks, and
    // a move to another rep is asked for.
    let last = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Last Try",
        "NR",
        "tries = 4, last_try_at = '2026-12-04 10:00+05:30'",
    )
    .await;
    let (st, r) = wrap(
        &h,
        w.rep_a,
        last,
        json!({ "source": "phone", "connected": false,
                "status": { "code": "CB", "follow_up_on": "2026-12-08" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        (&r["parked"], &r["moving_on"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(
        retry_of(&h, last).await,
        (5, None, true, Some(w.rep_a.as_uuid()))
    );
    assert_eq!(status_and_day(&h, last).await.0, "NR");
    assert_eq!(moves_asked(&h).await, 1);
}

/// Round 3, 2.1 (sdr #1): No response logged by hand on a qualified lead is a miss and nothing
/// more. The status stays, so the lead never parks and never goes to another rep.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_qualified_lead_logged_as_no_response_by_hand_keeps_its_status_and_rep(pool: PgPool) {
    let (h, w) = setup(pool).await;
    fx::sales_user(
        &h.studio,
        "Asha SDR",
        "asha.sdr@xperie.nz",
        h.roles.sales_rep,
    )
    .await
    .unwrap();
    let dc = person_with(&h, &w, Some(w.rep_a), "Anita Rao", "DC", "").await;
    let cb = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Rohan Shah",
        "CB",
        "follow_up_on = '2026-12-30'",
    )
    .await;
    for d in [7, 8, 9, 10, 11, 14] {
        h.clock.set(ist((2026, 12, d), 10, 0));
        for p in [dc, cb] {
            by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
        }
    }
    run_jobs(&h).await;
    for (p, code) in [(dc, "DC"), (cb, "CB")] {
        assert_eq!(
            retry_of(&h, p).await,
            (0, None, false, Some(w.rep_a.as_uuid())),
            "{code}: the rep keeps the lead, with no try counted"
        );
        assert_eq!(status_and_day(&h, p).await.0, code, "the status stays");
        let missed: Vec<String> = sqlx::query_scalar(
            "select result from app.sales_calls where person_id = $1 order by started_at",
        )
        .bind(p.as_uuid())
        .fetch_all(&h.db.admin)
        .await
        .unwrap();
        assert_eq!(
            missed,
            vec!["no_answer".to_string(); 6],
            "every miss is recorded"
        );
    }
    assert_eq!(
        status_and_day(&h, cb).await.1,
        NaiveDate::from_ymd_opt(2026, 12, 30),
        "the call-back day stays"
    );
    assert_eq!(
        moves_asked(&h).await,
        0,
        "no move to another rep is asked for"
    );
    // The sales manager still sees both on the board's "qualified, every call unanswered".
    assert_eq!(unanswered_alert(&board(&h, w.lead).await)["count"], 2);
}

/// (status, follow-up day)
async fn status_and_day(h: &Harness, p: SalesPersonId) -> (String, Option<NaiveDate>) {
    sqlx::query_as("select status, follow_up_on from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

/// How many moves to another rep were asked for (`day.reshuffle` jobs).
async fn moves_asked(h: &Harness) -> i64 {
    sqlx::query_scalar("select count(*) from app.sales_jobs where kind = 'day.reshuffle'")
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

// ---------------------------------------------------------------------------------------------
// Round 2, 2.2 (data #2, tc #2): D11 reads the lead's clock for dials as for tries
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_half_day_of_a_lead_abroad_is_its_own_for_dials_and_tries_alike(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let counted = async |p: SalesPersonId| -> Vec<bool> {
        sqlx::query_scalar(
            "select counted from app.sales_calls where person_id = $1 order by started_at",
        )
        .bind(p.as_uuid())
        .fetch_all(&h.db.admin)
        .await
        .unwrap()
    };
    // A London lead, an India rep. 13:30 and 18:40 in Kolkata are 08:00 and 13:10 in London: a
    // morning and an afternoon there, though both are the rep's afternoon.
    let uk = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Oliver Brown",
        "FU",
        "time_zone = 'Europe/London'",
    )
    .await;
    h.clock.set(ist((2026, 12, 1), 13, 30));
    by_hand(&h, w.rep_a, uk, json!({ "code": "NR" })).await;
    h.clock.set(ist((2026, 12, 1), 18, 40));
    by_hand(&h, w.rep_a, uk, json!({ "code": "NR" })).await;
    assert_eq!(retry_of(&h, uk).await.0, 2);
    assert_eq!(
        counted(uk).await,
        vec![true, true],
        "two half-days, two dials"
    );
    // 12:30 and 13:30 in Kolkata are 07:00 and 08:00 in London: one morning there.
    let again = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Emma Clark",
        "FU",
        "time_zone = 'Europe/London'",
    )
    .await;
    h.clock.set(ist((2026, 12, 2), 12, 30));
    by_hand(&h, w.rep_a, again, json!({ "code": "NR" })).await;
    h.clock.set(ist((2026, 12, 2), 13, 30));
    by_hand(&h, w.rep_a, again, json!({ "code": "NR" })).await;
    assert_eq!(retry_of(&h, again).await.0, 1);
    assert_eq!(
        counted(again).await,
        vec![true, false],
        "one half-day, one dial"
    );
    // A miss through the portal first: the one logged by hand after it, the same morning, is not
    // a second dial.
    let portal = person_with(&h, &w, Some(w.rep_a), "Sana Iqbal", "FU", "").await;
    h.clock.set(ist((2026, 12, 3), 10, 0));
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::call(
        &mut c,
        portal,
        w.rep_a,
        "no_answer",
        ist((2026, 12, 3), 9, 0),
    )
    .await
    .unwrap();
    drop(c);
    by_hand(&h, w.rep_a, portal, json!({ "code": "NR" })).await;
    assert_eq!(counted(portal).await, vec![true, false]);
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
// Round 2, 2.4 (sdr #4, tc #8): a typed number is read in the lead's own country
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_typed_number_is_read_in_the_leads_own_country_never_its_companys(pool: PgPool) {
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
    // An India lead at a company whose head office is in the US: an Indian mobile stays Indian.
    let rahul = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Rahul Mehta",
        "FU",
        "market = 'india', country = null",
    )
    .await;
    sqlx::query(
        "update app.companies set country = 'US' \
         where id = (select company_id from app.sales_people where id = $1)",
    )
    .bind(rahul.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, b) = add(rahul, "98045 61234").await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["e164"], "+919804561234");
    // Round 3, 2.8 (tc #7): an India-market lead who lives in the US (D17 keeps the market) has
    // a local number typed without +1. It is a US number, never an Indian mobile.
    let abroad = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Maya Kapoor",
        "FU",
        "market = 'india', country = 'US', time_zone = 'America/New_York'",
    )
    .await;
    let (st, b) = add(abroad, "917 555 1234").await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["e164"], "+19175551234");
    // An India-market lead in the UK: a UK toll-free number stays the UK's, and is refused as no
    // mobile (never an Indian mobile).
    let uk = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Grace Hall",
        "FU",
        "market = 'india', country = 'GB'",
    )
    .await;
    let (st, b) = add(uk, "0800 123 4567").await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    assert_eq!(b["code"], "not_a_mobile", "{b}");
    let numbers: i64 =
        sqlx::query_scalar("select count(*) from app.sales_phones where person_id = $1")
            .bind(uk.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(numbers, 1, "only the number it had");
}

// ---------------------------------------------------------------------------------------------
// Round 2, 2.11 (priv #3; B6, the owner, 24 Dec): Do not contact and the opt-outs leave a trail
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn turning_do_not_contact_or_an_opt_out_on_or_off_is_on_the_history_and_audited(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Opted Lead",
        "FU",
        "whatsapp_opt_out = true",
    )
    .await;
    let patch = async |body: Value| {
        let (_, before) = send(
            &h,
            w.rep_a,
            Method::GET,
            &format!("/api/sales/people/{p}"),
            None,
        )
        .await;
        let mut body = body;
        body["updated_at"] = before["updated_at"].clone();
        let (st, b) = send(
            &h,
            w.rep_a,
            Method::PATCH,
            &format!("/api/sales/people/{p}"),
            Some(body),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{b}");
    };
    // Any rep may turn one off (B6), and the Edit form sends all three every time.
    patch(json!({ "do_not_contact": true, "whatsapp_opt_out": false, "email_opt_out": false }))
        .await;
    h.clock.set(h.clock.now() + chrono::Duration::minutes(1));
    patch(json!({ "do_not_contact": false, "whatsapp_opt_out": false, "email_opt_out": false }))
        .await;
    let entries: Vec<(String, Value, Option<uuid::Uuid>)> = sqlx::query_as(
        "select summary, data, actor_id from app.sales_timeline \
         where person_id = $1 and kind = 'change' order by at, id",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    let mut first: Vec<&str> = entries[..2].iter().map(|(s, _, _)| s.as_str()).collect();
    first.sort_unstable();
    assert_eq!(
        first,
        vec!["Do not contact turned on", "No WhatsApp turned off"]
    );
    assert_eq!(entries.len(), 3, "{entries:?}");
    assert_eq!(entries[2].0, "Do not contact turned off");
    assert!(
        entries
            .iter()
            .all(|(_, _, a)| *a == Some(w.rep_a.as_uuid()))
    );
    let wa = entries
        .iter()
        .find(|(_, d, _)| d["field"] == "whatsapp_opt_out")
        .map(|(_, d, _)| d.clone())
        .unwrap();
    assert_eq!((&wa["from"], &wa["to"]), (&json!(true), &json!(false)));
    let audited: Vec<(Option<uuid::Uuid>, Value)> = sqlx::query_as(
        "select actor_user_id, data from app.audit_events \
         where action = 'sales.contact_flag_changed' and target_id = $1 order by at, id",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(audited.len(), 3, "{audited:?}");
    assert_eq!(audited[2].0, Some(w.rep_a.as_uuid()));
    assert_eq!(
        audited[2].1,
        json!({ "field": "do_not_contact", "from": true, "to": false })
    );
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

    // Round 2, 2.8 (data #3): a lead with only office lines closed after a call is no number
    // taken away, so it is not counted.
    let office = person_with(&h, &w, Some(w.rep_a), "Office Lines", "FU", "").await;
    sqlx::query(
        "update app.sales_phones set e164 = '+912240001234', kind = 'landline', usable = false \
         where person_id = $1",
    )
    .bind(office.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, r) = wrap(
        &h,
        w.rep_a,
        office,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["closed_no_mobile"], true, "{r}");
    assert_eq!(
        board_rep(&board(&h, w.lead).await, w.rep_a)["no_number_closes_week"],
        1
    );
    // A close put back in play (a mobile added) is not counted either.
    h.clock.set(h.clock.now() + chrono::Duration::minutes(1));
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/phones"),
        Some(json!({ "raw": "+91 98765 01277", "is_main": true })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let status: String = sqlx::query_scalar("select status from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "FU", "back in play");
    assert_eq!(
        board_rep(&board(&h, w.lead).await, w.rep_a)["no_number_closes_week"],
        0
    );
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

// ---------------------------------------------------------------------------------------------
// Round 3, 2.3 and 2.4 (data #2, #5): a miss that is no try leaves no retry and no park behind
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_miss_on_a_qualified_lead_clears_the_old_rules_retry_and_park(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // A call-back the old release left with a retry and parked.
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Old Retry",
        "CB",
        "follow_up_on = '2026-12-09', tries = 2, next_try_at = '2026-12-07 10:30+05:30', \
         parked_at = '2026-12-04 10:00+05:30', last_try_at = '2026-12-04 10:00+05:30'",
    )
    .await;
    h.clock.set(ist((2026, 12, 7), 10, 0));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        retry_of(&h, p).await,
        (2, None, false, Some(w.rep_a.as_uuid())),
        "no retry under Try again, not parked"
    );
    assert_eq!(status_and_day(&h, p).await.0, "CB");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_day_set_by_a_person_takes_a_parked_lead_out_of_parked(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // Parked at its fifth miss this morning, with nobody to take it (moved once already).
    let parked = "tries = 5, parked_at = '2026-12-07 10:00+05:30', \
                  last_try_at = '2026-12-07 10:00+05:30', reshuffled_at = '2026-12-01 10:00+05:30'";
    let called = person_with(&h, &w, Some(w.rep_a), "Called Again", "NR", parked).await;
    let edited = person_with(&h, &w, Some(w.rep_a), "Edited Lead", "NR", parked).await;
    let bulked = person_with(&h, &w, Some(w.rep_a), "Bulked Lead", "NR", parked).await;
    h.clock.set(ist((2026, 12, 7), 11, 30));
    // Called again the same morning, no answer, "Call back on Monday": no second try this
    // half-day, the day is kept (at NR, B9), and it is out of Parked.
    let (st, r) = wrap(
        &h,
        w.rep_a,
        called,
        json!({ "source": "phone", "connected": false,
                "status": { "code": "CB", "follow_up_on": "2026-12-14" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["parked"], false, "{r}");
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
        Some(json!({ "updated_at": before["updated_at"], "follow_up_on": "2026-12-14" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    // The bulk bar's next action.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people/bulk",
        Some(json!({ "ids": [bulked], "change": { "kind": "follow_up", "follow_up_on": "2026-12-14" } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    for p in [called, edited, bulked] {
        assert_eq!(
            retry_of(&h, p).await,
            (5, None, false, Some(w.rep_a.as_uuid())),
            "the count is kept (B1), out of Parked"
        );
        assert_eq!(
            status_and_day(&h, p).await,
            ("NR".to_string(), NaiveDate::from_ymd_opt(2026, 12, 14))
        );
    }
    // On Monday the three are on Today.
    h.clock.set(ist((2026, 12, 14), 10, 0));
    let (st, t) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    assert_eq!(st, StatusCode::OK, "{t}");
    let mut due = names(&t, "due");
    due.sort();
    assert_eq!(due, ["Bulked Lead", "Called Again", "Edited Lead"], "{t}");
    // Its next miss parks it again (it ran out of tries long ago); it was moved once, so it stays.
    let (st, r) = wrap(
        &h,
        w.rep_a,
        called,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        retry_of(&h, called).await,
        (6, None, true, Some(w.rep_a.as_uuid()))
    );
    assert_eq!(moves_asked(&h).await, 0);
}

// ---------------------------------------------------------------------------------------------
// Round 3, 2.5 (data #7): Change outcome follows the wrap-up's rules
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn changing_an_outcome_keeps_the_count_and_a_new_miss_counts_once(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let latest = async |p: SalesPersonId| -> uuid::Uuid {
        sqlx::query_scalar(
            "select id from app.sales_timeline where person_id = $1 order by at desc, id desc \
             limit 1",
        )
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
    };
    let change = async |entry: uuid::Uuid, body: Value| {
        let (st, b) = send(
            &h,
            w.rep_a,
            Method::PATCH,
            &format!("/api/sales/timeline/{entry}"),
            Some(body),
        )
        .await;
        assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    };
    // An untouched lead at 2 tries misses and gets a day (try 3); the rep corrects the day.
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Counted Lead",
        "NR",
        "tries = 2, last_try_at = '2026-12-04 10:00+05:30'",
    )
    .await;
    h.clock.set(ist((2026, 12, 7), 10, 0));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false,
                "status": { "code": "CB", "follow_up_on": "2026-12-08" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(retry_of(&h, p).await.0, 3);
    change(
        latest(p).await,
        json!({ "status": { "code": "CB", "follow_up_on": "2026-12-09" } }),
    )
    .await;
    assert_eq!(
        retry_of(&h, p).await,
        (3, None, false, Some(w.rep_a.as_uuid())),
        "the try is still counted (B1)"
    );
    assert_eq!(
        status_and_day(&h, p).await,
        ("NR".to_string(), NaiveDate::from_ymd_opt(2026, 12, 9))
    );
    // A miss, then an answered call the same morning that the rep changes into a miss: kept, but
    // not counted again (D11).
    let q = person_with(&h, &w, Some(w.rep_a), "Twice Called", "FU", "").await;
    h.clock.set(ist((2026, 12, 7), 10, 5));
    let (st, _) = wrap(
        &h,
        w.rep_a,
        q,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    h.clock.set(ist((2026, 12, 7), 10, 45));
    let (st, _) = wrap(
        &h,
        w.rep_a,
        q,
        json!({ "source": "phone", "connected": true,
                "status": { "code": "CB", "follow_up_on": "2026-12-10" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    change(latest(q).await, json!({ "connected": false })).await;
    let counted: Vec<bool> = sqlx::query_scalar(
        "select counted from app.sales_calls where person_id = $1 order by started_at",
    )
    .bind(q.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(counted, vec![true, false]);
    assert_eq!(retry_of(&h, q).await.0, 1, "one try this morning");
}

// ---------------------------------------------------------------------------------------------
// Round 3, 2.6 (sdr #5, tc #1, tc #2): "Later today" logged by hand is the server's rule
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn later_today_logged_by_hand_follows_the_studios_setting_and_the_reps_days(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // The sales manager sets Later today to 2 hours (not the default 3).
    let (st, b) = send(
        &h,
        w.lead,
        Method::PUT,
        "/api/sales/settings/follow-ups",
        Some(
            json!({ "later_today_hours": 2, "whatsapp_template": "cgi_call_followup",
                     "closer_id": null }),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let later = json!({ "code": "CB", "later_today": true, "log_outcome": true });
    let day = async |p: SalesPersonId| -> (Option<NaiveDate>, Option<NaiveTime>) {
        sqlx::query_as("select follow_up_on, follow_up_time from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap()
    };
    let hm = |h: u32, m: u32| NaiveTime::from_hms_opt(h, m, 0);
    // Wednesday 10:07: back at 12:07, as a call (it is the rep's call from their phone).
    let fresh = person_with(&h, &w, Some(w.rep_a), "Fresh Lead", "FU", "").await;
    h.clock.set(ist((2026, 12, 9), 10, 7));
    by_hand(&h, w.rep_a, fresh, later.clone()).await;
    assert_eq!(
        day(fresh).await,
        (NaiveDate::from_ymd_opt(2026, 12, 9), hm(12, 7))
    );
    // Logged again (CB on a CB lead, now a call of its own: round 4, 1.3): the same rule.
    h.clock.set(ist((2026, 12, 9), 11, 0));
    by_hand(&h, w.rep_a, fresh, later.clone()).await;
    assert_eq!(
        day(fresh).await,
        (NaiveDate::from_ymd_opt(2026, 12, 9), hm(13, 0))
    );
    // Saturday 16:00, the rep works Monday to Friday: Monday at the start of the day.
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value, updated_at) \
         values ($1, $2, 'day.rep', $3, now()) \
         on conflict (user_id, key) do update set value = excluded.value",
    )
    .bind(w.studio.as_uuid())
    .bind(w.rep_a.as_uuid())
    .bind(json!({ "target": 50, "working_days": [1, 2, 3, 4, 5], "time_zone": "Asia/Kolkata" }))
    .execute(&h.db.admin)
    .await
    .unwrap();
    let saturday = person_with(&h, &w, Some(w.rep_a), "Saturday Lead", "FU", "").await;
    h.clock.set(ist((2026, 12, 12), 16, 0));
    by_hand(&h, w.rep_a, saturday, later.clone()).await;
    assert_eq!(
        day(saturday).await,
        (NaiveDate::from_ymd_opt(2026, 12, 14), hm(9, 0))
    );
    // Only a call-back can be "Later today".
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{saturday}/status"),
        Some(json!({ "code": "MB", "later_today": true, "follow_up_on": "2026-12-20" })),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("later_today_is_a_call_back")
        )
    );
}

// ---------------------------------------------------------------------------------------------
// Round 3, 2.7 (data #8.4): a meeting saved again is not another meeting on the board
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_saved_again_counts_once_on_the_board(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Meeting Lead", "FU", "").await;
    h.clock.set(ist((2026, 12, 7), 10, 0));
    by_hand(
        &h,
        w.rep_a,
        p,
        json!({ "code": "MS", "meeting_at": "2026-12-10T05:30:00Z",
                "email": "meeting.lead@brightleaf.example" }),
    )
    .await;
    // A new time from the status cell an hour later: MS to MS.
    h.clock.set(ist((2026, 12, 7), 11, 0));
    by_hand(
        &h,
        w.rep_a,
        p,
        json!({ "code": "MS", "meeting_at": "2026-12-11T05:30:00Z" }),
    )
    .await;
    let status_entries: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_timeline where person_id = $1 and kind = 'status' \
           and data ->> 'from' = 'MS' and data ->> 'to' = 'MS'",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        status_entries, 1,
        "the second save is an MS to MS status entry"
    );
    assert_eq!(
        board_rep(&board(&h, w.lead).await, w.rep_a)["meetings_week"],
        1
    );
}

// ---------------------------------------------------------------------------------------------
// Round 3, 2.10 (tc #5): B1 through a lead's whole run of misses
// ---------------------------------------------------------------------------------------------

/// (tries, a retry date, parked, owner, moves asked for)
async fn run_state(h: &Harness, p: SalesPersonId) -> (i32, bool, bool, Option<uuid::Uuid>, i64) {
    let (tries, next, parked, owner) = retry_of(h, p).await;
    (tries, next.is_some(), parked, owner, moves_asked(h).await)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn b1_a_kept_count_parks_at_the_next_miss_and_a_close_or_cover_counts_as_it_should(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    let a = Some(w.rep_a.as_uuid());
    let miss = json!({ "source": "phone", "connected": false });
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Kept Count",
        "NR",
        "tries = 3, last_try_at = '2026-12-04 10:00+05:30'",
    )
    .await;
    // Monday: try 4, then a second miss the same morning, which counts no try (D11).
    h.clock.set(ist((2026, 12, 7), 10, 0));
    let (st, _) = wrap(&h, w.rep_a, p, miss.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(run_state(&h, p).await, (4, true, false, a, 0));
    h.clock.set(ist((2026, 12, 7), 11, 0));
    let (st, _) = wrap(&h, w.rep_a, p, miss.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(run_state(&h, p).await, (4, true, false, a, 0));
    // Tuesday: a miss, and the rep moves it on to Mail brochure: the try counts and the count is
    // kept (B1), with no retry; a qualified lead is never parked.
    h.clock.set(ist((2026, 12, 8), 10, 0));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false,
                "status": { "code": "MB", "follow_up_on": "2026-12-10",
                            "email": "kept.count@brightleaf.example" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(run_state(&h, p).await, (5, false, false, a, 0));
    // No response by hand on it now changes nothing but the record of the miss (2.1).
    h.clock.set(ist((2026, 12, 8), 15, 0));
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    assert_eq!(status_and_day(&h, p).await.0, "MB");
    assert_eq!(run_state(&h, p).await, (5, false, false, a, 0));
    // Back to No response from the call card: no try (it was qualified), the count still kept.
    h.clock.set(ist((2026, 12, 9), 10, 0));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false, "status": { "code": "NR" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(status_and_day(&h, p).await.0, "NR");
    assert_eq!(run_state(&h, p).await, (5, false, false, a, 0));
    // So its very next miss parks it and asks for a move.
    h.clock.set(ist((2026, 12, 10), 10, 0));
    let (st, r) = wrap(&h, w.rep_a, p, miss.clone()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(run_state(&h, p).await, (6, false, true, a, 1));

    // A miss, then a close: nothing left to try.
    let closed = person_with(&h, &w, Some(w.rep_a), "Closed Lead", "FU", "").await;
    h.clock.set(ist((2026, 12, 10), 10, 10));
    let (st, _) = wrap(&h, w.rep_a, closed, miss.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(run_state(&h, closed).await, (1, true, false, a, 1));
    h.clock.set(ist((2026, 12, 10), 15, 0));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        closed,
        json!({ "source": "phone", "connected": false,
                "status": { "code": "NI", "lost_reason": "Not interested" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(run_state(&h, closed).await, (0, false, false, a, 1));

    // A covering rep's miss counts on the lead, which stays its owner's.
    // (Due in the cover: a covering rep sees only the leads due while it lasts.)
    let covered = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Covered Lead",
        "NR",
        "tries = 1, last_try_at = '2026-12-09 10:00+05:30', \
         next_try_at = '2026-12-10 09:00+05:30'",
    )
    .await;
    let (st, b) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/cover",
        Some(json!({ "covered_rep": w.rep_a, "covering_rep": w.rep_b,
                     "from_on": "2026-12-10", "to_on": "2026-12-11" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let (st, r) = wrap(&h, w.rep_b, covered, miss.clone()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(run_state(&h, covered).await, (2, true, false, a, 1));
}

// ---------------------------------------------------------------------------------------------
// Round 3, 2.10 (tc #16; B6): any rep, and the sales manager, may turn Do not contact off
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_who_does_not_own_the_lead_and_the_manager_turn_do_not_contact_off(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Blocked Lead",
        "CB",
        "do_not_contact = true, follow_up_on = '2026-12-08'",
    )
    .await;
    // Rina covers Ravi this week: she sees his lead (due in the cover) but does not own it.
    h.clock.set(ist((2026, 12, 7), 10, 0));
    let (st, b) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/cover",
        Some(json!({ "covered_rep": w.rep_a, "covering_rep": w.rep_b,
                     "from_on": "2026-12-07", "to_on": "2026-12-11" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let set = async |who: UserId, on: bool| {
        let (st, before) = send(
            &h,
            who,
            Method::GET,
            &format!("/api/sales/people/{p}"),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{before}");
        let (st, b) = send(
            &h,
            who,
            Method::PATCH,
            &format!("/api/sales/people/{p}"),
            Some(json!({ "updated_at": before["updated_at"], "do_not_contact": on })),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{b}");
    };
    set(w.rep_b, false).await;
    h.clock.set(h.clock.now() + chrono::Duration::minutes(1));
    set(w.rep_a, true).await;
    h.clock.set(h.clock.now() + chrono::Duration::minutes(1));
    set(w.lead, false).await;
    let entries: Vec<(String, Option<uuid::Uuid>)> = sqlx::query_as(
        "select summary, actor_id from app.sales_timeline \
         where person_id = $1 and kind = 'change' and data ->> 'field' = 'do_not_contact' \
         order by at, id",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        entries,
        vec![
            (
                "Do not contact turned off".to_string(),
                Some(w.rep_b.as_uuid())
            ),
            (
                "Do not contact turned on".to_string(),
                Some(w.rep_a.as_uuid())
            ),
            (
                "Do not contact turned off".to_string(),
                Some(w.lead.as_uuid())
            ),
        ]
    );
    let audited: Vec<(Option<uuid::Uuid>, Value)> = sqlx::query_as(
        "select actor_user_id, data from app.audit_events \
         where action = 'sales.contact_flag_changed' and target_id = $1 order by at, id",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        audited,
        vec![
            (
                Some(w.rep_b.as_uuid()),
                json!({ "field": "do_not_contact", "from": true, "to": false })
            ),
            (
                Some(w.rep_a.as_uuid()),
                json!({ "field": "do_not_contact", "from": false, "to": true })
            ),
            (
                Some(w.lead.as_uuid()),
                json!({ "field": "do_not_contact", "from": true, "to": false })
            ),
        ]
    );
    let blocked: bool =
        sqlx::query_scalar("select do_not_contact from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert!(!blocked);
}

// ---------------------------------------------------------------------------------------------
// Round 4, 1.1 (sdr #1, reg #1): a plain miss on the call-back day spends it
// ---------------------------------------------------------------------------------------------

/// The latest history entry of `p`.
async fn latest_entry(h: &Harness, p: SalesPersonId) -> uuid::Uuid {
    sqlx::query_scalar(
        "select id from app.sales_timeline where person_id = $1 order by at desc, id desc limit 1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

/// Change the latest outcome of `p` (as `who`).
async fn change_latest(h: &Harness, who: UserId, p: SalesPersonId, body: Value) {
    let entry = latest_entry(h, p).await;
    let (st, b) = send(
        h,
        who,
        Method::PATCH,
        &format!("/api/sales/timeline/{entry}"),
        Some(body),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_plain_miss_on_the_call_back_day_hands_the_lead_back_to_the_retry_rule(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let call_back_tuesday = json!({ "source": "phone", "connected": false,
                                    "status": { "code": "CB", "follow_up_on": "2026-12-08" } });
    let wrapped = person_with(&h, &w, Some(w.rep_a), "Spent Day", "FU", "").await;
    let changed = person_with(&h, &w, Some(w.rep_a), "Changed Day", "FU", "").await;
    // Monday: no answer, "Call back on… Tuesday" (B9: NR with the day, no retry).
    h.clock.set(ist((2026, 12, 7), 10, 0));
    for p in [wrapped, changed] {
        let (st, r) = wrap(&h, w.rep_a, p, call_back_tuesday.clone()).await;
        assert_eq!(st, StatusCode::OK, "{r}");
    }
    // Tuesday: no answer again, a plain miss. The second lead's call is first logged as answered
    // by mistake, then changed to No answer.
    h.clock.set(ist((2026, 12, 8), 10, 0));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        wrapped,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let (st, r) = wrap(
        &h,
        w.rep_a,
        changed,
        json!({ "source": "phone", "connected": true,
                "status": { "code": "CB", "follow_up_on": "2026-12-10" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    change_latest(&h, w.rep_a, changed, json!({ "connected": false })).await;
    let mut retries = Vec::new();
    for p in [wrapped, changed] {
        assert_eq!(
            status_and_day(&h, p).await,
            ("NR".to_string(), None),
            "the call-back day is spent"
        );
        let (tries, next, parked, owner) = retry_of(&h, p).await;
        assert_eq!((tries, parked, owner), (2, false, Some(w.rep_a.as_uuid())));
        retries.push(next.expect("a retry by the rule"));
    }
    // On the retry day the lead is under Try again, not late under Priority.
    for (p, next) in [wrapped, changed].into_iter().zip(retries) {
        h.clock.set(next);
        let (st, t) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
        assert_eq!(st, StatusCode::OK, "{t}");
        let name = if p == wrapped {
            "Spent Day"
        } else {
            "Changed Day"
        };
        assert!(!names(&t, "due").contains(&name.to_string()), "{t}");
        assert!(names(&t, "retry").contains(&name.to_string()), "{t}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_miss_before_the_call_back_day_keeps_the_day(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Early Miss", "FU", "").await;
    h.clock.set(ist((2026, 12, 7), 10, 0));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false,
                "status": { "code": "CB", "follow_up_on": "2026-12-10" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    // Tuesday, before Thursday's call-back: the day the rep set stays.
    h.clock.set(ist((2026, 12, 8), 10, 0));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        status_and_day(&h, p).await,
        ("NR".to_string(), NaiveDate::from_ymd_opt(2026, 12, 10))
    );
}

// ---------------------------------------------------------------------------------------------
// Round 4, 1.2 (sdr #2): after a miss, "Call back on…" never changes a qualified lead's status
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn call_back_after_a_miss_keeps_a_qualified_leads_status_meeting_and_reminders(pool: PgPool) {
    let (h, w) = setup(pool).await;
    h.clock.set(ist((2026, 12, 9), 10, 0));
    let ms = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Meeting Lead",
        "MS",
        "meeting_at = '2026-12-10 15:00+05:30'",
    )
    .await;
    // A meeting Google confirmed, for Thursday, with a reminder still to go.
    sqlx::query(
        "with m as ( \
           insert into app.sales_meetings \
             (studio_id, person_id, rep_id, at, minutes, created_at, confirmed_at) \
           select studio_id, id, $2, '2026-12-10 15:00+05:30', 30, now(), now() \
           from app.sales_people where id = $1 returning id, studio_id, at) \
         insert into app.sales_meeting_reminders \
           (studio_id, meeting_id, reminder_key, channel, label, due_at, meeting_at, state, \
            created_at, updated_at) \
         select studio_id, id, 'on-the-day', 'email', 'On the day', \
           '2026-12-10 09:00+05:30', at, 'pending', now(), now() from m",
    )
    .bind(ms.as_uuid())
    .bind(w.rep_a.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let dc = person_with(&h, &w, Some(w.rep_a), "Closer Lead", "DC", "").await;
    // Wednesday: the rep rings to confirm, no answer, "Call back on… Thursday".
    for p in [ms, dc] {
        let (st, r) = wrap(
            &h,
            w.rep_a,
            p,
            json!({ "source": "phone", "connected": false,
                    "status": { "code": "CB", "follow_up_on": "2026-12-10" } }),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{r}");
    }
    for (p, code, lane) in [(ms, "MS", "meeting"), (dc, "DC", "working")] {
        let (status, now_lane, on, action): (String, String, Option<NaiveDate>, Option<String>) =
            sqlx::query_as(
                "select status, lane, follow_up_on, follow_up_action from app.sales_people \
                 where id = $1",
            )
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
        assert_eq!(
            (status.as_str(), now_lane.as_str()),
            (code, lane),
            "a miss never changes a qualified lead's status"
        );
        assert_eq!(
            (on, action.as_deref()),
            (NaiveDate::from_ymd_opt(2026, 12, 10), Some("call")),
            "only the next action is set"
        );
        assert_eq!(
            retry_of(&h, p).await,
            (0, None, false, Some(w.rep_a.as_uuid())),
            "no try counted, the rep keeps it"
        );
    }
    let meeting_at: Option<DateTime<Utc>> =
        sqlx::query_scalar("select meeting_at from app.sales_people where id = $1")
            .bind(ms.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(meeting_at, Some(ist((2026, 12, 10), 15, 0)));
    let (cancelled, pending): (i64, i64) = sqlx::query_as(
        "select count(*) filter (where r.state = 'cancelled'), \
                count(*) filter (where r.state = 'pending' and r.reminder_key = 'on-the-day') \
         from app.sales_meeting_reminders r join app.sales_meetings m on m.id = r.meeting_id \
         where m.person_id = $1",
    )
    .bind(ms.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (cancelled, pending > 0),
        (0, true),
        "the client's reminders still go"
    );
}

// ---------------------------------------------------------------------------------------------
// Round 4, 1.4 (reg #2, tc #14): No response by hand on a closed lead reopens it
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_response_by_hand_reopens_a_closed_lead_and_keeps_a_qualified_one(pool: PgPool) {
    let (h, w) = setup(pool).await;
    h.clock.set(ist((2026, 12, 9), 10, 0));
    let ni = person_with(&h, &w, Some(w.rep_a), "Closed Lead", "NI", "").await;
    by_hand(&h, w.rep_a, ni, json!({ "code": "NR" })).await;
    let (status, lane): (String, String) =
        sqlx::query_as("select status, lane from app.sales_people where id = $1")
            .bind(ni.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (status.as_str(), lane.as_str()),
        ("NR", "working"),
        "reopened at No response"
    );
    // A DC lead with an answered call 5 minutes ago: that call stands, nothing else.
    let dc = person_with(&h, &w, Some(w.rep_a), "Answered Lead", "DC", "").await;
    {
        let mut c = h.db.admin.acquire().await.unwrap();
        fx::call(
            &mut c,
            dc,
            w.rep_a,
            "answered",
            h.clock.now() - chrono::Duration::minutes(5),
        )
        .await
        .unwrap();
    }
    by_hand(&h, w.rep_a, dc, json!({ "code": "NR" })).await;
    assert_eq!(status_and_day(&h, dc).await.0, "DC");
    assert_eq!(
        retry_of(&h, dc).await,
        (0, None, false, Some(w.rep_a.as_uuid()))
    );
    let calls: i64 =
        sqlx::query_scalar("select count(*) from app.sales_calls where person_id = $1")
            .bind(dc.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(calls, 1, "no second call");
    // A DC lead with only an office line: saved, and the status stays.
    let landline = person_with(&h, &w, Some(w.rep_a), "Office Lead", "DC", "").await;
    admin_exec(
        &h,
        "update app.sales_phones set usable = false where person_id = $1",
        landline,
    )
    .await;
    by_hand(&h, w.rep_a, landline, json!({ "code": "NR" })).await;
    assert_eq!(status_and_day(&h, landline).await.0, "DC");
    assert_eq!(
        retry_of(&h, landline).await,
        (0, None, false, Some(w.rep_a.as_uuid()))
    );
}

// ---------------------------------------------------------------------------------------------
// Round 4, 1.5 (data #5, data #11): Change outcome judges the try by the call's own time
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn changing_yesterdays_miss_judges_its_try_by_the_calls_time(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Monday Lead", "FU", "").await;
    let miss = json!({ "source": "phone", "connected": false });
    // Monday 10:00 and 10:30: two misses, one try (the second is not counted).
    h.clock.set(ist((2026, 12, 7), 10, 0));
    let (st, _) = wrap(&h, w.rep_a, p, miss.clone()).await;
    assert_eq!(st, StatusCode::OK);
    h.clock.set(ist((2026, 12, 7), 10, 30));
    let (st, _) = wrap(&h, w.rep_a, p, miss.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(retry_of(&h, p).await.0, 1);
    // Tuesday 09:00: the rep changes the 10:30 entry to "No answer + Call back Wednesday".
    h.clock.set(ist((2026, 12, 8), 9, 0));
    change_latest(
        &h,
        w.rep_a,
        p,
        json!({ "connected": false,
                "status": { "code": "CB", "follow_up_on": "2026-12-09" } }),
    )
    .await;
    let (tries, last_try_at): (i32, Option<DateTime<Utc>>) =
        sqlx::query_as("select tries, last_try_at from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (tries, last_try_at),
        (1, Some(ist((2026, 12, 7), 10, 30))),
        "still Monday morning's one try"
    );
    assert_eq!(
        status_and_day(&h, p).await,
        ("NR".to_string(), NaiveDate::from_ymd_opt(2026, 12, 9))
    );
    // A real miss on Tuesday morning is that morning's try.
    h.clock.set(ist((2026, 12, 8), 9, 30));
    let (st, _) = wrap(&h, w.rep_a, p, miss.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(retry_of(&h, p).await.0, 2);
    let counted: Vec<bool> = sqlx::query_scalar(
        "select counted from app.sales_calls where person_id = $1 order by started_at",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(counted, vec![true, false, true]);

    // Round 5, 1.8 (tc #14): the try is judged by the call's time, but the next try is planned
    // from the edit's now. Monday 10:30, an answered call-back; Tuesday 09:00 it is changed into
    // a miss: one try, and the retry is two working days from Tuesday morning (Thursday 14:30),
    // not from Monday's call (Wednesday 14:30).
    let q = person_with(&h, &w, Some(w.rep_a), "Tuesday Edit", "FU", "").await;
    h.clock.set(ist((2026, 12, 7), 10, 30));
    let (st, _) = wrap(
        &h,
        w.rep_a,
        q,
        json!({ "source": "phone", "connected": true,
                "status": { "code": "CB", "follow_up_on": "2026-12-10" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    h.clock.set(ist((2026, 12, 8), 9, 0));
    change_latest(&h, w.rep_a, q, json!({ "connected": false })).await;
    let (tries, next, parked, _) = retry_of(&h, q).await;
    assert_eq!(
        (tries, next, parked),
        (1, Some(ist((2026, 12, 10), 14, 30)), false),
        "planned from the edit's now"
    );
}

/// Every name on the rep's Today, whatever the section.
fn on_today(t: &Value) -> Vec<String> {
    t["sections"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|s| s["items"].as_array().unwrap().iter())
        .map(|i| i["name"].as_str().unwrap().to_string())
        .collect()
}

/// Round 5, 1.8 (tc #14): the call-back day is the lead's own. A lead in London called back on
/// Tuesday: a miss at 03:00 IST on Tuesday (21:30 on Monday in London) keeps the day; one at
/// 15:00 IST on Tuesday (09:30 in London) spends it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_plain_miss_on_the_call_back_day_in_london(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "London Lead",
        "FU",
        "time_zone = 'Europe/London'",
    )
    .await;
    let miss = json!({ "source": "phone", "connected": false });
    // Monday 15:00 IST (09:30 in London): no answer, "Call back on… Tuesday".
    h.clock.set(ist((2026, 12, 7), 15, 0));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false,
                "status": { "code": "CB", "follow_up_on": "2026-12-08" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let tuesday = NaiveDate::from_ymd_opt(2026, 12, 8);
    // 03:00 IST on Tuesday is still Monday evening in London: the day stays.
    h.clock.set(ist((2026, 12, 8), 3, 0));
    let (st, r) = wrap(&h, w.rep_a, p, miss.clone()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(status_and_day(&h, p).await, ("NR".to_string(), tuesday));
    assert_eq!(
        retry_of(&h, p).await.0,
        2,
        "Monday afternoon's try in London"
    );
    // 15:00 IST on Tuesday is Tuesday morning in London: the call-back is spent.
    h.clock.set(ist((2026, 12, 8), 15, 0));
    let (st, r) = wrap(&h, w.rep_a, p, miss).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(status_and_day(&h, p).await, ("NR".to_string(), None));
    let (tries, next, _, _) = retry_of(&h, p).await;
    assert_eq!((tries, next.is_some()), (3, true));
}

/// Round 5, 1.5 (sdr #1): a second miss in the same half-day on a call-back due today is no try,
/// so it does not spend the call-back either: the lead keeps its day and stays on Today, instead
/// of being left at NR with no date and no retry. A miss in the next half-day spends it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_miss_in_the_half_day_keeps_a_call_back_due_today(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Twice Missed", "FU", "").await;
    let miss = json!({ "source": "phone", "connected": false });
    let monday = NaiveDate::from_ymd_opt(2026, 12, 7);
    // 10:00: no answer, "Call back on… today" (B9: NR with today, the try counts, no retry).
    h.clock.set(ist((2026, 12, 7), 10, 0));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false,
                "status": { "code": "CB", "follow_up_on": "2026-12-07" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(status_and_day(&h, p).await, ("NR".to_string(), monday));
    // 11:30: no answer again, a plain miss in the same morning.
    h.clock.set(ist((2026, 12, 7), 11, 30));
    let (st, r) = wrap(&h, w.rep_a, p, miss.clone()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        status_and_day(&h, p).await,
        ("NR".to_string(), monday),
        "the call-back stays"
    );
    assert_eq!(retry_of(&h, p).await.0, 1, "no second try in the half-day");
    let (st, t) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    assert_eq!(st, StatusCode::OK, "{t}");
    assert!(
        on_today(&t).contains(&"Twice Missed".to_string()),
        "still on Today: {t}"
    );
    // 15:00: a miss in the afternoon is a try, and spends the call-back.
    h.clock.set(ist((2026, 12, 7), 15, 0));
    let (st, r) = wrap(&h, w.rep_a, p, miss).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(status_and_day(&h, p).await, ("NR".to_string(), None));
    let (tries, next, _, _) = retry_of(&h, p).await;
    assert_eq!((tries, next.is_some()), (2, true));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_portal_call_changed_into_a_repeat_miss_still_counts(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_with(&h, &w, Some(w.rep_a), "Portal Lead", "FU", "").await;
    h.clock.set(ist((2026, 12, 7), 10, 5));
    let (st, _) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    // A call through the portal the same morning, answered, then changed to No answer.
    h.clock.set(ist((2026, 12, 7), 10, 45));
    let call = {
        let mut c = h.db.admin.acquire().await.unwrap();
        fx::call(&mut c, p, w.rep_a, "answered", ist((2026, 12, 7), 10, 40))
            .await
            .unwrap()
    };
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "call_id": call, "source": "browser", "connected": true,
                "status": { "code": "CB", "follow_up_on": "2026-12-10" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    change_latest(&h, w.rep_a, p, json!({ "connected": false })).await;
    let counted: Vec<(String, bool)> = sqlx::query_as(
        "select source, counted from app.sales_calls where person_id = $1 order by started_at",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        counted,
        vec![("phone".to_string(), true), ("browser".to_string(), true)],
        "a portal dial always counts"
    );
    assert_eq!(retry_of(&h, p).await.0, 1, "one try this morning");
}

// ---------------------------------------------------------------------------------------------
// Round 4, 1.6 (tc #6): "Later today" by hand on a colleague's lead is on the owner's clock
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn later_today_logged_by_the_manager_lands_on_the_owners_clock(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // Rep A works from London.
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value, updated_at) \
         values ($1, $2, 'day.rep', $3, now()) \
         on conflict (user_id, key) do update set value = excluded.value",
    )
    .bind(w.studio.as_uuid())
    .bind(w.rep_a.as_uuid())
    .bind(json!({ "target": 50, "working_days": [1, 2, 3, 4, 5], "time_zone": "Europe/London" }))
    .execute(&h.db.admin)
    .await
    .unwrap();
    // One lead the manager's save makes a call of, one with no number (no call).
    let called = person_with(&h, &w, Some(w.rep_a), "London Lead", "FU", "").await;
    let unnumbered = person_with(&h, &w, Some(w.rep_a), "Numberless Lead", "FU", "").await;
    admin_exec(
        &h,
        "delete from app.sales_phones where person_id = $1",
        unnumbered,
    )
    .await;
    // Wednesday 08:30 in India is 03:00 in London: back at London's 09:00 that day, not 11:30.
    h.clock.set(ist((2026, 12, 9), 8, 30));
    for p in [called, unnumbered] {
        by_hand(
            &h,
            w.lead,
            p,
            json!({ "code": "CB", "later_today": true, "log_outcome": true }),
        )
        .await;
        let day: (Option<NaiveDate>, Option<NaiveTime>) = sqlx::query_as(
            "select follow_up_on, follow_up_time from app.sales_people where id = $1",
        )
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
        assert_eq!(
            day,
            (
                NaiveDate::from_ymd_opt(2026, 12, 9),
                NaiveTime::from_hms_opt(9, 0, 0)
            )
        );
    }
}
