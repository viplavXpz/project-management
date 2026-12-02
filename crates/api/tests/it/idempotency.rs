//! RACE-6: `Idempotency-Key` on the create endpoints. A retry or a double click with the same
//! key gets the first answer again instead of a second row.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use chrono::NaiveDate;
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

async fn post(
    h: &Harness,
    uri: &str,
    session: &str,
    key: Option<&str>,
    body: Value,
) -> (StatusCode, Option<String>, Value) {
    let mut req = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::COOKIE, format!("xp_session={session}"))
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(k) = key {
        req = req.header("idempotency-key", k);
    }
    let res = h
        .send(req.body(Body::from(body.to_string())).unwrap())
        .await;
    let status = res.status();
    let replay = res
        .headers()
        .get("idempotent-replay")
        .map(|v| v.to_str().unwrap().to_string());
    (status, replay, body_json(res).await)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn same_key_creates_once_and_replays(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let project = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    h.studio
        .milestone(
            project,
            0,
            "Layout",
            MilestoneKind::Internal,
            d(12, 6),
            d(12, 10),
        )
        .await
        .unwrap();
    let uri = format!("/api/projects/{}/milestones", project.as_uuid());
    let body = json!({ "name": "Once", "kind": "internal", "planned_start": "2026-12-11", "planned_end": "2026-12-12" });

    let (s1, r1, b1) = post(&h, &uri, &s, Some("click-0001-abcd"), body.clone()).await;
    assert_eq!(s1, StatusCode::CREATED, "{b1}");
    assert_eq!(r1, None);
    // The retry gets the first answer, flagged as a replay, and no second milestone.
    let (s2, r2, b2) = post(&h, &uri, &s, Some("click-0001-abcd"), body.clone()).await;
    assert_eq!(
        (s2, r2.as_deref(), &b2),
        (StatusCode::CREATED, Some("true"), &b1)
    );
    let count = |h: &Harness| {
        let admin = h.db.admin.clone();
        let pid = project.as_uuid();
        async move {
            sqlx::query_scalar::<_, i64>(
                "select count(*) from app.milestones where project_id = $1 and name = 'Once'",
            )
            .bind(pid)
            .fetch_one(&admin)
            .await
            .unwrap()
        }
    };
    assert_eq!(count(&h).await, 1);

    // The same key for a different request is refused, not replayed.
    let other = json!({ "name": "Twice", "kind": "internal", "planned_start": "2026-12-13", "planned_end": "2026-12-14" });
    let (s3, _, b3) = post(&h, &uri, &s, Some("click-0001-abcd"), other).await;
    assert_eq!(
        (s3, b3),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "idempotency_key_reused" })
        )
    );

    // No key: no protection, as before.
    post(&h, &uri, &s, None, body.clone()).await;
    post(&h, &uri, &s, None, body.clone()).await;
    assert_eq!(count(&h).await, 3);

    // A malformed key is a 400 naming the field.
    let (s4, _, b4) = post(&h, &uri, &s, Some("short"), body).await;
    assert_eq!(
        (s4, b4),
        (
            StatusCode::BAD_REQUEST,
            json!({ "error": "invalid_request", "field": "idempotency_key" })
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_refusal_frees_the_key_and_keys_are_per_person(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    let a = h.session_for(asha).await;
    let l = h.session_for(lena).await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let project = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let uri = format!("/api/projects/{}/milestones", project.as_uuid());
    let bad = json!({ "name": "", "kind": "internal", "planned_start": "2026-12-11", "planned_end": "2026-12-12" });
    let good = json!({ "name": "Fixed", "kind": "internal", "planned_start": "2026-12-11", "planned_end": "2026-12-12" });

    let (s1, ..) = post(&h, &uri, &a, Some("retry-key-0001"), bad).await;
    assert!(s1.is_client_error(), "{s1}");
    // The refusal kept nothing: the corrected request with the same key is created.
    let (s2, r2, _) = post(&h, &uri, &a, Some("retry-key-0001"), good.clone()).await;
    assert_eq!((s2, r2), (StatusCode::CREATED, None));
    // Another person's identical key is their own request.
    let (s3, r3, _) = post(&h, &uri, &l, Some("retry-key-0001"), good).await;
    assert_eq!((s3, r3), (StatusCode::CREATED, None));
}
