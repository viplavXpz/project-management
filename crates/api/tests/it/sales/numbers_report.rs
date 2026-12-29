//! The Numbers report for judging each rep (the owner's plan of 29 Dec 2026), and the two fixes
//! to team numbers it needed first: one rule for calls with My numbers, and a discovery call
//! credited to the rep who booked it.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::sales::testing as fx;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use domain::sales::status::SetStatus;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

fn dec(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h, m, 0).unwrap()
}

fn nov(day: u32, h: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, day, h, 0, 0).unwrap()
}

async fn status(h: &Harness, who: UserId, person: SalesPersonId, code: &str, now: DateTime<Utc>) {
    db::tx::with_user(&h.db.app, who, async |c| {
        db::sales::people::set_status(
            c,
            who,
            person,
            &SetStatus {
                code: code.into(),
                meeting_at: (code == "MS").then(|| now + chrono::Duration::days(3)),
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

fn rep_of(lines: &Value, rep: UserId) -> &Value {
    lines
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rep_id"] == json!(rep.to_string()))
        .unwrap_or_else(|| panic!("no line for {rep}: {lines}"))
}

fn has_rep(lines: &Value, rep: UserId) -> bool {
    lines
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r["rep_id"] == json!(rep.to_string()))
}

fn ratio(num: i64, den: i64) -> (Value, Value) {
    (json!(num), json!(den))
}

fn nd(r: &Value) -> (Value, Value) {
    (r["num"].clone(), r["den"].clone())
}

/// An owner entry: the lead given to `to` at `at`, from `from`.
async fn given(
    c: &mut sqlx::PgConnection,
    person: SalesPersonId,
    from: Option<UserId>,
    to: Option<UserId>,
    at: DateTime<Utc>,
) {
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data) \
         select p.studio_id, p.id, $2, null, 'owner', '', jsonb_build_object('from', $3::uuid, 'to', $4::uuid) \
         from app.sales_people p where p.id = $1",
    )
    .bind(person.as_uuid())
    .bind(at)
    .bind(from.map(|u| u.as_uuid()))
    .bind(to.map(|u| u.as_uuid()))
    .execute(&mut *c)
    .await
    .unwrap();
}

/// An old-CRM note on the lead, by `author`.
async fn old_note(
    c: &mut sqlx::PgConnection,
    person: SalesPersonId,
    author: Option<UserId>,
    at: DateTime<Utc>,
) {
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data) \
         select p.studio_id, p.id, $2, $3, 'note', 'Called, asked to ring back', '{\"from\": \"twenty\"}' \
         from app.sales_people p where p.id = $1",
    )
    .bind(person.as_uuid())
    .bind(at)
    .bind(author.map(|u| u.as_uuid()))
    .execute(&mut *c)
    .await
    .unwrap();
}

/// Ravi calls Anu and books her; Bela's status he changes with no call record (his own phone),
/// Chitra he does not reach (NR, no call record either). Lata, the closer, sets Anu to DC after
/// the meeting. Rina does nothing in the week.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_report_counts_calls_as_my_numbers_does_and_credits_the_booker(pool: PgPool) {
    let h = harness(pool).await;
    h.clock.set(dec(29, 9, 0));
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let anu = fx::person(&mut c, co, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    let bela = fx::person(&mut c, co, "Bela", "UNKNOWN", Some("+919800000002"))
        .await
        .unwrap();
    let chitra = fx::person(&mut c, co, "Chitra", "UNKNOWN", Some("+919800000003"))
        .await
        .unwrap();
    fx::call(&mut c, anu, w.rep_a, "answered", dec(21, 5, 0))
        .await
        .unwrap();
    drop(c);
    status(&h, w.rep_a, anu, "MS", dec(21, 5, 10)).await;
    status(&h, w.rep_a, bela, "FOK", dec(22, 5, 0)).await;
    status(&h, w.rep_a, chitra, "NR", dec(22, 6, 0)).await;
    status(&h, w.lead, anu, "DC", dec(24, 7, 0)).await;

    let (st, b) = get(
        &h,
        w.lead,
        "/api/sales/numbers/report?from=2026-12-21&to=2026-12-27",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert!(b["approximate"].is_null(), "{b}");
    let e = &b["exact"];
    assert_eq!(e["cut"], false);
    let ravi = &rep_of(&e["reps"], w.rep_a)["metrics"];
    // One call record and two status changes with none: three calls, two connected.
    assert_eq!(ravi["calls_per_day"]["count"], 3, "{ravi}");
    assert_eq!(ravi["conversations_per_day"]["count"], 2, "{ravi}");
    assert_eq!(ravi["working_days"], 5, "{ravi}");
    assert_eq!(ravi["calls_per_day"]["days"], 5, "{ravi}");
    assert_eq!(ravi["calls_target"], 50, "{ravi}");
    assert_eq!(ravi["calls_expected"], 250, "{ravi}");
    assert_eq!(ravi["people_called"], 3, "{ravi}");
    assert_eq!(nd(&ravi["pickup_rate"]), ratio(2, 3), "{ravi}");
    // The booking is his, and so is the meeting the closer held.
    assert_eq!(ravi["meetings_booked"], 1, "{ravi}");
    assert_eq!(ravi["meetings_held"], 1, "{ravi}");
    assert_eq!(nd(&ravi["show_rate"]), ratio(1, 1), "{ravi}");
    assert_eq!(ravi["awaiting_result"], 0, "{ravi}");
    assert_eq!(nd(&ravi["conversation_to_meeting"]), ratio(1, 2), "{ravi}");
    // Rina did no work: not listed.
    assert!(!has_rep(&e["reps"], w.rep_b), "{e}");
    let t = &e["totals"];
    assert_eq!(t["meetings_booked"], 1, "{t}");
    assert!(t["calls_target"].is_null(), "{t}");
    // The trend: one line per week of the period.
    assert_eq!(e["weeks"].as_array().unwrap().len(), 1, "{e}");
    assert_eq!(e["weeks"][0]["label"], "2026-W52");
    let wk = &rep_of(&e["weeks"][0]["reps"], w.rep_a)["metrics"];
    assert_eq!(wk["calls_per_day"]["count"], 3, "{wk}");
    // The week before has exact numbers too (from 14 Dec), with nobody working.
    assert_eq!(e["previous"]["from"], "2026-12-14");
    assert_eq!(e["previous"]["reps"], json!([]));

    // Team numbers count the same calls, and the discovery call is the booker's.
    let (st, n) = get(
        &h,
        w.lead,
        "/api/sales/numbers?by=rep&from=2026-12-21&to=2026-12-27",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{n}");
    let row = n["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == json!(w.rep_a.to_string()))
        .unwrap_or_else(|| panic!("{n}"));
    assert_eq!(
        (&row["dials"], &row["pickups"], &row["discovery_done"]),
        (&json!(3), &json!(2), &json!(1)),
        "{n}"
    );
    let lata = n["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == json!(w.lead.to_string()))
        .unwrap_or_else(|| panic!("{n}"));
    assert_eq!(lata["discovery_done"], 0, "{n}");
    // My numbers' calls for the same week agree.
    let (st, m) = get(
        &h,
        w.rep_a,
        "/api/sales/numbers/rep?from=2026-12-21&to=2026-12-27",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{m}");
    assert_eq!(m["period"]["totals"]["calls"], 3, "{m}");
}

/// A rep asking for the team's report, someone else's or another market's, gets their own.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_sees_only_their_own_report(pool: PgPool) {
    let h = harness(pool).await;
    h.clock.set(dec(29, 9, 0));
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
    fx::call(&mut c, pa, w.rep_a, "answered", dec(22, 5, 0))
        .await
        .unwrap();
    for m in 0..3 {
        fx::call(&mut c, pb, w.rep_b, "no_answer", dec(22, 6, m))
            .await
            .unwrap();
    }
    drop(c);
    for q in [
        "from=2026-12-21&to=2026-12-27".to_string(),
        format!("from=2026-12-21&to=2026-12-27&rep_id={}", w.rep_b),
        "from=2026-12-21&to=2026-12-27&market=international".to_string(),
    ] {
        let (st, b) = get(&h, w.rep_a, &format!("/api/sales/numbers/report?{q}")).await;
        assert_eq!(st, StatusCode::OK, "{q}: {b}");
        let reps = b["exact"]["reps"].as_array().unwrap();
        assert_eq!(reps.len(), 1, "{q}: {b}");
        assert_eq!(reps[0]["rep_id"], json!(w.rep_a.to_string()), "{q}");
        assert_eq!(b["exact"]["totals"]["calls_per_day"]["count"], 1, "{q}");
        assert!(b["market"].is_null(), "{q}");
    }
    // The team sees both, and the market split of the calls.
    let (_, b) = get(
        &h,
        w.lead,
        "/api/sales/numbers/report?from=2026-12-21&to=2026-12-27",
    )
    .await;
    assert_eq!(b["exact"]["reps"].as_array().unwrap().len(), 2, "{b}");
    assert_eq!(b["exact"]["totals"]["calls_per_day"]["count"], 4, "{b}");
    assert_eq!(b["exact"]["markets"][0]["market"], "india", "{b}");
    assert_eq!(nd(&b["exact"]["markets"][0]["pickup_rate"]), ratio(1, 4));
    // A rep cannot download it.
    let s = h.session_for(w.rep_a).await;
    let res = h
        .call(
            Method::GET,
            "/api/sales/numbers/report.csv?from=2026-12-21&to=2026-12-27",
            Some(&s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

/// Follow-ups done by their date or late, overdue now, and new leads called within 2 working days.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn follow_ups_and_new_leads_are_counted_against_their_dates(pool: PgPool) {
    let h = harness(pool).await;
    h.clock.set(dec(29, 9, 0));
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let mut ps = Vec::new();
    for i in 0..5 {
        ps.push(
            fx::person(
                &mut c,
                co,
                &format!("Lead {i}"),
                "UNKNOWN",
                Some(&format!("+91980000001{i}")),
            )
            .await
            .unwrap(),
        );
    }
    // Next actions: 0 due Tue 22 Dec, worked that day; 1 due Tue 22 Dec, worked on the 24th;
    // 2 due Wed 23 Dec and never worked (overdue now).
    for (p, on) in [(ps[0], 22), (ps[1], 22), (ps[2], 23)] {
        sqlx::query("update app.sales_people set follow_up_on = $2 where id = $1")
            .bind(p.as_uuid())
            .bind(NaiveDate::from_ymd_opt(2026, 12, on).unwrap())
            .execute(&mut *c)
            .await
            .unwrap();
    }
    // New leads: 3 given Mon 21 Dec and called Wed 23 Dec (in time); 4 given the same day and
    // never called.
    given(&mut c, ps[3], None, Some(w.rep_a), dec(21, 4, 0)).await;
    given(&mut c, ps[4], None, Some(w.rep_a), dec(21, 4, 0)).await;
    fx::call(&mut c, ps[3], w.rep_a, "no_answer", dec(23, 5, 0))
        .await
        .unwrap();
    drop(c);
    // A closed status ends the next action (so neither is overdue now).
    status(&h, w.rep_a, ps[0], "NI", dec(22, 5, 0)).await;
    status(&h, w.rep_a, ps[1], "NI", dec(24, 5, 0)).await;

    let (st, b) = get(
        &h,
        w.lead,
        "/api/sales/numbers/report?from=2026-12-21&to=2026-12-27",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let ravi = &rep_of(&b["exact"]["reps"], w.rep_a)["metrics"];
    assert_eq!(nd(&ravi["follow_ups_on_time"]), ratio(1, 3), "{ravi}");
    assert_eq!(ravi["overdue_now"], 1, "{ravi}");
    assert_eq!(nd(&ravi["new_leads_called"]), ratio(1, 2), "{ravi}");
    assert_eq!(b["exact"]["totals"]["overdue_now"], 1, "{b}");
    // The weekly lines carry no "overdue now".
    let wk = &rep_of(&b["exact"]["weeks"][0]["reps"], w.rep_a)["metrics"];
    assert!(wk["overdue_now"].is_null(), "{wk}");
}

/// Before 14 Dec the report is a month-by-month table from lead statuses: whose (the owner before
/// the 10 Dec spreading), when (the later of the last call and the latest old-CRM note) and what
/// (the status when exact numbers started).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn before_14_dec_the_report_is_approximate_by_month(pool: PgPool) {
    let h = harness(pool).await;
    h.clock.set(dec(29, 9, 0));
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_b), "Alpha")
        .await
        .unwrap();
    // Ravi's before the spreading moved them to Rina: one at DC, one at NR, last called in Nov.
    let held = fx::person(&mut c, co, "Held", "DC", Some("+919800000021"))
        .await
        .unwrap();
    let dead = fx::person(&mut c, co, "Dead", "NR", Some("+919800000022"))
        .await
        .unwrap();
    // Rina's all along, last worked in October (an old note later than its call).
    let oct = fx::person(&mut c, co, "Oct", "CB", Some("+919800000023"))
        .await
        .unwrap();
    // A future-dated last call: left out.
    let bad = fx::person(&mut c, co, "Bad", "CB", Some("+919800000024"))
        .await
        .unwrap();
    for (p, at) in [
        (held, nov(5, 6)),
        (dead, nov(20, 6)),
        (oct, Utc.with_ymd_and_hms(2026, 10, 2, 6, 0, 0).unwrap()),
        (bad, Utc.with_ymd_and_hms(2027, 3, 1, 6, 0, 0).unwrap()),
    ] {
        sqlx::query("update app.sales_people set last_call_at = $2 where id = $1")
            .bind(p.as_uuid())
            .bind(at)
            .execute(&mut *c)
            .await
            .unwrap();
    }
    given(&mut c, held, Some(w.rep_a), Some(w.rep_b), dec(10, 6, 0)).await;
    given(&mut c, dead, Some(w.rep_a), Some(w.rep_b), dec(10, 6, 0)).await;
    old_note(
        &mut c,
        oct,
        Some(w.rep_b),
        Utc.with_ymd_and_hms(2026, 10, 20, 6, 0, 0).unwrap(),
    )
    .await;
    // Old-CRM notes in November: one by Ravi, one with no author.
    old_note(&mut c, held, Some(w.rep_a), nov(5, 6)).await;
    old_note(&mut c, dead, None, nov(20, 6)).await;
    drop(c);
    // Since 14 Dec Rina moved the DC lead on: the table still reads it as it was then.
    status(&h, w.rep_b, held, "NI", dec(20, 6, 0)).await;

    let (st, b) = get(
        &h,
        w.lead,
        "/api/sales/numbers/report?from=2026-10-01&to=2026-11-30",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert!(b["exact"].is_null(), "{b}");
    let o = &b["approximate"];
    assert_eq!(o["approximate"], true);
    assert_eq!(o["future_left_out"], 1, "{o}");
    let months = o["months"].as_array().unwrap();
    assert_eq!(months.len(), 2, "{o}");
    assert_eq!(months[0]["label"], "2026-10");
    let october = &rep_of(&months[0]["reps"], w.rep_b)["counts"];
    assert_eq!(october["leads_worked"], 1, "{o}");
    assert_eq!(october["still_open"], 1, "{o}");
    assert_eq!(october["old_notes"], 1, "{o}");
    let ravi = &rep_of(&months[1]["reps"], w.rep_a)["counts"];
    assert_eq!(
        (
            &ravi["leads_worked"],
            &ravi["reached_meeting"],
            &ravi["reached_dc"],
            &ravi["dead_ends"],
            &ravi["old_notes"]
        ),
        (&json!(2), &json!(1), &json!(1), &json!(1), &json!(1)),
        "{o}"
    );
    // The note with no author is "No rep", listed last.
    let last = months[1]["reps"].as_array().unwrap().last().unwrap();
    assert!(last["rep_id"].is_null(), "{o}");
    assert_eq!(last["name"], "No rep");
    assert_eq!(last["counts"]["old_notes"], 1);
    assert_eq!(o["totals"]["leads_worked"], 3, "{o}");

    // A period across 14 Dec has both parts; the exact one starts on the 14th.
    let (_, b) = get(
        &h,
        w.lead,
        "/api/sales/numbers/report?from=2026-12-01&to=2026-12-31",
    )
    .await;
    assert_eq!(b["exact"]["from"], "2026-12-14", "{b}");
    assert_eq!(b["exact"]["cut"], true, "{b}");
    assert_eq!(b["approximate"]["to"], "2026-12-13", "{b}");
    // A rep's own older numbers only.
    let (_, b) = get(
        &h,
        w.rep_b,
        "/api/sales/numbers/report?from=2026-10-01&to=2026-11-30",
    )
    .await;
    let reps = b["approximate"]["reps"].as_array().unwrap();
    assert_eq!(reps.len(), 1, "{b}");
    assert_eq!(reps[0]["rep_id"], json!(w.rep_b.to_string()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_report_csv_has_both_parts_and_is_audited(pool: PgPool) {
    let h = harness(pool).await;
    h.clock.set(dec(29, 9, 0));
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anu", "NR", Some("+919800000031"))
        .await
        .unwrap();
    fx::call(&mut c, p, w.rep_a, "answered", dec(22, 5, 0))
        .await
        .unwrap();
    sqlx::query("update app.sales_people set last_call_at = $2 where id = $1")
        .bind(p.as_uuid())
        .bind(nov(5, 6))
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let s = h.session_for(w.lead).await;
    let res = h
        .call(
            Method::GET,
            "/api/sales/numbers/report.csv?from=2026-11-01&to=2026-12-27",
            Some(&s),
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
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let lines: Vec<&str> = text
        .trim_start_matches('\u{feff}')
        .trim_end()
        .split("\r\n")
        .collect();
    assert!(
        lines[0].starts_with("\"Exact numbers, 2026-12-14 to 2026-12-27\""),
        "{text}"
    );
    assert!(
        lines[1].starts_with("\"Rep\",\"Market\",\"Working days\""),
        "{text}"
    );
    assert!(lines[2].starts_with("\"Ravi Rep\""), "{text}");
    assert!(lines[3].starts_with("\"Total\""), "{text}");
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("\"From lead statuses, approximate")),
        "{text}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("\"2026-11\",\"Ravi Rep\",\"1\",\"0\",\"0\",\"0\",\"1\"")),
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
}

/// A rep with no call and no booking in the period is still listed, and counted in the team's
/// numbers, when a next action of theirs is overdue now or a lead was given to them. The report
/// also carries the reps a rep can be picked from.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_with_overdue_next_actions_or_new_leads_but_no_calls_is_listed(pool: PgPool) {
    let h = harness(pool).await;
    h.clock.set(dec(29, 9, 0));
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_b), "Beta")
        .await
        .unwrap();
    // Due Mon 7 Dec, before the period: overdue now, but no follow-up due in the period.
    let late = fx::person(&mut c, co, "Late", "CB", Some("+919800000041"))
        .await
        .unwrap();
    sqlx::query("update app.sales_people set follow_up_on = '2026-12-07' where id = $1")
        .bind(late.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    // Given Tue 22 Dec and never called: late by Thu 24 Dec.
    let fresh = fx::person(&mut c, co, "Fresh", "UNKNOWN", Some("+919800000042"))
        .await
        .unwrap();
    given(&mut c, fresh, None, Some(w.rep_b), dec(22, 4, 0)).await;
    drop(c);

    let (st, b) = get(
        &h,
        w.lead,
        "/api/sales/numbers/report?from=2026-12-21&to=2026-12-27",
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let e = &b["exact"];
    let rina = &rep_of(&e["reps"], w.rep_b)["metrics"];
    assert_eq!(rina["calls_per_day"]["count"], 0, "{rina}");
    assert_eq!(rina["overdue_now"], 1, "{rina}");
    assert_eq!(nd(&rina["new_leads_called"]), ratio(0, 1), "{rina}");
    assert_eq!(e["totals"]["overdue_now"], 1, "{e}");
    assert_eq!(nd(&e["totals"]["new_leads_called"]), ratio(0, 1), "{e}");
    // Ravi has nothing at all: still hidden.
    assert!(!has_rep(&e["reps"], w.rep_a), "{e}");
    // The picker's reps: everyone who takes leads, even with one rep chosen.
    for q in ["", "&rep_id="] {
        let uri = if q.is_empty() {
            "/api/sales/numbers/report?from=2026-12-21&to=2026-12-27".to_string()
        } else {
            format!(
                "/api/sales/numbers/report?from=2026-12-21&to=2026-12-27{q}{}",
                w.rep_a
            )
        };
        let (_, b) = get(&h, w.lead, &uri).await;
        assert!(has_rep(&b["reps"], w.rep_a), "{b}");
        assert!(has_rep(&b["reps"], w.rep_b), "{b}");
        assert_eq!(rep_of(&b["reps"], w.rep_b)["name"], "Rina Rep");
    }
    // A rep gets only themself.
    let (_, b) = get(
        &h,
        w.rep_b,
        "/api/sales/numbers/report?from=2026-12-21&to=2026-12-27",
    )
    .await;
    assert_eq!(b["reps"].as_array().unwrap().len(), 1, "{b}");
    assert_eq!(b["reps"][0]["rep_id"], json!(w.rep_b.to_string()));
    assert_eq!(b["exact"]["totals"]["overdue_now"], 1, "{b}");
}
