//! DATA-9: the browser-test fixture worlds are states the product can really reach. Each world is
//! built by the same endpoints the browser tests use (`/api/test/seed`, `client-home-fixture`,
//! `review-fixture`) and `TestDb::assert_invariants_always` runs the data invariants
//! (`scripts/invariants.sql`) on it. A fixture that writes a state no real writer can reach
//! fails here; so does a real product bug, which must then be reported, not loosened away.
//!
//! `cargo test -p api --features test-endpoints --test it fixture_worlds::`

use axum::http::{Method, StatusCode};
use db::testing_client_home::{big, small};
use domain::clock::Clock;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

async fn owner_url(pool: &PgPool) -> String {
    let name: String = sqlx::query_scalar("select current_database()::text")
        .fetch_one(pool)
        .await
        .unwrap();
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("DATABASE_URL for the test cluster");
    let mut url = url::Url::parse(&base).unwrap();
    url.set_path(&name);
    url.to_string()
}

async fn post(h: &Harness, path: &str, body: Option<Value>) -> Value {
    let res = h.call(Method::POST, path, None, body.clone()).await;
    let status = res.status();
    let out = body_json(res).await;
    assert_eq!(status, StatusCode::OK, "{path} {body:?}: {out}");
    out
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_seed_world_holds_the_invariants(pool: PgPool) {
    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    post(&h, "/api/test/seed", None).await;
    h.db.assert_invariants_always().await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_client_home_worlds_hold_the_invariants(pool: PgPool) {
    let h = harness(pool).await;
    small(&h.studio, &h.db.app, h.clock.now()).await.unwrap();
    h.db.assert_invariants_always().await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_big_client_home_world_holds_the_invariants(pool: PgPool) {
    let h = harness(pool).await;
    big(&h.studio, &h.db.app, h.clock.now()).await.unwrap();
    h.db.assert_invariants_always().await;
}

/// Every step the endpoint can apply on the small world, each on a fresh seed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_client_home_steps_hold_the_invariants(pool: PgPool) {
    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    let mut failures = Vec::new();
    for step in db::testing_client_home::STEPS {
        post(&h, "/api/test/seed", None).await;
        post(
            &h,
            "/api/test/client-home-fixture",
            Some(json!({"size": "small", "state": step})),
        )
        .await;
        let v = h.db.invariant_violations().await.unwrap();
        if !v.is_empty() {
            failures.push(format!("{step}: {v:?}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Every review-fixture state, each on a fresh seed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_review_fixture_states_hold_the_invariants(pool: PgPool) {
    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    let mut failures = Vec::new();
    for state in [
        "shared",
        "drafts",
        "logged",
        "sent",
        "addressed",
        "approved",
        "extra_pending",
        "recorded",
        "model_pinned",
        "overdue",
        "final_ready",
        "final_released",
        "assigned",
    ] {
        let kind = if state == "model_pinned" {
            "model"
        } else {
            "video"
        };
        post(&h, "/api/test/seed", None).await;
        let res = h
            .call(
                Method::POST,
                "/api/test/review-fixture",
                None,
                Some(json!({"state": state, "kind": kind})),
            )
            .await;
        let status = res.status();
        let out = body_json(res).await;
        assert_eq!(status, StatusCode::OK, "{state}: {out}");
        let v = h.db.invariant_violations().await.unwrap();
        if !v.is_empty() {
            failures.push(format!("{state}: {v:?}"));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
