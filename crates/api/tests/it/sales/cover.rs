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
    // D1: Replied comes first (nobody replied here).
    assert_eq!(totals(&today), [0, 1, 1, 1, 0], "{today}");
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
    assert_eq!(totals(&today), [0, 0, 0, 0, 0]);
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
    // People, not companies, are handed out (15 Dec): rep A keeps nobody.
    let left: i64 = sqlx::query_scalar("select count(*) from app.sales_people where owner_id = $1")
        .bind(w.rep_a.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(left, 0);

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
// The sales team (task B9, foundation review I6). One role per person since 10 Dec 2026: the
// sales roles are given in Admin > People (`sales/one_role.rs`); the rule of giving one stays.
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

async fn put_role(
    h: &Harness,
    who: UserId,
    user: UserId,
    role: impl std::fmt::Display,
) -> (StatusCode, Value) {
    send(
        h,
        Method::PATCH,
        &format!("/api/admin/users/{user}"),
        who,
        Some(json!({ "role_id": role.to_string() })),
    )
    .await
}

async fn custom_role(
    h: &Harness,
    studio: domain::ids::StudioId,
    name: &str,
    scope: &str,
    caps: &[&str],
) -> Uuid {
    let role: Uuid = sqlx::query_scalar(
        "insert into app.roles (studio_id, side, name, project_scope) values ($1, 'studio', $2, $3) returning id",
    )
    .bind(studio.as_uuid())
    .bind(name)
    .bind(scope)
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    for cap in caps {
        sqlx::query(
            "insert into app.role_capabilities (role_id, studio_id, cap_key) values ($1, $2, $3)",
        )
        .bind(role)
        .bind(studio.as_uuid())
        .bind(cap)
        .execute(&h.db.admin)
        .await
        .unwrap();
    }
    role
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn users_manage_alone_cannot_give_sales_lead(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // A studio role with users.manage and sales.use (never a sales grant beside it).
    let role = custom_role(
        &h,
        w.studio,
        "People admin",
        "all",
        &["users.manage", "sales.use", "project.view"],
    )
    .await;
    let manager = h
        .studio
        .staff("Mona Manager", "mona@xperie.nz", domain::ids::RoleId(role))
        .await
        .unwrap();
    let viewer = custom_role(&h, w.studio, "Viewer", "assigned", &["project.view"]).await;
    let tara = h
        .studio
        .staff("Tara Viewer", "tara@xperie.nz", domain::ids::RoleId(viewer))
        .await
        .unwrap();

    // They hold sales.use, so they may give Sales rep; not Sales lead, nor touch a Sales lead.
    let (status, body) = put_role(&h, manager, tara, w.roles.sales_rep).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(role_of(&h, tara).await.as_deref(), Some("sales_rep"));
    let (status, body) = put_role(&h, manager, tara, w.roles.sales_lead).await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "role_exceeds_actor" })
        )
    );
    assert_eq!(role_of(&h, tara).await.as_deref(), Some("sales_rep"));
    let (status, _) = put_role(&h, manager, w.lead, w.roles.sales_rep).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "nor turn a Sales manager into a rep"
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
        let (status, _) = put_role(&h, who, w.artist, w.roles.sales_rep).await;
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

/// Audit 23 Dec: while a rep is away, a lead of theirs with no date who replies reached nobody.
/// A covered lead with a reply waiting is covered: on the covering rep's Today under Replied, in
/// their Inbox and its count, theirs to open and to mark done.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reply_from_a_covered_lead_reaches_the_covering_rep(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    h.clock.set(ist(TUE, 10, 0));
    let a = Some(w.rep_a);
    let replied = person_with(
        &h,
        &w,
        a,
        "Replied",
        "MB",
        "needs_whatsapp_at = '2026-12-08 09:00+05:30', \
         needs_whatsapp_last_at = '2026-12-08 09:30+05:30', needs_preview = 'Send the price list'",
    )
    .await;
    // A missed call back from another lead with no date: the Inbox's too.
    let rang = person_with(
        &h,
        &w,
        a,
        "Rang Back",
        "NR",
        "needs_call_at = '2026-12-08 09:15+05:30', tries = 1",
    )
    .await;
    // Nothing waiting and no date: still not the covering rep's.
    let quiet = person_with(&h, &w, a, "Quiet", "MB", "follow_up_on = '2026-12-20'").await;
    let (_, inbox) = send(&h, Method::GET, "/api/sales/inbox", w.rep_b, None).await;
    assert_eq!(inbox["items"], json!([]), "no cover yet: {inbox}");

    let (status, body) = cover(&h, w.lead, w.rep_a, w.rep_b, "2026-12-08", "2026-12-10").await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_b, None).await;
    assert_eq!(names(&today, "replied"), ["Replied"], "{today}");
    assert!(
        item(&today, "Replied")["reason"]
            .as_str()
            .unwrap()
            .ends_with("covering for Ravi Rep")
    );
    for filter in ["", "?filter=mine"] {
        let (status, inbox) = send(
            &h,
            Method::GET,
            &format!("/api/sales/inbox{filter}"),
            w.rep_b,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{inbox}");
        let ids: Vec<&Value> = inbox["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| &i["person_id"])
            .collect();
        assert_eq!(
            ids,
            [&json!(replied.as_uuid()), &json!(rang.as_uuid())],
            "{filter}: {inbox}"
        );
    }
    let (_, n) = send(&h, Method::GET, "/api/sales/inbox/count", w.rep_b, None).await;
    assert_eq!(n["count"], json!(2), "{n}");
    let (_, n) = send(
        &h,
        Method::GET,
        "/api/sales/inbox/count?filter=unassigned",
        w.rep_b,
        None,
    )
    .await;
    assert_eq!(n["count"], json!(0), "{n}");
    for p in [replied, rang] {
        assert_eq!(open_status(&h, w.rep_b, p).await, StatusCode::OK, "{p}");
    }
    assert_eq!(open_status(&h, w.rep_b, quiet).await, StatusCode::NOT_FOUND);
    // The covering rep answers it: Done clears it, and the lead is the owner's alone again.
    let (status, done) = send(
        &h,
        Method::POST,
        &format!("/api/sales/inbox/{replied}/done"),
        w.rep_b,
        Some(json!({ "seen_at": "2026-12-08T04:00:00Z" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["cleared"], json!(["whatsapp"]));
    assert_eq!(
        open_status(&h, w.rep_b, replied).await,
        StatusCode::NOT_FOUND
    );
    // The owner's own Inbox is as before.
    let (_, n) = send(&h, Method::GET, "/api/sales/inbox/count", w.rep_a, None).await;
    assert_eq!(n["count"], json!(1), "{n}");
}

/// Round 5, 1.6 (sdr #5): a leaver's parked lead handed over starts afresh with its new rep, as
/// after any move by the sales manager: no tries, not parked, free to move on again, due from the
/// start of their next working day (Saturday's hand-over: Monday).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_parked_lead_handed_over_starts_afresh_with_its_new_rep(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let parked = fx::person_alone(&mut c, w.studio, Some(w.rep_a), "Parked", "NR", None)
        .await
        .unwrap();
    sqlx::query(
        "update app.sales_people set tries = 5, parked_at = '2026-12-04 10:00+05:30', \
           reshuffled_at = '2026-12-01 10:00+05:30', last_try_at = '2026-12-04 10:00+05:30' \
         where id = $1",
    )
    .bind(parked.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);
    // Saturday 5 Dec.
    h.clock.set(ist((2026, 12, 5), 15, 0));
    let (status, body) = send(
        &h,
        Method::POST,
        &format!("/api/sales/reps/{}/hand-over", w.rep_a),
        w.lead,
        Some(json!({ "to": [w.rep_b] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let row: (
        Option<Uuid>,
        i32,
        bool,
        bool,
        Option<chrono::DateTime<chrono::Utc>>,
    ) = sqlx::query_as(
        "select owner_id, tries, parked_at is not null, reshuffled_at is not null, \
               next_try_at from app.sales_people where id = $1",
    )
    .bind(parked.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        row,
        (
            Some(w.rep_b.as_uuid()),
            0,
            false,
            false,
            Some(ist((2026, 12, 7), 0, 0))
        )
    );
}
