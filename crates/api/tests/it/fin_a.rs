//! FIN-A: the open ends of the E2E fix round (planning side).

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

struct W {
    h: Harness,
    lead: UserId,
    lead_s: String,
    client_s: String,
    p: ProjectId,
    /// Review A, planned to 4 Dec, no agreed date.
    a: MilestoneId,
    /// Internal, 8 to 9 Dec.
    inner: MilestoneId,
    /// Review B, planned to 8 Dec, agreed 10 Dec; the client is asked for 8 Dec.
    b: MilestoneId,
    /// Review C, planned to 14 Dec, no agreed date.
    c: MilestoneId,
    request: uuid::Uuid,
}

impl W {
    async fn call(
        &self,
        s: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let res = self
            .h
            .call(
                method,
                &format!("/api/projects/{}{path}", self.p),
                Some(s),
                body,
            )
            .await;
        let status = res.status();
        (
            status,
            if status == StatusCode::NO_CONTENT {
                Value::Null
            } else {
                body_json(res).await
            },
        )
    }

    /// The client approves a date-change request.
    async fn decide(&self, request: uuid::Uuid) -> (StatusCode, Value) {
        let res = self
            .h
            .call(
                Method::POST,
                &format!("/api/date-changes/{request}/decide"),
                Some(&self.client_s),
                Some(json!({"approve": true})),
            )
            .await;
        let status = res.status();
        let body = if status == StatusCode::NO_CONTENT {
            Value::Null
        } else {
            body_json(res).await
        };
        (status, body)
    }

    async fn refused(&self, method: Method, path: &str, body: Value) {
        let (code, got) = self.call(&self.lead_s, method, path, Some(body)).await;
        assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY, "{path}: {got}");
        assert_eq!(got["error"], "strands_request", "{path}");
    }
}

async fn world(pool: PgPool) -> W {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let p = s.project(company, "KES-1", "Alpha").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    s.member(
        p,
        riya,
        Some(h.roles.client_lead),
        db::testing::MemberStatus::Active,
    )
    .await
    .unwrap();
    use MilestoneKind::*;
    let a = s
        .milestone(p, 0, "Layout", Review, d(12, 1), d(12, 4))
        .await
        .unwrap();
    let b = s
        .milestone(p, 1, "Lighting", Review, d(12, 5), d(12, 8))
        .await
        .unwrap();
    let inner = s
        .milestone(p, 2, "Comp", Internal, d(12, 8), d(12, 9))
        .await
        .unwrap();
    let c = s
        .milestone(p, 3, "Grade", Review, d(12, 9), d(12, 14))
        .await
        .unwrap();
    s.milestone(p, 4, "Delivery", Delivery, d(12, 15), d(12, 18))
        .await
        .unwrap();
    s.agree(b, d(12, 10)).await.unwrap();
    // A confirmed plan being changed: edits are free, the request still waits (`plan_sent` is
    // the only state where it cannot be approved).
    let (lead_s, client_s) = (h.session_for(lead).await, h.session_for(riya).await);
    let request = sqlx::query_scalar(
        "insert into app.date_change_requests (studio_id, project_id, kind, milestone_id, \
         milestone_name, from_date, to_date, reason, status, requested_by, requested_at) \
         values ($1, $2, 'move', $3, 'Lighting', '2026-12-10', '2026-12-08', 'Earlier launch', \
         'pending', $4, now()) returning id",
    )
    .bind(s.id.as_uuid())
    .bind(p.as_uuid())
    .bind(b.as_uuid())
    .bind(lead.as_uuid())
    .fetch_one(&s.admin)
    .await
    .unwrap();
    W {
        h,
        lead,
        lead_s,
        client_s,
        p,
        a,
        inner,
        b,
        c,
        request,
    }
}

/// CLIENT-13, the rest: no change to another milestone makes the waiting request un-approvable
/// (`dates_out_of_order` on the client's Approve).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn other_milestones_cannot_strand_a_pending_request(pool: PgPool) {
    let w = world(pool).await;
    // The milestone before it, past the date asked about: by an edit and by a drag.
    w.refused(
        Method::PATCH,
        &format!("/milestones/{}", w.a),
        json!({"planned_end": "2026-12-09"}),
    )
    .await;
    w.refused(
        Method::POST,
        "/schedule/change",
        json!({
            "item": {"kind": "milestone", "id": w.a},
            "dates": {"start": "2026-12-01", "end": "2026-12-09"},
            "expected": {"start": "2026-12-01", "end": "2026-12-04", "assignees": []},
            "accept": [],
        }),
    )
    .await;
    // A later milestone that ends before it.
    w.refused(
        Method::PATCH,
        &format!("/milestones/{}", w.c),
        json!({"planned_start": "2026-12-05", "planned_end": "2026-12-07"}),
    )
    .await;
    // An internal one after it that becomes a client review ending before it.
    w.refused(
        Method::PATCH,
        &format!("/milestones/{}", w.inner),
        json!({"kind": "review", "planned_start": "2026-12-05", "planned_end": "2026-12-07"}),
    )
    .await;
    // Put after its successor.
    let (_, list) = w.call(&w.lead_s, Method::GET, "/milestones", None).await;
    let mut ids: Vec<String> = list
        .as_array()
        .unwrap_or_else(|| panic!("{list}"))
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_string())
        .collect();
    let (b, c) = (
        ids.iter().position(|i| *i == w.b.to_string()).unwrap(),
        ids.iter().position(|i| *i == w.c.to_string()).unwrap(),
    );
    ids.swap(b, c);
    w.refused(Method::POST, "/milestones/reorder", json!({"ids": ids}))
        .await;

    // A new client milestone takes a place that leaves the request approvable: added last it would
    // have nothing to do with it, so the Delivery is asked to move first.
    let delivery: uuid::Uuid =
        sqlx::query_scalar("select id from app.milestones where kind = 'delivery'")
            .fetch_one(&w.h.studio.admin)
            .await
            .unwrap();
    w.h.studio
        .agree(MilestoneId(delivery), d(12, 18))
        .await
        .unwrap();
    let delivery_request: uuid::Uuid = sqlx::query_scalar(
        "insert into app.date_change_requests (studio_id, project_id, kind, milestone_id,          milestone_name, from_date, to_date, reason, status, requested_by, requested_at)          values ($1, $2, 'move', $3, 'Delivery', '2026-12-18', '2026-12-22', 'More time',          'pending', $4, now()) returning id",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(w.p.as_uuid())
    .bind(delivery)
    .bind(w.lead.as_uuid())
    .fetch_one(&w.h.studio.admin)
    .await
    .unwrap();
    let (code, got) = w
        .call(
            &w.lead_s,
            Method::POST,
            "/milestones",
            Some(
                json!({"name": "Extra look", "kind": "review", "planned_start": "2026-12-14",
                        "planned_end": "2026-12-16"}),
            ),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{got}");
    let order: Vec<String> =
        sqlx::query_scalar("select name from app.milestones order by position")
            .fetch_all(&w.h.studio.admin)
            .await
            .unwrap();
    assert_eq!(order[4..], ["Extra look", "Delivery"], "{order:?}");
    let (code, got) = w.decide(delivery_request).await;
    assert!(code.is_success(), "{code} {got}");

    // Changes that leave it approvable go through, and then the client's approval works.
    let (code, got) = w
        .call(
            &w.lead_s,
            Method::PATCH,
            &format!("/milestones/{}", w.a),
            Some(json!({"planned_end": "2026-12-07"})),
        )
        .await;
    assert_eq!(code, StatusCode::OK, "{got}");
    let (code, got) = w.decide(w.request).await;
    assert!(code.is_success(), "{code} {got}");
}

/// Two requests that each fit the plan as it is, but not together, are not both put to the
/// client: approving one would strand the other.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_request_must_fit_with_the_first(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
        .bind(w.p.as_uuid())
        .execute(&w.h.studio.admin)
        .await
        .unwrap();
    // A is agreed for 4 Dec; asking for 9 Dec fits B's agreed 10 Dec but not the 8 Dec asked.
    w.h.studio.agree(w.a, d(12, 4)).await.unwrap();
    let ask = |to: &str| json!({"milestone_id": w.a, "kind": "move", "to_date": to, "reason": "More time"});
    w.refused(Method::POST, "/date-changes", ask("2026-12-09"))
        .await;
    let (code, got) = w
        .call(
            &w.lead_s,
            Method::POST,
            "/date-changes",
            Some(ask("2026-12-07")),
        )
        .await;
    assert_eq!(code, StatusCode::CREATED, "{got}");
}
