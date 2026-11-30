//! Every date the API accepts lies in a sane range (review B-7): one far outside used to reach
//! PostgreSQL as a 500, or (as an access end date) panic every later request of that person.

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

fn invalid_date() -> Value {
    json!({ "error": "invalid_date" })
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn out_of_range_dates_are_invalid_date(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let asha_s = h.session_for(asha).await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let project = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let review = h
        .studio
        .milestone(
            project,
            0,
            "Layout",
            MilestoneKind::Review,
            d(12, 6),
            d(12, 10),
        )
        .await
        .unwrap();
    let pid = project.as_uuid();
    let mid = review.as_uuid();
    let ends = h
        .studio
        .freelancer("Fay", "fay@example.com", h.roles.freelancer, d(12, 31))
        .await
        .unwrap();
    let cases: Vec<(Method, String, Value)> = vec![
        (
            Method::POST,
            format!("/api/projects/{pid}/milestones"),
            json!({ "name": "Old", "kind": "internal", "planned_start": "-5000-01-01", "planned_end": "2026-12-05" }),
        ),
        (
            Method::PATCH,
            format!("/api/projects/{pid}/milestones/{mid}"),
            json!({ "planned_end": "+200000-01-01" }),
        ),
        (
            Method::POST,
            format!("/api/projects/{pid}/milestones/{mid}/tasks"),
            json!({ "name": "Far", "planned_start": "1900-01-01", "planned_end": "2026-12-08" }),
        ),
        (
            Method::PATCH,
            format!("/api/admin/users/{}", ends.as_uuid()),
            json!({ "access_ends_on": "+262142-12-31" }),
        ),
    ];
    for (method, uri, body) in cases {
        let res = h
            .call(method.clone(), &uri, Some(&asha_s), Some(body))
            .await;
        let status = res.status();
        assert_eq!(
            (status, body_json(res).await),
            (StatusCode::UNPROCESSABLE_ENTITY, invalid_date()),
            "{method} {uri}"
        );
    }
    // Ordinary dates still work.
    let res = h
        .call(
            Method::POST,
            &format!("/api/projects/{pid}/milestones"),
            Some(&asha_s),
            Some(json!({ "name": "Prep", "kind": "internal", "planned_start": "2026-12-01", "planned_end": "2026-12-05" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
}
