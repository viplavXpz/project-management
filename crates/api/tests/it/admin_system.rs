//! Plan 8 H7: the Admin System page (`settings.manage`): what the watchdog saw, the disks, the
//! backups and the archive, the latest alerts, and "Send a test alert".

use axum::http::{Method, StatusCode};
use chrono::Duration;
use domain::capability::Cap;
use domain::clock::Clock;
use domain::principal::{ProjectScope, Side};
use serde_json::Value;
use sqlx::PgPool;

use crate::common::*;

struct World {
    h: Harness,
    admin_s: String,
    lead_s: String,
    settings_s: String,
    client_s: String,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let role = h
        .studio
        .role(
            Side::Studio,
            "Settings only",
            Some(ProjectScope::All),
            &[Cap::SettingsManage],
        )
        .await
        .unwrap();
    let settings = h.studio.staff("Sam", "sam@xperie.nz", role).await.unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let client = h
        .studio
        .client(company, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    World {
        admin_s: h.session_for(admin).await,
        lead_s: h.session_for(lead).await,
        settings_s: h.session_for(settings).await,
        client_s: h.session_for(client).await,
        h,
    }
}

impl World {
    async fn get(&self, s: &str) -> (StatusCode, Value) {
        let res = self
            .h
            .call(Method::GET, "/api/admin/system", Some(s), None)
            .await;
        let status = res.status();
        (status, body_json(res).await)
    }

    async fn test_alert(&self, s: &str) -> StatusCode {
        self.h
            .call(Method::POST, "/api/admin/system/test-alert", Some(s), None)
            .await
            .status()
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn system_page_needs_settings_manage(pool: PgPool) {
    let w = world(pool).await;
    for s in [&w.admin_s, &w.settings_s] {
        assert_eq!(w.get(s).await.0, StatusCode::OK);
        assert_eq!(w.test_alert(s).await, StatusCode::NO_CONTENT);
    }
    // The Lead, a client and a signed-out visitor get the uniform not-found.
    for s in [&w.lead_s, &w.client_s] {
        assert_eq!(w.get(s).await.0, StatusCode::NOT_FOUND);
        assert_eq!(w.test_alert(s).await, StatusCode::NOT_FOUND);
    }
    let anon = w.h.call(Method::GET, "/api/admin/system", None, None).await;
    assert_eq!(anon.status(), StatusCode::UNAUTHORIZED);
}

/// Round 2 (5.11): the page says whether Meta's WhatsApp webhook can work (its app secret set)
/// and when the latest reply arrived through it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn system_page_shows_the_whatsapp_webhook_line(pool: PgPool) {
    let w = world(pool).await;
    let (status, v) = w.get(&w.admin_s).await;
    assert_eq!(status, StatusCode::OK);
    let line = &v["whatsapp_webhook"];
    // The test server sends WhatsApp through the fake, with no app secret, and has had no reply.
    assert_eq!(line["live"], false, "{v}");
    assert_eq!(line["secret_set"], false, "{v}");
    assert!(line["last_received"].is_null(), "{v}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn system_page_shows_what_the_watchdog_saw(pool: PgPool) {
    let w = world(pool).await;
    let now = w.h.clock.now();
    // Before the watchdog ever ran: nothing, and it is not alive.
    let (_, empty) = w.get(&w.admin_s).await;
    assert_eq!(empty["watchdog"]["alive"], false);
    assert_eq!(empty["checks"].as_array().unwrap().len(), 0);
    assert_eq!(empty["test_alerts_left"], 3);

    for (kind, ok, detail, at) in [
        ("watchdog", true, "running", now - Duration::minutes(1)),
        (
            "site",
            false,
            "down since 08:55 UTC: the API does not answer",
            now,
        ),
        ("disk", true, "docker: 40.0 GiB free", now),
    ] {
        sqlx::query_scalar::<_, ()>("select app.ops_check_report($1, $2, $3, $4)")
            .bind(kind)
            .bind(ok)
            .bind(detail)
            .bind(at)
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    }
    sqlx::query(
        "insert into app.ops_samples (name, free_bytes, total_bytes) values ('docker', 40, 160)",
    )
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    sqlx::query_scalar::<_, uuid::Uuid>(
        "select app.ops_record_backup('dump', true, 5000, 'x.dump')",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    sqlx::query_scalar::<_, bool>(
        "select app.notify_raise_alert(null, 'site_down', 'k', 'The site is down', 'The API does not answer.', $1)",
    )
    .bind(now)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();

    let (status, v) = w.get(&w.admin_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(v["watchdog"]["alive"], true);
    let site = v["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["kind"] == "site")
        .unwrap();
    assert_eq!(site["ok"], false);
    assert_eq!(
        site["detail"],
        "down since 08:55 UTC: the API does not answer"
    );
    assert_eq!(v["disks"][0]["name"], "docker");
    assert_eq!(v["disks"][0]["free_percent"], 25.0);
    let dump = v["backups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["kind"] == "dump")
        .unwrap();
    assert_eq!(dump["last_ok"], true);
    assert_eq!(dump["last_bytes"], 5000);
    assert_eq!(v["archive"]["enabled"], false);
    assert_eq!(v["recent_alerts"][0]["title"], "The site is down");
    // A watchdog that has not checked in for ten minutes is not alive.
    w.h.clock.set(w.h.clock.now() + Duration::minutes(10));
    assert_eq!(w.get(&w.admin_s).await.1["watchdog"]["alive"], false);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn test_alert_raises_through_plan_7_audited_three_per_hour(pool: PgPool) {
    let w = world(pool).await;
    for left in [2, 1, 0] {
        assert_eq!(w.test_alert(&w.admin_s).await, StatusCode::NO_CONTENT);
        assert_eq!(w.get(&w.admin_s).await.1["test_alerts_left"], left);
    }
    assert_eq!(
        w.test_alert(&w.admin_s).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    // The limit is per person.
    assert_eq!(w.test_alert(&w.settings_s).await, StatusCode::NO_CONTENT);
    // Three alerts for the Admin and one for Sam: one outbox row each, kind ops_test, no names.
    let rows: Vec<(String, String)> = sqlx::query_as(
        "select action, data ->> 'detail' from app.notify_outbox where source = 'alert'",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(rows.len(), 4);
    assert!(
        rows.iter()
            .all(|(k, d)| k == "ops_test" && !d.contains("Asha"))
    );
    let audited: i64 =
        sqlx::query_scalar("select count(*) from app.audit_events where action = 'ops.test_alert'")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(audited, 4);
    // An hour later the Admin may send again.
    w.h.clock.set(w.h.clock.now() + Duration::minutes(61));
    assert_eq!(w.test_alert(&w.admin_s).await, StatusCode::NO_CONTENT);
}
