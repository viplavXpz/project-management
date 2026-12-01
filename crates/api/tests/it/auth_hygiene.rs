//! Plan 8 H6, the README launch blockers: every code request counts toward the send limits
//! (malformed ones included) and stores nothing over them; IPv6 clients are limited per /64;
//! a daily ceiling of wrong codes per identifier, with the same answer for unknown identifiers.

use std::time::Duration;

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use chrono::Duration as Span;
use domain::clock::Clock;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

struct Requested {
    status: StatusCode,
    challenge: Value,
    bind: Option<String>,
}

async fn request(h: &Harness, identifier: &str, ip: &str) -> Requested {
    request_bound(h, identifier, ip, None).await
}

async fn request_bound(h: &Harness, identifier: &str, ip: &str, bind: Option<&str>) -> Requested {
    let mut req = Request::post("/api/auth/code/request")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", ip);
    if let Some(b) = bind {
        req = req.header(header::COOKIE, format!("xp_otp_bind={b}"));
    }
    let res = h
        .send(
            req.body(Body::from(
                json!({"identifier": identifier, "channel": "email"}).to_string(),
            ))
            .unwrap(),
        )
        .await;
    let status = res.status();
    let bind = cookie_value(&set_cookies(&res), "xp_otp_bind");
    let body = body_json(res).await;
    Requested {
        status,
        challenge: body["challenge_id"].clone(),
        bind,
    }
}

async fn verify(h: &Harness, r: &Requested, code: &str) -> (StatusCode, Value) {
    let mut req =
        Request::post("/api/auth/code/verify").header(header::CONTENT_TYPE, "application/json");
    if let Some(b) = &r.bind {
        req = req.header(header::COOKIE, format!("xp_otp_bind={b}"));
    }
    let res = h
        .send(
            req.body(Body::from(
                json!({"challenge_id": r.challenge, "code": code}).to_string(),
            ))
            .unwrap(),
        )
        .await;
    (res.status(), body_json(res).await)
}

/// Emails captured so far, waiting until `expect` arrived (sends run off the request path).
async fn emails(h: &Harness, expect: usize) -> Vec<providers::EmailMessage> {
    for _ in 0..200 {
        if h.email.sent().len() >= expect {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    h.email.sent()
}

fn code_in(text: &str) -> String {
    let digits: Vec<char> = text.chars().collect();
    for i in 0..digits.len() {
        let run: String = digits[i..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if (i == 0 || !digits[i - 1].is_ascii_digit()) && run.len() == 6 {
            return run;
        }
    }
    panic!("no code in {text:?}");
}

fn wrong(code: &str) -> String {
    format!("{:06}", (code.parse::<u32>().unwrap() + 1) % 1_000_000)
}

async fn rows(h: &Harness, table: &str) -> i64 {
    sqlx::query_scalar(&format!("select count(*) from app.{table}"))
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

fn advance(h: &Harness, by: Span) {
    h.clock.set(h.clock.now() + by);
}

async fn trusted(pool: PgPool) -> Harness {
    harness_with(pool, |c| c.trust_proxy = true).await
}

async fn riya(h: &Harness) {
    let company = h.studio.client_company("Kestrel").await.unwrap();
    h.studio
        .client(company, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn malformed_identifier_is_limited(pool: PgPool) {
    let h = trusted(pool).await;
    // A flood of malformed requests answers normally but stores (and counts) only a few rows.
    for i in 0..40 {
        let r = request(&h, &format!("not an address {i}"), "203.0.113.9").await;
        assert_eq!(r.status, StatusCode::ACCEPTED);
        assert!(r.challenge.is_string());
    }
    assert_eq!(rows(&h, "otp_challenges").await, 3);
    assert_eq!(rows(&h, "otp_send_log").await, 3);
    // Unknown identifiers from one address: the per-IP limit stops the writes at 60.
    for i in 0..70 {
        request(&h, &format!("nobody{i}@example.com"), "198.51.100.7").await;
    }
    assert_eq!(rows(&h, "otp_challenges").await, 3 + 60);
    assert_eq!(rows(&h, "otp_send_log").await, 3 + 60);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_outcome_counts_toward_limits(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    h.studio
        .staff("Asha", "asha@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    let ip = "203.0.113.20";
    // Unknown, staff and malformed requests use up the address's allowance...
    for i in 0..58 {
        request(&h, &format!("nobody{i}@example.com"), ip).await;
    }
    request(&h, "asha@xperie.nz", ip).await;
    request(&h, "@@@", ip).await;
    // ...so an eligible person behind it gets the normal answer and no code, and nothing is
    // stored for that request.
    let before = rows(&h, "otp_challenges").await;
    let r = request(&h, "riya@kestrel.com", ip).await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    assert!(emails(&h, 0).await.is_empty());
    assert_eq!(rows(&h, "otp_challenges").await, before);
    // From another address the code is sent.
    request(&h, "riya@kestrel.com", "203.0.113.21").await;
    assert_eq!(emails(&h, 1).await.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ipv6_limited_per_64(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    // Sixty requests, each from a different address of one /64.
    for i in 0..60u32 {
        request(
            &h,
            &format!("nobody{i}@example.com"),
            &format!("2001:db8:1:2:{:x}::{:x}", i + 1, i + 7),
        )
        .await;
    }
    request(&h, "riya@kestrel.com", "2001:db8:1:2:ffff:ffff:ffff:fffe").await;
    assert!(emails(&h, 0).await.is_empty(), "same /64: limited");
    request(&h, "riya@kestrel.com", "2001:db8:1:3::1").await;
    assert_eq!(emails(&h, 1).await.len(), 1, "next /64: sent");
    // The log keeps the network, not the address.
    let ips: Vec<String> =
        sqlx::query_scalar("select distinct host(ip) from app.otp_send_log order by 1")
            .fetch_all(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(ips, vec!["2001:db8:1:2::", "2001:db8:1:3::"]);
}

/// Twenty wrong codes for `identifier` across four codes (each burns after five), all from the
/// browser holding the bind cookie `bind` (one browser, as a person or an attacker would).
/// Returns that cookie.
async fn twenty_wrong_codes(h: &Harness, identifier: &str, known: bool) -> String {
    twenty_wrong_codes_from(h, identifier, known, None).await
}

async fn twenty_wrong_codes_from(
    h: &Harness,
    identifier: &str,
    known: bool,
    bind: Option<&str>,
) -> String {
    let mut bind: Option<String> = bind.map(str::to_string);
    for round in 0..4 {
        if round > 0 && round % 3 == 0 {
            // Three requests per 15 minutes per identifier.
            advance(h, Span::minutes(16));
        }
        let before = h.email.sent().len();
        let r = request_bound(
            h,
            identifier,
            &format!("203.0.113.{}", 30 + round),
            bind.as_deref(),
        )
        .await;
        bind = r.bind.clone();
        let guess = if known {
            let mails = emails(h, before + 1).await;
            wrong(&code_in(&mails.last().unwrap().text))
        } else {
            "000000".to_string()
        };
        for _ in 0..5 {
            let (status, body) = verify(h, &r, &guess).await;
            assert_eq!(
                (status, body),
                (StatusCode::BAD_REQUEST, json!({"error": "invalid_code"}))
            );
        }
    }
    bind.expect("a bind cookie")
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn daily_failure_cap(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    let bind = twenty_wrong_codes(&h, "riya@kestrel.com", true).await;

    // The 21st guess from that browser is refused even with a fresh, right code.
    advance(&h, Span::minutes(16));
    let r = request_bound(&h, "riya@kestrel.com", "203.0.113.50", Some(&bind)).await;
    let mails = emails(&h, 5).await;
    assert_eq!(mails.len(), 5);
    let code = code_in(&mails[4].text);
    let (status, body) = verify(&h, &r, &code).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body, json!({"error": "too_many_attempts"}));
    assert_eq!(rows(&h, "sessions").await, 0);

    // A day later it works again.
    advance(&h, Span::hours(24));
    let r = request_bound(&h, "riya@kestrel.com", "203.0.113.51", Some(&bind)).await;
    let mails = emails(&h, 6).await;
    let code = code_in(&mails[5].text);
    let (status, _) = verify(&h, &r, &code).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cap_message_is_generic(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    let known_bind = twenty_wrong_codes(&h, "riya@kestrel.com", true).await;
    let unknown_bind = twenty_wrong_codes(&h, "nobody@example.com", false).await;
    advance(&h, Span::minutes(16));
    let known = request_bound(&h, "riya@kestrel.com", "203.0.113.60", Some(&known_bind)).await;
    let unknown = request_bound(
        &h,
        "nobody@example.com",
        "203.0.113.61",
        Some(&unknown_bind),
    )
    .await;
    let a = verify(&h, &known, "123456").await;
    let b = verify(&h, &unknown, "123456").await;
    assert_eq!(a, b);
    assert_eq!(
        a,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "too_many_attempts"})
        )
    );
    // Wrong guesses under the ceiling still say only invalid_code, for anyone.
    let other = request(&h, "other@example.com", "203.0.113.62").await;
    assert_eq!(
        verify(&h, &other, "123456").await,
        (StatusCode::BAD_REQUEST, json!({"error": "invalid_code"}))
    );
}

/// Gate S-1/C-5 (ruling: per identifier AND browser): someone who knows Riya's email and guesses
/// twenty wrong codes from their own browser is capped there, while Riya's own browser, with no
/// failures of its own, still signs in with the right code.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn attacker_browser_capped_while_real_browser_signs_in(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    let attacker = twenty_wrong_codes(&h, "riya@kestrel.com", true).await;
    advance(&h, Span::minutes(16));

    // The attacker's browser is capped, even with a right code.
    let before = h.email.sent().len();
    let r = request_bound(&h, "riya@kestrel.com", "198.51.100.40", Some(&attacker)).await;
    let code = code_in(&emails(&h, before + 1).await.last().unwrap().text);
    assert_eq!(
        verify(&h, &r, &code).await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "too_many_attempts"})
        )
    );

    // Riya's own browser (a new bind cookie, no failures) signs in.
    let before = h.email.sent().len();
    let r = request(&h, "riya@kestrel.com", "203.0.113.70").await;
    assert_ne!(r.bind.as_deref(), Some(attacker.as_str()));
    let code = code_in(&emails(&h, before + 1).await.last().unwrap().text);
    let (status, _) = verify(&h, &r, &code).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(rows(&h, "sessions").await, 1);
}

/// Gate S-1/P-2: twenty wrong codes for one person's identifier, across browsers, record one
/// alert row for the Admins (once per person and day); an unknown identifier records none.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn identifier_threshold_alerts_admins(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    // Ten wrong codes from each of two browsers: neither browser is capped, the person is
    // alerted about.
    for _ in 0..2 {
        let mut bind: Option<String> = None;
        for round in 0..2 {
            let before = h.email.sent().len();
            let r = request_bound(
                &h,
                "riya@kestrel.com",
                &format!("203.0.113.{}", 80 + round),
                bind.as_deref(),
            )
            .await;
            bind = r.bind.clone();
            let guess = wrong(&code_in(&emails(&h, before + 1).await.last().unwrap().text));
            for _ in 0..5 {
                assert_eq!(verify(&h, &r, &guess).await.0, StatusCode::BAD_REQUEST);
            }
        }
        advance(&h, Span::minutes(16));
    }
    let alerts: Vec<(uuid::Uuid, i32)> =
        sqlx::query_as("select user_id, failures from app.ops_sign_in_alerts")
            .fetch_all(&h.db.admin)
            .await
            .unwrap();
    let riya_id: uuid::Uuid =
        sqlx::query_scalar("select id from app.users where email = 'riya@kestrel.com'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(alerts, vec![(riya_id, 20)]);
    // Plan 7 x 8: the alert reaches Admins through Plan 7's one interface (an `alert` outbox
    // row of kind many_sign_in_failures), not only the log.
    let raised = |h: &Harness| {
        let db = h.db.admin.clone();
        async move {
            sqlx::query_scalar::<_, String>(
                "select action from app.notify_outbox where source = 'alert' order by at, id",
            )
            .fetch_all(&db)
            .await
            .unwrap()
        }
    };
    assert_eq!(raised(&h).await, vec!["many_sign_in_failures".to_string()]);

    // More failures the same day do not alert again; an unknown identifier never alerts.
    twenty_wrong_codes(&h, "riya@kestrel.com", true).await;
    twenty_wrong_codes(&h, "nobody@example.com", false).await;
    assert_eq!(rows(&h, "ops_sign_in_alerts").await, 1);
    assert_eq!(raised(&h).await.len(), 1);
}

/// Gate P-2: an Admin clears a person's sign-in lock (audited); the person signs in again from
/// the browser that was capped. Others get the uniform 404.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_clears_sign_in_lock(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    let riya_id: domain::ids::UserId = domain::ids::UserId(
        sqlx::query_scalar("select id from app.users where email = 'riya@kestrel.com'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap(),
    );
    let admin = h.admin_user().await;
    let admin_s = h.session_for(admin).await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let lead_s = h.session_for(lead).await;
    let bind = twenty_wrong_codes(&h, "riya@kestrel.com", true).await;
    advance(&h, Span::minutes(16));

    let uri = format!("/api/admin/people/{riya_id}/clear-sign-in-lock");
    let res = h
        .call(axum::http::Method::POST, &uri, Some(&lead_s), None)
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = h
        .call(axum::http::Method::POST, &uri, Some(&admin_s), None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await, json!({"cleared": 4}));
    let audited: (uuid::Uuid, Option<uuid::Uuid>) = sqlx::query_as(
        "select actor_user_id, target_id from app.audit_events \
         where action = 'user.sign_in_lock_cleared'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(audited, (admin.as_uuid(), Some(riya_id.as_uuid())));

    let before = h.email.sent().len();
    let r = request_bound(&h, "riya@kestrel.com", "203.0.113.90", Some(&bind)).await;
    let code = code_in(&emails(&h, before + 1).await.last().unwrap().text);
    let (status, _) = verify(&h, &r, &code).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}
