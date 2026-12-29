//! Lane A, task A2: the wrap-up after a call, through the API.

use axum::http::{Method, StatusCode};
use db::sales::testing as fx;
use domain::clock::Clock;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::people::{person_of, send, setup};
use crate::common::*;

async fn wrap(
    h: &Harness,
    who: domain::ids::UserId,
    p: SalesPersonId,
    body: Value,
) -> (StatusCode, Value) {
    send(
        h,
        who,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        Some(body),
    )
    .await
}

/// (status, tries, follow_up_on, timeline entries, calls)
async fn state(h: &Harness, p: SalesPersonId) -> (String, i32, Option<String>, i64, i64) {
    sqlx::query_as(
        "select p.status, p.tries, p.follow_up_on::text, \
           (select count(*) from app.sales_timeline where person_id = p.id), \
           (select count(*) from app.sales_calls where person_id = p.id) \
         from app.sales_people p where p.id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_answer_sets_nr_counts_the_try_and_adds_one_timeline_entry(pool: PgPool) {
    let (h, w) = setup(pool).await;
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
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["tries"], 1);
    // Lane B's retry rule gives the next try; nobody else is on Today.
    assert!(
        r["next_try_at"].is_string() && r["next_person_id"].is_null(),
        "{r}"
    );
    assert_eq!(r["parked"], false);
    assert_eq!(state(&h, p).await, ("NR".into(), 1, None, 1, 1));
    let (kind, summary, ref_id): (String, String, Option<uuid::Uuid>) =
        sqlx::query_as("select kind, summary, ref_id from app.sales_timeline where person_id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (kind.as_str(), summary.as_str()),
        ("call", "No response. No answer, attempt 1.")
    );
    let (call, number, result, wrapped, tl): (uuid::Uuid, String, String, bool, Option<uuid::Uuid>) = sqlx::query_as(
        "select id, number_e164, result, wrapped_up_at is not null, timeline_id from app.sales_calls where person_id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (number.as_str(), result.as_str(), wrapped),
        ("+919876501234", "no_answer", true)
    );
    assert_eq!(ref_id, Some(call));
    assert!(tl.is_some());
    // A second attempt on another day counts on.
    h.clock.set(h.clock.now() + chrono::Duration::days(1));
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(r["tries"], 2);
    assert_eq!(state(&h, p).await.0, "NR");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_answer_on_a_person_at_cb_keeps_cb(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "CB",
        "+919876501234",
    )
    .await;
    sqlx::query("update app.sales_people set follow_up_on = '2026-12-04' where id = $1")
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    // A lead someone qualified counts no tries (sdr #1, 23 Dec): the call is on record.
    assert_eq!(r["tries"], 0);
    assert_eq!(
        state(&h, p).await,
        ("CB".into(), 0, Some("2026-12-04".into()), 1, 1)
    );
    let summary: String =
        sqlx::query_scalar("select summary from app.sales_timeline where person_id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(summary, "Call back. No answer.");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn connected_saves_status_remark_and_follow_up(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "NR",
        "+919876501234",
    )
    .await;
    sqlx::query("update app.sales_people set tries = 3 where id = $1")
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({
            "source": "phone", "connected": true, "remark": " Liked the mixer film. ",
            "status": { "code": "CB", "follow_up_on": "2026-12-04", "follow_up_time": "15:30:00" },
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["tries"], 0);
    assert_eq!(
        state(&h, p).await,
        ("CB".into(), 0, Some("2026-12-04".into()), 1, 1)
    );
    let (summary, data): (String, Value) =
        sqlx::query_as("select summary, data from app.sales_timeline where person_id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(summary, "Call back. Liked the mixer film.");
    assert_eq!(data["connected"], true);
    let result: String =
        sqlx::query_scalar("select result from app.sales_calls where person_id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(result, "answered");
    // The timeline shows it on the person page.
    let (_, t) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}/timeline"),
        None,
    )
    .await;
    assert_eq!(t["items"][0]["summary"], "Call back. Liked the mixer film.");
    assert_eq!(t["items"][0]["kind"], "call");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn connected_without_a_status_or_ms_without_a_time_is_422_and_nothing_is_saved(pool: PgPool) {
    let (h, w) = setup(pool).await;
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
    for (body, code) in [
        (
            json!({ "source": "phone", "connected": true, "remark": "Great" }),
            "status_required",
        ),
        (
            json!({ "source": "phone", "connected": true, "remark": "Meet", "status": { "code": "MS" } }),
            "meeting_time_required",
        ),
        (
            json!({ "source": "phone", "connected": true, "remark": "Call", "status": { "code": "CB" } }),
            "follow_up_date_required",
        ),
        (
            json!({ "source": "phone", "connected": true, "status": { "code": "WAT" } }),
            "status_gone",
        ),
    ] {
        let (st, r) = wrap(&h, w.rep_a, p, body).await;
        assert_eq!(
            (st, r["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code))
        );
        assert_eq!(
            state(&h, p).await,
            ("UNKNOWN".into(), 0, None, 0, 0),
            "{code}"
        );
    }
    // D3 (owner, 15 Dec): leaving a meeting for NI needs no reason: the closed status is the
    // reason, recorded as such.
    let q = person_of(
        &h,
        &w,
        w.rep_a,
        "Lumen",
        "Rohan Shah",
        "MS",
        "+919876501299",
    )
    .await;
    let (st, r) = wrap(
        &h,
        w.rep_a,
        q,
        json!({ "source": "phone", "connected": true, "status": { "code": "NI" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let (status, reason): (String, Option<String>) =
        sqlx::query_as("select status, lost_reason from app.sales_people where id = $1")
            .bind(q.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (status.as_str(), reason.as_deref()),
        ("NI", Some("Not interested"))
    );
    // With a time the meeting is saved.
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({
            "source": "phone", "connected": true,
            "status": { "code": "MS", "email": "client@example.test", "meeting_at": "2026-12-10T10:00:00Z", "meeting_remarks": "Demo" },
        }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let (lane, at): (String, Option<chrono::DateTime<chrono::Utc>>) =
        sqlx::query_as("select lane, meeting_at from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(lane, "meeting");
    assert!(at.is_some());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_phone_call_creates_the_call_row(pool: PgPool) {
    let (h, w) = setup(pool).await;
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
    {
        let mut c = h.db.admin.acquire().await.unwrap();
        fx::phone_for(&mut c, w.studio, p, "+447911123456", false)
            .await
            .unwrap();
    }
    // The number the rep dialled, when it is another of the person's.
    let (st, _) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false, "number_e164": "+447911123456" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let (rep, number, dir, source, started): (uuid::Uuid, String, String, String, chrono::DateTime<chrono::Utc>) =
        sqlx::query_as(
            "select rep_id, number_e164, direction, source, started_at from app.sales_calls where person_id = $1",
        )
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(rep, w.rep_a.as_uuid());
    assert_eq!(
        (number.as_str(), dir.as_str(), source.as_str()),
        ("+447911123456", "out", "phone")
    );
    assert_eq!(started, h.clock.now());
    let last: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("select last_call_at from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(last, Some(h.clock.now()));
    // The person page counts it.
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    assert_eq!(d["counts"]["calls"], 1);
    // A person with no number at all needs one.
    let alone = {
        let mut c = h.db.admin.acquire().await.unwrap();
        fx::person_alone(
            &mut c,
            w.studio,
            Some(w.rep_a),
            "No Number",
            "UNKNOWN",
            None,
        )
        .await
        .unwrap()
    };
    let (st, r) = wrap(
        &h,
        w.rep_a,
        alone,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(
        (st, r["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("number_required"))
    );
    assert_eq!(state(&h, alone).await, ("UNKNOWN".into(), 0, None, 0, 0));
    // A browser wrap-up must name its call.
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "browser", "connected": false }),
    )
    .await;
    assert_eq!(
        (st, r["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("call_required"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_call_cannot_be_wrapped_up_twice(pool: PgPool) {
    let (h, w) = setup(pool).await;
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
    let call = {
        let mut c = h.db.admin.acquire().await.unwrap();
        fx::call(&mut c, p, w.rep_a, "answered", h.clock.now())
            .await
            .unwrap()
    };
    let body = json!({
        "call_id": call, "source": "browser", "connected": true, "remark": "Good",
        "status": { "code": "DC" },
    });
    let (st, r) = wrap(&h, w.rep_a, p, body.clone()).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let before = state(&h, p).await;
    assert_eq!(before, ("DC".into(), 0, None, 1, 1));
    // A retry after a timeout, even with a different remark, changes nothing.
    let (st, r) = wrap(&h, w.rep_a, p, body).await;
    assert_eq!(
        (st, r["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_wrapped_up"))
    );
    let (st, _) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "call_id": call, "source": "browser", "connected": true, "remark": "Other", "status": { "code": "NI" } }),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(state(&h, p).await, before);
    // Someone else's call, or a call of another person, is a plain 404.
    let other = person_of(
        &h,
        &w,
        w.rep_a,
        "Lumen",
        "Rohan Shah",
        "UNKNOWN",
        "+919876501299",
    )
    .await;
    let (st, _) = wrap(
        &h,
        w.rep_a,
        other,
        json!({ "call_id": call, "source": "browser", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = wrap(
        &h,
        w.rep_a,
        other,
        json!({ "call_id": uuid::Uuid::now_v7(), "source": "browser", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(state(&h, other).await, ("UNKNOWN".into(), 0, None, 0, 0));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_double_click_on_a_phone_wrap_up_changes_the_person_once(pool: PgPool) {
    let (h, w) = setup(pool).await;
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
    let sa = h.session_for(w.rep_a).await;
    let uri = format!("/api/sales/people/{p}/wrap-up");
    // One press, sent twice at once: its key makes the second the first one's answer.
    let key = uuid::Uuid::now_v7();
    let body = json!({ "source": "phone", "connected": false, "client_key": key });
    let (a, b) = tokio::join!(
        h.call(Method::POST, &uri, Some(&sa), Some(body.clone())),
        h.call(Method::POST, &uri, Some(&sa), Some(body.clone())),
    );
    assert_eq!([a.status(), b.status()], [StatusCode::OK, StatusCode::OK]);
    assert_eq!(state(&h, p).await, ("NR".into(), 1, None, 1, 1));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_phone_key_twice_replays_the_first_save(pool: PgPool) {
    let (h, w) = setup(pool).await;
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
    let key = uuid::Uuid::now_v7();
    let body = json!({ "source": "phone", "connected": false, "client_key": key });
    let (st, first) = wrap(&h, w.rep_a, p, body.clone()).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(first["replayed"], false);
    let (st, again) = wrap(&h, w.rep_a, p, body).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(again["replayed"], true);
    assert_eq!(again["tries"], first["tries"]);
    // One call, one entry, the try counted once.
    assert_eq!(state(&h, p).await, ("NR".into(), 1, None, 1, 1));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_phone_calls_with_new_keys_are_both_saved(pool: PgPool) {
    let (h, w) = setup(pool).await;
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
    // The same result and remark a few seconds apart: two real calls (the old 60-second rule
    // refused the second one with "This call was already wrapped up").
    for _ in 0..2 {
        let (st, _) = wrap(
            &h,
            w.rep_a,
            p,
            json!({ "source": "phone", "connected": false, "client_key": uuid::Uuid::now_v7() }),
        )
        .await;
        assert_eq!(st, StatusCode::OK);
    }
    // Both calls are saved; the second miss in the same half-day is not a second try (D11).
    assert_eq!(state(&h, p).await, ("NR".into(), 1, None, 2, 2));
    let counted: Vec<bool> = sqlx::query_scalar(
        "select counted from app.sales_calls where person_id = $1 order by started_at, id",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(counted.iter().filter(|c| **c).count(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn call_back_on_a_date_from_the_no_answer_form_keeps_an_untouched_lead_at_nr(pool: PgPool) {
    let (h, w) = setup(pool).await;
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
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false, "status": { "code": "CB", "follow_up_on": "2026-12-03" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    // Nobody has reached the lead: it stays at No response with the day, and the try counts (B9,
    // the owner, 25 Dec).
    let (status, tries, follow, entries, _) = state(&h, p).await;
    assert_eq!(
        (status.as_str(), tries, follow.as_deref(), entries),
        ("NR", 1, Some("2026-12-03"), 1)
    );
    // A lead someone has reached keeps its status and gets only the day to call again (round 4,
    // 1.2: a miss never changes a qualified lead's status).
    let reached = person_of(
        &h,
        &w,
        w.rep_a,
        "Kestrel",
        "Meera Pillai",
        "DC",
        "+919876501288",
    )
    .await;
    let (st, r) = wrap(
        &h,
        w.rep_a,
        reached,
        json!({ "source": "phone", "connected": false, "status": { "code": "CB", "follow_up_on": "2026-12-03" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let (status, tries, follow, _, _) = state(&h, reached).await;
    assert_eq!(
        (status.as_str(), tries, follow.as_deref()),
        ("DC", 0, Some("2026-12-03"))
    );
    // Without the date nothing is saved.
    let q = person_of(
        &h,
        &w,
        w.rep_a,
        "Lumen",
        "Rohan Shah",
        "UNKNOWN",
        "+919876501299",
    )
    .await;
    let (st, r) = wrap(
        &h,
        w.rep_a,
        q,
        json!({ "source": "phone", "connected": false, "status": { "code": "CB" } }),
    )
    .await;
    assert_eq!(
        (st, r["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("follow_up_date_required")
        )
    );
    assert_eq!(state(&h, q).await, ("UNKNOWN".into(), 0, None, 0, 0));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn it_returns_what_record_attempt_and_next_in_today_say(pool: PgPool) {
    let (h, w) = setup(pool).await;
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
    // Lane B's record_attempt: the first no-answer is tried again two working days on at 10:30
    // (IST); next_in_today has nobody else for this rep.
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        r,
        json!({
            "next_person_id": null, "tries": 1, "next_try_at": "2026-12-03T05:00:00Z",
            "parked": false, "moving_on": false, "follow_up_on": null, "follow_up_time": null, "replayed": false,
            "closed_no_mobile": false
        })
    );
    // The lead can wrap up a rep's person too.
    h.clock.set(h.clock.now() + chrono::Duration::hours(1));
    let (st, _) = wrap(
        &h,
        w.lead,
        p,
        json!({ "source": "phone", "connected": true, "status": { "code": "DC" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(state(&h, p).await.0, "DC");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_plain_change_to_co_is_refused_onboarding_does_it(pool: PgPool) {
    let (h, w) = setup(pool).await;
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
    let before = state(&h, dc).await;
    // From the person page.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{dc}/status"),
        Some(json!({ "code": "CO" })),
    )
    .await;
    assert_eq!(
        (st, b["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("onboard_instead")),
        "{b}"
    );
    // On the wrap-up card.
    let (st, b) = wrap(
        &h,
        w.rep_a,
        dc,
        json!({ "source": "phone", "connected": true, "status": { "code": "CO" } }),
    )
    .await;
    assert_eq!(
        (st, b["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("onboard_instead")),
        "{b}"
    );
    assert_eq!(state(&h, dc).await, before, "nothing saved");
    // Parked leads cannot be closed as CO either.
    sqlx::query("update app.sales_people set parked_at = now(), tries = 4 where id = $1")
        .bind(dc.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, b) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/parked/close",
        Some(json!({ "person_ids": [dc], "status": "CO" })),
    )
    .await;
    assert_eq!(
        (st, b["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("onboard_instead")),
        "{b}"
    );
    assert_eq!(state(&h, dc).await.0, "DC");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_wrap_up_at_co_after_onboarding_is_saved(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // Onboarded from the wrap-up card: the person is at CO, and the card then saves the call.
    let co = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "CO",
        "+919876501234",
    )
    .await;
    let (st, b) = wrap(
        &h,
        w.rep_a,
        co,
        json!({ "source": "phone", "connected": true, "remark": "Signed", "status": { "code": "CO" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(state(&h, co).await.0, "CO");
}

async fn by_hand(h: &Harness, who: domain::ids::UserId, p: SalesPersonId, body: Value) {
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

/// (tries, has a next try, parked)
async fn retry(h: &Harness, p: SalesPersonId) -> (i32, bool, bool) {
    sqlx::query_as(
        "select tries, next_try_at is not null, parked_at is not null \
         from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

/// The lead's calls: (source, direction, result, wrapped up onto a call entry that names it).
async fn call_rows(h: &Harness, p: SalesPersonId) -> Vec<(String, String, String, bool)> {
    sqlx::query_as(
        "select c.source, c.direction, c.result, \
           coalesce(c.wrapped_up_at = c.started_at and c.ended_at = c.started_at \
             and t.kind = 'call' and t.ref_id = c.id, false) \
         from app.sales_calls c left join app.sales_timeline t on t.id = c.timeline_id \
         where c.person_id = $1 order by c.started_at",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap()
}

fn row(result: &str) -> (String, String, String, bool) {
    ("phone".into(), "out".into(), result.into(), true)
}

async fn lead_of_rep_a(h: &Harness, w: &fx::SalesWorld, status: &str) -> SalesPersonId {
    person_of(
        h,
        w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        status,
        "+919876501234",
    )
    .await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_no_answer_status_set_by_hand_is_a_call_and_a_try(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_of_rep_a(&h, &w, "UNKNOWN").await;
    // The same rule as the wrap-up: compare with a second lead wrapped up at the same time.
    let q = person_of(
        &h,
        &w,
        w.rep_a,
        "Lumen",
        "Rohan Shah",
        "UNKNOWN",
        "+919876501235",
    )
    .await;
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    let (st, _) = wrap(
        &h,
        w.rep_a,
        q,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let same: bool = sqlx::query_scalar(
        "select a.next_try_at = b.next_try_at and a.last_try_at = b.last_try_at \
           and a.last_call_at = a.last_try_at \
         from app.sales_people a, app.sales_people b where a.id = $1 and b.id = $2",
    )
    .bind(p.as_uuid())
    .bind(q.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert!(same);
    let summary: String =
        sqlx::query_scalar("select summary from app.sales_timeline where person_id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(summary, "No response. No answer, attempt 1.");
    assert_eq!(retry(&h, p).await, (1, true, false));
    assert_eq!(call_rows(&h, p).await, vec![row("no_answer")]);

    // NR again, on the day of the next try: another unanswered call and another try (review,
    // 22 Dec: as a plain status change the lead stayed in Try again for ever, never parking).
    h.clock.set(h.clock.now() + chrono::Duration::days(2));
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    assert_eq!(retry(&h, p).await, (2, true, false));
    assert_eq!(
        call_rows(&h, p).await,
        vec![row("no_answer"), row("no_answer")]
    );
    let next_after_two: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("select next_try_at from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert!(
        next_after_two > Some(h.clock.now()),
        "the next try moved on: {next_after_two:?}"
    );

    // The tries go on, and the fifth parks and asks for a move.
    for n in 3..=5 {
        h.clock.set(h.clock.now() + chrono::Duration::days(2));
        by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
        assert_eq!(retry(&h, p).await, (n, n < 5, n == 5), "try {n}");
    }
    assert_eq!(call_rows(&h, p).await.len(), 5);
    let (jobs, handed_on): (i64, bool) = sqlx::query_as(
        "select (select count(*) from app.sales_jobs where kind = 'day.reshuffle'), \
           (select data->>'handed_on' = 'true' from app.sales_timeline \
             where person_id = $1 order by at desc limit 1)",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!((jobs, handed_on), (1, true));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn any_other_status_set_by_hand_is_an_answered_call(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_of_rep_a(&h, &w, "UNKNOWN").await;
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    h.clock.set(h.clock.now() + chrono::Duration::days(1));
    by_hand(
        &h,
        w.rep_a,
        p,
        json!({ "code": "CB", "follow_up_on": "2026-12-20" }),
    )
    .await;
    assert_eq!(retry(&h, p).await, (0, false, false));
    assert_eq!(
        call_rows(&h, p).await,
        vec![row("no_answer"), row("answered")]
    );
    // NI is a call too; the lead closes as before.
    h.clock.set(h.clock.now() + chrono::Duration::days(1));
    by_hand(&h, w.rep_a, p, json!({ "code": "NI" })).await;
    assert_eq!(retry(&h, p).await, (0, false, false));
    assert_eq!(call_rows(&h, p).await.len(), 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_status_set_after_a_portal_call_adds_no_second_call(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_of_rep_a(&h, &w, "UNKNOWN").await;
    let (st, _) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    h.clock.set(h.clock.now() + chrono::Duration::minutes(10));
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    assert_eq!(retry(&h, p).await, (1, true, false));
    assert_eq!(call_rows(&h, p).await.len(), 1);
    // Said to be unanswered after an answered one: no second call, but it still comes back.
    let (st, _) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": true, "status": { "code": "DC" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    // Said to be unanswered after an answered one, on the lead now qualified: no second call, and
    // the status stays (sdr #1, round 3).
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    assert_eq!(retry(&h, p).await, (0, false, false));
    assert_eq!(call_rows(&h, p).await.len(), 2);
    assert_eq!(state(&h, p).await.0, "DC");
    // Half an hour on it is another call, unanswered, and still no try on a qualified lead.
    h.clock.set(h.clock.now() + chrono::Duration::minutes(31));
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    assert_eq!(retry(&h, p).await, (0, false, false));
    assert_eq!(call_rows(&h, p).await.len(), 3);
    assert_eq!(state(&h, p).await.0, "DC");
    // Not contactable is closed (the owner's rule): set by hand on the qualified lead an hour on,
    // it is that call, and it closes the lead with no try and no retry (round 5, 1.4).
    h.clock.set(h.clock.now() + chrono::Duration::minutes(31));
    by_hand(&h, w.rep_a, p, json!({ "code": "NC" })).await;
    assert_eq!(retry(&h, p).await, (0, false, false));
    assert_eq!(call_rows(&h, p).await.len(), 4);
    assert_eq!(state(&h, p).await.0, "NC");
    assert_eq!(lane_of(&h, p).await, "closed");
}

async fn lane_of(h: &Harness, p: SalesPersonId) -> String {
    sqlx::query_scalar("select lane from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

/// Round 5, 1.1 and 1.4 (tc #1, tc S1, data #1): Not contactable is closed. Set by hand on a lead
/// with a retry it closes the lead, with no retry left; a later plain miss on it, or one through
/// the wrap-up, counts no try and plans no retry or park; the form's own "No answer" on it keeps
/// it closed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn not_contactable_by_hand_closes_the_lead_with_no_retry(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_of_rep_a(&h, &w, "UNKNOWN").await;
    // A miss: NR with a retry by the rule.
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    assert_eq!(retry(&h, p).await, (1, true, false));
    // The next day the rep rings again and picks Not contactable: closed, no retry.
    h.clock.set(h.clock.now() + chrono::Duration::days(1));
    by_hand(&h, w.rep_a, p, json!({ "code": "NC" })).await;
    assert_eq!(state(&h, p).await.0, "NC");
    assert_eq!(lane_of(&h, p).await, "closed");
    assert_eq!(
        retry(&h, p).await,
        (0, false, false),
        "closed: nothing to try"
    );
    assert_eq!(call_rows(&h, p).await.len(), 2);
    // A plain miss on the closed lead a day later: on record, no try, no retry, not parked.
    for _ in 0..5 {
        h.clock.set(h.clock.now() + chrono::Duration::days(1));
        let (st, b) = wrap(
            &h,
            w.rep_a,
            p,
            json!({ "source": "phone", "connected": false }),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{b}");
        assert_eq!(
            (
                b["tries"].clone(),
                b["parked"].clone(),
                b["moving_on"].clone()
            ),
            (json!(0), json!(false), json!(false)),
            "{b}"
        );
    }
    assert_eq!(retry(&h, p).await, (0, false, false));
    assert_eq!(state(&h, p).await.0, "NC");
    assert_eq!(lane_of(&h, p).await, "closed");
    assert_eq!(call_rows(&h, p).await.len(), 7);
    let jobs: i64 =
        sqlx::query_scalar("select count(*) from app.sales_jobs where kind = 'day.reshuffle'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(jobs, 0, "no move asked for a closed lead");
    // Through the portal's own record (Exotel): the same.
    let (studio, now) = (w.studio, h.clock.now());
    let out = db::tx::with_user(&h.db.app, w.rep_a, async |c| {
        db::sales::day::record_attempt(c, studio, p, false, now).await
    })
    .await
    .unwrap();
    assert_eq!((out.tries, out.next_try_at, out.parked), (0, None, false));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_call_is_made_up_without_a_main_number_and_undo_takes_the_call(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_of_rep_a(&h, &w, "UNKNOWN").await;
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    let entry: uuid::Uuid =
        sqlx::query_scalar("select id from app.sales_timeline where person_id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let uri = format!("/api/sales/timeline/{entry}");
    // Changed to an answered status: the call follows.
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &uri,
        Some(json!({ "connected": true, "status": { "code": "DC" } })),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    assert_eq!(retry(&h, p).await, (0, false, false));
    assert_eq!(call_rows(&h, p).await, vec![row("answered")]);
    let (st, b) = send(&h, w.rep_a, Method::DELETE, &uri, None).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    assert_eq!(call_rows(&h, p).await.len(), 0);

    sqlx::query("update app.sales_phones set valid = false where person_id = $1")
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    assert_eq!(call_rows(&h, p).await.len(), 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_date_for_the_same_status_is_not_another_call(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_of_rep_a(&h, &w, "UNKNOWN").await;
    by_hand(
        &h,
        w.rep_a,
        p,
        json!({ "code": "CB", "follow_up_on": "2026-12-20" }),
    )
    .await;
    h.clock.set(h.clock.now() + chrono::Duration::days(1));
    by_hand(
        &h,
        w.rep_a,
        p,
        json!({ "code": "CB", "follow_up_on": "2026-12-24" }),
    )
    .await;
    assert_eq!(call_rows(&h, p).await.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_the_actors_own_call_in_the_last_half_hour_counts(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_of_rep_a(&h, &w, "UNKNOWN").await;
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    // The manager's own change a minute later is their call, not the rep's.
    h.clock.set(h.clock.now() + chrono::Duration::minutes(1));
    by_hand(&h, w.lead, p, json!({ "code": "NC" })).await;
    assert_eq!(call_rows(&h, p).await.len(), 2);
    // Exactly 30 minutes after the rep's call: another call.
    h.clock.set(h.clock.now() + chrono::Duration::minutes(29));
    by_hand(&h, w.rep_a, p, json!({ "code": "NR" })).await;
    assert_eq!(call_rows(&h, p).await.len(), 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_refused_outcome_by_hand_leaves_no_call_behind(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_of_rep_a(&h, &w, "UNKNOWN").await;
    for body in [
        json!({ "code": "MS" }),
        json!({ "code": "CB" }),
        json!({ "code": "NOPE" }),
    ] {
        let (st, b) = send(
            &h,
            w.rep_a,
            Method::POST,
            &format!("/api/sales/people/{p}/status"),
            Some(body.clone()),
        )
        .await;
        assert!(st.is_client_error(), "{body}: {b}");
    }
    assert_eq!(call_rows(&h, p).await.len(), 0);
    assert_eq!(retry(&h, p).await, (0, false, false));
}

// ---- Audit 23 Dec: a lead who replied and was then called stayed stuck under Replied ----

/// Raise `p`'s WhatsApp and email flags, `wa` and `mail` minutes before now.
async fn replied(h: &Harness, p: SalesPersonId, wa: i64, mail: i64) {
    let now = h.clock.now();
    sqlx::query(
        "update app.sales_people set needs_whatsapp_at = $2, needs_whatsapp_last_at = $2, \
           needs_email_at = $3, needs_email_last_at = $3, needs_preview = 'Call me' where id = $1",
    )
    .bind(p.as_uuid())
    .bind(now - chrono::Duration::minutes(wa))
    .bind(now - chrono::Duration::minutes(mail))
    .execute(&h.db.admin)
    .await
    .unwrap();
}

/// (WhatsApp flag set, email flag set)
async fn flags(h: &Harness, p: SalesPersonId) -> (bool, bool) {
    sqlx::query_as(
        "select needs_whatsapp_at is not null, needs_email_at is not null \
         from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_connected_call_answers_the_reply_and_a_missed_one_does_not(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_of_rep_a(&h, &w, "CB").await;
    replied(&h, p, 60, 30).await;
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(flags(&h, p).await, (true, true), "no answer: still waiting");
    h.clock.set(h.clock.now() + chrono::Duration::minutes(40));
    let tomorrow = (h.clock.now() + chrono::Duration::days(1))
        .date_naive()
        .to_string();
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": true,
                "status": { "code": "CB", "follow_up_on": tomorrow } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(flags(&h, p).await, (false, false));
    let (_, today) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    let replied = today["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "replied")
        .unwrap();
    assert_eq!(replied["total"], 0, "{today}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reply_that_came_during_the_call_still_waits(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = lead_of_rep_a(&h, &w, "CB").await;
    // The portal call began 5 minutes ago; the email came before it, the WhatsApp during it.
    let started = h.clock.now() - chrono::Duration::minutes(5);
    let call = {
        let mut c = h.db.admin.acquire().await.unwrap();
        fx::call(&mut c, p, w.rep_a, "answered", started)
            .await
            .unwrap()
    };
    replied(&h, p, 2, 30).await;
    let (st, r) = wrap(
        &h,
        w.rep_a,
        p,
        json!({ "call_id": call, "source": "browser", "connected": true,
                "status": { "code": "FP", "follow_up_on": "2027-03-01" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(flags(&h, p).await, (true, false));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_answered_status_set_by_hand_answers_the_reply(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // Through the call it makes up ("Call from my phone").
    let p = lead_of_rep_a(&h, &w, "CB").await;
    replied(&h, p, 60, 30).await;
    by_hand(
        &h,
        w.rep_a,
        p,
        json!({ "code": "FP", "follow_up_on": "2027-03-01" }),
    )
    .await;
    assert_eq!(flags(&h, p).await, (false, false));
    // Just after a call already on record: a plain status change, which answers it too.
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Second Co")
        .await
        .unwrap();
    let q = fx::person(&mut c, co, "Bina Shah", "CB", Some("+919876501299"))
        .await
        .unwrap();
    fx::call(
        &mut c,
        q,
        w.rep_a,
        "answered",
        h.clock.now() - chrono::Duration::minutes(3),
    )
    .await
    .unwrap();
    drop(c);
    replied(&h, q, 60, 30).await;
    by_hand(
        &h,
        w.rep_a,
        q,
        json!({ "code": "FP", "follow_up_on": "2027-03-01" }),
    )
    .await;
    assert_eq!(flags(&h, q).await, (false, false));
    // A no-answer status leaves the reply waiting.
    let r = {
        let mut c = h.db.admin.acquire().await.unwrap();
        let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Third Co")
            .await
            .unwrap();
        fx::person(&mut c, co, "Chitra Iyer", "CB", Some("+919876501288"))
            .await
            .unwrap()
    };
    replied(&h, r, 60, 30).await;
    by_hand(&h, w.rep_a, r, json!({ "code": "NR" })).await;
    assert_eq!(flags(&h, r).await, (true, true));
}

/// Round 2, 2.3 (tc #6, sdr #10): a status set by hand clears only the replies that came before a
/// call on record; with no call (a new date), nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_status_by_hand_leaves_a_reply_that_came_after_the_call_or_with_no_call(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // A call 3 minutes ago, a WhatsApp 1 minute ago, an email before the call.
    let p = lead_of_rep_a(&h, &w, "CB").await;
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::call(
        &mut c,
        p,
        w.rep_a,
        "answered",
        h.clock.now() - chrono::Duration::minutes(3),
    )
    .await
    .unwrap();
    drop(c);
    replied(&h, p, 1, 30).await;
    by_hand(
        &h,
        w.rep_a,
        p,
        json!({ "code": "FP", "follow_up_on": "2027-03-01" }),
    )
    .await;
    assert_eq!(
        flags(&h, p).await,
        (true, false),
        "the WhatsApp still waits"
    );
    // CB again with a new day and no call at all: the reply waits.
    let q = person_of(
        &h,
        &w,
        w.rep_a,
        "Second Co",
        "Bina Shah",
        "CB",
        "+919876501299",
    )
    .await;
    sqlx::query("update app.sales_people set follow_up_on = '2027-02-01' where id = $1")
        .bind(q.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    replied(&h, q, 60, 30).await;
    by_hand(
        &h,
        w.rep_a,
        q,
        json!({ "code": "CB", "follow_up_on": "2027-03-01" }),
    )
    .await;
    assert_eq!(flags(&h, q).await, (true, true));
    let calls: i64 =
        sqlx::query_scalar("select count(*) from app.sales_calls where person_id = $1")
            .bind(q.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(calls, 0, "a new date is no call");
}

/// Round 4, 1.3 (sdr #5, data #9, tc #1, reg #5): an answered outcome that keeps the status, saved
/// with Log outcome, is the rep's call from their phone: it counts as a call and answers the reply
/// (B11, B12, D11). The table's cell (no `log_outcome`) is neither.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn log_outcome_keeping_the_status_is_a_call_and_answers_the_reply(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let lead = async |n: u32| -> SalesPersonId {
        person_of(
            &h,
            &w,
            w.rep_a,
            &format!("Test Co {n}"),
            &format!("Test Lead {n}"),
            "MB",
            &format!("+91987650130{n}"),
        )
        .await
    };
    let again = |log: bool| {
        json!({ "code": "MB", "follow_up_on": "2027-01-15", "email": "lead@example.test",
                "log_outcome": log })
    };
    let counted_calls = async |p: SalesPersonId| -> Vec<(String, bool)> {
        sqlx::query_as(
            "select result, counted from app.sales_calls where person_id = $1 order by started_at",
        )
        .bind(p.as_uuid())
        .fetch_all(&h.db.admin)
        .await
        .unwrap()
    };
    // Log outcome, same status: the reply is answered and one counted call is on record.
    let logged = lead(1).await;
    replied(&h, logged, 60, 30).await;
    by_hand(&h, w.rep_a, logged, again(true)).await;
    assert_eq!(flags(&h, logged).await, (false, false));
    assert_eq!(
        counted_calls(logged).await,
        vec![("answered".to_string(), true)]
    );
    assert_eq!(call_rows(&h, logged).await, vec![row("answered")]);
    // The same body from the table's cell: the reply waits and no call is written.
    let cell = lead(2).await;
    replied(&h, cell, 60, 30).await;
    by_hand(&h, w.rep_a, cell, again(false)).await;
    assert_eq!(flags(&h, cell).await, (true, true));
    assert_eq!(counted_calls(cell).await, Vec::<(String, bool)>::new());
    // An answered call 5 minutes ago: no second call, and replies up to now are answered.
    let on_record = lead(3).await;
    {
        let mut c = h.db.admin.acquire().await.unwrap();
        fx::call(
            &mut c,
            on_record,
            w.rep_a,
            "answered",
            h.clock.now() - chrono::Duration::minutes(5),
        )
        .await
        .unwrap();
    }
    replied(&h, on_record, 2, 2).await;
    by_hand(&h, w.rep_a, on_record, again(true)).await;
    assert_eq!(flags(&h, on_record).await, (false, false));
    assert_eq!(counted_calls(on_record).await.len(), 1, "no second call");
    // No response with Log outcome: a miss never answers a reply.
    let missed = lead(4).await;
    replied(&h, missed, 60, 30).await;
    by_hand(
        &h,
        w.rep_a,
        missed,
        json!({ "code": "NR", "log_outcome": true }),
    )
    .await;
    assert_eq!(flags(&h, missed).await, (true, true));
    assert_eq!(state(&h, missed).await.0, "MB", "a qualified lead keeps MB");
}

/// Round 6, 1.1 (sdr #1, sdr #4, reg #4, sdr #11): a miss that reopens a closed lead is judged on
/// the lead before the call. Set to No response by hand with no call on record, a Not interested
/// lead starts again: try 1 and the rule's retry, on its rep's Today (the tries it may still carry
/// are not counted on). "Call back on…" after a miss on Not contactable (nobody reached it) keeps
/// it at No response with the day and try 1, as B9 does; on Not interested it reopens as a Call
/// back with no try counted.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_miss_that_reopens_a_closed_lead_starts_it_again(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let ni = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "NI",
        "+919876501234",
    )
    .await;
    // Closed with old tries (as a relane before round 6 left them).
    sqlx::query("update app.sales_people set tries = 3 where id = $1")
        .bind(ni.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    by_hand(&h, w.rep_a, ni, json!({ "code": "NR" })).await;
    assert_eq!(state(&h, ni).await.0, "NR");
    assert_eq!(lane_of(&h, ni).await, "working");
    assert_eq!(
        retry(&h, ni).await,
        (1, true, false),
        "a fresh start: try 1 and a retry"
    );
    assert_eq!(call_rows(&h, ni).await, vec![row("no_answer")]);

    let nc = person_of(
        &h,
        &w,
        w.rep_a,
        "Kestrel",
        "Meera Pillai",
        "NC",
        "+919876501288",
    )
    .await;
    assert_eq!(lane_of(&h, nc).await, "closed");
    let (st, b) = wrap(
        &h,
        w.rep_a,
        nc,
        json!({ "source": "phone", "connected": false, "status": { "code": "CB", "follow_up_on": "2026-12-03" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (status, tries, follow, _, _) = state(&h, nc).await;
    assert_eq!(
        (status.as_str(), tries, follow.as_deref()),
        ("NR", 1, Some("2026-12-03")),
        "never reached: No response with the day"
    );
    assert_eq!(lane_of(&h, nc).await, "working");
    assert_eq!(retry(&h, nc).await, (1, false, false), "the day, no retry");

    let lost = person_of(
        &h,
        &w,
        w.rep_a,
        "Lumen",
        "Rohan Shah",
        "NI",
        "+919876501299",
    )
    .await;
    let (st, b) = wrap(
        &h,
        w.rep_a,
        lost,
        json!({ "source": "phone", "connected": false, "status": { "code": "CB", "follow_up_on": "2026-12-03" } }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["tries"], json!(0), "{b}");
    let (status, tries, follow, _, _) = state(&h, lost).await;
    assert_eq!(
        (status.as_str(), tries, follow.as_deref()),
        ("CB", 0, Some("2026-12-03")),
        "reached once: a call-back, no try"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_outcome_and_its_note_are_saved_together_or_not_at_all(pool: PgPool) {
    let (h, w) = setup(pool).await;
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
    let uri = format!("/api/sales/people/{p}/status");
    // A refused status (CO is set by onboarding) and a note that is too long: nothing is saved.
    for body in [
        json!({ "code": "CO", "note": "Wants the price list" }),
        json!({ "code": "CB", "follow_up_on": "2099-01-05", "note": "x".repeat(20_000) }),
    ] {
        let (st, r) = send(&h, w.rep_a, Method::POST, &uri, Some(body)).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
        assert_eq!(state(&h, p).await, ("UNKNOWN".into(), 0, None, 0, 0));
    }
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        &uri,
        Some(json!({ "code": "CB", "follow_up_on": "2099-01-05", "note": "Wants the price list" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    let entries: Vec<(String, String)> = sqlx::query_as(
        "select kind, summary from app.sales_timeline where person_id = $1 order by at desc, id desc",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(entries.len(), 2, "{entries:?}");
    assert_eq!(entries[0], ("note".into(), "Wants the price list".into()));
    assert_eq!(state(&h, p).await.0, "CB");
}
