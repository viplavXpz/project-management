//! Sales CRM Wave 0 Task 4: the API shell (contract C5).

use axum::http::{Method, StatusCode};
use db::sales::testing as fx;
use serde_json::json;
use sqlx::PgPool;

use crate::common::*;

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn wrap_up_stub_answers_501_for_a_rep_and_404_for_an_artist(pool: PgPool) {
    let h = harness(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let w = fx::world_in(&h.studio, &mut c, h.roles).await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anita Rao", "UNKNOWN", Some("+919876501234"))
        .await
        .unwrap();
    drop(c);
    let uri = format!("/api/sales/people/{p}/wrap-up");
    let body = json!({ "source": "phone", "connected": false });
    let rep = h.session_for(w.rep_a).await;
    let res = h
        .call(Method::POST, &uri, Some(&rep), Some(body.clone()))
        .await;
    assert_eq!(res.status(), StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body_json(res).await, json!({ "error": "not_implemented" }));
    for who in [w.artist, w.rep_b] {
        let s = h.session_for(who).await;
        let res = h
            .call(Method::POST, &uri, Some(&s), Some(body.clone()))
            .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{who}");
    }
    let res = h.call(Method::POST, &uri, None, Some(body)).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fixture_makes_a_world(pool: PgPool) {
    let name: String = sqlx::query_scalar("select current_database()::text")
        .fetch_one(&pool)
        .await
        .unwrap();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("DATABASE_URL for the test cluster");
    let mut url = url::Url::parse(&base).unwrap();
    url.set_path(&name);
    let url = url.to_string();
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    let res = h
        .call(Method::POST, "/api/dev/sales/fixture", None, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let w = body_json(res).await;
    for who in ["lead", "rep_a", "rep_b"] {
        assert!(w[who]["id"].is_string(), "{who}");
        assert!(w[who]["email"].as_str().unwrap().ends_with("@xperie.nz"));
    }
    assert_eq!(w["companies"].as_array().unwrap().len(), 6);
    let people = w["people"].as_array().unwrap();
    assert_eq!(people.len(), 20);
    assert!(
        people
            .iter()
            .all(|p| p["phone"].as_str().unwrap().starts_with("+91"))
    );
    let mains: i64 =
        sqlx::query_scalar("select count(*) from app.sales_phones where is_main and valid")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(mains, 20);
    let lists: i64 = sqlx::query_scalar("select count(*) from app.sales_lists")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(lists, 2);
    // The reps sign in and see their own: rep A owns 8 people (two companies of four).
    let rep_a = domain::ids::UserId(w["rep_a"]["id"].as_str().unwrap().parse().unwrap());
    let seen: i64 = db::tx::with_user(&h.db.app, rep_a, async |c| {
        sqlx::query_scalar("select count(*) from app.sales_people")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(seen, 8);
}

/// The sales system context (sees the whole studio) is for jobs and provider callbacks only:
/// request handlers of the person-facing modules never open it.
#[test]
fn request_handlers_never_use_the_system_context() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/routes/sales");
    for module in [
        "people", "settings", "day", "inbox", "google", "imports", "lead", "mod",
    ] {
        let path = dir.join(format!("{module}.rs"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            !text.contains("with_system") && !text.contains("set_local_system"),
            "{}: use a narrow definer function instead of the system context",
            path.display()
        );
    }
}
