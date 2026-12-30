//! Google Workspace sign-in for staff (Task 7): start redirect, callback policy (state, nonce,
//! issuer, audience, expiry, `hd`, verified email), identity by `sub`, invitation binding and
//! the uniform `not_invited` failure. Runs under a real `xp_app` login with a fake
//! `IdTokenVerifier` (the real token exchange is tested in `crates/auth/tests`).

use crate::common::*;
use auth::google::{GoogleError, IdClaims};
use axum::{body::Body, http::Response, http::StatusCode};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use domain::ids::UserId;
use sha2::{Digest, Sha256};
use sqlx::PgPool;

const NOT_INVITED: &str = "/sign-in?error=not_invited";
const STATE_COOKIE: &str = "xp_google_oauth";

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// What `GET /api/auth/google/start` produced.
struct Started {
    state: String,
    nonce: String,
    challenge: String,
    /// `xp_google_oauth=<value>` as the browser would send it back.
    cookie: String,
    location: url::Url,
    set_cookies: Vec<String>,
}

async fn start(h: &Harness, return_to: Option<&str>) -> Started {
    let uri = match return_to {
        Some(r) => format!("/api/auth/google/start?return_to={}", enc(r)),
        None => "/api/auth/google/start".to_string(),
    };
    let res = h.get(&uri, None).await;
    assert_eq!(res.status(), StatusCode::FOUND, "start must redirect");
    let location = url::Url::parse(&location(&res)).expect("absolute redirect to Google");
    let set_cookies = set_cookies(&res);
    let pairs: std::collections::HashMap<String, String> = location
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let value = cookie_value(&set_cookies, STATE_COOKIE).expect("state cookie set");
    Started {
        state: pairs["state"].clone(),
        nonce: pairs["nonce"].clone(),
        challenge: pairs["code_challenge"].clone(),
        cookie: format!("{STATE_COOKIE}={value}"),
        location,
        set_cookies,
    }
}

async fn callback_raw(h: &Harness, query: &str, cookie: Option<&str>) -> Response<Body> {
    h.get(&format!("/api/auth/google/callback?{query}"), cookie)
        .await
}

/// Start, queue `claims(nonce)` at the fake verifier, then call the callback with the right state.
async fn flow(
    h: &Harness,
    return_to: Option<&str>,
    claims: impl FnOnce(&str) -> IdClaims,
) -> Response<Body> {
    let s = start(h, return_to).await;
    h.google.queue(Ok(claims(&s.nonce)));
    callback_raw(
        h,
        &format!("code=auth-code&state={}", enc(&s.state)),
        Some(&s.cookie),
    )
    .await
}

fn good(
    sub: &str,
    email: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> impl FnOnce(&str) -> IdClaims {
    let (sub, email) = (sub.to_string(), email.to_string());
    move |nonce| valid_claims(nonce, &sub, &email, now)
}

async fn user_row(h: &Harness, user: UserId) -> (String, Option<String>) {
    sqlx::query_as("select status, google_sub from app.users where id = $1")
        .bind(user.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

async fn session_count(h: &Harness) -> i64 {
    sqlx::query_scalar("select count(*) from app.sessions")
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

async fn invitation_accepted(h: &Harness, inv: domain::ids::InvitationId) -> bool {
    sqlx::query_scalar("select accepted_at is not null from app.invitations where id = $1")
        .bind(inv.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

fn assert_not_invited(res: &Response<Body>) {
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(location(res), NOT_INVITED);
    assert!(
        cookie_value(&set_cookies(res), "xp_session").is_none(),
        "no session cookie on failure"
    );
}

// ---------------------------------------------------------------------------------------------
// Brief tests
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn staff_signs_in_with_matching_hd(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let (meera, inv) = h.invited_staff("Meera", "meera@xperie.nz", admin).await;

    let res = flow(&h, None, good("sub-meera", "meera@xperie.nz", t0())).await;
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(location(&res), "/");
    let cookies = set_cookies(&res);
    let line = cookie_line(&cookies, "xp_session");
    for attr in ["Path=/", "Max-Age=2592000", "HttpOnly", "SameSite=Lax"] {
        assert!(line.contains(attr), "{attr} missing in {line}");
    }
    assert!(!line.contains("Secure"), "http origin: not Secure: {line}");
    // The state cookie is cleared.
    let cleared = cookie_line(&cookies, STATE_COOKIE);
    assert!(cleared.contains("Max-Age=0"), "{cleared}");

    let session = cookie_value(&cookies, "xp_session").unwrap();
    let me = h.me(&session).await;
    assert_eq!(me.status(), StatusCode::OK);
    assert_eq!(
        body_json(me).await["user_id"].as_str().unwrap(),
        meera.to_string()
    );

    let (status, sub) = user_row(&h, meera).await;
    assert_eq!(status, "active");
    assert_eq!(sub.as_deref(), Some("sub-meera"));
    assert!(invitation_accepted(&h, inv).await);
    // The fake received the authorization code (and a PKCE verifier).
    let calls = h.google.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "auth-code");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn wrong_hd_rejected(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let (meera, inv) = h.invited_staff("Meera", "meera@xperie.nz", admin).await;

    for hd in [
        Some("gmail.com"),
        None,
        Some("xperie.nz.evil.example"),
        Some(""),
    ] {
        let res = flow(&h, None, |n| {
            let mut c = valid_claims(n, "sub-meera", "meera@xperie.nz", t0());
            c.hd = hd.map(str::to_string);
            c
        })
        .await;
        assert_not_invited(&res);
    }
    assert_eq!(session_count(&h).await, 0);
    let (status, sub) = user_row(&h, meera).await;
    assert_eq!((status.as_str(), sub), ("invited", None));
    assert!(!invitation_accepted(&h, inv).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn email_change_keeps_identity_by_sub(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let (meera, _) = h.invited_staff("Meera", "meera@xperie.nz", admin).await;

    let first = flow(&h, None, good("sub-meera", "meera@xperie.nz", t0())).await;
    assert_eq!(location(&first), "/");
    let before: i64 = sqlx::query_scalar("select count(*) from app.users")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();

    // Same Google account (sub), new primary email.
    let second = flow(&h, None, good("sub-meera", "meera.sharma@xperie.nz", t0())).await;
    assert_eq!(location(&second), "/");
    let session = cookie_value(&set_cookies(&second), "xp_session").unwrap();
    let me = body_json(h.me(&session).await).await;
    assert_eq!(me["user_id"].as_str().unwrap(), meera.to_string());
    let after: i64 = sqlx::query_scalar("select count(*) from app.users")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(before, after, "no new user");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn open_redirect_blocked(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    h.invited_staff("Meera", "meera@xperie.nz", admin).await;

    let res = flow(
        &h,
        Some("//evil.example"),
        good("sub-meera", "meera@xperie.nz", t0()),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(location(&res), "/");

    // A same-origin path is kept.
    let res = flow(
        &h,
        Some("/projects/abc?tab=files#x"),
        good("sub-meera", "meera@xperie.nz", t0()),
    )
    .await;
    assert_eq!(location(&res), "/projects/abc?tab=files#x");
}

// ---------------------------------------------------------------------------------------------
// Extras
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn return_to_rejects_backslash_and_control_chars(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    h.invited_staff("Meera", "meera@xperie.nz", admin).await;

    // Control characters never reach the handler: the security layer refuses the query
    // (gate S-6, `422 bad_characters`).
    for bad in ["/a\nb", "/a\rb", "/a\tb", "/a\0b"] {
        let res = h
            .get(
                &format!("/api/auth/google/start?return_to={}", enc(bad)),
                None,
            )
            .await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{bad:?}");
        assert_eq!(
            body_json(res).await,
            serde_json::json!({"error": "bad_characters"})
        );
    }
    for bad in [
        "/\\evil.example",
        "/a\\b",
        "https://evil.example/",
        "http://evil.example/",
        "evil.example",
        "",
        "/\u{7f}",
        "javascript:alert(1)",
        "///evil.example",
    ] {
        let res = flow(&h, Some(bad), good("sub-meera", "meera@xperie.nz", t0())).await;
        assert_eq!(location(&res), "/", "return_to {bad:?}");
    }
    let long = format!("/{}", "a".repeat(600));
    let res = flow(&h, Some(&long), good("sub-meera", "meera@xperie.nz", t0())).await;
    assert_eq!(location(&res), "/", "over-long return_to");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pkce_s256_and_hd_in_start_redirect(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    h.invited_staff("Meera", "meera@xperie.nz", admin).await;

    let s = start(&h, Some("/x")).await;
    assert_eq!(s.location.scheme(), "https");
    assert_eq!(s.location.host_str(), Some("accounts.google.com"));
    assert_eq!(s.location.path(), "/o/oauth2/v2/auth");
    let q: std::collections::HashMap<_, _> = s.location.query_pairs().into_owned().collect();
    assert_eq!(q["response_type"], "code");
    assert_eq!(q["client_id"], CLIENT_ID);
    assert_eq!(
        q["redirect_uri"],
        "http://localhost:5173/api/auth/google/callback"
    );
    assert!(q["scope"].split(' ').any(|s| s == "openid"));
    assert!(q["scope"].split(' ').any(|s| s == "email"));
    assert_eq!(q["hd"], DOMAIN);
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["code_challenge"].len(), 43);
    assert!(q["state"].len() >= 32 && q["nonce"].len() >= 32);
    assert_ne!(q["state"], q["nonce"]);
    assert!(
        !q.contains_key("code_verifier"),
        "verifier never goes to Google at start"
    );

    let cookie = cookie_line(&s.set_cookies, STATE_COOKIE);
    for attr in [
        "HttpOnly",
        "SameSite=Lax",
        "Path=/api/auth/google",
        "Max-Age=600",
    ] {
        assert!(cookie.contains(attr), "{attr} missing in {cookie}");
    }
    assert!(!cookie.contains("Secure"));

    // The verifier the callback hands to the token exchange matches the challenge.
    h.google.queue(Ok(valid_claims(
        &s.nonce,
        "sub-meera",
        "meera@xperie.nz",
        t0(),
    )));
    callback_raw(
        &h,
        &format!("code=c1&state={}", enc(&s.state)),
        Some(&s.cookie),
    )
    .await;
    let calls = h.google.calls();
    assert_eq!(calls.len(), 1);
    let verifier = &calls[0].1;
    assert!(verifier.len() >= 43);
    assert_eq!(
        URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())),
        s.challenge
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn state_cookie_secure_iff_https_origin(pool: PgPool) {
    let h = harness_with(pool, |c| c.app_origin = "https://portal.xperie.nz".into()).await;
    let s = start(&h, None).await;
    assert!(cookie_line(&s.set_cookies, STATE_COOKIE).ends_with("; Secure"));
    assert_eq!(
        s.location
            .query_pairs()
            .find(|(k, _)| k == "redirect_uri")
            .unwrap()
            .1,
        "https://portal.xperie.nz/api/auth/google/callback"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unverified_email_rejected(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let (meera, _) = h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    let res = flow(&h, None, |n| {
        let mut c = valid_claims(n, "sub-meera", "meera@xperie.nz", t0());
        c.email_verified = false;
        c
    })
    .await;
    assert_not_invited(&res);
    assert_eq!(user_row(&h, meera).await.1, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn state_mismatch_rejected(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let (meera, _) = h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    let s = start(&h, None).await;
    let claims = || Ok(valid_claims(&s.nonce, "sub-meera", "meera@xperie.nz", t0()));

    // Wrong state parameter.
    h.google.queue(claims());
    let res = callback_raw(&h, "code=c&state=not-the-state", Some(&s.cookie)).await;
    assert_not_invited(&res);
    // Missing state parameter.
    h.google.queue(claims());
    let res = callback_raw(&h, "code=c", Some(&s.cookie)).await;
    assert_not_invited(&res);
    // No cookie at all (state from another browser).
    h.google.queue(claims());
    let res = callback_raw(&h, &format!("code=c&state={}", enc(&s.state)), None).await;
    assert_not_invited(&res);
    // Tampered cookie (signature no longer matches).
    let mut tampered = s.cookie.clone();
    let last = tampered.pop().unwrap();
    tampered.push(if last == 'A' { 'B' } else { 'A' });
    h.google.queue(claims());
    let res = callback_raw(
        &h,
        &format!("code=c&state={}", enc(&s.state)),
        Some(&tampered),
    )
    .await;
    assert_not_invited(&res);
    // Garbage cookie.
    let res = callback_raw(
        &h,
        &format!("code=c&state={}", enc(&s.state)),
        Some("xp_google_oauth=garbage"),
    )
    .await;
    assert_not_invited(&res);
    // Expired state cookie (flow older than its lifetime).
    h.clock.set(t0() + chrono::Duration::minutes(11));
    h.google.queue(claims());
    let res = callback_raw(
        &h,
        &format!("code=c&state={}", enc(&s.state)),
        Some(&s.cookie),
    )
    .await;
    assert_not_invited(&res);

    assert!(
        h.google.calls().is_empty(),
        "no code exchange without a valid state"
    );
    assert_eq!(user_row(&h, meera).await.1, None);
    assert_eq!(session_count(&h).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn nonce_mismatch_rejected(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let (meera, _) = h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    for nonce in [Some("another-nonce"), None] {
        let res = flow(&h, None, |n| {
            let mut c = valid_claims(n, "sub-meera", "meera@xperie.nz", t0());
            c.nonce = nonce.map(str::to_string);
            c
        })
        .await;
        assert_not_invited(&res);
    }
    assert_eq!(user_row(&h, meera).await.1, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn expired_token_rejected(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    // exp == now is already expired; the injected clock decides, not the wall clock.
    for exp in [t0().timestamp() - 1, t0().timestamp()] {
        let res = flow(&h, None, |n| {
            let mut c = valid_claims(n, "sub-meera", "meera@xperie.nz", t0());
            c.exp = exp;
            c
        })
        .await;
        assert_not_invited(&res);
    }
    // One second before expiry is fine.
    let res = flow(&h, None, |n| {
        let mut c = valid_claims(n, "sub-meera", "meera@xperie.nz", t0());
        c.exp = t0().timestamp() + 1;
        c
    })
    .await;
    assert_eq!(location(&res), "/");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn wrong_audience_rejected(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    for aud in [
        vec!["someone-else.apps.googleusercontent.com".to_string()],
        vec![],
        vec!["other".to_string(), CLIENT_ID.to_string()], // multi-audience without matching azp
    ] {
        let res = flow(&h, None, |n| {
            let mut c = valid_claims(n, "sub-meera", "meera@xperie.nz", t0());
            c.aud = aud.clone();
            c
        })
        .await;
        assert_not_invited(&res);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn wrong_issuer_rejected(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    for iss in [
        "https://evil.example",
        "https://accounts.google.com/",
        "HTTPS://ACCOUNTS.GOOGLE.COM",
        "",
    ] {
        let res = flow(&h, None, |n| {
            let mut c = valid_claims(n, "sub-meera", "meera@xperie.nz", t0());
            c.iss = iss.into();
            c
        })
        .await;
        assert_not_invited(&res);
    }
}

/// Google documents BOTH `https://accounts.google.com` and `accounts.google.com` as valid ID-token
/// issuers. Accepting only one could lock every staff member out, and nothing here can test the
/// live service, so exactly these two are accepted.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn both_documented_google_issuers_are_accepted(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    let res = flow(&h, None, |n| {
        let mut c = valid_claims(n, "sub-meera", "meera@xperie.nz", t0());
        c.iss = "accounts.google.com".into();
        c
    })
    .await;
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(location(&res), "/");
    assert!(cookie_value(&set_cookies(&res), "xp_session").is_some());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn verifier_failure_and_provider_error_are_not_invited(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    let s = start(&h, None).await;
    h.google.queue(Err(GoogleError::Token));
    let res = callback_raw(
        &h,
        &format!("code=c&state={}", enc(&s.state)),
        Some(&s.cookie),
    )
    .await;
    assert_not_invited(&res);
    // The user denied consent: Google redirects back with `error=access_denied`.
    let s = start(&h, None).await;
    let res = callback_raw(
        &h,
        &format!("error=access_denied&state={}", enc(&s.state)),
        Some(&s.cookie),
    )
    .await;
    assert_not_invited(&res);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unknown_sub_without_invitation_not_invited_same_redirect_as_wrong_hd(pool: PgPool) {
    let h = harness(pool).await;
    h.admin_user().await;

    // Valid Workspace token, but nobody invited this person.
    let unknown = flow(&h, None, good("sub-stranger", "stranger@xperie.nz", t0())).await;
    // Wrong hd.
    let wrong_hd = flow(&h, None, |n| {
        let mut c = valid_claims(n, "sub-x", "x@gmail.com", t0());
        c.hd = Some("gmail.com".into());
        c
    })
    .await;
    // Bad state.
    let s = start(&h, None).await;
    let bad_state = callback_raw(&h, "code=c&state=nope", Some(&s.cookie)).await;

    let shape = |r: &Response<Body>| {
        let mut headers: Vec<(String, String)> = r
            .headers()
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_str().unwrap().to_string()))
            .collect();
        headers.sort();
        (r.status(), headers)
    };
    assert_eq!(shape(&unknown), shape(&wrong_hd));
    assert_eq!(shape(&unknown), shape(&bad_state));
    assert_not_invited(&unknown);
    // No user was created for the stranger.
    let n: i64 =
        sqlx::query_scalar("select count(*) from app.users where email = 'stranger@xperie.nz'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(n, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn staff_with_client_side_user_cannot_sign_in_with_google(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let p1 = h.studio.project(company, "P1", "Launch").await.unwrap();

    // An invited client user with a pending (client) invitation whose email is on the studio domain.
    let dev = h
        .studio
        .user(db::testing::NewUser {
            side: domain::principal::Side::Client,
            display_name: "Dev",
            email: Some("dev@xperie.nz"),
            phone: None,
            google_sub: None,
            status: db::testing::UserStatus::Invited,
        })
        .await
        .unwrap();
    h.studio.link_client(dev, company).await.unwrap();
    h.studio
        .member(
            p1,
            dev,
            Some(h.roles.client_reviewer),
            db::testing::MemberStatus::Invited,
        )
        .await
        .unwrap();
    let inv = h
        .studio
        .invitation(db::testing::NewInvitation {
            side: domain::principal::Side::Client,
            identifier: "dev@xperie.nz",
            user_id: dev,
            role_id: h.roles.client_reviewer,
            project_id: Some(p1),
            invited_by: admin,
            expires_at: t0() + chrono::Duration::days(7),
        })
        .await
        .unwrap();
    // And an active client user with no invitation.
    let active = h
        .studio
        .client(company, "Active", "active@xperie.nz")
        .await
        .unwrap();

    for (sub, email) in [
        ("sub-dev", "dev@xperie.nz"),
        ("sub-active", "active@xperie.nz"),
    ] {
        let res = flow(&h, None, |n| valid_claims(n, sub, email, t0())).await;
        assert_not_invited(&res);
    }
    assert_eq!(user_row(&h, dev).await, ("invited".to_string(), None));
    assert_eq!(user_row(&h, active).await.1, None);
    assert!(
        !invitation_accepted(&h, inv).await,
        "client invitation untouched"
    );
    assert_eq!(session_count(&h).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn freelancer_cannot_sign_in_with_google(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
    let free = h
        .studio
        .freelancer("Fran", "fran@xperie.nz", h.roles.freelancer, day)
        .await
        .unwrap();
    // Even with a pending studio invitation for the freelancer's email.
    h.studio
        .invitation(db::testing::NewInvitation {
            side: domain::principal::Side::Studio,
            identifier: "fran@xperie.nz",
            user_id: free,
            role_id: h.roles.freelancer,
            project_id: None,
            invited_by: admin,
            expires_at: t0() + chrono::Duration::days(7),
        })
        .await
        .unwrap();
    let res = flow(&h, None, good("sub-fran", "fran@xperie.nz", t0())).await;
    assert_not_invited(&res);
    assert_eq!(user_row(&h, free).await.1, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn google_sub_cannot_be_rebound_to_another_user(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let (meera, _) = h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    flow(&h, None, good("sub-meera", "meera@xperie.nz", t0())).await;
    assert_eq!(user_row(&h, meera).await.1.as_deref(), Some("sub-meera"));

    // A second pending invitation for the same user, presented with a different Google account.
    h.studio
        .invitation(db::testing::NewInvitation {
            side: domain::principal::Side::Studio,
            identifier: "meera@xperie.nz",
            user_id: meera,
            role_id: h.roles.lead,
            project_id: None,
            invited_by: admin,
            expires_at: t0() + chrono::Duration::days(7),
        })
        .await
        .unwrap();
    let res = flow(&h, None, good("sub-attacker", "meera@xperie.nz", t0())).await;
    assert_not_invited(&res);
    assert_eq!(user_row(&h, meera).await.1.as_deref(), Some("sub-meera"));
    let pending: i64 = sqlx::query_scalar(
        "select count(*) from app.invitations where user_id = $1 and accepted_at is null",
    )
    .bind(meera.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(pending, 1, "failed bind leaves the invitation pending");

    // The definer function itself refuses to overwrite.
    let rebound: bool = sqlx::query_scalar("select app.auth_bind_google_sub($1, 'sub-other')")
        .bind(meera.as_uuid())
        .fetch_one(&h.db.app)
        .await
        .unwrap();
    assert!(!rebound);
    // Another user cannot take a sub that is already bound (unique).
    let (other, _) = h.invited_staff("Other", "other@xperie.nz", admin).await;
    let taken = sqlx::query_scalar::<_, bool>("select app.auth_bind_google_sub($1, 'sub-meera')")
        .bind(other.as_uuid())
        .fetch_one(&h.db.app)
        .await;
    assert!(!matches!(taken, Ok(true)));
    assert_eq!(user_row(&h, other).await.1, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invitation_consumed_once_on_google_bind(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let (meera, inv) = h.invited_staff("Meera", "meera@xperie.nz", admin).await;

    let first = flow(&h, None, good("sub-meera", "meera@xperie.nz", t0())).await;
    assert_eq!(location(&first), "/");
    assert!(invitation_accepted(&h, inv).await);

    // Someone else with the same verified email cannot reuse the consumed invitation.
    let second = flow(&h, None, good("sub-second", "meera@xperie.nz", t0())).await;
    assert_not_invited(&second);
    assert_eq!(user_row(&h, meera).await.1.as_deref(), Some("sub-meera"));

    // The real owner still signs in by sub, without any invitation.
    let again = flow(&h, None, good("sub-meera", "meera@xperie.nz", t0())).await;
    assert_eq!(location(&again), "/");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn expired_or_revoked_invitation_does_not_bind(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let (meera, inv) = h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    let (rev, rev_inv) = h.invited_staff("Rev", "rev@xperie.nz", admin).await;
    sqlx::query("update app.invitations set revoked_at = $2 where id = $1")
        .bind(rev_inv.as_uuid())
        .bind(t0())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let res = flow(&h, None, good("sub-rev", "rev@xperie.nz", t0())).await;
    assert_not_invited(&res);
    assert_eq!(user_row(&h, rev).await.1, None);

    h.clock.set(t0() + chrono::Duration::days(8));
    let res = flow(&h, None, |n| {
        valid_claims(
            n,
            "sub-meera",
            "meera@xperie.nz",
            t0() + chrono::Duration::days(8),
        )
    })
    .await;
    assert_not_invited(&res);
    assert_eq!(user_row(&h, meera).await.1, None);
    assert!(!invitation_accepted(&h, inv).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivated_staff_cannot_sign_in_with_google(pool: PgPool) {
    let h = harness(pool).await;
    h.admin_user().await;
    let staff = h
        .studio
        .staff("Gone", "gone@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let sub = user_row(&h, staff).await.1.unwrap();
    h.studio
        .set_user_status(staff, db::testing::UserStatus::Deactivated)
        .await
        .unwrap();
    let res = flow(&h, None, good(&sub, "gone@xperie.nz", t0())).await;
    assert_not_invited(&res);
    assert_eq!(session_count(&h).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn start_without_google_configuration_does_not_redirect_to_google(pool: PgPool) {
    let h = harness_with(pool, |c| c.google_client_id.clear()).await;
    let res = h.get("/api/auth/google/start", None).await;
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(location(&res), "/sign-in?error=google_unavailable");
    assert!(set_cookies(&res).is_empty());
}

// ---------------------------------------------------------------------------------------------
// Plan 8 H6: the verified address must be at a Workspace domain; no tokens from the future
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn google_email_domain_must_match(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let (meera, _) = h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    // A Workspace account (hd matches) whose verified address is elsewhere.
    let res = flow(&h, None, |n| {
        valid_claims(n, "sub-meera", "meera@gmail.com", t0())
    })
    .await;
    assert_not_invited(&res);
    assert_eq!(session_count(&h).await, 0);
    assert_eq!(user_row(&h, meera).await.1, None, "not bound");
    // The same account with its Workspace address signs in.
    let res = flow(&h, None, good("sub-meera", "meera@xperie.nz", t0())).await;
    assert_eq!(location(&res), "/");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn google_iat_in_future_refused(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    h.invited_staff("Meera", "meera@xperie.nz", admin).await;
    let res = flow(&h, None, |n| {
        let mut c = valid_claims(n, "sub-meera", "meera@xperie.nz", t0());
        c.iat = Some((t0() + chrono::Duration::minutes(6)).timestamp());
        c
    })
    .await;
    assert_not_invited(&res);
    assert_eq!(session_count(&h).await, 0);
    let res = flow(&h, None, |n| {
        let mut c = valid_claims(n, "sub-meera", "meera@xperie.nz", t0());
        c.iat = Some((t0() + chrono::Duration::minutes(4)).timestamp());
        c
    })
    .await;
    assert_eq!(location(&res), "/", "within the clock skew");
}

// ---------------------------------------------------------------------------------------------
// Sign-in options (the sign-in page's tabs)
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sign_in_options_lists_the_team_domains(pool: PgPool) {
    let h = harness_with(pool, |c| {
        c.google_workspace_domain = "Xperie.nz, xplorazzi.com ,".into()
    })
    .await;
    let res = h.get("/api/auth/sign-in-options", None).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    let body = body_json(res).await;
    assert_eq!(body["google"], true);
    assert_eq!(
        body["team_domains"],
        serde_json::json!(["xperie.nz", "xplorazzi.com"])
    );
    // No WhatsApp sign-in template here: codes by email only.
    assert_eq!(body["whatsapp"], false);
    // Nothing else: no account, no studio, no settings.
    assert_eq!(body.as_object().unwrap().len(), 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sign_in_options_without_google(pool: PgPool) {
    let h = harness_with(pool, |c| c.google_client_id = String::new()).await;
    let body = body_json(h.get("/api/auth/sign-in-options", None).await).await;
    assert_eq!(body["google"], false);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sign_in_options_say_whether_codes_go_by_whatsapp(pool: PgPool) {
    let h = harness_with(pool, |c| c.whatsapp_otp_template = "xp_sign_in_code".into()).await;
    let body = body_json(h.get("/api/auth/sign-in-options", None).await).await;
    assert_eq!(body["whatsapp"], true);
}
