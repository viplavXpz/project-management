//! Task 14: `POST /api/test/media-fixture` (the `test-endpoints` feature) turns a committed
//! rendition fixture into a `ready` file whose manifest is what the players will get.
//!
//! `cargo test -p api --features test-endpoints --test it media_fixture::`

use axum::http::{Method, StatusCode};
use db::testing::NewVersion;
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

/// The test database's owner URL: the test endpoints refuse to run without one.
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

fn fixture_manifest(name: &str) -> Value {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/tests/fixtures/media/renditions")
        .join(name)
        .join("manifest.json");
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn media_fixture_makes_ready_files_the_manifest_plays(pool: PgPool) {
    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let company = s.client_company("Kestrel Films").await.unwrap();
    let project = s.project(company, "KES-1", "Spring launch").await.unwrap();
    let day = |d: u32| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
    let ms = s
        .milestone(
            project,
            1,
            "First look",
            MilestoneKind::Review,
            day(1),
            day(10),
        )
        .await
        .unwrap();
    let version = s.version(NewVersion::internal(ms, 1, lead)).await.unwrap();
    let lead_s = h.session_for(lead).await;

    let mut files = Vec::new();
    for fixture in ["video", "image", "image_alpha", "model"] {
        let res = h
            .call(
                Method::POST,
                "/api/test/media-fixture",
                None,
                Some(json!({"project_id": project, "version_id": version, "fixture": fixture})),
            )
            .await;
        assert_eq!(res.status(), StatusCode::OK, "{fixture}");
        let body = body_json(res).await;
        assert!(
            body["slot_id"].is_string() && body["item_id"].is_string(),
            "{body}"
        );
        let file: Uuid = serde_json::from_value(body["file_id"].clone()).unwrap();
        files.push((fixture, file));
    }

    for (fixture, file) in &files {
        let want = fixture_manifest(fixture);
        let res = h
            .call(
                Method::GET,
                &format!("/api/projects/{project}/files/{file}/media"),
                Some(&lead_s),
                None,
            )
            .await;
        assert_eq!(res.status(), StatusCode::OK, "{fixture}");
        let m = body_json(res).await;
        assert_eq!(m["status"], "ready", "{fixture}");
        assert_eq!(m["media_kind"], want["media_kind"], "{fixture}");
        assert_eq!(m["width"], want["width"], "{fixture}");
        assert_eq!(m["fps"], want["fps"], "{fixture}");
        assert_eq!(m["frame_count"], want["frame_count"], "{fixture}");
        // Every source rendition is signed, with the committed file's size.
        let sources: Vec<&str> = m["sources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["rendition"].as_str().unwrap())
            .collect();
        let expected: Vec<&str> = want["renditions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["kind"].as_str().unwrap())
            .filter(|k| !["sprite", "poster", "model_poster"].contains(k))
            .collect();
        let (mut sources, mut expected) = (sources, expected);
        sources.sort_unstable();
        expected.sort_unstable();
        assert_eq!(sources, expected, "{fixture}");
        for src in m["sources"].as_array().unwrap() {
            let r = want["renditions"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["kind"] == src["rendition"])
                .unwrap();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../web/tests/fixtures/media/renditions")
                .join(fixture)
                .join(r["file"].as_str().unwrap());
            assert_eq!(
                src["bytes"].as_u64().unwrap(),
                std::fs::metadata(path).unwrap().len(),
                "{fixture} {}",
                src["rendition"]
            );
            assert_eq!(src["content_type"], r["content_type"]);
        }
    }

    // The video carries T9's sprite (one stacked sheet) and poster.
    let video = files[0].1;
    let m = body_json(
        h.call(
            Method::GET,
            &format!("/api/projects/{project}/files/{video}/media"),
            Some(&lead_s),
            None,
        )
        .await,
    )
    .await;
    assert_eq!(m["sprite"]["count"], 2);
    assert_eq!(m["sprite"]["every_frames"], 24);
    assert_eq!(m["sprite"]["sheets"].as_array().unwrap().len(), 1);
    assert!(m["poster"]["url"].is_string());

    // The objects are really in storage: the original and each rendition.
    let keys: Vec<String> = sqlx::query_scalar(
        "select object_key from app.files where id = any($1) \
         union all select object_key from app.renditions where file_id = any($1)",
    )
    .bind(files.iter().map(|(_, f)| *f).collect::<Vec<_>>())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(keys.len(), 4 + 3 + 3 + 2 + 2);
    for key in keys {
        assert!(h.storage().object(&key).is_some(), "{key} not stored");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn media_fixture_refuses_unknown_fixtures_and_frozen_versions(pool: PgPool) {
    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let company = s.client_company("Kestrel Films").await.unwrap();
    let project = s.project(company, "KES-1", "Spring launch").await.unwrap();
    let day = |d: u32| chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
    let ms = s
        .milestone(
            project,
            1,
            "First look",
            MilestoneKind::Review,
            day(1),
            day(10),
        )
        .await
        .unwrap();
    let shared = s
        .version(NewVersion {
            shared_as: Some(1),
            ..NewVersion::internal(ms, 1, lead)
        })
        .await
        .unwrap();
    let post = |body: Value| h.call(Method::POST, "/api/test/media-fixture", None, Some(body));

    let res = post(json!({"project_id": project, "fixture": "../../etc"})).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "unknown_fixture");

    let res = post(json!({"project_id": project, "version_id": shared, "fixture": "video"})).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "version_frozen");

    // A brief without a version.
    let res = post(json!({"project_id": project, "kind": "brief", "fixture": "image"})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    assert!(body["slot_id"].is_null());
    let purpose: String = sqlx::query_scalar("select purpose from app.files where id = $1")
        .bind(Uuid::parse_str(body["file_id"].as_str().unwrap()).unwrap())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(purpose, "brief");
}
