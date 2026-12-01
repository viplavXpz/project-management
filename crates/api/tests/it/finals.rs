//! Task 13: final delivery. Finals are released (never shared), downloaded unwatermarked
//! through a logged `POST`, and clients see them only after release.

use axum::http::{Method, StatusCode};
use db::testing::{NewFile, NewVersion};
use domain::capability::Cap;
use domain::principal::{ProjectScope, Side};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;
use crate::media_access::{MediaWorld, assert_no_internal_keys, snapshot, world};

/// A final master in an unreleased final version on the Delivery milestone: (version, file).
async fn final_master(w: &MediaWorld) -> (Uuid, Uuid) {
    // Plan 4 D23: releasable once the final review is approved (and a plan confirmed).
    w.h.studio.ready_to_release(w.p1, w.lead).await.unwrap();
    let slot =
        w.h.studio
            .slot(w.delivery_ms, 1, "Master 4K", w.lead)
            .await
            .unwrap();
    let mut f = NewFile::ready(w.p1, "final", "KES_master_arjun_FINAL.mov", w.lead);
    f.source_format = "mov";
    f.content_type = "video/quicktime";
    f.size_bytes = 4096;
    let file = w.h.studio.file(f).await.unwrap();
    let version =
        w.h.studio
            .version(NewVersion {
                kind: "final",
                items: &[(slot, file)],
                ..NewVersion::internal(w.delivery_ms, 1, w.lead)
            })
            .await
            .unwrap();
    (version, file)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn final_download_needs_release(pool: PgPool) {
    let w = world(pool).await;
    let (version, file) = final_master(&w).await;
    let unknown = snapshot(
        w.call(
            Method::POST,
            &w.download_uri(w.p1, Uuid::now_v7()),
            &w.client_s,
            None,
        )
        .await,
    )
    .await;
    let early = snapshot(
        w.call(Method::POST, &w.download_uri(w.p1, file), &w.client_s, None)
            .await,
    )
    .await;
    assert_eq!(
        early, unknown,
        "an unreleased final is an identical 404 for a client"
    );
    let (status, _) = w.get_json(&w.manifest_uri(w.p1, file), &w.client_s).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, delivery) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.client_s)
        .await;
    assert_eq!(delivery["finals"], json!([]));

    // A studio user who may only download finals waits for the release too.
    let role =
        w.h.studio
            .role(
                Side::Studio,
                "Finals only",
                Some(ProjectScope::All),
                &[Cap::ProjectView, Cap::FinalDownload],
            )
            .await
            .unwrap();
    let finals_only =
        w.h.studio
            .staff("Fin", "fin@xperie.nz", role)
            .await
            .unwrap();
    let fin_s = w.h.session_for(finals_only).await;
    let res = w
        .call(Method::POST, &w.download_uri(w.p1, file), &fin_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "final_not_released");
    // The Lead (final.upload) may download before release.
    let res = w
        .call(Method::POST, &w.download_uri(w.p1, file), &w.lead_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);

    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{version}/release", w.p1),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let res = w
        .call(Method::POST, &w.download_uri(w.p1, file), &w.client_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = w
        .call(Method::POST, &w.download_uri(w.p1, file), &fin_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(w.audit("file.downloaded").await.len(), 3);
    let released = w.audit("version.released").await;
    assert_eq!(released.len(), 1);
    assert_eq!(released[0]["after"]["released"], true);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn released_final_downloads_unwatermarked_original_with_download_name(pool: PgPool) {
    let w = world(pool).await;
    let (version, file) = final_master(&w).await;
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{version}/release", w.p1),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let (status, m) = w.get_json(&w.manifest_uri(w.p1, file), &w.client_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        m["watermark"]["enabled"], false,
        "finals are never watermarked"
    );
    assert_no_internal_keys(&m);

    w.rec.clear();
    let res = w
        .call(Method::POST, &w.download_uri(w.p1, file), &w.client_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let gets = w.rec.gets();
    assert_eq!(gets.len(), 1);
    let g = &gets[0];
    assert!(
        g.key.ends_with("/original"),
        "the unwatermarked original: {}",
        g.key
    );
    assert_eq!(g.content_type, "video/quicktime");
    assert_eq!(
        g.disposition,
        "attachment; filename=\"Spring launch - Master 4K.mov\"; \
         filename*=UTF-8''Spring%20launch%20-%20Master%204K.mov"
    );
    assert!(
        !g.disposition.contains("arjun"),
        "no original name for the client"
    );

    // The studio gets the original name.
    w.rec.clear();
    let res = w
        .call(Method::POST, &w.download_uri(w.p1, file), &w.lead_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        w.rec.gets()[0]
            .disposition
            .contains("KES_master_arjun_FINAL.mov")
    );

    // The client delivery list and the studio download log.
    let (_, delivery) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.client_s)
        .await;
    assert_no_internal_keys(&delivery);
    let finals = delivery["finals"].as_array().unwrap();
    assert_eq!(finals.len(), 1);
    assert_eq!(finals[0]["client_number"], 1);
    assert_eq!(finals[0]["items"][0]["slot_name"], "Master 4K");
    assert_eq!(finals[0]["items"][0]["size_bytes"], 4096);
    assert_eq!(finals[0]["items"][0]["media_kind"], "video");

    let (status, studio) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.lead_s)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        studio["finals"][0]["items"][0]["original_name"],
        "KES_master_arjun_FINAL.mov"
    );
    let log = studio["downloads"].as_array().unwrap();
    assert_eq!(log.len(), 2, "{studio}");
    assert_eq!(log[0]["who"], "Riya");
    assert_eq!(log[0]["file_id"], json!(file));
    assert!(log[0]["at"].is_string());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn release_only_on_delivery_final(pool: PgPool) {
    let w = world(pool).await;
    let (version, _) = final_master(&w).await;
    // A review version is not released.
    let res = w
        .call(
            Method::POST,
            &format!(
                "/api/projects/{}/versions/{}/release",
                w.p1, w.internal_version
            ),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "not_final");
    // A final is released, never shared.
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{version}/share", w.p1),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(body_json(res).await["error"], "final_not_shareable");
    // The artist (no version.share) gets the uniform 404.
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{version}/release", w.p1),
            &w.artist_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let uri = format!("/api/projects/{}/versions/{version}/release", w.p1);
    let res = w.call(Method::POST, &uri, &w.lead_s, None).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let res = w.call(Method::POST, &uri, &w.lead_s, None).await;
    assert_eq!(body_json(res).await["error"], "already_released");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn freelancer_downloads_originals_and_finals_before_release(pool: PgPool) {
    // Plan 3B D13 (product call c): freelancers upload originals and masters, so the built-in
    // Freelancer role downloads them before any release, and the download log says so.
    let w = world(pool).await;
    let (_, file) = final_master(&w).await;
    let free =
        w.h.studio
            .freelancer(
                "Farah",
                "farah@freelance.io",
                w.h.roles.freelancer,
                chrono::NaiveDate::from_ymd_opt(2027, 6, 30).unwrap(),
            )
            .await
            .unwrap();
    w.h.studio.assign(w.p1, free).await.unwrap();
    let free_s = w.h.session_for(free).await;

    for f in [w.shared_file, w.internal_file, file] {
        let res = w
            .call(Method::POST, &w.download_uri(w.p1, f), &free_s, None)
            .await;
        assert_eq!(res.status(), StatusCode::OK, "{f}");
    }
    let (status, m) = w.get_json(&w.manifest_uri(w.p1, file), &free_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(m["can_download_original"], true);

    let (_, studio) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.lead_s)
        .await;
    let log = studio["downloads"].as_array().unwrap();
    assert_eq!(
        log.len(),
        1,
        "only the final is in the delivery log: {studio}"
    );
    assert_eq!(log[0]["file_id"], json!(file));
    assert_eq!(log[0]["who"], "Farah");
    assert_eq!(log[0]["side"], "studio");
    assert_eq!(studio["finals"][0]["released_at"], serde_json::Value::Null);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_uploads_masters_with_the_new_default(pool: PgPool) {
    // Plan 3B D13: the built-in Artist (and Freelancer) roles hold `final.upload` by default.
    let w = world(pool).await;
    let version =
        w.h.studio
            .version(NewVersion {
                kind: "final",
                ..NewVersion::internal(w.delivery_ms, 1, w.lead)
            })
            .await
            .unwrap();
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/uploads", w.p1),
            &w.artist_s,
            Some(json!({
                "purpose": "final",
                "filename": "studio_042_master.mov",
                "size": 10,
                "version_id": version,
                "slot_name": "Master 4K",
            })),
        )
        .await;
    let status = res.status();
    assert_eq!(status, StatusCode::CREATED, "{}", body_json(res).await);
}
