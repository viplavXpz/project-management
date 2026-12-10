//! Shared harness for the Google sign-in and access-lifecycle tests: a real `xp_app` pool
//! (forced RLS), built-in roles, a `FixedClock` and a fake `IdTokenVerifier`.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use api::{AppState, Config, build_app};
use async_trait::async_trait;
use auth::google::{GoogleError, IdClaims, IdTokenVerifier};
use auth::session::{SessionToken, session_ttl};
use axum::{
    Router,
    body::Body,
    http::{Request, Response, StatusCode, header},
};
use chrono::{DateTime, TimeZone, Utc};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{NewInvitation, NewUser, StudioFixture, TestDb, UserStatus};
use domain::clock::{Clock, FixedClock};
use domain::ids::{InvitationId, UserId, VersionId};
use domain::principal::Side;
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;

pub const CLIENT_ID: &str = "test-client.apps.googleusercontent.com";
pub const DOMAIN: &str = "xperie.nz";
pub const ISSUER: &str = "https://accounts.google.com";

pub fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap()
}

/// Scripted verifier: returns what the test queued and records what it was called with.
#[derive(Default)]
pub struct FakeGoogle {
    next: Mutex<Option<Result<IdClaims, GoogleError>>>,
    calls: Mutex<Vec<(String, String)>>,
}

impl FakeGoogle {
    pub fn queue(&self, r: Result<IdClaims, GoogleError>) {
        *self.next.lock().unwrap() = Some(r);
    }

    /// `(code, pkce_verifier)` of every call.
    pub fn calls(&self) -> Vec<(String, String)> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl IdTokenVerifier for FakeGoogle {
    async fn verify_code(&self, code: &str, pkce_verifier: &str) -> Result<IdClaims, GoogleError> {
        self.calls
            .lock()
            .unwrap()
            .push((code.to_string(), pkce_verifier.to_string()));
        self.next
            .lock()
            .unwrap()
            .take()
            .unwrap_or(Err(GoogleError::Exchange))
    }
}

/// Claims of a valid token for `sub`/`email` bound to `nonce`.
pub fn valid_claims(nonce: &str, sub: &str, email: &str, now: DateTime<Utc>) -> IdClaims {
    IdClaims {
        iss: ISSUER.into(),
        aud: vec![CLIENT_ID.into()],
        azp: None,
        exp: (now + chrono::Duration::hours(1)).timestamp(),
        iat: Some(now.timestamp()),
        nbf: None,
        nonce: Some(nonce.into()),
        sub: sub.into(),
        email: Some(email.into()),
        email_verified: true,
        hd: Some(DOMAIN.into()),
    }
}

pub struct Harness {
    pub db: TestDb,
    pub studio: StudioFixture,
    pub roles: BuiltinRoles,
    pub app: Router,
    pub clock: Arc<FixedClock>,
    pub google: Arc<FakeGoogle>,
    pub email: providers::CaptureEmail,
    pub wa: providers::FakeWhatsApp,
    /// The in-memory object store in the app's state.
    pub storage: Arc<storage::MemoryStore>,
    /// The AI helper's model: scripted per test (`push`, `push_err`), records every request.
    pub gemini: Arc<providers::gemini::FakeGemini>,
    /// What the share runner runs on.
    pub state: api::AppState,
}

/// The studio's built-in Artist role (the harness's `roles.artist` is "Artist (limited)").
pub async fn builtin_artist(h: &Harness) -> domain::ids::RoleId {
    let id: uuid::Uuid = sqlx::query_scalar(
        "select id from app.roles where studio_id = $1 and builtin_key = 'artist'",
    )
    .bind(h.studio.id.as_uuid())
    .fetch_one(&h.studio.admin)
    .await
    .unwrap();
    domain::ids::RoleId(id)
}

pub async fn harness(pool: PgPool) -> Harness {
    harness_with(pool, |_| {}).await
}

pub async fn harness_with(pool: PgPool, tweak: impl FnOnce(&mut Config)) -> Harness {
    let db = TestDb::new(pool).await.unwrap();
    let studio = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let mut roles = seed_builtin_roles(&mut conn, studio.id).await.unwrap();
    drop(conn);
    // The worlds' artist is "Artist (limited)" (`StudioFixture::limited_artist`): what the
    // built-in Artist may do since 9 Dec 2026 is tested in `artists_run_projects.rs`.
    roles.artist = studio.limited_artist().await.unwrap();

    let mut config = Config::test_default();
    config.google_client_id = CLIENT_ID.into();
    config.google_client_secret = "test-client-secret".into();
    config.google_workspace_domain = DOMAIN.into();
    tweak(&mut config);

    let clock = Arc::new(FixedClock::new(t0()));
    let google = Arc::new(FakeGoogle::default());
    let email = providers::CaptureEmail::new();
    let wa = providers::FakeWhatsApp::new();
    let storage = Arc::new(storage::MemoryStore::new());
    let gemini = Arc::new(providers::gemini::FakeGemini::default());
    let state = AppState {
        db: db.app.clone(),
        live: api::live::Hub::new(db.app.clone()),
        config: Arc::new(config),
        clock: clock.clone(),
        email: Arc::new(email.clone()),
        whatsapp: Arc::new(wa.clone()),
        google: google.clone(),
        storage: storage.clone(),
        sales: std::sync::Arc::new(api::sales_deps::SalesDeps::fake()),
        assistant: api::state::AssistantDeps::new(gemini.clone()),
    };
    Harness {
        app: build_app(state.clone()),
        state,
        db,
        studio,
        roles,
        clock,
        google,
        email,
        wa,
        storage,
        gemini,
    }
}

pub fn set_cookies(res: &Response<Body>) -> Vec<String> {
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .map(|v| v.to_str().unwrap().to_string())
        .collect()
}

pub fn cookie_value(cookies: &[String], name: &str) -> Option<String> {
    cookies.iter().find_map(|c| {
        let (k, v) = c.split(';').next()?.split_once('=')?;
        (k.trim() == name).then(|| v.trim().to_string())
    })
}

pub fn cookie_line<'a>(cookies: &'a [String], name: &str) -> &'a str {
    cookies
        .iter()
        .find(|c| c.starts_with(&format!("{name}=")))
        .unwrap_or_else(|| panic!("no {name} cookie in {cookies:?}"))
}

pub fn location(res: &Response<Body>) -> String {
    res.headers()
        .get(header::LOCATION)
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default()
}

pub async fn body_json(res: Response<Body>) -> Value {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    }
}

impl Harness {
    /// The `MemoryStore` behind the app (`accept_part`, `put_object`, `object`).
    pub fn storage(&self) -> &storage::MemoryStore {
        &self.storage
    }

    pub async fn send(&self, req: Request<Body>) -> Response<Body> {
        self.app.clone().oneshot(req).await.unwrap()
    }

    pub async fn get(&self, uri: &str, cookie: Option<&str>) -> Response<Body> {
        let mut req = Request::get(uri);
        if let Some(c) = cookie {
            req = req.header(header::COOKIE, c);
        }
        self.send(req.body(Body::empty()).unwrap()).await
    }

    /// Any method, optionally signed in (`session` is the cookie value) and with a JSON body.
    pub async fn call(
        &self,
        method: axum::http::Method,
        uri: &str,
        session: Option<&str>,
        body: Option<Value>,
    ) -> Response<Body> {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(s) = session {
            req = req.header(header::COOKIE, format!("xp_session={s}"));
        }
        let body = match body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        self.send(req.body(body).unwrap()).await
    }

    /// The clock moves on by the 5 minutes a share waits, and the runner runs once.
    pub async fn five_minutes_later(&self) -> Vec<(VersionId, db::share_queue::Ran)> {
        let wait = chrono::Duration::seconds(self.state.config.share_hold_secs);
        self.clock.set(self.clock.now() + wait);
        api::share_runner::run_once(&self.state).await
    }

    /// Press share and let the client have it: what one request did before the 5 minutes. A refusal
    /// at the press is answered as it is; a refusal at the end fails the test. Answers `200
    /// {client_number}`, the number the runner gave it.
    pub async fn share(&self, uri: &str, session: &str) -> (StatusCode, Value) {
        let res = self
            .call(axum::http::Method::POST, uri, Some(session), None)
            .await;
        let (status, body) = (res.status(), body_json(res).await);
        if status != StatusCode::OK {
            return (status, body);
        }
        let keys: Vec<&String> = body.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["due_at"]);
        match self.five_minutes_later().await.as_slice() {
            [(_, db::share_queue::Ran::Shared(n))] => {
                (status, serde_json::json!({ "client_number": n }))
            }
            other => panic!("{uri}: {other:?}"),
        }
    }

    pub async fn me(&self, session: &str) -> Response<Body> {
        self.get("/api/me", Some(&format!("xp_session={session}")))
            .await
    }

    /// Create a session for `user` directly (as the sign-in flows do); returns the cookie value.
    pub async fn session_for(&self, user: UserId) -> String {
        let token = SessionToken::generate().unwrap();
        let now = self.clock.now();
        db::sessions::create(
            &self.db.app,
            db::sessions::NewSession {
                studio_id: self.studio.id,
                user_id: user,
                token_hash: &token.hash(),
                now,
                expires_at: now + session_ttl(),
                user_agent: None,
                preview_target: None,
            },
        )
        .await
        .unwrap();
        token.encode()
    }

    pub async fn admin_user(&self) -> UserId {
        self.studio
            .staff("Asha", "asha@xperie.nz", self.roles.admin)
            .await
            .unwrap()
    }

    /// An invited staff user (no `google_sub`) with a pending studio invitation by `inviter`.
    pub async fn invited_staff(
        &self,
        name: &str,
        email: &str,
        inviter: UserId,
    ) -> (UserId, InvitationId) {
        let user = self
            .studio
            .user(NewUser {
                side: Side::Studio,
                display_name: name,
                email: Some(email),
                phone: None,
                google_sub: None,
                status: UserStatus::Invited,
            })
            .await
            .unwrap();
        self.studio
            .membership(user, self.roles.lead, false, None)
            .await
            .unwrap();
        let inv = self
            .studio
            .invitation(NewInvitation {
                side: Side::Studio,
                identifier: email,
                user_id: user,
                role_id: self.roles.lead,
                project_id: None,
                invited_by: inviter,
                expires_at: t0() + chrono::Duration::days(7),
            })
            .await
            .unwrap();
        (user, inv)
    }
}
