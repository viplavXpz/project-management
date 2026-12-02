//! Task 13: admins (`settings.manage`) list dead and failed jobs and replay them.

use axum::http::{Method, StatusCode};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;
use crate::media_access::{MediaWorld, snapshot, world};

/// A job row in `status` (owner pool), returning its id.
async fn job(w: &MediaWorld, status: &str, key: &str) -> Uuid {
    sqlx::query_scalar(
        "insert into app.jobs (studio_id, kind, payload, idempotency_key, status, run_after, \
                               attempts, max_attempts, last_error, finished_at) \
         values ($1, 'process_video', $2, $3, $4, $5, $6, 3, $7, \
                 case when $4 in ('dead', 'failed', 'succeeded') then $5 end) returning id",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(json!({ "file_id": w.shared_file }))
    .bind(key)
    .bind(status)
    .bind(t0())
    .bind(if status == "queued" { 0 } else { 3 })
    .bind(if status == "queued" {
        None
    } else {
        Some("unsupported_codec: bad stream")
    })
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lists_dead_jobs_for_settings_manage_only(pool: PgPool) {
    let w = world(pool).await;
    let dead = job(&w, "dead", "a").await;
    let failed = job(&w, "failed", "b").await;
    let queued = job(&w, "queued", "c").await;

    let (status, list) = w.get_json("/api/admin/jobs", &w.admin_s).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["id"].as_str().unwrap())
        .collect();
    assert!(ids.contains(&dead.to_string().as_str()));
    assert!(ids.contains(&failed.to_string().as_str()));
    assert!(
        !ids.contains(&queued.to_string().as_str()),
        "default: dead and failed"
    );
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == json!(dead))
        .unwrap();
    assert_eq!(row["kind"], "process_video");
    assert_eq!(row["status"], "dead");
    assert_eq!(row["attempts"], 3);
    assert_eq!(row["last_error"], "unsupported_codec: bad stream");

    let (_, only_dead) = w.get_json("/api/admin/jobs?status=dead", &w.admin_s).await;
    assert_eq!(only_dead.as_array().unwrap().len(), 1);
    let (_, q) = w
        .get_json("/api/admin/jobs?status=queued", &w.admin_s)
        .await;
    assert_eq!(q[0]["id"], json!(queued));
    let res = w
        .call(
            Method::GET,
            "/api/admin/jobs?status=bogus",
            &w.admin_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "invalid_job_status");

    for s in [&w.lead_s, &w.artist_s, &w.client_s] {
        let (status, _) = w.get_json("/api/admin/jobs", s).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn replay_requeues_and_audits(pool: PgPool) {
    let w = world(pool).await;
    let dead = job(&w, "dead", "a").await;
    let queued = job(&w, "queued", "c").await;
    let res = w
        .call(
            Method::POST,
            &format!("/api/admin/jobs/{dead}/replay"),
            &w.admin_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (status, attempts): (String, i32) =
        sqlx::query_as("select status, attempts from app.jobs where id = $1")
            .bind(dead)
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!((status.as_str(), attempts), ("queued", 0));
    let replayed = w.audit("job.replayed").await;
    assert_eq!(replayed.len(), 1);
    assert_eq!(replayed[0]["before"]["status"], "dead");
    assert_eq!(replayed[0]["before"]["attempts"], 3);
    assert_eq!(replayed[0]["after"]["status"], "queued");
    assert_eq!(replayed[0]["kind"], "process_video");

    let res = w
        .call(
            Method::POST,
            &format!("/api/admin/jobs/{queued}/replay"),
            &w.admin_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "job_not_replayable");
    assert_eq!(w.audit("job.replayed").await.len(), 1);
}

/// MEDIA-14: a job that failed because of the file itself says so, and replaying it is
/// refused; a dead job (a system failure) is still replayable.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_failure_that_is_the_files_fault_is_marked_and_not_replayable(pool: PgPool) {
    let w = world(pool).await;
    let failed = job(&w, "failed", "b").await; // last_error: unsupported_codec: bad stream
    let dead = job(&w, "dead", "a").await;
    let (_, list) = w.get_json("/api/admin/jobs", &w.admin_s).await;
    let by_id = |id: Uuid| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|j| j["id"] == json!(id))
            .unwrap()
            .clone()
    };
    assert_eq!(by_id(failed)["file_fault"], true);
    assert_eq!(by_id(dead)["file_fault"], false);
    let res = w
        .call(
            Method::POST,
            &format!("/api/admin/jobs/{failed}/replay"),
            &w.admin_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "job_replay_futile");
    let res = w
        .call(
            Method::POST,
            &format!("/api/admin/jobs/{dead}/replay"),
            &w.admin_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lead_without_settings_manage_gets_404(pool: PgPool) {
    let w = world(pool).await;
    let dead = job(&w, "dead", "a").await;
    let unknown = snapshot(
        w.call(
            Method::POST,
            &format!("/api/admin/jobs/{}/replay", Uuid::now_v7()),
            &w.admin_s,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);
    let lead = snapshot(
        w.call(
            Method::POST,
            &format!("/api/admin/jobs/{dead}/replay"),
            &w.lead_s,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(lead, unknown);
    let status: String = sqlx::query_scalar("select status from app.jobs where id = $1")
        .bind(dead)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "dead");
}
