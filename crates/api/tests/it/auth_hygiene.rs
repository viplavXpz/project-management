//! Plan 8 H6, the README launch blockers: every code request counts toward the send limits
//! (malformed ones included) and stores nothing over them; IPv6 clients are limited per /64;
//! a daily ceiling of wrong codes per identifier, with the same answer for unknown identifiers.
//! E2E fix round FX1 (SEC-1/SEC-2 ruling): the cross-browser slowdown and stop, the send limits
//! per browser under a per-identifier ceiling, and the known-device cookie that lets the person's
//! own browser through.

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
    /// The known-device cookie the browser holds (FX1), sent with the verification too.
    device: Option<String>,
}

async fn request(h: &Harness, identifier: &str, ip: &str) -> Requested {
    request_bound(h, identifier, ip, None).await
}

async fn request_bound(h: &Harness, identifier: &str, ip: &str, bind: Option<&str>) -> Requested {
    request_from(h, identifier, ip, bind, None).await
}

/// A code request from a browser holding `bind` and the known-device cookie `device`.
async fn request_from(
    h: &Harness,
    identifier: &str,
    ip: &str,
    bind: Option<&str>,
    device: Option<&str>,
) -> Requested {
    let mut req = Request::post("/api/auth/code/request")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-forwarded-for", ip);
    let cookies: Vec<String> = bind
        .map(|b| format!("xp_otp_bind={b}"))
        .into_iter()
        .chain(device.map(|d| format!("xp_known_device={d}")))
        .collect();
    if !cookies.is_empty() {
        req = req.header(header::COOKIE, cookies.join("; "));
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
        device: device.map(str::to_string),
    }
}

async fn verify(h: &Harness, r: &Requested, code: &str) -> (StatusCode, Value) {
    let (status, body, _) = verify_full(h, r, code).await;
    (status, body)
}

/// The verification's status, body and `Set-Cookie` lines.
async fn verify_full(h: &Harness, r: &Requested, code: &str) -> (StatusCode, Value, Vec<String>) {
    let mut req =
        Request::post("/api/auth/code/verify").header(header::CONTENT_TYPE, "application/json");
    let cookies: Vec<String> = r
        .bind
        .iter()
        .map(|b| format!("xp_otp_bind={b}"))
        .chain(r.device.iter().map(|d| format!("xp_known_device={d}")))
        .collect();
    if !cookies.is_empty() {
        req = req.header(header::COOKIE, cookies.join("; "));
    }
    let res = h
        .send(
            req.body(Body::from(
                json!({"challenge_id": r.challenge, "code": code}).to_string(),
            ))
            .unwrap(),
        )
        .await;
    let status = res.status();
    let cookies = set_cookies(&res);
    let body = if status == StatusCode::NO_CONTENT {
        Value::Null
    } else {
        body_json(res).await
    };
    (status, body, cookies)
}

/// Sign `identifier` in with a code from a fresh browser; returns the known-device cookie the
/// sign-in set.
async fn sign_in_once(h: &Harness, identifier: &str, ip: &str) -> String {
    let before = h.email.sent().len();
    let r = request(h, identifier, ip).await;
    let code = code_in(&emails(h, before + 1).await.last().unwrap().text);
    let (status, _, cookies) = verify_full(h, &r, &code).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let line = cookie_line(&cookies, "xp_known_device");
    assert!(line.contains("Path=/api/auth"), "{line}");
    assert!(line.contains("Max-Age=7776000"), "{line}");
    assert!(line.contains("HttpOnly"), "{line}");
    cookie_value(&cookies, "xp_known_device").unwrap()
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
    // FX1 (SEC-2): every request is a new browser, so the per-identifier ceiling (10 an hour)
    // is what stops them.
    assert_eq!(rows(&h, "otp_challenges").await, 10);
    assert_eq!(rows(&h, "otp_send_log").await, 10);
    // Unknown identifiers from one address: the per-IP limit stops the writes at 60.
    for i in 0..70 {
        request(&h, &format!("nobody{i}@example.com"), "198.51.100.7").await;
    }
    assert_eq!(rows(&h, "otp_challenges").await, 10 + 60);
    assert_eq!(rows(&h, "otp_send_log").await, 10 + 60);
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

/// Twenty wrong codes for `identifier` across four codes (each burns after five), all from one
/// browser (bind cookie `bind`, known-device cookie `device`). Returns the bind cookie. Without
/// a known device for the identifier, the cross-browser slowdown (FX1) starts at the 11th.
async fn twenty_wrong_codes_from(
    h: &Harness,
    identifier: &str,
    known: bool,
    bind: Option<&str>,
    device: Option<&str>,
) -> String {
    let mut bind: Option<String> = bind.map(str::to_string);
    for round in 0..4 {
        if round > 0 && round % 3 == 0 {
            // Three requests per 15 minutes per identifier and browser.
            advance(h, Span::minutes(16));
        }
        let before = h.email.sent().len();
        let r = request_from(
            h,
            identifier,
            &format!("203.0.113.{}", 30 + round),
            bind.as_deref(),
            device,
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

/// Wrong codes for `identifier` from fresh browsers, as a guesser would, until it has `n`
/// (starting from `already`): the first ten five to a browser at once, each later one after the
/// slowdown it must wait (FX1, SEC-1).
async fn wrong_codes_across_browsers(
    h: &Harness,
    identifier: &str,
    already: u32,
    n: u32,
    ip: &str,
) {
    let mut failures = already;
    while failures < n {
        if failures >= 10 {
            let wait = (15i64 << (failures - 10).min(10)).min(900);
            advance(h, Span::seconds(wait));
        }
        let r = request(h, identifier, ip).await;
        let tries = if failures < 10 {
            5.min(n - failures)
        } else {
            1
        };
        for _ in 0..tries {
            assert_eq!(
                verify(h, &r, "000000").await,
                (StatusCode::BAD_REQUEST, json!({"error": "invalid_code"})),
                "failure {failures}"
            );
            failures += 1;
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn daily_failure_cap(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    // Riya's own known device: only the per-browser ceiling applies to it.
    let device = sign_in_once(&h, "riya@kestrel.com", "203.0.113.29").await;
    let bind = twenty_wrong_codes_from(&h, "riya@kestrel.com", true, None, Some(&device)).await;

    // The 21st guess from that browser is refused even with a fresh, right code.
    advance(&h, Span::minutes(16));
    let r = request_from(
        &h,
        "riya@kestrel.com",
        "203.0.113.50",
        Some(&bind),
        Some(&device),
    )
    .await;
    let mails = emails(&h, 6).await;
    assert_eq!(mails.len(), 6);
    let code = code_in(&mails[5].text);
    let (status, body) = verify(&h, &r, &code).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body, json!({"error": "too_many_attempts"}));
    assert_eq!(rows(&h, "sessions").await, 1);

    // A day later it works again.
    advance(&h, Span::hours(24));
    let r = request_from(
        &h,
        "riya@kestrel.com",
        "203.0.113.51",
        Some(&bind),
        Some(&device),
    )
    .await;
    let mails = emails(&h, 7).await;
    let code = code_in(&mails[6].text);
    let (status, _) = verify(&h, &r, &code).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

/// The throttles answer the same for an identifier with an account and one without: the
/// slowdown after ten wrong codes across browsers, then the stop at thirty.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cap_message_is_generic(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    for who in ["riya@kestrel.com", "nobody@example.com"] {
        wrong_codes_across_browsers(&h, who, 0, 10, "203.0.113.60").await;
    }
    let known = request(&h, "riya@kestrel.com", "203.0.113.61").await;
    let unknown = request(&h, "nobody@example.com", "203.0.113.61").await;
    let a = verify(&h, &known, "123456").await;
    let b = verify(&h, &unknown, "123456").await;
    assert_eq!(a, b);
    assert_eq!(
        a,
        (
            StatusCode::TOO_MANY_REQUESTS,
            json!({"error": "rate_limited", "limit": "signin", "retry_after": 15})
        )
    );
    // Wrong guesses under the thresholds still say only invalid_code, for anyone.
    let other = request(&h, "other@example.com", "203.0.113.62").await;
    assert_eq!(
        verify(&h, &other, "123456").await,
        (StatusCode::BAD_REQUEST, json!({"error": "invalid_code"}))
    );
    // The stop at thirty is the same answer for both too.
    advance(&h, Span::minutes(15));
    for who in ["riya@kestrel.com", "nobody@example.com"] {
        wrong_codes_across_browsers(&h, who, 10, 30, "203.0.113.63").await;
    }
    advance(&h, Span::minutes(15));
    let known = request(&h, "riya@kestrel.com", "203.0.113.64").await;
    let unknown = request(&h, "nobody@example.com", "203.0.113.64").await;
    let a = verify(&h, &known, "123456").await;
    assert_eq!(a, verify(&h, &unknown, "123456").await);
    assert_eq!(
        a,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "too_many_attempts"})
        )
    );
}

/// The slowdown carries `Retry-After`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn slowdown_sends_retry_after(pool: PgPool) {
    let h = trusted(pool).await;
    wrong_codes_across_browsers(&h, "nobody@example.com", 0, 11, "203.0.113.65").await;
    let r = request(&h, "nobody@example.com", "203.0.113.66").await;
    let res = h
        .send(
            Request::post("/api/auth/code/verify")
                .header(header::CONTENT_TYPE, "application/json")
                .header(
                    header::COOKIE,
                    format!("xp_otp_bind={}", r.bind.as_deref().unwrap()),
                )
                .body(Body::from(
                    json!({"challenge_id": r.challenge, "code": "000000"}).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(res.headers()[header::RETRY_AFTER], "30");
}

/// The SEC-1/SEC-2 ruling end to end: a stranger guessing Riya's codes from fresh browsers
/// slows and then stops every browser she never signed in with, but her known device (the
/// cookie her earlier sign-in set) still gets a code and signs in.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn known_device_signs_in_while_strangers_are_stopped(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    let device = sign_in_once(&h, "riya@kestrel.com", "203.0.113.69").await;
    // (Her sign-in's code request leaves the hourly send window first.)
    advance(&h, Span::minutes(61));
    wrong_codes_across_browsers(&h, "riya@kestrel.com", 0, 30, "198.51.100.40").await;

    // A new browser is stopped, even with a right code.
    let before = h.email.sent().len();
    let r = request(&h, "riya@kestrel.com", "203.0.113.70").await;
    let code = code_in(&emails(&h, before + 1).await.last().unwrap().text);
    assert_eq!(
        verify(&h, &r, &code).await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "too_many_attempts"})
        )
    );
    // A forged known-device cookie is no key.
    let forged = Requested {
        device: Some(device.replace("v2.", "v2.0")),
        ..request(&h, "riya@kestrel.com", "203.0.113.71").await
    };
    assert_eq!(
        verify(&h, &forged, &code).await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // Her known device gets a code and signs in, and its cookie is renewed.
    let before = h.email.sent().len();
    let r = request_from(&h, "riya@kestrel.com", "203.0.113.72", None, Some(&device)).await;
    let code = code_in(&emails(&h, before + 1).await.last().unwrap().text);
    let (status, _, cookies) = verify_full(&h, &r, &code).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(cookie_value(&cookies, "xp_known_device").is_some());
    assert_eq!(rows(&h, "sessions").await, 2);
}

/// SEC-2: code requests from fresh browsers stop at the hourly ceiling for one person (and the
/// Admins hear of it once), while her known device still gets a code.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_ceiling_spares_the_known_device(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    let device = sign_in_once(&h, "riya@kestrel.com", "203.0.113.73").await;
    let sent = h.email.sent().len();
    for _ in 0..12 {
        let r = request(&h, "riya@kestrel.com", "198.51.100.41").await;
        assert_eq!(r.status, StatusCode::ACCEPTED);
    }
    // One sign-in code earlier plus nine now: ten within the hour.
    assert_eq!(emails(&h, sent + 9).await.len(), sent + 9);
    let kinds: Vec<String> = sqlx::query_scalar("select kind from app.ops_sign_in_alerts")
        .fetch_all(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(kinds, vec!["code_requests".to_string()]);
    let r = request_from(&h, "riya@kestrel.com", "203.0.113.74", None, Some(&device)).await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    assert_eq!(emails(&h, sent + 10).await.len(), sent + 10);
}

/// Thirty wrong codes for one person's identifier, across browsers, record one alert row for the
/// Admins (once per person and day); an unknown identifier records none.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn identifier_threshold_alerts_admins(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    wrong_codes_across_browsers(&h, "riya@kestrel.com", 0, 30, "203.0.113.80").await;
    let alerts: Vec<(uuid::Uuid, i32, String)> =
        sqlx::query_as("select user_id, failures, kind from app.ops_sign_in_alerts")
            .fetch_all(&h.db.admin)
            .await
            .unwrap();
    let riya_id: uuid::Uuid =
        sqlx::query_scalar("select id from app.users where email = 'riya@kestrel.com'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(alerts, vec![(riya_id, 30, "wrong_codes".to_string())]);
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
    // (Raised off the request path, XSEC-12.)
    for _ in 0..200 {
        if !raised(&h).await.is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(raised(&h).await, vec!["many_sign_in_failures".to_string()]);

    // An unknown identifier never alerts.
    wrong_codes_across_browsers(&h, "nobody@example.com", 0, 30, "203.0.113.81").await;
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
    // Twenty wrong codes from her own (known) browser cap that browser ...
    let device = sign_in_once(&h, "riya@kestrel.com", "203.0.113.88").await;
    let bind = twenty_wrong_codes_from(&h, "riya@kestrel.com", true, None, Some(&device)).await;
    // ... slow every browser she never signed in with (FX1) ...
    let fresh = request(&h, "riya@kestrel.com", "203.0.113.89").await;
    assert_eq!(
        verify(&h, &fresh, "000000").await.0,
        StatusCode::TOO_MANY_REQUESTS
    );
    advance(&h, Span::minutes(16));
    let r = request_from(
        &h,
        "riya@kestrel.com",
        "203.0.113.89",
        Some(&bind),
        Some(&device),
    )
    .await;
    assert_eq!(
        verify(&h, &r, "000000").await.0,
        StatusCode::UNPROCESSABLE_ENTITY
    );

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
    let r = request_from(
        &h,
        "riya@kestrel.com",
        "203.0.113.90",
        Some(&bind),
        Some(&device),
    )
    .await;
    let mails = emails(&h, before + 1).await;
    let code = code_in(&mails.last().unwrap().text);
    let (status, body) = verify(&h, &r, &code).await;
    // Which mails were read, should the code be another's (a flake seen under load, 16 Dec).
    let subjects: Vec<_> = mails
        .iter()
        .map(|m| (m.to.clone(), m.subject.clone()))
        .collect();
    assert_eq!(status, StatusCode::NO_CONTENT, "{body} {subjects:?}");
    // A new browser is no longer slowed either.
    let before = h.email.sent().len();
    let r = request(&h, "riya@kestrel.com", "203.0.113.91").await;
    let code = code_in(&emails(&h, before + 1).await.last().unwrap().text);
    assert_eq!(verify(&h, &r, &code).await.0, StatusCode::NO_CONTENT);
}

/// XSEC-5: a known-device cookie ends with a cleared sign-in lock, with ended sessions and with
/// a changed contact, and signing out forgets the device.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn known_device_can_be_taken_back(pool: PgPool) {
    let h = trusted(pool).await;
    riya(&h).await;
    let device = sign_in_once(&h, "riya@kestrel.com", "203.0.113.90").await;
    let user: uuid::Uuid =
        sqlx::query_scalar("select id from app.users where email = 'riya@kestrel.com'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let admin = h.admin_user().await;
    let known = async || -> bool {
        let generation: i32 = device.split('.').nth(3).unwrap().parse().unwrap();
        sqlx::query_scalar("select app.otp_identifier_is_user(studio_id, email::text, id, $2) from app.users where id = $1")
            .bind(user)
            .bind(generation)
            .fetch_one(&h.db.admin)
            .await
            .unwrap()
    };
    let reset = async || {
        sqlx::query("update app.users set known_device_gen = 0 where id = $1")
            .bind(user)
            .execute(&h.db.admin)
            .await
            .unwrap();
    };
    assert!(known().await);
    for sql in [
        "select app.auth_clear_sign_in_lock($1)::text",
        "select app.revoke_user_sessions($1)::text",
        "with u as (update app.users set phone = '+919812345678' where id = $1 returning 1) select count(*)::text from u",
    ] {
        db::tx::with_user(&h.db.app, admin, async |c| {
            sqlx::query_scalar::<_, String>(sql)
                .bind(user)
                .fetch_one(c)
                .await
        })
        .await
        .unwrap();
        assert!(!known().await, "{sql}");
        reset().await;
    }
    let res = h
        .call(axum::http::Method::POST, "/api/auth/sign-out", None, None)
        .await;
    let cookies = set_cookies(&res);
    let line = cookie_line(&cookies, "xp_known_device");
    assert!(
        line.contains("Max-Age=0") && line.contains("Path=/api/auth"),
        "{line}"
    );
}
