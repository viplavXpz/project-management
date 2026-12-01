//! S3: the admin notification page (`settings.manage` or `users.manage`).

use axum::http::{Method, StatusCode};
use chrono::Duration;
use domain::capability::Cap;
use domain::ids::UserId;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

struct World {
    h: Harness,
    admin_s: String,
    lead_s: String,
    settings_s: String,
    users_s: String,
    client: UserId,
}

async fn world(pool: PgPool) -> World {
    let h = harness_with(pool, |c| {
        c.notify_email_on = true;
        c.whatsapp_daily_unique_limit = 250;
        c.whatsapp_approved_templates = vec!["xp_review_ready".into()];
    })
    .await;
    let admin = h.admin_user().await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let settings_role = h
        .studio
        .role(
            Side::Studio,
            "Settings only",
            Some(ProjectScope::All),
            &[Cap::SettingsManage],
        )
        .await
        .unwrap();
    let users_role = h
        .studio
        .role(
            Side::Studio,
            "Users only",
            Some(ProjectScope::All),
            &[Cap::UsersManage],
        )
        .await
        .unwrap();
    let settings = h
        .studio
        .staff("Sam", "sam@xperie.nz", settings_role)
        .await
        .unwrap();
    let users = h
        .studio
        .staff("Uma", "uma@xperie.nz", users_role)
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let client = h
        .studio
        .client(company, "Riya Rao", "riya@kestrel.com")
        .await
        .unwrap();
    World {
        admin_s: h.session_for(admin).await,
        lead_s: h.session_for(lead).await,
        settings_s: h.session_for(settings).await,
        users_s: h.session_for(users).await,
        client,
        h,
    }
}

impl World {
    async fn get(&self, s: &str) -> (StatusCode, Value) {
        let res = self
            .h
            .call(Method::GET, "/api/admin/notify", Some(s), None)
            .await;
        let status = res.status();
        (status, body_json(res).await)
    }

    async fn resume(&self, s: &str) -> StatusCode {
        self.h
            .call(
                Method::POST,
                "/api/admin/notify/email/resume",
                Some(s),
                None,
            )
            .await
            .status()
    }

    /// `n` email sends in the last days, `bounced` of them bounced.
    async fn history(&self, n: i64, bounced: i64) {
        sqlx::query(
            "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, \
                send_after, sent_at, final_at, last_error) \
             select $1, 'review_ready', $2, 'email', 'hist:' || g, \
                    case when g <= $4 then 'failed' else 'sent' end, $3, $3, $3, \
                    case when g <= $4 then 'bounce' end \
             from generate_series(1, $5::int) g",
        )
        .bind(self.h.studio.id.as_uuid())
        .bind(self.client.as_uuid())
        .bind(t0() - Duration::days(2))
        .bind(bounced)
        .bind(n)
        .execute(&self.h.db.admin)
        .await
        .unwrap();
    }

    async fn pause(&self) {
        sqlx::query(
            "insert into app.notify_channel_state (studio_id, channel, paused_at, paused_reason) \
             values ($1, 'email', $2, '10 of 200 emails bounced in 30 days (5.0%)')",
        )
        .bind(self.h.studio.id.as_uuid())
        .bind(t0() - Duration::hours(1))
        .execute(&self.h.db.admin)
        .await
        .unwrap();
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_notify_needs_capability(pool: PgPool) {
    let w = world(pool).await;
    for s in [&w.admin_s, &w.settings_s, &w.users_s] {
        assert_eq!(w.get(s).await.0, StatusCode::OK);
    }
    // Leads, and everyone not signed in, are told nothing.
    assert_eq!(w.get(&w.lead_s).await.0, StatusCode::NOT_FOUND);
    assert_eq!(w.get("nope").await.0, StatusCode::UNAUTHORIZED);
    let client_s = w.h.session_for(w.client).await;
    assert_eq!(w.get(&client_s).await.0, StatusCode::NOT_FOUND);

    let (_, v) = w.get(&w.admin_s).await;
    assert_eq!(v["email"]["live"], true);
    assert_eq!(v["email"]["paused"], Value::Null);
    assert_eq!(v["email"]["sends_30d"], 0);
    assert_eq!(v["whatsapp"]["live"], false);
    assert_eq!(v["whatsapp"]["limit"], 250);
    assert_eq!(v["whatsapp"]["templates_approved"], 1);
    assert_eq!(v["whatsapp"]["templates_total"], 17);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn overview_reports_rates_pause_and_failures(pool: PgPool) {
    let w = world(pool).await;
    w.history(200, 10).await;
    w.pause().await;
    sqlx::query(
        "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, \
            send_after, final_at, last_error) \
         values ($1, 'plan_sent', $2, 'whatsapp', 'wa:1', 'failed', $3, $3, '131049')",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(w.client.as_uuid())
    .bind(t0() - Duration::days(1))
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, \
            send_after, sent_at, final_at) \
         values ($1, 'plan_sent', $2, 'whatsapp', 'wa:2', 'sent', $3, $3, $3)",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(w.client.as_uuid())
    .bind(t0() - Duration::hours(2))
    .execute(&w.h.db.admin)
    .await
    .unwrap();

    let (status, v) = w.get(&w.admin_s).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["email"]["sends_30d"], 200);
    assert_eq!(v["email"]["bounces_30d"], 10);
    assert!((v["email"]["bounce_rate"].as_f64().unwrap() - 0.05).abs() < 1e-9);
    assert_eq!(
        v["email"]["paused"]["reason"],
        "10 of 200 emails bounced in 30 days (5.0%)"
    );
    assert_eq!(v["whatsapp"]["unique_24h"], 1);
    let failed = v["failed_7d"].as_array().unwrap();
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert_eq!(failed[0]["event"], "review_ready");
    assert_eq!(failed[0]["count"], 10);
    assert_eq!(failed[1]["channel"], "whatsapp");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_list_needs_users_manage(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "insert into app.notify_profiles (user_id, studio_id, email_suppressed_at, \
            email_suppressed_reason, email_suppressed_address, whatsapp_opted_out_at, whatsapp_opt_out_source) \
         values ($1, $2, $3, 'bounce', 'riya@kestrel.com', $3, 'whatsapp_reply')",
    )
    .bind(w.client.as_uuid())
    .bind(w.h.studio.id.as_uuid())
    .bind(t0() - Duration::days(1))
    .execute(&w.h.db.admin)
    .await
    .unwrap();

    // settings.manage alone: the page, but no list of people.
    let (_, v) = w.get(&w.settings_s).await;
    assert_eq!(v["people"], Value::Null);
    let (_, v) = w.get(&w.users_s).await;
    let people = v["people"].as_array().unwrap();
    assert_eq!(people.len(), 1);
    assert_eq!(people[0]["name"], "Riya Rao");
    assert_eq!(people[0]["email_suppressed"]["reason"], "bounce");
    assert_eq!(people[0]["email_suppressed"]["address"], "riya@kestrel.com");
    assert_eq!(people[0]["whatsapp_opted_out"], true);
    assert_eq!(people[0]["whatsapp_unreachable"], false);
    let (_, v) = w.get(&w.admin_s).await;
    assert_eq!(v["people"].as_array().unwrap().len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resume_is_audited(pool: PgPool) {
    let w = world(pool).await;
    w.pause().await;
    // Only settings.manage resumes.
    assert_eq!(w.resume(&w.users_s).await, StatusCode::NOT_FOUND);
    assert_eq!(w.resume(&w.lead_s).await, StatusCode::NOT_FOUND);
    assert!(w.get(&w.admin_s).await.1["email"]["paused"]["reason"].is_string());

    assert_eq!(w.resume(&w.settings_s).await, StatusCode::NO_CONTENT);
    let (_, v) = w.get(&w.admin_s).await;
    assert_eq!(v["email"]["paused"], Value::Null);
    let state: (Option<chrono::DateTime<chrono::Utc>>, Option<uuid::Uuid>) = sqlx::query_as(
        "select resumed_at, resumed_by from app.notify_channel_state where channel = 'email'",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(state.0, Some(t0()));
    assert!(state.1.is_some());
    let audits: Vec<(Value, Option<uuid::Uuid>)> = sqlx::query_as(
        "select data, actor_user_id from app.audit_events where action = 'notify.email_resumed'",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(audits.len(), 1);
    assert_eq!(audits[0].0["channel"], "email");
    assert_eq!(audits[0].1, state.1);

    // Resuming what is not paused changes and audits nothing.
    assert_eq!(w.resume(&w.admin_s).await, StatusCode::NO_CONTENT);
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'notify.email_resumed'",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn overview_shows_the_queue_and_recent_alerts(pool: PgPool) {
    // P-9: what waits to go, and what Admins were told lately.
    let w = world(pool).await;
    sqlx::query(
        "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, \
            send_after, payload) \
         select $1, 'review_ready', $2, 'email', 'q:' || g, \
                case when g <= 2 then 'held' else 'queued' end, $3, '{}'::jsonb \
         from generate_series(1, 5) g",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(w.client.as_uuid())
    .bind(t0())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    for (key, title) in [("a", "Backup failed"), ("b", "Disk nearly full")] {
        sqlx::query("select app.notify_raise_alert($1, 'disk_full', $2, $3, 'Details here', $4)")
            .bind(w.h.studio.id.as_uuid())
            .bind(key)
            .bind(title)
            .bind(t0())
            .execute(&w.h.db.admin)
            .await
            .unwrap();
    }
    let (status, v) = w.get(&w.settings_s).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["queue"], json!({"held": 2, "queued": 3}));
    let alerts = v["recent_alerts"].as_array().unwrap();
    assert_eq!(alerts.len(), 2, "{v}");
    assert!(alerts.iter().any(|a| a["title"] == "Backup failed"));
    assert_eq!(alerts[0]["detail"], "Details here");
    assert!(alerts[0]["at"].is_string());
}
