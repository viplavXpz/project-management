//! "My numbers" (one rep's report and dashboard) and "Booked by me".

use axum::http::{Method, StatusCode};
use chrono::{DateTime, TimeZone, Utc};
use db::sales::testing as fx;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::people::{person_of, send, setup};
use crate::common::*;

fn at(day: u32, h: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h, 0, 0).unwrap()
}

async fn get(h: &Harness, who: domain::ids::UserId, uri: &str) -> (StatusCode, Value) {
    send(h, who, Method::GET, uri, None).await
}

async fn wrap(h: &Harness, who: domain::ids::UserId, p: SalesPersonId, body: Value) {
    let (st, r) = send(
        h,
        who,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        Some(body),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
}

fn count_of(statuses: &Value, code: &str) -> i64 {
    statuses
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["code"] == code)
        .unwrap_or_else(|| panic!("no line {code}: {statuses}"))["count"]
        .as_i64()
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_day_report_counts_each_call_and_lists_every_status(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "FU",
        "+919876501234",
    )
    .await;
    // Two answered calls ending in CB; then nobody answers her, which leaves her at CB; and
    // nobody answers a fresh lead, which makes it NR. All today.
    let fresh = person_of(
        &h,
        &w,
        w.rep_a,
        "Northwind",
        "Ben Cole",
        "FU",
        "+919876501235",
    )
    .await;
    for _ in 0..2 {
        wrap(
            &h,
            w.rep_a,
            p,
            json!({ "source": "phone", "connected": true,
                    "status": { "code": "CB", "follow_up_on": "2026-12-31" } }),
        )
        .await;
    }
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    wrap(
        &h,
        w.rep_a,
        fresh,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    // A status changed without a call is in no line.
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        Some(json!({ "code": "MB", "follow_up_on": "2026-12-31" })),
    )
    .await;
    assert!(st.is_success(), "{r}");

    let (st, b) = get(&h, w.rep_a, "/api/sales/numbers/rep").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let report = &b["report"];
    assert_eq!(report["dials"], 4);
    assert_eq!(report["connected"], 2);
    assert_eq!(report["unsaved"], 0);
    let lines = &report["statuses"];
    assert_eq!(count_of(lines, "CB"), 3);
    assert_eq!(count_of(lines, "NR"), 1);
    assert_eq!(count_of(lines, "MB"), 0);
    assert_eq!(count_of(lines, "CO"), 0);
    let shown: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_statuses where studio_id = $1 and not hidden",
    )
    .bind(w.studio.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(lines.as_array().unwrap().len() as i64, shown);
    assert_eq!(b["today_calls"], 4);
    assert_eq!(b["target"], 50);
    assert_eq!(b["period"]["totals"]["people_reached"], 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_status_changed_without_a_call_record_counts_as_a_call(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let mut leads = Vec::new();
    for (company, name, phone) in [
        ("Alpha", "Anu", "+919876501241"),
        ("Beta", "Bela", "+919876501242"),
        ("Gamma", "Chet", "+919876501243"),
    ] {
        leads.push(person_of(&h, &w, w.rep_a, company, name, "FU", phone).await);
    }
    let set = async |who, p: SalesPersonId, code: &str| {
        let (st, r) = send(
            &h,
            who,
            Method::POST,
            &format!("/api/sales/people/{p}/status"),
            Some(json!({ "code": code, "follow_up_on": "2026-12-31" })),
        )
        .await;
        assert!(st.is_success(), "{r}");
    };
    // A hand-set outcome is a phone call (22 Dec); a second change within 30 minutes is the
    // same call and keeps the first outcome.
    set(w.rep_a, leads[0], "CB").await;
    set(w.rep_a, leads[0], "MB").await;
    // NR: dialled, not connected.
    set(w.rep_a, leads[1], "NR").await;
    // Called through the portal and then changed: counted once, by the call.
    wrap(
        &h,
        w.rep_a,
        leads[2],
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    set(w.rep_a, leads[2], "CB").await;
    // Somebody else's change is not the rep's call.
    set(w.lead, leads[1], "NC").await;

    let (st, b) = get(&h, w.rep_a, "/api/sales/numbers/rep").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let report = &b["report"];
    assert_eq!(
        (&report["dials"], &report["connected"]),
        (&json!(3), &json!(1))
    );
    let lines = &report["statuses"];
    assert_eq!(count_of(lines, "MB"), 0);
    assert_eq!(count_of(lines, "CB"), 1);
    assert_eq!(count_of(lines, "NR"), 2);
    assert_eq!(b["today_calls"], 3);
    assert_eq!(b["period"]["totals"]["timed"], 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_sees_only_their_own_numbers_and_the_manager_anyones(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let ca = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let pa = fx::person(&mut c, ca, "Anu", "FU", Some("+919800000001"))
        .await
        .unwrap();
    // 21 Dec 19:00 UTC is 22 Dec in India (the rep's zone).
    fx::call(&mut c, pa, w.rep_a, "answered", at(21, 19))
        .await
        .unwrap();
    fx::call(&mut c, pa, w.rep_a, "no_answer", at(21, 5))
        .await
        .unwrap();
    // The lead has since gone to someone else: the call is still Ravi's work.
    sqlx::query("update app.sales_people set owner_id = $2 where id = $1")
        .bind(pa.as_uuid())
        .bind(w.lead.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let day = "/api/sales/numbers/rep?day=2026-12-22&from=2026-12-21&to=2026-12-22";
    let (st, b) = get(&h, w.rep_a, day).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        (
            b["report"]["dials"].as_i64(),
            b["report"]["unsaved"].as_i64()
        ),
        (Some(1), Some(1))
    );
    assert_eq!(b["period"]["totals"]["calls"], 2);
    assert_eq!(b["by_day"].as_array().unwrap().len(), 2);
    // Another rep asking for Ravi gets their own.
    let ask = format!("{day}&rep_id={}", w.rep_a);
    let (_, other) = get(&h, w.rep_b, &ask).await;
    assert_eq!(other["rep_id"], w.rep_b.to_string());
    assert_eq!(other["period"]["totals"]["calls"], 0);
    let (_, m) = get(&h, w.lead, &ask).await;
    assert_eq!(m["rep_name"], "Ravi Rep");
    assert_eq!(m["period"]["totals"]["calls"], 2);
    let (st, _) = get(
        &h,
        w.lead,
        &format!("{day}&rep_id={}", uuid::Uuid::now_v7()),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // The functions refuse on their own, whatever the API asks.
    let n: i64 = db::tx::with_user(&h.db.app, w.rep_b, async |c| {
        sqlx::query_scalar(
            "select count(*) from app.sales_rep_calls($1, $2, '2026-12-01', '2026-12-31')",
        )
        .bind(w.studio.as_uuid())
        .bind(w.rep_a.as_uuid())
        .fetch_one(c)
        .await
    })
    .await
    .unwrap();
    assert_eq!(n, 0);
    // The zone lookup checks no caller, so the app may not call it.
    let may: bool = sqlx::query_scalar(
        "select has_function_privilege('xp_app', 'app.sales_rep_tz(uuid, uuid)', 'execute')",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert!(!may);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_reads_but_cannot_change_a_lead_they_booked(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "DC",
        "+919876501234",
    )
    .await;
    sqlx::query("update app.sales_people set owner_id = $2, sdr_id = $3 where id = $1")
        .bind(p.as_uuid())
        .bind(w.lead.as_uuid())
        .bind(w.rep_a.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let one = format!("/api/sales/people/{p}");

    // Not in the ordinary list; in "Booked by me", marked read only.
    let (_, all) = get(&h, w.rep_a, "/api/sales/people").await;
    assert_eq!(all["items"].as_array().unwrap().len(), 0, "{all}");
    let (st, mine) = get(&h, w.rep_a, "/api/sales/people?booked_by_me=true").await;
    assert_eq!(st, StatusCode::OK, "{mine}");
    assert_eq!(mine["items"][0]["name"], "Anita Rao");
    assert_eq!(mine["items"][0]["company_name"], "Brightleaf");
    assert_eq!(mine["items"][0]["read_only"], true);
    assert_eq!(mine["total"], 1);
    let (_, none) = get(&h, w.rep_b, "/api/sales/people?booked_by_me=true").await;
    assert_eq!(none["items"].as_array().unwrap().len(), 0);

    // Readable.
    let (st, d) = get(&h, w.rep_a, &one).await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(d["read_only"], true);
    assert_eq!(d["company_name"], "Brightleaf");
    let (st, t) = get(&h, w.rep_a, &format!("{one}/timeline")).await;
    assert_eq!(st, StatusCode::OK, "{t}");
    let (st, _) = get(&h, w.rep_b, &one).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = get(&h, w.rep_b, &format!("{one}/timeline")).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // The manager owns it and may change it.
    let (_, d) = get(&h, w.lead, &one).await;
    assert_eq!(d["read_only"], false);

    // Not changeable, callable or messageable.
    for (method, uri, body) in [
        (Method::PATCH, one.clone(), json!({ "name": "Changed" })),
        (
            Method::POST,
            format!("{one}/status"),
            json!({ "code": "NI" }),
        ),
        (
            Method::POST,
            format!("{one}/notes"),
            json!({ "text": "Hello" }),
        ),
        (
            Method::POST,
            format!("{one}/wrap-up"),
            json!({ "source": "phone", "connected": true }),
        ),
        (
            Method::POST,
            format!("{one}/phones"),
            json!({ "raw": "+919876500000" }),
        ),
    ] {
        let (st, r) = send(&h, w.rep_a, method, &uri, Some(body)).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{uri}: {r}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_booked_rows_show_only_in_a_read_only_transaction(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.lead), "Alpha")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anu", "DC", Some("+919800000001"))
        .await
        .unwrap();
    sqlx::query("update app.sales_people set sdr_id = $2 where id = $1")
        .bind(p.as_uuid())
        .bind(w.rep_a.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    async fn seen(c: &mut sqlx::PgConnection) -> Result<i64, sqlx::Error> {
        sqlx::query_scalar("select count(*) from app.sales_people")
            .fetch_one(c)
            .await
    }
    let n = db::sales::booked::with_booked(&h.db.app, w.rep_a, async |c| seen(c).await)
        .await
        .unwrap();
    assert_eq!(n, 1);
    // Asking for it in a transaction that can write shows nothing.
    let n = db::tx::with_user(&h.db.app, w.rep_a, async |c| {
        sqlx::query("select set_config('xp.sales_booked', 'on', true)")
            .execute(&mut *c)
            .await?;
        seen(c).await
    })
    .await
    .unwrap();
    assert_eq!(n, 0);
    // And a write inside the reading transaction is refused by Postgres.
    let write = db::sales::booked::with_booked(&h.db.app, w.rep_a, async |c| {
        sqlx::query("insert into app.sales_timeline (studio_id, person_id, at, kind) values ($1, $2, now(), 'note')")
            .bind(w.studio.as_uuid())
            .bind(p.as_uuid())
            .execute(c)
            .await
            .map(|_| ())
    })
    .await;
    assert!(write.is_err());
}
