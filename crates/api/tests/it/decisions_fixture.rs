//! Plan 3B Task 9: `POST /api/test/decisions-fixture` (the `test-endpoints` feature) builds the
//! states the browser tests of recorded decisions start from, through the db functions.
//!
//! `cargo test -p api --features test-endpoints --test it decisions_fixture::`

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::MemberStatus;
use domain::ids::ProjectId;
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;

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

fn day(m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2030, m, d).unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fixture_states_are_reachable(pool: PgPool) {
    let url = owner_url(&pool).await;
    let h = harness_with(pool, |c| c.migrator_database_url = url).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let company = s.client_company("Kestrel Films").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let lead_s = h.session_for(lead).await;
    let riya_s = h.session_for(riya).await;

    // Four projects with the same plan and a client lead each.
    let mut projects: Vec<ProjectId> = Vec::new();
    for n in 1..=4 {
        let p = s
            .project(company, &format!("KES-{n}"), "Alpha")
            .await
            .unwrap();
        s.milestone(
            p,
            0,
            "Modelling",
            MilestoneKind::Internal,
            day(3, 1),
            day(3, 8),
        )
        .await
        .unwrap();
        s.milestone(
            p,
            1,
            "Layout review",
            MilestoneKind::Review,
            day(3, 9),
            day(3, 14),
        )
        .await
        .unwrap();
        s.milestone(
            p,
            2,
            "Final delivery",
            MilestoneKind::Delivery,
            day(3, 15),
            day(3, 20),
        )
        .await
        .unwrap();
        s.member(p, riya, Some(h.roles.client_lead), MemberStatus::Active)
            .await
            .unwrap();
        projects.push(p);
    }
    let fixture = async |project: ProjectId, state: &str| -> (StatusCode, Value) {
        let res = h
            .call(
                Method::POST,
                "/api/test/decisions-fixture",
                None,
                Some(json!({ "project_id": project, "state": state })),
            )
            .await;
        let status = res.status();
        (status, body_json(res).await)
    };
    let get = async |session: &str, path: String| -> Value {
        let res = h.call(Method::GET, &path, Some(session), None).await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
        body_json(res).await
    };

    // A draft plan and nobody at the client.
    let (status, body) = fixture(projects[0], "draft_no_client").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["lead_email"], "lena@xperie.nz", "{body}");
    assert_eq!(body["client_emails"], json!([]), "{body}");
    let plan = get(&lead_s, format!("/api/projects/{}/plan", projects[0])).await;
    assert_eq!(plan["plan_status"], "draft", "{plan}");
    let people = get(&lead_s, format!("/api/projects/{}/people", projects[0])).await;
    assert_eq!(people["has_confirmer"], false, "{people}");

    // A sent plan waiting for the client.
    let (status, body) = fixture(projects[1], "sent").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["client_emails"], json!(["riya@kestrel.com"]), "{body}");
    assert_eq!(body["plan_version"], 1, "{body}");
    let plan = get(&riya_s, format!("/api/projects/{}/plan", projects[1])).await;
    assert_eq!(plan["plan_status"], "sent", "{plan}");

    // A confirmed plan with a move waiting for the client.
    let (status, body) = fixture(projects[2], "request_pending").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let request = body["request_id"].as_str().expect("request id").to_string();
    let changes = get(
        &riya_s,
        format!("/api/projects/{}/date-changes", projects[2]),
    )
    .await;
    let pending: Vec<&Value> = changes
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["status"] == "pending")
        .collect();
    assert_eq!(pending.len(), 1, "{changes}");
    assert_eq!(pending[0]["id"], request.as_str());
    let plan = get(&lead_s, format!("/api/projects/{}/plan", projects[2])).await;
    assert_eq!(plan["plan_status"], "confirmed", "{plan}");

    // A final released to the client.
    let (status, body) = fixture(projects[3], "released_final").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let delivery = get(&riya_s, format!("/api/projects/{}/delivery", projects[3])).await;
    let finals = delivery["finals"].as_array().expect("finals");
    assert_eq!(finals.len(), 1, "{delivery}");
    assert_eq!(finals[0]["id"], body["version_id"], "{delivery} {body}");
    assert_eq!(finals[0]["client_number"], body["client_number"]);
    let history = get(&riya_s, format!("/api/projects/{}/history", projects[3])).await;
    assert!(
        history
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "finals_released"),
        "{history}"
    );

    // With nobody at the client, the confirmation is recorded on their behalf.
    let (status, body) = fixture(projects[0], "request_pending").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body["request_id"].is_string(), "{body}");
    let history = get(&lead_s, format!("/api/projects/{}/history", projects[0])).await;
    let confirmed = history
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "plan_confirmed")
        .unwrap_or_else(|| panic!("{history}"));
    assert_eq!(confirmed["on_behalf"]["via"], "call", "{history}");

    // An unknown state is refused; an unknown project is a 404.
    let (status, body) = fixture(projects[0], "nonsense").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "unknown_state");
    let (status, _) = fixture(ProjectId::new(), "sent").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
