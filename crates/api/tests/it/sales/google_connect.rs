//! Lane E, Task E1: Connect Google (a rep's own mail and calendar consent).
//!
//! Also holds the lane's shared test helpers ([`G`]), used by `email.rs` and `meetings.rs`.

use std::sync::Arc;

use api::sales_deps::google::{FAKE_KEY, GoogleDeps};
use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use db::sales::testing::{self as fx, SalesWorld};
use domain::clock::Clock;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use providers::gcal::FakeCalendar;
use providers::gmail::FakeMailbox;
use providers::google_oauth::{FakeGoogleOAuth, SCOPES};
use serde_json::Value;
use sqlx::PgPool;

use crate::common::*;

/// A harness whose Google services are fakes the test holds.
pub(super) struct G {
    pub h: Harness,
    pub w: SalesWorld,
    pub oauth: Arc<FakeGoogleOAuth>,
    pub mail: Arc<FakeMailbox>,
    pub cal: Arc<FakeCalendar>,
}

pub(super) async fn g_harness(pool: PgPool) -> G {
    g_harness_with_key(pool, Some(FAKE_KEY)).await
}

pub(super) async fn g_harness_with_key(pool: PgPool, key: Option<[u8; 32]>) -> G {
    g_harness_full(pool, key, |_| {}).await
}

/// [`g_harness`] with the API's configuration changed (a short request time limit, say).
pub(super) async fn g_harness_with(
    pool: PgPool,
    tweak: impl FnOnce(&mut api::config::Config),
) -> G {
    g_harness_full(pool, Some(FAKE_KEY), tweak).await
}

async fn g_harness_full(
    pool: PgPool,
    key: Option<[u8; 32]>,
    tweak: impl FnOnce(&mut api::config::Config),
) -> G {
    let mut h = harness_with(pool, tweak).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    drop(c);
    let oauth = Arc::new(FakeGoogleOAuth::new());
    let mail = Arc::new(FakeMailbox::new());
    let cal = Arc::new(FakeCalendar::new());
    let mut deps = api::sales_deps::SalesDeps::fake();
    deps.google = GoogleDeps::with_fakes(key, oauth.clone(), mail.clone(), cal.clone());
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

/// The query value `name` of a URL.
pub(super) fn query_param(url: &str, name: &str) -> Option<String> {
    let full = if url.starts_with('/') {
        format!("http://x{url}")
    } else {
        url.to_string()
    };
    url::Url::parse(&full)
        .ok()?
        .query_pairs()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
}

impl G {
    /// A signed-in request with optional extra cookie and JSON body.
    pub async fn req(
        &self,
        method: Method,
        uri: &str,
        session: &str,
        extra_cookie: Option<&str>,
        body: Option<Value>,
    ) -> axum::http::Response<Body> {
        let cookie = match extra_cookie {
            Some(c) => format!("xp_session={session}; {c}"),
            None => format!("xp_session={session}"),
        };
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::COOKIE, cookie);
        let body = match body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        self.h.send(req.body(body).unwrap()).await
    }

    /// Start Connect Google: `(state cookie "name=value", state param)`.
    pub async fn start(&self, session: &str) -> (String, String) {
        let res = self
            .req(
                Method::GET,
                "/api/sales/google/connect",
                session,
                None,
                None,
            )
            .await;
        assert_eq!(res.status(), StatusCode::FOUND);
        let state = query_param(&location(&res), "state").expect("state in the consent url");
        let cookies = set_cookies(&res);
        let value = cookie_value(&cookies, "xp_sales_google").expect("state cookie");
        (format!("xp_sales_google={value}"), state)
    }

    /// Come back from Google with `code` (the fake: the consenting account's address).
    pub async fn come_back(&self, session: &str, cookie: &str, state: &str, code: &str) -> String {
        let uri = format!(
            "/api/sales/google/callback?code={}&state={}",
            urlencode(code),
            urlencode(state)
        );
        let res = self
            .req(Method::GET, &uri, session, Some(cookie), None)
            .await;
        assert_eq!(res.status(), StatusCode::FOUND);
        location(&res)
    }

    /// Connect `user` (whose portal address is `email`) and return their session.
    pub async fn connected(&self, user: UserId, email: &str) -> String {
        let s = self.h.session_for(user).await;
        let (cookie, state) = self.start(&s).await;
        let to = self.come_back(&s, &cookie, &state, email).await;
        assert_eq!(to, "/settings/email?google=connected");
        s
    }

    /// A person owned by `owner` with `email`.
    pub async fn person(&self, owner: UserId, name: &str, email: Option<&str>) -> SalesPersonId {
        let mut c = self.h.db.admin.acquire().await.unwrap();
        let co = fx::company(&mut c, self.w.studio, Some(owner), &format!("{name} Co"))
            .await
            .unwrap();
        let p = fx::person(&mut c, co, name, "UNKNOWN", Some("+919876501234"))
            .await
            .unwrap();
        sqlx::query("update app.sales_people set email = $2 where id = $1")
            .bind(p.as_uuid())
            .bind(email)
            .execute(&mut *c)
            .await
            .unwrap();
        p
    }

    pub async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.h.db.admin)
            .await
            .unwrap()
    }
}

pub(super) fn urlencode(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn connect_redirects_with_exactly_the_three_scopes(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.h.session_for(g.w.rep_a).await;
    let res = g
        .req(Method::GET, "/api/sales/google/connect", &s, None, None)
        .await;
    assert_eq!(res.status(), StatusCode::FOUND);
    let to = location(&res);
    assert!(
        to.starts_with("https://accounts.google.com/o/oauth2/v2/auth?"),
        "{to}"
    );
    assert_eq!(query_param(&to, "scope").unwrap(), SCOPES.join(" "));
    assert_eq!(query_param(&to, "access_type").as_deref(), Some("offline"));
    assert_eq!(query_param(&to, "prompt").as_deref(), Some("consent"));
    assert_eq!(
        query_param(&to, "include_granted_scopes").as_deref(),
        Some("false")
    );
    assert_eq!(
        query_param(&to, "login_hint").as_deref(),
        Some("ravi@xperie.nz")
    );
    assert!(
        query_param(&to, "redirect_uri")
            .unwrap()
            .ends_with("/api/sales/google/callback")
    );
    let cookies = set_cookies(&res);
    let line = cookie_line(&cookies, "xp_sales_google");
    assert!(line.contains("HttpOnly") && line.contains("Path=/api/sales/google"));
    // An artist has no sales area at all.
    let artist = g.h.session_for(g.w.artist).await;
    let res = g
        .req(
            Method::GET,
            "/api/sales/google/connect",
            &artist,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn callback_with_a_different_google_account_is_refused_and_stores_nothing(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.h.session_for(g.w.rep_a).await;
    let (cookie, state) = g.start(&s).await;
    let to = g
        .come_back(&s, &cookie, &state, "ravi.personal@gmail.com")
        .await;
    assert_eq!(to, "/settings/email?google=wrong_account");
    assert_eq!(
        g.count("select count(*) from app.sales_google_connections")
            .await,
        0
    );
    // The grant is given back to Google.
    assert_eq!(
        g.oauth.revoked(),
        vec!["fake-refresh.ravi.personal@gmail.com"]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn callback_stores_encrypted_tokens(pool: PgPool) {
    let g = g_harness(pool).await;
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let (refresh, access, state, email): (Vec<u8>, Vec<u8>, String, String) = sqlx::query_as(
        "select refresh_token_enc, access_token_enc, state, email from app.sales_google_connections",
    )
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(state, "connected");
    assert_eq!(email, "ravi@xperie.nz");
    for blob in [&refresh, &access] {
        assert!(
            !blob.windows(5).any(|w| w == b"fake-"),
            "token stored in clear"
        );
        assert!(!blob.windows(4).any(|w| w == b"ravi"));
    }
    // The first mailbox check is queued for this rep.
    assert_eq!(
        g.count(
            "select count(*) from app.sales_jobs where kind = 'google.mailbox_check' \
             and payload ->> 'user_id' is not null"
        )
        .await,
        1
    );
    // A colleague, even the sales lead, cannot read the row.
    for who in [g.w.rep_b, g.w.lead] {
        let n: i64 = db::tx::with_user(&g.h.db.app, who, async |c| {
            sqlx::query_scalar("select count(*) from app.sales_google_connections")
                .fetch_one(c)
                .await
        })
        .await
        .unwrap();
        assert_eq!(n, 0);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_wrong_state_is_refused(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.h.session_for(g.w.rep_a).await;
    let (cookie, _state) = g.start(&s).await;
    let to = g
        .come_back(&s, &cookie, "not-the-state", "ravi@xperie.nz")
        .await;
    assert_eq!(to, "/settings/email?google=failed");
    // Another rep cannot finish this rep's attempt either.
    let other = g.h.session_for(g.w.rep_b).await;
    let (cookie, state) = g.start(&s).await;
    let to = g.come_back(&other, &cookie, &state, "rina@xperie.nz").await;
    assert_eq!(to, "/settings/email?google=failed");
    // Without the cookie at all.
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/google/callback?code=x&state={state}"),
            &s,
            None,
            None,
        )
        .await;
    assert_eq!(location(&res), "/settings/email?google=failed");
    assert!(g.oauth.exchanges().is_empty(), "no code was exchanged");
    assert_eq!(
        g.count("select count(*) from app.sales_google_connections")
            .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_declined_or_partial_consent_stores_nothing(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.h.session_for(g.w.rep_a).await;
    let (cookie, state) = g.start(&s).await;
    let res = g
        .req(
            Method::GET,
            &format!("/api/sales/google/callback?error=access_denied&state={state}"),
            &s,
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(location(&res), "/settings/email?google=declined");
    g.oauth.grant_only(&SCOPES[..2]);
    let (cookie, state) = g.start(&s).await;
    let to = g.come_back(&s, &cookie, &state, "ravi@xperie.nz").await;
    assert_eq!(to, "/settings/email?google=missing_access");
    assert_eq!(
        g.count("select count(*) from app.sales_google_connections")
            .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn status_never_returns_a_token(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.h.session_for(g.w.rep_a).await;
    let res = g
        .req(Method::GET, "/api/sales/google", &s, None, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        body_json(res).await,
        serde_json::json!({ "state": "not_connected", "email": null, "checked_at": null })
    );
    g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let res = g
        .req(Method::GET, "/api/sales/google", &s, None, None)
        .await;
    let text = body_json(res).await.to_string();
    assert_eq!(
        text,
        r#"{"checked_at":null,"email":"ravi@xperie.nz","state":"connected"}"#.to_string()
    );
    assert!(!text.contains("fake-"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn disconnect_revokes_and_deletes(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let res = g
        .req(Method::DELETE, "/api/sales/google", &s, None, None)
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(g.oauth.revoked(), vec!["fake-refresh.ravi@xperie.nz"]);
    assert_eq!(
        g.count("select count(*) from app.sales_google_connections")
            .await,
        0
    );
    let res = g
        .req(Method::GET, "/api/sales/google", &s, None, None)
        .await;
    assert_eq!(body_json(res).await["state"], "not_connected");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_refresh_refused_by_google_marks_needs_reconnect(pool: PgPool) {
    use api::sales_deps::google::{Ctx, GoogleAuthError, access_token};
    let g = g_harness(pool).await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let me = g.w.rep_a;
    // A fresh token is used as it is.
    let t = access_token(&g.h.state, Ctx::User(me), me).await.unwrap();
    assert!(t.starts_with("fake-access.ravi@xperie.nz."));
    assert_eq!(g.oauth.refreshes(), 0);
    // Within two minutes of expiry it is refreshed.
    g.h.clock
        .set(g.h.clock.now() + chrono::Duration::seconds(3600 - 100));
    let t2 = access_token(&g.h.state, Ctx::User(me), me).await.unwrap();
    assert_ne!(t, t2);
    assert_eq!(g.oauth.refreshes(), 1);
    // Google revokes the grant (password change): the next refresh marks the connection.
    g.oauth.kill_grant("ravi@xperie.nz");
    g.h.clock
        .set(g.h.clock.now() + chrono::Duration::seconds(3600));
    let err = access_token(&g.h.state, Ctx::System(g.w.studio), me)
        .await
        .unwrap_err();
    assert!(matches!(err, GoogleAuthError::NeedsReconnect), "{err:?}");
    let res = g
        .req(Method::GET, "/api/sales/google", &s, None, None)
        .await;
    assert_eq!(body_json(res).await["state"], "needs_reconnect");
    // Connecting again clears it.
    g.connected(me, "ravi@xperie.nz").await;
    let res = g
        .req(Method::GET, "/api/sales/google", &s, None, None)
        .await;
    assert_eq!(body_json(res).await["state"], "connected");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn without_a_key_connect_is_not_set_up(pool: PgPool) {
    let g = g_harness_with_key(pool, None).await;
    let s = g.h.session_for(g.w.rep_a).await;
    let res = g
        .req(Method::GET, "/api/sales/google", &s, None, None)
        .await;
    assert_eq!(body_json(res).await["state"], "not_set_up");
    let res = g
        .req(Method::GET, "/api/sales/google/connect", &s, None, None)
        .await;
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(location(&res), "/settings/email?google=not_set_up");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_preview_session_cannot_connect(pool: PgPool) {
    let g = g_harness(pool).await;
    // Without a session the routes are 401, as everywhere.
    let res = g.h.get("/api/sales/google/connect", None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_rep_comes_back_to_the_sales_page_they_started_from(pool: PgPool) {
    let g = g_harness(pool).await;
    let s = g.h.session_for(g.w.rep_a).await;
    for (asked, back) in [
        (
            "/sales/people/p1",
            "/sales/people/p1?google=connected".to_string(),
        ),
        (
            "https://evil.example/x",
            "/settings/email?google=connected".to_string(),
        ),
        ("/projects", "/settings/email?google=connected".to_string()),
        (
            "/settings/email",
            "/settings/email?google=connected".to_string(),
        ),
        (
            "/settings/email?x=1",
            "/settings/email?x=1&google=connected".to_string(),
        ),
        // A flow started before the release: the web sends it on.
        (
            "/sales/settings/email",
            "/sales/settings/email?google=connected".to_string(),
        ),
        (
            "/settings/emailx",
            "/settings/email?google=connected".to_string(),
        ),
        (
            "/settings/email/../x",
            "/settings/email?google=connected".to_string(),
        ),
        (
            "/settings/people",
            "/settings/email?google=connected".to_string(),
        ),
    ] {
        let res = g
            .req(
                Method::GET,
                &format!("/api/sales/google/connect?return_to={}", urlencode(asked)),
                &s,
                None,
                None,
            )
            .await;
        let state = query_param(&location(&res), "state").unwrap();
        let cookie = format!(
            "xp_sales_google={}",
            cookie_value(&set_cookies(&res), "xp_sales_google").unwrap()
        );
        let to = g.come_back(&s, &cookie, &state, "ravi@xperie.nz").await;
        assert_eq!(to, back, "{asked}");
    }
}
