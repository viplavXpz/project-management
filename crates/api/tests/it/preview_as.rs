//! Preview as (Task 10): an Admin views the app exactly as another person sees it, read-only and
//! audited. Runs under a real `xp_app` login (forced RLS) with a `FixedClock`.

use crate::common::*;
use axum::{
    body::Body,
    http::{Method, Request, Response, StatusCode, header},
};
use chrono::Duration;
use db::testing::{MemberStatus, UserStatus};
use domain::capability::Cap;
use domain::ids::{ProjectId, UserId};
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

struct World {
    h: Harness,
    asha: UserId,
    asha_token: String,
    riya: UserId,
    p1: ProjectId,
    p2: ProjectId,
}

/// Admin Asha; client Riya (Client lead on P1 only); P2 exists but Riya is not on it.
async fn world(pool: PgPool) -> World {
    world_with(pool, |_| {}).await
}

async fn world_with(pool: PgPool, tweak: impl FnOnce(&mut api::Config)) -> World {
    let h = harness_with(pool, tweak).await;
    let asha = h.admin_user().await;
    let asha_token = h.session_for(asha).await;
    let company = h.studio.client_company("Kestrel Films").await.unwrap();
    let riya = h
        .studio
        .client(company, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    let p1 = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let p2 = h.studio.project(company, "KES-2", "Beta").await.unwrap();
    h.studio
        .member(p1, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    World {
        h,
        asha,
        asha_token,
        riya,
        p1,
        p2,
    }
}

fn cookie_header(session: &str, admin: Option<&str>) -> String {
    match admin {
        Some(a) => format!("xp_session={session}; xp_session_admin={a}"),
        None => format!("xp_session={session}"),
    }
}

impl World {
    async fn send(
        &self,
        method: Method,
        uri: &str,
        cookie: Option<&str>,
        body: Option<Value>,
    ) -> Response<Body> {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(c) = cookie {
            req = req.header(header::COOKIE, c);
        }
        let body = match body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        self.h.send(req.body(body).unwrap()).await
    }

    /// Start a preview of `target` from the Admin's session; returns the response.
    async fn start_preview(&self, admin_token: &str, target: UserId) -> Response<Body> {
        self.send(
            Method::POST,
            &format!("/api/admin/preview/{target}"),
            Some(&cookie_header(admin_token, None)),
            None,
        )
        .await
    }

    /// Start a preview and return `(cookie header for the preview, preview token)`.
    async fn preview(&self, target: UserId) -> (String, String) {
        let res = self.start_preview(&self.asha_token, target).await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT, "preview must start");
        let cookies = set_cookies(&res);
        let token = cookie_value(&cookies, "xp_session").unwrap();
        let admin = cookie_value(&cookies, "xp_session_admin").unwrap();
        assert_eq!(
            admin, self.asha_token,
            "the admin token moves to the admin cookie"
        );
        (cookie_header(&token, Some(&admin)), token)
    }

    async fn audit_actions(&self) -> Vec<String> {
        sqlx::query_scalar(
            "select action from app.audit_events where action like 'preview.%' order by id",
        )
        .fetch_all(&self.h.db.admin)
        .await
        .unwrap()
    }

    async fn me(&self, token: &str) -> Response<Body> {
        self.h.me(token).await
    }

    async fn session_count(&self) -> i64 {
        sqlx::query_scalar("select count(*) from app.sessions")
            .fetch_one(&self.h.db.admin)
            .await
            .unwrap()
    }
}

async fn bytes(res: Response<Body>) -> (StatusCode, Vec<(String, String)>, Vec<u8>) {
    use http_body_util::BodyExt;
    let status = res.status();
    let mut headers: Vec<(String, String)> = res
        .headers()
        .iter()
        .filter(|(k, _)| *k != header::SET_COOKIE)
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    headers.sort();
    let body = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (status, headers, body)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_sees_exactly_target_projects(pool: PgPool) {
    let w = world(pool).await;
    let (cookie, _) = w.preview(w.riya).await;

    let res = w
        .send(Method::GET, "/api/projects", Some(&cookie), None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let list = body_json(res).await;
    let items = list.as_array().unwrap();
    assert_eq!(items.len(), 1, "Riya sees only P1");
    assert_eq!(items[0]["id"], json!(w.p1.to_string()));
    let mut keys: Vec<_> = items[0].as_object().unwrap().keys().cloned().collect();
    keys.sort();
    assert!(
        !keys
            .iter()
            .any(|k| ["code", "client_company_name", "job_type"].contains(&k.as_str())),
        "the client's shape, not the studio's: {keys:?}"
    );
    assert!(keys.contains(&"stage".to_string()) && keys.contains(&"name".to_string()));

    // The Admin's own session is untouched and still sees both.
    let res = w
        .send(
            Method::GET,
            "/api/projects",
            Some(&cookie_header(&w.asha_token, None)),
            None,
        )
        .await;
    assert_eq!(body_json(res).await.as_array().unwrap().len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_shows_target_caps_and_me_names_the_admin(pool: PgPool) {
    let w = world(pool).await;
    let (cookie, _) = w.preview(w.riya).await;
    let me = body_json(w.send(Method::GET, "/api/me", Some(&cookie), None).await).await;
    assert_eq!(me["user_id"], json!(w.riya.to_string()));
    assert_eq!(me["preview_of"]["admin_user_id"], json!(w.asha.to_string()));
    assert_eq!(me["studio_caps"], json!([]), "a client has no studio caps");
    assert_eq!(
        me["role_name"],
        Value::Null,
        "a client holds a role per project"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_blocks_writes(pool: PgPool) {
    let w = world(pool).await;
    let (cookie, _) = w.preview(w.riya).await;
    let res = w
        .send(
            Method::POST,
            &format!("/api/projects/{}/invitations", w.p1),
            Some(&cookie),
            Some(json!({"display_name": "Dev", "email": "dev@kestrel.com", "role_id": w.h.roles.client_reviewer})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(res).await, json!({"error": "preview_read_only"}));
    let n: i64 = sqlx::query_scalar("select count(*) from app.invitations")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0, "nothing was created");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_mutating_method_is_blocked_except_the_two_exempt_routes(pool: PgPool) {
    let w = world(pool).await;
    let (cookie, _) = w.preview(w.riya).await;
    for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
        let res = w
            .send(
                method.clone(),
                "/api/projects",
                Some(&cookie),
                Some(json!({})),
            )
            .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{method}");
    }
}

/// Layer 2 in isolation: a write route that does no capability check of its own.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn middleware_blocks_a_write_route_with_no_capability_gate(pool: PgPool) {
    let w = world(pool).await;
    let (cookie, _) = w.preview(w.riya).await;
    let res = w
        .send(
            Method::POST,
            "/api/auth/code/request",
            Some(&cookie),
            Some(json!({"identifier": "riya@kestrel.com", "channel": "email"})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(res).await, json!({"error": "preview_read_only"}));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_is_audited_started_viewed_ended(pool: PgPool) {
    let w = world(pool).await;
    let (cookie, _) = w.preview(w.riya).await;
    w.send(Method::GET, "/api/me", Some(&cookie), None).await;
    let res = w
        .send(Method::POST, "/api/admin/preview/exit", Some(&cookie), None)
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        w.audit_actions().await,
        ["preview.started", "preview.viewed", "preview.ended"]
    );
    let rows: Vec<(Option<Uuid>, Option<Uuid>, Option<Uuid>)> = sqlx::query_as(
        "select actor_user_id, preview_of, target_id from app.audit_events \
         where action = 'preview.started'",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        rows,
        [(
            Some(w.asha.as_uuid()),
            Some(w.asha.as_uuid()),
            Some(w.riya.as_uuid())
        )]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn viewed_audit_records_the_route_template_not_ids_or_query(pool: PgPool) {
    let w = world(pool).await;
    let (cookie, _) = w.preview(w.riya).await;
    w.send(
        Method::GET,
        &format!("/api/projects/{}?secret=1", w.p1),
        Some(&cookie),
        None,
    )
    .await;
    let data: Value =
        sqlx::query_scalar("select data from app.audit_events where action = 'preview.viewed'")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(data["path"], json!("/api/projects/{id}"));
    assert_eq!(data["status"], json!(200));
    assert!(!data.to_string().contains("secret"));
    assert!(!data.to_string().contains(&w.p1.to_string()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn exit_restores_the_admin_session_and_kills_the_preview_token(pool: PgPool) {
    let w = world(pool).await;
    let (cookie, preview_token) = w.preview(w.riya).await;
    let res = w
        .send(Method::POST, "/api/admin/preview/exit", Some(&cookie), None)
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    assert_eq!(cookie_value(&cookies, "xp_session").unwrap(), w.asha_token);
    assert!(cookie_line(&cookies, "xp_session_admin").contains("Max-Age=0"));

    let me = body_json(w.me(&w.asha_token).await).await;
    assert_eq!(me["user_id"], json!(w.asha.to_string()));
    assert!(me["preview_of"].is_null());
    assert_eq!(
        w.me(&preview_token).await.status(),
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn exit_with_missing_or_foreign_admin_cookie_clears_both_and_401(pool: PgPool) {
    let w = world(pool).await;
    let (_, preview_token) = w.preview(w.riya).await;
    // No admin cookie at all.
    let res = w
        .send(
            Method::POST,
            "/api/admin/preview/exit",
            Some(&cookie_header(&preview_token, None)),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let cookies = set_cookies(&res);
    assert!(cookie_line(&cookies, "xp_session").contains("Max-Age=0"));
    assert!(cookie_line(&cookies, "xp_session_admin").contains("Max-Age=0"));

    // An admin cookie belonging to a different user than the preview's owner.
    let (_, preview2) = w.preview(w.riya).await;
    let other_admin =
        w.h.studio
            .staff("Bela", "bela@xperie.nz", w.h.roles.admin)
            .await
            .unwrap();
    let bela_token = w.h.session_for(other_admin).await;
    let res = w
        .send(
            Method::POST,
            "/api/admin/preview/exit",
            Some(&cookie_header(&preview2, Some(&bela_token))),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        w.me(&bela_token).await.status(),
        StatusCode::OK,
        "someone else's session is not touched"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_requires_the_cap_and_otherwise_a_uniform_404(pool: PgPool) {
    let w = world(pool).await;
    let lead =
        w.h.studio
            .staff("Lena", "lena@xperie.nz", w.h.roles.lead)
            .await
            .unwrap();
    let artist =
        w.h.studio
            .staff("Kavya", "kavya@xperie.nz", w.h.roles.artist)
            .await
            .unwrap();
    let mut seen = Vec::new();
    for who in [lead, artist, w.riya] {
        let token = w.h.session_for(who).await;
        let res = w.start_preview(&token, w.riya).await;
        seen.push(bytes(res).await);
    }
    assert_eq!(seen[0].0, StatusCode::NOT_FOUND);
    for s in &seen {
        assert_eq!(s, &seen[0]);
    }
    assert_eq!(w.session_count().await, 4, "no preview session was created");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invalid_targets_are_all_the_same_404(pool: PgPool) {
    let w = world(pool).await;
    let deactivated =
        w.h.studio
            .staff("Old", "old@xperie.nz", w.h.roles.artist)
            .await
            .unwrap();
    w.h.studio
        .set_user_status(deactivated, UserStatus::Deactivated)
        .await
        .unwrap();
    let (invited, _) = w.h.invited_staff("New", "new@xperie.nz", w.asha).await;
    let other = w.h.db.studio("Other studio").await.unwrap();
    let alien = other
        .user(db::testing::NewUser {
            side: Side::Studio,
            display_name: "Alien",
            email: Some("alien@other.example"),
            phone: None,
            google_sub: None,
            status: UserStatus::Active,
        })
        .await
        .unwrap();
    let mut seen = Vec::new();
    for target in [
        w.asha.as_uuid(),
        deactivated.as_uuid(),
        invited.as_uuid(),
        alien.as_uuid(),
        Uuid::now_v7(),
    ] {
        let res = w
            .send(
                Method::POST,
                &format!("/api/admin/preview/{target}"),
                Some(&cookie_header(&w.asha_token, None)),
                None,
            )
            .await;
        seen.push(bytes(res).await);
    }
    let res = w
        .send(
            Method::POST,
            "/api/admin/preview/not-a-uuid",
            Some(&cookie_header(&w.asha_token, None)),
            None,
        )
        .await;
    seen.push(bytes(res).await);
    assert_eq!(seen[0].0, StatusCode::NOT_FOUND);
    for s in &seen {
        assert_eq!(s, &seen[0]);
    }
    assert_eq!(
        w.session_count().await,
        1,
        "only the admin's own session exists"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_preview_cannot_start_another_preview(pool: PgPool) {
    let w = world(pool).await;
    let (cookie, _) = w.preview(w.riya).await;
    let before = w.session_count().await;
    let res = w
        .send(
            Method::POST,
            &format!("/api/admin/preview/{}", w.asha),
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(w.session_count().await, before);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_expires_after_one_hour_and_activity_does_not_extend_it(pool: PgPool) {
    let w = world(pool).await;
    let (_, token) = w.preview(w.riya).await;
    w.h.clock.set(t0() + Duration::minutes(30));
    assert_eq!(w.me(&token).await.status(), StatusCode::OK);
    w.h.clock.set(t0() + Duration::minutes(59));
    assert_eq!(
        w.me(&token).await.status(),
        StatusCode::OK,
        "activity at 30 min must not extend"
    );
    w.h.clock.set(t0() + Duration::minutes(61));
    assert_eq!(w.me(&token).await.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_ends_when_the_admin_loses_the_preview_cap(pool: PgPool) {
    let w = world(pool).await;
    let role =
        w.h.studio
            .role(
                Side::Studio,
                "Previewer",
                Some(ProjectScope::All),
                &[Cap::PreviewAsUse, Cap::ProjectView],
            )
            .await
            .unwrap();
    let pat =
        w.h.studio
            .staff("Pat", "pat@xperie.nz", role)
            .await
            .unwrap();
    let pat_token = w.h.session_for(pat).await;
    let res = w.start_preview(&pat_token, w.riya).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let preview = cookie_value(&set_cookies(&res), "xp_session").unwrap();
    assert_eq!(w.me(&preview).await.status(), StatusCode::OK);

    w.h.studio
        .set_role_caps(role, &[Cap::ProjectView])
        .await
        .unwrap();
    assert_eq!(
        w.me(&preview).await.status(),
        StatusCode::UNAUTHORIZED,
        "the very next request"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_ends_when_the_target_or_the_admin_is_deactivated(pool: PgPool) {
    let w = world(pool).await;
    let (_, t1) = w.preview(w.riya).await;
    w.h.studio
        .set_user_status(w.riya, UserStatus::Deactivated)
        .await
        .unwrap();
    assert_eq!(
        w.me(&t1).await.status(),
        StatusCode::UNAUTHORIZED,
        "target deactivated"
    );

    let w2_target =
        w.h.studio
            .staff("Kavya", "kavya@xperie.nz", w.h.roles.artist)
            .await
            .unwrap();
    let (_, t2) = w.preview(w2_target).await;
    w.h.studio
        .set_user_status(w.asha, UserStatus::Deactivated)
        .await
        .unwrap();
    assert_eq!(
        w.me(&t2).await.status(),
        StatusCode::UNAUTHORIZED,
        "admin deactivated"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_cookie_is_httponly_and_secure_only_on_https(pool: PgPool) {
    let w = world(pool).await;
    let res = w.start_preview(&w.asha_token, w.riya).await;
    let line = cookie_line(&set_cookies(&res), "xp_session_admin").to_string();
    assert!(line.contains("HttpOnly") && line.contains("SameSite=Lax") && line.contains("Path=/"));
    assert!(!line.contains("Secure"), "http origin in tests: {line}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_cookie_is_secure_on_an_https_origin(pool: PgPool) {
    let w = world_with(pool, |c| c.app_origin = "https://portal.example".into()).await;
    let res = w.start_preview(&w.asha_token, w.riya).await;
    let cookies = set_cookies(&res);
    assert!(cookie_line(&cookies, "xp_session_admin").contains("Secure"));
    assert!(cookie_line(&cookies, "xp_session").contains("Secure"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sign_out_during_a_preview_signs_the_admin_fully_out(pool: PgPool) {
    let w = world(pool).await;
    let (cookie, preview_token) = w.preview(w.riya).await;
    let res = w
        .send(Method::POST, "/api/auth/sign-out", Some(&cookie), None)
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    assert!(cookie_line(&cookies, "xp_session").contains("Max-Age=0"));
    assert!(cookie_line(&cookies, "xp_session_admin").contains("Max-Age=0"));
    assert_eq!(
        w.me(&preview_token).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(w.me(&w.asha_token).await.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_routes_are_404_while_previewing(pool: PgPool) {
    let w = world(pool).await;
    let bela =
        w.h.studio
            .staff("Bela", "bela@xperie.nz", w.h.roles.admin)
            .await
            .unwrap();
    let (cookie, _) = w.preview(bela).await;
    let res = w
        .send(Method::GET, "/api/admin/roles", Some(&cookie), None)
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = w
        .send(Method::GET, "/api/admin/users", Some(&cookie), None)
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_preview_cannot_read_another_studios_data(pool: PgPool) {
    let w = world(pool).await;
    let other = w.h.db.studio("Other studio").await.unwrap();
    let company = other.client_company("Elsewhere").await.unwrap();
    let foreign = other.project(company, "EL-1", "Foreign").await.unwrap();
    let (cookie, _) = w.preview(w.riya).await;
    let res = w
        .send(
            Method::GET,
            &format!("/api/projects/{foreign}"),
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // P2 exists in Riya's studio but she is not on it: same answer.
    let res = w
        .send(
            Method::GET,
            &format!("/api/projects/{}", w.p2),
            Some(&cookie),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

/// The saved admin cookie lives 30 days. On a shared browser, a DIFFERENT person's ordinary
/// session must never be swapped for the Admin's by calling exit.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn exit_cannot_swap_someone_elses_ordinary_session_for_the_admins(pool: PgPool) {
    let w = world(pool).await;
    let _ = w.preview(w.riya).await; // leaves Asha's token as the saved admin cookie
    let bela =
        w.h.studio
            .staff("Bela", "bela@xperie.nz", w.h.roles.artist)
            .await
            .unwrap();
    let bela_token = w.h.session_for(bela).await;

    let res = w
        .send(
            Method::POST,
            "/api/admin/preview/exit",
            Some(&cookie_header(&bela_token, Some(&w.asha_token))),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let cookies = set_cookies(&res);
    assert!(cookie_line(&cookies, "xp_session").contains("Max-Age=0"));
    assert!(cookie_line(&cookies, "xp_session_admin").contains("Max-Age=0"));
    // Nobody's session was touched.
    assert_eq!(w.me(&bela_token).await.status(), StatusCode::OK);
    assert_eq!(w.me(&w.asha_token).await.status(), StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn exit_still_restores_the_admin_after_the_preview_expired(pool: PgPool) {
    let w = world(pool).await;
    let (_, preview_token) = w.preview(w.riya).await;
    w.h.clock.set(t0() + Duration::minutes(90));
    // The Admin's own (30-day) session is still alive; the preview is long gone.
    let res = w
        .send(
            Method::POST,
            "/api/admin/preview/exit",
            Some(&cookie_header(&preview_token, Some(&w.asha_token))),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        cookie_value(&set_cookies(&res), "xp_session").unwrap(),
        w.asha_token
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn exit_without_a_preview_leaves_an_ordinary_session_alone(pool: PgPool) {
    // QA R-1: a tab still showing an old preview banner called "exit" after the preview had
    // already ended elsewhere, and the Admin was signed out.
    let w = world(pool).await;
    let cookie = cookie_header(&w.asha_token, None);
    let res = w
        .send(Method::POST, "/api/admin/preview/exit", Some(&cookie), None)
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(set_cookies(&res).is_empty(), "no cookie is touched");
    assert_eq!(
        w.me(&w.asha_token).await.status(),
        StatusCode::OK,
        "still signed in"
    );
}

// ---- FX7 (SPEC-6): preview as a role -------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_as_a_role_reads_the_app_with_that_roles_caps_read_only(pool: PgPool) {
    let w = world(pool).await;
    let res = w
        .send(
            Method::POST,
            &format!("/api/admin/preview/role/{}", w.h.roles.artist),
            Some(&cookie_header(&w.asha_token, None)),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let token = cookie_value(&cookies, "xp_session").unwrap();
    let admin = cookie_value(&cookies, "xp_session_admin").unwrap();
    let cookie = cookie_header(&token, Some(&admin));

    let me = body_json(w.send(Method::GET, "/api/me", Some(&cookie), None).await).await;
    assert_eq!(me["preview_of"]["admin_user_id"], json!(w.asha.to_string()));
    // The world's artist role is "Artist (limited)" (`StudioFixture::limited_artist`).
    assert_eq!(me["preview_of"]["role_name"], json!("Artist (limited)"));
    assert_eq!(
        me["role_name"],
        json!("Artist (limited)"),
        "the previewed role's"
    );
    let caps = me["studio_caps"].as_array().unwrap();
    assert!(
        !caps.iter().any(|c| c == "users.manage"),
        "an Artist has no Admin powers: {caps:?}"
    );

    // Read-only like every preview.
    let res = w
        .send(
            Method::POST,
            &format!("/api/projects/{}/invitations", w.p1),
            Some(&cookie),
            Some(json!({"display_name": "Dev", "email": "dev@kestrel.com", "role_id": w.h.roles.client_reviewer})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);

    // Audited, and the Admin's own session is untouched.
    let actions = w.audit_actions().await;
    assert_eq!(actions.first().map(String::as_str), Some("preview.started"));
    let me = body_json(
        w.send(
            Method::GET,
            "/api/me",
            Some(&cookie_header(&w.asha_token, None)),
            None,
        )
        .await,
    )
    .await;
    assert!(me["preview_of"].is_null());
    assert!(
        me["studio_caps"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c == "users.manage")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_as_a_role_refuses_client_roles_and_non_admins(pool: PgPool) {
    let w = world(pool).await;
    let res = w
        .send(
            Method::POST,
            &format!("/api/admin/preview/role/{}", w.h.roles.client_lead),
            Some(&cookie_header(&w.asha_token, None)),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body_json(res).await,
        json!({"error": "preview_role_studio_only"})
    );
    // A client cannot start one at all.
    let riya = w.h.session_for(w.riya).await;
    let res = w
        .send(
            Method::POST,
            &format!("/api/admin/preview/role/{}", w.h.roles.artist),
            Some(&cookie_header(&riya, None)),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

/// XSEC-7: a role preview ends when the role becomes stronger than the previewer, and its
/// entries name the role, not the Admin.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn role_preview_ends_when_the_role_gets_stronger(pool: PgPool) {
    let w = world(pool).await;
    let s = &w.h.studio;
    let all = Some(ProjectScope::All);
    let previewer = s
        .role(
            Side::Studio,
            "Previewer",
            all,
            &[Cap::PreviewAsUse, Cap::ProjectView],
        )
        .await
        .unwrap();
    let weak = s
        .role(Side::Studio, "Weak", all, &[Cap::ProjectView])
        .await
        .unwrap();
    let pat = s.staff("Pat", "pat@xperie.nz", previewer).await.unwrap();
    let pat_token = w.h.session_for(pat).await;
    let uri = format!("/api/admin/preview/role/{weak}");
    let start = async || {
        let res = w
            .send(
                Method::POST,
                &uri,
                Some(&cookie_header(&pat_token, None)),
                None,
            )
            .await;
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
        let cookies = set_cookies(&res);
        (
            cookie_value(&cookies, "xp_session").unwrap(),
            cookie_value(&cookies, "xp_session_admin").unwrap(),
        )
    };
    let (token, admin) = start().await;
    assert_eq!(w.me(&token).await.status(), StatusCode::OK);
    let cookie = cookie_header(&token, Some(&admin));
    let res = w
        .send(Method::POST, "/api/admin/preview/exit", Some(&cookie), None)
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let about: Vec<(String, String, Option<uuid::Uuid>)> = sqlx::query_as(
        "select action, target_type, target_id from app.audit_events \
         where action in ('preview.viewed', 'preview.ended') order by id",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    let role = Some(weak.as_uuid());
    assert_eq!(
        about,
        [
            ("preview.viewed".into(), "role".into(), role),
            ("preview.ended".into(), "role".into(), role)
        ]
    );

    let (token, _) = start().await;
    s.set_role_caps(weak, &[Cap::ProjectView, Cap::AuditView])
        .await
        .unwrap();
    assert_eq!(
        w.me(&token).await.status(),
        StatusCode::UNAUTHORIZED,
        "the very next request"
    );
}
