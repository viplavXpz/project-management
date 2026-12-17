//! Review fixes 9-12: placeholder template dates, resending an unchanged plan, a reopened plan as
//! the client sees it, client-facing health and the delivery that needs a confirmed plan. Runs
//! under a real `xp_app` login with a `FixedClock` at Tue 2026-12-01 09:00 UTC.

use crate::common::*;
use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::MemberStatus;
use domain::ids::{MilestoneId, ProjectId};
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

struct World {
    h: Harness,
    p1: ProjectId,
    p2: ProjectId,
    lena_s: String,
    riya_s: String,
    /// P1: internal (Dec 1-5), review (6-10), delivery (11-15).
    internal: MilestoneId,
    review: MilestoneId,
    delivery: MilestoneId,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let p1 = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let p2 = h.studio.project(company, "KES-2", "Beta").await.unwrap();
    let riya = h
        .studio
        .client(company, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    for p in [p1, p2] {
        h.studio
            .member(p, riya, Some(h.roles.client_lead), MemberStatus::Active)
            .await
            .unwrap();
    }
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
        lena_s: h.session_for(lena).await,
        riya_s: h.session_for(riya).await,
        h,
        p1,
        p2,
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

async fn send_plan(w: &World) -> (StatusCode, Value) {
    call(
        w,
        Method::POST,
        &format!("/api/projects/{}/plan/send", w.p1),
        &w.lena_s,
        None,
    )
    .await
}

async fn confirm_plan(w: &World, version: i64) -> (StatusCode, Value) {
    call(
        w,
        Method::POST,
        &format!("/api/projects/{}/plan/confirm", w.p1),
        &w.riya_s,
        Some(json!({ "version": version })),
    )
    .await
}

async fn project(w: &World, p: ProjectId, s: &str) -> Value {
    let (status, body) = call(w, Method::GET, &format!("/api/projects/{p}"), s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

async fn client_milestones(w: &World) -> Vec<(String, String, Option<String>)> {
    let (status, list) = call(
        w,
        Method::GET,
        &format!("/api/projects/{}/milestones", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    list.as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["name"].as_str().unwrap().to_string(),
                m["status"].as_str().unwrap().to_string(),
                m["due_date"].as_str().map(str::to_string),
            )
        })
        .collect()
}

fn row(name: &str, status: &str, due: Option<&str>) -> (String, String, Option<String>) {
    (
        name.to_string(),
        status.to_string(),
        due.map(str::to_string),
    )
}

// ---- Task 10: template dates are placeholders ------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn template_dates_are_placeholders_until_the_lead_sets_them(pool: PgPool) {
    let w = world(pool).await;
    let (status, template) = call(
        &w,
        Method::POST,
        "/api/templates",
        &w.lena_s,
        Some(json!({ "name": "Product film", "items": [
            { "name": "Modelling", "kind": "internal" },
            { "name": "Look review", "kind": "review" },
            { "name": "Delivery", "kind": "delivery" }
        ] })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{template}");
    let apply = format!(
        "/api/projects/{}/templates/{}/apply",
        w.p2,
        template["id"].as_str().unwrap()
    );
    let (status, body) = call(&w, Method::POST, &apply, &w.lena_s, Some(json!({}))).await;
    assert!(status.is_success(), "{status} {body}");
    let base = format!("/api/projects/{}/milestones", w.p2);
    let (_, list) = call(&w, Method::GET, &base, &w.lena_s, None).await;
    let marks: Vec<bool> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["dates_placeholder"].as_bool().unwrap())
        .collect();
    assert_eq!(marks, vec![true, true, true], "{list}");

    let send = format!("/api/projects/{}/plan/send", w.p2);
    assert_eq!(
        call(&w, Method::POST, &send, &w.lena_s, None).await,
        refused("dates_not_set")
    );
    // Saving a milestone without touching its dates keeps the mark.
    let look = list[1]["id"].as_str().unwrap().to_string();
    let delivery = list[2]["id"].as_str().unwrap().to_string();
    let (status, _) = call(
        &w,
        Method::PATCH,
        &format!("{base}/{look}"),
        &w.lena_s,
        Some(json!({ "name": "Look check" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.milestones where dates_placeholder"
        )
        .await,
        3
    );
    // Setting the dates clears it; internal placeholders never block sending.
    for (id, start, end) in [
        (&look, "2026-12-07", "2026-12-09"),
        (&delivery, "2026-12-10", "2026-12-18"),
    ] {
        let (status, body) = call(
            &w,
            Method::PATCH,
            &format!("{base}/{id}"),
            &w.lena_s,
            Some(json!({ "planned_start": start, "planned_end": end })),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let (_, list) = call(&w, Method::GET, &base, &w.lena_s, None).await;
    let marks: Vec<bool> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["dates_placeholder"].as_bool().unwrap())
        .collect();
    assert_eq!(marks, vec![true, false, false]);
    let (status, sent) = call(&w, Method::POST, &send, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{sent}");
}

// ---- Task 11: resending an unchanged plan ----------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resending_an_unchanged_plan_keeps_the_version(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(send_plan(&w).await.1["version"], 1);
    let (status, again) = send_plan(&w).await;
    assert_eq!(
        (status, again["version"].as_i64()),
        (StatusCode::OK, Some(1))
    );
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.plan_snapshots").await,
        1
    );
    // The client's open page (version 1) still confirms.
    assert_eq!(confirm_plan(&w, 1).await.0, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_edit_undone_before_resending_restores_the_same_version(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(send_plan(&w).await.1["version"], 1);
    for end in ["2026-12-09", "2026-12-10"] {
        let (status, _) = call(
            &w,
            Method::PATCH,
            &ms_uri(&w, w.review),
            &w.lena_s,
            Some(json!({ "planned_end": end })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }
    let (status, again) = send_plan(&w).await;
    assert_eq!(
        (status, again["version"].as_i64()),
        (StatusCode::OK, Some(1))
    );
    assert_eq!(confirm_plan(&w, 1).await.0, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resending_a_changed_plan_is_a_new_version(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(send_plan(&w).await.1["version"], 1);
    // An internal rename does not withdraw the plan, and sending again keeps the version: what
    // the client confirms is the client-facing plan, which did not change (review P3-6).
    let (status, body) = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.internal),
        &w.lena_s,
        Some(json!({ "name": "Modelling and rigging" })),
    )
    .await;
    assert_eq!(
        (status, body["plan_status"].as_str()),
        (StatusCode::OK, Some("sent"))
    );
    assert_eq!(send_plan(&w).await.1["version"], 1);
    // A client-facing change is a new version.
    let (status, body) = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.review),
        &w.lena_s,
        Some(json!({ "name": "Layout check" })),
    )
    .await;
    assert_eq!(
        (status, body["plan_status"].as_str()),
        (StatusCode::OK, Some("draft"))
    );
    assert_eq!(send_plan(&w).await.1["version"], 2);
    assert_eq!(
        confirm_plan(&w, 1).await,
        (StatusCode::CONFLICT, json!({ "error": "plan_changed" }))
    );
}

// ---- Task 12: a reopened plan, client health, delivery ---------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reopened_plan_stays_in_production_and_the_client_keeps_the_last_sent_plan(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(send_plan(&w).await.0, StatusCode::OK);
    assert_eq!(confirm_plan(&w, 1).await.0, StatusCode::OK);
    let confirmed = vec![
        row("Modelling", "not_started", None),
        row("Layout review", "not_started", Some("2026-12-10")),
        row("Final delivery", "not_started", Some("2026-12-15")),
    ];
    assert_eq!(client_milestones(&w).await, confirmed);

    // The lead adds a review, renames one and removes the internal milestone: the plan reopens.
    let base = format!("/api/projects/{}/milestones", w.p1);
    let (status, body) = call(&w, Method::POST, &base, &w.lena_s, Some(json!({ "name": "Extra review", "kind": "review", "planned_start": "2026-12-12", "planned_end": "2026-12-15" }))).await;
    assert_eq!(
        (status, body["plan_status"].as_str()),
        (StatusCode::CREATED, Some("draft")),
        "{body}"
    );
    let (status, _) = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.review),
        &w.lena_s,
        Some(json!({ "name": "Layout check" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&w, Method::DELETE, &ms_uri(&w, w.internal), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    // Work goes on meanwhile: statuses are live (on the Delivery milestone: a review
    // milestone's status follows the review, Plan 4 D18).
    let (status, _) = call(
        &w,
        Method::PUT,
        &format!("{}/status", ms_uri(&w, w.delivery)),
        &w.lena_s,
        Some(json!({ "status": "in_progress" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let studio = project(&w, w.p1, &w.lena_s).await;
    assert_eq!(
        (
            studio["stage"].as_str(),
            studio["turn"].as_str(),
            studio["plan_update"].as_str()
        ),
        (Some("in_production"), Some("studio"), Some("not_sent"))
    );
    let client = project(&w, w.p1, &w.riya_s).await;
    assert_eq!(
        (
            client["stage"].as_str(),
            client["plan_update"].as_str(),
            client["delivery_date"].as_str()
        ),
        (Some("in_production"), Some("not_sent"), Some("2026-12-15"))
    );
    assert_eq!(
        client_milestones(&w).await,
        vec![
            row("Modelling", "not_started", None),
            row("Layout review", "not_started", Some("2026-12-10")),
            row("Final delivery", "in_progress", Some("2026-12-15")),
        ],
        "renames, deletes and new milestones stay hidden until sent"
    );

    // Sent: the client now sees the update and is asked to confirm it.
    assert_eq!(send_plan(&w).await.1["version"], 2);
    let client = project(&w, w.p1, &w.riya_s).await;
    assert_eq!(
        (
            client["stage"].as_str(),
            client["turn"].as_str(),
            client["plan_update"].as_str()
        ),
        (
            Some("in_production"),
            Some("client"),
            Some("waiting_for_client")
        )
    );
    let names: Vec<String> = client_milestones(&w)
        .await
        .into_iter()
        .map(|r| r.0)
        .collect();
    // UX D4: a new project's milestones follow their start dates, Final delivery always last.
    assert_eq!(
        names,
        vec!["Layout check", "Extra review", "Final delivery"]
    );
    assert_eq!(confirm_plan(&w, 2).await.0, StatusCode::OK);
    let client = project(&w, w.p1, &w.riya_s).await;
    assert!(client.get("plan_update").is_none(), "{client}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_health_ignores_internal_overruns_and_drafts_are_never_late(pool: PgPool) {
    let w = world(pool).await;
    // The internal milestone ran over (it was due Nov 30; today is Dec 1).
    sqlx::query("update app.milestones set planned_start = '2026-11-25', planned_end = '2026-11-30' where id = $1")
        .bind(w.internal.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(send_plan(&w).await.0, StatusCode::OK);
    assert_eq!(confirm_plan(&w, 1).await.0, StatusCode::OK);
    assert_eq!(
        project(&w, w.p1, &w.lena_s).await["health"],
        "at_risk",
        "studio-only signal"
    );
    let client = project(&w, w.p1, &w.riya_s).await;
    assert!(
        client.get("health").is_none() && client.get("late").is_none(),
        "{client}"
    );

    // P2: a never-sent draft whose delivery's planned end has passed.
    w.h.studio
        .milestone(
            w.p2,
            0,
            "Delivery",
            MilestoneKind::Delivery,
            d(11, 10),
            d(11, 20),
        )
        .await
        .unwrap();
    assert_eq!(project(&w, w.p2, &w.lena_s).await["health"], "at_risk");
    let (_, counters) = call(&w, Method::GET, "/api/projects/counters", &w.lena_s, None).await;
    assert_eq!(
        (counters["late"].as_i64(), counters["at_risk"].as_i64()),
        (Some(0), Some(2)),
        "{counters}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delivery_needs_a_plan_confirmed_at_least_once(pool: PgPool) {
    let w = world(pool).await;
    let status_uri = format!("{}/status", ms_uri(&w, w.delivery));
    let done = || Some(json!({ "status": "done" }));
    assert_eq!(
        call(&w, Method::PUT, &status_uri, &w.lena_s, done()).await,
        refused("delivery_by_release")
    );
    assert_eq!(send_plan(&w).await.0, StatusCode::OK);
    assert_eq!(
        call(&w, Method::PUT, &status_uri, &w.lena_s, done()).await,
        refused("delivery_by_release")
    );
    // Nor through its tasks.
    let tasks = format!("{}/tasks", ms_uri(&w, w.delivery));
    let (status, task) = call(
        &w,
        Method::POST,
        &tasks,
        &w.lena_s,
        Some(
            json!({ "name": "Export", "planned_start": "2026-12-11", "planned_end": "2026-12-12" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{task}");
    let task_status = format!("{tasks}/{}/status", task["id"].as_str().unwrap());
    assert_eq!(
        call(&w, Method::PUT, &task_status, &w.lena_s, done()).await,
        refused("plan_not_confirmed")
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.milestones where status = 'done'"
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.tasks where status = 'done'").await,
        0
    );

    assert_eq!(confirm_plan(&w, 1).await.0, StatusCode::OK);
    let (status, body) = call(&w, Method::PUT, &task_status, &w.lena_s, done()).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    // SPEC-1: all its tasks done leaves the delivery waiting for the release.
    assert_ne!(project(&w, w.p1, &w.riya_s).await["stage"], "delivered");
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.milestones where status = 'done'"
        )
        .await,
        0
    );
}
