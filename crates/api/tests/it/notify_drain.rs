//! Plan 7 S1: the notification test endpoints (`/api/test/notify/*`) exist only in a build
//! with the `test-endpoints` feature, never in a default one. (They are not part of the
//! OpenAPI contract: `openapi_lists_all_routes` is unchanged.)
//! `cargo test -p api --test it notify_drain::` and again `--features test-endpoints`.

use crate::common::*;
use axum::http::{Method, StatusCode};
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn drain_endpoint_only_with_test_endpoints(pool: PgPool) {
    let h = harness(pool).await;
    let drain = h
        .call(
            Method::POST,
            "/api/test/notify/drain",
            None,
            Some(json!({})),
        )
        .await;
    let sent = h
        .get("/api/test/notify/sent?to=riya@kestrel.com", None)
        .await;
    if cfg!(feature = "test-endpoints") {
        // The route exists (this harness has no notifier database: the drain cannot connect).
        assert_ne!(drain.status(), StatusCode::NOT_FOUND);
        assert_eq!(sent.status(), StatusCode::OK);
        let body = body_json(sent).await;
        assert_eq!(body, json!({"emails": [], "whatsapp": []}));
    } else {
        assert_eq!(drain.status(), StatusCode::NOT_FOUND);
        assert_eq!(sent.status(), StatusCode::NOT_FOUND);
    }
}
