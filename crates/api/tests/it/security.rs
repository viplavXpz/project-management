//! Plan 8 H6: the cross-site guard, `no-store`, the `__Host-` session cookie and the refusal of
//! control characters in JSON strings (`api::security`).

use axum::{
    body::Body,
    http::{Method, Request, Response, StatusCode, header},
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

const APP_ORIGIN: &str = "http://localhost:5173";

async fn post(
    h: &Harness,
    uri: &str,
    cookie: Option<&str>,
    extra: &[(&str, &str)],
    body: Option<Value>,
) -> Response<Body> {
    let mut req = Request::post(uri);
    if let Some(c) = cookie {
        req = req.header(header::COOKIE, c);
    }
    for (k, v) in extra {
        req = req.header(*k, *v);
    }
    let body = match body {
        Some(b) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(b.to_string())
        }
        None => Body::empty(),
    };
    h.send(req.body(body).unwrap()).await
}

const CROSS: &[&[(&str, &str)]] = &[
    &[("sec-fetch-site", "cross-site")],
    &[("sec-fetch-site", "same-site")],
    &[("sec-fetch-site", "cross-site"), ("origin", APP_ORIGIN)],
    &[("origin", "https://evil.example")],
    &[("origin", "null")],
];

const SAME: &[&[(&str, &str)]] = &[
    &[("sec-fetch-site", "same-origin")],
    &[("sec-fetch-site", "none")],
    &[("origin", APP_ORIGIN)],
    &[],
];

async fn assert_cross_site(res: Response<Body>, what: &str) {
    assert_eq!(res.status(), StatusCode::FORBIDDEN, "{what}");
    assert_eq!(
        res.headers().get(header::CACHE_CONTROL).unwrap(),
        "no-store"
    );
    assert_eq!(
        body_json(res).await,
        json!({"error": "cross_site"}),
        "{what}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cross_site_post_refused(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let session = h.session_for(admin).await;
    let cookie = format!("xp_session={session}");
    for headers in CROSS {
        let res = post(
            &h,
            "/api/companies",
            Some(&cookie),
            headers,
            Some(json!({"name": "Forged Co"})),
        )
        .await;
        assert_cross_site(res, &format!("{headers:?}")).await;
    }
    let n: i64 = sqlx::query_scalar("select count(*) from app.companies")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0, "nothing written");
    // Reads are not affected.
    let mut req = Request::get("/api/me").header(header::COOKIE, &cookie);
    req = req.header("sec-fetch-site", "cross-site");
    assert_eq!(
        h.send(req.body(Body::empty()).unwrap()).await.status(),
        StatusCode::OK
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn same_origin_post_allowed(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let session = h.session_for(admin).await;
    let cookie = format!("xp_session={session}");
    for (i, headers) in SAME.iter().enumerate() {
        let res = post(
            &h,
            "/api/companies",
            Some(&cookie),
            headers,
            Some(json!({"name": format!("Company {i}")})),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CREATED, "{headers:?}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bodyless_posts_covered(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let riya = h
        .studio
        .client(company, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    let session = h.session_for(admin).await;
    let cookie = format!("xp_session={session}");
    let (_, invitation) = h.invited_staff("Meera", "meera@xperie.nz", admin).await;

    let routes = [
        format!("/api/admin/preview/{riya}"),
        format!("/api/admin/invitations/{invitation}/resend"),
        "/api/admin/preview/exit".to_string(),
        "/api/auth/sign-out".to_string(),
    ];
    for uri in &routes {
        for headers in CROSS {
            let res = post(&h, uri, Some(&cookie), headers, None).await;
            assert_cross_site(res, &format!("{uri} {headers:?}")).await;
        }
    }
    // Nothing happened: still signed in, no preview session, no resend.
    assert_eq!(h.me(&session).await.status(), StatusCode::OK);
    let previews: i64 =
        sqlx::query_scalar("select count(*) from app.sessions where preview_target_id is not null")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(previews, 0);

    // Same-origin requests reach the handlers.
    let res = post(
        &h,
        &format!("/api/admin/preview/{riya}"),
        Some(&cookie),
        &[("sec-fetch-site", "same-origin")],
        None,
    )
    .await;
    assert_ne!(res.status(), StatusCode::FORBIDDEN);
    let res = post(
        &h,
        "/api/auth/sign-out",
        Some(&cookie),
        &[("origin", APP_ORIGIN)],
        None,
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn api_responses_are_no_store(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let session = h.session_for(admin).await;
    let cookie = format!("xp_session={session}");
    for (uri, cookie, status) in [
        ("/api/me", Some(cookie.as_str()), StatusCode::OK),
        ("/api/me", None, StatusCode::UNAUTHORIZED),
        ("/api/health", None, StatusCode::OK),
        (
            &*format!("/api/projects/{}", Uuid::now_v7()),
            Some(cookie.as_str()),
            StatusCode::NOT_FOUND,
        ),
    ] {
        let res = h.get(uri, cookie).await;
        assert_eq!(res.status(), status, "{uri}");
        assert_eq!(
            res.headers()
                .get(header::CACHE_CONTROL)
                .map(|v| v.to_str().unwrap()),
            Some("no-store"),
            "{uri}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn session_cookie_is_host_prefixed(pool: PgPool) {
    let h = harness_with(pool, |c| {
        c.app_origin = "https://portal.example.com".into();
        c.session_cookie_name = api::config::HOST_SESSION_COOKIE.into();
    })
    .await;
    let admin = h.admin_user().await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let riya = h
        .studio
        .client(company, "Riya", "riya@kestrel.com")
        .await
        .unwrap();

    // Sign in with a code: the session cookie is __Host- prefixed, Secure, Path=/, no Domain.
    let res = post(
        &h,
        "/api/auth/code/request",
        None,
        &[],
        Some(json!({"identifier": "riya@kestrel.com", "channel": "email"})),
    )
    .await;
    let bind = cookie_value(&set_cookies(&res), "xp_otp_bind").unwrap();
    let challenge = body_json(res).await["challenge_id"].clone();
    let mut text = String::new();
    for _ in 0..200 {
        if let Some(m) = h.email.sent().first() {
            text = m.text.clone();
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let code: String = text
        .split(|c: char| !c.is_ascii_digit())
        .find(|w| w.len() == 6)
        .unwrap()
        .to_string();
    let res = post(
        &h,
        "/api/auth/code/verify",
        Some(&format!("xp_otp_bind={bind}")),
        &[],
        Some(json!({"challenge_id": challenge, "code": code})),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let line = cookie_line(&cookies, "__Host-xp_session");
    for attr in ["Path=/", "Secure", "HttpOnly", "SameSite=Lax"] {
        assert!(line.contains(attr), "{attr} missing: {line}");
    }
    assert!(!line.to_ascii_lowercase().contains("domain="), "{line}");
    let token = cookie_value(&cookies, "__Host-xp_session").unwrap();

    let me = |cookie: String| {
        let h = &h;
        async move {
            h.send(
                Request::builder()
                    .method(Method::GET)
                    .uri("/api/me")
                    .header(header::COOKIE, cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .status()
        }
    };
    assert_eq!(
        me(format!("__Host-xp_session={token}")).await,
        StatusCode::OK
    );
    // The old name is not read (no users before launch: no migration window).
    assert_eq!(
        me(format!("xp_session={token}")).await,
        StatusCode::UNAUTHORIZED
    );

    // A preview keeps the Admin's own session in a __Host- cookie too.
    let admin_session = h.session_for(admin).await;
    let res = post(
        &h,
        &format!("/api/admin/preview/{riya}"),
        Some(&format!("__Host-xp_session={admin_session}")),
        &[("sec-fetch-site", "same-origin")],
        None,
    )
    .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let saved = cookie_line(&cookies, "__Host-xp_session_admin");
    assert!(
        saved.contains("Secure") && saved.contains("Path=/"),
        "{saved}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn nul_in_any_json_string_is_422(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let session = h.session_for(admin).await;
    let cookie = format!("xp_session={session}");
    let id = Uuid::now_v7();
    let cases: Vec<(Method, String, Value)> = vec![
        (
            Method::POST,
            "/api/companies".into(),
            json!({"name": "Bad\u{0}Co"}),
        ),
        (
            Method::POST,
            "/api/projects".into(),
            json!({"company_id": id, "code": "QA-1", "name": "x\u{0}"}),
        ),
        (
            Method::PATCH,
            format!("/api/projects/{id}"),
            json!({"name": "ok", "nested": {"deep": ["fine", "bad\u{1b}"]}}),
        ),
        (
            Method::POST,
            "/api/auth/code/request".into(),
            json!({"identifier": "a\u{0}@x.com", "channel": "email"}),
        ),
        (
            Method::POST,
            "/api/admin/invitations/studio".into(),
            json!({"email": "meera@xperie.nz\u{0}", "role_id": id}),
        ),
        (
            Method::POST,
            format!("/api/projects/{id}/milestones"),
            json!({"name": "Look\u{7}dev"}),
        ),
        (
            Method::POST,
            format!("/api/projects/{id}/date-changes/record"),
            json!({"note": "agreed\u{0}"}),
        ),
        (
            Method::POST,
            format!("/api/admin/people/{id}/erase"),
            json!({"confirm_name": "x", "reason": "r\u{1f}", "redact_notes": []}),
        ),
        (
            Method::PUT,
            format!("/api/admin/roles/{id}"),
            json!({"name": "Role", "caps": ["a\u{0}"]}),
        ),
        (
            Method::POST,
            "/api/companies".into(),
            json!({"na\u{0}me": "Key With NUL"}),
        ),
    ];
    assert!(cases.len() >= 10);
    for (method, uri, body) in cases {
        let res = h
            .send(
                Request::builder()
                    .method(method.clone())
                    .uri(&uri)
                    .header(header::COOKIE, &cookie)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body.to_string()))
                    .unwrap(),
            )
            .await;
        assert_eq!(
            res.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{method} {uri}"
        );
        assert_eq!(
            body_json(res).await,
            json!({"error": "bad_characters"}),
            "{method} {uri}"
        );
    }
    let n: i64 = sqlx::query_scalar("select count(*) from app.companies")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0);
    // Tabs, line feeds and carriage returns pass the check (a route may still refuse them by its
    // own rules, with its own code).
    for name in ["Kestrel\tStudios", "Kestrel\nStudios", "Kestrel\r\nStudios"] {
        let res = h
            .call(
                Method::POST,
                "/api/companies",
                Some(&session),
                Some(json!({ "name": name })),
            )
            .await;
        assert_ne!(
            body_json_or_null(res).await,
            json!({"error": "bad_characters"}),
            "{name:?}"
        );
    }
    // Malformed JSON is still the handler's 4xx, not a 422 from the check.
    let res = h
        .send(
            Request::post("/api/companies")
                .header(header::COOKIE, &cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from("{not json"))
                .unwrap(),
        )
        .await;
    assert!(res.status().is_client_error());
    assert_ne!(
        body_json_or_null(res).await,
        json!({"error": "bad_characters"})
    );
}

async fn body_json_or_null(res: Response<Body>) -> Value {
    use http_body_util::BodyExt;
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

/// Gate S-6: a NUL or another C0 control character in the decoded path or query is refused with
/// `422 bad_characters` before any handler, for every method.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn control_characters_in_path_or_query_are_422(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let session = h.session_for(admin).await;
    let cookie = format!("xp_session={session}");
    for (method, uri) in [
        (Method::GET, "/api/projects/abc%00def"),
        (Method::GET, "/api/admin/audit?actor=%00"),
        (Method::GET, "/api/admin/audit?q=a%1Bb"),
        (Method::GET, "/api/admin/audit?q=line%0Abreak"),
        (Method::DELETE, "/api/projects/x%09y"),
        (Method::GET, "/api/me?%00=1"),
    ] {
        let res = h
            .send(
                Request::builder()
                    .method(method.clone())
                    .uri(uri)
                    .header(header::COOKIE, &cookie)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(
            res.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{method} {uri}"
        );
        assert_eq!(
            body_json(res).await,
            json!({"error": "bad_characters"}),
            "{method} {uri}"
        );
    }
    // Ordinary encoded characters pass.
    let res = h.get("/api/me?x=a%20b%2Fc", Some(&cookie)).await;
    assert_eq!(res.status(), StatusCode::OK);
}

/// Round 5, 9.3: a HEAD runs the GET handler (axum answers it from the GET route), so the
/// writing GETs refuse it from another site too: the sales exports would audit a download.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cross_site_head_to_a_writing_get_refused(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = db::sales::testing::world_in(&h.studio, &mut c, h.roles)
        .await
        .unwrap();
    drop(c);
    let lead = h.session_for(w.lead).await;
    let exported = async || -> i64 {
        sqlx::query_scalar(
            "select count(*) from app.audit_events where action = 'sales.exported' and actor_user_id = $1",
        )
        .bind(w.lead.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
    };
    let head = |uri: &str, site: &str| {
        Request::head(uri)
            .header(header::COOKIE, format!("xp_session={lead}"))
            .header("sec-fetch-site", site)
            .body(Body::empty())
            .unwrap()
    };
    let uris = [
        "/api/sales/people/export",
        "/api/sales/companies/export",
        "/api/sales/numbers.csv?by=rep&from=2026-11-01&to=2026-12-31",
    ];
    for uri in uris {
        for site in ["cross-site", "same-site"] {
            let res = h.send(head(uri, site)).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "HEAD {uri} {site}");
        }
    }
    assert_eq!(exported().await, 0, "a refused HEAD audits nothing");
    // The web's own (same-origin) HEAD still reaches the handler.
    let res = h
        .send(head("/api/sales/people/export", "same-origin"))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
}

/// Round 6, 5.5: an Apollo list's preview remembers each ask (it keeps the reading going, and
/// fails one whose job died), so another site may not start it, by GET or HEAD.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cross_site_ask_for_an_apollo_preview_refused(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = db::sales::testing::world_in(&h.studio, &mut c, h.roles)
        .await
        .unwrap();
    drop(c);
    let lead = h.session_for(w.lead).await;
    let uri = format!("/api/sales/imports/{}/preview", Uuid::now_v7());
    let ask = |method: &str, site: &str| {
        Request::builder()
            .method(method)
            .uri(&uri)
            .header(header::COOKIE, format!("xp_session={lead}"))
            .header("sec-fetch-site", site)
            .body(Body::empty())
            .unwrap()
    };
    for method in ["GET", "HEAD"] {
        for site in ["cross-site", "same-site"] {
            let res = h.send(ask(method, site)).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{method} {site}");
        }
    }
    // The page's own ask reaches the handler (no such preview here).
    let res = h.send(ask("GET", "same-origin")).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}
