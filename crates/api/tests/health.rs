use std::sync::Arc;

use api::{AppState, Config, build_app};
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use chrono::{TimeZone, Utc};
use domain::clock::FixedClock;
use http_body_util::BodyExt;
use providers::{CaptureEmail, FakeWhatsApp};
use sqlx::PgPool;
use tower::ServiceExt;

#[sqlx::test]
async fn health_reports_db_ok(pool: PgPool) {
    let state = AppState {
        db: pool,
        config: Arc::new(Config::test_default()),
        clock: Arc::new(FixedClock::new(
            Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap(),
        )),
        email: Arc::new(CaptureEmail::new()),
        whatsapp: Arc::new(FakeWhatsApp::new()),
        google: Arc::new(auth::google::UnconfiguredVerifier),
    };
    let app = build_app(state);

    let res = app
        .oneshot(Request::get("/api/health").body(Body::empty()).unwrap())
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body, serde_json::json!({"status": "ok", "db": "ok"}));
}
