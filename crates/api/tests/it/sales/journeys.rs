//! Wave 2 cross-lane journeys (integration task I2): one test per seam that was a stub during
//! Wave 1, walked through the HTTP API as a user would, on the harness's fixed clock with fake
//! providers. A failure here means two lanes disagree about the seam between them.

use std::collections::BTreeSet;
use std::sync::Arc;

use api::sales_deps::google::{FAKE_KEY, GoogleDeps};
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use chrono::{DateTime, Duration, TimeZone, Utc};
use db::sales::testing as fx;
use domain::clock::Clock;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use hmac::{Hmac, Mac};
use providers::calls::CallDetails;
use providers::gcal::FakeCalendar;
use providers::gmail::{FakeMailbox, InMail};
use providers::google_oauth::FakeGoogleOAuth;
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;
use uuid::Uuid;

use super::calls::{Calling, HOOK_KEY, calling, completed, phone_of, softphone};
use super::google_connect::{G, g_harness};
use super::people::{person_of, send, setup};
use super::retry::ist;
use super::today::{item, names, person_with, totals};
use super::topup::run_jobs;
use crate::common::*;

const SECRET: &str = "meta-app-secret";
const ANITA_PHONE: &str = "+919876501234";
const ANITA_MAIL: &str = "anita@brightleaf.example";
const MON: (i32, u32, u32) = (2026, 12, 7);
const TUE: (i32, u32, u32) = (2026, 12, 8);

// ---------------------------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------------------------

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

/// A text message arrives on the shared WhatsApp number from `from` (digits, as Meta sends them).
async fn whatsapp_in(h: &Harness, from: &str, id: &str, text: &str) {
    let body = json!({"object": "whatsapp_business_account", "entry": [{"changes": [{
        "field": "messages", "value": {"messages": [{
            "from": from, "id": id, "timestamp": h.clock.now().timestamp().to_string(),
            "type": "text", "text": {"body": text}}]}}]}]});
    let bytes = body.to_string().into_bytes();
    let req = Request::post("/api/hooks/whatsapp")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-hub-signature-256", signature(&bytes))
        .body(Body::from(bytes))
        .unwrap();
    assert_eq!(h.send(req).await.status(), StatusCode::OK);
}

/// A harness that accepts the WhatsApp webhook.
async fn whatsapp_harness(pool: PgPool) -> Harness {
    harness_with(pool, |c| c.whatsapp_app_secret = SECRET.into()).await
}

/// [`calling`] on a harness that also accepts the WhatsApp webhook.
async fn calling_with_whatsapp(pool: PgPool) -> Calling {
    let h = whatsapp_harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let anita = fx::person(&mut c, co, "Anita Rao", "UNKNOWN", Some(ANITA_PHONE))
        .await
        .unwrap();
    let anita_phone = phone_of(&mut c, anita).await;
    softphone(&mut c, &w, w.rep_a, "ravi@xperie.nz", true).await;
    drop(c);
    let fake = h.state.sales.calls.fake.clone().expect("the fake provider");
    let rep_a = h.session_for(w.rep_a).await;
    let rep_b = h.session_for(w.rep_b).await;
    let lead = h.session_for(w.lead).await;
    let t = Calling {
        h,
        w,
        fake,
        anita,
        anita_phone,
        rep_a,
        rep_b,
        lead,
    };
    assert_eq!(t.ready(&t.rep_a).await.0, StatusCode::OK);
    t
}

/// [`g_harness`] on a harness that also accepts the WhatsApp webhook.
async fn google_with_whatsapp(pool: PgPool) -> G {
    let mut h = whatsapp_harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    drop(c);
    let oauth = Arc::new(FakeGoogleOAuth::new());
    let mail = Arc::new(FakeMailbox::new());
    let cal = Arc::new(FakeCalendar::new());
    let mut deps = api::sales_deps::SalesDeps::fake();
    deps.google = GoogleDeps::with_fakes(Some(FAKE_KEY), oauth.clone(), mail.clone(), cal.clone());
    h.state.sales = Arc::new(deps);
    h.app = api::build_app(h.state.clone());
    G {
        h,
        w,
        oauth,
        mail,
        cal,
    }
}

/// Exotel asks who rings next for an incoming call.
async fn route(t: &Calling, query: &str) {
    let res =
        t.h.call(
            Method::GET,
            &format!("/api/hooks/calls/exotel/route?key={HOOK_KEY}&{query}"),
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
}

/// An incoming call ends: Exotel's record says `details`, and its callback comes.
async fn incoming_over(t: &Calling, sid: &str, details: CallDetails) {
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

/// The Inbox of `who`: (person ids, channels of the first row).
async fn inbox(h: &Harness, who: UserId) -> (Vec<String>, BTreeSet<String>, Value) {
    let (st, page) = send(h, who, Method::GET, "/api/sales/inbox", None).await;
    assert_eq!(st, StatusCode::OK, "{page}");
    let items = page["items"].as_array().unwrap();
    let ids = items
        .iter()
        .map(|i| i["person_id"].as_str().unwrap().to_string())
        .collect();
    let channels = items
        .first()
        .map(|i| {
            i["channels"]
                .as_array()
                .unwrap()
                .iter()
                .map(|c| c["channel"].as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default();
    (ids, channels, page)
}

async fn inbox_count(h: &Harness, who: UserId) -> i64 {
    let (st, b) = send(h, who, Method::GET, "/api/sales/inbox/count", None).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b["count"].as_i64().unwrap()
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

async fn wrap_up(h: &Harness, who: UserId, p: impl std::fmt::Display, body: Value) -> Value {
    let (st, r) = send(
        h,
        who,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        Some(body),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    r
}

/// (kind, summary, ref_id) of a person's timeline, oldest first.
async fn entries(h: &Harness, p: impl Into<Uuid>) -> Vec<(String, String, Option<Uuid>)> {
    sqlx::query_as(
        "select kind, summary, ref_id from app.sales_timeline where person_id = $1 \
         order by at, created_at",
    )
    .bind(p.into())
    .fetch_all(&h.db.admin)
    .await
    .unwrap()
}

fn board_rep(b: &Value, id: UserId) -> &Value {
    b["reps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["rep_id"] == json!(id.to_string()))
        .unwrap_or_else(|| panic!("no row for {id}: {b}"))
}

fn numbers_row<'a>(b: &'a Value, label: &str) -> &'a Value {
    b["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["label"] == label)
        .unwrap_or_else(|| panic!("no row {label}: {b}"))
}

// ---------------------------------------------------------------------------------------------
// A + B: the wrap-up and the day
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_missed_call_wrap_up_uses_the_real_retry_rule(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Sana Iqbal",
        "UNKNOWN",
        ANITA_PHONE,
    )
    .await;
    let miss = json!({ "source": "phone", "connected": false });
    // Lane B's rule: two working days on, alternating morning and afternoon, five tries.
    let steps = [
        (ist(MON, 10, 0), 1, ist((2026, 12, 9), 14, 30)),
        (ist((2026, 12, 9), 14, 30), 2, ist((2026, 12, 11), 10, 30)),
        (ist((2026, 12, 11), 10, 30), 3, ist((2026, 12, 15), 14, 30)),
        (ist((2026, 12, 15), 14, 30), 4, ist((2026, 12, 17), 10, 30)),
    ];
    for (n, (at, tries, next)) in steps.into_iter().enumerate() {
        h.clock.set(at);
        if n > 0 {
            // Back on Today's retry list on the day the rule named.
            let (_, today) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
            assert_eq!(names(&today, "retry"), ["Sana Iqbal"], "{today}");
            assert_eq!(
                item(&today, "Sana Iqbal")["reason"],
                json!(format!("attempt {} of 5", n + 1))
            );
        }
        let r = wrap_up(&h, w.rep_a, p, miss.clone()).await;
        assert_eq!(
            (&r["tries"], &r["next_try_at"], &r["parked"]),
            (&json!(tries), &json!(next), &json!(false)),
            "{r}"
        );
        // Not on Today again until then.
        let (_, today) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
        assert_eq!(totals(&today), [0, 0, 0, 0, 0], "{today}");
    }
    // The fifth miss parks the person (and asks for a move to another rep, made by a job).
    h.clock.set(ist((2026, 12, 17), 10, 30));
    let r = wrap_up(&h, w.rep_a, p, miss.clone()).await;
    assert_eq!(
        r,
        json!({
            "next_person_id": null, "tries": 5, "next_try_at": null, "parked": true,
            "moving_on": true, "follow_up_on": null, "follow_up_time": null, "replayed": false,
            "closed_no_mobile": false
        })
    );
    let (st, parked) = send(&h, w.lead, Method::GET, "/api/sales/parked", None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(parked["items"].as_array().unwrap().len(), 1, "{parked}");
    assert_eq!(parked["items"][0]["person_id"], json!(p));
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    assert_eq!(d["status"], "NR", "{d}");
    let summaries: Vec<String> = entries(&h, p).await.into_iter().map(|e| e.1).collect();
    assert_eq!(
        summaries,
        (1..=5)
            .map(|n| format!("No response. No answer, attempt {n}."))
            .collect::<Vec<_>>()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn save_and_next_returns_the_next_person_of_today(pool: PgPool) {
    let (h, w) = setup(pool).await;
    h.clock.set(ist(TUE, 10, 0));
    let a = Some(w.rep_a);
    let due = person_with(&h, &w, a, "Due", "CB", "follow_up_on = '2026-12-07'").await;
    let timed = person_with(
        &h,
        &w,
        a,
        "Timed",
        "CB",
        "follow_up_on = '2026-12-08', follow_up_time = '17:00'",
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
    let fresh = person_with(&h, &w, a, "Fresh", "UNKNOWN", "").await;
    // Rep B's own due person is never offered to rep A.
    person_with(
        &h,
        &w,
        Some(w.rep_b),
        "Other",
        "CB",
        "follow_up_on = '2026-12-07'",
    )
    .await;
    let (_, today) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    // D1: Replied comes first (nobody replied here).
    assert_eq!(totals(&today), [0, 1, 1, 1, 1], "{today}");
    assert_eq!(item(&today, "Due")["person_id"], json!(due));

    let answered_cb = json!({
        "source": "phone", "connected": true, "remark": "Call tomorrow",
        "status": { "code": "CB", "follow_up_on": "2026-12-09" },
    });
    let miss = json!({ "source": "phone", "connected": false });
    let answered_ni = json!({
        "source": "phone", "connected": true, "status": { "code": "NI" },
    });
    // The call-back promised for 17:00 is held until 16:50 (round 2, 24 Dec): Save and next
    // passes it by this morning, and after the last lead says so (no next one).
    for (p, body, next) in [
        (due, answered_cb, json!(retry)),
        (retry, miss.clone(), json!(fresh)),
        (fresh, answered_ni, Value::Null),
    ] {
        let r = wrap_up(&h, w.rep_a, p, body).await;
        assert_eq!(r["next_person_id"], next, "after {p}: {r}");
        h.clock.set(h.clock.now() + Duration::minutes(3));
    }
    let (_, today) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    assert_eq!(
        item(&today, "Timed")["calls_from"],
        json!("2026-12-08T11:20:00Z"),
        "{today}"
    );
    // At 16:50 it comes up, and is called; nobody is left after it.
    h.clock.set(ist(TUE, 16, 50));
    let (_, today) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    assert_eq!(item(&today, "Timed")["calls_from"], Value::Null, "{today}");
    assert_eq!(item(&today, "Timed")["worked"], json!(false), "{today}");
    let r = wrap_up(&h, w.rep_a, timed, miss).await;
    assert_eq!(r["next_person_id"], Value::Null, "after {timed}: {r}");
    let (_, today) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    assert_eq!(today["called_today"], 4);
    // Missed at 16:50, before its time: not done for the day (round 3, sdr #3). It comes up
    // again at 17:05, 15 minutes after the miss.
    assert_eq!(item(&today, "Timed")["worked"], json!(false), "{today}");
    assert_eq!(
        item(&today, "Timed")["calls_from"],
        json!("2026-12-08T11:35:00Z"),
        "{today}"
    );
}

// ---------------------------------------------------------------------------------------------
// C + A: a browser call and its wrap-up
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_browser_call_ends_in_one_wrap_up_and_one_timeline_entry(pool: PgPool) {
    let t = calling(pool).await;
    let rohan = {
        let mut c = t.h.db.admin.acquire().await.unwrap();
        let co = fx::company(&mut c, t.w.studio, Some(t.w.rep_a), "Lumen")
            .await
            .unwrap();
        let p = fx::person(&mut c, co, "Rohan Shah", "UNKNOWN", Some("+919876501299"))
            .await
            .unwrap();
        (p, phone_of(&mut c, p).await)
    };
    let id = t.start().await;
    t.ends(id, completed(30)).await;
    assert_eq!(t.row(id).await.0.as_deref(), Some("answered"));
    // The wrap-up waits, and no other call starts meanwhile.
    let (_, pending) = t
        .call(
            Method::GET,
            "/api/sales/calls/pending-wrap-up",
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(pending.as_array().unwrap().len(), 1, "{pending}");
    assert_eq!(pending[0]["id"], id.to_string());
    t.h.clock.set(t.now() + Duration::seconds(30));
    let other = json!({ "person_id": rohan.0, "phone_id": rohan.1 });
    let (s, b) = t
        .call(
            Method::POST,
            "/api/sales/calls",
            &t.rep_a,
            Some(other.clone()),
        )
        .await;
    assert_eq!(
        (s, b["code"].clone()),
        (StatusCode::CONFLICT, json!("wrap_up_pending"))
    );

    let body = json!({
        "call_id": id, "source": "browser", "connected": true, "remark": "Liked the reel",
        "status": { "code": "CB", "follow_up_on": "2026-12-03" },
    });
    let (s, r) = t
        .call(
            Method::POST,
            &format!("/api/sales/people/{}/wrap-up", t.anita),
            &t.rep_a,
            Some(body.clone()),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{r}");
    // One call row (the wrap-up named it, made none), one timeline entry linked to it.
    let calls = format!(
        "select count(*) from app.sales_calls where person_id = '{}'",
        t.anita
    );
    assert_eq!(t.count(&calls).await, 1);
    let tl = entries(&t.h, t.anita).await;
    assert_eq!(
        tl,
        [(
            "call".to_string(),
            "Call back. Liked the reel".to_string(),
            Some(id)
        )]
    );
    let (wrapped, linked): (bool, Option<Uuid>) = sqlx::query_as(
        "select wrapped_up_at is not null, timeline_id from app.sales_calls where id = $1",
    )
    .bind(id)
    .fetch_one(&t.h.db.admin)
    .await
    .unwrap();
    assert!(wrapped);
    assert!(linked.is_some());
    let (_, view) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}"),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(view["wrapped_up"], true, "{view}");
    let (_, pending) = t
        .call(
            Method::GET,
            "/api/sales/calls/pending-wrap-up",
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(pending, json!([]));
    // A retry after a timeout is refused; late callbacks from Exotel change nothing.
    let (s, _) = t
        .call(
            Method::POST,
            &format!("/api/sales/people/{}/wrap-up", t.anita),
            &t.rep_a,
            Some(body),
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);
    let sid = t.provider_id(id).await;
    assert_eq!(
        t.hook(HOOK_KEY, json!({ "CallSid": sid, "Status": "completed" }))
            .await,
        StatusCode::OK
    );
    t.later(Duration::minutes(15)).await;
    assert_eq!(t.count(&calls).await, 1);
    assert_eq!(entries(&t.h, t.anita).await.len(), 1);
    let (_, page) = t
        .call(
            Method::GET,
            &format!("/api/sales/people/{}/timeline", t.anita),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(page["items"].as_array().unwrap().len(), 1, "{page}");
    // The next call may start now (the phone tab, open all along, keeps saying it is ready).
    assert_eq!(t.ready(&t.rep_a).await.0, StatusCode::OK);
    let (s, b) = t
        .call(Method::POST, "/api/sales/calls", &t.rep_a, Some(other))
        .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
}

// ---------------------------------------------------------------------------------------------
// C + D, E + D: the Inbox
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_missed_incoming_call_shows_in_the_inbox_with_whatsapp_waiting_too(pool: PgPool) {
    let t = calling_with_whatsapp(pool).await;
    let (h, w) = (&t.h, &t.w);
    // Anita writes on WhatsApp, then calls; nobody answers.
    whatsapp_in(h, "919876501234", "wamid.j1", "Can you call me?").await;
    h.clock.set(t.now() + Duration::minutes(5));
    route(&t, "CallSid=in-1&CallFrom=09876501234").await;
    incoming_over(&t, "in-1", unanswered(30)).await;

    let (ids, channels, page) = inbox(h, w.rep_a).await;
    assert_eq!(ids, [t.anita.to_string()], "one row: {page}");
    assert_eq!(channels, set(&["call", "whatsapp"]), "{page}");
    assert_eq!(page["items"][0]["name"], "Anita Rao");
    assert_eq!(inbox_count(h, w.rep_a).await, 1);
    // Not rep B's.
    assert!(inbox(h, w.rep_b).await.0.is_empty());
    assert_eq!(inbox_count(h, w.rep_b).await, 0);

    // Calling her back clears the missed call; her message still waits.
    let (s, b) = t
        .call(
            Method::POST,
            "/api/sales/calls",
            &h.session_for(w.rep_a).await,
            Some(json!({ "person_id": t.anita, "phone_id": t.anita_phone })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    let (ids, channels, page) = inbox(h, w.rep_a).await;
    assert_eq!(ids, [t.anita.to_string()]);
    assert_eq!(channels, set(&["whatsapp"]), "{page}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_email_reply_and_a_whatsapp_reply_from_one_person_are_one_inbox_row(pool: PgPool) {
    let g = google_with_whatsapp(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA_MAIL)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    // The first mailbox check after Connect sets where the next one starts.
    api::sales_jobs::google::check_rep(&g.h.state, g.w.studio, g.w.rep_a)
        .await
        .unwrap();
    let res = g
        .req(
            Method::POST,
            &format!("/api/sales/email/{anita}/send"),
            &s,
            None,
            Some(json!({ "subject": "Films for Brightleaf", "body": "Hi Anita, our reel." })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let thread: String = sqlx::query_scalar("select gmail_thread_id from app.sales_email_threads")
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap();
    // She answers by email, and on WhatsApp.
    g.mail.deliver(
        "ravi@xperie.nz",
        InMail {
            thread_id: thread,
            from_addr: ANITA_MAIL.into(),
            to: vec!["ravi@xperie.nz".into()],
            subject: "Re: Films for Brightleaf".into(),
            at: g.h.clock.now() + Duration::minutes(1),
            snippet: "Sounds good".into(),
            body_text: "Sounds good, call me.".into(),
            ..InMail::default()
        },
    );
    g.h.clock.set(g.h.clock.now() + Duration::minutes(3));
    run_jobs(&g.h).await;
    whatsapp_in(&g.h, "919876501234", "wamid.j2", "Also here on WhatsApp").await;

    let (ids, channels, page) = inbox(&g.h, g.w.rep_a).await;
    assert_eq!(ids, [anita.to_string()], "one row: {page}");
    assert_eq!(channels, set(&["email", "whatsapp"]), "{page}");
    assert_eq!(inbox_count(&g.h, g.w.rep_a).await, 1);
    // Done, having read both, clears the row.
    let (st, done) = send(
        &g.h,
        g.w.rep_a,
        Method::POST,
        &format!("/api/sales/inbox/{anita}/done"),
        Some(json!({ "seen_at": g.h.clock.now().to_rfc3339() })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{done}");
    let cleared: BTreeSet<String> = done["cleared"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_string())
        .collect();
    assert_eq!(cleared, set(&["email", "whatsapp"]));
    assert!(inbox(&g.h, g.w.rep_a).await.0.is_empty());
    assert_eq!(inbox_count(&g.h, g.w.rep_a).await, 0);
}

/// Round 2, 24 Dec: the lead page's "Mark reply done" also cleared the missed-call flag its
/// banner never named. Done with `channels` clears only those; Undo puts them back.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn done_from_the_lead_page_clears_only_the_reply_it_names(pool: PgPool) {
    let (h, w) = setup(pool).await;
    h.clock.set(ist(TUE, 10, 0));
    let p = person_with(
        &h,
        &w,
        Some(w.rep_a),
        "Anita Rao",
        "CB",
        "needs_whatsapp_at = '2026-12-08 09:00+05:30', needs_call_at = '2026-12-08 09:30+05:30'",
    )
    .await;
    let flags = async || -> (bool, bool) {
        sqlx::query_as(
            "select needs_whatsapp_at is not null, needs_call_at is not null \
             from app.sales_people where id = $1",
        )
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
    };
    let (st, done) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/inbox/{p}/done"),
        Some(json!({ "seen_at": h.clock.now().to_rfc3339(), "channels": ["whatsapp"] })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{done}");
    assert_eq!(done["cleared"], json!(["whatsapp"]));
    assert_eq!(flags().await, (false, true), "the missed call stays");
    let (st, undone) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/inbox/undo",
        Some(json!({ "undo_token": done["undo_token"] })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{undone}");
    assert_eq!(undone["restored"], json!(["whatsapp"]));
    assert_eq!(flags().await, (true, true));
    // Without `channels` (the Inbox's Done): every channel, as before.
    let (_, done) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/inbox/{p}/done"),
        Some(json!({ "seen_at": h.clock.now().to_rfc3339() })),
    )
    .await;
    assert_eq!(done["cleared"], json!(["whatsapp", "call"]));
    assert_eq!(flags().await, (false, false));
}

// ---------------------------------------------------------------------------------------------
// E + A: a meeting booked from the wrap-up card
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn booking_a_meeting_from_the_wrap_up_sets_ms_once(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA_MAIL)).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    // Fri 11 Dec, 3:30 pm in Kolkata.
    let at = Utc.with_ymd_and_hms(2026, 12, 11, 10, 0, 0).unwrap();
    // On the card of an answered call: Book meeting, then Save.
    let res = g
        .req(
            Method::POST,
            "/api/sales/meetings",
            &s,
            None,
            Some(json!({ "person_id": anita, "at": at, "minutes": 30 })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let r = wrap_up(
        &g.h,
        g.w.rep_a,
        anita,
        json!({
            "source": "phone", "connected": true, "remark": "Demo booked",
            "status": { "code": "MS", "email": "client@example.test", "meeting_at": at },
        }),
    )
    .await;
    assert_eq!(r["tries"], 0);
    let (status, meeting_at): (String, Option<DateTime<Utc>>) =
        sqlx::query_as("select status, meeting_at from app.sales_people where id = $1")
            .bind(anita.as_uuid())
            .fetch_one(&g.h.db.admin)
            .await
            .unwrap();
    assert_eq!((status.as_str(), meeting_at), ("MS", Some(at)));
    let tl = entries(&g.h, anita).await;
    let kinds: Vec<(&str, &str)> = tl
        .iter()
        .map(|(k, s, _)| (k.as_str(), s.as_str()))
        .collect();
    assert_eq!(
        kinds.iter().filter(|(k, _)| *k == "status").count(),
        1,
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&("status", "New lead → Meeting scheduled")),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&("meeting", "Meeting booked: Fri 11 Dec, 15:30 IST")),
        "{kinds:?}"
    );
    assert!(
        kinds.contains(&("call", "Meeting scheduled. Demo booked")),
        "{kinds:?}"
    );
    // The lead's board and numbers count one meeting.
    let (_, b) = send(&g.h, g.w.lead, Method::GET, "/api/sales/board", None).await;
    assert_eq!(board_rep(&b, g.w.rep_a)["meetings_week"], 1, "{b}");
    let (_, n) = send(
        &g.h,
        g.w.lead,
        Method::GET,
        "/api/sales/numbers?by=rep&from=2026-12-01&to=2026-12-31",
        None,
    )
    .await;
    assert_eq!(numbers_row(&n, "Ravi Rep")["meetings"], 1, "{n}");
}

// ---------------------------------------------------------------------------------------------
// F + B: an import and the next morning's top-up
// ---------------------------------------------------------------------------------------------

/// A spreadsheet of `n` people, each at their own company, numbers from `first`.
fn sheet(tag: &str, first: u32, n: u32) -> Vec<u8> {
    let mut out = String::from("KDM Name,Contact No,Email Id,Company name\n");
    for i in 0..n {
        out.push_str(&format!(
            "{tag} Person {i},+91 98765 {:05},{tag}{i}@{tag}.example,{tag} Company {i}\n",
            first + i,
        ));
    }
    out.into_bytes()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_import_feeds_tomorrows_top_up_by_list_priority(pool: PgPool) {
    let l = super::imports::setup(pool).await;
    // Two lists come in today; the later one is made the first in priority.
    let v = l
        .import("first.csv", sheet("alpha", 10_000, 6), "First", false)
        .await;
    assert_eq!(v["list_name"], "First", "{v}");
    let v = l
        .import("second.csv", sheet("beta", 20_000, 6), "Second", false)
        .await;
    assert_eq!(v["list_name"], "Second", "{v}");
    assert_eq!(
        l.count("select count(*) from app.sales_people where owner_id is null")
            .await,
        12
    );
    let (_, lists) = l.get("/api/sales/lists", &l.lead).await;
    let id_of = |name: &str| {
        lists["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["name"] == name)
            .unwrap_or_else(|| panic!("{name}: {lists}"))["id"]
            .clone()
    };
    let (st, v) = l
        .call(
            Method::PUT,
            "/api/sales/lists/order",
            &l.lead,
            Some(json!({ "ids": [id_of("Second"), id_of("First")] })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    // Each rep's day: three people.
    for rep in [l.w.rep_a, l.w.rep_b] {
        let (st, v) = l
            .call(
                Method::PUT,
                &format!("/api/sales/reps/{rep}/day"),
                &l.lead,
                Some(json!({ "day": {
                    "target": 3, "working_days": [1, 2, 3, 4, 5], "time_zone": "Asia/Kolkata"
                } })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{v}");
    }
    // Tomorrow morning (Wed 2 Dec, after 06:00 in India) the top-up runs.
    l.h.clock.set(ist((2026, 12, 2), 6, 5));
    run_jobs(&l.h).await;
    let owned = async |rep: UserId, list: &str| -> i64 {
        sqlx::query_scalar(
            "select count(*) from app.sales_people p join app.sales_lists l on l.id = p.list_id \
             where p.owner_id is not distinct from $1 and l.name = $2",
        )
        .bind(rep.as_uuid())
        .bind(list)
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap()
    };
    for rep in [l.w.rep_a, l.w.rep_b] {
        assert_eq!(owned(rep, "Second").await, 3, "{rep}");
        assert_eq!(owned(rep, "First").await, 0, "{rep}");
    }
    let nobody: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_people p join app.sales_lists l on l.id = p.list_id \
         where p.owner_id is null and l.name = 'First'",
    )
    .fetch_one(&l.h.db.admin)
    .await
    .unwrap();
    assert_eq!(nobody, 6, "the lower list waits");
    let (_, today) = send(&l.h, l.w.rep_a, Method::GET, "/api/sales/today", None).await;
    assert_eq!(totals(&today), [0, 0, 0, 0, 3], "{today}");
    assert!(
        names(&today, "fresh")
            .iter()
            .all(|n| n.to_lowercase().contains("beta")),
        "{today}"
    );
}

// ---------------------------------------------------------------------------------------------
// C + A + H, H + A, D + H: the lead's views
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_board_reflects_calls_from_browser_and_phone(pool: PgPool) {
    let t = calling(pool).await;
    // A browser call to Anita, answered and wrapped up.
    let id = t.start().await;
    t.ends(id, completed(40)).await;
    wrap_up(
        &t.h,
        t.w.rep_a,
        t.anita,
        json!({
            "call_id": id, "source": "browser", "connected": true,
            "status": { "code": "CB", "follow_up_on": "2026-12-03" },
        }),
    )
    .await;
    // A call from the rep's own phone to Rohan, not answered.
    t.h.clock.set(t.now() + Duration::minutes(2));
    let rohan = person_of(
        &t.h,
        &t.w,
        t.w.rep_a,
        "Lumen",
        "Rohan Shah",
        "UNKNOWN",
        "+919876501299",
    )
    .await;
    wrap_up(
        &t.h,
        t.w.rep_a,
        rohan,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    // Anita calls back and rep A answers in the browser: not a dial.
    t.h.clock.set(t.now() + Duration::minutes(2));
    route(&t, "CallSid=in-1&CallFrom=09876501234").await;
    route(
        &t,
        "CallSid=in-1&CallFrom=09876501234&DialCallStatus=completed&DialCallSid=leg-1",
    )
    .await;
    incoming_over(&t, "in-1", completed(20)).await;

    let (st, b) = send(&t.h, t.w.lead, Method::GET, "/api/sales/board", None).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let a = board_rep(&b, t.w.rep_a);
    assert_eq!(a["dials_today"], 2, "{a}");
    assert_eq!(a["called_today"], 2, "{a}");
    assert_eq!(a["pickup_rate_3d"], 0.5, "{a}");
    assert_eq!(board_rep(&b, t.w.rep_b)["dials_today"], 0);
    let (_, today) = send(&t.h, t.w.rep_a, Method::GET, "/api/sales/today", None).await;
    assert_eq!(today["called_today"], 2, "{today}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn onboarding_after_a_meeting_counts_in_the_numbers(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        ANITA_PHONE,
    )
    .await;
    // Tue 1 Dec: the call books a meeting for Thursday.
    wrap_up(
        &h,
        w.rep_a,
        p,
        json!({
            "source": "phone", "connected": true, "remark": "Demo on Thursday",
            "status": { "code": "MS", "email": "client@example.test", "meeting_at": "2026-12-03T05:00:00Z" },
        }),
    )
    .await;
    // Thu 3 Dec: the meeting went well.
    h.clock.set(ist((2026, 12, 3), 11, 0));
    wrap_up(
        &h,
        w.rep_a,
        p,
        json!({
            "source": "phone", "connected": true, "remark": "Wants a launch film",
            "status": { "code": "DC" },
        }),
    )
    .await;
    // Fri 4 Dec: onboarded.
    h.clock.set(ist((2026, 12, 4), 12, 0));
    let company: Uuid = sqlx::query_scalar("select company_id from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/onboard",
        Some(
            json!({ "company_id": company, "project_name": "Launch film",
                     "contact_person_ids": [p] }),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");

    let (st, n) = send(
        &h,
        w.lead,
        Method::GET,
        "/api/sales/numbers?by=rep&from=2026-12-01&to=2026-12-31",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{n}");
    let r = numbers_row(&n, "Ravi Rep");
    let got: Vec<i64> = [
        "dials",
        "pickups",
        "meetings",
        "discovery_done",
        "onboarded",
    ]
    .iter()
    .map(|k| r[*k].as_i64().unwrap())
    .collect();
    assert_eq!(got, [2, 2, 1, 1, 1], "{r}");
    // The rep's own numbers say the same.
    let (_, mine) = send(
        &h,
        w.rep_a,
        Method::GET,
        "/api/sales/numbers?from=2026-12-01&to=2026-12-31",
        None,
    )
    .await;
    let t = &mine["totals"];
    let got: Vec<i64> = ["meetings", "discovery_done", "onboarded"]
        .iter()
        .map(|k| t[*k].as_i64().unwrap())
        .collect();
    assert_eq!(got, [1, 1, 1], "{mine}");
}

/// The board's week (from Monday 30 Nov) holds a meeting set on the wrap-up card, with no
/// calendar booking.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_set_on_the_wrap_up_card_counts_on_the_board(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        ANITA_PHONE,
    )
    .await;
    wrap_up(
        &h,
        w.rep_a,
        p,
        json!({
            "source": "phone", "connected": true,
            "status": { "code": "MS", "email": "client@example.test", "meeting_at": "2026-12-03T05:00:00Z" },
        }),
    )
    .await;
    let (_, b) = send(&h, w.lead, Method::GET, "/api/sales/board", None).await;
    assert_eq!(board_rep(&b, w.rep_a)["meetings_week"], 1, "{b}");
    // Saving MS again on the next call's card is not a second meeting.
    h.clock.set(h.clock.now() + Duration::hours(1));
    wrap_up(
        &h,
        w.rep_a,
        p,
        json!({
            "source": "phone", "connected": true, "remark": "Confirmed",
            "status": { "code": "MS", "email": "client@example.test", "meeting_at": "2026-12-03T05:00:00Z" },
        }),
    )
    .await;
    let (_, b) = send(&h, w.lead, Method::GET, "/api/sales/board", None).await;
    assert_eq!(board_rep(&b, w.rep_a)["meetings_week"], 1, "{b}");
    let (_, n) = send(
        &h,
        w.lead,
        Method::GET,
        "/api/sales/numbers?by=rep&from=2026-12-01&to=2026-12-31",
        None,
    )
    .await;
    assert_eq!(numbers_row(&n, "Ravi Rep")["meetings"], 1, "{n}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_number_health_written_by_whatsapp_shows_on_the_board(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let rating_alerts = async || -> Vec<Value> {
        let (st, b) = send(&h, w.lead, Method::GET, "/api/sales/board", None).await;
        assert_eq!(st, StatusCode::OK, "{b}");
        b["alerts"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["kind"] == "number_rating_dropped")
            .cloned()
            .collect()
    };
    assert!(rating_alerts().await.is_empty());
    // Meta rates the number red; the daily check runs.
    h.wa.set_rating(Some("RED"));
    run_jobs(&h).await;
    assert_eq!(
        rating_alerts().await,
        [json!({ "kind": "number_rating_dropped", "rating": "RED" })]
    );
    // A day later it is green again.
    h.wa.set_rating(Some("GREEN"));
    h.clock.set(h.clock.now() + Duration::days(1));
    run_jobs(&h).await;
    assert!(rating_alerts().await.is_empty());
}

// ---------------------------------------------------------------------------------------------
// B + C + D: cover
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_covering_rep_can_call_and_message_a_covered_person_and_not_others(pool: PgPool) {
    let t = calling(pool).await;
    let (h, w) = (&t.h, &t.w);
    // Rep A's Karan is due today; Anita (also rep A's) is not.
    let (karan, karan_phone) = {
        let mut c = h.db.admin.acquire().await.unwrap();
        let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Nord Home")
            .await
            .unwrap();
        let p = fx::person(&mut c, co, "Karan Mehta", "CB", Some("+919876501240"))
            .await
            .unwrap();
        sqlx::query("update app.sales_people set follow_up_on = '2026-12-01' where id = $1")
            .bind(p.as_uuid())
            .execute(&mut *c)
            .await
            .unwrap();
        softphone(&mut c, w, w.rep_b, "rina@xperie.nz", true).await;
        (p, phone_of(&mut c, p).await)
    };
    assert_eq!(t.ready(&t.rep_b).await.0, StatusCode::OK);
    let (st, b) = send(
        h,
        w.lead,
        Method::POST,
        "/api/sales/cover",
        Some(json!({ "covered_rep": w.rep_a, "covering_rep": w.rep_b,
                     "from_on": "2026-12-01", "to_on": "2026-12-02" })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");

    let call = async |person: SalesPersonId, phone: Uuid| {
        send(
            h,
            w.rep_b,
            Method::POST,
            "/api/sales/calls",
            Some(json!({ "person_id": person, "phone_id": phone })),
        )
        .await
    };
    let message = async |person: SalesPersonId| {
        send(
            h,
            w.rep_b,
            Method::POST,
            &format!("/api/sales/whatsapp/{person}/send"),
            Some(json!({ "template": "intro" })),
        )
        .await
    };
    let thread = async |person: SalesPersonId| {
        send(
            h,
            w.rep_b,
            Method::GET,
            &format!("/api/sales/whatsapp/{person}"),
            None,
        )
        .await
        .0
    };
    // Not a person outside the cover: nothing exists for rep B.
    assert_eq!(call(t.anita, t.anita_phone).await.0, StatusCode::NOT_FOUND);
    assert_eq!(message(t.anita).await.0, StatusCode::NOT_FOUND);
    assert_eq!(thread(t.anita).await, StatusCode::NOT_FOUND);
    // The covered person: rep B calls and messages them.
    let (st, b) = call(karan, karan_phone).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let (st, b) = message(karan).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(thread(karan).await, StatusCode::OK);
    let sent = h.wa.named_templates();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "+919876501240");
    assert!(h.wa.named_templates().iter().all(|s| s.0 != ANITA_PHONE));
    // After the cover, Karan is rep A's alone again.
    h.clock.set(ist((2026, 12, 3), 10, 0));
    run_jobs(h).await;
    assert_eq!(message(karan).await.0, StatusCode::NOT_FOUND);
    assert_eq!(thread(karan).await, StatusCode::NOT_FOUND);
    assert_eq!(call(karan, karan_phone).await.0, StatusCode::NOT_FOUND);
    assert_eq!(h.wa.named_templates().len(), 1);
}
