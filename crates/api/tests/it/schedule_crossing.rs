//! Plan 5 S3: crossing a client date from `POST /api/projects/{id}/schedule/change`: "Ask the
//! client" and "They already agreed: record it", who may make each choice, and the bar
//! extending when the client approves (owner answer 3).
//!
//! `cargo test -p api --test it schedule_crossing::`

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::MemberStatus;
use domain::capability::{Cap, studio_offerable_caps};
use domain::clock::Clock;
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

struct World {
    h: Harness,
    lead: UserId,
    client: UserId,
    project: ProjectId,
    /// Review, 3-10 Dec, client date 12 Dec; the plan is confirmed.
    review: MilestoneId,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let client = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let project = s.project(company, "KES-1", "Alpha").await.unwrap();
    s.member(
        project,
        client,
        Some(h.roles.client_lead),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    let review = new_review(&h, project).await;
    World {
        h,
        lead,
        client,
        project,
        review,
    }
}

async fn new_review(h: &Harness, project: ProjectId) -> MilestoneId {
    let review = h
        .studio
        .milestone(
            project,
            0,
            "Layout review",
            MilestoneKind::Review,
            d(12, 3),
            d(12, 10),
        )
        .await
        .unwrap();
    h.studio.agree(review, d(12, 12)).await.unwrap();
    sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
        .bind(project.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    review
}

/// Move the review's end to 14 Dec, past its client date, with `crossing`.
fn past(m: MilestoneId, crossing: Value) -> Value {
    let mut body = json!({
        "item": { "kind": "milestone", "id": m },
        "dates": { "start": "2026-12-03", "end": "2026-12-14" },
        "expected": { "start": "2026-12-03", "end": "2026-12-10", "assignees": [] },
        "accept": [],
    });
    if !crossing.is_null() {
        body["crossing"] = crossing;
    }
    body
}

fn ask() -> Value {
    json!({ "mode": "ask", "reason": "The lighting needs two more days" })
}

fn record() -> Value {
    json!({ "mode": "record", "agreed": { "via": "call", "agreed_on": "2026-11-30", "note": "Agreed on the Monday call" } })
}

async fn post(h: &Harness, session: &str, project: ProjectId, body: Value) -> (StatusCode, Value) {
    let res = h
        .call(
            Method::POST,
            &format!("/api/projects/{project}/schedule/change"),
            Some(session),
            Some(body),
        )
        .await;
    let status = res.status();
    (status, body_json(res).await)
}

/// (planned_start, planned_end, agreed_date)
async fn stored(h: &Harness, m: MilestoneId) -> (NaiveDate, NaiveDate, Option<NaiveDate>) {
    sqlx::query_as(
        "select planned_start, planned_end, agreed_date from app.milestones where id = $1",
    )
    .bind(m.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

async fn count(h: &Harness, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

async fn untouched(w: &World) {
    assert_eq!(
        stored(&w.h, w.review).await,
        (d(12, 3), d(12, 10), Some(d(12, 12)))
    );
    assert_eq!(
        count(&w.h, "select count(*) from app.date_change_requests").await,
        0
    );
    assert_eq!(
        count(&w.h, "select count(*) from app.on_behalf_records").await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ask_and_record_answer_what_happened(pool: PgPool) {
    let w = world(pool).await;
    let session = w.h.session_for(w.lead).await;
    // Asking: a request, the bar stays.
    let (status, res) = post(&w.h, &session, w.project, past(w.review, ask())).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "applied");
    assert!(res["requested"].is_string(), "{res}");
    assert!(res.get("recorded").is_none_or(Value::is_null), "{res}");
    assert_eq!(
        stored(&w.h, w.review).await,
        (d(12, 3), d(12, 10), Some(d(12, 12)))
    );
    // A second ask while that one waits: refused.
    let (status, res) = post(&w.h, &session, w.project, past(w.review, ask())).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{res}");
    assert_eq!(res["error"], "request_pending");

    // Recording, on a second review: the client date and the bar move together.
    let other =
        w.h.studio
            .milestone(
                w.project,
                1,
                "Look review",
                MilestoneKind::Review,
                d(12, 13),
                d(12, 15),
            )
            .await
            .unwrap();
    w.h.studio.agree(other, d(12, 16)).await.unwrap();
    let mut body = past(other, record());
    body["dates"] = json!({ "start": "2026-12-14", "end": "2026-12-17" });
    body["expected"] = json!({ "start": "2026-12-13", "end": "2026-12-15", "assignees": [] });
    let (status, res) = post(&w.h, &session, w.project, body).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "applied");
    assert!(res["recorded"].is_string(), "{res}");
    assert_eq!(
        stored(&w.h, other).await,
        (d(12, 14), d(12, 17), Some(d(12, 17)))
    );
    // The client reads the agreement's note as the reason.
    let reason: String =
        sqlx::query_scalar("select reason from app.date_change_requests where milestone_id = $1")
            .bind(other.as_uuid())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(reason, "Agreed on the Monday call");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bad_choices_are_refused_before_anything_is_written(pool: PgPool) {
    let w = world(pool).await;
    let session = w.h.session_for(w.lead).await;
    for (crossing, code) in [
        (json!({ "mode": "ask", "reason": "   " }), "invalid_reason"),
        (
            json!({ "mode": "ask", "reason": "x".repeat(501) }),
            "invalid_reason",
        ),
        (
            json!({ "mode": "record", "agreed": { "via": "call", "agreed_on": "2026-12-05", "note": "Later" } }),
            "agreed_in_future",
        ),
        (
            json!({ "mode": "record", "agreed": { "via": "call", "agreed_on": "2026-11-30", "note": "" } }),
            "agreement_note_required",
        ),
    ] {
        let (status, res) = post(&w.h, &session, w.project, past(w.review, crossing.clone())).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{crossing}: {res}"
        );
        assert_eq!(res["error"], code, "{crossing}");
    }
    // A mode that does not exist (no "force") is a bad request.
    let (status, _) = post(
        &w.h,
        &session,
        w.project,
        past(w.review, json!({ "mode": "force" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    untouched(&w).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn crossing_needs_the_capabilities(pool: PgPool) {
    let w = world(pool).await;
    let s = w.h.studio.clone();
    let without = |drop: &'static [Cap]| {
        studio_offerable_caps()
            .into_iter()
            .filter(|c| !drop.contains(c))
            .collect::<Vec<_>>()
    };
    // A lead who may ask but not record.
    let asks = s
        .role(
            Side::Studio,
            "Planner",
            Some(ProjectScope::All),
            &without(&[Cap::ClientDecisionRecord]),
        )
        .await
        .unwrap();
    let planner = s.staff("Pia", "pia@xperie.nz", asks).await.unwrap();
    let session = w.h.session_for(planner).await;
    let (status, res) = post(&w.h, &session, w.project, past(w.review, Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["crossing"]["can_request"], true);
    assert_eq!(res["crossing"]["can_record"], false);
    let (status, res) = post(&w.h, &session, w.project, past(w.review, record())).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a forced record: {res}");
    assert_eq!(res, json!({ "error": "not_found" }));
    untouched(&w).await;

    // A lead who may neither ask nor record.
    let neither = s
        .role(
            Side::Studio,
            "Scheduler",
            Some(ProjectScope::All),
            &without(&[Cap::ClientDecisionRecord, Cap::DateChangeRequest]),
        )
        .await
        .unwrap();
    let scheduler = s.staff("Sam", "sam@xperie.nz", neither).await.unwrap();
    let session = w.h.session_for(scheduler).await;
    let (status, res) = post(&w.h, &session, w.project, past(w.review, Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["crossing"]["can_request"], false);
    assert_eq!(res["crossing"]["can_record"], false);
    for choice in [ask(), record()] {
        let (status, _) = post(&w.h, &session, w.project, past(w.review, choice)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    untouched(&w).await;
}

/// Round 7 (5.8, owner B19): asking the client for a new date and recording that they agreed
/// are the project's Lead's. Omar, on the project with a role that holds both powers but neither
/// its creator nor its contact, sees the crossing and may do neither (`{crossing: ask}` and
/// `record` are 404, nothing is written); Ari, who created it with the same role, may do both.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_colleague_sees_the_crossing_but_cannot_ask_or_record(pool: PgPool) {
    let w = world(pool).await;
    let s = w.h.studio.clone();
    let planner = s
        .role(
            Side::Studio,
            "Planner",
            Some(ProjectScope::Assigned),
            &[
                Cap::ProjectView,
                Cap::ScheduleViewAll,
                Cap::ScheduleEdit,
                Cap::MilestoneEdit,
                Cap::TaskEdit,
                Cap::TaskAssign,
                Cap::DateChangeRequest,
                Cap::ClientDecisionRecord,
            ],
        )
        .await
        .unwrap();
    let ari = s.staff("Ari", "ari@xperie.nz", planner).await.unwrap();
    let omar = s.staff("Omar", "omar@xperie.nz", planner).await.unwrap();
    for u in [ari, omar] {
        s.assign(w.project, u).await.unwrap();
    }
    sqlx::query("update app.projects set created_by = $2 where id = $1")
        .bind(w.project.as_uuid())
        .bind(ari.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();

    let omar_s = w.h.session_for(omar).await;
    let (status, res) = post(&w.h, &omar_s, w.project, past(w.review, Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(
        (
            &res["crossing"]["can_request"],
            &res["crossing"]["can_record"]
        ),
        (&json!(false), &json!(false)),
        "{res}"
    );
    for choice in [ask(), record()] {
        let (status, res) = post(&w.h, &omar_s, w.project, past(w.review, choice)).await;
        assert_eq!(
            (status, res),
            (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
        );
    }
    untouched(&w).await;

    let ari_s = w.h.session_for(ari).await;
    let (status, res) = post(&w.h, &ari_s, w.project, past(w.review, Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(
        (
            &res["crossing"]["can_request"],
            &res["crossing"]["can_record"]
        ),
        (&json!(true), &json!(true)),
        "{res}"
    );
    untouched(&w).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_and_client_get_404(pool: PgPool) {
    let w = world(pool).await;
    let artist =
        w.h.studio
            .staff("Arjun", "arjun@xperie.nz", w.h.roles.artist)
            .await
            .unwrap();
    w.h.studio.assign(w.project, artist).await.unwrap();
    for who in [artist, w.client] {
        let session = w.h.session_for(who).await;
        for choice in [Value::Null, ask(), record()] {
            let (status, res) = post(&w.h, &session, w.project, past(w.review, choice)).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{res}");
            assert_eq!(res, json!({ "error": "not_found" }));
        }
    }
    untouched(&w).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_record(pool: PgPool) {
    let w = world(pool).await;
    let admin = w.h.admin_user().await;
    let token = auth::session::SessionToken::generate().unwrap();
    let now = w.h.clock.now();
    db::sessions::create(
        &w.h.db.app,
        db::sessions::NewSession {
            studio_id: w.h.studio.id,
            user_id: admin,
            token_hash: &token.hash(),
            now,
            expires_at: now + auth::session::session_ttl(),
            user_agent: None,
            preview_target: Some(w.lead),
        },
    )
    .await
    .unwrap();
    for choice in [ask(), record()] {
        let (status, res) = post(&w.h, &token.encode(), w.project, past(w.review, choice)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{res}");
        assert_eq!(res["error"], "preview_read_only");
    }
    untouched(&w).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_client_login_project_can_record(pool: PgPool) {
    let w = world(pool).await;
    // A project whose client has nobody in the portal: the studio records their agreement.
    let company = w.h.studio.client_company("Offline Co").await.unwrap();
    let project =
        w.h.studio
            .project(company, "OFF-1", "Offline")
            .await
            .unwrap();
    let review = new_review(&w.h, project).await;
    let session = w.h.session_for(w.lead).await;
    let (status, res) = post(&w.h, &session, project, past(review, Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["crossing"]["can_record"], true);
    let (status, res) = post(&w.h, &session, project, past(review, record())).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(
        stored(&w.h, review).await,
        (d(12, 3), d(12, 14), Some(d(12, 14)))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn crossing_info_is_studio_only(pool: PgPool) {
    let w = world(pool).await;
    let session = w.h.session_for(w.lead).await;
    let (status, res) = post(&w.h, &session, w.project, past(w.review, Value::Null)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    // Exactly the studio's fields, nothing about the client's people.
    let mut keys: Vec<&str> = res["crossing"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "agreed",
            "can_record",
            "can_request",
            "milestone",
            "milestone_name",
            "wanted",
            "wanted_span"
        ]
    );
    // A client of the project, signed in, never reaches it.
    let client = w.h.session_for(w.client).await;
    let (status, _) = post(&w.h, &client, w.project, past(w.review, Value::Null)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_approval_extends_the_bar(pool: PgPool) {
    let w = world(pool).await;
    let session = w.h.session_for(w.lead).await;
    let (status, res) = post(&w.h, &session, w.project, past(w.review, ask())).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    let id = res["requested"].as_str().unwrap().to_string();
    // The client approves in the portal: the client date moves, and the bar follows it.
    let client = w.h.session_for(w.client).await;
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/date-changes/{id}/decide"),
            Some(&client),
            Some(json!({ "approve": true })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        stored(&w.h, w.review).await,
        (d(12, 3), d(12, 14), Some(d(12, 14)))
    );

    // Recorded for the client on the project page: the same.
    let other =
        w.h.studio
            .milestone(
                w.project,
                1,
                "Look review",
                MilestoneKind::Review,
                d(12, 15),
                d(12, 16),
            )
            .await
            .unwrap();
    w.h.studio.agree(other, d(12, 18)).await.unwrap();
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/projects/{}/date-changes", w.project),
            Some(&session),
            Some(json!({ "milestone_id": other, "to_date": "2026-12-20", "reason": "More time" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let id = body_json(res).await["id"].as_str().unwrap().to_string();
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/date-changes/{id}/record-decision"),
            Some(&session),
            Some(json!({ "approve": true, "agreed": record()["agreed"] })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        stored(&w.h, other).await,
        (d(12, 15), d(12, 20), Some(d(12, 20)))
    );

    // A declined request changes nothing.
    let third =
        w.h.studio
            .milestone(
                w.project,
                2,
                "Final review",
                MilestoneKind::Review,
                d(12, 21),
                d(12, 22),
            )
            .await
            .unwrap();
    w.h.studio.agree(third, d(12, 23)).await.unwrap();
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/projects/{}/date-changes", w.project),
            Some(&session),
            Some(json!({ "milestone_id": third, "to_date": "2026-12-28", "reason": "More time" })),
        )
        .await;
    let id = body_json(res).await["id"].as_str().unwrap().to_string();
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/date-changes/{id}/decide"),
            Some(&client),
            Some(json!({ "approve": false })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        stored(&w.h, third).await,
        (d(12, 21), d(12, 22), Some(d(12, 23)))
    );
}
