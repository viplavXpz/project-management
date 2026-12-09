//! Plan 8 H4: the abuse limits (D7, D8) over HTTP: 30 recordings per recorder per hour on every
//! `/record` route (found from the OpenAPI document, so later plans' routes are covered), the
//! schedule-change token bucket, the history-export and personal-data limits, and the
//! correction-path document the audit viewer links.
//!
//! `cargo test -p api --test it record_limit::`

use std::time::{Duration as StdDuration, Instant};

use api::abuse::{self, RECORD_LIMIT_PER_HOUR, Scope, is_record_route};
use axum::http::{Method, StatusCode};
use chrono::{Duration, NaiveDate};
use domain::clock::Clock;
use domain::ids::{ProjectId, UserId};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;
use crate::record_decisions::{
    World, agreed, call, p1_dates, plan_uri, record_confirmation, scalar_i64, world,
};

/// `n` on-behalf records by `by` on `project` within the last few minutes, written by the owner.
async fn seed_records(w: &World, project: ProjectId, by: UserId, n: i64) {
    let now = w.h.clock.now();
    for i in 0..n {
        sqlx::query(
            "insert into app.on_behalf_records \
             (studio_id, project_id, subject_kind, subject_id, via, agreed_on, note, recorded_by, recorded_at) \
             values ($1, $2, 'plan_confirmation', $3, 'call', $4, 'Agreed on the call', $5, $6)",
        )
        .bind(w.h.studio.id.as_uuid())
        .bind(project.as_uuid())
        .bind(Uuid::now_v7())
        .bind(NaiveDate::from_ymd_opt(2026, 11, 30).unwrap())
        .bind(by.as_uuid())
        .bind(now - Duration::seconds(30 + i))
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    }
}

fn limited(limit: &str) -> (StatusCode, Value) {
    (
        StatusCode::TOO_MANY_REQUESTS,
        json!({ "error": "rate_limited", "limit": limit }),
    )
}

/// Every path of the contract with a `record` or `record-…` segment, as a concrete URI.
fn record_paths() -> Vec<(String, String)> {
    let doc = api::openapi::build();
    doc.paths
        .paths
        .iter()
        .filter(|(p, _)| p.split('/').any(api::abuse::is_record_segment))
        .map(|(p, item)| {
            assert!(
                item.post.is_some(),
                "{p}: a record route is a POST (the limit only matches POST)"
            );
            assert!(is_record_route(&Method::POST, p), "{p}");
            let uri = p
                .split('/')
                .map(|s| {
                    if s.starts_with('{') {
                        Uuid::now_v7().to_string()
                    } else {
                        s.to_string()
                    }
                })
                .collect::<Vec<_>>()
                .join("/");
            (p.clone(), uri)
        })
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_record_route_is_limited(pool: PgPool) {
    let w = world(pool).await;
    let paths = record_paths();
    assert!(
        paths.len() >= 5,
        "the five Plan 3B/4 record routes at least: {paths:?}"
    );

    // Under the limit each route reaches its handler (a forged id: the uniform 404, or 400/422
    // for the empty body), never a 429.
    seed_records(&w, w.p1, w.lena, RECORD_LIMIT_PER_HOUR - 1).await;
    for (p, uri) in &paths {
        let (status, body) = call(&w, Method::POST, uri, &w.lena_s, Some(json!({}))).await;
        assert_ne!(status, StatusCode::TOO_MANY_REQUESTS, "{p}: {body}");
    }

    // At the limit every one is refused before its handler.
    seed_records(&w, w.p1, w.lena, 1).await;
    for (p, uri) in &paths {
        assert_eq!(
            call(&w, Method::POST, uri, &w.lena_s, Some(json!({}))).await,
            limited("record"),
            "{p}"
        );
    }
    let res =
        w.h.call(Method::POST, &paths[0].1, Some(&w.lena_s), Some(json!({})))
            .await;
    assert!(res.headers().contains_key("retry-after"));

    // The limit is per recorder: the Admin still records.
    let (status, body) = call(&w, Method::POST, &paths[0].1, &w.asha_s, Some(json!({}))).await;
    assert_ne!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
    // An hour later the window has moved on.
    w.h.clock.set(w.h.clock.now() + Duration::minutes(61));
    let (status, body) = call(&w, Method::POST, &paths[0].1, &w.lena_s, Some(json!({}))).await;
    assert_ne!(status, StatusCode::TOO_MANY_REQUESTS, "{body}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn limit_counts_across_projects(pool: PgPool) {
    let w = world(pool).await;
    let (status, _) = call(&w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let body =
        json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed("Agreed on the call") });

    // 29 on P2 (where nothing else happens): P1 still takes the 30th.
    seed_records(&w, w.p2, w.lena, RECORD_LIMIT_PER_HOUR - 1).await;
    let (status, done) = record_confirmation(&w, w.p1, &w.lena_s, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    // Now 30 across P1 and P2: the next record anywhere is refused.
    let request = crate::record_decisions::request_move(&w, w.p1, w.review, "2026-12-12").await;
    assert_eq!(
        crate::record_decisions::record_decision(&w, &request, &w.lena_s, true, agreed("x")).await,
        limited("record")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn limited_request_writes_nothing(pool: PgPool) {
    let w = world(pool).await;
    let (status, _) = call(&w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    seed_records(&w, w.p2, w.lena, RECORD_LIMIT_PER_HOUR).await;
    let counts = async |w: &World| {
        (
            scalar_i64(w, "select count(*) from app.on_behalf_records").await,
            scalar_i64(w, "select count(*) from app.project_history").await,
            scalar_i64(w, "select count(*) from app.audit_events").await,
            scalar_i64(
                w,
                "select count(*) from app.plan_snapshots where confirmed_at is not null",
            )
            .await,
        )
    };
    let before = counts(&w).await;
    assert_eq!(
        record_confirmation(
            &w,
            w.p1,
            &w.lena_s,
            json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed("Agreed on the call") })
        )
        .await,
        limited("record")
    );
    assert_eq!(
        counts(&w).await,
        before,
        "no record, history, audit or confirmation"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_is_refused_before_counting(pool: PgPool) {
    let w = world(pool).await;
    seed_records(&w, w.p1, w.lena, RECORD_LIMIT_PER_HOUR).await;
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.lena),
            Some(&w.asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let preview = cookie_value(&set_cookies(&res), "xp_session").unwrap();
    for (p, uri) in record_paths() {
        assert_eq!(
            call(&w, Method::POST, &uri, &preview, Some(json!({}))).await,
            (
                StatusCode::FORBIDDEN,
                json!({ "error": "preview_read_only" })
            ),
            "{p}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn non_record_routes_unaffected(pool: PgPool) {
    let w = world(pool).await;
    seed_records(&w, w.p1, w.lena, RECORD_LIMIT_PER_HOUR + 5).await;
    let (status, body) = call(&w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/milestones", w.p1),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// The review's end moved to 14 Dec with the client's agreement recorded in the same change.
fn crossing_record(w: &World) -> Value {
    json!({
        "item": { "kind": "milestone", "id": w.review },
        "dates": { "start": "2026-12-06", "end": "2026-12-14" },
        "expected": { "start": "2026-12-06", "end": "2026-12-10", "assignees": [] },
        "accept": [],
        "crossing": { "mode": "record", "agreed": { "via": "call", "agreed_on": "2026-11-30", "note": "Agreed on the Monday call" } }
    })
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn schedule_change_bucket(pool: PgPool) {
    let w = world(pool).await;
    let uri = format!("/api/projects/{}/schedule/change", w.p1);
    // A malformed change still spends a token (the bucket is checked first) but is not a 429.
    let (status, _) = call(&w, Method::POST, &uri, &w.lena_s, Some(json!({}))).await;
    assert_ne!(status, StatusCode::TOO_MANY_REQUESTS);
    // Empty Lena's bucket as of 10 s from now: real time cannot refill it during this test.
    let later = Instant::now() + StdDuration::from_secs(10);
    while abuse::buckets().take(Scope::ScheduleChange, w.lena, later) {}
    assert_eq!(
        call(&w, Method::POST, &uri, &w.lena_s, Some(json!({}))).await,
        (
            StatusCode::TOO_MANY_REQUESTS,
            json!({ "error": "rate_limited" })
        )
    );
    // Someone else is not affected.
    let (status, _) = call(&w, Method::POST, &uri, &w.asha_s, Some(json!({}))).await;
    assert_ne!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn schedule_change_that_records_counts_as_recording(pool: PgPool) {
    let w = world(pool).await;
    seed_records(&w, w.p2, w.lena, RECORD_LIMIT_PER_HOUR).await;
    let records = scalar_i64(&w, "select count(*) from app.on_behalf_records").await;
    let (status, body) = call(
        &w,
        Method::POST,
        &format!("/api/projects/{}/schedule/change", w.p1),
        &w.lena_s,
        Some(crossing_record(&w)),
    )
    .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::TOO_MANY_REQUESTS,
            json!({ "error": "rate_limited" })
        )
    );
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.on_behalf_records").await,
        records
    );
}

async fn seed_exports(w: &World, by: UserId, n: i64) {
    let now = w.h.clock.now();
    for i in 0..n {
        sqlx::query(
            "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at) \
             values ($1, $2, 'history.exported', 'project', $3, $4, $5)",
        )
        .bind(w.h.studio.id.as_uuid())
        .bind(by.as_uuid())
        .bind(w.p1.as_uuid())
        .bind(json!({ "format": "csv", "rows": 0, "fingerprint": "x", "project_id": w.p1 }))
        .bind(now - Duration::minutes(i + 1))
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    }
}

async fn seed_privacy(w: &World, by: UserId, kind: &str, n: i64) {
    let now = w.h.clock.now();
    for i in 0..n {
        sqlx::query(
            "insert into app.privacy_requests (studio_id, kind, subject_user, record_ids, at, by_user, reason) \
             values ($1, $2, $3, $4, $5, $6, 'Asked by email')",
        )
        .bind(w.h.studio.id.as_uuid())
        .bind(kind)
        .bind(w.riya.as_uuid())
        .bind(if kind == "note_redaction" {
            vec![Uuid::now_v7()]
        } else {
            vec![]
        })
        .bind(now - Duration::minutes(i + 1))
        .bind(by.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn export_and_privacy_limits(pool: PgPool) {
    let w = world(pool).await;
    let csv = format!("/api/projects/{}/history/export.csv", w.p1);
    let pdf = format!("/api/projects/{}/history/export", w.p1);

    // History exports: 19 in the hour (and an old one), so one more goes through.
    seed_exports(&w, w.lena, abuse::EXPORT_LIMIT_PER_HOUR - 1).await;
    let res = w.h.call(Method::GET, &csv, Some(&w.lena_s), None).await;
    assert_eq!(res.status(), StatusCode::OK);
    // That was the 20th: CSV and PDF are both refused now.
    assert_eq!(
        call(&w, Method::GET, &csv, &w.lena_s, None).await,
        limited("export")
    );
    assert_eq!(
        call(
            &w,
            Method::POST,
            &pdf,
            &w.lena_s,
            Some(json!({ "format": "pdf" }))
        )
        .await,
        limited("export")
    );
    // An outsider still gets the uniform 404 first, never a 429.
    assert_eq!(
        call(&w, Method::GET, &csv, &w.arun_s, None).await.0,
        StatusCode::NOT_FOUND
    );
    // Someone else's exports do not count against the Admin.
    let res = w.h.call(Method::GET, &csv, Some(&w.asha_s), None).await;
    assert_eq!(res.status(), StatusCode::OK);

    // Personal data: 9 exports and erasures (redactions do not count), then one more export.
    let data = format!("/api/admin/people/{}/data-export", w.riya);
    let erase = format!("/api/admin/people/{}/erase", w.riya);
    seed_privacy(&w, w.asha, "export", 5).await;
    seed_privacy(&w, w.asha, "erasure", 4).await;
    seed_privacy(&w, w.asha, "note_redaction", 5).await;
    let res = w.h.call(Method::GET, &data, Some(&w.asha_s), None).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        call(&w, Method::GET, &data, &w.asha_s, None).await,
        limited("privacy")
    );
    assert_eq!(
        call(
            &w,
            Method::POST,
            &erase,
            &w.asha_s,
            Some(json!({ "confirm_name": "Riya", "reason": "Asked by email" }))
        )
        .await,
        limited("privacy")
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.users where erased_at is not null"
        )
        .await,
        0
    );
    // Without users.manage it is still the 404.
    assert_eq!(
        call(&w, Method::GET, &data, &w.lena_s, None).await.0,
        StatusCode::NOT_FOUND
    );
    // An hour later the Admin may act again.
    w.h.clock.set(w.h.clock.now() + Duration::minutes(61));
    let res = w.h.call(Method::GET, &data, Some(&w.asha_s), None).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[test]
fn correcting_doc_exists_and_is_linked() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let doc = root.join("docs/operations/correcting-recorded-decisions.md");
    let text = std::fs::read_to_string(&doc).expect("the correction-path document");
    for must in [
        "Correction of the record of",
        "Reopen",
        "What you cannot do",
    ] {
        assert!(text.contains(must), "the document explains {must:?}");
    }
    let row = std::fs::read_to_string(root.join("web/src/lib/audit/AuditRow.svelte")).unwrap();
    assert!(
        row.contains("CORRECTION_HELP") && row.contains("Recorded by mistake? How to correct it"),
        "AuditRow links the document from on-behalf rows"
    );
    let page = std::fs::read_to_string(
        root.join("web/src/routes/(app)/help/correcting-recorded-decisions/+page.server.ts"),
    )
    .unwrap();
    assert!(page.contains("docs/operations/correcting-recorded-decisions.md?raw"));
    // Gate P-1: the people who record (client_decision.record) read it too, not only Admins;
    // the studio history page and the record-limit sentence link it.
    assert!(page.contains("client_decision.record") && page.contains("audit.view"));
    let help = std::fs::read_to_string(root.join("web/src/lib/help/links.ts")).unwrap();
    assert!(help.contains("'/help/correcting-recorded-decisions'"));
    for linked in [
        "web/src/lib/project/History.svelte",
        "web/src/lib/ui/FormMessage.svelte",
    ] {
        let text = std::fs::read_to_string(root.join(linked)).unwrap();
        assert!(
            text.contains("CORRECTION_HELP"),
            "{linked} links the document"
        );
    }
    // Where decisions are recorded, the refusal (and its link) is FormMessage's.
    for recorder in [
        "web/src/lib/said/ClientSaid.svelte",
        "web/src/lib/schedule/CrossingDialog.svelte",
    ] {
        let text = std::fs::read_to_string(root.join(recorder)).unwrap();
        assert!(text.contains("<FormMessage"), "{recorder} shows refusals");
    }
    let image = std::fs::read_to_string(root.join("deploy/web.Dockerfile")).unwrap();
    assert!(
        image.contains("docs/operations/correcting-recorded-decisions.md"),
        "the web image carries the document it shows"
    );
}

/// Plan 7 x 8 (ruling 4): a recording burst reaches Admins through Plan 7's one interface:
/// `Plan7Alerts` raises `many_decisions_recorded` (an `alert` outbox row the notifier sends),
/// once per recorder and hour.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_burst_raises_a_plan_7_alert(pool: PgPool) {
    let w = world(pool).await;
    seed_records(&w, w.p1, w.lena, i64::from(abuse::BURST_THRESHOLD)).await;
    let now = w.h.clock.now();
    let mut conn = w.h.db.admin.acquire().await.unwrap();
    let origin = "https://portal.example.com";
    assert_eq!(
        abuse::raise_bursts(&mut conn, &abuse::Plan7Alerts, origin, now)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        abuse::raise_bursts(&mut conn, &abuse::Plan7Alerts, origin, now)
            .await
            .unwrap(),
        0,
        "one alert per recorder and hour"
    );
    let rows: Vec<(String, String)> = sqlx::query_as(
        "select action, data ->> 'title' from app.notify_outbox where source = 'alert'",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![(
            "many_decisions_recorded".to_string(),
            "Many client decisions recorded quickly".to_string()
        )]
    );
}
