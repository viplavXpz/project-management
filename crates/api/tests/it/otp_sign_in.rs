//! One-time code sign-in (Task 5): request/verify/sign-out, the session extractor and the
//! uniform pre-login responses. Runs under a real `xp_app` login (forced RLS) with fake
//! providers and a `FixedClock`.

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use api::{AppState, Config, build_app};
use axum::{
    Router,
    body::Body,
    http::{Request, Response, StatusCode, header},
};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, NewInvitation, NewUser, StudioFixture, TestDb, UserStatus};
use domain::clock::{Clock, FixedClock};
use domain::ids::UserId;
use domain::principal::Side;
use http_body_util::BodyExt;
use providers::{CaptureEmail, EmailMessage, FakeWhatsApp};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

const OTP_TEMPLATE: &str = "xp_sign_in_code";
const OTP_CONFIG_SET: &str = "xp-otp";

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap()
}

struct Harness {
    db: TestDb,
    studio: StudioFixture,
    roles: BuiltinRoles,
    app: Router,
    clock: Arc<FixedClock>,
    email: CaptureEmail,
    wa: FakeWhatsApp,
}

struct Requested {
    status: StatusCode,
    body: Value,
    bind: Option<String>,
    set_cookies: Vec<String>,
}

async fn harness(pool: PgPool) -> Harness {
    harness_with(pool, |_| {}).await
}

async fn harness_with(pool: PgPool, tweak: impl FnOnce(&mut Config)) -> Harness {
    let db = TestDb::new(pool).await.unwrap();
    let studio = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, studio.id).await.unwrap();
    drop(conn);

    let mut config = Config::test_default();
    config.whatsapp_otp_template = OTP_TEMPLATE.into();
    config.ses_otp_configuration_set = OTP_CONFIG_SET.into();
    tweak(&mut config);

    let clock = Arc::new(FixedClock::new(t0()));
    let email = CaptureEmail::new();
    let wa = FakeWhatsApp::new();
    let state = AppState {
        db: db.app.clone(),
        live: api::live::Hub::new(db.app.clone()),
        config: Arc::new(config),
        clock: clock.clone(),
        email: Arc::new(email.clone()),
        whatsapp: Arc::new(wa.clone()),
        google: Arc::new(auth::google::UnconfiguredVerifier),
        storage: Arc::new(storage::MemoryStore::new()),
        sales: std::sync::Arc::new(api::sales_deps::SalesDeps::fake()),
        assistant: api::state::AssistantDeps::not_configured(),
    };
    Harness {
        app: build_app(state),
        db,
        studio,
        roles,
        clock,
        email,
        wa,
    }
}

fn set_cookies(res: &Response<Body>) -> Vec<String> {
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .collect()
}

fn cookie_value(cookies: &[String], name: &str) -> Option<String> {
    cookies.iter().find_map(|c| {
        let first = c.split(';').next()?;
        let (k, v) = first.split_once('=')?;
        (k.trim() == name).then(|| v.trim().to_string())
    })
}

fn cookie_line<'a>(cookies: &'a [String], name: &str) -> &'a str {
    cookies
        .iter()
        .find(|c| c.starts_with(&format!("{name}=")))
        .unwrap_or_else(|| panic!("no {name} cookie in {cookies:?}"))
}

/// Cookie attributes without the value, sorted (for comparing response shapes).
fn cookie_attrs(line: &str) -> Vec<String> {
    let mut attrs: Vec<String> = line
        .split(';')
        .skip(1)
        .map(|a| a.trim().to_string())
        .collect();
    attrs.sort();
    attrs
}

async fn body_json(res: Response<Body>) -> Value {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    }
}

fn first_code(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    for i in 0..chars.len() {
        let run: String = chars[i..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        let before_ok = i == 0 || !chars[i - 1].is_ascii_digit();
        if before_ok && run.len() == 6 {
            return run;
        }
    }
    panic!("no 6-digit code in {text:?}");
}

fn other_code(code: &str) -> String {
    let n: u32 = code.parse().unwrap();
    format!("{:06}", (n + 1) % 1_000_000)
}

impl Harness {
    async fn send(&self, req: Request<Body>) -> Response<Body> {
        self.app.clone().oneshot(req).await.unwrap()
    }

    async fn request_code_with(
        &self,
        identifier: &str,
        channel: &str,
        forwarded_for: Option<&str>,
    ) -> Requested {
        let mut req = Request::post("/api/auth/code/request")
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(ip) = forwarded_for {
            req = req.header("x-forwarded-for", ip);
        }
        let res = self
            .send(
                req.body(Body::from(
                    json!({"identifier": identifier, "channel": channel}).to_string(),
                ))
                .unwrap(),
            )
            .await;
        let status = res.status();
        let cookies = set_cookies(&res);
        let bind = cookie_value(&cookies, "xp_otp_bind");
        Requested {
            status,
            body: body_json(res).await,
            bind,
            set_cookies: cookies,
        }
    }

    /// Request a code from a browser that already holds the `xp_otp_bind` cookie `bind`.
    async fn request_code_bound(&self, identifier: &str, bind: Option<&str>) -> Requested {
        let mut req = Request::post("/api/auth/code/request")
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(b) = bind {
            req = req.header(header::COOKIE, format!("xp_otp_bind={b}"));
        }
        let res = self
            .send(
                req.body(Body::from(
                    json!({"identifier": identifier, "channel": "email"}).to_string(),
                ))
                .unwrap(),
            )
            .await;
        let status = res.status();
        let cookies = set_cookies(&res);
        let bind = cookie_value(&cookies, "xp_otp_bind");
        Requested {
            status,
            body: body_json(res).await,
            bind,
            set_cookies: cookies,
        }
    }

    async fn request_code(&self, identifier: &str, channel: &str) -> Requested {
        self.request_code_with(identifier, channel, None).await
    }

    async fn verify(&self, challenge_id: &Value, code: &str, bind: Option<&str>) -> Response<Body> {
        let mut req =
            Request::post("/api/auth/code/verify").header(header::CONTENT_TYPE, "application/json");
        if let Some(b) = bind {
            req = req.header(header::COOKIE, format!("xp_otp_bind={b}"));
        }
        self.send(
            req.body(Body::from(
                json!({"challenge_id": challenge_id, "code": code}).to_string(),
            ))
            .unwrap(),
        )
        .await
    }

    async fn me(&self, session: Option<&str>) -> Response<Body> {
        let mut req = Request::get("/api/me");
        if let Some(s) = session {
            req = req.header(header::COOKIE, format!("xp_session={s}"));
        }
        self.send(req.body(Body::empty()).unwrap()).await
    }

    async fn sign_out(&self, session: &str) -> Response<Body> {
        self.send(
            Request::post("/api/auth/sign-out")
                .header(header::COOKIE, format!("xp_session={session}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }

    /// Emails captured so far, waiting (sends run off the request path) until `expect` arrived.
    async fn emails(&self, expect: usize) -> Vec<EmailMessage> {
        for _ in 0..200 {
            if self.email.sent().len() >= expect {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Give any unexpected extra send a chance to show up.
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.email.sent()
    }

    async fn whatsapps(&self, expect: usize) -> Vec<(String, String, Vec<String>)> {
        for _ in 0..200 {
            if self.wa.sent().len() >= expect {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.wa.sent()
    }

    async fn client_riya(&self) -> UserId {
        let company = self.studio.client_company("Kestrel").await.unwrap();
        let riya = self
            .studio
            .client(company, "Riya", "riya@kestrel.com")
            .await
            .unwrap();
        let p1 = self
            .studio
            .project(company, "P1", "Launch film")
            .await
            .unwrap();
        self.studio
            .member(p1, riya, Some(self.roles.client_lead), MemberStatus::Active)
            .await
            .unwrap();
        riya
    }

    async fn phone_client(&self, phone: &str) -> UserId {
        let company = self.studio.client_company("Kestrel Phone").await.unwrap();
        let user = self
            .studio
            .user(NewUser {
                side: Side::Client,
                display_name: "Riya P",
                email: None,
                phone: Some(phone),
                google_sub: None,
                status: UserStatus::Active,
            })
            .await
            .unwrap();
        self.studio.link_client(user, company).await.unwrap();
        user
    }

    /// Full email sign-in for `email`; returns the session token.
    async fn sign_in(&self, email: &str) -> String {
        let before = self.email.sent().len();
        let r = self.request_code(email, "email").await;
        assert_eq!(r.status, StatusCode::ACCEPTED);
        let sent = self.emails(before + 1).await;
        let code = first_code(&sent[before].text);
        let res = self
            .verify(&r.body["challenge_id"], &code, r.bind.as_deref())
            .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        cookie_value(&set_cookies(&res), "xp_session").expect("session cookie")
    }

    fn advance(&self, d: chrono::Duration) {
        self.clock.set(self.clock.now() + d);
    }
}

// ---------------------------------------------------------------------------------------------
// Brief tests
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_signs_in_with_email_code(pool: PgPool) {
    let h = harness(pool).await;
    let riya = h.client_riya().await;

    let r = h.request_code("riya@kestrel.com", "email").await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    let challenge = r.body["challenge_id"].clone();
    assert!(uuid::Uuid::parse_str(challenge.as_str().unwrap()).is_ok());
    assert!(r.bind.is_some(), "xp_otp_bind cookie set");

    let sent = h.emails(1).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "riya@kestrel.com");
    assert_eq!(sent[0].configuration_set.as_deref(), Some(OTP_CONFIG_SET));
    let code = first_code(&sent[0].text);
    assert_eq!(code.len(), 6);

    let res = h.verify(&challenge, &code, r.bind.as_deref()).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let line = cookie_line(&cookies, "xp_session");
    assert!(line.contains("Max-Age=2592000"), "{line}");
    let session = cookie_value(&cookies, "xp_session").unwrap();

    let me = h.me(Some(&session)).await;
    assert_eq!(me.status(), StatusCode::OK);
    let body = body_json(me).await;
    assert_eq!(body["user_id"], json!(riya.to_string()));

    // The code is single-use.
    let again = h.verify(&challenge, &code, r.bind.as_deref()).await;
    assert_eq!(again.status(), StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn wrong_code_five_times_burns_challenge(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;
    let r = h.request_code("riya@kestrel.com", "email").await;
    let code = first_code(&h.emails(1).await[0].text);
    let wrong = other_code(&code);

    for _ in 0..5 {
        let res = h
            .verify(&r.body["challenge_id"], &wrong, r.bind.as_deref())
            .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert_eq!(body_json(res).await, json!({"error": "invalid_code"}));
    }
    let res = h
        .verify(&r.body["challenge_id"], &code, r.bind.as_deref())
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_json(res).await, json!({"error": "invalid_code"}));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn expired_code_rejected(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;
    let r = h.request_code("riya@kestrel.com", "email").await;
    let code = first_code(&h.emails(1).await[0].text);

    h.advance(chrono::Duration::minutes(10) + chrono::Duration::seconds(1));
    let res = h
        .verify(&r.body["challenge_id"], &code, r.bind.as_deref())
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_json(res).await, json!({"error": "invalid_code"}));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn code_bound_to_requesting_browser(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;
    let r = h.request_code("riya@kestrel.com", "email").await;
    let code = first_code(&h.emails(1).await[0].text);

    // No bind cookie.
    let res = h.verify(&r.body["challenge_id"], &code, None).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_json(res).await, json!({"error": "invalid_code"}));

    // Another browser's bind cookie.
    let other = h.request_code("nobody@example.com", "email").await;
    let res = h
        .verify(&r.body["challenge_id"], &code, other.bind.as_deref())
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_json(res).await, json!({"error": "invalid_code"}));

    // The requesting browser still can.
    let res = h
        .verify(&r.body["challenge_id"], &code, r.bind.as_deref())
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

/// Status, JSON keys and cookie attributes of a code-request response.
fn shape(r: &Requested) -> (StatusCode, Vec<String>, Vec<String>) {
    let mut keys: Vec<String> = r.body.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert!(uuid::Uuid::parse_str(r.body["challenge_id"].as_str().unwrap()).is_ok());
    assert_eq!(r.set_cookies.len(), 1, "{:?}", r.set_cookies);
    (
        r.status,
        keys,
        cookie_attrs(cookie_line(&r.set_cookies, "xp_otp_bind")),
    )
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn otp_request_for_staff_email_sends_nothing_same_response(pool: PgPool) {
    let h = harness(pool).await;
    h.studio
        .staff("Asha", "asha@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    h.client_riya().await;

    let staff = h.request_code("asha@xperie.nz", "email").await;
    assert!(h.emails(0).await.is_empty(), "nothing sent to staff");
    let client = h.request_code("riya@kestrel.com", "email").await;
    assert_eq!(h.emails(1).await.len(), 1);

    assert_eq!(staff.status, StatusCode::ACCEPTED);
    assert_eq!(shape(&staff), shape(&client));
    assert!(h.wa.sent().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unknown_identifier_same_response(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;

    let unknown = h.request_code("nobody@example.com", "email").await;
    let unknown_phone = h.request_code("98765 00000", "whatsapp").await;
    let garbage = h.request_code("not an identifier", "email").await;
    assert!(h.emails(0).await.is_empty());
    assert!(h.wa.sent().is_empty());
    let client = h.request_code("riya@kestrel.com", "email").await;
    assert_eq!(h.emails(1).await.len(), 1);

    assert_eq!(unknown.status, StatusCode::ACCEPTED);
    assert_eq!(shape(&unknown), shape(&client));
    assert_eq!(shape(&unknown_phone), shape(&client));
    assert_eq!(shape(&garbage), shape(&client));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_rate_limit_per_identifier(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;

    // Three codes per 15 minutes from one browser (FX1, SEC-2: counted per browser).
    let mut bind: Option<String> = None;
    for _ in 0..4 {
        let r = h
            .request_code_bound("riya@kestrel.com", bind.as_deref())
            .await;
        assert_eq!(r.status, StatusCode::ACCEPTED);
        bind = r.bind.clone();
        h.advance(chrono::Duration::minutes(1));
    }
    assert_eq!(h.emails(3).await.len(), 3);

    // Someone else's browser cannot use up hers: another browser still gets a code.
    let other = h.request_code("riya@kestrel.com", "email").await;
    assert_ne!(other.bind, bind);
    assert_eq!(h.emails(4).await.len(), 4);

    // The window slides: 15 minutes after the first send, one more is allowed.
    h.advance(chrono::Duration::minutes(12));
    let r = h
        .request_code_bound("riya@kestrel.com", bind.as_deref())
        .await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    assert_eq!(h.emails(5).await.len(), 5);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn whatsapp_channel_uses_auth_template(pool: PgPool) {
    let h = harness(pool).await;
    h.phone_client("+919876543210").await;

    let r = h.request_code("+919876543210", "whatsapp").await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    let sent = h.whatsapps(1).await;
    assert_eq!(sent.len(), 1);
    let (to, template, params) = &sent[0];
    assert_eq!(to, "+919876543210");
    assert_eq!(template, OTP_TEMPLATE);
    assert_eq!(params.len(), 1);
    assert_eq!(first_code(&params[0]), params[0]);
    assert!(h.email.sent().is_empty());

    let res = h
        .verify(&r.body["challenge_id"], &params[0], r.bind.as_deref())
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

/// 30 Dec 2026: without a WhatsApp sign-in template, a phone number gets the same answer as
/// anything else, a decoy challenge like any ineligible request, and no message. Email codes
/// are unchanged.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_whatsapp_codes_without_the_sign_in_template(pool: PgPool) {
    let h = harness_with(pool, |c| c.whatsapp_otp_template = String::new()).await;
    h.phone_client("+919876543210").await;
    h.client_riya().await;

    let known = h.request_code("+919876543210", "whatsapp").await;
    let unknown = h.request_code("+919800000001", "whatsapp").await;
    let typed = h.request_code_bound("98765 43210", None).await;
    for r in [&known, &unknown] {
        assert_eq!(r.status, StatusCode::ACCEPTED);
        assert_eq!(
            r.body.as_object().unwrap().keys().collect::<Vec<_>>(),
            ["challenge_id"]
        );
        assert!(r.bind.is_some());
    }
    assert_eq!(typed.status, StatusCode::ACCEPTED);
    assert_eq!(
        cookie_attrs(cookie_line(&known.set_cookies, "xp_otp_bind")),
        cookie_attrs(cookie_line(&unknown.set_cookies, "xp_otp_bind"))
    );
    // One stored challenge each, as for any request within the limits; nothing sent.
    assert_eq!(challenge_rows(&h, "+919876543210").await, 1);
    assert_eq!(challenge_rows(&h, "+919800000001").await, 1);
    assert!(h.whatsapps(1).await.is_empty());
    // No code can open the phone's challenge.
    let res = h
        .verify(&known.body["challenge_id"], "123456", known.bind.as_deref())
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);

    // Email codes still go.
    let r = h.request_code("riya@kestrel.com", "email").await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    let sent = h.emails(1).await;
    assert_eq!(sent.len(), 1);
    let res = h
        .verify(
            &r.body["challenge_id"],
            &first_code(&sent[0].text),
            r.bind.as_deref(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(h.wa.sent().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn identifier_normalisation_variants_match(pool: PgPool) {
    let h = harness(pool).await;
    h.phone_client("+919876543210").await;
    h.client_riya().await;

    let r = h.request_code("98765 43210", "whatsapp").await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    let sent = h.whatsapps(1).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, "+919876543210");

    let r = h.request_code("  Riya@Kestrel.COM ", "email").await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    let sent = h.emails(1).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "riya@kestrel.com");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sign_out_revokes_session(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;
    let session = h.sign_in("riya@kestrel.com").await;
    assert_eq!(h.me(Some(&session)).await.status(), StatusCode::OK);

    let res = h.sign_out(&session).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let line = cookie_line(&cookies, "xp_session");
    assert!(line.contains("Max-Age=0"), "{line}");

    let me = h.me(Some(&session)).await;
    assert_eq!(me.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(me).await, json!({"error": "signed_out"}));

    let rows: i64 = sqlx::query_scalar("select count(*) from app.sessions")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(rows, 0);
}

// ---------------------------------------------------------------------------------------------
// Additional required tests
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn session_cookie_flags(pool: PgPool) {
    // http origin (dev/test): no Secure.
    let h = harness(pool.clone()).await;
    h.client_riya().await;
    let r = h.request_code("riya@kestrel.com", "email").await;
    let bind_line = cookie_line(&r.set_cookies, "xp_otp_bind").to_string();
    let code = first_code(&h.emails(1).await[0].text);
    let res = h
        .verify(&r.body["challenge_id"], &code, r.bind.as_deref())
        .await;
    let cookies = set_cookies(&res);
    let session_line = cookie_line(&cookies, "xp_session");

    let attrs = cookie_attrs(session_line);
    for want in ["HttpOnly", "SameSite=Lax", "Path=/", "Max-Age=2592000"] {
        assert!(attrs.iter().any(|a| a == want), "{want} in {session_line}");
    }
    assert!(!attrs.iter().any(|a| a == "Secure"), "{session_line}");
    let bind = cookie_attrs(&bind_line);
    for want in ["HttpOnly", "SameSite=Lax", "Max-Age=900"] {
        assert!(bind.iter().any(|a| a == want), "{want} in {bind_line}");
    }
    assert!(!bind.iter().any(|a| a == "Secure"), "{bind_line}");
    let session = cookie_value(&cookies, "xp_session").unwrap();
    let decoded_len = session.len();
    assert_eq!(decoded_len, 43, "32 bytes base64url without padding");
    assert!(
        session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn session_cookie_secure_on_https_origin(pool: PgPool) {
    let h = harness_with(pool, |c| c.app_origin = "https://portal.xperie.nz".into()).await;
    h.client_riya().await;
    let r = h.request_code("riya@kestrel.com", "email").await;
    let bind = cookie_attrs(cookie_line(&r.set_cookies, "xp_otp_bind"));
    assert!(bind.iter().any(|a| a == "Secure"));
    let code = first_code(&h.emails(1).await[0].text);
    let res = h
        .verify(&r.body["challenge_id"], &code, r.bind.as_deref())
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let attrs = cookie_attrs(cookie_line(&cookies, "xp_session"));
    for want in ["HttpOnly", "SameSite=Lax", "Path=/", "Secure"] {
        assert!(attrs.iter().any(|a| a == want), "{want} in {attrs:?}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn otp_hash_not_plaintext_in_db(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;
    let r = h.request_code("  Riya@Kestrel.COM", "email").await;
    let code = first_code(&h.emails(1).await[0].text);
    let bind = r.bind.unwrap();

    let (identifier, code_hash, binding): (String, Vec<u8>, Vec<u8>) =
        sqlx::query_as("select identifier, code_hash, browser_binding from app.otp_challenges")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(identifier, "riya@kestrel.com", "stored normalised");
    assert_eq!(code_hash.len(), 32, "HMAC-SHA256 output");
    assert_ne!(code_hash, code.as_bytes());
    assert!(
        !code_hash.windows(code.len()).any(|w| w == code.as_bytes()),
        "code bytes not stored"
    );
    assert_eq!(binding.len(), 32, "SHA-256 of the bind cookie");
    assert_ne!(binding, bind.as_bytes());

    // Same code, other challenge: the hashes differ (keyed and bound per browser).
    let session = h.sign_in("riya@kestrel.com").await;
    let token_hash: Vec<u8> = sqlx::query_scalar("select token_hash from app.sessions")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(token_hash.len(), 32);
    assert!(
        !token_hash
            .windows(8)
            .any(|w| session.as_bytes().windows(8).any(|s| s == w))
    );
}

/// Captures every tracing event of the test binary.
fn log_buffer() -> Arc<Mutex<Vec<u8>>> {
    static BUF: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
    BUF.get_or_init(|| {
        let buf = Arc::new(Mutex::new(Vec::new()));
        struct W(Arc<Mutex<Vec<u8>>>);
        impl Write for W {
            fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(b);
                Ok(b.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let for_writer = buf.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(move || W(for_writer.clone()))
            .finish();
        tracing::subscriber::set_global_default(subscriber).unwrap();
        buf
    })
    .clone()
}

fn contains_code(logs: &str, code: &str) -> bool {
    logs.match_indices(code).any(|(i, _)| {
        let before = logs[..i].chars().next_back();
        let after = logs[i + code.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric())
            && !after.is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn code_not_in_logs(pool: PgPool) {
    let logs = log_buffer();
    let h = harness(pool).await;
    h.client_riya().await;
    h.phone_client("+919876543210").await;

    let r = h.request_code("riya@kestrel.com", "email").await;
    let code = first_code(&h.emails(1).await[0].text);
    let wrong = other_code(&code);
    h.verify(&r.body["challenge_id"], &wrong, r.bind.as_deref())
        .await;
    let ok = h
        .verify(&r.body["challenge_id"], &code, r.bind.as_deref())
        .await;
    assert_eq!(ok.status(), StatusCode::NO_CONTENT);
    let session = cookie_value(&set_cookies(&ok), "xp_session").unwrap();
    h.me(Some(&session)).await;

    h.request_code("98765 43210", "whatsapp").await;
    let wa_code = h.whatsapps(1).await[0].2[0].clone();

    let text = String::from_utf8_lossy(&logs.lock().unwrap()).to_string();
    assert!(!text.is_empty(), "the subscriber captured events");
    for secret in [&code, &wrong, &wa_code] {
        assert!(
            !contains_code(&text, secret),
            "code {secret} appears in logs"
        );
    }
    assert!(!text.contains(&session), "session token appears in logs");
    assert!(
        !text.contains(r.bind.as_deref().unwrap()),
        "bind token in logs"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivated_client_same_response_sends_nothing(pool: PgPool) {
    let h = harness(pool).await;
    let riya = h.client_riya().await;
    let reference = h.request_code("riya@kestrel.com", "email").await;
    assert_eq!(h.emails(1).await.len(), 1);

    h.studio
        .set_user_status(riya, UserStatus::Deactivated)
        .await
        .unwrap();
    let r = h.request_code("riya@kestrel.com", "email").await;
    assert_eq!(h.emails(1).await.len(), 1, "nothing more sent");
    assert_eq!(shape(&r), shape(&reference));

    // A code requested before deactivation no longer signs in.
    let code = first_code(&h.email.sent()[0].text);
    let res = h
        .verify(
            &reference.body["challenge_id"],
            &code,
            reference.bind.as_deref(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_json(res).await, json!({"error": "invalid_code"}));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn session_extractor_rejects_expired_session(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;
    let session = h.sign_in("riya@kestrel.com").await;

    h.advance(chrono::Duration::days(30) - chrono::Duration::seconds(1));
    assert_eq!(h.me(Some(&session)).await.status(), StatusCode::OK);
    h.advance(chrono::Duration::seconds(2));
    let me = h.me(Some(&session)).await;
    assert_eq!(me.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(me).await, json!({"error": "signed_out"}));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn missing_or_garbage_session_is_signed_out(pool: PgPool) {
    let h = harness(pool).await;
    for cookie in [
        None,
        Some("garbage"),
        Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
    ] {
        let me = h.me(cookie).await;
        assert_eq!(me.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(body_json(me).await, json!({"error": "signed_out"}));
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn session_last_seen_bumped_at_most_every_5_minutes(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;
    let session = h.sign_in("riya@kestrel.com").await;
    let last_seen = || async {
        sqlx::query_scalar::<_, DateTime<Utc>>("select last_seen_at from app.sessions")
            .fetch_one(&h.db.admin)
            .await
            .unwrap()
    };
    assert_eq!(last_seen().await, t0());

    h.advance(chrono::Duration::minutes(4));
    assert_eq!(h.me(Some(&session)).await.status(), StatusCode::OK);
    assert_eq!(last_seen().await, t0(), "not bumped within 5 minutes");

    h.advance(chrono::Duration::minutes(1));
    assert_eq!(h.me(Some(&session)).await.status(), StatusCode::OK);
    assert_eq!(last_seen().await, t0() + chrono::Duration::minutes(5));
}

/// Tapping "resend" until the send limit is hit must not strand the person: the browser keeps its
/// `xp_otp_bind` cookie, so a code they already hold still works. The cookie is kept for EVERY
/// outcome (sent, rate-limited, unknown identifier), so its rotation reveals nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resend_keeps_the_bind_cookie_even_when_nothing_is_sent(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;

    let first = h.request_code("riya@kestrel.com", "email").await;
    let bind = first.bind.clone().expect("first request mints the cookie");
    let code = first_code(&h.emails(1).await[0].text);

    // Two more sends, then a fourth that is rate-limited and sends nothing.
    for _ in 0..3 {
        let again = h.request_code_bound("riya@kestrel.com", Some(&bind)).await;
        assert_eq!(again.status, StatusCode::ACCEPTED);
        assert_eq!(
            again.bind.as_deref(),
            Some(bind.as_str()),
            "the cookie must not rotate"
        );
    }
    assert_eq!(
        h.emails(3).await.len(),
        3,
        "the fourth request sent nothing"
    );

    // Same for someone who does not exist.
    let ghost = h
        .request_code_bound("nobody@example.com", Some(&bind))
        .await;
    assert_eq!(ghost.bind.as_deref(), Some(bind.as_str()));

    // The code from the very first request still signs them in.
    let res = h
        .verify(&first.body["challenge_id"], &code, Some(&bind))
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_browser_without_the_cookie_gets_a_fresh_one_each_time(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;
    let a = h.request_code("riya@kestrel.com", "email").await;
    let b = h.request_code("riya@kestrel.com", "email").await;
    assert_ne!(a.bind, b.bind);
    // A garbage cookie is treated as no cookie.
    let c = h
        .request_code_bound("riya@kestrel.com", Some("not-a-token"))
        .await;
    assert!(c.bind.is_some() && c.bind.as_deref() != Some("not-a-token"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_rate_limit_per_ip(pool: PgPool) {
    let h = harness_with(pool, |c| c.trust_proxy = true).await;
    let company = h.studio.client_company("Many").await.unwrap();
    for i in 0..61 {
        h.studio
            .client(company, "C", &format!("c{i}@many.example"))
            .await
            .unwrap();
    }
    for i in 0..61 {
        let r = h
            .request_code_with(&format!("c{i}@many.example"), "email", Some("203.0.113.7"))
            .await;
        assert_eq!(r.status, StatusCode::ACCEPTED);
    }
    assert_eq!(
        h.emails(60).await.len(),
        60,
        "61st from the same IP not sent"
    );

    // Another client IP is unaffected; the rightmost X-Forwarded-For entry is the client.
    h.request_code_with(
        "c60@many.example",
        "email",
        Some("198.51.100.1, 203.0.113.9"),
    )
    .await;
    assert_eq!(h.emails(61).await.len(), 61);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invited_client_with_pending_invitation_signs_in_and_is_activated(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h
        .studio
        .staff("Asha", "asha@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let p1 = h.studio.project(company, "P1", "Launch").await.unwrap();
    let dev = h
        .studio
        .user(NewUser {
            side: Side::Client,
            display_name: "Dev",
            email: Some("dev@kestrel.com"),
            phone: None,
            google_sub: None,
            status: UserStatus::Invited,
        })
        .await
        .unwrap();
    h.studio.link_client(dev, company).await.unwrap();
    h.studio
        .member(
            p1,
            dev,
            Some(h.roles.client_reviewer),
            MemberStatus::Invited,
        )
        .await
        .unwrap();
    h.studio
        .invitation(NewInvitation {
            side: Side::Client,
            identifier: "dev@kestrel.com",
            user_id: dev,
            role_id: h.roles.client_reviewer,
            project_id: Some(p1),
            invited_by: asha,
            expires_at: t0() + chrono::Duration::days(7),
        })
        .await
        .unwrap();

    let session = h.sign_in("Dev@Kestrel.com").await;
    assert_eq!(h.me(Some(&session)).await.status(), StatusCode::OK);
    let (status, member): (String, String) = sqlx::query_as(
        "select u.status, pm.status from app.users u \
         join app.project_members pm on pm.user_id = u.id where u.id = $1",
    )
    .bind(dev.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!((status.as_str(), member.as_str()), ("active", "active"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invited_user_with_expired_invitation_gets_nothing(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h
        .studio
        .staff("Asha", "asha@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let p1 = h.studio.project(company, "P1", "Launch").await.unwrap();
    let dev = h
        .studio
        .user(NewUser {
            side: Side::Client,
            display_name: "Dev",
            email: Some("dev@kestrel.com"),
            phone: None,
            google_sub: None,
            status: UserStatus::Invited,
        })
        .await
        .unwrap();
    h.studio.link_client(dev, company).await.unwrap();
    h.studio
        .invitation(NewInvitation {
            side: Side::Client,
            identifier: "dev@kestrel.com",
            user_id: dev,
            role_id: h.roles.client_reviewer,
            project_id: Some(p1),
            invited_by: asha,
            expires_at: t0() - chrono::Duration::seconds(1),
        })
        .await
        .unwrap();

    let r = h.request_code("dev@kestrel.com", "email").await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    assert!(h.emails(0).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn freelancer_gets_code_until_access_ends(pool: PgPool) {
    let h = harness(pool).await;
    // t0 is 2026-12-01 09:00 UTC; access ends 2026-12-01 23:59:59 IST = 18:29:59 UTC.
    h.studio
        .freelancer(
            "Kai",
            "kai@freelance.example",
            h.roles.freelancer,
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
        )
        .await
        .unwrap();
    let session = h.sign_in("kai@freelance.example").await;
    assert_eq!(h.me(Some(&session)).await.status(), StatusCode::OK);

    h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 1, 18, 30, 0).unwrap());
    assert_eq!(
        h.me(Some(&session)).await.status(),
        StatusCode::UNAUTHORIZED,
        "access ended"
    );
    let before = h.email.sent().len();
    h.request_code("kai@freelance.example", "email").await;
    assert_eq!(
        h.emails(before).await.len(),
        before,
        "no code after access ends"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn channel_must_match_identifier_kind(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;
    let r = h.request_code("riya@kestrel.com", "whatsapp").await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    assert!(h.emails(0).await.is_empty());
    assert!(h.wa.sent().is_empty());
}

// ---------------------------------------------------------------------------------------------
// Fix round 1 (ruling R19): decoy challenges come from the database like real ones
// ---------------------------------------------------------------------------------------------

/// Share of `n` requests whose challenge id has a hex digit >= '8' at index 15 (the first digit
/// after the version nibble). Postgres `uuidv7()` fills it with sub-millisecond time bits
/// (about half are >= '8'); the `uuid` crate's generator never produces one.
async fn high_share(h: &Harness, identifier: &str, n: usize) -> f64 {
    let mut high = 0usize;
    for _ in 0..n {
        let r = h.request_code(identifier, "email").await;
        assert_eq!(r.status, StatusCode::ACCEPTED);
        let id = uuid::Uuid::parse_str(r.body["challenge_id"].as_str().unwrap()).unwrap();
        assert_eq!(id.get_version_num(), 7);
        let c = id.to_string().chars().nth(15).unwrap();
        if c >= '8' {
            high += 1;
        }
        // Stay clear of the send limits and let Postgres' sub-millisecond bits vary.
        h.advance(chrono::Duration::minutes(16));
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    high as f64 / n as f64
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn challenge_ids_come_from_one_generator_for_eligible_and_unknown(pool: PgPool) {
    let h = harness(pool).await;
    h.client_riya().await;
    let eligible = high_share(&h, "riya@kestrel.com", 300).await;
    let unknown = high_share(&h, "nobody@example.com", 300).await;
    assert!(eligible > 0.25, "eligible high share {eligible}");
    assert!(unknown > 0.25, "unknown high share {unknown}");
}

async fn challenge_rows(h: &Harness, identifier: &str) -> i64 {
    sqlx::query_scalar("select count(*) from app.otp_challenges where identifier = $1")
        .bind(identifier)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_ineligible_request_stores_exactly_one_decoy_row_and_sends_nothing(pool: PgPool) {
    let h = harness(pool).await;
    let riya = h.client_riya().await;
    h.studio
        .staff("Asha", "asha@xperie.nz", h.roles.admin)
        .await
        .unwrap();

    h.request_code("nobody@example.com", "email").await;
    assert_eq!(challenge_rows(&h, "nobody@example.com").await, 1);
    assert!(h.emails(0).await.is_empty(), "nothing sent to unknown");
    h.request_code("asha@xperie.nz", "email").await;
    assert_eq!(challenge_rows(&h, "asha@xperie.nz").await, 1);
    assert!(h.emails(0).await.is_empty(), "nothing sent to staff");

    // Rate limited: three real sends; over the limits nothing is stored or sent (Plan 8 H6:
    // a flood cannot grow the table).
    // (One browser, FX1: the send limits count per browser.)
    let mut bind: Option<String> = None;
    for _ in 0..3 {
        bind = h
            .request_code_bound("riya@kestrel.com", bind.as_deref())
            .await
            .bind;
    }
    assert_eq!(h.emails(3).await.len(), 3);
    let limited = h
        .request_code_bound("riya@kestrel.com", bind.as_deref())
        .await;
    assert_eq!(limited.status, StatusCode::ACCEPTED);
    assert!(limited.body["challenge_id"].is_string());
    assert_eq!(challenge_rows(&h, "riya@kestrel.com").await, 3);
    assert_eq!(
        h.emails(3).await.len(),
        3,
        "rate-limited request sends nothing"
    );

    h.advance(chrono::Duration::hours(1));
    h.studio
        .set_user_status(riya, UserStatus::Deactivated)
        .await
        .unwrap();
    h.request_code("riya@kestrel.com", "email").await;
    assert_eq!(challenge_rows(&h, "riya@kestrel.com").await, 4);
    assert_eq!(h.emails(3).await.len(), 3);
    assert!(h.wa.sent().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn decoy_challenge_counts_attempts_burns_and_never_signs_in(pool: PgPool) {
    let h = harness(pool).await;
    let r = h.request_code("nobody@example.com", "email").await;
    let id = r.body["challenge_id"].clone();
    let uid = uuid::Uuid::parse_str(id.as_str().unwrap()).unwrap();
    let state = || async {
        sqlx::query_as::<_, (i32, bool)>(
            "select attempts, consumed_at is not null from app.otp_challenges where id = $1",
        )
        .bind(uid)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
    };
    assert_eq!(state().await, (0, false));

    let codes = ["000000", "123456", "999999", "424242", "000001", "654321"];
    for (i, code) in codes.iter().enumerate() {
        let res = h.verify(&id, code, r.bind.as_deref()).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        assert!(cookie_value(&set_cookies(&res), "xp_session").is_none());
        let (attempts, consumed) = state().await;
        let n = (i + 1).min(5) as i32;
        assert_eq!(attempts, n, "attempt {i}");
        assert_eq!(consumed, i + 1 >= 5, "attempt {i}");
    }
}

// ---------------------------------------------------------------------------------------------
// Fix round 2: malformed identifiers store a fixed placeholder, never attacker text
// ---------------------------------------------------------------------------------------------

const MALFORMED_PLACEHOLDER: &str = "<malformed>";

async fn assert_malformed_gets_normal_shape(h: &Harness, identifier: &str) {
    let normal = h.request_code("nobody@example.com", "email").await;
    let before = challenge_rows(h, MALFORMED_PLACEHOLDER).await;
    let r = h.request_code(identifier, "email").await;
    assert_eq!(r.status, StatusCode::ACCEPTED, "{identifier:?}");
    assert_eq!(shape(&r), shape(&normal));
    assert_eq!(
        challenge_rows(h, MALFORMED_PLACEHOLDER).await,
        before + 1,
        "exactly one placeholder row"
    );
    let stored: i64 = sqlx::query_scalar("select count(*) from app.otp_challenges")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert!(stored >= 2);
    assert!(h.emails(0).await.is_empty());
    assert!(h.wa.sent().is_empty());
}

/// Plan 8 H6: a NUL (or another control character) in any JSON string is refused before any
/// handler with `422 bad_characters`; the answer depends only on the input, so it reveals
/// nothing about accounts, and nothing is stored.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn malformed_identifier_with_nul_is_refused_before_anything_is_stored(pool: PgPool) {
    let h = harness(pool).await;
    for identifier in ["\u{0}", "a\u{0}b@x.com", "riya@kestrel.com\u{1}"] {
        let r = h.request_code(identifier, "email").await;
        assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY, "{identifier:?}");
        assert_eq!(r.body, json!({"error": "bad_characters"}));
    }
    let stored: i64 = sqlx::query_scalar("select count(*) from app.otp_challenges")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(stored, 0);
    assert!(h.emails(0).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn overlong_identifier_returns_same_202_shape(pool: PgPool) {
    let h = harness(pool).await;
    assert_malformed_gets_normal_shape(&h, &"a".repeat(10_000)).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unicode_emoji_and_rtl_identifiers_return_same_202_shape(pool: PgPool) {
    let h = harness(pool).await;
    assert_malformed_gets_normal_shape(&h, "\u{1F600}\u{1F4A5}").await;
    assert_malformed_gets_normal_shape(&h, "\u{202E}\u{05D0}\u{05D1}\u{202C}").await;
    // Whatever the normaliser accepts is stored normalised and answered alike.
    let normal = h.request_code("nobody@example.com", "email").await;
    let r = h
        .request_code("\u{05D0}\u{05D1}@\u{05D2}.com", "email")
        .await;
    assert_eq!(shape(&r), shape(&normal));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn channel_mismatch_stores_placeholder_not_input(pool: PgPool) {
    let h = harness(pool).await;
    let r = h.request_code("riya@kestrel.com", "whatsapp").await;
    assert_eq!(r.status, StatusCode::ACCEPTED);
    assert_eq!(challenge_rows(&h, MALFORMED_PLACEHOLDER).await, 1);
    assert_eq!(challenge_rows(&h, "riya@kestrel.com").await, 0);
}
