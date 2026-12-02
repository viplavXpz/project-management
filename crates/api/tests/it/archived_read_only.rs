//! FUZZ-1: an archived project is read-only for every planning write. One matrix over the
//! planning routes: each answers `422 project_archived` for an Admin who may otherwise do it,
//! and the same call works again once the project is un-archived.

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn archived_project_refuses_every_planning_write(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let asha_s = h.session_for(asha).await;
    let artist = h
        .studio
        .staff("Ari Artist", "ari@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let project = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let ms = h
        .studio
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
    let bare = h
        .studio
        .milestone(
            project,
            1,
            "Bare",
            MilestoneKind::Internal,
            d(12, 11),
            d(12, 12),
        )
        .await
        .unwrap();
    let task = h
        .studio
        .task(ms, 0, "Sketch", d(12, 6), d(12, 7), None)
        .await
        .unwrap();
    let pid = project.as_uuid();
    let mid = ms.as_uuid();
    let bid = bare.as_uuid();
    let tid = task.as_uuid();

    let cases: Vec<(Method, String, Value)> = vec![
        (
            Method::PATCH,
            format!("/api/projects/{pid}"),
            json!({ "name": "Renamed" }),
        ),
        (
            Method::POST,
            format!("/api/projects/{pid}/milestones"),
            json!({ "name": "New", "kind": "internal", "planned_start": "2026-12-11", "planned_end": "2026-12-12" }),
        ),
        (
            Method::PATCH,
            format!("/api/projects/{pid}/milestones/{mid}"),
            json!({ "name": "Layout 2" }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/milestones/{mid}/assignees"),
            json!({ "user_ids": [artist.as_uuid()] }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/milestones/{bid}/status"),
            json!({ "status": "in_progress" }),
        ),
        (
            Method::POST,
            format!("/api/projects/{pid}/milestones/{mid}/tasks"),
            json!({ "name": "Another", "planned_start": "2026-12-08", "planned_end": "2026-12-09" }),
        ),
        (
            Method::PATCH,
            format!("/api/projects/{pid}/milestones/{mid}/tasks/{tid}"),
            json!({ "name": "Sketch 2" }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/milestones/{mid}/tasks/{tid}/status"),
            json!({ "status": "in_progress" }),
        ),
        (
            Method::DELETE,
            format!("/api/projects/{pid}/milestones/{mid}/tasks/{tid}"),
            Value::Null,
        ),
        (
            Method::POST,
            format!("/api/projects/{pid}/plan/send"),
            Value::Null,
        ),
        (
            Method::POST,
            format!("/api/projects/{pid}/invitations"),
            json!({ "display_name": "Newbie", "email": "newbie@kestrel.com", "role_id": h.roles.client_reviewer.as_uuid() }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/contact"),
            json!({ "user_id": asha.as_uuid() }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/note"),
            json!({ "body": "A note" }),
        ),
        (
            Method::POST,
            format!("/api/projects/{pid}/delay-flags"),
            json!({ "arrived_on": "2026-11-30", "expected_on": "2026-11-20", "note": "late" }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/media-settings"),
            json!({ "proxy_4k": false }),
        ),
        (
            Method::DELETE,
            format!("/api/projects/{pid}/milestones/{bid}"),
            Value::Null,
        ),
    ];

    let res = h
        .call(
            Method::POST,
            &format!("/api/projects/{pid}/archive"),
            Some(&asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "archive");

    for (method, uri, body) in &cases {
        let body = if body.is_null() {
            None
        } else {
            Some(body.clone())
        };
        let res = h.call(method.clone(), uri, Some(&asha_s), body).await;
        let status = res.status();
        assert_eq!(
            (status, body_json(res).await),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({ "error": "project_archived" })
            ),
            "{method} {uri}"
        );
    }

    // Reading still works, and un-archiving gives the writes back.
    let res = h
        .get(
            &format!("/api/projects/{pid}/milestones"),
            Some(&format!("xp_session={asha_s}")),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = h
        .call(
            Method::POST,
            &format!("/api/projects/{pid}/unarchive"),
            Some(&asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "unarchive");
    let res = h
        .call(
            Method::PATCH,
            &format!("/api/projects/{pid}"),
            Some(&asha_s),
            Some(json!({ "name": "Renamed" })),
        )
        .await;
    assert!(
        res.status().is_success(),
        "edit after unarchive: {}",
        res.status()
    );
}
