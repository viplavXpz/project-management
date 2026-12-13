//! The helper's switch and limits on Admin > System: `GET|PUT /api/assistant/settings`, for
//! people who hold `settings.manage`; everyone else gets the uniform `404`.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::kit::{say, switch_on};
use crate::common::*;

const SETTINGS: &str = "/api/assistant/settings";

async fn get(h: &Harness, session: Option<&str>) -> (StatusCode, Value) {
    let res = h.call(Method::GET, SETTINGS, session, None).await;
    (res.status(), body_json(res).await)
}

async fn put(h: &Harness, session: &str, body: Value) -> StatusCode {
    h.call(Method::PUT, SETTINGS, Some(session), Some(body))
        .await
        .status()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_non_admin_gets_404(pool: PgPool) {
    let h = harness(pool).await;
    let ari = h
        .studio
        .staff("Ari Artist", "ari@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let ari_s = h.session_for(ari).await;
    assert_eq!(get(&h, Some(&ari_s)).await.0, StatusCode::NOT_FOUND);
    let body = json!({ "enabled": true, "daily_messages": 10, "monthly_tokens": 1000 });
    assert_eq!(put(&h, &ari_s, body).await, StatusCode::NOT_FOUND);
    assert_eq!(get(&h, None).await.0, StatusCode::UNAUTHORIZED);
    // Nothing was switched on.
    let enabled: Option<bool> =
        sqlx::query_scalar("select enabled from app.assistant_settings where studio_id = $1")
            .bind(h.studio.id.as_uuid())
            .fetch_optional(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(enabled, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn put_round_trips_and_validates(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;

    // The defaults: off, 100 a day, 20 million tokens, nothing used.
    assert_eq!(
        get(&h, Some(&s)).await,
        (
            StatusCode::OK,
            json!({ "enabled": false, "daily_messages": 100, "monthly_tokens": 20_000_000, "month_tokens_used": 0 })
        )
    );

    let ok = json!({ "enabled": true, "daily_messages": 25, "monthly_tokens": 5_000_000 });
    assert_eq!(put(&h, &s, ok).await, StatusCode::OK);
    let (code, body) = get(&h, Some(&s)).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(
        (
            body["enabled"].clone(),
            body["daily_messages"].clone(),
            body["monthly_tokens"].clone()
        ),
        (json!(true), json!(25), json!(5_000_000))
    );

    // The edges are accepted; anything beyond them is 400.
    for (daily, monthly) in [(1, 0), (1000, 1_000_000_000)] {
        let body = json!({ "enabled": false, "daily_messages": daily, "monthly_tokens": monthly });
        assert_eq!(put(&h, &s, body).await, StatusCode::OK, "{daily} {monthly}");
    }
    for (daily, monthly) in [(0, 10), (1001, 10), (-5, 10), (10, -1), (10, 1_000_000_001)] {
        let body = json!({ "enabled": true, "daily_messages": daily, "monthly_tokens": monthly });
        assert_eq!(
            put(&h, &s, body).await,
            StatusCode::BAD_REQUEST,
            "{daily} {monthly}"
        );
    }
    // A refused change left the last good values.
    let (_, body) = get(&h, Some(&s)).await;
    assert_eq!(
        (
            body["daily_messages"].clone(),
            body["monthly_tokens"].clone(),
            body["enabled"].clone()
        ),
        (json!(1000), json!(1_000_000_000), json!(false))
    );

    // The change is audited.
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'assistant.settings_changed'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert!(n >= 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn get_shows_this_months_tokens(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;
    switch_on(&h, 100, 20_000_000).await;
    h.gemini.push(say("Hello."));
    let res = h
        .call(
            Method::POST,
            "/api/assistant/chat",
            Some(&s),
            Some(super::kit::ask("hi")),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let (_, body) = get(&h, Some(&s)).await;
    assert_eq!(body["month_tokens_used"], json!(15));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_audit_entry_keeps_what_the_settings_were_before(pool: PgPool) {
    // Screen review 12: the Audit can say "from 100 to 150 messages a day".
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;
    let body = json!({ "enabled": true, "daily_messages": 150, "monthly_tokens": 5_000_000 });
    assert_eq!(put(&h, &s, body).await, StatusCode::OK);
    let data: Value = sqlx::query_scalar(
        "select data from app.audit_events where action = 'assistant.settings_changed' order by at desc, id desc limit 1",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(data["daily_messages"], 150);
    assert_eq!(
        data["before"],
        json!({ "enabled": false, "daily_messages": 100, "monthly_tokens": 20_000_000 })
    );
}
