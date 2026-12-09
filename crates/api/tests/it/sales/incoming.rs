//! Lane C, Task C4: incoming calls. Exotel's flow asks our keyed address who rings next; the
//! call's record decides who took it, or that it was missed.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, Utc};
use providers::calls::CallDetails;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::calls::{Calling, HOOK_KEY, calling, completed, softphone};

/// Rep B is set up and ready too; rep A has a mobile.
async fn two_reps(pool: PgPool) -> Calling {
    let t = calling(pool).await;
    let mut c = t.h.db.admin.acquire().await.unwrap();
    softphone(&mut c, &t.w, t.w.rep_b, "rina@xperie.nz", true).await;
    sqlx::query("update app.sales_softphones set mobile_e164 = '+919812345678' where user_id = $1")
        .bind(t.w.rep_a.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let (s, _) = t.ready(&t.rep_b).await;
    assert_eq!(s, StatusCode::OK);
    t
}

async fn ask(t: &Calling, query: &str) -> Value {
    let res =
        t.h.call(
            Method::GET,
            &format!("/api/hooks/calls/exotel/route?key={HOOK_KEY}&{query}"),
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    crate::common::body_json(res).await
}

fn rings(v: &Value) -> Option<(String, i64)> {
    let n = v["destination"]["numbers"].as_array()?;
    let first = n.first()?.as_str()?.to_string();
    Some((first, v["max_ringing_duration"].as_i64()?))
}

async fn incoming_call(t: &Calling, sid: &str) -> Uuid {
    sqlx::query_scalar("select id from app.sales_calls where provider_call_id = $1")
        .bind(sid)
        .fetch_one(&t.h.db.admin)
        .await
        .unwrap()
}

/// The call ends: Exotel's record says `details`, and its callback comes.
async fn over(t: &Calling, sid: &str, details: CallDetails) {
    t.fake.set_details(sid, Ok(details));
    assert_eq!(
        t.hook(HOOK_KEY, json!({ "CallSid": sid, "Direction": "inbound" }))
            .await,
        StatusCode::OK
    );
    t.jobs().await;
}

fn unanswered(duration: i32) -> CallDetails {
    CallDetails {
        status: "no-answer".into(),
        duration_s: Some(duration),
        talk_s: Some(0),
        raw: json!({}),
        ..Default::default()
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_known_caller_rings_the_owner_first(pool: PgPool) {
    let t = two_reps(pool).await;
    let first = ask(
        &t,
        "CallSid=in-1&CallFrom=09876501234&CurrentTime=2026-12-01+14:30:00",
    )
    .await;
    assert_eq!(rings(&first), Some(("sip:ravi".into(), 20)));
    assert_eq!(first["fetch_after_attempt"], true);
    assert_eq!(first["record"], true);
    let id = incoming_call(&t, "in-1").await;
    let (dir, person, rep, number): (String, Option<Uuid>, Option<Uuid>, String) = sqlx::query_as(
        "select direction, person_id, rep_id, number_e164 from app.sales_calls where id = $1",
    )
    .bind(id)
    .fetch_one(&t.h.db.admin)
    .await
    .unwrap();
    assert_eq!(dir, "in");
    assert_eq!(person, Some(t.anita.as_uuid()));
    assert_eq!(rep, None);
    assert_eq!(number, "+919876501234");
    // Rep A's phone is told, with the call's id; the card shows who is calling.
    let hinted: i64 = sqlx::query_scalar(
        "select count(*) from app.live_events where topic = 'sales_calls' and user_id = $1 and subject_id = $2",
    )
    .bind(t.w.rep_a.as_uuid())
    .bind(id)
    .fetch_one(&t.h.db.admin)
    .await
    .unwrap();
    assert!(hinted >= 1);
    let (s, card) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}/caller"),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{card}");
    assert_eq!(card["name"], "Anita Rao");
    assert_eq!(card["company_name"], "Brightleaf");
    assert_eq!(card["status"], "UNKNOWN");
    assert_eq!(card["known"], true);
    let (s, view) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}"),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        (view["direction"].clone(), view["state"].clone()),
        (json!("in"), json!("ringing"))
    );
    // Rep B is not being rung: nothing for them.
    let (s, _) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}/caller"),
            &t.rep_b,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // The same first request again (Exotel retried): the same answer.
    let again = ask(
        &t,
        "CallSid=in-1&CallFrom=09876501234&CurrentTime=2026-12-01+14:30:00",
    )
    .await;
    assert_eq!(rings(&again), Some(("sip:ravi".into(), 20)));
    // Rep A did not answer: rep B, 15 s; then rep A's mobile; then nobody.
    let second = ask(
        &t,
        "CallSid=in-1&CallFrom=09876501234&DialCallStatus=no-answer&DialCallSid=leg-1",
    )
    .await;
    assert_eq!(rings(&second), Some(("sip:rina".into(), 15)));
    let (s, _) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}/caller"),
            &t.rep_b,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let repeat = ask(
        &t,
        "CallSid=in-1&CallFrom=09876501234&DialCallStatus=no-answer&DialCallSid=leg-1",
    )
    .await;
    assert_eq!(rings(&repeat), Some(("sip:rina".into(), 15)));
    let third = ask(
        &t,
        "CallSid=in-1&CallFrom=09876501234&DialCallStatus=no-answer&DialCallSid=leg-2",
    )
    .await;
    assert_eq!(rings(&third), Some(("+919812345678".into(), 20)));
    let last = ask(
        &t,
        "CallSid=in-1&CallFrom=09876501234&DialCallStatus=busy&DialCallSid=leg-3",
    )
    .await;
    assert_eq!(rings(&last), None);
    assert_eq!(t.count("select count(*) from app.sales_calls").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_missed_known_call_lands_in_that_reps_inbox(pool: PgPool) {
    let t = two_reps(pool).await;
    ask(&t, "CallSid=in-1&CallFrom=%2B919876501234").await;
    let id = incoming_call(&t, "in-1").await;
    over(&t, "in-1", unanswered(30)).await;
    let (result, rep, started): (Option<String>, Option<Uuid>, DateTime<Utc>) =
        sqlx::query_as("select result, rep_id, started_at from app.sales_calls where id = $1")
            .bind(id)
            .fetch_one(&t.h.db.admin)
            .await
            .unwrap();
    assert_eq!(result.as_deref(), Some("missed"));
    assert_eq!(rep, None);
    let (waiting, preview): (Option<DateTime<Utc>>, Option<String>) =
        sqlx::query_as("select needs_call_at, needs_preview from app.sales_people where id = $1")
            .bind(t.anita.as_uuid())
            .fetch_one(&t.h.db.admin)
            .await
            .unwrap();
    assert_eq!(waiting, Some(started));
    assert_eq!(preview.as_deref(), Some("Missed call"));
    let entries = t
        .count("select count(*) from app.sales_timeline where kind = 'call' and summary = 'Missed call'")
        .await;
    assert_eq!(entries, 1);
    // It is no rep's wrap-up.
    let (_, pending) = t
        .call(
            Method::GET,
            "/api/sales/calls/pending-wrap-up",
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(pending, json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_missed_unknown_call_creates_an_unassigned_lead_once(pool: PgPool) {
    let t = two_reps(pool).await;
    // Unknown: starts at the second step (the other ready reps).
    let first = ask(&t, "CallSid=in-1&CallFrom=09811122233").await;
    let (dest, secs) = rings(&first).unwrap();
    assert!(dest == "sip:ravi" || dest == "sip:rina", "{dest}");
    assert_eq!(secs, 15);
    over(&t, "in-1", unanswered(12)).await;
    let (person, owner, name): (Uuid, Option<Uuid>, String) = sqlx::query_as(
        "select p.id, p.owner_id, p.name from app.sales_people p \
         join app.sales_phones ph on ph.person_id = p.id where ph.e164 = '+919811122233'",
    )
    .fetch_one(&t.h.db.admin)
    .await
    .unwrap();
    assert_eq!(name, "Unknown caller +919811122233");
    assert_eq!(owner, None);
    let first_wait: Option<DateTime<Utc>> =
        sqlx::query_scalar("select needs_call_last_at from app.sales_people where id = $1")
            .bind(person)
            .fetch_one(&t.h.db.admin)
            .await
            .unwrap();
    assert!(first_wait.is_some());
    let linked: Option<Uuid> =
        sqlx::query_scalar("select person_id from app.sales_calls where provider_call_id = 'in-1'")
            .fetch_one(&t.h.db.admin)
            .await
            .unwrap();
    assert_eq!(linked, Some(person));
    // A second missed call from the same number: raised again, no second person.
    t.h.clock.set(t.now() + chrono::Duration::hours(1));
    ask(&t, "CallSid=in-2&CallFrom=09811122233").await;
    over(&t, "in-2", unanswered(20)).await;
    assert_eq!(
        t.count("select count(*) from app.sales_people where name like 'Unknown caller%'")
            .await,
        1
    );
    let second_wait: Option<DateTime<Utc>> =
        sqlx::query_scalar("select needs_call_last_at from app.sales_people where id = $1")
            .bind(person)
            .fetch_one(&t.h.db.admin)
            .await
            .unwrap();
    assert!(second_wait > first_wait);
    // The lead sees the unassigned lead; a rep does not.
    let (s, _) = t
        .call(
            Method::GET,
            &format!("/api/sales/people/{person}/calls"),
            &t.lead,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = t
        .call(
            Method::GET,
            &format!("/api/sales/people/{person}/calls"),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_two_second_ring_is_ignored(pool: PgPool) {
    let t = two_reps(pool).await;
    ask(&t, "CallSid=in-1&CallFrom=09876501234").await;
    over(&t, "in-1", unanswered(2)).await;
    let waiting: Option<DateTime<Utc>> =
        sqlx::query_scalar("select needs_call_at from app.sales_people where id = $1")
            .bind(t.anita.as_uuid())
            .fetch_one(&t.h.db.admin)
            .await
            .unwrap();
    assert_eq!(waiting, None);
    ask(&t, "CallSid=in-2&CallFrom=09811122233").await;
    over(&t, "in-2", unanswered(3)).await;
    assert_eq!(
        t.count("select count(*) from app.sales_people where name like 'Unknown caller%'")
            .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_answered_incoming_call_waits_for_wrap_up(pool: PgPool) {
    let t = two_reps(pool).await;
    ask(&t, "CallSid=in-1&CallFrom=09876501234").await;
    let id = incoming_call(&t, "in-1").await;
    // Rep A answered in the browser: Exotel asks again with the outcome, and nobody else rings.
    let done = ask(
        &t,
        "CallSid=in-1&CallFrom=09876501234&DialCallStatus=completed&DialCallSid=leg-1",
    )
    .await;
    assert_eq!(rings(&done), None);
    over(&t, "in-1", completed(30)).await;
    let (result, rep, source): (Option<String>, Option<Uuid>, String) =
        sqlx::query_as("select result, rep_id, source from app.sales_calls where id = $1")
            .bind(id)
            .fetch_one(&t.h.db.admin)
            .await
            .unwrap();
    assert_eq!(result.as_deref(), Some("answered"));
    assert_eq!(rep, Some(t.w.rep_a.as_uuid()));
    assert_eq!(source, "browser");
    let (_, pending) = t
        .call(
            Method::GET,
            "/api/sales/calls/pending-wrap-up",
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(pending.as_array().unwrap().len(), 1);
    assert_eq!(pending[0]["id"], id.to_string());
    assert_eq!(pending[0]["direction"], "in");
    // Not in the Inbox: it was answered.
    let waiting: Option<DateTime<Utc>> =
        sqlx::query_scalar("select needs_call_at from app.sales_people where id = $1")
            .bind(t.anita.as_uuid())
            .fetch_one(&t.h.db.admin)
            .await
            .unwrap();
    assert_eq!(waiting, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn answered_on_the_owners_mobile_is_a_phone_call(pool: PgPool) {
    let t = two_reps(pool).await;
    ask(&t, "CallSid=in-1&CallFrom=09876501234").await;
    ask(
        &t,
        "CallSid=in-1&CallFrom=09876501234&DialCallStatus=no-answer&DialCallSid=leg-1",
    )
    .await;
    let mobile = ask(
        &t,
        "CallSid=in-1&CallFrom=09876501234&DialCallStatus=no-answer&DialCallSid=leg-2",
    )
    .await;
    assert_eq!(rings(&mobile), Some(("+919812345678".into(), 20)));
    over(&t, "in-1", completed(45)).await;
    let (rep, source): (Option<Uuid>, String) = sqlx::query_as(
        "select rep_id, source from app.sales_calls where provider_call_id = 'in-1'",
    )
    .fetch_one(&t.h.db.admin)
    .await
    .unwrap();
    assert_eq!(rep, Some(t.w.rep_a.as_uuid()));
    assert_eq!(source, "phone");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rung_rep_cannot_read_the_caller_after_the_call_ended(pool: PgPool) {
    let t = two_reps(pool).await;
    ask(&t, "CallSid=in-1&CallFrom=09876501234").await;
    let id = incoming_call(&t, "in-1").await;
    // Rep A (the owner) did not answer: rep B is rung and sees the card while it rings.
    ask(
        &t,
        "CallSid=in-1&CallFrom=09876501234&DialCallStatus=no-answer&DialCallSid=leg-1",
    )
    .await;
    let (s, card) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}/caller"),
            &t.rep_b,
            None,
        )
        .await;
    assert_eq!(
        (s, card["name"].as_str()),
        (StatusCode::OK, Some("Anita Rao"))
    );
    // The call is over (missed): rep A's lead is nothing of rep B's any more.
    over(&t, "in-1", unanswered(30)).await;
    for uri in [
        format!("/api/sales/calls/{id}/caller"),
        format!("/api/sales/calls/{id}"),
    ] {
        let (s, b) = t.call(Method::GET, &uri, &t.rep_b, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{uri} {b}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn caller_after_hand_over_is_404(pool: PgPool) {
    let t = two_reps(pool).await;
    // Rep A takes an incoming call from their own lead Anita.
    ask(&t, "CallSid=in-1&CallFrom=09876501234").await;
    let id = incoming_call(&t, "in-1").await;
    ask(
        &t,
        "CallSid=in-1&CallFrom=09876501234&DialCallStatus=completed&DialCallSid=leg-1",
    )
    .await;
    over(&t, "in-1", completed(30)).await;
    let (s, _) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}/caller"),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    // Anita (and her company) is handed over to rep B.
    let mut c = t.h.db.admin.acquire().await.unwrap();
    sqlx::query(
        "update app.sales_companies set owner_id = $1 \
         where id = (select company_id from app.sales_people where id = $2)",
    )
    .bind(t.w.rep_b.as_uuid())
    .bind(t.anita.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    sqlx::query("update app.sales_people set owner_id = $1 where id = $2")
        .bind(t.w.rep_b.as_uuid())
        .bind(t.anita.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    for uri in [
        format!("/api/sales/calls/{id}/caller"),
        format!("/api/sales/calls/{id}"),
    ] {
        let (s, b) = t.call(Method::GET, &uri, &t.rep_a, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{uri} {b}");
    }
}
