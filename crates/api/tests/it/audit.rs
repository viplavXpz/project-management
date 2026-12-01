//! Plan 8 H2: `GET /api/admin/audit`, the Admin audit viewer.

use crate::common::*;
use axum::http::StatusCode;
use db::testing::MemberStatus;
use domain::ids::UserId;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

struct World {
    h: Harness,
    admin: String,
    asha: UserId,
    project: Uuid,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let admin = h.session_for(asha).await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let project = h
        .studio
        .project(company, "KES-001", "Launch film")
        .await
        .unwrap();
    World {
        h,
        admin,
        asha,
        project: project.as_uuid(),
    }
}

impl World {
    async fn get(&self, uri: &str, session: &str) -> (StatusCode, Value) {
        let res = self
            .h
            .get(uri, Some(&format!("xp_session={session}")))
            .await;
        let status = res.status();
        (status, body_json(res).await)
    }

    async fn add(&self, action: &str, target_type: &str, data: Value, minutes: i64) {
        sqlx::query(
            "insert into app.audit_events \
             (studio_id, actor_user_id, action, target_type, target_id, data, at) \
             values ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(self.h.studio.id.as_uuid())
        .bind(self.asha.as_uuid())
        .bind(action)
        .bind(target_type)
        .bind(if target_type == "project" {
            Some(self.project)
        } else {
            None
        })
        .bind(data)
        .bind(t0() - chrono::Duration::minutes(minutes))
        .execute(&self.h.db.admin)
        .await
        .unwrap();
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn audit_is_admin_only(pool: PgPool) {
    let w = world(pool).await;
    w.add("calendar.updated", "studio", json!({}), 1).await;
    let (status, body) = w.get("/api/admin/audit", &w.admin).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["rows"].as_array().unwrap().len(), 1);

    // A Lead, an artist and a client get the plain not found (no `audit.view`).
    let lead =
        w.h.studio
            .staff("Lena", "lena@xperie.nz", w.h.roles.lead)
            .await
            .unwrap();
    let artist =
        w.h.studio
            .staff("Arun", "arun@xperie.nz", w.h.roles.artist)
            .await
            .unwrap();
    let company = w.h.studio.client_company("Orchid").await.unwrap();
    let riya =
        w.h.studio
            .client(company, "Riya", "riya@orchid.com")
            .await
            .unwrap();
    let project =
        w.h.studio
            .project(company, "ORC-1", "Teaser")
            .await
            .unwrap();
    w.h.studio
        .member(
            project,
            riya,
            Some(w.h.roles.client_lead),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    let mut seen = Vec::new();
    for user in [lead, artist, riya] {
        let session = w.h.session_for(user).await;
        let (status, body) = w.get("/api/admin/audit", &session).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        seen.push(body);
    }
    assert!(
        seen.windows(2).all(|p| p[0] == p[1]),
        "identical 404 bodies"
    );

    // Signed out is not a 404.
    let res = w.h.get("/api/admin/audit", None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // An Admin previewing a Lead sees what the Lead sees: not found.
    let res =
        w.h.call(
            axum::http::Method::POST,
            &format!("/api/admin/preview/{lead}"),
            Some(&w.admin),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let token = cookie_value(&cookies, "xp_session").unwrap();
    let admin_cookie = cookie_value(&cookies, "xp_session_admin").unwrap();
    let res =
        w.h.get(
            "/api/admin/audit",
            Some(&format!(
                "xp_session={token}; xp_session_admin={admin_cookie}"
            )),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bad_range(pool: PgPool) {
    let w = world(pool).await;
    for q in [
        "from=2026-11-10&to=2026-11-01",
        "from=2025-01-01&to=2026-11-30",
        "from=yesterday",
    ] {
        let (status, body) = w.get(&format!("/api/admin/audit?{q}"), &w.admin).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{q}: {body}");
        assert_eq!(body["error"], "bad_audit_range", "{q}");
    }
    let (status, body) = w.get("/api/admin/audit?group=nonsense", &w.admin).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "invalid_filter");
    let (status, body) = w.get("/api/admin/audit?actor=not-a-uuid", &w.admin).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "invalid_filter");
    // QA-4: a `recorded` that is neither on nor off is refused, not silently dropped.
    for q in ["recorded=maybe", "recorded=2", "recorded=yes"] {
        let (status, body) = w.get(&format!("/api/admin/audit?{q}"), &w.admin).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{q}: {body}");
        assert_eq!(body["error"], "invalid_filter", "{q}");
    }
    for q in [
        "recorded=1",
        "recorded=true",
        "recorded=0",
        "recorded=false",
        "recorded=",
    ] {
        let (status, _) = w.get(&format!("/api/admin/audit?{q}"), &w.admin).await;
        assert_eq!(status, StatusCode::OK, "{q}");
    }
    // Exactly a year is fine.
    let (status, _) = w
        .get("/api/admin/audit?from=2025-12-01&to=2026-11-30", &w.admin)
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn on_behalf_fields_present(pool: PgPool) {
    let w = world(pool).await;
    let record = Uuid::now_v7();
    w.add(
        "plan.confirmed",
        "project",
        json!({ "on_behalf": { "id": record, "via": "call", "agreed_on": "2026-11-18",
                               "note": "Priya agreed on a call" } }),
        2,
    )
    .await;
    w.add("plan.sent", "project", json!({}), 3).await;

    let (status, body) = w
        .get("/api/admin/audit?recorded=1&group=plans", &w.admin)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = body["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    let r = &rows[0];
    assert_eq!(r["action"], "plan.confirmed");
    assert_eq!(r["group"], "plans");
    assert_eq!(r["actor"]["name"], "Asha");
    assert_eq!(r["project"]["code"], "KES-001");
    assert_eq!(r["on_behalf"]["record_id"], json!(record));
    assert_eq!(r["on_behalf"]["via"], "call");
    assert_eq!(r["on_behalf"]["agreed_on"], "2026-11-18");
    assert_eq!(r["on_behalf"]["note"], "Priya agreed on a call");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn source_filter_schedule(pool: PgPool) {
    let w = world(pool).await;
    w.add(
        "milestone.updated",
        "milestone",
        json!({ "source": "schedule" }),
        1,
    )
    .await;
    w.add(
        "milestone.updated",
        "milestone",
        json!({ "source": "my_work" }),
        2,
    )
    .await;
    w.add("milestone.updated", "milestone", json!({}), 3).await;
    let (_, body) = w.get("/api/admin/audit?source=schedule", &w.admin).await;
    assert_eq!(body["rows"].as_array().unwrap().len(), 1);
    assert_eq!(body["rows"][0]["data"]["source"], "schedule");
    let (_, body) = w.get("/api/admin/audit", &w.admin).await;
    assert_eq!(body["rows"].as_array().unwrap().len(), 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pagination_is_stable(pool: PgPool) {
    let w = world(pool).await;
    for i in 0..60 {
        w.add("calendar.updated", "studio", json!({ "i": i }), i)
            .await;
    }
    let (_, first) = w.get("/api/admin/audit", &w.admin).await;
    assert_eq!(first["rows"].as_array().unwrap().len(), 50);
    let next = first["next"].as_str().expect("a next cursor").to_owned();
    // A newer row arrives between the two loads.
    w.add("calendar.updated", "studio", json!({ "i": 100 }), -5)
        .await;
    let (status, second) = w
        .get(&format!("/api/admin/audit?before={next}"), &w.admin)
        .await;
    assert_eq!(status, StatusCode::OK, "{second}");
    assert_eq!(second["rows"].as_array().unwrap().len(), 10);
    assert!(second["next"].is_null());
    let ids: Vec<i64> = first["rows"]
        .as_array()
        .unwrap()
        .iter()
        .chain(second["rows"].as_array().unwrap())
        .map(|r| r["id"].as_i64().unwrap())
        .collect();
    let mut dedup = ids.clone();
    dedup.sort_unstable();
    dedup.dedup();
    assert_eq!(dedup.len(), 60);

    let (status, body) = w.get("/api/admin/audit?before=garbage", &w.admin).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
}
