//! The isolation rule end to end (Task 6): anything a caller cannot access is a 404 whose
//! response is byte-identical to a non-existent id. Runs under a real `xp_app` login
//! (forced RLS) with sessions created directly through the definer functions.

use std::sync::Arc;

use api::{AppState, Config, build_app};
use auth::session::{SessionToken, session_ttl};
use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Request, StatusCode, header},
};
use chrono::{DateTime, TimeZone, Utc};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::sessions::{NewSession, create as create_session};
use db::testing::{MemberStatus, StudioFixture, TestDb, UserStatus};
use domain::clock::FixedClock;
use domain::ids::{ClientCompanyId, ProjectId, UserId};
use http_body_util::BodyExt;
use providers::{CaptureEmail, FakeWhatsApp};
use serde_json::{Value, json};
use sqlx::PgPool;
use tower::ServiceExt;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap()
}

struct World {
    db: TestDb,
    studio: StudioFixture,
    roles: BuiltinRoles,
    app: Router,
    company: ClientCompanyId,
    p1: ProjectId,
    p2: ProjectId,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    bytes: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap()
    }
}

/// One studio, one client company with two projects (P1 "Alpha", P2 "Beta").
async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let studio = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, studio.id).await.unwrap();
    drop(conn);
    let company = studio.client_company("Kestrel Films").await.unwrap();
    let p1 = studio.project(company, "KES-1", "Alpha").await.unwrap();
    let p2 = studio.project(company, "KES-2", "Beta").await.unwrap();
    let state = AppState {
        db: db.app.clone(),
        live: api::live::Hub::new(db.app.clone()),
        config: Arc::new(Config::test_default()),
        clock: Arc::new(FixedClock::new(t0())),
        email: Arc::new(CaptureEmail::new()),
        whatsapp: Arc::new(FakeWhatsApp::new()),
        google: Arc::new(auth::google::UnconfiguredVerifier),
        storage: Arc::new(storage::MemoryStore::new()),
        sales: std::sync::Arc::new(api::sales_deps::SalesDeps::fake()),
        assistant: api::state::AssistantDeps::not_configured(),
    };
    World {
        app: build_app(state),
        db,
        studio,
        roles,
        company,
        p1,
        p2,
    }
}

impl World {
    /// A signed-in session cookie value for `user` (created through the definer function).
    async fn session(&self, user: UserId) -> String {
        let token = SessionToken::generate().unwrap();
        create_session(
            &self.db.app,
            NewSession {
                studio_id: self.studio.id,
                user_id: user,
                token_hash: &token.hash(),
                now: t0(),
                expires_at: t0() + session_ttl(),
                user_agent: None,
                preview_target: None,
            },
        )
        .await
        .unwrap();
        token.encode()
    }

    async fn get(&self, path: &str, session: Option<&str>) -> Reply {
        let mut req = Request::get(path);
        if let Some(s) = session {
            req = req.header(header::COOKIE, format!("xp_session={s}"));
        }
        let res = self
            .app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
        Reply {
            status,
            headers,
            bytes,
        }
    }

    async fn client_of_p1(&self, email: &str) -> (UserId, String) {
        let user = self
            .studio
            .client(self.company, "Riya", email)
            .await
            .unwrap();
        self.studio
            .member(
                self.p1,
                user,
                Some(self.roles.client_lead),
                MemberStatus::Active,
            )
            .await
            .unwrap();
        let s = self.session(user).await;
        (user, s)
    }

    async fn artist_on_p1(&self) -> (UserId, String) {
        let user = self
            .studio
            .staff("Arjun", "arjun@xperie.nz", self.roles.artist)
            .await
            .unwrap();
        self.studio.assign(self.p1, user).await.unwrap();
        let s = self.session(user).await;
        (user, s)
    }

    async fn admin(&self) -> (UserId, String) {
        let user = self
            .studio
            .staff("Maya", "maya@xperie.nz", self.roles.admin)
            .await
            .unwrap();
        let s = self.session(user).await;
        (user, s)
    }
}

/// What a client sees of a project (no delivery date or note before there is one). No health:
/// clients read `late` with the missed agreed date, or nothing (owner answer 5).
const CLIENT_PROJECT_KEYS: [&str; 10] = [
    "archived",
    "extra_rounds",
    "id",
    "name",
    "plan_status",
    "round_limit",
    // 0125: how the rounds are counted.
    "round_mode",
    "rounds_used",
    "stage",
    "turn",
];

fn keys_of(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

fn ids_of(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_string())
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_see_uninvited_project_same_company(pool: PgPool) {
    let w = world(pool).await;
    let (_, s) = w.client_of_p1("riya@kestrel.com").await;

    let ok = w.get(&format!("/api/projects/{}", w.p1), Some(&s)).await;
    assert_eq!(ok.status, StatusCode::OK);

    let hidden = w.get(&format!("/api/projects/{}", w.p2), Some(&s)).await;
    let random = w
        .get(&format!("/api/projects/{}", uuid::Uuid::now_v7()), Some(&s))
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
    assert_eq!(hidden.bytes, random.bytes);
    assert_eq!(hidden.json(), json!({"error": "not_found"}));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unknown_and_inaccessible_404_have_identical_headers_and_body(pool: PgPool) {
    let w = world(pool).await;
    let (_, client) = w.client_of_p1("riya@kestrel.com").await;
    let (_, artist) = w.artist_on_p1().await;

    for s in [&client, &artist] {
        let hidden = w.get(&format!("/api/projects/{}", w.p2), Some(s)).await;
        let random = w
            .get(&format!("/api/projects/{}", uuid::Uuid::now_v7()), Some(s))
            .await;
        let not_a_uuid = w.get("/api/projects/not-a-uuid", Some(s)).await;
        for other in [&random, &not_a_uuid] {
            assert_eq!(hidden.status, other.status);
            assert_eq!(hidden.headers, other.headers);
            assert_eq!(hidden.bytes, other.bytes);
        }
        assert_eq!(hidden.status, StatusCode::NOT_FOUND);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_list_only_member_projects(pool: PgPool) {
    let w = world(pool).await;
    let (_, s) = w.client_of_p1("riya@kestrel.com").await;

    let list = w.get("/api/projects", Some(&s)).await;
    assert_eq!(list.status, StatusCode::OK);
    let v = list.json();
    assert_eq!(ids_of(&v), vec![w.p1.to_string()]);
    // Plan 2 added the computed progress fields; code, company and job type stay studio-only.
    assert_eq!(keys_of(&v[0]), CLIENT_PROJECT_KEYS);
    assert_eq!(v[0]["name"], "Alpha");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_list_only_assigned(pool: PgPool) {
    let w = world(pool).await;
    let (_, s) = w.artist_on_p1().await;

    let v = w.get("/api/projects", Some(&s)).await.json();
    assert_eq!(ids_of(&v), vec![w.p1.to_string()]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_cannot_open_unassigned_project_by_id(pool: PgPool) {
    let w = world(pool).await;
    let (_, s) = w.artist_on_p1().await;

    let r = w.get(&format!("/api/projects/{}", w.p2), Some(&s)).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.json(), json!({"error": "not_found"}));
    let ok = w.get(&format!("/api/projects/{}", w.p1), Some(&s)).await;
    assert_eq!(ok.status, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invited_but_not_accepted_client_sees_nothing(pool: PgPool) {
    let w = world(pool).await;
    let user = w
        .studio
        .client(w.company, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    // Membership is only invited; the user itself is active so they can hold a session.
    w.studio
        .member(w.p1, user, Some(w.roles.client_lead), MemberStatus::Invited)
        .await
        .unwrap();
    let s = w.session(user).await;

    let list = w.get("/api/projects", Some(&s)).await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.json(), json!([]));
    let r = w.get(&format!("/api/projects/{}", w.p1), Some(&s)).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn removed_member_loses_access_immediately(pool: PgPool) {
    let w = world(pool).await;
    let (user, s) = w.client_of_p1("riya@kestrel.com").await;
    let path = format!("/api/projects/{}", w.p1);
    assert_eq!(w.get(&path, Some(&s)).await.status, StatusCode::OK);

    w.studio
        .set_member_status(w.p1, user, MemberStatus::Removed)
        .await
        .unwrap();
    // Same session, next request.
    let r = w.get(&path, Some(&s)).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(w.get("/api/projects", Some(&s)).await.json(), json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn signed_out_gets_401_not_404(pool: PgPool) {
    let w = world(pool).await;
    for path in [
        "/api/projects".to_string(),
        format!("/api/projects/{}", w.p1),
        format!("/api/projects/{}", uuid::Uuid::now_v7()),
        "/api/me".to_string(),
    ] {
        let r = w.get(&path, None).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(r.json(), json!({"error": "signed_out"}));
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivated_user_session_gets_401(pool: PgPool) {
    let w = world(pool).await;
    let (user, s) = w.client_of_p1("riya@kestrel.com").await;
    assert_eq!(
        w.get("/api/projects", Some(&s)).await.status,
        StatusCode::OK
    );

    w.studio
        .set_user_status(user, UserStatus::Deactivated)
        .await
        .unwrap();
    for path in [
        "/api/projects".to_string(),
        format!("/api/projects/{}", w.p1),
        "/api/me".to_string(),
    ] {
        let r = w.get(&path, Some(&s)).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn me_lists_capability_keys_not_role_names(pool: PgPool) {
    let w = world(pool).await;
    let (admin, s) = w.admin().await;

    let r = w.get("/api/me", Some(&s)).await;
    assert_eq!(r.status, StatusCode::OK);
    let v = r.json();
    assert_eq!(
        keys_of(&v),
        vec![
            "calling_on",
            "display_name",
            "preview_of",
            "project_caps",
            "role_name",
            "sales_caps",
            // The markets this person's leads come from (ids, not role names): the lead page hides a chip that only
            // repeats them (small-laptop work, 29 Dec).
            "sales_markets",
            "side",
            "studio_caps",
            "user_id"
        ]
    );
    assert_eq!(v["user_id"], admin.to_string());
    assert_eq!(v["display_name"], "Maya");
    assert_eq!(v["side"], "studio");
    assert!(v["preview_of"].is_null());
    let caps: Vec<&str> = v["studio_caps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap())
        .collect();
    assert!(!caps.is_empty());
    assert!(caps.contains(&"project.view"));
    assert!(caps.iter().all(|c| c.contains('.')));
    assert!(v["project_caps"].is_object());
    // The person's own role is named for the account button (UI redesign R6), in `role_name`
    // alone: no role name anywhere else in the payload.
    assert_eq!(v["role_name"], "Admin");
    let mut rest = v.clone();
    rest.as_object_mut().unwrap().remove("role_name");
    let text = rest.to_string();
    for name in ["Admin", "Lead", "Artist", "role_name", "\"role\""] {
        assert!(!text.contains(name), "{name} leaked into /api/me: {text}");
    }

    // An artist's project caps are listed per project, as keys.
    let (_, artist) = w.artist_on_p1().await;
    let v = w.get("/api/me", Some(&artist)).await.json();
    let per_project = v["project_caps"][w.p1.to_string()].as_array().unwrap();
    assert!(per_project.iter().any(|c| c == "project.view"));
    assert!(v["project_caps"].get(w.p2.to_string()).is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_me_has_no_studio_caps(pool: PgPool) {
    let w = world(pool).await;
    let (_, s) = w.client_of_p1("riya@kestrel.com").await;

    let v = w.get("/api/me", Some(&s)).await.json();
    assert_eq!(v["side"], "client");
    assert_eq!(v["studio_caps"], json!([]));
    assert_eq!(
        v["role_name"],
        Value::Null,
        "a client holds a role per project"
    );
    let caps = v["project_caps"][w.p1.to_string()].as_array().unwrap();
    assert!(caps.iter().any(|c| c == "project.view"));
    assert!(v["project_caps"].get(w.p2.to_string()).is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_project_detail_includes_code_and_company_but_client_detail_does_not(pool: PgPool) {
    let w = world(pool).await;
    let (_, client) = w.client_of_p1("riya@kestrel.com").await;
    let (_, artist) = w.artist_on_p1().await;
    let path = format!("/api/projects/{}", w.p1);

    let mut studio = w.get(&path, Some(&artist)).await.json();
    // The creation day (IST) is today's: checked for shape only.
    let created = studio.as_object_mut().unwrap().remove("created_on");
    assert!(created.is_some_and(|c| c.is_string()), "{studio}");
    assert_eq!(
        studio,
        json!({
            "id": w.p1.to_string(),
            "code": "KES-1",
            "name": "Alpha",
            "client_company_id": w.company.to_string(),
            "client_company_name": "Kestrel Films",
            "round_limit": 3,
            "round_mode": "project",
            "round_mode_fixed": false,
            "rounds_used": 0,
            "extra_rounds": 0,
            "feedback_send_mode": "any_member",
            "plan_status": "draft",
            "archived": false,
            "stage": "setting_up",
            "health": "on_track",
            "turn": "studio",
            "share_by": "artist",
            "qc_required": false,
            // UX D4: a new project's milestones follow their start dates.
            "milestone_order": "date",
        })
    );

    let c = w.get(&path, Some(&client)).await;
    assert_eq!(keys_of(&c.json()), CLIENT_PROJECT_KEYS);
    let text = String::from_utf8(c.bytes).unwrap();
    assert!(!text.contains("KES-1") && !text.contains("Kestrel"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_sees_all_projects_of_studio_but_not_other_studios(pool: PgPool) {
    let w = world(pool).await;
    let (_, s) = w.admin().await;

    // A second studio with its own project.
    let other = w.db.studio("Other Studio").await.unwrap();
    let company = other.client_company("Other Co").await.unwrap();
    let foreign = other.project(company, "OTH-1", "Foreign").await.unwrap();

    let v = w.get("/api/projects", Some(&s)).await.json();
    let mut got = ids_of(&v);
    got.sort();
    let mut want = vec![w.p1.to_string(), w.p2.to_string()];
    want.sort();
    assert_eq!(got, want);
    assert_eq!(
        keys_of(&v[0]),
        vec![
            "archived",
            "client_company_id",
            "client_company_name",
            "code",
            "created_on",
            "extra_rounds",
            "feedback_send_mode",
            "health",
            "id",
            "milestone_order",
            "name",
            "plan_status",
            "qc_required",
            "round_limit",
            "round_mode",
            "round_mode_fixed",
            "rounds_used",
            "share_by",
            "stage",
            "turn"
        ]
    );

    let r = w.get(&format!("/api/projects/{foreign}"), Some(&s)).await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let random = w
        .get(&format!("/api/projects/{}", uuid::Uuid::now_v7()), Some(&s))
        .await;
    assert_eq!(r.bytes, random.bytes);
    assert_eq!(r.headers, random.headers);
}

/// Belt and braces: RLS lets a user see a project they are an active member of (the policy
/// reads membership only, never capabilities). With a role that lacks `project.view`, only
/// the in-code `can()` check denies, so these tests fail if that check is removed.
async fn assert_404_and_empty_list(w: &World, session: &str) {
    let r = w
        .get(&format!("/api/projects/{}", w.p1), Some(session))
        .await;
    let random = w
        .get(
            &format!("/api/projects/{}", uuid::Uuid::now_v7()),
            Some(session),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    assert_eq!(r.headers, random.headers);
    assert_eq!(r.bytes, random.bytes);
    let list = w.get("/api/projects", Some(session)).await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.json(), json!([]));
}

async fn row_visible_under_rls(w: &World, user: UserId, project: ProjectId) -> bool {
    db::tx::with_user(&w.db.app, user, async |c| {
        db::projects::get_client(c, project).await
    })
    .await
    .unwrap()
    .is_some()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_without_project_view_cap_gets_404_and_empty_list_even_when_assigned(pool: PgPool) {
    let w = world(pool).await;
    let role = w
        .studio
        .role(
            domain::principal::Side::Studio,
            "No view",
            Some(domain::principal::ProjectScope::Assigned),
            &[domain::capability::Cap::ProjectEdit],
        )
        .await
        .unwrap();
    let user = w.studio.staff("Nia", "nia@xperie.nz", role).await.unwrap();
    w.studio.assign(w.p1, user).await.unwrap();
    let s = w.session(user).await;

    // RLS alone would allow the row; only can() denies.
    assert!(row_visible_under_rls(&w, user, w.p1).await);
    assert_404_and_empty_list(&w, &s).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_member_without_project_view_cap_gets_404_and_empty_list(pool: PgPool) {
    let w = world(pool).await;
    let role = w
        .studio
        .role(
            domain::principal::Side::Client,
            "No view client",
            None,
            &[domain::capability::Cap::FeedbackSend],
        )
        .await
        .unwrap();
    let user = w
        .studio
        .client(w.company, "Sam", "sam@kestrel.com")
        .await
        .unwrap();
    w.studio
        .member(w.p1, user, Some(role), MemberStatus::Active)
        .await
        .unwrap();
    let s = w.session(user).await;

    assert!(row_visible_under_rls(&w, user, w.p1).await);
    assert_404_and_empty_list(&w, &s).await;
}
