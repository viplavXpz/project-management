//! Lane H: the team board (design §9.4).

use axum::http::{Method, StatusCode};
use chrono::{DateTime, TimeZone, Utc};
use db::sales::testing as fx;
use domain::ids::UserId;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

/// 2026-12-01 09:00 UTC (the harness clock): 14:30 in Kolkata, 04:00 in New York.
fn at(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h, m, 0).unwrap()
}

async fn rep_setting(h: &Harness, user: UserId, key: &str, value: Value) {
    let mut c = h.db.admin.acquire().await.unwrap();
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value) values ($1, $2, $3, $4)",
    )
    .bind(h.studio.id.as_uuid())
    .bind(user.as_uuid())
    .bind(key)
    .bind(value)
    .execute(&mut *c)
    .await
    .unwrap();
}

async fn board(h: &Harness, user: UserId) -> (StatusCode, Value) {
    let s = h.session_for(user).await;
    let res = h
        .call(Method::GET, "/api/sales/board", Some(&s), None)
        .await;
    (res.status(), body_json(res).await)
}

/// A rep's flags without "Behind on calls" (UX review 7.1), for a test about another flag: by
/// mid-morning a rep who has called one person or none is behind on calls as well.
fn flags_but_calls(r: &Value) -> Value {
    json!(
        r["flags"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|f| *f != "behind_on_calls")
            .collect::<Vec<_>>()
    )
}

fn rep(b: &Value, id: UserId) -> &Value {
    b["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rep_id"] == json!(id.to_string()))
        .unwrap_or_else(|| panic!("no row for {id}: {b}"))
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_board_counts_each_rep_in_their_own_day(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    rep_setting(
        &h,
        w.rep_b,
        "day.rep",
        json!({ "time_zone": "America/New_York" }),
    )
    .await;
    let co_a = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let co_b = fx::company(&mut c, w.studio, Some(w.rep_b), "Beta")
        .await
        .unwrap();
    let pa = fx::person(&mut c, co_a, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    let pb = fx::person(&mut c, co_b, "Bela", "UNKNOWN", Some("+919800000002"))
        .await
        .unwrap();
    // 00:30 UTC is 06:00 in Kolkata (today) and 19:30 the evening before in New York.
    for (p, r) in [(pa, w.rep_a), (pb, w.rep_b)] {
        fx::call(&mut c, p, r, "no_answer", at(1, 0, 30))
            .await
            .unwrap();
        fx::call(&mut c, p, r, "answered", at(1, 6, 0))
            .await
            .unwrap();
    }
    drop(c);
    let (status, b) = board(&h, w.lead).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    assert_eq!(rep(&b, w.rep_a)["dials_today"], 2);
    assert_eq!(rep(&b, w.rep_b)["dials_today"], 1);
    assert_eq!(rep(&b, w.rep_a)["target"], 50);
    // Both calls are inside the three-day window for both reps.
    assert_eq!(rep(&b, w.rep_a)["pickup_rate_3d"], 0.5);
    assert_eq!(rep(&b, w.rep_b)["pickup_rate_3d"], 0.5);
    assert_eq!(rep(&b, w.rep_a)["team_pickup_rate_3d"], 0.5);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_called_counts_a_person_once_and_dials_count_every_call(pool: PgPool) {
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
    for m in [0, 10, 20] {
        fx::call(&mut c, p1, w.rep_a, "no_answer", at(1, 5, m))
            .await
            .unwrap();
    }
    fx::call(&mut c, p2, w.rep_a, "no_answer", at(1, 6, 0))
        .await
        .unwrap();
    drop(c);
    let (_, b) = board(&h, w.lead).await;
    let r = rep(&b, w.rep_a);
    assert_eq!(r["dials_today"], 4);
    assert_eq!(r["called_today"], 2);
}

/// Round 6, 2.2 (sdr #3): the board judges the calls target by the calls made, as Today and My
/// numbers count them: 30 counted calls to 12 people by mid-afternoon are not "Behind on calls",
/// 12 calls to 12 people are; a repeated miss logged by hand (not counted, D11) adds nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn behind_on_calls_goes_by_the_calls_made_not_the_people(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co_a = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let co_b = fx::company(&mut c, w.studio, Some(w.rep_b), "Beta")
        .await
        .unwrap();
    let mut a_people = Vec::new();
    let mut b_people = Vec::new();
    for i in 0..12 {
        a_people.push(
            fx::person(
                &mut c,
                co_a,
                &format!("A{i}"),
                "UNKNOWN",
                Some(&format!("+9198000010{i:02}")),
            )
            .await
            .unwrap(),
        );
        b_people.push(
            fx::person(
                &mut c,
                co_b,
                &format!("B{i}"),
                "UNKNOWN",
                Some(&format!("+9198000020{i:02}")),
            )
            .await
            .unwrap(),
        );
    }
    // Rep A: 30 calls to 12 people. Rep B: one call each to 12 people, and one repeated miss
    // logged by hand that does not count.
    for m in 0..30 {
        fx::call(
            &mut c,
            a_people[m % 12],
            w.rep_a,
            "no_answer",
            at(1, 4, 0) + chrono::Duration::minutes(m as i64),
        )
        .await
        .unwrap();
    }
    for (m, p) in b_people.iter().enumerate() {
        fx::call(
            &mut c,
            *p,
            w.rep_b,
            "no_answer",
            at(1, 4, 0) + chrono::Duration::minutes(m as i64),
        )
        .await
        .unwrap();
    }
    let repeat = fx::call(&mut c, b_people[0], w.rep_b, "no_answer", at(1, 5, 0))
        .await
        .unwrap();
    sqlx::query("update app.sales_calls set counted = false where id = $1")
        .bind(repeat.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let (_, b) = board(&h, w.lead).await;
    let (ra, rb) = (rep(&b, w.rep_a), rep(&b, w.rep_b));
    assert_eq!(
        (&ra["dials_today"], &ra["called_today"]),
        (&json!(30), &json!(12))
    );
    assert_eq!(
        (&rb["dials_today"], &rb["called_today"]),
        (&json!(12), &json!(12))
    );
    assert!(ra["expected_called_by_now"].as_i64().unwrap() > 12, "{b}");
    assert!(
        !ra["flags"]
            .as_array()
            .unwrap()
            .contains(&json!("behind_on_calls")),
        "{b}"
    );
    assert!(
        rb["flags"]
            .as_array()
            .unwrap()
            .contains(&json!("behind_on_calls")),
        "{b}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_gets_404(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    drop(c);
    for who in [w.rep_a, w.artist] {
        let (status, _) = board(&h, who).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    for who in [w.lead, w.admin] {
        let (status, _) = board(&h, who).await;
        assert_eq!(status, StatusCode::OK);
    }
}

async fn late_people(c: &mut sqlx::PgConnection, w: &fx::SalesWorld, rep: UserId, n: usize) {
    let co = fx::company(c, w.studio, Some(rep), &format!("Late {rep}"))
        .await
        .unwrap();
    for i in 0..n {
        let p = fx::person(
            c,
            co,
            &format!("Late {i}"),
            "CB",
            Some(&format!("+9198000{i:05}")),
        )
        .await
        .unwrap();
        sqlx::query("update app.sales_people set follow_up_on = '2026-11-20' where id = $1")
            .bind(p.as_uuid())
            .execute(&mut *c)
            .await
            .unwrap();
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_away_rep_is_marked_and_not_flagged(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    late_people(&mut c, &w, w.rep_a, 6).await;
    late_people(&mut c, &w, w.rep_b, 6).await;
    drop(c);
    rep_setting(
        &h,
        w.rep_b,
        "day.away",
        json!([{ "from": "2026-11-30", "to": "2026-12-02" }]),
    )
    .await;
    let (_, b) = board(&h, w.lead).await;
    let a = rep(&b, w.rep_a);
    assert_eq!(a["late_follow_ups"], 6);
    // UX review 7.1: nobody called today, so behind on calls too; calls come first.
    assert_eq!(
        a["flags"],
        json!(["behind_on_calls", "behind_on_follow_ups"])
    );
    assert_eq!(a["away_today"], false);
    let away = rep(&b, w.rep_b);
    assert_eq!(away["away_today"], true);
    assert_eq!(away["late_follow_ups"], 6);
    assert_eq!(away["flags"], json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_with_few_dials_is_not_flagged_for_pickup(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co_a = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let co_b = fx::company(&mut c, w.studio, Some(w.rep_b), "Beta")
        .await
        .unwrap();
    let pa = fx::person(&mut c, co_a, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    let pb = fx::person(&mut c, co_b, "Bela", "UNKNOWN", Some("+919800000002"))
        .await
        .unwrap();
    // Rep A: 3 dials, none answered. Rep B: 70 dials, a fifth answered.
    for m in 0..3 {
        fx::call(&mut c, pa, w.rep_a, "no_answer", at(1, 4, m))
            .await
            .unwrap();
    }
    for m in 0..70 {
        let result = if m % 5 == 0 { "answered" } else { "no_answer" };
        fx::call(
            &mut c,
            pb,
            w.rep_b,
            result,
            at(1, 3, 0) + chrono::Duration::minutes(m),
        )
        .await
        .unwrap();
    }
    drop(c);
    let (_, b) = board(&h, w.lead).await;
    assert_eq!(flags_but_calls(rep(&b, w.rep_a)), json!([]));
    assert_eq!(flags_but_calls(rep(&b, w.rep_b)), json!([]));
    // UX review 7.1: one person called by mid-morning is behind on calls, whatever the dials.
    assert_eq!(rep(&b, w.rep_a)["flags"], json!(["behind_on_calls"]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_far_below_the_team_is_flagged(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co_a = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let co_b = fx::company(&mut c, w.studio, Some(w.rep_b), "Beta")
        .await
        .unwrap();
    let pa = fx::person(&mut c, co_a, "Anu", "UNKNOWN", Some("+919800000001"))
        .await
        .unwrap();
    let pb = fx::person(&mut c, co_b, "Bela", "UNKNOWN", Some("+919800000002"))
        .await
        .unwrap();
    // A: 60 dials, 1 answered. B: 60 dials, 30 answered. Team 31/120 = 26%; A is at 1.7%.
    for m in 0..60 {
        let a = if m == 0 { "answered" } else { "no_answer" };
        let b = if m < 30 { "answered" } else { "no_answer" };
        let t = at(1, 2, 0) + chrono::Duration::minutes(m);
        fx::call(&mut c, pa, w.rep_a, a, t).await.unwrap();
        fx::call(&mut c, pb, w.rep_b, b, t).await.unwrap();
    }
    drop(c);
    let (_, b) = board(&h, w.lead).await;
    // 60 calls by mid-afternoon are not behind on calls, though all went to one person: the
    // target is a number of calls (round 6, 2.2). Pick-up is still far below the team.
    assert_eq!(rep(&b, w.rep_a)["flags"], json!(["pickup_far_below_team"]));
    assert_eq!(rep(&b, w.rep_b)["flags"], json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_board_alerts_on_fresh_leads_parked_leads_and_the_number(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    // Three fresh leads (unassigned, UNKNOWN, a valid main phone) and one without a phone.
    for i in 0..3 {
        fx::person_alone(
            &mut c,
            w.studio,
            None,
            &format!("Fresh {i}"),
            "UNKNOWN",
            Some(&format!("+91980000010{i}")),
        )
        .await
        .unwrap();
    }
    fx::person_alone(&mut c, w.studio, None, "No phone", "UNKNOWN", None)
        .await
        .unwrap();
    let parked = fx::person_alone(
        &mut c,
        w.studio,
        Some(w.rep_a),
        "Parked",
        "NR",
        Some("+919800000200"),
    )
    .await
    .unwrap();
    sqlx::query("update app.sales_people set parked_at = '2026-11-28T00:00:00Z' where id = $1")
        .bind(parked.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    // A closed lead that kept its park mark is not waiting for review, as the Parked list
    // leaves it out (data #3, round 5).
    let closed = fx::person_alone(
        &mut c,
        w.studio,
        Some(w.rep_a),
        "Parked then closed",
        "NR",
        Some("+919800000201"),
    )
    .await
    .unwrap();
    sqlx::query(
        "update app.sales_people set parked_at = '2026-11-28T00:00:00Z', lane = 'closed' where id = $1",
    )
    .bind(closed.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.sales_settings (studio_id, key, value) values ($1, 'chat.number_health', '{\"rating\":\"RED\"}')",
    )
    .bind(w.studio.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);
    let (_, b) = board(&h, w.lead).await;
    assert_eq!(
        b["alerts"],
        json!([
            { "kind": "fresh_leads_low", "days_left": 0, "left": 3, "market": "india" },
            { "kind": "parked_waiting", "count": 1 },
            { "kind": "number_rating_dropped", "rating": "RED" }
        ])
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lead_settings_round_trip_and_are_for_settings_holders(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    drop(c);
    let lead = h.session_for(w.lead).await;
    let got = body_json(
        h.call(Method::GET, "/api/sales/settings/lead", Some(&lead), None)
            .await,
    )
    .await;
    assert_eq!(got["board"]["pickup_min_dials"], 60);
    assert_eq!(got["lost_reasons"][0], "Budget");
    let put = json!({
        "board": { "pickup_ratio": 0.4, "pickup_days": 2, "pickup_min_dials": 30, "late_follow_ups": 8, "fresh_days": 7 },
        "lost_reasons": [" Price ", "price", "Timing"]
    });
    let res = h
        .call(
            Method::PUT,
            "/api/sales/settings/lead",
            Some(&lead),
            Some(put.clone()),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let got = body_json(
        h.call(Method::GET, "/api/sales/settings/lead", Some(&lead), None)
            .await,
    )
    .await;
    assert_eq!(got["board"]["late_follow_ups"], 8);
    assert_eq!(got["lost_reasons"], json!(["Price", "Timing"]));
    let bad = json!({ "board": { "pickup_days": 0 }, "lost_reasons": ["x"] });
    let res = h
        .call(
            Method::PUT,
            "/api/sales/settings/lead",
            Some(&lead),
            Some(bad),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let rep = h.session_for(w.rep_a).await;
    for method in [Method::GET, Method::PUT] {
        let res = h
            .call(
                method,
                "/api/sales/settings/lead",
                Some(&rep),
                Some(put.clone()),
            )
            .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }
}
