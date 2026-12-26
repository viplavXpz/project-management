//! "My numbers" (one rep's report and dashboard) and "Booked by me".

use axum::http::{Method, StatusCode};
use chrono::{DateTime, TimeZone, Utc};
use db::sales::testing as fx;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::google_connect::g_harness;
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
        Some(json!({ "code": "MB", "email": "client@example.test", "follow_up_on": "2026-12-31" })),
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
            Some(json!({ "code": code, "follow_up_on": "2026-12-31", "email": "client@example.test" })),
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

/// Everything a write could have touched.
async fn fingerprint(admin: &sqlx::PgPool) -> String {
    let mut out = String::new();
    for table in [
        "sales_people",
        "companies",
        "company_sales",
        "sales_phones",
        "sales_timeline",
        "sales_calls",
        "sales_meetings",
        "sales_meeting_reminders",
        "sales_wa_messages",
        "sales_email_threads",
        "sales_email_messages",
    ] {
        let rows: String = sqlx::query_scalar(&format!(
            "select coalesce(string_agg(t::text, chr(10) order by t::text), '') from app.{table} t"
        ))
        .fetch_one(admin)
        .await
        .unwrap();
        out.push_str(table);
        out.push_str(&rows);
    }
    out
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_write_to_a_booked_lead_is_refused_and_changes_nothing(pool: PgPool) {
    let g = g_harness(pool).await;
    let (h, w) = (&g.h, &g.w);
    let p = g
        .person(w.rep_a, "Anita Rao", Some("anita@brightleaf.example"))
        .await;
    // Connected, so no route stops at "connect Google" before it looks at the lead.
    let session = g.connected(w.rep_a, "ravi@xperie.nz").await;
    // The rep's own note from when the lead was theirs.
    let (st, r) = send(
        h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/notes"),
        Some(json!({ "text": "Booked a call" })),
    )
    .await;
    assert!(st.is_success(), "{r}");
    let (company, phone, entry): (uuid::Uuid, uuid::Uuid, uuid::Uuid) = sqlx::query_as(
        "select p.company_id, (select id from app.sales_phones where person_id = p.id), \
           (select id from app.sales_timeline where person_id = p.id and kind = 'note') \
         from app.sales_people p where p.id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    // A colleague at the company the rep has nothing to do with.
    let mut c = h.db.admin.acquire().await.unwrap();
    let colleague = fx::person(
        &mut c,
        domain::sales::ids::SalesCompanyId(company),
        "Secret Colleague",
        "CB",
        None,
    )
    .await
    .unwrap();
    for id in [p, colleague] {
        sqlx::query("update app.sales_people set owner_id = $2, status = 'DC' where id = $1")
            .bind(id.as_uuid())
            .bind(w.lead.as_uuid())
            .execute(&mut *c)
            .await
            .unwrap();
    }
    sqlx::query("update app.sales_people set sdr_id = $2 where id = $1")
        .bind(p.as_uuid())
        .bind(w.rep_a.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);

    let (st, d) = get(h, w.rep_a, &format!("/api/sales/people/{p}")).await;
    assert_eq!(st, StatusCode::OK, "{d}");
    let text = d.to_string();
    assert!(!text.contains("Secret Colleague"), "{text}");
    assert_eq!(d["company"]["project_count"], 0);
    let (_, t) = get(h, w.rep_a, &format!("/api/sales/people/{p}/timeline")).await;
    assert!(!t["items"].as_array().unwrap().is_empty());
    for item in t["items"].as_array().unwrap() {
        assert_ne!(item["mine"], true, "{item}");
        assert_ne!(item["can_undo"], true, "{item}");
    }

    let before = fingerprint(&h.db.admin).await;
    let later = "2026-12-30T09:30:00Z";
    let person = format!("/api/sales/people/{p}");
    let writes = [
        (Method::PATCH, person.clone(), json!({ "name": "Changed" })),
        (
            Method::PATCH,
            person.clone(),
            json!({ "email": "x@y.example" }),
        ),
        (
            Method::POST,
            format!("{person}/status"),
            json!({ "code": "NI" }),
        ),
        (
            Method::POST,
            format!("{person}/notes"),
            json!({ "text": "Hello" }),
        ),
        (
            Method::POST,
            format!("{person}/wrap-up"),
            json!({ "source": "phone", "connected": false }),
        ),
        (
            Method::POST,
            format!("{person}/phones"),
            json!({ "raw": "+919876500000" }),
        ),
        (
            Method::PATCH,
            format!("{person}/phones/{phone}"),
            json!({ "is_main": true }),
        ),
        (
            Method::DELETE,
            format!("{person}/phones/{phone}"),
            Value::Null,
        ),
        (
            Method::PATCH,
            format!("/api/sales/timeline/{entry}"),
            json!({ "text": "Edited" }),
        ),
        (
            Method::DELETE,
            format!("/api/sales/timeline/{entry}"),
            Value::Null,
        ),
        (
            Method::PATCH,
            format!("/api/sales/companies/{company}"),
            json!({ "name": "Changed" }),
        ),
        (
            Method::POST,
            "/api/sales/assign".into(),
            json!({ "person_ids": [p], "to": w.rep_a }),
        ),
        (
            Method::POST,
            format!("/api/sales/whatsapp/{p}/send"),
            json!({ "text": "Hi" }),
        ),
        (
            Method::POST,
            format!("/api/sales/whatsapp/{p}/follow-up"),
            json!({}),
        ),
        (
            Method::POST,
            format!("/api/sales/email/{p}/send"),
            json!({ "subject": "Hi", "body": "Hello" }),
        ),
        (
            Method::POST,
            "/api/sales/calls".into(),
            json!({ "person_id": p, "phone_id": phone }),
        ),
        (
            Method::POST,
            "/api/sales/meetings".into(),
            json!({ "person_id": p, "at": later, "minutes": 30 }),
        ),
        (
            Method::POST,
            format!("/api/sales/inbox/{p}/done"),
            json!({ "seen_at": later }),
        ),
    ];
    for (method, uri, body) in writes {
        let res = g
            .req(
                method.clone(),
                &uri,
                &session,
                None,
                (!body.is_null()).then_some(body),
            )
            .await;
        // Inbox "done" answers that it cleared nothing.
        if !uri.ends_with("/done") {
            assert!(
                !res.status().is_success(),
                "{method} {uri}: {}",
                res.status()
            );
        }
    }
    // The table's bulk change leaves it out.
    let (st, r) = send(
        h,
        w.rep_a,
        Method::POST,
        "/api/sales/people/bulk",
        Some(json!({ "ids": [p], "change": { "kind": "status", "code": "NI" } })),
    )
    .await;
    if st.is_success() {
        assert_eq!(r["changed"], 0, "{r}");
    }
    assert_eq!(before, fingerprint(&h.db.admin).await);
    assert!(g.mail.sent().is_empty() && h.wa.named_templates().is_empty());

    // Nor are its conversations open to read, or the company as a whole.
    for uri in [
        format!("/api/sales/whatsapp/{p}"),
        format!("/api/sales/email/{p}"),
        format!("/api/sales/meetings?person_id={p}"),
        format!("{person}/calls"),
        format!("/api/sales/companies/{company}"),
    ] {
        let (st, r) = get(h, w.rep_a, &uri).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{uri}: {r}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn days_and_periods_are_cut_in_the_reps_own_zone(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anu", "FU", Some("+919800000001"))
        .await
        .unwrap();
    // One minute either side of midnight in India, and of midnight in New York.
    for (d, hh, mm) in [(21, 18, 29), (21, 18, 30), (22, 4, 59), (22, 5, 0)] {
        let when = Utc.with_ymd_and_hms(2026, 12, d, hh, mm, 0).unwrap();
        fx::call(&mut c, p, w.rep_a, "answered", when)
            .await
            .unwrap();
    }
    drop(c);
    let dials = async |day: &str| {
        let (st, b) = get(&h, w.rep_a, &format!("/api/sales/numbers/rep?day={day}")).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        b["report"]["dials"].as_i64().unwrap()
    };
    assert_eq!(
        (dials("2026-12-21").await, dials("2026-12-22").await),
        (1, 3)
    );
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value) \
         values ($1, $2, 'day.rep', '{\"time_zone\": \"America/New_York\"}') \
         on conflict (user_id, key) do update set value = excluded.value",
    )
    .bind(w.studio.as_uuid())
    .bind(w.rep_a.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (dials("2026-12-21").await, dials("2026-12-22").await),
        (3, 1)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_periods_their_comparisons_and_what_is_refused(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    drop(c);
    let dates = async |query: &str| {
        let (st, b) = get(&h, w.rep_a, &format!("/api/sales/numbers/rep?{query}")).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        [
            &b["period"]["from"],
            &b["period"]["to"],
            &b["previous"]["from"],
            &b["previous"]["to"],
        ]
        .map(|v| v.as_str().unwrap().to_string())
    };
    // 23 Dec 2026 is a Wednesday.
    assert_eq!(
        dates("to=2026-12-23").await,
        ["2026-12-21", "2026-12-23", "2026-12-14", "2026-12-16"]
    );
    assert_eq!(
        dates("period=month&to=2027-03-31").await,
        ["2027-03-01", "2027-03-31", "2027-02-01", "2027-02-28"]
    );
    assert_eq!(
        dates("period=today&to=2027-01-01").await,
        ["2027-01-01", "2027-01-01", "2026-12-31", "2026-12-31"]
    );
    assert_eq!(
        dates("from=2027-01-01&to=2027-01-05").await,
        ["2027-01-01", "2027-01-05", "2026-12-01", "2026-12-05"]
    );
    for bad in [
        "period=year",
        "from=2026-12-23&to=2026-12-22",
        "from=2000-01-01&to=2026-12-22",
    ] {
        let (st, b) = get(&h, w.rep_a, &format!("/api/sales/numbers/rep?{bad}")).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{bad}: {b}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn results_and_due_work_count_each_lead_once(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let mut ids = Vec::new();
    for (n, company) in ["Alpha", "Beta", "Gamma", "Delta"].iter().enumerate() {
        let phone = format!("+9198765012{n:02}");
        ids.push(person_of(&h, &w, w.rep_a, company, company, "FU", &phone).await);
    }
    let today = domain::clock::Clock::now(h.clock.as_ref())
        .with_timezone(&chrono_tz::Asia::Kolkata)
        .date_naive();
    let set = async |p: SalesPersonId, sql: &str| {
        sqlx::query(&format!("update app.sales_people set {sql} where id = $1"))
            .bind(p.as_uuid())
            .bind(today)
            .execute(&h.db.admin)
            .await
            .unwrap();
    };
    set(ids[0], "follow_up_on = $2").await;
    set(ids[1], "follow_up_on = $2 - 1").await;
    set(ids[2], "follow_up_on = $2 - 1, lane = 'closed'").await;
    set(ids[3], "follow_up_on = $2 - 1, parked_at = now()").await;
    let (st, b) = get(&h, w.rep_a, "/api/sales/numbers/rep").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!((&b["due_today"], &b["overdue"]), (&json!(1), &json!(1)));

    // A meeting set, moved to Call back and set again is two bookings, as the board and team
    // numbers count them (round 6, 2.3: every booking counts). An Undo (its entry carries
    // `undo_of`) adds nothing.
    let meeting = "2026-12-30T09:30:00Z";
    for body in [
        json!({ "code": "MS", "email": "client@example.test", "meeting_at": meeting }),
        json!({ "code": "CB", "follow_up_on": "2026-12-31" }),
        json!({ "code": "MS", "email": "client@example.test", "meeting_at": meeting }),
    ] {
        let (st, r) = send(
            &h,
            w.rep_a,
            Method::POST,
            &format!("/api/sales/people/{}/status", ids[0]),
            Some(body),
        )
        .await;
        assert!(st.is_success(), "{r}");
    }
    let (_, b) = get(&h, w.rep_a, "/api/sales/numbers/rep").await;
    assert_eq!(b["period"]["results"]["meetings_booked"], 2, "{b}");
    assert_eq!(b["previous"]["results"]["meetings_booked"], 0);
}

/// sdr #2 (round 5): a press of the Call button ("Call from my phone", which saves its press key)
/// is "With the Call button"; Log outcome, with no press, is "Logged by hand". In My numbers and
/// on the board alike; the field names stay `via_portal` / `dials_via_portal_today`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_call_button_press_is_with_the_call_button_and_log_outcome_is_by_hand(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let pressed = person_of(&h, &w, w.rep_a, "Alpha", "Anu", "FU", "+919876501251").await;
    let logged = person_of(&h, &w, w.rep_a, "Beta", "Bela", "FU", "+919876501252").await;
    wrap(
        &h,
        w.rep_a,
        pressed,
        json!({ "source": "phone", "connected": true,
                "client_key": "6f1c2a3e-0000-4000-8000-000000000001",
                "status": { "code": "CB", "follow_up_on": "2026-12-31" } }),
    )
    .await;
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{logged}/status"),
        Some(json!({ "code": "CB", "follow_up_on": "2026-12-31", "log_outcome": true })),
    )
    .await;
    assert!(st.is_success(), "{r}");
    // Log outcome saved a call, with no press key.
    let keys: Vec<Option<uuid::Uuid>> =
        sqlx::query_scalar("select client_key from app.sales_calls where person_id = $1")
            .bind(logged.as_uuid())
            .fetch_all(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(keys, vec![None]);

    let (st, m) = get(&h, w.rep_a, "/api/sales/numbers/rep?period=today").await;
    assert_eq!(st, StatusCode::OK, "{m}");
    let t = &m["period"]["totals"];
    assert_eq!(
        (&t["calls"], &t["via_portal"], &t["by_hand"]),
        (&json!(2), &json!(1), &json!(1)),
        "{t}"
    );
    assert_eq!(
        (&m["report"]["via_portal"], &m["report"]["by_hand"]),
        (&json!(1), &json!(1)),
        "{m}"
    );
    let (st, b) = get(&h, w.lead, "/api/sales/board").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let r = b["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rep_id"] == json!(w.rep_a.to_string()))
        .unwrap_or_else(|| panic!("{b}"));
    assert_eq!(
        (
            &r["dials_today"],
            &r["dials_via_portal_today"],
            &r["dials_by_hand_today"]
        ),
        (&json!(2), &json!(1), &json!(1)),
        "{r}"
    );
}

/// Round 6, 2.2 (sdr #3): My numbers' "Today: N of 50 calls" counts the same calls as the board's
/// `dials_today` and Today's meter (counted, outgoing, today on the rep's clock), not one row per
/// call of the day's report: 30 of 50 is 30 everywhere. A repeated miss logged by hand (not
/// counted, D11) and yesterday's calls add nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn todays_calls_are_the_boards_and_todays_counted_calls(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let p1 = fx::person(&mut c, co, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    let p2 = fx::person(&mut c, co, "Bela", "UNKNOWN", Some("+919800000002"))
        .await
        .unwrap();
    // The harness clock is 1 Dec 09:00 UTC (14:30 in Kolkata).
    for hour in [4, 5, 6] {
        fx::call(&mut c, p1, w.rep_a, "no_answer", at(1, hour))
            .await
            .unwrap();
    }
    fx::call(&mut c, p2, w.rep_a, "answered", at(1, 7))
        .await
        .unwrap();
    let repeat = fx::call(&mut c, p1, w.rep_a, "no_answer", at(1, 8))
        .await
        .unwrap();
    sqlx::query("update app.sales_calls set counted = false where id = $1")
        .bind(repeat.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    fx::call(
        &mut c,
        p2,
        w.rep_a,
        "no_answer",
        at(1, 0) - chrono::Duration::hours(12),
    )
    .await
    .unwrap();
    drop(c);
    let (st, b) = get(&h, w.rep_a, "/api/sales/numbers/rep").await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["today_calls"], 4, "{b}");
    assert_eq!(b["report"]["people_called"], 2, "{b}");
    // The board and Today say the same.
    let (_, board) = get(&h, w.lead, "/api/sales/board").await;
    let ravi = board["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rep_id"] == json!(w.rep_a.to_string()))
        .unwrap_or_else(|| panic!("{board}"));
    assert_eq!(ravi["dials_today"], b["today_calls"], "{board}");
    let (_, today) = get(&h, w.rep_a, "/api/sales/today").await;
    assert_eq!(today["dials_today"], b["today_calls"], "{today}");
    // The sales manager reads the same number in the rep's numbers.
    let (st, m) = get(
        &h,
        w.lead,
        &format!("/api/sales/numbers/rep?rep_id={}", w.rep_a),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{m}");
    assert_eq!(m["today_calls"], 4, "{m}");
}

/// Round 7, 3.2 (ui #2): the report and the Calls tile say every call logged beside the calls
/// that count ("2 logged · 1 counted"). A status set with no call record is a call logged (from
/// the rep's own phone, 22 Dec) but not a counted one: the calls target, the board and Today
/// count call records only.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_report_and_the_calls_tile_say_logged_and_counted(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let called = fx::person(&mut c, co, "Anu", "FU", Some("+919800000001"))
        .await
        .unwrap();
    let set = fx::person(&mut c, co, "Bela", "FU", Some("+919800000002"))
        .await
        .unwrap();
    // The harness clock is 1 Dec 09:00 UTC (14:30 in Kolkata).
    fx::call(&mut c, called, w.rep_a, "answered", at(1, 5))
        .await
        .unwrap();
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data) \
         values ($1, $2, $3, $4, 'status', 'FU → CB', '{\"from\": \"FU\", \"to\": \"CB\"}')",
    )
    .bind(w.studio.as_uuid())
    .bind(set.as_uuid())
    .bind(at(1, 6))
    .bind(w.rep_a.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);
    let (st, b) = get(
        &h,
        w.rep_a,
        "/api/sales/numbers/rep?from=2026-12-01&to=2026-12-01",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        (&b["report"]["dials"], &b["report"]["counted"]),
        (&json!(2), &json!(1)),
        "{b}"
    );
    assert_eq!(
        (&b["period"]["totals"]["calls"], &b["period"]["counted"]),
        (&json!(2), &json!(1)),
        "{b}"
    );
    assert_eq!(b["today_calls"], 1, "{b}");
    assert_eq!(b["previous"]["counted"], 0, "{b}");
}

/// Round 7, 3.2 (ui #2): Today's meter, the board and My numbers count the same calls at any hour
/// of the rep's day, in the rep's own zone (`day.rep`), not India's or UTC's: at 00:30 and at
/// 23:30 on the rep's clock (New York here, where both fall on another date in India).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn today_and_my_numbers_count_the_same_calls_near_the_reps_midnight(pool: PgPool) {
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
        "insert into app.sales_rep_settings (studio_id, user_id, key, value) \
         values ($1, $2, 'day.rep', '{\"time_zone\": \"America/New_York\"}') \
         on conflict (user_id, key) do update set value = excluded.value",
    )
    .bind(w.studio.as_uuid())
    .bind(w.rep_a.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    // New York is UTC-5 in December. 9 Dec 23:50 there, then 10 Dec 00:10 and 00:20.
    let ny = |d: u32, hh: u32, mm: u32| {
        Utc.with_ymd_and_hms(2026, 12, d, hh, mm, 0).unwrap() + chrono::Duration::hours(5)
    };
    for when in [ny(9, 23, 50), ny(10, 0, 10), ny(10, 0, 20)] {
        fx::call(&mut c, p, w.rep_a, "no_answer", when)
            .await
            .unwrap();
    }
    drop(c);
    let three = async |h: &Harness| {
        let (st, m) = get(h, w.rep_a, "/api/sales/numbers/rep").await;
        assert_eq!(st, StatusCode::OK, "{m}");
        let (st, today) = get(h, w.rep_a, "/api/sales/today").await;
        assert_eq!(st, StatusCode::OK, "{today}");
        let (st, board) = get(h, w.lead, "/api/sales/board").await;
        assert_eq!(st, StatusCode::OK, "{board}");
        let row = board["reps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["rep_id"] == json!(w.rep_a.to_string()))
            .cloned()
            .unwrap_or_else(|| panic!("{board}"));
        (
            m["today_calls"].clone(),
            today["dials_today"].clone(),
            row["dials_today"].clone(),
        )
    };
    // 00:30 on 10 Dec in New York (11:00 in India, where the 23:50 call is today too).
    h.clock.set(ny(10, 0, 30));
    assert_eq!(three(&h).await, (json!(2), json!(2), json!(2)));
    // 23:30 on 10 Dec in New York (10:00 on 11 Dec in India and 04:30 on 11 Dec in UTC), after a
    // call at 23:00.
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::call(&mut c, p, w.rep_a, "no_answer", ny(10, 23, 0))
        .await
        .unwrap();
    drop(c);
    h.clock.set(ny(10, 23, 30));
    assert_eq!(three(&h).await, (json!(3), json!(3), json!(3)));
}
