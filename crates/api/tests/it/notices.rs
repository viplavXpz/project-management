//! Plan 7 S5: the in-app notices API (`/api/me/notices`, `/api/notify/link/{id}`).
//!
//! `cargo test -p api --test it notices::`

use axum::http::{Method, StatusCode};
use chrono::Duration;
use db::testing::MemberStatus;
use domain::clock::Clock;
use domain::ids::{ProjectId, UserId};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

struct World {
    h: Harness,
    lead: UserId,
    artist: UserId,
    outsider: UserId,
    client: UserId,
    other_client: UserId,
    alpha: ProjectId,
    beta: ProjectId,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let artist = s
        .staff("Meera", "meera@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let outsider = s
        .staff("Ravi", "ravi@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let heron = s.client_company("Heron").await.unwrap();
    let client = s.client(kestrel, "Riya", "riya@kestrel.com").await.unwrap();
    let other_client = s.client(heron, "Hari", "hari@heron.com").await.unwrap();
    let alpha = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    let beta = s.project(heron, "HER-1", "Beta").await.unwrap();
    s.member(
        alpha,
        client,
        Some(h.roles.client_lead),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    s.member(
        beta,
        other_client,
        Some(h.roles.client_lead),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    s.assign(alpha, artist).await.unwrap();
    s.assign(beta, outsider).await.unwrap();
    World {
        h,
        lead,
        artist,
        outsider,
        client,
        other_client,
        alpha,
        beta,
    }
}

impl World {
    /// A notice for `user`, written by the schema owner (as the delivery engine writes them).
    async fn notice(
        &self,
        user: UserId,
        title: &str,
        project: Option<ProjectId>,
        target: &str,
        age_minutes: i64,
    ) -> Uuid {
        sqlx::query_scalar(
            "insert into app.notifications \
                 (studio_id, user_id, event, category, project_id, title, body, target, created_at) \
             values ($1, $2, 'review_ready', 'reviews', $3, $4, 'body', $5, $6) returning id",
        )
        .bind(self.h.studio.id.as_uuid())
        .bind(user.as_uuid())
        .bind(project.map(|p| p.as_uuid()))
        .bind(title)
        .bind(target)
        .bind(self.h.clock.now() - Duration::minutes(age_minutes))
        .fetch_one(&self.h.db.admin)
        .await
        .unwrap()
    }

    async fn call(
        &self,
        who: UserId,
        method: Method,
        uri: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let s = self.h.session_for(who).await;
        let res = self.h.call(method, uri, Some(&s), body).await;
        let status = res.status();
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap();
        let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, json)
    }

    async fn unread(&self, who: UserId) -> i64 {
        self.call(who, Method::GET, "/api/me/notices/unread", None)
            .await
            .1["count"]
            .as_i64()
            .unwrap()
    }
}

fn titles(body: &Value) -> Vec<String> {
    body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap().to_string())
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn notices_are_mine_only(pool: PgPool) {
    let w = world(pool).await;
    w.notice(w.client, "Review ready", Some(w.alpha), "/projects/x", 5)
        .await;
    w.notice(w.client, "Older one", Some(w.alpha), "/projects/x", 50)
        .await;
    w.notice(w.other_client, "Not yours", Some(w.beta), "/projects/y", 5)
        .await;

    let (status, body) = w.call(w.client, Method::GET, "/api/me/notices", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(titles(&body), vec!["Review ready", "Older one"]);
    assert!(body["next"].is_null());
    assert_eq!(body["items"][0]["read"], false);
    assert_eq!(body["items"][0]["event"], "review_ready");
    assert_eq!(body["items"][0]["category"], "reviews");
    assert_eq!(w.unread(w.client).await, 2);
    assert_eq!(w.unread(w.other_client).await, 1);
    assert_eq!(w.unread(w.lead).await, 0);

    // Paging: one at a time, then the category filter.
    let (_, first) = w
        .call(w.client, Method::GET, "/api/me/notices?limit=1", None)
        .await;
    assert_eq!(titles(&first), vec!["Review ready"]);
    let next = first["next"].as_str().unwrap();
    let (_, second) = w
        .call(
            w.client,
            Method::GET,
            &format!("/api/me/notices?limit=1&before={next}"),
            None,
        )
        .await;
    assert_eq!(titles(&second), vec!["Older one"]);
    assert!(second["next"].is_null());
    let (_, none) = w
        .call(
            w.client,
            Method::GET,
            "/api/me/notices?category=rounds",
            None,
        )
        .await;
    assert!(titles(&none).is_empty());
    let (status, _) = w
        .call(
            w.client,
            Method::GET,
            "/api/me/notices?category=nonsense",
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Signed out: refused.
    let res = w.h.call(Method::GET, "/api/me/notices", None, None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn mark_read_one_and_all(pool: PgPool) {
    let w = world(pool).await;
    let a = w.notice(w.client, "A", Some(w.alpha), "/", 3).await;
    w.notice(w.client, "B", Some(w.alpha), "/", 2).await;
    w.notice(w.client, "C", Some(w.alpha), "/", 1).await;
    let theirs = w
        .notice(w.other_client, "Theirs", Some(w.beta), "/", 1)
        .await;

    let (status, _) = w
        .call(
            w.client,
            Method::POST,
            "/api/me/notices/read",
            Some(json!({"ids": [a]})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(w.unread(w.client).await, 2);

    // Someone else's id changes nothing.
    w.call(
        w.client,
        Method::POST,
        "/api/me/notices/read",
        Some(json!({"ids": [theirs]})),
    )
    .await;
    assert_eq!(w.unread(w.other_client).await, 1);

    // An empty or unrecognised body marks nothing (FUZZ-5)...
    for body in [json!({}), json!({"idz": []}), json!({"all": false})] {
        let (status, _) = w
            .call(w.client, Method::POST, "/api/me/notices/read", Some(body))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    assert_eq!(w.unread(w.client).await, 2);
    // ...`all: true` marks all of mine, and only mine.
    let (status, _) = w
        .call(
            w.client,
            Method::POST,
            "/api/me/notices/read",
            Some(json!({"all": true})),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(w.unread(w.client).await, 0);
    assert_eq!(w.unread(w.other_client).await, 1);
    let (_, body) = w.call(w.client, Method::GET, "/api/me/notices", None).await;
    assert!(
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["read"] == true)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_mark_read(pool: PgPool) {
    let w = world(pool).await;
    let n = w
        .notice(w.client, "A", Some(w.alpha), "/projects/x", 3)
        .await;
    let admin = w.h.admin_user().await;
    let admin_token = w.h.session_for(admin).await;
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.client),
            Some(&admin_token),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let token = cookie_value(&cookies, "xp_session").unwrap();
    let admin_cookie = cookie_value(&cookies, "xp_session_admin").unwrap();
    let cookie = format!("xp_session={token}; xp_session_admin={admin_cookie}");
    let send = |method: Method, uri: String, body: Option<Value>| {
        let h = &w.h;
        let cookie = cookie.clone();
        async move {
            let mut req = axum::http::Request::builder()
                .method(method)
                .uri(uri)
                .header(axum::http::header::COOKIE, cookie);
            let body = match body {
                Some(b) => {
                    req = req.header(axum::http::header::CONTENT_TYPE, "application/json");
                    axum::body::Body::from(b.to_string())
                }
                None => axum::body::Body::empty(),
            };
            h.send(req.body(body).unwrap()).await
        }
    };

    let res = send(
        Method::POST,
        "/api/me/notices/read".into(),
        Some(json!({"all": true})),
    )
    .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(res).await, json!({"error": "preview_read_only"}));

    // Reading and following a link work, but mark nothing read.
    let res = send(Method::GET, "/api/me/notices".into(), None).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = send(Method::GET, format!("/api/notify/link/{n}"), None).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(w.unread(w.client).await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn link_needs_access_and_marks_read(pool: PgPool) {
    let w = world(pool).await;
    let target = format!("/projects/{}", w.alpha);
    let n = w
        .notice(w.client, "Review ready", Some(w.alpha), &target, 3)
        .await;
    let uri = format!("/api/notify/link/{n}");

    // S-6: a studio person who can see the project does not learn where a client's notice
    // leads (another side); a studio colleague's notice opens for them (same side), unread.
    let (status, _) = w.call(w.artist, Method::GET, &uri, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let leads = w
        .notice(w.lead, "Feedback arrived", Some(w.alpha), &target, 2)
        .await;
    let (status, body) = w
        .call(
            w.artist,
            Method::GET,
            &format!("/api/notify/link/{leads}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["href"], json!(target));
    assert_eq!(w.unread(w.lead).await, 1);
    assert_eq!(w.unread(w.client).await, 1);

    // A studio person with no part in the project, and a client of another project: 404.
    let (status, outsider) = w.call(w.outsider, Method::GET, &uri, None).await;
    let (status2, other) = w.call(w.other_client, Method::GET, &uri, None).await;
    assert_eq!(
        (status, status2),
        (StatusCode::NOT_FOUND, StatusCode::NOT_FOUND)
    );
    assert_eq!(outsider, json!({"error": "not_found"}));
    assert_eq!(other, outsider);
    // An id that is not a notice gives the identical answer.
    let (status, unknown) = w
        .call(
            w.other_client,
            Method::GET,
            &format!("/api/notify/link/{}", Uuid::now_v7()),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(unknown, other);
    assert_eq!(w.unread(w.client).await, 1);

    // The recipient: the link, and the notice is read.
    let (status, body) = w.call(w.client, Method::GET, &uri, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["href"], json!(target));
    assert_eq!(w.unread(w.client).await, 0);

    // A personal notice (no project) opens for its recipient only.
    let mine = w
        .notice(w.lead, "Test message", None, "/notifications", 1)
        .await;
    let (status, body) = w
        .call(
            w.lead,
            Method::GET,
            &format!("/api/notify/link/{mine}"),
            None,
        )
        .await;
    assert_eq!(
        (status, body["href"].clone()),
        (StatusCode::OK, json!("/notifications"))
    );
    let (status, _) = w
        .call(
            w.artist,
            Method::GET,
            &format!("/api/notify/link/{mine}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Signed out: the sign-in flow handles it; the API says so.
    let res = w.h.call(Method::GET, &uri, None, None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn link_never_leads_off_the_portal(pool: PgPool) {
    // S-7: "/\host" is another site to a browser.
    let w = world(pool).await;
    let n = w
        .notice(w.client, "Odd", None, "/\\evil.example/x", 1)
        .await;
    let (status, _) = w
        .call(
            w.client,
            Method::GET,
            &format!("/api/notify/link/{n}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
