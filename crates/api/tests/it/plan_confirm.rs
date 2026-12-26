//! Sending and confirming the plan, date changes, delay flags and the studio note over HTTP
//! (Task 9). Runs under a real `xp_app` login with a `FixedClock` at Tue 2026-12-01 09:00 UTC.

use crate::common::*;
use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::{MemberStatus, NewVersion};
use domain::clock::Clock;
use domain::ids::{ClientCompanyId, MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

struct World {
    h: Harness,
    company: ClientCompanyId,
    p1: ProjectId,
    p2: ProjectId,
    lena: UserId,
    arun: UserId,
    asha_s: String,
    lena_s: String,
    arun_s: String,
    riya_s: String,
    /// Milestones of P1 made with fixtures: internal (Dec 1-5), review (6-10), delivery (11-15).
    internal: MilestoneId,
    review: MilestoneId,
    delivery: MilestoneId,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let arun = h
        .studio
        .staff("Arun", "arun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let p1 = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let p2 = h.studio.project(company, "KES-2", "Beta").await.unwrap();
    h.studio.assign(p1, arun).await.unwrap();
    let riya = h
        .studio
        .client(company, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(p1, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let internal = h
        .studio
        .milestone(
            p1,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let review = h
        .studio
        .milestone(
            p1,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(12, 6),
            d(12, 10),
        )
        .await
        .unwrap();
    let delivery = h
        .studio
        .milestone(
            p1,
            2,
            "Final delivery",
            MilestoneKind::Delivery,
            d(12, 11),
            d(12, 15),
        )
        .await
        .unwrap();
    World {
        asha_s: h.session_for(asha).await,
        lena_s: h.session_for(lena).await,
        arun_s: h.session_for(arun).await,
        riya_s: h.session_for(riya).await,
        h,
        company,
        p1,
        p2,
        lena,
        arun,
        internal,
        review,
        delivery,
    }
}

async fn call(
    w: &World,
    method: Method,
    uri: &str,
    s: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let res = w.h.call(method, uri, Some(s), body).await;
    (res.status(), body_json(res).await)
}

fn not_found() -> (StatusCode, Value) {
    (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
}

fn refused(code: &str) -> (StatusCode, Value) {
    (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code }))
}

fn ms_uri(w: &World, id: MilestoneId) -> String {
    format!("/api/projects/{}/milestones/{}", w.p1, id)
}

async fn scalar_i64(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

fn plan_uri(w: &World, tail: &str) -> String {
    format!("/api/projects/{}/plan{tail}", w.p1)
}

fn project_uri(w: &World) -> String {
    format!("/api/projects/{}", w.p1)
}

async fn send_plan(w: &World) -> (StatusCode, Value) {
    call(w, Method::POST, &plan_uri(w, "/send"), &w.lena_s, None).await
}

async fn confirm_plan(w: &World, s: &str, version: i64) -> (StatusCode, Value) {
    call(
        w,
        Method::POST,
        &plan_uri(w, "/confirm"),
        s,
        Some(json!({ "version": version })),
    )
    .await
}

/// Send and confirm through the API (agreed dates: review Dec 10, delivery Dec 15).
async fn confirm_via_api(w: &World) {
    assert_eq!(send_plan(w).await.0, StatusCode::OK);
    assert_eq!(confirm_plan(w, &w.riya_s, 1).await.0, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_then_client_confirm_locks_dates(pool: PgPool) {
    let w = world(pool).await;
    let (status, plan) = call(&w, Method::GET, &plan_uri(&w, ""), &w.lena_s, None).await;
    assert_eq!(
        (
            status,
            plan["plan_status"].as_str(),
            plan["ever_sent"].as_bool()
        ),
        (StatusCode::OK, Some("draft"), Some(false))
    );
    // Draft plans are invisible to the client.
    let (_, seen) = call(&w, Method::GET, &plan_uri(&w, ""), &w.riya_s, None).await;
    assert_eq!(seen, json!({ "plan_status": "draft" }));

    let (status, sent) = send_plan(&w).await;
    assert_eq!(
        (
            status,
            sent["version"].as_i64(),
            sent["warnings"].as_array().map(Vec::len)
        ),
        (StatusCode::OK, Some(1), Some(0))
    );
    let (_, seen) = call(&w, Method::GET, &plan_uri(&w, ""), &w.riya_s, None).await;
    assert_eq!(seen["plan_status"], "sent");
    assert_eq!(seen["snapshot"]["version"], 1);
    let (_, project) = call(&w, Method::GET, &project_uri(&w), &w.riya_s, None).await;
    assert_eq!(
        (project["turn"].as_str(), project["stage"].as_str()),
        (Some("client"), Some("setting_up"))
    );

    let (status, done) = confirm_plan(&w, &w.riya_s, 1).await;
    assert_eq!((status, done), (StatusCode::OK, json!({ "locked": 2 })));
    let (_, list) = call(
        &w,
        Method::GET,
        &format!("{}/milestones", project_uri(&w)),
        &w.riya_s,
        None,
    )
    .await;
    let agreed: Vec<(&str, bool)> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|m| (m["name"].as_str().unwrap(), m["agreed"].as_bool().unwrap()))
        .collect();
    assert_eq!(
        agreed,
        vec![
            ("Modelling", false),
            ("Layout review", true),
            ("Final delivery", true)
        ]
    );
    let (_, project) = call(&w, Method::GET, &project_uri(&w), &w.riya_s, None).await;
    assert_eq!(
        (
            project["stage"].as_str(),
            project["turn"].as_str(),
            project["delivery_date"].as_str()
        ),
        (Some("in_production"), Some("studio"), Some("2026-12-15"))
    );
    let (_, plan) = call(&w, Method::GET, &plan_uri(&w, ""), &w.lena_s, None).await;
    assert_eq!(plan["snapshot"]["confirmed_by"]["name"], "Riya");
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.audit_events where action in ('plan.sent', 'plan.confirmed')"
        )
        .await,
        2
    );
    // Confirming again is a conflict that changes nothing.
    assert_eq!(
        confirm_plan(&w, &w.riya_s, 1).await,
        (
            StatusCode::CONFLICT,
            json!({ "error": "already_confirmed" })
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn confirming_a_withdrawn_plan_is_refused(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(send_plan(&w).await.0, StatusCode::OK);
    let (status, body) = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.review),
        &w.lena_s,
        Some(json!({ "planned_end": "2026-12-09" })),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::OK, json!({ "plan_status": "draft" }))
    );
    assert_eq!(
        confirm_plan(&w, &w.riya_s, 1).await,
        (StatusCode::CONFLICT, json!({ "error": "plan_changed" }))
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.milestones where agreed_date is not null"
        )
        .await,
        0
    );
    // The lead sees the banner state: Draft, but sent before.
    let (_, plan) = call(&w, Method::GET, &plan_uri(&w, ""), &w.lena_s, None).await;
    assert_eq!(
        (plan["plan_status"].as_str(), plan["ever_sent"].as_bool()),
        (Some("draft"), Some(true))
    );
    assert_eq!(
        confirm_plan(&w, &w.riya_s, 2).await,
        (StatusCode::CONFLICT, json!({ "error": "not_sent" }))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_refusals_and_who_may_send(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(
        call(&w, Method::POST, &plan_uri(&w, "/send"), &w.arun_s, None).await,
        not_found()
    );
    assert_eq!(
        call(&w, Method::POST, &plan_uri(&w, "/send"), &w.riya_s, None).await,
        not_found()
    );
    sqlx::query("delete from app.milestones where id = $1")
        .bind(w.delivery.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(send_plan(&w).await, refused("delivery_required"));
    w.h.studio
        .milestone(
            w.p1,
            5,
            "Final delivery",
            MilestoneKind::Delivery,
            d(12, 1),
            d(12, 3),
        )
        .await
        .unwrap();
    assert_eq!(send_plan(&w).await, refused("dates_out_of_order"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_warns_about_non_working_days_and_holidays_but_still_sends(pool: PgPool) {
    let w = world(pool).await;
    // Dec 13 2026 is a Sunday; make the review's date a holiday as well.
    sqlx::query("update app.milestones set planned_end = '2026-12-13' where id = $1")
        .bind(w.delivery.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    sqlx::query("insert into app.holidays (studio_id, on_date, name) values ($1, '2026-12-10', 'Local holiday')")
        .bind(w.h.studio.id.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let (status, sent) = send_plan(&w).await;
    assert_eq!(status, StatusCode::OK, "warnings never block");
    let reasons: Vec<(&str, &str)> = sent["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| (x["name"].as_str().unwrap(), x["reason"].as_str().unwrap()))
        .collect();
    assert_eq!(
        reasons,
        vec![
            ("Layout review", "holiday"),
            ("Final delivery", "non_working_day")
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_plan_view_has_no_internal_fields(pool: PgPool) {
    let w = world(pool).await;
    w.h.studio
        .task(w.review, 0, "Blocking", d(12, 6), d(12, 8), Some(w.arun))
        .await
        .unwrap();
    confirm_via_api(&w).await;
    let (status, plan) = call(&w, Method::GET, &plan_uri(&w, ""), &w.riya_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let text = plan.to_string();
    for secret in [
        "Blocking",
        "Arun",
        "assignee",
        "tasks",
        "confirmed_by",
        "sent_by",
        "ever_sent",
        "Lena",
    ] {
        assert!(!text.contains(secret), "client plan leaks {secret}: {text}");
    }
    let milestones = plan["snapshot"]["milestones"].as_array().unwrap();
    let internal = milestones.iter().find(|m| m["kind"] == "internal").unwrap();
    assert!(
        internal.get("start_date").is_none() && internal.get("due_date").is_none(),
        "internal milestones carry no dates: {internal}"
    );
    let review = milestones.iter().find(|m| m["kind"] == "review").unwrap();
    assert_eq!(review["due_date"], "2026-12-10");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reviewer_without_plan_confirm_and_uninvited_clients_get_404(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(send_plan(&w).await.0, StatusCode::OK);
    let dev =
        w.h.studio
            .client(w.company, "Dev", "dev@kestrel.com")
            .await
            .unwrap();
    w.h.studio
        .member(
            w.p1,
            dev,
            Some(w.h.roles.client_reviewer),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    let dev_s = w.h.session_for(dev).await;
    assert_eq!(confirm_plan(&w, &dev_s, 1).await, not_found());
    // Same company, never invited to this project: identical to an unknown project.
    let omar =
        w.h.studio
            .client(w.company, "Omar", "omar@kestrel.com")
            .await
            .unwrap();
    w.h.studio
        .member(
            w.p2,
            omar,
            Some(w.h.roles.client_lead),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    let omar_s = w.h.session_for(omar).await;
    let hidden = call(&w, Method::GET, &plan_uri(&w, ""), &omar_s, None).await;
    let unknown = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/plan", Uuid::now_v7()),
        &omar_s,
        None,
    )
    .await;
    assert_eq!(hidden, not_found());
    assert_eq!(hidden, unknown);
    assert_eq!(confirm_plan(&w, &omar_s, 1).await, not_found());
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.milestones where agreed_date is not null"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn date_change_flow_end_to_end(pool: PgPool) {
    let w = world(pool).await;
    confirm_via_api(&w).await;
    let list_uri = format!("{}/date-changes", project_uri(&w));
    let (status, created) = call(&w, Method::POST, &list_uri, &w.lena_s, Some(json!({ "milestone_id": w.review.as_uuid(), "to_date": "2026-12-12", "reason": "Assets arrived late" }))).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap().to_string();
    // While pending: the old date stands, the project is at risk and waits on the client.
    let (_, project) = call(&w, Method::GET, &project_uri(&w), &w.lena_s, None).await;
    assert_eq!(
        (
            project["health"].as_str(),
            project["turn"].as_str(),
            project["stage"].as_str()
        ),
        (Some("at_risk"), Some("client"), Some("with_client"))
    );
    // Why, as data; the client reads nothing of it (owner answer 5).
    assert_eq!(
        project["health_reason"],
        json!({
            "code": "date_change_waiting",
            "milestone_id": w.review.as_uuid(),
            "milestone_name": "Layout review",
            "asked_date": "2026-12-12",
        })
    );
    let (_, seen) = call(&w, Method::GET, &project_uri(&w), &w.riya_s, None).await;
    assert!(
        seen.get("health").is_none() && !seen.to_string().contains("risk"),
        "{seen}"
    );
    let (_, ms) = call(
        &w,
        Method::GET,
        &format!("{}/milestones", project_uri(&w)),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(ms[1]["due_date"], "2026-12-10");
    // The client sees the request without who raised it; the studio sees who.
    let (_, seen) = call(&w, Method::GET, &list_uri, &w.riya_s, None).await;
    assert_eq!(
        (seen[0]["reason"].as_str(), seen[0]["status"].as_str()),
        (Some("Assets arrived late"), Some("pending"))
    );
    assert!(seen[0].get("requested_by").is_none() && !seen.to_string().contains("Lena"));
    let (_, seen) = call(&w, Method::GET, &list_uri, &w.lena_s, None).await;
    assert_eq!(seen[0]["requested_by"]["name"], "Lena");
    // A second request for the same milestone while one is pending is a conflict.
    assert_eq!(
        call(&w, Method::POST, &list_uri, &w.lena_s, Some(json!({ "milestone_id": w.review.as_uuid(), "to_date": "2026-12-14", "reason": "again" }))).await,
        (StatusCode::CONFLICT, json!({ "error": "request_pending" }))
    );
    let decide = format!("/api/date-changes/{id}/decide");
    let (status, _) = call(
        &w,
        Method::POST,
        &decide,
        &w.riya_s,
        Some(json!({ "approve": true, "note": "Fine" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, ms) = call(
        &w,
        Method::GET,
        &format!("{}/milestones", project_uri(&w)),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(ms[1]["due_date"], "2026-12-12");
    let (_, project) = call(&w, Method::GET, &project_uri(&w), &w.lena_s, None).await;
    assert_eq!(
        (project["health"].as_str(), project["turn"].as_str()),
        (Some("on_track"), Some("studio"))
    );
    assert_eq!(
        call(
            &w,
            Method::POST,
            &decide,
            &w.riya_s,
            Some(json!({ "approve": false }))
        )
        .await,
        (StatusCode::CONFLICT, json!({ "error": "already_decided" }))
    );
    assert_eq!(scalar_i64(&w, "select count(*) from app.audit_events where action in ('date_change.requested', 'date_change.approved')").await, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn decline_keeps_the_date_and_withdraw_works(pool: PgPool) {
    let w = world(pool).await;
    confirm_via_api(&w).await;
    let list_uri = format!("{}/date-changes", project_uri(&w));
    let mk = |to: &'static str| json!({ "milestone_id": w.review.as_uuid(), "to_date": to, "reason": "Assets late" });
    let (_, first) = call(
        &w,
        Method::POST,
        &list_uri,
        &w.lena_s,
        Some(mk("2026-12-12")),
    )
    .await;
    let first = first["id"].as_str().unwrap().to_string();
    let (status, _) = call(
        &w,
        Method::POST,
        &format!("/api/date-changes/{first}/decide"),
        &w.riya_s,
        Some(json!({ "approve": false })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, ms) = call(
        &w,
        Method::GET,
        &format!("{}/milestones", project_uri(&w)),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(ms[1]["due_date"], "2026-12-10");
    let (_, second) = call(
        &w,
        Method::POST,
        &list_uri,
        &w.lena_s,
        Some(mk("2026-12-13")),
    )
    .await;
    let second = second["id"].as_str().unwrap().to_string();
    let (status, _) = call(
        &w,
        Method::POST,
        &format!("/api/date-changes/{second}/withdraw"),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        call(
            &w,
            Method::POST,
            &format!("/api/date-changes/{second}/withdraw"),
            &w.lena_s,
            None
        )
        .await,
        (StatusCode::CONFLICT, json!({ "error": "already_decided" }))
    );
    // Rule codes.
    let rules = [
        (
            json!({ "milestone_id": w.internal.as_uuid(), "to_date": "2026-12-09", "reason": "x" }),
            "not_agreed",
        ),
        (
            json!({ "milestone_id": w.review.as_uuid(), "to_date": "2026-12-10", "reason": "x" }),
            "same_date",
        ),
        (
            json!({ "milestone_id": w.review.as_uuid(), "to_date": "2026-12-09", "reason": "x" }),
            "earlier_than_planned_end",
        ),
        (
            json!({ "milestone_id": w.review.as_uuid(), "to_date": "2026-12-12", "reason": " " }),
            "invalid_reason",
        ),
    ];
    for (body, code) in rules {
        assert_eq!(
            call(&w, Method::POST, &list_uri, &w.lena_s, Some(body)).await,
            refused(code),
            "{code}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn clients_and_artists_cannot_raise_date_changes_and_strangers_cannot_decide(pool: PgPool) {
    let w = world(pool).await;
    confirm_via_api(&w).await;
    let list_uri = format!("{}/date-changes", project_uri(&w));
    let body =
        json!({ "milestone_id": w.review.as_uuid(), "to_date": "2026-12-12", "reason": "mine" });
    for s in [&w.riya_s, &w.arun_s] {
        assert_eq!(
            call(&w, Method::POST, &list_uri, s, Some(body.clone())).await,
            not_found()
        );
    }
    let (_, created) = call(&w, Method::POST, &list_uri, &w.lena_s, Some(body)).await;
    let decide = format!(
        "/api/date-changes/{}/decide",
        created["id"].as_str().unwrap()
    );
    // The studio cannot approve its own request; an unknown id looks the same.
    assert_eq!(
        call(
            &w,
            Method::POST,
            &decide,
            &w.lena_s,
            Some(json!({ "approve": true }))
        )
        .await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::POST,
            &format!("/api/date-changes/{}/decide", Uuid::now_v7()),
            &w.riya_s,
            Some(json!({ "approve": true }))
        )
        .await,
        not_found()
    );
    // A client of another project cannot decide it either.
    let omar =
        w.h.studio
            .client(w.company, "Omar", "omar@kestrel.com")
            .await
            .unwrap();
    w.h.studio
        .member(
            w.p2,
            omar,
            Some(w.h.roles.client_lead),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    let omar_s = w.h.session_for(omar).await;
    assert_eq!(
        call(
            &w,
            Method::POST,
            &decide,
            &omar_s,
            Some(json!({ "approve": true }))
        )
        .await,
        not_found()
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.date_change_requests where status = 'pending'"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delay_flags_are_studio_only(pool: PgPool) {
    let w = world(pool).await;
    let uri = format!("{}/delay-flags", project_uri(&w));
    let (status, created) = call(&w, Method::POST, &uri, &w.lena_s, Some(json!({ "milestone_id": w.review.as_uuid(), "expected_on": "2026-12-02", "arrived_on": "2026-12-04", "note": "Feedback two days late" }))).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, list) = call(&w, Method::GET, &uri, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (
            list[0]["days_late"].as_i64(),
            list[0]["source"].as_str(),
            list[0]["milestone_name"].as_str()
        ),
        (Some(2), Some("manual"), Some("Layout review"))
    );
    for s in [&w.riya_s, &w.arun_s] {
        assert_eq!(call(&w, Method::GET, &uri, s, None).await, not_found());
        assert_eq!(
            call(
                &w,
                Method::POST,
                &uri,
                s,
                Some(json!({ "expected_on": "2026-12-02", "arrived_on": "2026-12-04" }))
            )
            .await,
            not_found()
        );
    }
    assert_eq!(
        call(
            &w,
            Method::POST,
            &uri,
            &w.lena_s,
            Some(json!({ "expected_on": "2026-12-04", "arrived_on": "2026-12-04" }))
        )
        .await,
        refused("not_late")
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.audit_events where action = 'delay_flag.created'"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_note_is_posted_cleared_and_shown_to_the_client(pool: PgPool) {
    let w = world(pool).await;
    let uri = format!("{}/note", project_uri(&w));
    let (status, _) = call(
        &w,
        Method::PUT,
        &uri,
        &w.lena_s,
        Some(json!({ "body": "Render queue is busy this week" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, project) = call(&w, Method::GET, &project_uri(&w), &w.riya_s, None).await;
    assert_eq!(
        project["studio_note"]["body"],
        "Render queue is busy this week"
    );
    let (status, _) = call(
        &w,
        Method::PUT,
        &uri,
        &w.lena_s,
        Some(json!({ "body": "" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, project) = call(&w, Method::GET, &project_uri(&w), &w.riya_s, None).await;
    assert!(project.get("studio_note").is_none());
    assert_eq!(
        call(
            &w,
            Method::PUT,
            &uri,
            &w.lena_s,
            Some(json!({ "body": "x".repeat(201) }))
        )
        .await,
        refused("invalid_note")
    );
    assert_eq!(
        call(
            &w,
            Method::PUT,
            &uri,
            &w.riya_s,
            Some(json!({ "body": "hi" }))
        )
        .await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::PUT,
            &uri,
            &w.arun_s,
            Some(json!({ "body": "hi" }))
        )
        .await,
        not_found()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_write_planning(pool: PgPool) {
    let w = world(pool).await;
    confirm_via_api(&w).await;
    // The Admin previews as the Lead.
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
    let before = scalar_i64(&w, "select count(*) from app.audit_events").await;
    let denied = (
        StatusCode::FORBIDDEN,
        json!({ "error": "preview_read_only" }),
    );
    let writes = [
        (Method::POST, plan_uri(&w, "/send"), None),
        (
            Method::PUT,
            format!("{}/note", project_uri(&w)),
            Some(json!({ "body": "hi" })),
        ),
        (
            Method::POST,
            format!("{}/date-changes", project_uri(&w)),
            Some(
                json!({ "milestone_id": w.review.as_uuid(), "to_date": "2026-12-12", "reason": "x" }),
            ),
        ),
        (
            Method::PATCH,
            ms_uri(&w, w.review),
            Some(json!({ "name": "x" })),
        ),
        (
            Method::POST,
            format!("{}/delay-flags", project_uri(&w)),
            Some(json!({ "expected_on": "2026-12-02", "arrived_on": "2026-12-04" })),
        ),
        (
            Method::POST,
            "/api/projects".to_string(),
            Some(json!({ "company_id": w.company.as_uuid(), "code": "NEW", "name": "n" })),
        ),
    ];
    for (method, uri, body) in writes {
        assert_eq!(
            call(&w, method.clone(), &uri, &preview, body).await,
            denied,
            "{method} {uri}"
        );
    }
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.audit_events").await,
        before,
        "nothing written, nothing audited"
    );
    // Reads still work.
    assert_eq!(
        call(&w, Method::GET, &plan_uri(&w, ""), &preview, None)
            .await
            .0,
        StatusCode::OK
    );
}

// ---------------------------------------------------------------------------------------------
// People on a project (QA blocker E-1: no screen could put a client on a project)
// ---------------------------------------------------------------------------------------------

fn people_uri(w: &World) -> String {
    format!("/api/projects/{}/people", w.p1)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_studio_sees_who_is_on_a_project_and_can_invite_and_remove_them(pool: PgPool) {
    let w = world(pool).await;
    let (status, people) = call(&w, Method::GET, &people_uri(&w), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{people}");
    let riya = &people["people"][0];
    assert_eq!(
        (
            riya["name"].as_str(),
            riya["status"].as_str(),
            riya["email"].as_str()
        ),
        (Some("Riya"), Some("active"), Some("riya@kestrel.com"))
    );
    let roles: Vec<&str> = people["roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert!(
        roles.contains(&"Client lead") && roles.contains(&"Client reviewer"),
        "{roles:?}"
    );
    let lead_role = people["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["name"] == "Client lead")
        .unwrap()["id"]
        .clone();

    // Invite a second client lead through the existing route; they then show as invited with an invitation.
    let (status, _) = call(
        &w,
        Method::POST,
        &format!("/api/projects/{}/invitations", w.p1),
        &w.lena_s,
        Some(json!({ "display_name": "Dev", "email": "dev@kestrel.com", "role_id": lead_role })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, people) = call(&w, Method::GET, &people_uri(&w), &w.lena_s, None).await;
    let dev = people["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Dev")
        .unwrap()
        .clone();
    assert_eq!(dev["status"], "invited");
    assert!(dev["invitation_id"].is_string() && dev["invitation_expires_at"].is_string());

    // Remove them: gone from the list, invitation withdrawn, audited.
    let uri = format!("{}/{}", people_uri(&w), dev["user_id"].as_str().unwrap());
    let (status, _) = call(&w, Method::DELETE, &uri, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, people) = call(&w, Method::GET, &people_uri(&w), &w.lena_s, None).await;
    assert!(
        people["people"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["name"] != "Dev")
    );
    assert_eq!(scalar_i64(&w, "select count(*) from app.invitations where revoked_at is null and accepted_at is null and identifier = 'dev@kestrel.com'").await, 0);
    assert_eq!(
        call(&w, Method::DELETE, &uri, &w.lena_s, None).await,
        not_found()
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.audit_events where action = 'project_member.removed'"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_lead_sees_colleagues_without_contacts_or_ids_and_cannot_remove(pool: PgPool) {
    let w = world(pool).await;
    let (status, people) = call(&w, Method::GET, &people_uri(&w), &w.riya_s, None).await;
    assert_eq!(status, StatusCode::OK, "{people}");
    let text = people.to_string();
    for secret in [
        "riya@kestrel.com",
        "user_id",
        "invitation_id",
        "email",
        "phone",
        "role_id",
    ] {
        assert!(!text.contains(secret), "client view leaks {secret}: {text}");
    }
    assert_eq!(people["people"][0]["name"], "Riya");
    // Only roles within their own permissions are offered (the client lead has everything a reviewer has).
    let roles: Vec<&str> = people["roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert!(roles.contains(&"Client reviewer"), "{roles:?}");
    let any = Uuid::now_v7();
    assert_eq!(
        call(
            &w,
            Method::DELETE,
            &format!("{}/{}", people_uri(&w), any),
            &w.riya_s,
            None
        )
        .await,
        not_found()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_on_a_project_are_hidden_from_those_without_client_invite(pool: PgPool) {
    let w = world(pool).await;
    // The artist (no client.invite) and a stranger project id get the uniform 404.
    assert_eq!(
        call(&w, Method::GET, &people_uri(&w), &w.arun_s, None).await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::GET,
            &format!("/api/projects/{}/people", w.p2),
            &w.riya_s,
            None
        )
        .await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::GET,
            &format!("/api/projects/{}/people", Uuid::now_v7()),
            &w.lena_s,
            None
        )
        .await,
        not_found()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn date_change_history_hides_withdrawn_from_clients_and_names_the_decider_for_the_studio(
    pool: PgPool,
) {
    let w = world(pool).await;
    confirm_via_api(&w).await;
    let list_uri = format!("{}/date-changes", project_uri(&w));
    // 13 Dec 2026 is a Sunday: the request is accepted with a warning.
    let (status, first) = call(&w, Method::POST, &list_uri, &w.lena_s, Some(json!({ "milestone_id": w.review.as_uuid(), "to_date": "2026-12-13", "reason": "Assets late" }))).await;
    assert_eq!(
        (status, first["warning"].as_str()),
        (StatusCode::CREATED, Some("non_working_day"))
    );
    let (status, _) = call(
        &w,
        Method::POST,
        &format!(
            "/api/date-changes/{}/withdraw",
            first["id"].as_str().unwrap()
        ),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, second) = call(&w, Method::POST, &list_uri, &w.lena_s, Some(json!({ "milestone_id": w.review.as_uuid(), "to_date": "2026-12-12", "reason": "Assets late" }))).await;
    assert!(
        second.get("warning").is_none(),
        "Saturday is a working day: {second}"
    );
    let (status, _) = call(
        &w,
        Method::POST,
        &format!(
            "/api/date-changes/{}/decide",
            second["id"].as_str().unwrap()
        ),
        &w.riya_s,
        Some(json!({ "approve": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, client) = call(&w, Method::GET, &list_uri, &w.riya_s, None).await;
    assert_eq!(
        client.as_array().unwrap().len(),
        1,
        "the withdrawn one is hidden: {client}"
    );
    assert!(client[0].get("decided_by").is_none());
    let (_, studio) = call(&w, Method::GET, &list_uri, &w.lena_s, None).await;
    assert_eq!(studio.as_array().unwrap().len(), 2);
    let approved = studio
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["status"] == "approved")
        .unwrap();
    assert_eq!(approved["decided_by"]["name"], "Riya");
    assert!(approved["decided_at"].is_string());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_agreed_milestone_is_removed_only_with_the_clients_approval(pool: PgPool) {
    // Review C-2 / P-1 / B2-3.
    let w = world(pool).await;
    confirm_via_api(&w).await;
    assert_eq!(
        call(&w, Method::DELETE, &ms_uri(&w, w.review), &w.lena_s, None).await,
        refused("date_locked")
    );
    assert_eq!(
        call(
            &w,
            Method::PATCH,
            &ms_uri(&w, w.review),
            &w.lena_s,
            Some(json!({ "kind": "internal" }))
        )
        .await,
        refused("date_locked")
    );
    let list_uri = format!("{}/date-changes", project_uri(&w));
    // A removal names no date; a move needs one.
    let (status, _) = call(&w, Method::POST, &list_uri, &w.lena_s, Some(json!({ "milestone_id": w.review.as_uuid(), "kind": "remove", "to_date": "2026-12-12", "reason": "Dropped" }))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(
        &w,
        Method::POST,
        &list_uri,
        &w.lena_s,
        Some(json!({ "milestone_id": w.review.as_uuid(), "reason": "No date" })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, created) = call(&w, Method::POST, &list_uri, &w.lena_s, Some(json!({ "milestone_id": w.review.as_uuid(), "kind": "remove", "reason": "Layout is no longer needed" }))).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (_, seen) = call(&w, Method::GET, &list_uri, &w.riya_s, None).await;
    assert_eq!(seen[0]["kind"], "remove");
    assert_eq!(seen[0]["milestone_name"], "Layout review");
    assert!(seen[0].get("to_date").is_none());
    let id = created["id"].as_str().unwrap();
    let (status, _) = call(
        &w,
        Method::POST,
        &format!("/api/date-changes/{id}/decide"),
        &w.riya_s,
        Some(json!({ "approve": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, milestones) = call(
        &w,
        Method::GET,
        &format!("{}/milestones", project_uri(&w)),
        &w.lena_s,
        None,
    )
    .await;
    assert!(
        milestones
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["name"] != "Layout review")
    );
    // The decision stays in both histories after the milestone is gone.
    for s in [&w.riya_s, &w.lena_s] {
        let (_, history) = call(&w, Method::GET, &list_uri, s, None).await;
        let row = &history[0];
        assert_eq!(
            (row["status"].as_str(), row["milestone_name"].as_str()),
            (Some("approved"), Some("Layout review"))
        );
        assert!(row.get("milestone_id").is_none());
    }
}

/// Audit 23 Dec, round 4, 7.1: the client's approval removes the milestone in the client's
/// session, which cannot see the studio's memberships. The project's creator (its Lead, D1) still
/// stays on it, and an artist with an open QC check stays as a guest, the check still asked.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_clients_approved_removal_keeps_the_creator_and_open_review_work(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    // Cleo, a built-in (assigned-scope) Artist, made the project.
    let artist = builtin_artist(h).await;
    let cleo = h
        .studio
        .staff("Cleo", "cleo@xperie.nz", artist)
        .await
        .unwrap();
    h.studio.assign(w.p1, cleo).await.unwrap();
    sqlx::query("update app.projects set created_by = $2 where id = $1")
        .bind(w.p1.as_uuid())
        .bind(cleo.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    // Cleo and Arun are the review milestone's only assignees, and nothing else keeps them.
    for who in [cleo, w.arun] {
        sqlx::query(
            "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
             values ($1, $2, $3, $4)",
        )
        .bind(w.review.as_uuid())
        .bind(who.as_uuid())
        .bind(h.studio.id.as_uuid())
        .bind(w.p1.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    }
    // Arun was asked to check a draft on another milestone.
    let draft = h
        .studio
        .version(NewVersion {
            milestone: w.internal,
            kind: "review",
            number: 1,
            shared_as: None,
            released: false,
            created_by: w.lena,
            items: &[],
        })
        .await
        .unwrap();
    sqlx::query(
        "insert into app.qc_requests (studio_id, project_id, version_id, asked_by, checker_id, \
         asked_at) select studio_id, project_id, id, $2, $3, now() from app.versions where id = $1",
    )
    .bind(draft)
    .bind(w.lena.as_uuid())
    .bind(w.arun.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    confirm_via_api(&w).await;
    let list_uri = format!("{}/date-changes", project_uri(&w));
    let (status, created) = call(&w, Method::POST, &list_uri, &w.lena_s, Some(json!({ "milestone_id": w.review.as_uuid(), "kind": "remove", "reason": "Layout is no longer needed" }))).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, body) = call(
        &w,
        Method::POST,
        &format!(
            "/api/date-changes/{}/decide",
            created["id"].as_str().unwrap()
        ),
        &w.riya_s,
        Some(json!({ "approve": true })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let member = |who: UserId| {
        let pool = h.db.admin.clone();
        let p1 = w.p1;
        async move {
            sqlx::query_as::<_, (String, bool)>(
                "select status, guest from app.project_members where project_id = $1 and user_id = $2",
            )
            .bind(p1.as_uuid())
            .bind(who.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    // The creator stays, a Lead with the project's `version.share`.
    assert_eq!(member(cleo).await, ("active".into(), false));
    let cleo_s = h.session_for(cleo).await;
    let (status, me) = call(&w, Method::GET, "/api/me", &cleo_s, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        me["project_caps"][w.p1.to_string()]
            .as_array()
            .is_some_and(|c| c.iter().any(|k| k == "version.share")),
        "{me}"
    );
    // Arun stays as a guest, and his check is still his.
    assert_eq!(member(w.arun).await, ("active".into(), true));
    let state: String =
        sqlx::query_scalar("select state from app.qc_requests where version_id = $1")
            .bind(draft)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(state, "asked");
    let kept: Vec<Value> = sqlx::query_scalar(
        "select data from app.audit_events where action = 'project_member.guest_added'",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        kept,
        vec![json!({ "user": w.arun, "reason": "review_work_open" })]
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.audit_events where action = 'project_member.released'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_move_is_refused_while_the_plan_is_sent_or_out_of_order(pool: PgPool) {
    // Review B2-2 and P-5 / B2-4.
    let w = world(pool).await;
    confirm_via_api(&w).await;
    let list_uri = format!("{}/date-changes", project_uri(&w));
    assert_eq!(
        call(&w, Method::POST, &list_uri, &w.lena_s, Some(json!({ "milestone_id": w.review.as_uuid(), "to_date": "2026-12-16", "reason": "Late" }))).await,
        refused("dates_out_of_order")
    );
    // Reopen (a new client milestone) and send again.
    let (status, _) = call(&w, Method::POST, &format!("{}/milestones", project_uri(&w)), &w.lena_s, Some(json!({ "name": "Extra review", "kind": "review", "planned_start": "2026-12-12", "planned_end": "2026-12-15" }))).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(send_plan(&w).await.0, StatusCode::OK);
    assert_eq!(
        call(&w, Method::POST, &list_uri, &w.lena_s, Some(json!({ "milestone_id": w.review.as_uuid(), "to_date": "2026-12-12", "reason": "Late" }))).await,
        refused("plan_sent")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_audit_entries_carry_before_and_after_values(pool: PgPool) {
    // Review B2-3 / P-11: the entries used to be `{}`.
    let w = world(pool).await;
    let (status, _) = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.review),
        &w.lena_s,
        Some(json!({ "name": "Layout review 2", "planned_end": "2026-12-09" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&w, Method::DELETE, &ms_uri(&w, w.internal), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let data = |action: &'static str| {
        let pool = w.h.db.admin.clone();
        async move {
            sqlx::query_scalar::<_, Value>("select data from app.audit_events where action = $1")
                .bind(action)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let updated = data("milestone.updated").await;
    assert_eq!(updated["before"]["name"], "Layout review");
    assert_eq!(updated["after"]["name"], "Layout review 2");
    assert_eq!(updated["before"]["planned_end"], "2026-12-10");
    assert_eq!(updated["after"]["planned_end"], "2026-12-09");
    assert_eq!(updated["after"]["kind"], "review");
    assert!(updated["after"]["agreed_date"].is_null());
    let deleted = data("milestone.deleted").await;
    assert_eq!(deleted["before"]["name"], "Modelling");
    assert_eq!(deleted["before"]["kind"], "internal");
    assert_eq!(deleted["before"]["planned_start"], "2026-12-01");
}

/// Round 6 (6.5): the client confirming the plan starts the work of the people on its steps, so
/// they hear it whatever their role holds there (since B16 an artist on a colleague's project
/// no longer holds `plan.send`). Arun, on the Modelling step, is told; the Lead who sent it too.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_people_on_the_plan_hear_that_the_client_confirmed_it(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         select id, $2, studio_id, project_id from app.milestones where id = $1",
    )
    .bind(w.internal.as_uuid())
    .bind(w.arun.as_uuid())
    .execute(&w.h.studio.admin)
    .await
    .unwrap();
    confirm_via_api(&w).await;
    let notifier = w.h.db.notifier_pool().await.unwrap();
    let cfg = notify::config::NotifierConfig::for_tests("http://localhost:5173");
    notify::fanout::fanout_once(&notifier, &cfg, w.h.clock.now(), 50)
        .await
        .unwrap();
    let told: Vec<Uuid> = sqlx::query_scalar(
        "select user_id from app.notifications where event = 'plan_confirmed' order by user_id",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    assert!(
        told.contains(&w.arun.as_uuid()),
        "the step's artist: {told:?}"
    );
    assert!(told.contains(&w.lena.as_uuid()), "the Lead: {told:?}");
}
