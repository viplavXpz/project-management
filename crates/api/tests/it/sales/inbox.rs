//! Sales CRM lane D: the Inbox (list, count, Done and Undo, Claim).

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use chrono::{DateTime, Duration, Utc};
use db::sales::testing::{self as fx, SalesWorld};
use domain::clock::Clock;
use domain::sales::ids::SalesPersonId;
use hmac::{Hmac, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use sqlx::PgPool;

use crate::common::*;

const SECRET: &str = "meta-app-secret";

struct W {
    h: Harness,
    w: SalesWorld,
}

async fn world(pool: PgPool) -> W {
    let h = harness_with(pool, |c| c.whatsapp_app_secret = SECRET.into()).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    drop(c);
    W { h, w }
}

/// A person owned by `owner` (`None`: unassigned) with a main phone.
async fn person(
    h: &Harness,
    w: &SalesWorld,
    owner: Option<domain::ids::UserId>,
    name: &str,
    phone: &str,
) -> SalesPersonId {
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::person_alone(&mut c, w.studio, owner, name, "UNKNOWN", Some(phone))
        .await
        .unwrap()
}

/// An unassigned unknown caller (as a missed call makes one), with a main phone.
async fn caller_row(h: &Harness, w: &SalesWorld, phone: &str) -> SalesPersonId {
    let p = person(h, w, None, "Unknown caller", phone).await;
    sqlx::query("update app.sales_people set unknown_caller = true where id = $1")
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    p
}

/// Mark a channel as waiting from `first` to `last`.
async fn flag(
    h: &Harness,
    p: SalesPersonId,
    channel: &str,
    first: DateTime<Utc>,
    last: DateTime<Utc>,
    preview: &str,
) {
    sqlx::query(&format!(
        "update app.sales_people set needs_{channel}_at = $2, needs_{channel}_last_at = $3, needs_preview = $4 where id = $1"
    ))
    .bind(p.as_uuid())
    .bind(first)
    .bind(last)
    .bind(preview)
    .execute(&h.db.admin)
    .await
    .unwrap();
}

async fn get(h: &Harness, session: &str, uri: &str) -> (StatusCode, Value) {
    let res = h.call(Method::GET, uri, Some(session), None).await;
    (res.status(), body_json(res).await)
}

async fn post(h: &Harness, session: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let res = h.call(Method::POST, uri, Some(session), body).await;
    (res.status(), body_json(res).await)
}

fn ids(page: &Value) -> Vec<String> {
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["person_id"].as_str().unwrap().to_string())
        .collect()
}

fn minutes_ago(h: &Harness, m: i64) -> DateTime<Utc> {
    h.clock.now() - Duration::minutes(m)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn rows_are_oldest_first_and_carry_every_waiting_channel(pool: PgPool) {
    let W { h, w } = world(pool).await;
    let a = person(&h, &w, Some(w.rep_a), "Anita", "+919876500001").await;
    let b = person(&h, &w, Some(w.rep_a), "Bhaskar", "+919876500002").await;
    let c = person(&h, &w, Some(w.rep_a), "Chitra", "+919876500003").await;
    flag(
        &h,
        b,
        "whatsapp",
        minutes_ago(&h, 50),
        minutes_ago(&h, 40),
        "b says hi",
    )
    .await;
    flag(
        &h,
        a,
        "email",
        minutes_ago(&h, 30),
        minutes_ago(&h, 30),
        "a emails",
    )
    .await;
    flag(
        &h,
        a,
        "whatsapp",
        minutes_ago(&h, 20),
        minutes_ago(&h, 10),
        "a wa",
    )
    .await;
    flag(
        &h,
        c,
        "call",
        minutes_ago(&h, 5),
        minutes_ago(&h, 5),
        "missed call",
    )
    .await;
    let s = h.session_for(w.rep_a).await;
    let (st, page) = get(&h, &s, "/api/sales/inbox").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ids(&page), [b.to_string(), a.to_string(), c.to_string()]);
    let a_row = &page["items"][1];
    let channels: Vec<&str> = a_row["channels"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["channel"].as_str().unwrap())
        .collect();
    assert_eq!(channels, ["whatsapp", "email"]);
    assert_eq!(a_row["name"], "Anita");
    assert_eq!(a_row["unassigned"], false);
    assert!(a_row["waiting_since"].is_string());
    // One channel only, ordered by that channel's wait.
    let (_, wa) = get(&h, &s, "/api/sales/inbox?channel=whatsapp").await;
    assert_eq!(ids(&wa), [b.to_string(), a.to_string()]);
    let (_, calls) = get(&h, &s, "/api/sales/inbox?channel=call").await;
    assert_eq!(ids(&calls), [c.to_string()]);
    // Paging: one at a time, by cursor.
    let (_, p1) = get(&h, &s, "/api/sales/inbox?limit=1").await;
    assert_eq!(ids(&p1), [b.to_string()]);
    let cursor = p1["next_cursor"].as_str().unwrap();
    let (_, p2) = get(&h, &s, &format!("/api/sales/inbox?limit=2&cursor={cursor}")).await;
    assert_eq!(ids(&p2), [a.to_string(), c.to_string()]);
    assert!(p2["next_cursor"].is_null());
    // Bad input.
    assert_eq!(
        get(&h, &s, "/api/sales/inbox?channel=fax").await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get(&h, &s, "/api/sales/inbox?cursor=junk").await.0,
        StatusCode::BAD_REQUEST
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_sees_mine_and_unassigned_only(pool: PgPool) {
    let W { h, w } = world(pool).await;
    let mine = person(&h, &w, Some(w.rep_a), "Mine", "+919876500001").await;
    let theirs = person(&h, &w, Some(w.rep_b), "Theirs", "+919876500002").await;
    let nobody = caller_row(&h, &w, "+919876500003").await;
    for (p, t) in [(mine, 30), (theirs, 20), (nobody, 10)] {
        flag(
            &h,
            p,
            "whatsapp",
            minutes_ago(&h, t),
            minutes_ago(&h, t),
            "hi",
        )
        .await;
    }
    let rep = h.session_for(w.rep_a).await;
    let (_, usual) = get(&h, &rep, "/api/sales/inbox").await;
    assert_eq!(ids(&usual), [mine.to_string(), nobody.to_string()]);
    let (_, only_mine) = get(&h, &rep, "/api/sales/inbox?filter=mine").await;
    assert_eq!(ids(&only_mine), [mine.to_string()]);
    let (_, only_free) = get(&h, &rep, "/api/sales/inbox?filter=unassigned").await;
    assert_eq!(ids(&only_free), [nobody.to_string()]);
    assert_eq!(
        get(&h, &rep, "/api/sales/inbox?filter=all").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&h, &rep, "/api/sales/inbox?filter=other").await.0,
        StatusCode::BAD_REQUEST
    );
    // The sales lead sees every row.
    let lead = h.session_for(w.lead).await;
    let (st, all) = get(&h, &lead, "/api/sales/inbox?filter=all").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(ids(&all).len(), 3);
    // Someone with no sales access never learns the Inbox exists.
    let artist = h.session_for(w.artist).await;
    assert_eq!(
        get(&h, &artist, "/api/sales/inbox").await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&h, &artist, "/api/sales/inbox/count").await.0,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn count_ignores_the_channel_filter(pool: PgPool) {
    let W { h, w } = world(pool).await;
    let a = person(&h, &w, Some(w.rep_a), "Anita", "+919876500001").await;
    let b = person(&h, &w, Some(w.rep_a), "Bhaskar", "+919876500002").await;
    let other = person(&h, &w, Some(w.rep_b), "Other", "+919876500003").await;
    flag(
        &h,
        a,
        "whatsapp",
        minutes_ago(&h, 9),
        minutes_ago(&h, 9),
        "x",
    )
    .await;
    flag(&h, b, "email", minutes_ago(&h, 8), minutes_ago(&h, 8), "y").await;
    flag(
        &h,
        other,
        "email",
        minutes_ago(&h, 7),
        minutes_ago(&h, 7),
        "z",
    )
    .await;
    let s = h.session_for(w.rep_a).await;
    let (_, only_email) = get(&h, &s, "/api/sales/inbox?channel=email").await;
    assert_eq!(ids(&only_email).len(), 1);
    let (st, n) = get(&h, &s, "/api/sales/inbox/count?channel=email").await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        n["count"], 2,
        "both of this rep's rows, not the email ones only"
    );
    let lead = h.session_for(w.lead).await;
    assert_eq!(
        get(&h, &lead, "/api/sales/inbox/count?filter=all").await.1["count"],
        3
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn done_clears_and_undo_restores(pool: PgPool) {
    let W { h, w } = world(pool).await;
    let a = person(&h, &w, Some(w.rep_a), "Anita", "+919876500001").await;
    flag(
        &h,
        a,
        "whatsapp",
        minutes_ago(&h, 20),
        minutes_ago(&h, 10),
        "hello",
    )
    .await;
    flag(
        &h,
        a,
        "email",
        minutes_ago(&h, 15),
        minutes_ago(&h, 15),
        "hello",
    )
    .await;
    let s = h.session_for(w.rep_a).await;
    let done_uri = format!("/api/sales/inbox/{a}/done");
    let seen = h.clock.now().to_rfc3339();
    let (st, done) = post(&h, &s, &done_uri, Some(json!({"seen_at": seen}))).await;
    assert_eq!(st, StatusCode::OK, "{done}");
    let mut cleared: Vec<&str> = done["cleared"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    cleared.sort();
    assert_eq!(cleared, ["email", "whatsapp"]);
    let token = done["undo_token"].as_str().unwrap().to_string();
    let (_, page) = get(&h, &s, "/api/sales/inbox").await;
    assert!(ids(&page).is_empty());
    assert_eq!(get(&h, &s, "/api/sales/inbox/count").await.1["count"], 0);

    // Undo within 8 seconds puts both back, with their old waits.
    h.clock.set(h.clock.now() + Duration::seconds(5));
    let (st, undo) = post(
        &h,
        &s,
        "/api/sales/inbox/undo",
        Some(json!({"undo_token": token})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{undo}");
    assert_eq!(undo["restored"].as_array().unwrap().len(), 2);
    let (_, page) = get(&h, &s, "/api/sales/inbox").await;
    assert_eq!(ids(&page), [a.to_string()]);
    assert_eq!(page["items"][0]["preview"], "hello");
    // A token works once.
    let (st, again) = post(
        &h,
        &s,
        "/api/sales/inbox/undo",
        Some(json!({"undo_token": token})),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(again["code"], "undo_expired");

    // Done again, and wait out the 8 seconds.
    let seen = h.clock.now().to_rfc3339();
    let (_, done) = post(&h, &s, &done_uri, Some(json!({"seen_at": seen}))).await;
    let token = done["undo_token"].as_str().unwrap().to_string();
    h.clock.set(h.clock.now() + Duration::seconds(9));
    let (st, late) = post(
        &h,
        &s,
        "/api/sales/inbox/undo",
        Some(json!({"undo_token": token})),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(late["code"], "undo_expired");
    // Done with nothing waiting clears nothing and offers no Undo.
    let (_, done2) = post(&h, &s, &done_uri, Some(json!({"seen_at": seen}))).await;
    assert!(done2["undo_token"].is_null());
    // Another rep's person is not theirs to mark.
    let other = h.session_for(w.rep_b).await;
    let (st, _) = post(&h, &other, &done_uri, Some(json!({"seen_at": seen}))).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn done_does_not_clear_a_newer_reply(pool: PgPool) {
    let W { h, w } = world(pool).await;
    let a = person(&h, &w, Some(w.rep_a), "Anita", "+919876500001").await;
    // She wrote 20 minutes ago and again 2 minutes ago; the rep had read up to 10 minutes ago.
    flag(
        &h,
        a,
        "whatsapp",
        minutes_ago(&h, 20),
        minutes_ago(&h, 2),
        "latest",
    )
    .await;
    let s = h.session_for(w.rep_a).await;
    let uri = format!("/api/sales/inbox/{a}/done");
    let seen = minutes_ago(&h, 10).to_rfc3339();
    let (st, done) = post(&h, &s, &uri, Some(json!({"seen_at": seen}))).await;
    assert_eq!(st, StatusCode::OK);
    assert!(done["cleared"].as_array().unwrap().is_empty());
    assert!(done["undo_token"].is_null());
    let (_, page) = get(&h, &s, "/api/sales/inbox").await;
    assert_eq!(ids(&page), [a.to_string()], "the row stays");
    // Having read everything, Done clears it.
    let seen = h.clock.now().to_rfc3339();
    let (_, done) = post(&h, &s, &uri, Some(json!({"seen_at": seen}))).await;
    assert_eq!(done["cleared"], json!(["whatsapp"]));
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

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_after_a_new_reply_restores_nothing_twice(pool: PgPool) {
    let W { h, w } = world(pool).await;
    let a = person(&h, &w, Some(w.rep_a), "Anita", "+919876501234").await;
    let hook = |id: &str, text: &str| {
        let body = json!({"entry": [{"changes": [{"value": {"messages": [
            {"from": "919876501234", "id": id, "type": "text", "text": {"body": text}}]}}]}]})
        .to_string()
        .into_bytes();
        Request::post("/api/hooks/whatsapp")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-hub-signature-256", signature(&body))
            .body(Body::from(body))
            .unwrap()
    };
    // Her first message arrives, the rep presses Done.
    assert_eq!(
        h.send(hook("wamid.1", "first")).await.status(),
        StatusCode::OK
    );
    let s = h.session_for(w.rep_a).await;
    h.clock.set(h.clock.now() + Duration::seconds(1));
    let seen = h.clock.now().to_rfc3339();
    let (_, done) = post(
        &h,
        &s,
        &format!("/api/sales/inbox/{a}/done"),
        Some(json!({"seen_at": seen})),
    )
    .await;
    let token = done["undo_token"].as_str().unwrap().to_string();
    // A second message arrives before Undo.
    h.clock.set(h.clock.now() + Duration::seconds(2));
    assert_eq!(
        h.send(hook("wamid.2", "second")).await.status(),
        StatusCode::OK
    );
    let (st, undo) = post(
        &h,
        &s,
        "/api/sales/inbox/undo",
        Some(json!({"undo_token": token})),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{undo}");
    assert!(
        undo["restored"].as_array().unwrap().is_empty(),
        "nothing old comes back over the new reply"
    );
    // The row waits on the new message only.
    let (_, page) = get(&h, &s, "/api/sales/inbox").await;
    assert_eq!(page["items"][0]["preview"], "second", "{page}");
    // And the token is spent.
    let (st, again) = post(
        &h,
        &s,
        "/api/sales/inbox/undo",
        Some(json!({"undo_token": token})),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(again["code"], "undo_expired");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_claims_at_once_one_wins(pool: PgPool) {
    let W { h, w } = world(pool).await;
    let caller = caller_row(&h, &w, "+919876500009").await;
    flag(
        &h,
        caller,
        "call",
        minutes_ago(&h, 3),
        minutes_ago(&h, 3),
        "missed call",
    )
    .await;
    let a = h.session_for(w.rep_a).await;
    let b = h.session_for(w.rep_b).await;
    let uri = format!("/api/sales/inbox/{caller}/claim");
    let (ra, rb) = tokio::join!(
        h.call(Method::POST, &uri, Some(&a), None),
        h.call(Method::POST, &uri, Some(&b), None)
    );
    let (sa, sb) = (ra.status(), rb.status());
    let (ja, jb) = (body_json(ra).await, body_json(rb).await);
    let mut got = [sa, sb];
    got.sort();
    assert_eq!(got, [StatusCode::OK, StatusCode::CONFLICT], "{ja} {jb}");
    let loser = if sa == StatusCode::CONFLICT { &ja } else { &jb };
    assert_eq!(loser["code"], "already_claimed");
    let owner: Option<uuid::Uuid> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
            .bind(caller.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let winner = if sa == StatusCode::OK {
        w.rep_a
    } else {
        w.rep_b
    };
    assert_eq!(owner, Some(winner.as_uuid()));
    // The winner pressing it again is told it is theirs; the owner change is on the timeline
    // and in the audit trail once.
    let ws = if sa == StatusCode::OK { &a } else { &b };
    assert_eq!(post(&h, ws, &uri, None).await.0, StatusCode::OK);
    let n = |sql: &'static str| {
        let db = h.db.admin.clone();
        async move {
            sqlx::query_scalar::<_, i64>(sql)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    assert_eq!(
        n("select count(*) from app.sales_timeline where kind = 'owner'").await,
        1
    );
    assert_eq!(
        n("select count(*) from app.audit_events where action = 'sales.owner_changed'").await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sending_to_an_unassigned_row_needs_a_claim(pool: PgPool) {
    let W { h, w } = world(pool).await;
    let caller = caller_row(&h, &w, "+919876500009").await;
    let quiet = caller_row(&h, &w, "+919876500010").await;
    flag(
        &h,
        caller,
        "whatsapp",
        minutes_ago(&h, 3),
        minutes_ago(&h, 3),
        "hello?",
    )
    .await;
    sqlx::query(
        "insert into app.sales_wa_messages (studio_id, person_id, direction, body, status, at, wa_message_id) \
         select studio_id, id, 'in', 'hello?', 'delivered', $2, 'wamid.x' from app.sales_people where id = $1",
    )
    .bind(caller.as_uuid())
    .bind(minutes_ago(&h, 3))
    .execute(&h.db.admin)
    .await
    .unwrap();
    let s = h.session_for(w.rep_a).await;
    let send = format!("/api/sales/whatsapp/{caller}/send");
    let (st, out) = post(&h, &s, &send, Some(json!({"text": "hi"}))).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(out["code"], "claim_first");
    let (st, out) = get(&h, &s, &format!("/api/sales/whatsapp/{caller}")).await;
    assert_eq!(
        (st, out["code"].as_str()),
        (StatusCode::CONFLICT, Some("claim_first"))
    );
    let done = format!("/api/sales/inbox/{caller}/done");
    let (st, out) = post(
        &h,
        &s,
        &done,
        Some(json!({"seen_at": h.clock.now().to_rfc3339()})),
    )
    .await;
    assert_eq!(
        (st, out["code"].as_str()),
        (StatusCode::CONFLICT, Some("claim_first"))
    );
    assert!(h.wa.texts().is_empty());
    // An unassigned person nobody is waiting on is simply not there.
    assert_eq!(
        post(&h, &s, &format!("/api/sales/inbox/{quiet}/claim"), None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get(&h, &s, &format!("/api/sales/whatsapp/{quiet}")).await.0,
        StatusCode::NOT_FOUND
    );
    // The other rep presses Claim a moment later: someone else has it.
    let other = h.session_for(w.rep_b).await;
    assert_eq!(
        post(&h, &s, &format!("/api/sales/inbox/{caller}/claim"), None)
            .await
            .0,
        StatusCode::OK
    );
    let (st, out) = post(
        &h,
        &other,
        &format!("/api/sales/inbox/{caller}/claim"),
        None,
    )
    .await;
    assert_eq!(
        (st, out["code"].as_str()),
        (StatusCode::CONFLICT, Some("already_claimed"))
    );
    // After the claim the rep can write; the other rep gets a plain 404 on that thread.
    let (st, _) = post(&h, &s, &send, Some(json!({"text": "hi"}))).await;
    assert_eq!(st, StatusCode::CREATED);
    assert_eq!(
        get(&h, &other, &format!("/api/sales/whatsapp/{caller}"))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    // Once the reply cleared the row, a late Claim by the other rep is not an Inbox row at all.
    assert_eq!(
        post(
            &h,
            &other,
            &format!("/api/sales/inbox/{caller}/claim"),
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_claim_takes_the_whole_company(pool: PgPool) {
    let W { h, w } = world(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, None, "Brightleaf")
        .await
        .unwrap();
    let anita = fx::person(&mut c, co, "Anita", "UNKNOWN", Some("+919876500001"))
        .await
        .unwrap();
    let ben = fx::person(&mut c, co, "Ben", "UNKNOWN", Some("+919876500002"))
        .await
        .unwrap();
    drop(c);
    // Anita rang as an unknown number; the lead has since put her at her company.
    sqlx::query("update app.sales_people set unknown_caller = true where id = $1")
        .bind(anita.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    flag(
        &h,
        anita,
        "email",
        minutes_ago(&h, 3),
        minutes_ago(&h, 3),
        "mail",
    )
    .await;
    let s = h.session_for(w.rep_a).await;
    assert_eq!(
        post(&h, &s, &format!("/api/sales/inbox/{anita}/claim"), None)
            .await
            .0,
        StatusCode::OK
    );
    let owners: Vec<Option<uuid::Uuid>> =
        sqlx::query_scalar("select owner_id from app.sales_people where id in ($1, $2)")
            .bind(anita.as_uuid())
            .bind(ben.as_uuid())
            .fetch_all(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(owners, [Some(w.rep_a.as_uuid()), Some(w.rep_a.as_uuid())]);
    let company_owner: Option<uuid::Uuid> =
        sqlx::query_scalar("select owner_id from app.sales_companies where id = $1")
            .bind(co.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(company_owner, Some(w.rep_a.as_uuid()));
}

/// An unknown caller's lead, made as a missed call makes it (system context).
async fn unknown_caller(h: &Harness, w: &SalesWorld, phone: &str) -> SalesPersonId {
    let studio = w.studio;
    let now = h.clock.now();
    db::sales::with_system(&h.db.app, studio, async |c| {
        db::sales::calling::inbound::unknown_caller(c, studio, phone, Some("IN"), None, now).await
    })
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_pool_lead_who_replies_is_not_in_a_reps_inbox(pool: PgPool) {
    let W { h, w } = world(pool).await;
    // An imported lead nobody was given yet replies; an unknown number rings and is missed.
    let pool_lead = person(&h, &w, None, "Pooja Pool", "+919876500005").await;
    let caller = unknown_caller(&h, &w, "+919876500006").await;
    flag(
        &h,
        pool_lead,
        "whatsapp",
        minutes_ago(&h, 9),
        minutes_ago(&h, 9),
        "interested",
    )
    .await;
    flag(
        &h,
        caller,
        "call",
        minutes_ago(&h, 8),
        minutes_ago(&h, 8),
        "Missed call",
    )
    .await;
    let rep = h.session_for(w.rep_a).await;
    for uri in ["/api/sales/inbox", "/api/sales/inbox?filter=unassigned"] {
        let (st, page) = get(&h, &rep, uri).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(ids(&page), [caller.to_string()], "{uri}");
    }
    let (_, n) = get(&h, &rep, "/api/sales/inbox/count").await;
    assert_eq!(n["count"], 1);
    let (_, n) = get(&h, &rep, "/api/sales/inbox/count?filter=unassigned").await;
    assert_eq!(n["count"], 1);
    // The sales lead sees both, in every view that holds unassigned rows.
    let lead = h.session_for(w.lead).await;
    for uri in [
        "/api/sales/inbox",
        "/api/sales/inbox?filter=unassigned",
        "/api/sales/inbox?filter=all",
    ] {
        let (_, page) = get(&h, &lead, uri).await;
        assert_eq!(
            ids(&page),
            [pool_lead.to_string(), caller.to_string()],
            "{uri}"
        );
    }
    let (_, n) = get(&h, &lead, "/api/sales/inbox/count").await;
    assert_eq!(n["count"], 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_cannot_claim_a_pool_lead(pool: PgPool) {
    let W { h, w } = world(pool).await;
    let pool_lead = person(&h, &w, None, "Pooja Pool", "+919876500005").await;
    let caller = unknown_caller(&h, &w, "+919876500006").await;
    for p in [pool_lead, caller] {
        flag(
            &h,
            p,
            "whatsapp",
            minutes_ago(&h, 9),
            minutes_ago(&h, 9),
            "hi",
        )
        .await;
    }
    let rep = h.session_for(w.rep_a).await;
    let (st, _) = post(
        &h,
        &rep,
        &format!("/api/sales/inbox/{pool_lead}/claim"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // Nor does sending or Done tell a rep the pool lead exists.
    let (st, _) = post(
        &h,
        &rep,
        &format!("/api/sales/inbox/{pool_lead}/done"),
        Some(json!({ "seen_at": h.clock.now() })),
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let owner: Option<uuid::Uuid> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
            .bind(pool_lead.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(owner, None);
    // An unknown caller is the rep's to claim.
    let (st, b) = post(&h, &rep, &format!("/api/sales/inbox/{caller}/claim"), None).await;
    assert_eq!(st, StatusCode::OK, "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_inbox_row_names_its_owner_and_an_unassigned_one_has_none(pool: PgPool) {
    // Screen review 09: "Asha's" or "Unassigned" on the row.
    let W { h, w } = world(pool).await;
    let mine = person(&h, &w, Some(w.rep_a), "Anita", "+919876500001").await;
    let free = person(&h, &w, None, "Bhaskar", "+919876500002").await;
    for p in [mine, free] {
        flag(
            &h,
            p,
            "whatsapp",
            minutes_ago(&h, 30),
            minutes_ago(&h, 30),
            "hi",
        )
        .await;
    }
    // The sales lead sees every row (a rep sees an unassigned row only for an unknown caller).
    let s = h.session_for(w.lead).await;
    let (st, page) = get(&h, &s, "/api/sales/inbox?filter=all").await;
    assert_eq!(st, StatusCode::OK, "{page}");
    let row = |id: SalesPersonId| {
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["person_id"] == id.to_string())
            .unwrap()
            .clone()
    };
    assert_eq!(row(mine)["owner_name"], "Ravi Rep");
    assert!(row(free)["owner_name"].is_null() && row(free)["unassigned"] == true);
}
