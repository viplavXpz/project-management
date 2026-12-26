//! Sales CRM lane D: WhatsApp threads (sending) and what arrives on the shared number.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use chrono::{DateTime, Duration, Utc};
use db::sales::testing::{self as fx, SalesWorld};
use domain::clock::Clock;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use hmac::{Hmac, Mac};
use providers::whatsapp::FakeRefusal;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;

use crate::common::*;

const SECRET: &str = "meta-app-secret";
const ANITA_PHONE: &str = "+919876501234";

/// A world with Anita Rao (main number [`ANITA_PHONE`]) at Brightleaf, owned by rep A.
struct W {
    h: Harness,
    w: SalesWorld,
    anita: SalesPersonId,
}

async fn world(pool: PgPool) -> W {
    let h = harness_with(pool, |c| c.whatsapp_app_secret = SECRET.into()).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let anita = fx::person(&mut c, co, "Anita Rao", "UNKNOWN", Some(ANITA_PHONE))
        .await
        .unwrap();
    drop(c);
    W { h, w, anita }
}

fn now(h: &Harness) -> DateTime<Utc> {
    h.clock.now()
}

/// An incoming message from `person`, stored directly (what the webhook would have stored).
async fn inbound_at(h: &Harness, person: SalesPersonId, at: DateTime<Utc>, body: &str) {
    sqlx::query(
        "insert into app.sales_wa_messages (studio_id, person_id, direction, body, status, at, wa_message_id) \
         select studio_id, id, 'in', $2, 'delivered', $3, 'wamid.seed.' || gen_random_uuid() \
         from app.sales_people where id = $1",
    )
    .bind(person.as_uuid())
    .bind(body)
    .bind(at)
    .execute(&h.db.admin)
    .await
    .unwrap();
}

async fn send(
    h: &Harness,
    session: &str,
    person: SalesPersonId,
    body: Value,
    key: Option<&str>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/sales/whatsapp/{person}/send"))
        .header(header::COOKIE, format!("xp_session={session}"))
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(k) = key {
        req = req.header("idempotency-key", k);
    }
    let res = h
        .send(req.body(Body::from(body.to_string())).unwrap())
        .await;
    (res.status(), body_json(res).await)
}

async fn thread(h: &Harness, session: &str, person: SalesPersonId) -> (StatusCode, Value) {
    let res = h
        .call(
            Method::GET,
            &format!("/api/sales/whatsapp/{person}"),
            Some(session),
            None,
        )
        .await;
    (res.status(), body_json(res).await)
}

async fn count(h: &Harness, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

fn signature(body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(body);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256={hex}")
}

async fn webhook(h: &Harness, body: &Value) -> StatusCode {
    let bytes = body.to_string().into_bytes();
    let req = Request::post("/api/hooks/whatsapp")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-hub-signature-256", signature(&bytes))
        .body(Body::from(bytes))
        .unwrap();
    h.send(req).await.status()
}

/// A webhook body with these messages: (from digits, id, extra message fields).
fn messages(items: &[(&str, &str, Value)]) -> Value {
    let list: Vec<Value> = items
        .iter()
        .map(|(from, id, extra)| {
            let mut m =
                json!({ "from": from, "id": id, "timestamp": t0().timestamp().to_string() });
            for (k, v) in extra.as_object().unwrap() {
                m[k] = v.clone();
            }
            m
        })
        .collect();
    json!({"object": "whatsapp_business_account", "entry": [{"changes": [{"field": "messages",
        "value": {"messages": list}}]}]})
}

fn text_msg(from: &str, id: &str, text: &str) -> Value {
    messages(&[(from, id, json!({"type": "text", "text": {"body": text}}))])
}

fn statuses(items: &[(&str, &str)]) -> Value {
    let list: Vec<Value> = items
        .iter()
        .map(|(id, st)| json!({"id": id, "status": st}))
        .collect();
    json!({"object": "whatsapp_business_account", "entry": [{"changes": [{"field": "messages",
        "value": {"statuses": list}}]}]})
}

async fn thread_messages(h: &Harness, who: UserId, person: SalesPersonId) -> Vec<Value> {
    let s = h.session_for(who).await;
    let (st, t) = thread(h, &s, person).await;
    assert_eq!(st, StatusCode::OK, "{t}");
    t["messages"].as_array().unwrap().clone()
}

// ---------------------------------------------------------------------------------------------
// D1: sending and the thread
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn free_text_inside_the_window_is_sent_and_stored(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(
        &h,
        anita,
        now(&h) - Duration::hours(3),
        "Hello, tell me more",
    )
    .await;
    let s = h.session_for(w.rep_a).await;

    let (st, t) = thread(&h, &s, anita).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(t["window"]["state"], "open");
    assert_eq!(t["window"]["minutes_left"], 21 * 60);
    assert_eq!(t["can_send"], true);
    let names: Vec<&str> = t["templates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["intro", "cgi_call_followup"]);

    let (st, out) = send(&h, &s, anita, json!({"text": "Sure, happy to talk."}), None).await;
    assert_eq!(st, StatusCode::CREATED, "{out}");
    assert_eq!(out["message"]["status"], "sent");
    assert_eq!(out["message"]["direction"], "out");
    assert_eq!(
        h.wa.texts(),
        [(ANITA_PHONE.to_string(), "Sure, happy to talk.".to_string())]
    );
    let msgs = thread_messages(&h, w.rep_a, anita).await;
    assert_eq!(msgs.len(), 2);
    assert_eq!(msgs[0]["body"], "Sure, happy to talk.");
    assert_eq!(msgs[1]["body"], "Hello, tell me more");
    // The first message of the day is on the timeline; a second one the same day is not.
    let entries = "select count(*) from app.sales_timeline where kind = 'whatsapp'";
    assert_eq!(count(&h, entries).await, 1);
    let (st, _) = send(&h, &s, anita, json!({"text": "One more thing."}), None).await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(count(&h, entries).await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn outside_the_window_text_is_refused_and_a_template_goes(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(25), "old message").await;
    let s = h.session_for(w.rep_a).await;
    let (_, t) = thread(&h, &s, anita).await;
    assert_eq!(t["window"]["state"], "template_required");

    let (st, out) = send(&h, &s, anita, json!({"text": "Hi again"}), None).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(out["code"], "template_required");
    assert!(h.wa.texts().is_empty());

    let (st, out) = send(&h, &s, anita, json!({"template": "intro"}), None).await;
    assert_eq!(st, StatusCode::CREATED, "{out}");
    assert_eq!(out["message"]["template"], "intro");
    let sent = h.wa.named_templates();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, ANITA_PHONE);
    assert_eq!(sent[0].1, "intro");
    let values: Vec<&str> = sent[0].3.iter().map(|p| p.value.as_str()).collect();
    assert_eq!(values, ["Anita", "Brightleaf", "Ravi Rep"]);
    assert!(sent[0].3.iter().all(|p| p.name.is_none()));

    // The template made with named parameters carries their names.
    let (st, _) = send(
        &h,
        &s,
        anita,
        json!({"template": "cgi_call_followup"}),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    let sent = h.wa.named_templates();
    let names: Vec<_> = sent[1].3.iter().map(|p| p.name.clone().unwrap()).collect();
    assert_eq!(names, ["customer_name", "sender_name"]);

    // A template that does not exist, and both text and template, are refused.
    let (st, _) = send(&h, &s, anita, json!({"template": "nope"}), None).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    let (st, _) = send(
        &h,
        &s,
        anita,
        json!({"text": "a", "template": "intro"}),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let (st, _) = send(&h, &s, anita, json!({}), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_opted_out_person_cannot_be_sent_to(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    let s = h.session_for(w.rep_a).await;
    for (sql, code) in [
        (
            "update app.sales_people set whatsapp_opt_out = true",
            "opted_out",
        ),
        (
            "update app.sales_people set whatsapp_opt_out = false, do_not_contact = true",
            "do_not_contact",
        ),
        (
            "update app.sales_people set do_not_contact = false; delete from app.sales_phones",
            "no_main_number",
        ),
    ] {
        sqlx::raw_sql(sql).execute(&h.db.admin).await.unwrap();
        let (st, t) = thread(&h, &s, anita).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(t["can_send"], false, "{code}");
        assert_eq!(t["send_block"], code);
        for body in [json!({"text": "hello"}), json!({"template": "intro"})] {
            let (st, out) = send(&h, &s, anita, body, None).await;
            assert_eq!(st, StatusCode::CONFLICT, "{code}");
            assert_eq!(out["code"], code);
        }
    }
    assert!(h.wa.texts().is_empty() && h.wa.named_templates().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_idempotency_key_sends_once(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    let s = h.session_for(w.rep_a).await;
    let (st1, a) = send(&h, &s, anita, json!({"text": "Once"}), Some("key-1")).await;
    let (st2, b) = send(&h, &s, anita, json!({"text": "Once"}), Some("key-1")).await;
    assert_eq!((st1, st2), (StatusCode::CREATED, StatusCode::CREATED));
    assert_eq!(a["message"]["id"], b["message"]["id"]);
    assert_eq!(h.wa.texts().len(), 1);
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_wa_messages where direction = 'out'"
        )
        .await,
        1
    );
    // A new key is a new message.
    let (st, _) = send(&h, &s, anita, json!({"text": "Twice"}), Some("key-2")).await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(h.wa.texts().len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_provider_refusal_is_shown_and_stored_as_failed(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    let s = h.session_for(w.rep_a).await;
    h.wa.refuse_next(FakeRefusal::Rejected(
        "whatsapp http 400, meta error 131056/0".into(),
    ));
    let (st, out) = send(&h, &s, anita, json!({"text": "Hello"}), None).await;
    assert_eq!(st, StatusCode::BAD_GATEWAY);
    assert_eq!(out["code"], "provider_refused");
    assert!(
        out["message"].as_str().unwrap().contains("limiting"),
        "{out}"
    );
    let msgs = thread_messages(&h, w.rep_a, anita).await;
    assert_eq!(msgs[0]["status"], "failed");
    assert_eq!(msgs[0]["error"], out["message"]);
    // Unreachable Meta is plain words too, and the thread does not claim it was sent.
    h.wa.refuse_next(FakeRefusal::Unavailable(
        "whatsapp connect failed: refused".into(),
    ));
    let (st, out) = send(&h, &s, anita, json!({"text": "Hello again"}), None).await;
    assert_eq!(st, StatusCode::BAD_GATEWAY);
    assert!(out["message"].as_str().unwrap().contains("could not reach"));
    // A failed send leaves no timeline entry.
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_timeline where kind = 'whatsapp'"
        )
        .await,
        0
    );
}

/// Round 4 (6.4): Meta not answering a send it may have taken (a timeout) is no "try again": the
/// message keeps the reminder job's "may have gone" words, and the rep is told to look in the
/// conversation before sending again.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_send_meta_did_not_answer_may_have_gone(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    let s = h.session_for(w.rep_a).await;
    h.wa.refuse_next(FakeRefusal::Unavailable(
        "whatsapp request failed: operation timed out".into(),
    ));
    let (st, out) = send(&h, &s, anita, json!({"text": "Hello"}), Some("k-1")).await;
    assert_eq!(st, StatusCode::BAD_GATEWAY);
    assert_eq!(out["code"], "provider_refused");
    assert_eq!(
        out["message"],
        domain::sales::chat::refusal::MAY_HAVE_GONE,
        "{out}"
    );
    assert!(!out["message"].as_str().unwrap().contains("Try again"));
    let msgs = thread_messages(&h, w.rep_a, anita).await;
    let m = msgs.iter().find(|m| m["direction"] == "out").unwrap();
    assert_eq!(m["status"], "failed");
    // Round 5 (4.3): the thread says the rep's words, not the reminder job's.
    assert_eq!(m["error"], domain::sales::chat::refusal::MAY_HAVE_GONE);
    assert_ne!(m["error"], api::sales_jobs::reminders::MAY_HAVE_GONE);
    // Round 6 (4.8): the thread says so as a flag, so Retry asks without reading the words.
    assert_eq!(m["may_have_gone"], true);
    // The same key again sends nothing more.
    let (st, _) = send(&h, &s, anita, json!({"text": "Hello"}), Some("k-1")).await;
    assert_eq!(st, StatusCode::CREATED);
    assert!(h.wa.texts().is_empty());
}

/// Round 4 (6.5): Meta's 131050 (the person stopped marketing messages from us) reads as that.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_131050_failure_says_they_stopped_marketing_messages(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    let s = h.session_for(w.rep_a).await;
    let (_, out) = send(&h, &s, anita, json!({"text": "Hello"}), None).await;
    let body = json!({"entry": [{"changes": [{"value": {"statuses": [
        {"id": "fake-wa-1", "status": "failed", "errors": [{"code": 131050}]}]}}]}]});
    assert_eq!(webhook(&h, &body).await, StatusCode::OK);
    let msgs = thread_messages(&h, w.rep_a, anita).await;
    let m = msgs
        .iter()
        .find(|m| m["id"] == out["message"]["id"])
        .unwrap();
    assert_eq!(m["status"], "failed");
    assert_eq!(
        m["error"],
        "They've stopped marketing messages from us on WhatsApp."
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sales_sends_do_not_touch_the_notifier_counters(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    let s = h.session_for(w.rep_a).await;
    let tables = [
        "app.notify_sends",
        "app.notify_outbox",
        "app.notify_provider_events",
    ];
    let mut before = vec![];
    for t in tables {
        before.push(count(&h, &format!("select count(*) from {t}")).await);
    }
    for i in 0..30 {
        let (st, _) = send(&h, &s, anita, json!({"text": format!("message {i}")}), None).await;
        assert_eq!(st, StatusCode::CREATED);
    }
    let (st, _) = send(&h, &s, anita, json!({"template": "intro"}), None).await;
    assert_eq!(st, StatusCode::CREATED);
    for (t, was) in tables.iter().zip(before) {
        assert_eq!(
            count(&h, &format!("select count(*) from {t}")).await,
            was,
            "{t}"
        );
    }
    // The portal's own record of template sends is untouched: sales has its own lists.
    assert!(h.wa.sent().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn another_reps_thread_is_404(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    for who in [w.rep_b, w.artist] {
        let s = h.session_for(who).await;
        let (st, _) = thread(&h, &s, anita).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who}");
        let (st, _) = send(&h, &s, anita, json!({"text": "hello"}), None).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{who}");
    }
    assert!(h.wa.texts().is_empty());
    // The sales lead sees every thread.
    let lead = h.session_for(w.lead).await;
    assert_eq!(thread(&h, &lead, anita).await.0, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sending_clears_the_inbox_only_up_to_what_the_rep_saw(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    let t_first = now(&h) - Duration::minutes(30);
    let t_second = now(&h) - Duration::minutes(5);
    sqlx::query(
        "update app.sales_people set needs_whatsapp_at = $2, needs_whatsapp_last_at = $3, needs_preview = 'hi' where id = $1",
    )
    .bind(anita.as_uuid())
    .bind(t_first)
    .bind(t_second)
    .execute(&h.db.admin)
    .await
    .unwrap();
    inbound_at(&h, anita, t_second, "second").await;
    let s = h.session_for(w.rep_a).await;
    let flag = async || -> Option<DateTime<Utc>> {
        sqlx::query_scalar("select needs_whatsapp_at from app.sales_people where id = $1")
            .bind(anita.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap()
    };
    // The rep had seen only the first message: the newer one keeps the row.
    let (st, _) = send(
        &h,
        &s,
        anita,
        json!({"text": "reply", "seen_at": t_first.to_rfc3339()}),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    assert!(flag().await.is_some(), "a newer message keeps the row");
    // Replying having seen everything clears it.
    let (st, _) = send(&h, &s, anita, json!({"text": "reply 2"}), None).await;
    assert_eq!(st, StatusCode::CREATED);
    assert!(flag().await.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn templates_are_listed_and_only_settings_holders_change_them(pool: PgPool) {
    let W { h, w, .. } = world(pool).await;
    let rep = h.session_for(w.rep_a).await;
    let lead = h.session_for(w.lead).await;
    let res = h
        .call(
            Method::GET,
            "/api/sales/whatsapp/templates",
            Some(&rep),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let t = body_json(res).await;
    assert_eq!(t["templates"].as_array().unwrap().len(), 2);
    assert!(t["number_health"]["rating"].is_null());

    let put = async |s: &str, body: Value| {
        h.call(
            Method::PUT,
            "/api/sales/whatsapp/templates",
            Some(s),
            Some(body),
        )
        .await
    };
    let list = json!({"templates": [
        {"name": "intro", "language": "en", "label": "Intro", "preview": "Hi {first_name}", "params": ["first_name"]},
        {"name": "brochure_2", "language": "en", "label": "Brochure", "params": ["first_name", "rep_name"],
         "param_names": ["customer", "rep"], "active": false}
    ]});
    assert_eq!(
        put(&rep, list.clone()).await.status(),
        StatusCode::NOT_FOUND
    );
    let res = put(&lead, list).await;
    assert_eq!(res.status(), StatusCode::OK);
    let t = body_json(res).await;
    let names: Vec<&str> = t["templates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["intro", "brochure_2"],
        "cgi_call_followup was removed"
    );
    // A rep sees only the ones switched on.
    let res = h
        .call(
            Method::GET,
            "/api/sales/whatsapp/templates",
            Some(&rep),
            None,
        )
        .await;
    let t = body_json(res).await;
    assert_eq!(t["templates"].as_array().unwrap().len(), 1);
    // Bad input is refused and changes nothing.
    for bad in [
        json!({"templates": [{"name": "Bad Name", "language": "en", "label": "x"}]}),
        json!({"templates": [{"name": "ok", "language": "en", "label": "x", "params": ["nickname"]}]}),
        json!({"templates": [
            {"name": "a", "language": "en", "label": "x"}, {"name": "a", "language": "en", "label": "y"}]}),
    ] {
        let st = put(&lead, bad).await.status();
        assert!(st.is_client_error(), "{st}");
    }
    assert_eq!(
        count(&h, "select count(*) from app.sales_wa_templates").await,
        2
    );
    // The change is in the audit trail.
    assert_eq!(
        count(
            &h,
            "select count(*) from app.audit_events where action = 'sales.settings_changed'"
        )
        .await,
        1
    );
}

// ---------------------------------------------------------------------------------------------
// D2: incoming messages on the shared number
// ---------------------------------------------------------------------------------------------

const STUDIO_HEARD: &str = "select count(*) from app.notify_outbox where source = 'inbound'";

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reply_from_a_sales_person_lands_in_the_thread_and_raises_the_inbox(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    assert_eq!(
        webhook(
            &h,
            &text_msg("919876501234", "wamid.A1", "Interested, call me")
        )
        .await,
        StatusCode::OK
    );
    let msgs = thread_messages(&h, w.rep_a, anita).await;
    assert_eq!(msgs.len(), 1);
    assert_eq!(msgs[0]["direction"], "in");
    assert_eq!(msgs[0]["body"], "Interested, call me");
    let (waiting, preview): (Option<DateTime<Utc>>, Option<String>) = sqlx::query_as(
        "select needs_whatsapp_at, needs_preview from app.sales_people where id = $1",
    )
    .bind(anita.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert!(waiting.is_some());
    assert_eq!(preview.as_deref(), Some("Interested, call me"));
    // Only a sales person's number: the studio is told nothing.
    assert_eq!(count(&h, STUDIO_HEARD).await, 0);
    // The window is open, so free text can be sent.
    let s = h.session_for(w.rep_a).await;
    let (st, _) = send(&h, &s, anita, json!({"text": "Calling now"}), None).await;
    assert_eq!(st, StatusCode::CREATED);
    // The rep and the lead are told live.
    let live = count(
        &h,
        "select count(*) from app.live_events where topic in ('sales_inbox', 'sales_person')",
    )
    .await;
    assert!(live >= 2);
}

async fn client_with_phone(h: &Harness, phone: &str) -> UserId {
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let u = h
        .studio
        .client(company, "Riya Rao", "riya@kestrel.com")
        .await
        .unwrap();
    sqlx::query("update app.users set phone = $2 where id = $1")
        .bind(u.as_uuid())
        .bind(phone)
        .execute(&h.db.admin)
        .await
        .unwrap();
    u
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reply_from_a_portal_user_is_forwarded_as_before_and_makes_no_sales_message(
    pool: PgPool,
) {
    let W { h, .. } = world(pool).await;
    client_with_phone(&h, "+919800000010").await;
    assert_eq!(
        webhook(
            &h,
            &text_msg("919800000010", "wamid.P1", "When is my film ready?")
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(count(&h, STUDIO_HEARD).await, 1);
    assert_eq!(
        count(&h, "select count(*) from app.sales_wa_messages").await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_number_that_is_both_does_both_once(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    // Anita is also a portal client: same number.
    client_with_phone(&h, ANITA_PHONE).await;
    let body = text_msg("919876501234", "wamid.B1", "Both of us");
    assert_eq!(webhook(&h, &body).await, StatusCode::OK);
    // Meta delivers it again.
    assert_eq!(webhook(&h, &body).await, StatusCode::OK);
    assert_eq!(thread_messages(&h, w.rep_a, anita).await.len(), 1);
    assert_eq!(count(&h, STUDIO_HEARD).await, 1, "the studio hears once");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unknown_number_is_forwarded_and_creates_nothing(pool: PgPool) {
    let W { h, .. } = world(pool).await;
    let people = count(&h, "select count(*) from app.sales_people").await;
    assert_eq!(
        webhook(&h, &text_msg("919811112222", "wamid.U1", "Who is this?")).await,
        StatusCode::OK
    );
    assert_eq!(count(&h, STUDIO_HEARD).await, 1);
    assert_eq!(
        count(&h, "select count(*) from app.sales_wa_messages").await,
        0
    );
    assert_eq!(
        count(&h, "select count(*) from app.sales_people").await,
        people
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn stop_opts_out_the_sales_person_and_does_not_raise_the_inbox(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    assert_eq!(
        webhook(&h, &text_msg("919876501234", "wamid.S1", "STOP")).await,
        StatusCode::OK
    );
    let (opt_out, waiting): (bool, Option<DateTime<Utc>>) = sqlx::query_as(
        "select whatsapp_opt_out, needs_whatsapp_at from app.sales_people where id = $1",
    )
    .bind(anita.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert!(opt_out);
    assert!(waiting.is_none(), "a STOP is not a reply to answer");
    // The thread shows it, the studio is not told, and the rep cannot send any more.
    assert_eq!(thread_messages(&h, w.rep_a, anita).await.len(), 1);
    assert_eq!(count(&h, STUDIO_HEARD).await, 0);
    let s = h.session_for(w.rep_a).await;
    let (st, out) = send(&h, &s, anita, json!({"template": "intro"}), None).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(out["code"], "opted_out");
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_timeline where kind = 'whatsapp'"
        )
        .await,
        1
    );
}

/// Whether Anita opted out, and whether a reply of hers waits in the Inbox.
async fn opt_out_and_waiting(h: &Harness, p: SalesPersonId) -> (bool, bool) {
    let (opt_out, waiting): (bool, Option<DateTime<Utc>>) = sqlx::query_as(
        "select whatsapp_opt_out, needs_whatsapp_at from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    (opt_out, waiting.is_some())
}

/// B7 (the owner, 24 Dec) through the webhook, not only the word list (round 3, 5.7): a lead's
/// "Cancel" (about a meeting, say) is a reply a person reads, in the Inbox, and opts nobody out;
/// "STOP" opts out, with its line on the lead's history.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cancel_reaches_the_inbox_and_stop_opts_out_with_its_history_line(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    assert_eq!(
        webhook(&h, &text_msg("919876501234", "wamid.B7a", "Cancel")).await,
        StatusCode::OK
    );
    assert_eq!(opt_out_and_waiting(&h, anita).await, (false, true));
    assert_eq!(thread_messages(&h, w.rep_a, anita).await.len(), 1);
    assert_eq!(
        webhook(&h, &text_msg("919876501234", "wamid.B7b", "STOP")).await,
        StatusCode::OK
    );
    assert!(opt_out_and_waiting(&h, anita).await.0);
    let lines: Vec<String> = sqlx::query_scalar(
        "select summary from app.sales_timeline where person_id = $1 and kind = 'whatsapp' \
         order by at, created_at",
    )
    .bind(anita.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert!(
        lines.contains(&"Replied STOP. No more WhatsApp messages.".to_string()),
        "{lines:?}"
    );
}

/// B13 (the owner, 25 Dec): a tap on Meta's own "Stop promotions" button opts the lead out. The
/// same words typed as a message are an ordinary reply a person reads (B7).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_stop_promotions_tap_opts_out_and_the_typed_words_do_not(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    assert_eq!(
        webhook(
            &h,
            &text_msg("919876501234", "wamid.B13a", "Stop promotions")
        )
        .await,
        StatusCode::OK
    );
    assert_eq!(
        opt_out_and_waiting(&h, anita).await,
        (false, true),
        "typed, it is a reply"
    );
    let tap = messages(&[(
        "919876501234",
        "wamid.B13b",
        json!({"type": "button", "button": {"text": "Stop promotions", "payload": "STOP_PROMOTIONS"}}),
    )]);
    assert_eq!(webhook(&h, &tap).await, StatusCode::OK);
    assert!(opt_out_and_waiting(&h, anita).await.0, "the tap opts out");
    assert_eq!(thread_messages(&h, w.rep_a, anita).await.len(), 2);
    let s = h.session_for(w.rep_a).await;
    let (st, out) = send(&h, &s, anita, json!({"template": "intro"}), None).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(out["code"], "opted_out");
}

/// Round 4 (6.5): the opt-out button in another language is known by its payload.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_opt_out_button_in_another_language_opts_out(pool: PgPool) {
    let W { h, anita, .. } = world(pool).await;
    let tap = messages(&[(
        "919876501234",
        "wamid.B13h",
        json!({"type": "button", "button": {"text": "प्रचार बंद करें", "payload": "MARKETING_OPT_OUT"}}),
    )]);
    assert_eq!(webhook(&h, &tap).await, StatusCode::OK);
    assert_eq!(opt_out_and_waiting(&h, anita).await, (true, false));
    // Another button is a reply a person reads.
    let other = messages(&[(
        "919876501234",
        "wamid.B13i",
        json!({"type": "button", "button": {"text": "Interested", "payload": "YES"}}),
    )]);
    assert_eq!(webhook(&h, &other).await, StatusCode::OK);
    assert!(opt_out_and_waiting(&h, anita).await.1);
}

/// A `user_preferences` webhook body (Meta's reference shape) for Anita's number.
fn preference(value: &str, at: i64) -> Value {
    json!({"object": "whatsapp_business_account", "entry": [{"id": "WABA", "changes": [{
    "field": "user_preferences",
    "value": {
        "messaging_product": "whatsapp",
        "metadata": {"display_phone_number": "15550001111", "phone_number_id": "PN"},
        "contacts": [{"profile": {"name": "Anita"}, "wa_id": "919876501234"}],
        "user_preferences": [{
            "wa_id": "919876501234",
            "detail": format!("User requested to {value} marketing messages"),
            "category": "marketing_messages", "value": value, "timestamp": at
        }]
    }}]}]})
}

/// B14 (the owner, 26 Dec): a lead who stops marketing messages in WhatsApp's own settings is
/// opted out, with its line on their history, as B13's button does; Meta sending it again
/// writes nothing more. A later "resume" is logged and does not opt them back in (B6: a rep
/// may). Nothing reaches the Inbox or the studio.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn stopping_marketing_in_whatsapp_opts_the_lead_out(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    let at = t0().timestamp() - 60;
    for _ in 0..2 {
        assert_eq!(webhook(&h, &preference("stop", at)).await, StatusCode::OK);
    }
    assert_eq!(opt_out_and_waiting(&h, anita).await, (true, false));
    let lines = || async {
        sqlx::query_scalar::<_, String>(
            "select summary from app.sales_timeline where person_id = $1 and kind = 'whatsapp' \
             order by at, created_at",
        )
        .bind(anita.as_uuid())
        .fetch_all(&h.db.admin)
        .await
        .unwrap()
    };
    assert_eq!(lines().await, vec![api::routes::hooks::STOPPED_MARKETING]);
    assert_eq!(count(&h, STUDIO_HEARD).await, 0);
    let s = h.session_for(w.rep_a).await;
    let (st, out) = send(&h, &s, anita, json!({"template": "intro"}), None).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(out["code"], "opted_out");
    // Resumed: logged once, still opted out.
    for _ in 0..2 {
        assert_eq!(
            webhook(&h, &preference("resume", at + 30)).await,
            StatusCode::OK
        );
    }
    assert_eq!(opt_out_and_waiting(&h, anita).await, (true, false));
    assert_eq!(
        lines().await,
        vec![
            api::routes::hooks::STOPPED_MARKETING,
            api::routes::hooks::RESUMED_MARKETING
        ]
    );
}

/// The summaries of `p`'s WhatsApp history lines, oldest first.
async fn wa_lines(h: &Harness, p: SalesPersonId) -> Vec<String> {
    sqlx::query_scalar(
        "select summary from app.sales_timeline where person_id = $1 and kind = 'whatsapp' \
         order by at, created_at",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap()
}

/// `rep` turns WhatsApp back on for `p` from the lead's Edit form (B6).
async fn turn_whatsapp_back_on(h: &Harness, rep: UserId, p: SalesPersonId) {
    let s = h.session_for(rep).await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/sales/people/{p}"),
            Some(&s),
            None,
        )
        .await;
    let before = body_json(res).await;
    let res = h
        .call(
            Method::PATCH,
            &format!("/api/sales/people/{p}"),
            Some(&s),
            Some(json!({ "whatsapp_opt_out": false, "updated_at": before["updated_at"] })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
}

/// Round 5 (4.1): Meta sending a "stop" again after a rep turned WhatsApp back on (B6) leaves
/// the rep's choice alone and writes no second line; a new stop, later than the rep's change,
/// opts the lead out again.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_stop_sent_again_after_a_rep_turned_whatsapp_on_changes_nothing(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    let at = t0().timestamp() - 60;
    assert_eq!(webhook(&h, &preference("stop", at)).await, StatusCode::OK);
    assert!(opt_out_and_waiting(&h, anita).await.0);
    turn_whatsapp_back_on(&h, w.rep_a, anita).await;
    assert!(!opt_out_and_waiting(&h, anita).await.0);
    // The same stop again: still opted in, still one line.
    assert_eq!(webhook(&h, &preference("stop", at)).await, StatusCode::OK);
    assert!(
        !opt_out_and_waiting(&h, anita).await.0,
        "the rep's choice holds"
    );
    assert_eq!(
        wa_lines(&h, anita).await,
        vec![api::routes::hooks::STOPPED_MARKETING]
    );
    // A new stop, after the rep's change: opted out again, with its own line.
    h.clock.set(t0() + Duration::minutes(2));
    assert_eq!(
        webhook(&h, &preference("stop", t0().timestamp() + 60)).await,
        StatusCode::OK
    );
    assert!(opt_out_and_waiting(&h, anita).await.0);
    assert_eq!(
        wa_lines(&h, anita).await,
        vec![
            api::routes::hooks::STOPPED_MARKETING,
            api::routes::hooks::STOPPED_MARKETING
        ]
    );
}

/// Round 6 (4.7): a stop without Meta's timestamp, after a rep turned WhatsApp back on (B6), is
/// a new stop: the lead is opted out again, with its own line. The same stop again while opted
/// out writes nothing more.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_stop_without_a_timestamp_after_a_rep_turned_whatsapp_on_opts_out(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    let mut stop = preference("stop", 0);
    stop["entry"][0]["changes"][0]["value"]["user_preferences"][0]
        .as_object_mut()
        .unwrap()
        .remove("timestamp");
    for _ in 0..2 {
        assert_eq!(webhook(&h, &stop).await, StatusCode::OK);
    }
    assert!(opt_out_and_waiting(&h, anita).await.0);
    assert_eq!(
        wa_lines(&h, anita).await,
        vec![api::routes::hooks::STOPPED_MARKETING]
    );
    h.clock.set(t0() + Duration::minutes(2));
    turn_whatsapp_back_on(&h, w.rep_a, anita).await;
    assert!(!opt_out_and_waiting(&h, anita).await.0);
    // The person stops marketing messages again; Meta gives no timestamp.
    h.clock.set(t0() + Duration::minutes(4));
    for _ in 0..2 {
        assert_eq!(webhook(&h, &stop).await, StatusCode::OK);
    }
    assert!(opt_out_and_waiting(&h, anita).await.0);
    assert_eq!(
        wa_lines(&h, anita).await,
        vec![
            api::routes::hooks::STOPPED_MARKETING,
            api::routes::hooks::STOPPED_MARKETING
        ]
    );
}

/// Round 5 (4.1): an event without Meta's timestamp, sent twice, is logged once.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_preference_without_a_timestamp_is_logged_once(pool: PgPool) {
    let W { h, anita, .. } = world(pool).await;
    assert_eq!(
        webhook(&h, &preference("stop", t0().timestamp() - 60)).await,
        StatusCode::OK
    );
    let mut resume = preference("resume", 0);
    resume["entry"][0]["changes"][0]["value"]["user_preferences"][0]
        .as_object_mut()
        .unwrap()
        .remove("timestamp");
    for _ in 0..2 {
        assert_eq!(webhook(&h, &resume).await, StatusCode::OK);
    }
    assert!(opt_out_and_waiting(&h, anita).await.0);
    assert_eq!(
        wa_lines(&h, anita).await,
        vec![
            api::routes::hooks::STOPPED_MARKETING,
            api::routes::hooks::RESUMED_MARKETING
        ]
    );
}

/// B18 (the owner, 26 Dec): a send that fails with Meta's 131050 ("they stopped marketing
/// messages from you") opts out everyone with that number, as B14 does, each with one line.
/// Meta repeating the status after a rep turned WhatsApp back on (B6) changes nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_131050_failure_opts_out_everyone_with_the_number_once(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    let other = {
        let mut c = h.db.admin.acquire().await.unwrap();
        let co = fx::company(&mut c, w.studio, Some(w.rep_b), "Other Co")
            .await
            .unwrap();
        fx::person(&mut c, co, "Anita R", "UNKNOWN", Some(ANITA_PHONE))
            .await
            .unwrap()
    };
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    let s = h.session_for(w.rep_a).await;
    let (st, _) = send(&h, &s, anita, json!({"text": "Hello"}), None).await;
    assert_eq!(st, StatusCode::CREATED);
    let failed = json!({"entry": [{"changes": [{"value": {"statuses": [
        {"id": "fake-wa-1", "status": "failed", "errors": [{"code": 131050}]}]}}]}]});
    for _ in 0..2 {
        assert_eq!(webhook(&h, &failed).await, StatusCode::OK);
    }
    for p in [anita, other] {
        assert!(opt_out_and_waiting(&h, p).await.0);
        let stopped: Vec<String> = wa_lines(&h, p)
            .await
            .into_iter()
            .filter(|l| l == api::routes::hooks::STOPPED_MARKETING)
            .collect();
        assert_eq!(stopped.len(), 1, "{p}");
    }
    // A rep turns WhatsApp back on (B6); Meta repeating the failure changes nothing.
    turn_whatsapp_back_on(&h, w.rep_a, anita).await;
    assert_eq!(webhook(&h, &failed).await, StatusCode::OK);
    assert!(
        !opt_out_and_waiting(&h, anita).await.0,
        "the rep's choice holds"
    );
    let stopped = wa_lines(&h, anita)
        .await
        .into_iter()
        .filter(|l| l == api::routes::hooks::STOPPED_MARKETING)
        .count();
    assert_eq!(stopped, 1);
}

/// Round 6 (4.2): a 131050 failure that reaches us before the send's id is saved is parked
/// with its sentence; saving the send opts out everyone with the number all the same (another
/// rep's lead included), once.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_131050_that_arrives_before_the_send_is_saved_still_opts_out(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    let other = {
        let mut c = h.db.admin.acquire().await.unwrap();
        let co = fx::company(&mut c, w.studio, Some(w.rep_b), "Other Co")
            .await
            .unwrap();
        fx::person(&mut c, co, "Anita R", "UNKNOWN", Some(ANITA_PHONE))
            .await
            .unwrap()
    };
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    // Meta is quicker than we are: the next send will be "fake-wa-1".
    let failed = json!({"entry": [{"changes": [{"value": {"statuses": [
        {"id": "fake-wa-1", "status": "failed", "errors": [{"code": 131050}]}]}}]}]});
    assert_eq!(webhook(&h, &failed).await, StatusCode::OK);
    assert!(!opt_out_and_waiting(&h, anita).await.0);
    let s = h.session_for(w.rep_a).await;
    let (st, out) = send(&h, &s, anita, json!({"text": "Hello"}), None).await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(out["message"]["status"], "failed");
    for p in [anita, other] {
        assert!(opt_out_and_waiting(&h, p).await.0, "{p}");
        let stopped = wa_lines(&h, p)
            .await
            .into_iter()
            .filter(|l| l == api::routes::hooks::STOPPED_MARKETING)
            .count();
        assert_eq!(stopped, 1, "{p}");
    }
}

/// B18: Meta refusing the send itself with 131050 opts the lead out too.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_send_refused_with_131050_opts_the_lead_out(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    let s = h.session_for(w.rep_a).await;
    h.wa.refuse_next(FakeRefusal::Rejected(
        "whatsapp http 400, meta error 131050/0".into(),
    ));
    let (st, out) = send(&h, &s, anita, json!({"template": "intro"}), None).await;
    assert_eq!(st, StatusCode::BAD_GATEWAY);
    assert_eq!(
        out["message"],
        "They've stopped marketing messages from us on WhatsApp."
    );
    assert!(opt_out_and_waiting(&h, anita).await.0);
    assert_eq!(
        wa_lines(&h, anita).await,
        vec![api::routes::hooks::STOPPED_MARKETING]
    );
    // And the next send is refused before it reaches Meta.
    let (st, out) = send(&h, &s, anita, json!({"template": "intro"}), None).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(out["code"], "opted_out");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_duplicate_delivery_stores_one_message(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    let body = text_msg("919876501234", "wamid.D1", "Only once");
    for _ in 0..3 {
        assert_eq!(webhook(&h, &body).await, StatusCode::OK);
    }
    assert_eq!(thread_messages(&h, w.rep_a, anita).await.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fifty_messages_in_an_hour_are_all_in_the_thread(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    client_with_phone(&h, ANITA_PHONE).await;
    for i in 0..50 {
        let id = format!("wamid.F{i}");
        assert_eq!(
            webhook(&h, &text_msg("919876501234", &id, &format!("message {i}"))).await,
            StatusCode::OK
        );
    }
    let s = h.session_for(w.rep_a).await;
    let res = h
        .call(
            Method::GET,
            &format!("/api/sales/whatsapp/{anita}?limit=200"),
            Some(&s),
            None,
        )
        .await;
    let t = body_json(res).await;
    assert_eq!(t["messages"].as_array().unwrap().len(), 50);
    // The portal's drop of more than 20 an hour still applies to forwarding to the studio.
    assert_eq!(count(&h, STUDIO_HEARD).await, 20);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delivered_and_read_statuses_update_the_out_message(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    let s = h.session_for(w.rep_a).await;
    let (_, out) = send(&h, &s, anita, json!({"text": "Hello"}), None).await;
    let id: uuid::Uuid = out["message"]["id"].as_str().unwrap().parse().unwrap();
    let wa: String =
        sqlx::query_scalar("select wa_message_id from app.sales_wa_messages where id = $1")
            .bind(id)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let status = async || -> String {
        sqlx::query_scalar("select status from app.sales_wa_messages where id = $1")
            .bind(id)
            .fetch_one(&h.db.admin)
            .await
            .unwrap()
    };
    assert_eq!(status().await, "sent");
    assert_eq!(
        webhook(&h, &statuses(&[(&wa, "delivered")])).await,
        StatusCode::OK
    );
    assert_eq!(status().await, "delivered");
    assert_eq!(
        webhook(&h, &statuses(&[(&wa, "read")])).await,
        StatusCode::OK
    );
    assert_eq!(status().await, "read");
    // A late "delivered" does not move it back.
    assert_eq!(
        webhook(&h, &statuses(&[(&wa, "delivered")])).await,
        StatusCode::OK
    );
    assert_eq!(status().await, "read");
    // Nothing of this reached the studio's tables.
    assert_eq!(
        count(&h, "select count(*) from app.notify_provider_events").await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_status_before_the_message_is_saved_is_applied_when_it_is(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    // Meta is quicker than we are: the next send will be "fake-wa-1".
    assert_eq!(
        webhook(&h, &statuses(&[("fake-wa-1", "delivered")])).await,
        StatusCode::OK
    );
    let s = h.session_for(w.rep_a).await;
    let (st, out) = send(&h, &s, anita, json!({"text": "Hello"}), None).await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(out["message"]["status"], "delivered");
    assert_eq!(
        count(&h, "select count(*) from app.sales_wa_pending_status").await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_failed_status_shows_the_rep_plain_words(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    inbound_at(&h, anita, now(&h) - Duration::hours(1), "hi").await;
    let s = h.session_for(w.rep_a).await;
    let (_, out) = send(&h, &s, anita, json!({"text": "Hello"}), None).await;
    let body = json!({"entry": [{"changes": [{"value": {"statuses": [
        {"id": "fake-wa-1", "status": "failed", "errors": [{"code": 131026}]}]}}]}]});
    assert_eq!(webhook(&h, &body).await, StatusCode::OK);
    let msgs = thread_messages(&h, w.rep_a, anita).await;
    let m = msgs
        .iter()
        .find(|m| m["id"] == out["message"]["id"])
        .unwrap();
    assert_eq!(m["status"], "failed");
    assert!(m["error"].as_str().unwrap().contains("not on WhatsApp"));
    // A refusal sent nothing: Retry sends at once (round 6, 4.8).
    assert_eq!(m["may_have_gone"], false);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_picture_becomes_an_attachment(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    h.wa.add_media("MEDIA1", b"\xff\xd8\xff-jpeg-bytes", "image/jpeg");
    let body = messages(&[(
        "919876501234",
        "wamid.M1",
        json!({"type": "image", "image": {"id": "MEDIA1", "mime_type": "image/jpeg", "caption": "our set"}}),
    )]);
    assert_eq!(webhook(&h, &body).await, StatusCode::OK);
    let msgs = thread_messages(&h, w.rep_a, anita).await;
    assert_eq!(msgs[0]["body"], "our set");
    assert!(msgs[0]["media"].is_null(), "not downloaded yet");
    // The job downloads it.
    let handlers = api::sales_jobs::handlers();
    let ran = api::sales_jobs::run_once(&h.state, &handlers, 2).await;
    assert_eq!(ran, 1);
    let msgs = thread_messages(&h, w.rep_a, anita).await;
    let media = &msgs[0]["media"];
    assert_eq!(media["content_type"], "image/jpeg");
    let (key, kind): (String, String) =
        sqlx::query_as("select object_key, kind from app.sales_attachments where person_id = $1")
            .bind(anita.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(kind, "whatsapp_media");
    assert_eq!(
        h.storage().object(&key).unwrap(),
        b"\xff\xd8\xff-jpeg-bytes"
    );
    // The rep can open it (a redirect to a signed link); another rep cannot.
    let s = h.session_for(w.rep_a).await;
    let uri = format!(
        "/api/sales/whatsapp/media/{}",
        media["id"].as_str().unwrap()
    );
    let res = h.call(Method::GET, &uri, Some(&s), None).await;
    assert_eq!(res.status(), StatusCode::TEMPORARY_REDIRECT);
    let other = h.session_for(w.rep_b).await;
    let res = h.call(Method::GET, &uri, Some(&other), None).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // A document with no caption shows a placeholder.
    let body = messages(&[(
        "919876501234",
        "wamid.M2",
        json!({"type": "document", "document": {"id": "MEDIA2", "mime_type": "application/pdf", "filename": "brief.pdf"}}),
    )]);
    assert_eq!(webhook(&h, &body).await, StatusCode::OK);
    let msgs = thread_messages(&h, w.rep_a, anita).await;
    assert_eq!(msgs[0]["body"], "(document)");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_number_health_check_writes_the_setting(pool: PgPool) {
    let W { h, w, .. } = world(pool).await;
    h.wa.set_rating(Some("YELLOW"));
    api::sales_jobs::ensure_periodic(&h.state, &api::sales_jobs::periodic(), now(&h))
        .await
        .unwrap();
    let handlers = api::sales_jobs::handlers();
    api::sales_jobs::run_once(&h.state, &handlers, 2).await;
    let s = h.session_for(w.rep_a).await;
    let res = h
        .call(Method::GET, "/api/sales/whatsapp/templates", Some(&s), None)
        .await;
    let t = body_json(res).await;
    assert_eq!(t["number_health"]["rating"], "YELLOW");
    assert!(t["number_health"]["checked_at"].is_string());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_number_on_two_reps_people_is_not_routed_to_the_newest(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    // Old data: rep B's person has Anita's number too, as main, and was touched last.
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_b), "Lumen")
        .await
        .unwrap();
    let rohan = fx::person(&mut c, co, "Rohan Shah", "UNKNOWN", Some(ANITA_PHONE))
        .await
        .unwrap();
    sqlx::query("update app.sales_people set last_activity_at = $2 where id = $1")
        .bind(rohan.as_uuid())
        .bind(now(&h))
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    assert_eq!(
        webhook(
            &h,
            &text_msg("919876501234", "wamid.S1", "Price list please")
        )
        .await,
        StatusCode::OK
    );
    // Neither rep's person gets it, and neither rep's Inbox shows it.
    assert!(thread_messages(&h, w.rep_a, anita).await.is_empty());
    assert!(thread_messages(&h, w.rep_b, rohan).await.is_empty());
    for rep in [w.rep_a, w.rep_b] {
        let s = h.session_for(rep).await;
        let res = h
            .call(Method::GET, "/api/sales/inbox", Some(&s), None)
            .await;
        let page = body_json(res).await;
        assert_eq!(page["items"], json!([]), "{page}");
    }
    // It waits for the sales lead, on an unassigned person for that number that no list hands
    // to a rep.
    let (person, owner, lane, body): (uuid::Uuid, Option<uuid::Uuid>, String, String) =
        sqlx::query_as(
            "select p.id, p.owner_id, p.lane, m.body from app.sales_wa_messages m \
             join app.sales_people p on p.id = m.person_id",
        )
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!((owner, lane.as_str()), (None, "closed"));
    assert_eq!(body, "Price list please");
    let lead = thread_messages(&h, w.lead, SalesPersonId(person)).await;
    assert_eq!(lead.len(), 1);
    let s = h.session_for(w.lead).await;
    let res = h
        .call(Method::GET, "/api/sales/inbox?filter=all", Some(&s), None)
        .await;
    let page = body_json(res).await;
    assert_eq!(page["items"][0]["person_id"], json!(person), "{page}");
    // A second message goes to the same place.
    webhook(&h, &text_msg("919876501234", "wamid.S2", "Hello?")).await;
    assert_eq!(
        count(
            &h,
            "select count(distinct person_id) from app.sales_wa_messages"
        )
        .await,
        1
    );
}

// ---------------------------------------------------------------------------------------------
// CRM feedback, 14 Dec: a due WhatsApp next action is done by a message from the lead page
// ---------------------------------------------------------------------------------------------

/// Audit 23 Dec: the WhatsApp a due next action asked for used to clear it, and the lead fell off
/// Today for good. It now comes back two working days on, waiting for the reply.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sending_from_a_due_whatsapp_action_moves_it_two_working_days_on(pool: PgPool) {
    let W { h, w, anita } = world(pool).await;
    // Thu 10 Dec 2026, 11:00 in India: past the weekend, Mon 14.
    h.clock.set(super::retry::ist((2026, 12, 10), 11, 0));
    inbound_at(&h, anita, now(&h) - Duration::hours(3), "Hello").await;
    sqlx::query(
        "update app.sales_people set status = 'CB', follow_up_on = date '2020-01-06', \
         follow_up_action = 'whatsapp', waiting_for = 'Brief or references' where id = $1",
    )
    .bind(anita.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let s = h.session_for(w.rep_a).await;
    let (st, out) = send(
        &h,
        &s,
        anita,
        json!({"text": "Any news on the brief?"}),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{out}");
    assert_eq!(out["next_action_cleared"], true);
    let left: (Option<String>, Option<String>, Option<String>) = sqlx::query_as(
        "select follow_up_on::text, follow_up_action, waiting_for from app.sales_people \
         where id = $1",
    )
    .bind(anita.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        left,
        (
            Some("2026-12-14".into()),
            None,
            Some("A reply to my WhatsApp".into())
        )
    );
}
