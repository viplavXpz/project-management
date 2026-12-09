//! Sales CRM API tests, owned by lane B: leave and leavers (task B4).

use axum::http::{Method, StatusCode};
use db::sales::day::record_attempt;
use db::sales::testing as fx;
use domain::ids::UserId;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::retry::{at_in, ist, send, world};
use super::today::{item, names, person_with, totals};
use super::topup::run_jobs;
use crate::common::*;

const TUE: (i32, u32, u32) = (2026, 12, 8);

async fn cover(
    h: &Harness,
    lead: UserId,
    covered: UserId,
    covering: UserId,
    from: &str,
    to: &str,
) -> (StatusCode, Value) {
    send(
        h,
        Method::POST,
        "/api/sales/cover",
        lead,
        Some(json!({ "covered_rep": covered, "covering_rep": covering, "from_on": from, "to_on": to })),
    )
    .await
}

async fn wrap_up_status(h: &Harness, who: UserId, person: impl std::fmt::Display) -> StatusCode {
    let (status, _) = send(
        h,
        Method::POST,
        &format!("/api/sales/people/{person}/wrap-up"),
        who,
        Some(json!({ "source": "phone", "connected": false })),
    )
    .await;
    status
}

/// Whether `who` can open the person (no side effects, unlike a wrap-up).
async fn open_status(h: &Harness, who: UserId, person: impl std::fmt::Display) -> StatusCode {
    let (status, _) = send(
        h,
        Method::GET,
        &format!("/api/sales/people/{person}"),
        who,
        None,
    )
    .await;
    status
}

async fn owner(h: &Harness, p: impl Into<Uuid>) -> Option<Uuid> {
    sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
        .bind(p.into())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn during_cover_the_covering_rep_sees_and_can_wrap_up_the_due_people_only(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    h.clock.set(ist(TUE, 10, 0));
    let a = Some(w.rep_a);
    let due = person_with(&h, &w, a, "Due", "CB", "follow_up_on = '2026-12-08'").await;
    let timed = person_with(
        &h,
        &w,
        a,
        "Timed",
        "CB",
        "follow_up_on = '2026-12-08', follow_up_time = '16:00'",
    )
    .await;
    let retry = person_with(
        &h,
        &w,
        a,
        "Retry",
        "NR",
        "next_try_at = '2026-12-08 09:00+05:30', tries = 1",
    )
    .await;
    let later = person_with(&h, &w, a, "Later", "CB", "follow_up_on = '2026-12-09'").await;
    let fresh = person_with(&h, &w, a, "Fresh", "UNKNOWN", "").await;
    let after = person_with(&h, &w, a, "After", "CB", "follow_up_on = '2026-12-20'").await;

    let (status, body) = cover(&h, w.lead, w.rep_a, w.rep_b, "2026-12-08", "2026-12-10").await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["active"], json!(true));
    assert_eq!(body["covered_name"], json!("Ravi Rep"));
    assert_eq!(body["covering_name"], json!("Rina Rep"));

    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_b, None).await;
    assert_eq!(totals(&today), [1, 1, 1, 0], "{today}");
    assert_eq!(
        item(&today, "Due")["reason"],
        json!("today · covering for Ravi Rep")
    );
    assert_eq!(names(&today, "timed"), ["Timed"]);
    assert_eq!(names(&today, "retry"), ["Retry"]);

    // The due people (to the cover's end) can be opened and wrapped up; nobody else.
    for p in [due, timed, retry, later] {
        assert_eq!(wrap_up_status(&h, w.rep_b, p).await, StatusCode::OK, "{p}");
    }
    for p in [fresh, after] {
        assert_eq!(
            wrap_up_status(&h, w.rep_b, p).await,
            StatusCode::NOT_FOUND,
            "{p}"
        );
    }
    let studio = w.studio;
    let now = ist(TUE, 10, 5);
    db::tx::with_user(&h.db.app, w.rep_b, async |c| {
        record_attempt(c, studio, retry, false, now).await
    })
    .await
    .unwrap();

    // The covered rep's away dates now hold the cover, and they get no fresh leads.
    let (_, reps) = send(&h, Method::GET, "/api/sales/reps", w.lead, None).await;
    let rep_a = reps["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["user_id"] == json!(w.rep_a))
        .unwrap();
    assert_eq!(
        rep_a["away"],
        json!([{ "from": "2026-12-08", "to": "2026-12-10" }])
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ownership_does_not_change_and_after_the_cover_they_are_gone_again(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    h.clock.set(ist(TUE, 10, 0));
    let due = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Due",
        "CB",
        "follow_up_on = '2026-12-08'",
    )
    .await;
    let (status, body) = cover(&h, w.lead, w.rep_a, w.rep_b, "2026-12-08", "2026-12-09").await;
    assert_eq!(status, StatusCode::CREATED);
    let id = body["id"].as_str().unwrap().to_string();
    assert_eq!(owner(&h, due).await, Some(w.rep_a.as_uuid()));
    let (_, covers) = send(&h, Method::GET, "/api/sales/cover", w.lead, None).await;
    assert_eq!(covers["covers"].as_array().unwrap().len(), 1);

    // The day after the cover: the tick ends it.
    h.clock.set(ist((2026, 12, 10), 9, 0));
    run_jobs(&h).await;
    assert_eq!(
        wrap_up_status(&h, w.rep_b, due).await,
        StatusCode::NOT_FOUND
    );
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_b, None).await;
    assert_eq!(totals(&today), [0, 0, 0, 0]);
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_a, None).await;
    assert_eq!(
        item(&today, "Due")["reason"],
        json!("2 days late"),
        "back with the owner, nothing lost"
    );
    assert_eq!(owner(&h, due).await, Some(w.rep_a.as_uuid()));

    // Ending a cover takes its dates out of the away dates.
    let (status, _) = send(
        &h,
        Method::DELETE,
        &format!("/api/sales/cover/{id}"),
        w.lead,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = send(
        &h,
        Method::DELETE,
        &format!("/api/sales/cover/{id}"),
        w.lead,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, reps) = send(&h, Method::GET, "/api/sales/reps", w.lead, None).await;
    let rep_a = reps["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["user_id"] == json!(w.rep_a))
        .unwrap();
    assert_eq!(rep_a["away"], json!([]));
    let actions: Vec<String> = sqlx::query_scalar(
        "select action from app.audit_events where action like 'sales.cover%' order by at, action",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(actions, ["sales.cover_started", "sales.cover_ended"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_tick_uses_the_clock_not_the_database_time(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // Years from the database's own date: only the clock can start this cover.
    h.clock.set(ist((2030, 1, 4), 10, 0));
    let due = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Due",
        "CB",
        "follow_up_on = '2030-01-07'",
    )
    .await;
    let (status, body) = cover(&h, w.lead, w.rep_a, w.rep_b, "2030-01-07", "2030-01-08").await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(body["active"], json!(false));
    assert_eq!(open_status(&h, w.rep_b, due).await, StatusCode::NOT_FOUND);

    h.clock.set(ist((2030, 1, 7), 0, 5));
    run_jobs(&h).await;
    assert_eq!(open_status(&h, w.rep_b, due).await, StatusCode::OK);
    // In the covered rep's zone: a London rep's cover starts at London midnight.
    sqlx::query("update app.sales_cover set active = false")
        .execute(&h.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value) \
         values ($1, $2, 'day.rep', '{\"time_zone\": \"Europe/London\"}')",
    )
    .bind(w.studio.as_uuid())
    .bind(w.rep_a.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    h.clock.set(at_in("Europe/London", (2030, 1, 6), 23, 0));
    run_jobs(&h).await;
    assert_eq!(open_status(&h, w.rep_b, due).await, StatusCode::NOT_FOUND);
    h.clock.set(at_in("Europe/London", (2030, 1, 7), 0, 20));
    run_jobs(&h).await;
    assert_eq!(open_status(&h, w.rep_b, due).await, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn hand_over_splits_evenly_and_keeps_companies_whole(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    for (name, n) in [("Three", 3), ("TwoA", 2), ("TwoB", 2), ("One", 1)] {
        let co = fx::company(&mut c, w.studio, Some(w.rep_a), name)
            .await
            .unwrap();
        for i in 0..n {
            fx::person(&mut c, co, &format!("{name} {i}"), "CB", None)
                .await
                .unwrap();
        }
    }
    fx::person_alone(&mut c, w.studio, Some(w.rep_a), "Alone", "NR", None)
        .await
        .unwrap();
    drop(c);
    let (status, body) = send(
        &h,
        Method::POST,
        &format!("/api/sales/reps/{}/hand-over", w.rep_a),
        w.lead,
        Some(json!({ "to": [w.rep_b, w.lead] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["moved"],
        json!([{ "rep_id": w.rep_b, "people": 5 }, { "rep_id": w.lead, "people": 4 }])
    );
    let counts: Vec<(Option<Uuid>, i64)> = sqlx::query_as(
        "select owner_id, count(*) from app.sales_people group by owner_id order by count(*) desc",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        counts,
        [(Some(w.rep_b.as_uuid()), 5), (Some(w.lead.as_uuid()), 4)]
    );
    let split: i64 = sqlx::query_scalar(
        "select count(*) from (select company_id from app.sales_people where company_id is not null \
         group by company_id having count(distinct owner_id) > 1) x",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(split, 0);
    let companies_left: i64 =
        sqlx::query_scalar("select count(*) from app.sales_companies where owner_id = $1")
            .bind(w.rep_a.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(companies_left, 0);

    // To a single rep: everything.
    let (status, body) = send(
        &h,
        Method::POST,
        &format!("/api/sales/reps/{}/hand-over", w.rep_b),
        w.lead,
        Some(json!({ "to": [w.rep_a] })),
    )
    .await;
    assert_eq!(
        (status, &body["moved"]),
        (StatusCode::OK, &json!([{ "rep_id": w.rep_a, "people": 5 }]))
    );
    let (status, _) = send(
        &h,
        Method::POST,
        &format!("/api/sales/reps/{}/hand-over", w.rep_b),
        w.lead,
        Some(json!({ "to": [w.artist] })),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = send(
        &h,
        Method::POST,
        &format!("/api/sales/reps/{}/hand-over", w.rep_b),
        w.lead,
        Some(json!({ "to": [] })),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_cannot_create_a_cover(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (status, body) = cover(&h, w.lead, w.rep_a, w.rep_b, "2026-12-08", "2026-12-09").await;
    assert_eq!(status, StatusCode::CREATED);
    let id = body["id"].as_str().unwrap().to_string();
    for who in [w.rep_a, w.rep_b, w.artist] {
        let (status, _) = cover(&h, who, w.rep_a, w.rep_b, "2026-12-08", "2026-12-09").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(&h, Method::GET, "/api/sales/cover", who, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(
            &h,
            Method::DELETE,
            &format!("/api/sales/cover/{id}"),
            who,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = send(
            &h,
            Method::POST,
            &format!("/api/sales/reps/{}/hand-over", w.rep_a),
            who,
            Some(json!({ "to": [w.rep_b] })),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, body) = cover(&h, w.lead, w.rep_a, w.rep_a, "2026-12-08", "2026-12-09").await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "same_rep" })
        )
    );
    let (status, _) = cover(&h, w.lead, w.rep_a, w.rep_b, "2026-12-09", "2026-12-08").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = cover(&h, w.lead, w.rep_a, w.artist, "2026-12-08", "2026-12-09").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------------------------------
// The sales team: giving and taking sales roles (task B9, foundation review I6)
// ---------------------------------------------------------------------------------------

async fn role_of(h: &Harness, user: UserId) -> Option<String> {
    sqlx::query_scalar(
        "select r.builtin_key from app.sales_grants g join app.roles r on r.id = g.role_id where g.user_id = $1",
    )
    .bind(user.as_uuid())
    .fetch_optional(&h.db.admin)
    .await
    .unwrap()
    .flatten()
}

async fn put_role(h: &Harness, who: UserId, user: UserId, role: Value) -> (StatusCode, Value) {
    send(
        h,
        Method::PUT,
        &format!("/api/sales/reps/{user}/role"),
        who,
        Some(json!({ "role": role })),
    )
    .await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_gives_and_takes_sales_roles(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (status, body) = send(&h, Method::GET, "/api/sales/reps/team", w.admin, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let people: Vec<(String, Value)> = body["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["name"].as_str().unwrap().to_string(), p["role"].clone()))
        .collect();
    assert_eq!(
        people,
        [
            ("Arun Artist".to_string(), Value::Null),
            ("Asha Admin".to_string(), Value::Null),
            ("Lata Lead".to_string(), json!("sales_lead")),
            ("Ravi Rep".to_string(), json!("sales_rep")),
            ("Rina Rep".to_string(), json!("sales_rep")),
        ]
    );

    let (status, body) = put_role(&h, w.admin, w.artist, json!("sales_rep")).await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({ "role": "sales_rep" }))
    );
    assert_eq!(role_of(&h, w.artist).await.as_deref(), Some("sales_rep"));
    let (status, _) = put_role(&h, w.admin, w.artist, json!("sales_lead")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(role_of(&h, w.artist).await.as_deref(), Some("sales_lead"));
    let (status, body) = put_role(&h, w.admin, w.artist, Value::Null).await;
    assert_eq!((status, body), (StatusCode::OK, json!({ "role": null })));
    assert_eq!(role_of(&h, w.artist).await, None);

    let audits: Vec<Value> = sqlx::query_scalar(
        "select data from app.audit_events where action = 'sales.role_changed' and target_id = $1 order by at, id",
    )
    .bind(w.artist.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        audits,
        [
            json!({ "from": null, "to": "sales_rep" }),
            json!({ "from": "sales_rep", "to": "sales_lead" }),
            json!({ "from": "sales_lead", "to": null }),
        ]
    );

    let (status, body) = put_role(&h, w.admin, w.artist, json!("admin")).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "unknown_role" })
        )
    );
    let (status, _) = put_role(&h, w.admin, UserId(Uuid::now_v7()), json!("sales_rep")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "an unknown user");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_sales_lead_without_users_manage_gets_404(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (status, _) = send(&h, Method::GET, "/api/sales/reps/team", w.lead, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = put_role(&h, w.lead, w.artist, json!("sales_rep")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(role_of(&h, w.artist).await, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn users_manage_alone_cannot_give_sales_lead(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // A studio role with users.manage, held by someone who is also a sales rep.
    let role: Uuid = sqlx::query_scalar(
        "insert into app.roles (studio_id, side, name, project_scope) values ($1, 'studio', 'People admin', 'all') returning id",
    )
    .bind(w.studio.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    sqlx::query("insert into app.role_capabilities (role_id, studio_id, cap_key) values ($1, $2, 'users.manage')")
        .bind(role)
        .bind(w.studio.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let manager = h
        .studio
        .staff("Mona Manager", "mona@xperie.nz", domain::ids::RoleId(role))
        .await
        .unwrap();
    h.studio
        .sales_grant(manager, w.roles.sales_rep)
        .await
        .unwrap();

    // They hold sales.use, so they may give Sales rep; not Sales lead, nor take it away.
    let (status, _) = put_role(&h, manager, w.artist, json!("sales_rep")).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = put_role(&h, manager, w.artist, json!("sales_lead")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(role_of(&h, w.artist).await.as_deref(), Some("sales_rep"));
    let (status, _) = put_role(&h, manager, w.lead, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(role_of(&h, w.lead).await.as_deref(), Some("sales_lead"));
    let (status, _) = put_role(&h, manager, w.lead, json!("sales_rep")).await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "nor turn a Sales lead into a rep"
    );
    assert_eq!(role_of(&h, w.lead).await.as_deref(), Some("sales_lead"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_artist_gets_404_on_the_sales_team(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    for who in [w.artist, w.rep_a] {
        let (status, _) = send(&h, Method::GET, "/api/sales/reps/team", who, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        let (status, _) = put_role(&h, who, w.artist, json!("sales_rep")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let res = h
        .call(Method::GET, "/api/sales/reps/team", None, None)
        .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_covering_rep_saves_wrap_ups_that_take_the_person_out_of_the_cover(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    h.clock.set(ist(TUE, 10, 0));
    let a = Some(w.rep_a);
    let cb = person_with(&h, &w, a, "Callback", "CB", "follow_up_on = '2026-12-08'").await;
    let nr = person_with(
        &h,
        &w,
        a,
        "No reply",
        "NR",
        "next_try_at = '2026-12-08 09:00+05:30', tries = 1",
    )
    .await;
    // A one-day cover: Tuesday to Tuesday.
    let (status, body) = cover(&h, w.lead, w.rep_a, w.rep_b, "2026-12-08", "2026-12-08").await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    // Rep B rings the call-back from the browser; it connects.
    let call = {
        let mut c = h.db.admin.acquire().await.unwrap();
        fx::call(&mut c, cb, w.rep_b, "answered", ist(TUE, 9, 55))
            .await
            .unwrap()
    };
    // Connected, call back next Monday: past the cover's end.
    let (status, body) = send(
        &h,
        Method::POST,
        &format!("/api/sales/people/{cb}/wrap-up"),
        w.rep_b,
        Some(json!({
            "call_id": call, "source": "browser", "connected": true, "remark": "Busy this week",
            "status": { "code": "CB", "follow_up_on": "2026-12-14" },
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Not connected: the next try (two working days on) is past the cover's end too.
    let (status, body) = send(
        &h,
        Method::POST,
        &format!("/api/sales/people/{nr}/wrap-up"),
        w.rep_b,
        Some(json!({ "source": "phone", "connected": false })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for p in [cb, nr] {
        let entries: i64 = sqlx::query_scalar(
            "select count(*) from app.sales_timeline where person_id = $1 and kind = 'call' and actor_id = $2",
        )
        .bind(p.as_uuid())
        .bind(w.rep_b.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
        assert_eq!(entries, 1, "{p}");
    }
    let (_, pending) = send(
        &h,
        Method::GET,
        "/api/sales/calls/pending-wrap-up",
        w.rep_b,
        None,
    )
    .await;
    assert_eq!(pending, json!([]));
    // Ownership did not change; the people are out of rep B's sight again.
    assert_eq!(owner(&h, cb).await, Some(w.rep_a.as_uuid()));
    assert_eq!(open_status(&h, w.rep_b, cb).await, StatusCode::NOT_FOUND);
    // A status change from the person page that takes a covered person out of the cover works
    // the same way.
    let fp = person_with(&h, &w, a, "Prospect", "CB", "follow_up_on = '2026-12-08'").await;
    let (status, body) = send(
        &h,
        Method::POST,
        &format!("/api/sales/people/{fp}/status"),
        w.rep_b,
        Some(json!({ "code": "FP", "follow_up_on": "2027-03-01" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}
