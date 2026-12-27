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

// ---------------------------------------------------------------------------------------------
// Round 4, area 6: the mailbox check's token, a message Gmail keeps refusing, bounces and
// automatic replies.
// ---------------------------------------------------------------------------------------------

const ANITA: &str = "anita@brightleaf.example";
const RAVI: &str = "ravi@xperie.nz";

/// A message from `from` to `to`, a minute after the harness's now.
fn mail_from(g: &G, from: &str, to: &str, subject: &str, thread: &str) -> providers::gmail::InMail {
    providers::gmail::InMail {
        thread_id: thread.into(),
        from_addr: from.into(),
        to: vec![to.into()],
        subject: subject.into(),
        at: g.h.clock.now() + chrono::Duration::minutes(1),
        snippet: format!("{subject} snippet"),
        body_text: "Thanks, sounds good.".into(),
        ..Default::default()
    }
}

async fn summaries(g: &G, person: SalesPersonId) -> Vec<String> {
    sqlx::query_scalar(
        "select summary from app.sales_timeline where person_id = $1 order by at, created_at",
    )
    .bind(person.as_uuid())
    .fetch_all(&g.h.db.admin)
    .await
    .unwrap()
}

async fn connection_state(g: &G) -> String {
    sqlx::query_scalar("select state from app.sales_google_connections")
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap()
}

/// Round 4 (6.1): a token that runs out part way through a check (Gmail answers `401`) is
/// refreshed once and the check reads on: the connection stays connected and nothing is lost.
/// A token with less than six minutes left is refreshed before the check starts.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_token_that_runs_out_mid_check_is_refreshed_and_stays_connected(pool: PgPool) {
    use api::sales_jobs::google::check_rep;
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, RAVI).await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(g.oauth.refreshes(), 0);
    for (i, subject) in ["One", "Two", "Three"].iter().enumerate() {
        g.mail
            .deliver(RAVI, mail_from(&g, ANITA, RAVI, subject, &format!("t-{i}")));
    }
    // The token Gmail accepted stops working after the first message is read.
    g.mail.expire_tokens_after(1);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 3, "{done:?}");
    assert_eq!(g.oauth.refreshes(), 1);
    assert_eq!(connection_state(&g).await, "connected");
    let lines = summaries(&g, anita).await;
    for want in ["Email reply: One", "Email reply: Two", "Email reply: Three"] {
        assert!(lines.contains(&want.to_string()), "{want}: {lines:?}");
    }
    // Under six minutes left (the job's lease): refreshed before the check, not part way.
    g.h.clock
        .set(g.h.clock.now() + chrono::Duration::seconds(3600 - 300));
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(g.oauth.refreshes(), 2);
    assert_eq!(connection_state(&g).await, "connected");
}

/// Round 4 (6.1): only Google refusing the refresh itself marks "needs reconnect", and a
/// connection that moved there in the last hour raises one Admin alert (no address in it).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lost_connection_raises_an_admin_alert(pool: PgPool) {
    use api::sales_jobs::google::{RECONNECT_ALERT_MINUTES, alert_late_checks, check_rep};
    let g = g_harness(pool).await;
    g.connected(g.w.rep_a, RAVI).await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    // Gmail refuses the token, but Google still refreshes it: a passing hiccup, not a lost grant.
    g.mail
        .deliver(RAVI, mail_from(&g, ANITA, RAVI, "Hello", "t-h"));
    g.mail.expire_tokens_after(1);
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(g.oauth.refreshes(), 1);
    assert_eq!(connection_state(&g).await, "connected");
    // Google revokes the grant: the refresh is refused, and that marks it.
    g.mail.revoke_access(RAVI);
    g.oauth.kill_grant(RAVI);
    g.mail
        .deliver(RAVI, mail_from(&g, ANITA, RAVI, "Again", "t-a"));
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(connection_state(&g).await, "needs_reconnect");
    let now = g.h.clock.now();
    assert_eq!(
        alert_late_checks(&g.h.state, g.w.studio, now)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        alert_late_checks(&g.h.state, g.w.studio, now + chrono::Duration::minutes(3))
            .await
            .unwrap(),
        0,
        "one alert, not one every run"
    );
    let (key, detail): (String, String) = sqlx::query_as(
        "select data ->> 'dedupe_key', data ->> 'detail' from app.notify_outbox \
         where source = 'alert'",
    )
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert!(key.starts_with("mail_needs_reconnect:"), "{key}");
    assert!(
        !detail.contains("ravi@"),
        "no address in an alert: {detail}"
    );
    // Long after, it is not raised again by this rule.
    let later = now + chrono::Duration::minutes(RECONNECT_ALERT_MINUTES + 400);
    assert_eq!(
        alert_late_checks(&g.h.state, g.w.studio, later)
            .await
            .unwrap(),
        0
    );
}

/// Round 4 (6.2): one message Gmail keeps refusing (a 5xx every time) stops the check four times.
/// Round 6 (3.1): the fifth reads on past it, so the rep's later mail is read; round 5 (3.1):
/// it is skipped as unreadable (its trace for a lead's reply, the Admin alert) only once the
/// first stop is two hours old. The stuck message is forgotten afterwards.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_message_gmail_keeps_refusing_is_skipped_after_five_checks(pool: PgPool) {
    use api::sales_jobs::google::{
        STUCK_AFTER_CHECKS, STUCK_AFTER_MINUTES, UNREADABLE_PREVIEW, check_rep,
    };
    use providers::gmail::MailError;
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, RAVI).await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let (bad, _) = g
        .mail
        .deliver(RAVI, mail_from(&g, ANITA, RAVI, "Re: Films", "t-s"));
    g.mail
        .deliver(RAVI, mail_from(&g, ANITA, RAVI, "After", "t-n"));
    g.mail
        .fail_reads(&bad, MailError::Unavailable("status 500".into()), u32::MAX);
    for n in 1..STUCK_AFTER_CHECKS {
        assert!(
            check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.is_err(),
            "check {n} stops at the message"
        );
        assert_eq!(stuck_of(&g).await, (Some(bad.clone()), n));
        assert!(
            !summaries(&g, anita)
                .await
                .contains(&"Email reply: After".to_string())
        );
    }
    // The fifth stop, within minutes of the first: not skipped, but read past.
    let past = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((past.kept, past.refused), (1, 0), "{past:?}");
    assert_eq!(stuck_of(&g).await, (Some(bad.clone()), STUCK_AFTER_CHECKS));
    let lines = summaries(&g, anita).await;
    assert!(
        lines.contains(&"Email reply: After".to_string()),
        "{lines:?}"
    );
    assert!(
        !lines.contains(&"Email reply: Re: Films".to_string()),
        "{lines:?}"
    );
    // Two hours on, asked for again: skipped, with its trace.
    g.h.clock
        .set(g.h.clock.now() + chrono::Duration::minutes(STUCK_AFTER_MINUTES));
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((done.kept, done.refused), (0, 1), "{done:?}");
    assert!(
        summaries(&g, anita)
            .await
            .contains(&"Email reply: Re: Films".to_string())
    );
    let snippet: String = sqlx::query_scalar(
        "select snippet from app.sales_email_messages where gmail_message_id = $1",
    )
    .bind(&bad)
    .fetch_one(&g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(snippet, UNREADABLE_PREVIEW);
    assert_eq!(
        g.count(
            "select count(*) from app.notify_outbox where source = 'alert' \
             and data ->> 'dedupe_key' like 'mail_refused:%'"
        )
        .await,
        1
    );
    assert_eq!(stuck_of(&g).await, (None, 0));
    let next = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!((next.kept, next.refused), (0, 0), "{next:?}");
}

async fn stuck_of(g: &G) -> (Option<String>, i32) {
    sqlx::query_as("select stuck_message_id, stuck_count from app.sales_google_connections")
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap()
}

/// Round 6 (3.6): the four mail alerts link to the person's page that exists
/// (`/settings/people/<id>/data`); `/settings/people/<id>` was a 404.
#[test]
fn the_mail_alerts_link_to_the_persons_page() {
    use api::sales_jobs::google::{
        held_mail_alert, late_check_alert, needs_reconnect_alert, refused_mail_alert,
        skipped_unread_alert,
    };
    use chrono::TimeZone;
    let rep = UserId(uuid::Uuid::nil());
    let origin = "https://studio.example/";
    let want = format!("https://studio.example/settings/people/{rep}/data");
    let since = chrono::Utc
        .with_ymd_and_hms(2026, 12, 27, 8, 35, 0)
        .unwrap();
    for a in [
        late_check_alert(rep, origin),
        refused_mail_alert(rep, 2, origin),
        skipped_unread_alert(rep, "Ravi Rep", 1, None, origin),
        skipped_unread_alert(rep, "Ravi Rep", 1, Some(since), origin),
        held_mail_alert(rep, "Ravi Rep", "m-1", since, origin),
        needs_reconnect_alert(rep, origin),
    ] {
        assert!(a.detail.ends_with(&want), "{}: {}", a.dedupe_key, a.detail);
    }
}

/// Round 7 (4.4): a held message raises an alert that says since when to look in Gmail (IST),
/// deduped per message; the skipped-unread alert names the same time instead of "the last few
/// hours" when the mail skipped was held.
#[test]
fn the_held_and_skipped_mail_alerts_say_since_when() {
    use api::sales_jobs::google::{held_mail_alert, skipped_unread_alert};
    use chrono::TimeZone;
    let rep = UserId(uuid::Uuid::nil());
    let origin = "https://studio.example";
    let since = chrono::Utc
        .with_ymd_and_hms(2026, 12, 27, 8, 35, 0)
        .unwrap();
    let held = held_mail_alert(rep, "Ravi Rep", "m-1", since, origin);
    assert_eq!(held.dedupe_key, format!("mail_held:{rep}:m-1"));
    assert!(
        held.detail.starts_with(
            "One message in Ravi Rep's Gmail can't be read by the portal yet; it keeps trying. \
             Ravi Rep should check Gmail for leads' replies since Sun 27 Dec, 14:05 IST."
        ),
        "{}",
        held.detail
    );
    let other = held_mail_alert(rep, "Ravi Rep", "m-2", since, origin);
    assert_ne!(held.dedupe_key, other.dedupe_key);
    let skipped = skipped_unread_alert(rep, "Ravi Rep", 1, Some(since), origin);
    assert!(
        skipped
            .detail
            .contains("leads' replies since Sun 27 Dec, 14:05 IST."),
        "{}",
        skipped.detail
    );
    assert!(!skipped.detail.contains("last few hours"));
    let came = skipped_unread_alert(rep, "Ravi Rep", 1, None, origin);
    assert!(
        came.detail.contains("from the last few hours"),
        "{}",
        came.detail
    );
}

async fn bounced(g: &G, person: SalesPersonId) -> bool {
    sqlx::query_scalar("select email_bounced from app.sales_people where id = $1")
        .bind(person.as_uuid())
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap()
}

/// Round 4 (6.3): Gmail's "delivery is late" notice is no bounce; a postmaster mail from another
/// domain naming the lead, with nothing tying it to mail we sent, is no bounce; a real bounce in
/// the thread of our message, or quoting its Message-ID, is.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_a_bounce_of_our_own_mail_marks_the_address_bounced(pool: PgPool) {
    use api::sales_jobs::google::check_rep;
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, RAVI).await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    // Ravi writes to Anita from Gmail (kept by the check, with its Message-ID).
    let mut sent = mail_from(&g, RAVI, ANITA, "Films for Brightleaf", "t-ours");
    sent.labels = vec!["SENT".into()];
    sent.rfc_message_id = Some("<ours-1@mail.gmail.com>".into());
    g.mail.deliver(RAVI, sent);
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();

    // 1. Gmail's delay notice, in our thread.
    let mut delay = mail_from(
        &g,
        "mailer-daemon@googlemail.com",
        RAVI,
        "Delivery Status Notification (Delay)",
        "t-ours",
    );
    delay.body_text = format!(
        "Message not delivered yet. There was a temporary problem delivering your message to \
         {ANITA}. Gmail will retry for 46 more hours."
    );
    delay.is_report = true;
    delay.delivery_status = "Action: delayed\nStatus: 4.4.1".into();
    g.mail.deliver(RAVI, delay);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.bounces, 0, "{done:?}");
    assert!(!bounced(&g, anita).await);

    // 2. A postmaster at another domain, naming Anita, tied to nothing we sent.
    let mut forged = mail_from(
        &g,
        "postmaster@someone-else.example",
        RAVI,
        "Undeliverable: your message",
        "",
    );
    forged.body_text = format!("Delivery has failed to these recipients: {ANITA}");
    forged.failed_recipients = vec![ANITA.into()];
    g.mail.deliver(RAVI, forged);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.bounces, 0, "{done:?}");
    assert!(!bounced(&g, anita).await);
    assert!(
        !summaries(&g, anita)
            .await
            .contains(&"Email bounced".to_string())
    );

    // 3. Another domain's real bounce, quoting our message's Message-ID.
    let mut real = mail_from(
        &g,
        "postmaster@brightleaf.example",
        RAVI,
        "Undeliverable: Films for Brightleaf",
        "",
    );
    real.body_text = format!("Delivery has failed to these recipients: {ANITA}");
    real.failed_recipients = vec![ANITA.into()];
    real.is_report = true;
    real.delivery_status = "Action: failed\nStatus: 5.1.1".into();
    real.references = vec!["<ours-1@mail.gmail.com>".into()];
    g.mail.deliver(RAVI, real);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.bounces, 1, "{done:?}");
    assert!(bounced(&g, anita).await);
}

/// Round 4 (6.3): Gmail's own bounce, threaded with the message the portal sent, still counts.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn gmails_bounce_in_our_thread_counts(pool: PgPool) {
    use api::sales_jobs::google::check_rep;
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, RAVI).await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let mut sent = mail_from(&g, RAVI, ANITA, "Films", "t-ours");
    sent.labels = vec!["SENT".into()];
    g.mail.deliver(RAVI, sent);
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let mut bounce = mail_from(
        &g,
        "mailer-daemon@googlemail.com",
        RAVI,
        "Delivery Status Notification (Failure)",
        "t-ours",
    );
    bounce.body_text = format!(
        "Address not found\nYour message wasn't delivered to {ANITA} because the address \
         couldn't be found."
    );
    g.mail.deliver(RAVI, bounce);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.bounces, 1, "{done:?}");
    assert!(bounced(&g, anita).await);
}

/// Round 4 (6.6): an out-of-office auto-reply is kept in the thread and on the history, but
/// raises no "Replied" (the lead is not put first on Today); a real reply does.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_automatic_reply_is_kept_but_raises_no_reply(pool: PgPool) {
    use api::sales_jobs::google::check_rep;
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, RAVI).await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    let mut ooo = mail_from(&g, ANITA, RAVI, "Out of office", "t-o");
    ooo.auto_submitted = true;
    g.mail.deliver(RAVI, ooo);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 1);
    assert!(
        summaries(&g, anita)
            .await
            .contains(&"Email reply: Out of office".to_string())
    );
    let waiting = || async {
        sqlx::query_scalar::<_, Option<chrono::DateTime<chrono::Utc>>>(
            "select needs_email_at from app.sales_people where id = $1",
        )
        .bind(anita.as_uuid())
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap()
        .is_some()
    };
    assert!(!waiting().await, "an auto-reply is no reply to answer");
    g.mail
        .deliver(RAVI, mail_from(&g, ANITA, RAVI, "Re: Films", "t-o"));
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert!(waiting().await);
}

// ---------------------------------------------------------------------------------------------
// Round 5, area 3: a 401 refreshes once and asks again; a refresh Google cannot answer.
// ---------------------------------------------------------------------------------------------

/// Round 5 (3.7): Gmail refusing a send with a `401` (an access token Google dropped before its
/// time) refreshes the token once and sends: the mail goes once and the connection stays
/// connected.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_401_on_send_refreshes_once_and_sends(pool: PgPool) {
    use providers::gmail::MailError;
    let g = g_harness(pool).await;
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let s = g.connected(g.w.rep_a, RAVI).await;
    g.mail.refuse_next_send(MailError::Unauthorized);
    let res = g
        .req(
            Method::POST,
            &format!("/api/sales/email/{anita}/send"),
            &s,
            None,
            Some(serde_json::json!({ "subject": "Films", "body": "Hi Anita" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(g.mail.sent().len(), 1);
    assert_eq!(g.oauth.refreshes(), 1);
    assert_eq!(connection_state(&g).await, "connected");
    // Refused even with the new token: nothing goes, and the connection is not marked.
    g.mail.revoke_access(RAVI);
    let res = g
        .req(
            Method::POST,
            &format!("/api/sales/email/{anita}/send"),
            &s,
            None,
            Some(serde_json::json!({ "subject": "Films 2", "body": "Hi again" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(g.mail.sent().len(), 1);
    assert_eq!(connection_state(&g).await, "connected");
    // Google refusing the refresh itself marks it.
    g.oauth.kill_grant(RAVI);
    let res = g
        .req(
            Method::POST,
            &format!("/api/sales/email/{anita}/send"),
            &s,
            None,
            Some(serde_json::json!({ "subject": "Films 3", "body": "Hi" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(body_json(res).await["code"], "needs_reconnect");
    assert_eq!(connection_state(&g).await, "needs_reconnect");
}

/// The fake OAuth client, with a refresh that can be made to fail as an outage would (a 503).
struct FlakyOAuth {
    inner: Arc<FakeGoogleOAuth>,
    down: std::sync::atomic::AtomicBool,
}

#[async_trait::async_trait]
impl providers::google_oauth::GoogleOAuth for FlakyOAuth {
    fn consent_url(&self, state: &str, login_hint: &str, redirect: &str) -> String {
        self.inner.consent_url(state, login_hint, redirect)
    }
    async fn exchange(
        &self,
        code: &str,
        redirect: &str,
    ) -> Result<providers::google_oauth::Tokens, providers::google_oauth::OAuthError> {
        self.inner.exchange(code, redirect).await
    }
    async fn refresh(
        &self,
        refresh_token: &str,
    ) -> Result<providers::google_oauth::Tokens, providers::google_oauth::OAuthError> {
        if self.down.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(providers::google_oauth::OAuthError::Unavailable(
                "status 503".into(),
            ));
        }
        self.inner.refresh(refresh_token).await
    }
    async fn revoke(&self, token: &str) -> Result<(), providers::google_oauth::OAuthError> {
        self.inner.revoke(token).await
    }
}

/// Round 5 (3.9): Google's token service answering a refresh with a 503 leaves the connection
/// connected, raises no alert, and the next check (once Google answers) reads the mail.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_refresh_google_cannot_answer_leaves_the_connection_connected(pool: PgPool) {
    use api::sales_jobs::google::check_rep;
    let mut g = g_harness(pool).await;
    let flaky = Arc::new(FlakyOAuth {
        inner: g.oauth.clone(),
        down: std::sync::atomic::AtomicBool::new(false),
    });
    let mut deps = (*g.h.state.sales).clone();
    deps.google.oauth = Some(flaky.clone());
    g.h.state.sales = Arc::new(deps);
    g.h.app = api::build_app(g.h.state.clone());
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    g.connected(g.w.rep_a, RAVI).await;
    check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    g.mail
        .deliver(RAVI, mail_from(&g, ANITA, RAVI, "Re: Films", "t-r"));
    // The token is out of date, and Google cannot refresh it just now.
    flaky.down.store(true, std::sync::atomic::Ordering::SeqCst);
    g.h.clock
        .set(g.h.clock.now() + chrono::Duration::seconds(3600));
    assert!(check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.is_err());
    assert_eq!(connection_state(&g).await, "connected");
    assert_eq!(
        g.count("select count(*) from app.notify_outbox where source = 'alert'")
            .await,
        0
    );
    assert!(
        !summaries(&g, anita)
            .await
            .contains(&"Email reply: Re: Films".to_string())
    );
    // Google answers again: the next check reads the reply.
    flaky.down.store(false, std::sync::atomic::Ordering::SeqCst);
    let done = check_rep(&g.h.state, g.w.studio, g.w.rep_a).await.unwrap();
    assert_eq!(done.kept, 1, "{done:?}");
    assert_eq!(connection_state(&g).await, "connected");
}
