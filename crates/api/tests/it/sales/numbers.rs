//! Lane H: the numbers and their CSV (design §9.5).

use axum::http::{Method, StatusCode};
use chrono::{DateTime, TimeZone, Utc};
use db::sales::testing as fx;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use domain::sales::status::SetStatus;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

fn at(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h, m, 0).unwrap()
}

fn nov(day: u32, h: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, day, h, 0, 0).unwrap()
}

async fn status(
    h: &Harness,
    rep: UserId,
    person: SalesPersonId,
    code: &str,
    reason: Option<&str>,
    now: DateTime<Utc>,
) {
    db::tx::with_user(&h.db.app, rep, async |c| {
        db::sales::people::set_status(
            c,
            rep,
            person,
            &SetStatus {
                code: code.into(),
                follow_up_on: None,
                follow_up_time: None,
                meeting_at: (code == "MS").then(|| now + chrono::Duration::days(3)),
                meeting_remarks: None,
                lost_reason: reason.map(String::from),
                ..Default::default()
            },
            now,
        )
        .await
    })
    .await
    .unwrap();
}

async fn get(h: &Harness, user: UserId, uri: &str) -> (StatusCode, Value) {
    let s = h.session_for(user).await;
    let res = h.call(Method::GET, uri, Some(&s), None).await;
    (res.status(), body_json(res).await)
}

fn row<'a>(b: &'a Value, label: &str) -> &'a Value {
    b["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["label"] == label)
        .unwrap_or_else(|| panic!("no row {label}: {b}"))
}

const RANGE: &str = "from=2026-11-01&to=2026-12-31";

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn by_rep_adds_up_to_the_totals(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let ca = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let cb = fx::company(&mut c, w.studio, Some(w.rep_b), "Beta")
        .await
        .unwrap();
    let pa = fx::person(&mut c, ca, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    let pb = fx::person(&mut c, cb, "Bela", "UNKNOWN", Some("+919800000002"))
        .await
        .unwrap();
    fx::call(&mut c, pa, w.rep_a, "answered", at(1, 5, 0))
        .await
        .unwrap();
    fx::call(&mut c, pa, w.rep_a, "answered", at(1, 6, 0))
        .await
        .unwrap();
    fx::call(&mut c, pa, w.rep_a, "no_answer", at(1, 7, 0))
        .await
        .unwrap();
    fx::call(&mut c, pb, w.rep_b, "answered", at(1, 5, 0))
        .await
        .unwrap();
    fx::call(&mut c, pb, w.rep_b, "busy", at(1, 6, 0))
        .await
        .unwrap();
    // An incoming call is not a dial.
    sqlx::query(
        "update app.sales_calls set direction = 'in' where person_id = $1 and result = 'busy'",
    )
    .bind(pb.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);
    status(&h, w.rep_a, pa, "MS", None, at(1, 8, 0)).await;
    status(&h, w.rep_b, pb, "DC", None, at(1, 8, 0)).await;
    let (st, b) = get(&h, w.lead, &format!("/api/sales/numbers?by=rep&{RANGE}")).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let a = row(&b, "Ravi Rep");
    assert_eq!(
        (a["dials"].as_i64(), a["pickups"].as_i64()),
        (Some(3), Some(2))
    );
    assert_eq!(a["people_called"], 1);
    assert_eq!(a["meetings"], 1);
    assert_eq!(a["talk_minutes"], 2); // two answered calls of 50 s each, rounded to minutes
    let r = row(&b, "Rina Rep");
    assert_eq!(
        (r["dials"].as_i64(), r["pickups"].as_i64()),
        (Some(1), Some(1))
    );
    assert_eq!(r["discovery_done"], 1);
    let t = &b["totals"];
    assert_eq!(t["dials"], 4);
    assert_eq!(t["pickups"], 3);
    assert_eq!(t["meetings"], 1);
    assert_eq!(t["discovery_done"], 1);
    assert_eq!(b["by"], "rep");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn by_list_gives_per_100_people(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let mut hot = Vec::new();
    for i in 0..4 {
        let p = fx::person(
            &mut c,
            co,
            &format!("Hot {i}"),
            "UNKNOWN",
            Some(&format!("+91980000000{i}")),
        )
        .await
        .unwrap();
        sqlx::query("update app.sales_people set list_id = $2 where id = $1")
            .bind(p.as_uuid())
            .bind(w.list_hot.as_uuid())
            .execute(&mut *c)
            .await
            .unwrap();
        hot.push(p);
    }
    for p in &hot[..2] {
        fx::call(&mut c, *p, w.rep_a, "answered", at(1, 5, 0))
            .await
            .unwrap();
    }
    fx::call(&mut c, hot[2], w.rep_a, "no_answer", at(1, 5, 5))
        .await
        .unwrap();
    drop(c);
    status(&h, w.rep_a, hot[0], "MS", None, at(1, 8, 0)).await;
    let (_, b) = get(&h, w.lead, &format!("/api/sales/numbers?by=list&{RANGE}")).await;
    let r = row(&b, "Hot list");
    assert_eq!(r["pickups"], 2);
    assert_eq!(
        r["per_100_people"],
        json!({ "pickups": 50.0, "meetings": 25.0 })
    );
    // Other cuts carry no per-100 figure.
    let (_, w2) = get(&h, w.lead, &format!("/api/sales/numbers?by=rep&{RANGE}")).await;
    assert!(w2["rows"][0].get("per_100_people").is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn by_week_groups_on_monday_weeks(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    // Sunday 29 Nov (week of 23 Nov); Monday 30 Nov and Tuesday 1 Dec (one week across two months).
    fx::call(&mut c, p, w.rep_a, "no_answer", nov(29, 6))
        .await
        .unwrap();
    fx::call(&mut c, p, w.rep_a, "no_answer", nov(30, 6))
        .await
        .unwrap();
    fx::call(&mut c, p, w.rep_a, "no_answer", at(1, 6, 0))
        .await
        .unwrap();
    drop(c);
    let (_, b) = get(&h, w.lead, &format!("/api/sales/numbers?by=week&{RANGE}")).await;
    let keys: Vec<_> = b["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["key"].clone(), r["label"].clone(), r["dials"].clone()))
        .collect();
    assert_eq!(
        keys,
        vec![
            (json!("2026-11-23"), json!("2026-W48"), json!(1)),
            (json!("2026-11-30"), json!("2026-W49"), json!(2)),
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_calls_day_is_the_reps_own(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    // 20:00 UTC on 1 Dec is 01:30 on 2 Dec in Kolkata.
    fx::call(&mut c, p, w.rep_a, "no_answer", at(1, 20, 0))
        .await
        .unwrap();
    drop(c);
    let (_, one) = get(
        &h,
        w.lead,
        "/api/sales/numbers?by=week&from=2026-12-01&to=2026-12-01",
    )
    .await;
    assert_eq!(one["totals"]["dials"], 0);
    let (_, two) = get(
        &h,
        w.lead,
        "/api/sales/numbers?by=week&from=2026-12-02&to=2026-12-02",
    )
    .await;
    assert_eq!(two["totals"]["dials"], 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_sees_only_their_own_numbers(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let ca = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let cb = fx::company(&mut c, w.studio, Some(w.rep_b), "Beta")
        .await
        .unwrap();
    let pa = fx::person(&mut c, ca, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    let pb = fx::person(&mut c, cb, "Bela", "UNKNOWN", Some("+919800000002"))
        .await
        .unwrap();
    fx::call(&mut c, pa, w.rep_a, "answered", at(1, 5, 0))
        .await
        .unwrap();
    for m in 0..5 {
        fx::call(&mut c, pb, w.rep_b, "answered", at(1, 6, m))
            .await
            .unwrap();
    }
    drop(c);
    // Asking for the team, by rep, or for the other rep changes nothing.
    for q in [
        format!("by=rep&{RANGE}"),
        format!("by=list&rep_id={}&{RANGE}", w.rep_b),
        RANGE.to_string(),
    ] {
        let (st, b) = get(&h, w.rep_a, &format!("/api/sales/numbers?{q}")).await;
        assert_eq!(st, StatusCode::OK, "{q}: {b}");
        assert_eq!(b["by"], "week", "{q}");
        assert_eq!(b["totals"]["dials"], 1, "{q}");
        assert_eq!(b["rows"].as_array().unwrap().len(), 1, "{q}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reasons_are_counted_from_lost_reason(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let mut ps = Vec::new();
    for i in 0..4 {
        ps.push(
            fx::person(
                &mut c,
                co,
                &format!("P{i}"),
                "UNKNOWN",
                Some(&format!("+91980000000{i}")),
            )
            .await
            .unwrap(),
        );
    }
    drop(c);
    status(&h, w.rep_a, ps[0], "NNF", Some("Budget"), at(1, 5, 0)).await;
    status(&h, w.rep_a, ps[1], "NNF", Some("Budget"), at(1, 5, 1)).await;
    status(&h, w.rep_a, ps[2], "NNF", Some("Timing"), at(1, 5, 2)).await;
    // A closed status with no reason is not a "not going ahead".
    status(&h, w.rep_a, ps[3], "NI", None, at(1, 5, 3)).await;
    let (_, b) = get(&h, w.lead, &format!("/api/sales/numbers?by=rep&{RANGE}")).await;
    assert_eq!(
        b["reasons"],
        json!([{ "reason": "Budget", "count": 2 }, { "reason": "Timing", "count": 1 }])
    );
    assert_eq!(b["totals"]["not_going_ahead"], 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn csv_has_a_header_and_one_line_per_row_and_is_audited(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let ca = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let cb = fx::company(&mut c, w.studio, Some(w.rep_b), "Beta")
        .await
        .unwrap();
    let pa = fx::person(&mut c, ca, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    let pb = fx::person(&mut c, cb, "Bela", "UNKNOWN", Some("+919800000002"))
        .await
        .unwrap();
    fx::call(&mut c, pa, w.rep_a, "answered", at(1, 5, 0))
        .await
        .unwrap();
    fx::call(&mut c, pb, w.rep_b, "no_answer", at(1, 5, 0))
        .await
        .unwrap();
    drop(c);
    let lead = h.session_for(w.lead).await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/sales/numbers.csv?by=rep&{RANGE}"),
            Some(&lead),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        res.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/csv")
    );
    assert!(
        res.headers()["content-disposition"]
            .to_str()
            .unwrap()
            .starts_with("attachment")
    );
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let text = text.trim_start_matches('\u{feff}');
    let lines: Vec<&str> = text.trim_end().split("\r\n").collect();
    // UX review 7.2: someone in sales with no calls has a row of zeros too.
    assert_eq!(lines.len(), 4, "{text}");
    assert!(
        lines[0].starts_with("\"Rep\",\"Dials\",\"People called\""),
        "{text}"
    );
    assert!(
        lines[1].starts_with("\"Ravi Rep\",\"1\",\"1\",\"1\",\"100.0\""),
        "{text}"
    );
    assert!(
        lines[2].starts_with("\"Rina Rep\",\"1\",\"1\",\"0\",\"0.0\""),
        "{text}"
    );
    assert!(
        lines[3].starts_with("\"Lata Lead\",\"0\",\"0\",\"0\""),
        "{text}"
    );
    let audited: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'sales.exported' and actor_user_id = $1",
    )
    .bind(w.lead.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(audited, 1);
    // A rep cannot download the team's numbers.
    let rep = h.session_for(w.rep_a).await;
    let res = h
        .call(Method::GET, "/api/sales/numbers.csv", Some(&rep), None)
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_range_over_400_days_is_refused(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    drop(c);
    let (st, b) = get(
        &h,
        w.lead,
        "/api/sales/numbers?from=2025-01-01&to=2026-12-01",
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(b["error"], "range_too_long");
    let (st, b) = get(
        &h,
        w.lead,
        "/api/sales/numbers?from=2026-12-02&to=2026-12-01",
    )
    .await;
    assert_eq!(
        (st, &b["error"]),
        (StatusCode::UNPROCESSABLE_ENTITY, &json!("invalid_range"))
    );
    let (st, _) = get(&h, w.lead, "/api/sales/numbers?by=month").await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_sequential_scan_on_sales_calls_for_a_month_range(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    sqlx::query("set enable_seqscan = off")
        .execute(&mut *c)
        .await
        .unwrap();
    let src: String = sqlx::query_scalar(
        "select prosrc from pg_proc where proname = 'sales_numbers_core' and pronamespace = 'app'::regnamespace",
    )
    .fetch_one(&mut *c)
    .await
    .unwrap();
    sqlx::query(&format!("prepare q(uuid, date, date, text, uuid) as {src}"))
        .execute(&mut *c)
        .await
        .unwrap();
    for (by, rep) in [("week", None), ("rep", Some(w.rep_a.as_uuid()))] {
        let plan: Vec<String> = sqlx::query_scalar(&format!(
            "explain execute q('{}', '2026-11-01', '2026-11-30', '{by}', {})",
            w.studio.as_uuid(),
            rep.map_or("null".to_string(), |r| format!("'{r}'"))
        ))
        .fetch_all(&mut *c)
        .await
        .unwrap();
        let plan = plan.join("\n");
        for table in ["sales_calls", "sales_timeline"] {
            assert!(
                !plan.contains(&format!("Seq Scan on {table}")),
                "{by}: sequential scan on {table}:\n{plan}"
            );
            assert!(plan.contains(table), "{by}: {table} not read:\n{plan}");
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_year_of_calls_answers_fast(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    sqlx::query(
        "insert into app.sales_calls (studio_id, person_id, rep_id, direction, source, number_e164, \
           result, started_at, answered_at, ended_at, duration_s, talk_s) \
         select $1, $2, case when g % 2 = 0 then $3 else $4 end, 'out', 'browser', '+919800000001', \
           case when g % 7 = 0 then 'answered' else 'no_answer' end, \
           timestamptz '2026-01-01 00:00:00+00' + g * interval '210 seconds', null, null, 30, \
           case when g % 7 = 0 then 20 end \
         from generate_series(1, 150000) g",
    )
    .bind(w.studio.as_uuid())
    .bind(p.as_uuid())
    .bind(w.rep_a.as_uuid())
    .bind(w.rep_b.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    sqlx::query("analyze app.sales_calls")
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let s = h.session_for(w.lead).await;
    for by in ["week", "rep"] {
        let started = std::time::Instant::now();
        let res = h
            .call(
                Method::GET,
                &format!("/api/sales/numbers?by={by}&from=2026-01-01&to=2026-12-01"),
                Some(&s),
                None,
            )
            .await;
        let took = started.elapsed();
        assert_eq!(res.status(), StatusCode::OK);
        let b = body_json(res).await;
        assert!(b["totals"]["dials"].as_i64().unwrap() > 100_000, "{b}");
        assert!(took.as_millis() < 3000, "by {by} took {took:?}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_close_saved_on_the_wrap_up_card_counts_with_its_reason(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    drop(c);
    let s = h.session_for(w.rep_a).await;
    let wrap = |body: Value| {
        let h = &h;
        let s = s.clone();
        async move {
            let res = h
                .call(
                    Method::POST,
                    &format!("/api/sales/people/{p}/wrap-up"),
                    Some(&s),
                    Some(body),
                )
                .await;
            (res.status(), body_json(res).await)
        }
    };
    // A meeting set on one call's card, then the lead says no on the next call's card.
    h.clock.set(at(2, 6, 0));
    let (st, b) = wrap(json!({
        "source": "phone", "connected": true,
        "status": { "code": "MS", "email": "client@example.test", "meeting_at": "2026-12-04T06:00:00Z" },
    }))
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    h.clock.set(at(4, 7, 0));
    let (st, b) = wrap(json!({
        "source": "phone", "connected": true, "remark": "No budget this year",
        "status": { "code": "NI", "lost_reason": "Budget" },
    }))
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (_, b) = get(&h, w.lead, &format!("/api/sales/numbers?by=rep&{RANGE}")).await;
    assert_eq!(b["totals"]["meetings"], 1, "{b}");
    assert_eq!(b["totals"]["not_going_ahead"], 1, "{b}");
    assert_eq!(b["reasons"], json!([{ "reason": "Budget", "count": 1 }]));
    // The rep's own numbers say the same.
    let (_, mine) = get(&h, w.rep_a, &format!("/api/sales/numbers?{RANGE}")).await;
    assert_eq!(mine["totals"]["not_going_ahead"], 1, "{mine}");
    assert_eq!(mine["reasons"], json!([{ "reason": "Budget", "count": 1 }]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_numbers_say_when_the_data_starts_for_the_caller_or_the_rep_asked(pool: PgPool) {
    // Screen review 09: "No calls before 7 Dec".
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let ca = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let cb = fx::company(&mut c, w.studio, Some(w.rep_b), "Beta")
        .await
        .unwrap();
    let pa = fx::person(&mut c, ca, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    let pb = fx::person(&mut c, cb, "Bela", "UNKNOWN", Some("+919800000002"))
        .await
        .unwrap();
    fx::call(&mut c, pa, w.rep_a, "answered", at(7, 5, 0))
        .await
        .unwrap();
    fx::call(&mut c, pb, w.rep_b, "answered", at(3, 5, 0))
        .await
        .unwrap();
    drop(c);
    let (st, b) = get(&h, w.lead, &format!("/api/sales/numbers?by=rep&{RANGE}")).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["first_call_on"], "2026-12-03");
    let (_, b) = get(
        &h,
        w.lead,
        &format!("/api/sales/numbers?by=rep&{RANGE}&rep_id={}", w.rep_a),
    )
    .await;
    assert_eq!(b["first_call_on"], "2026-12-07");
    // A rep's is their own: never another rep's earlier day.
    let (_, b) = get(&h, w.rep_a, &format!("/api/sales/numbers?{RANGE}")).await;
    assert_eq!(b["first_call_on"], "2026-12-07");
    // No calls at all: null.
    let (_, b) = get(
        &h,
        w.lead,
        &format!("/api/sales/numbers?{RANGE}&rep_id={}", w.admin),
    )
    .await;
    assert!(b["first_call_on"].is_null());
}

/// Round 4 (data #1): a status saved again at the same status (a Book press on a lead at MS, a new
/// DC date, a closed lead's reason changed) is no new meeting, discovery call or "not going
/// ahead". Team numbers agree with the board and My numbers.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_status_saved_again_counts_once_in_team_numbers_the_board_and_my_numbers(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let met = fx::person(&mut c, co, "Met", "CB", Some("+919800000001"))
        .await
        .unwrap();
    let done = fx::person(&mut c, co, "Done", "CB", Some("+919800000002"))
        .await
        .unwrap();
    let lost = fx::person(&mut c, co, "Lost", "CB", Some("+919800000003"))
        .await
        .unwrap();
    drop(c);
    // The harness clock is 1 Dec 09:00 UTC: every change is today, for the board too.
    status(&h, w.rep_a, met, "MS", None, at(1, 5, 0)).await;
    status(&h, w.rep_a, met, "MS", None, at(1, 5, 30)).await;
    status(&h, w.rep_a, done, "DC", None, at(1, 6, 0)).await;
    status(&h, w.rep_a, done, "DC", None, at(1, 6, 30)).await;
    status(&h, w.rep_a, lost, "NI", Some("Budget"), at(1, 7, 0)).await;
    status(&h, w.rep_a, lost, "NI", Some("Timing"), at(1, 7, 30)).await;
    // The re-save writes no reason on its history entry.
    let reasons: Vec<Option<String>> = sqlx::query_scalar(
        "select data ->> 'lost_reason' from app.sales_timeline \
         where person_id = $1 and kind = 'status' order by at",
    )
    .bind(lost.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(reasons, [Some("Budget".to_string()), None]);

    let (st, b) = get(&h, w.lead, &format!("/api/sales/numbers?by=rep&{RANGE}")).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let t = &b["totals"];
    assert_eq!(
        (&t["meetings"], &t["discovery_done"], &t["not_going_ahead"]),
        (&json!(1), &json!(1), &json!(1)),
        "{b}"
    );
    assert_eq!(b["reasons"], json!([{ "reason": "Budget", "count": 1 }]));
    // The board's meetings this week.
    let (st, board) = get(&h, w.lead, "/api/sales/board").await;
    assert_eq!(st, StatusCode::OK, "{board}");
    let ravi = board["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rep_id"] == json!(w.rep_a.to_string()))
        .unwrap_or_else(|| panic!("{board}"));
    assert_eq!(ravi["meetings_week"], 1, "{board}");
    // My numbers.
    let (st, m) = get(
        &h,
        w.rep_a,
        "/api/sales/numbers/rep?from=2026-12-01&to=2026-12-01",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{m}");
    let r = &m["period"]["results"];
    assert_eq!(
        (&r["meetings_booked"], &r["discovery_done"]),
        (&json!(1), &json!(1)),
        "{m}"
    );
}

/// B17 (the owner, 26 Dec): booking a lead already at DC sets MS again, but a lead that already
/// reached DC counts no new meeting booked, and set back to DC no second discovery call: in team
/// numbers, on the board and in My numbers. A lead booked for the first time still counts.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_that_reached_dc_counts_no_second_meeting_or_discovery_call(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let again = fx::person(&mut c, co, "Again", "CB", Some("+919800000001"))
        .await
        .unwrap();
    let fresh = fx::person(&mut c, co, "Fresh", "CB", Some("+919800000002"))
        .await
        .unwrap();
    drop(c);
    // In November: booked, then the discovery call done.
    status(&h, w.rep_a, again, "MS", None, nov(20, 5)).await;
    status(&h, w.rep_a, again, "DC", None, nov(23, 5)).await;
    // Today (the harness clock is 1 Dec 09:00 UTC): the follow-up meeting is booked (MS again),
    // and done (DC again). Another lead's first meeting today still counts.
    status(&h, w.rep_a, again, "MS", None, at(1, 5, 0)).await;
    status(&h, w.rep_a, again, "DC", None, at(1, 6, 0)).await;
    status(&h, w.rep_a, fresh, "MS", None, at(1, 7, 0)).await;
    let people: String = sqlx::query_scalar("select status from app.sales_people where id = $1")
        .bind(again.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(people, "DC");

    let (st, b) = get(&h, w.lead, &format!("/api/sales/numbers?by=rep&{RANGE}")).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let t = &b["totals"];
    assert_eq!(
        (&t["meetings"], &t["discovery_done"]),
        (&json!(2), &json!(1)),
        "{b}"
    );
    let (st, b) = get(
        &h,
        w.lead,
        "/api/sales/numbers?by=rep&from=2026-12-01&to=2026-12-01",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        (&b["totals"]["meetings"], &b["totals"]["discovery_done"]),
        (&json!(1), &json!(0)),
        "{b}"
    );
    // The board's meetings this week: only the fresh lead's.
    let (st, board) = get(&h, w.lead, "/api/sales/board").await;
    assert_eq!(st, StatusCode::OK, "{board}");
    let ravi = board["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rep_id"] == json!(w.rep_a.to_string()))
        .unwrap_or_else(|| panic!("{board}"));
    assert_eq!(ravi["meetings_week"], 1, "{board}");
    // My numbers today.
    let (st, m) = get(
        &h,
        w.rep_a,
        "/api/sales/numbers/rep?from=2026-12-01&to=2026-12-01",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{m}");
    let r = &m["period"]["results"];
    assert_eq!(
        (&r["meetings_booked"], &r["discovery_done"]),
        (&json!(1), &json!(0)),
        "{m}"
    );
}

/// The meetings and discovery calls of rep A in team numbers for 1 Dec, the board's meetings this
/// week, and My numbers' for 1 Dec.
async fn counts_today(h: &Harness, w: &fx::SalesWorld) -> [Value; 5] {
    let (st, b) = get(
        h,
        w.lead,
        "/api/sales/numbers?by=rep&from=2026-12-01&to=2026-12-01",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (st, board) = get(h, w.lead, "/api/sales/board").await;
    assert_eq!(st, StatusCode::OK, "{board}");
    let ravi = board["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rep_id"] == json!(w.rep_a.to_string()))
        .cloned()
        .unwrap_or_else(|| panic!("{board}"));
    let (st, m) = get(
        h,
        w.rep_a,
        "/api/sales/numbers/rep?from=2026-12-01&to=2026-12-01",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{m}");
    let r = &m["period"]["results"];
    [
        b["totals"]["meetings"].clone(),
        b["totals"]["discovery_done"].clone(),
        ravi["meetings_week"].clone(),
        r["meetings_booked"].clone(),
        r["discovery_done"].clone(),
    ]
}

/// Round 6, 2.1 (data #1): a lead that came in already at DC (an import, the Twenty copy) has no
/// move to DC on its history. Booked (MS from DC) it counts no meeting, and set back to DC no
/// discovery call: in team numbers, on the board and in My numbers. A first booking still counts.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_that_came_in_at_dc_counts_no_meeting_or_discovery_call(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let imported = fx::person(&mut c, co, "Imported", "DC", Some("+919800000001"))
        .await
        .unwrap();
    let fresh = fx::person(&mut c, co, "Fresh", "CB", Some("+919800000002"))
        .await
        .unwrap();
    drop(c);
    let history: i64 =
        sqlx::query_scalar("select count(*) from app.sales_timeline where person_id = $1")
            .bind(imported.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(history, 0, "imported with no history");
    // Today (the harness clock is 1 Dec 09:00 UTC): the imported lead is booked, then its
    // discovery call is done again; another lead's first meeting.
    status(&h, w.rep_a, imported, "MS", None, at(1, 5, 0)).await;
    status(&h, w.rep_a, imported, "DC", None, at(1, 6, 0)).await;
    status(&h, w.rep_a, fresh, "MS", None, at(1, 7, 0)).await;
    assert_eq!(
        counts_today(&h, &w).await,
        [json!(1), json!(0), json!(1), json!(1), json!(0)]
    );
}

/// A status entry written straight into `p`'s history by rep A at `when` (a bulk change or an Undo
/// from before bulk DC was refused: the API no longer writes one).
async fn history(
    h: &Harness,
    w: &fx::SalesWorld,
    p: SalesPersonId,
    when: DateTime<Utc>,
    data: Value,
) {
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data) \
         values ($1, $2, $3, $4, 'status', 'Status', $5)",
    )
    .bind(w.studio.as_uuid())
    .bind(p.as_uuid())
    .bind(when)
    .bind(w.rep_a.as_uuid())
    .bind(data)
    .execute(&h.db.admin)
    .await
    .unwrap();
}

/// Round 7, 3.1 (reg #1, data #5): a bulk move to DC put back with Undo (`from` DC, `undo_of`),
/// or by a second bulk move, is no "reached DC": the lead's later booking counts its meeting, in
/// team numbers, on the board and in My numbers. A lead that came in at DC still books none
/// (round 6's test above).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bulk_move_to_dc_put_back_is_no_dc_reached(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let undone = fx::person(&mut c, co, "Undone", "CB", Some("+919800000001"))
        .await
        .unwrap();
    let moved_back = fx::person(&mut c, co, "Moved back", "CB", Some("+919800000002"))
        .await
        .unwrap();
    drop(c);
    let bulk = json!({ "from": "CB", "to": "DC", "bulk": true, "no_call": true });
    history(&h, &w, undone, at(1, 3, 0), bulk.clone()).await;
    let first: Uuid = sqlx::query_scalar(
        "select id from app.sales_timeline where person_id = $1 and kind = 'status'",
    )
    .bind(undone.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    history(
        &h,
        &w,
        undone,
        at(1, 4, 0),
        json!({ "from": "DC", "to": "CB", "undo_of": first }),
    )
    .await;
    history(&h, &w, moved_back, at(1, 3, 0), bulk).await;
    history(
        &h,
        &w,
        moved_back,
        at(1, 4, 0),
        json!({ "from": "DC", "to": "CB", "bulk": true, "no_call": true }),
    )
    .await;
    // Today (the harness clock is 1 Dec 09:00 UTC) both are booked.
    status(&h, w.rep_a, undone, "MS", None, at(1, 5, 0)).await;
    status(&h, w.rep_a, moved_back, "MS", None, at(1, 6, 0)).await;
    assert_eq!(
        counts_today(&h, &w).await,
        [json!(2), json!(0), json!(2), json!(2), json!(0)]
    );
}

/// Round 6, 2.3 (sdr #7): every booking is a meeting booked, the same in team numbers, on the
/// board and in My numbers: booked, a no-show, booked again counts 2 everywhere.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rebooking_after_a_no_show_counts_twice_everywhere(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Again", "CB", Some("+919800000001"))
        .await
        .unwrap();
    drop(c);
    status(&h, w.rep_a, p, "MS", None, at(1, 5, 0)).await;
    status(&h, w.rep_a, p, "NS", None, at(1, 6, 0)).await;
    status(&h, w.rep_a, p, "MS", None, at(1, 7, 0)).await;
    assert_eq!(
        counts_today(&h, &w).await,
        [json!(2), json!(0), json!(2), json!(2), json!(0)]
    );
}

/// Round 6, 2.4 (tc #9): B17 through Book itself (`POST /api/sales/meetings`, the fake
/// calendar), not only a status set by hand: a lead with MS then DC on its history, and a lead
/// that came in at DC, are booked; both are at MS, and no meeting is counted in team numbers, on
/// the board or in My numbers.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn booking_a_lead_that_reached_dc_counts_no_meeting(pool: PgPool) {
    use super::google_connect::g_harness;
    let g = g_harness(pool).await;
    let (h, w) = (&g.h, &g.w);
    let had = g
        .person(w.rep_a, "Had DC", Some("had@brightleaf.example"))
        .await;
    let imported = g
        .person(w.rep_a, "Came at DC", Some("came@brightleaf.example"))
        .await;
    sqlx::query(
        "update app.sales_people p set status = 'DC', lane = s.lane from app.sales_statuses s \
         where p.id = $1 and s.studio_id = p.studio_id and s.code = 'DC'",
    )
    .bind(imported.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    // In November: booked, then the discovery call done.
    status(h, w.rep_a, had, "MS", None, nov(20, 5)).await;
    status(h, w.rep_a, had, "DC", None, nov(23, 5)).await;
    let s = g.connected(w.rep_a, "ravi@xperie.nz").await;
    for p in [had, imported] {
        let res = g
            .req(
                Method::POST,
                "/api/sales/meetings",
                &s,
                None,
                Some(json!({ "person_id": p, "at": at(11, 10, 0), "minutes": 30 })),
            )
            .await;
        let st = res.status();
        assert_eq!(st, StatusCode::CREATED, "{}", body_json(res).await);
        let now: String = sqlx::query_scalar("select status from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
        assert_eq!(now, "MS");
    }
    assert_eq!(g.cal.events().len(), 2);
    assert_eq!(
        counts_today(h, w).await,
        [json!(0), json!(0), json!(0), json!(0), json!(0)]
    );
}
