//! Plan 8 H5 (D15) over HTTP: an Admin deletes and restores an archived project's media.

use crate::record_decisions::{call, world};
use axum::http::{Method, StatusCode};
use db::testing::NewFile;
use serde_json::json;
use sqlx::PgPool;

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn media_routes_need_settings_manage(pool: PgPool) {
    let w = world(pool).await;
    for s in [&w.lena_s, &w.arun_s, &w.riya_s] {
        for (m, tail) in [
            (Method::GET, ""),
            (Method::POST, "/delete"),
            (Method::POST, "/restore"),
        ] {
            let (status, b) = call(
                &w,
                m,
                &format!("/api/admin/projects/{}/media{tail}", w.p1),
                s,
                Some(json!({"confirm_code": "KES-1"})),
            )
            .await;
            assert_eq!(
                (status, b),
                (StatusCode::NOT_FOUND, json!({"error": "not_found"}))
            );
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_deletes_and_restores_archived_media(pool: PgPool) {
    let w = world(pool).await;
    for (purpose, name) in [("review", "a.mp4"), ("final", "b.mp4"), ("brief", "c.pdf")] {
        w.h.studio
            .file(NewFile::ready(w.p1, purpose, name, w.lena))
            .await
            .unwrap();
    }
    let uri = |tail: &str| format!("/api/admin/projects/{}/media{tail}", w.p1);
    let (status, b) = call(
        &w,
        Method::POST,
        &uri("/delete"),
        &w.asha_s,
        Some(json!({"confirm_code": "kes-1"})),
    )
    .await;
    assert_eq!(
        (status, b),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "project_not_archived"})
        )
    );
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let (status, b) = call(
        &w,
        Method::POST,
        &uri("/delete"),
        &w.asha_s,
        Some(json!({"confirm_code": "KES-2"})),
    )
    .await;
    assert_eq!(
        (status, b),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "confirm_mismatch"})
        )
    );
    let (status, b) = call(
        &w,
        Method::POST,
        &uri("/delete"),
        &w.asha_s,
        Some(json!({"confirm_code": " kes-1 "})),
    )
    .await;
    assert_eq!(
        (status, b),
        (StatusCode::OK, json!({"files": 3, "bytes": 3072}))
    );
    let (status, s) = call(&w, Method::GET, &uri(""), &w.asha_s, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(s["live_files"], 0);
    assert_eq!(s["deleted"]["deleted_by"], "Asha");
    assert_eq!(s["deleted"]["restore_until"], "2026-12-31T09:00:00Z");
    assert_eq!(s["deleted"]["restorable"], true);
    let (status, b) = call(&w, Method::POST, &uri("/restore"), &w.asha_s, None).await;
    assert_eq!((status, b), (StatusCode::OK, json!({"files": 3})));
    let (status, b) = call(&w, Method::POST, &uri("/restore"), &w.asha_s, None).await;
    assert_eq!(
        (status, b),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "nothing_to_restore"})
        )
    );
    let (_, s) = call(&w, Method::GET, &uri(""), &w.asha_s, None).await;
    assert_eq!(
        (s["live_files"].as_i64(), s["deleted"].is_null()),
        (Some(3), true)
    );
}
