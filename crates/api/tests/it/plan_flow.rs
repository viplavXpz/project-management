//! The plan over HTTP: milestones, tasks, assignees (Task 8), then sending and confirming the
//! plan, date changes, delay flags and the studio note (Task 9). Runs under a real `xp_app`
//! login with a `FixedClock` at Tue 2026-12-01 09:00 UTC.

use crate::common::*;
use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::MemberStatus;
use domain::capability::Cap;
use domain::ids::{ClientCompanyId, MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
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
    riya: UserId,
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
    h.studio
        .milestone(p2, 0, "Other", MilestoneKind::Delivery, d(12, 1), d(12, 5))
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
        riya,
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

async fn set_plan(w: &World, project: ProjectId, status: &str) {
    sqlx::query("update app.projects set plan_status = $2 where id = $1")
        .bind(project.as_uuid())
        .bind(status)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
}

async fn confirmed(w: &World) {
    w.h.studio.agree(w.review, d(12, 10)).await.unwrap();
    w.h.studio.agree(w.delivery, d(12, 15)).await.unwrap();
    set_plan(w, w.p1, "confirmed").await;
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

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn locked_dates_cannot_be_edited_directly(pool: PgPool) {
    let w = world(pool).await;
    confirmed(&w).await;
    for target in ["2026-12-08", "2026-12-20"] {
        let reply = call(
            &w,
            Method::PATCH,
            &ms_uri(&w, w.review),
            &w.lena_s,
            Some(json!({ "agreed_date": target })),
        )
        .await;
        assert_eq!(reply, refused("date_locked"), "{target}");
    }
    let reply = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.review),
        &w.lena_s,
        Some(json!({ "agreed_date": null })),
    )
    .await;
    assert_eq!(reply, refused("date_locked"));
    let (status, list) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/milestones", w.p1),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let review = list
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Layout review")
        .unwrap();
    assert_eq!(review["agreed_date"], "2026-12-10");
    // Sending the date it already has changes nothing and is fine.
    let (status, _) = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.review),
        &w.lena_s,
        Some(json!({ "agreed_date": "2026-12-10" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn planned_end_beyond_agreed_is_refused(pool: PgPool) {
    let w = world(pool).await;
    confirmed(&w).await;
    let reply = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.review),
        &w.lena_s,
        Some(json!({ "planned_end": "2026-12-11" })),
    )
    .await;
    assert_eq!(reply, refused("beyond_agreed_date"));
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
        (StatusCode::OK, json!({ "plan_status": "confirmed" }))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn editing_a_sent_plan_reports_plan_status_draft(pool: PgPool) {
    let w = world(pool).await;
    set_plan(&w, w.p1, "sent").await;
    // An internal edit leaves the sent plan alone; a client-facing date withdraws it.
    let (_, body) = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.internal),
        &w.lena_s,
        Some(json!({ "name": "Modelling and rigging" })),
    )
    .await;
    assert_eq!(body, json!({ "plan_status": "sent" }));
    let (_, body) = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.review),
        &w.lena_s,
        Some(json!({ "planned_end": "2026-12-09" })),
    )
    .await;
    assert_eq!(body, json!({ "plan_status": "draft" }));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_crud_reorder_and_status_are_audited(pool: PgPool) {
    let w = world(pool).await;
    let base = format!("/api/projects/{}/milestones", w.p1);
    let new = json!({ "name": "Colour grade", "kind": "internal", "planned_start": "2026-12-02", "planned_end": "2026-12-04" });
    let (status, created) = call(&w, Method::POST, &base, &w.lena_s, Some(new)).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap().to_string();
    assert_eq!(created["plan_status"], "draft");
    for (body, code) in [
        (
            json!({ "name": "", "kind": "internal", "planned_start": "2026-12-02", "planned_end": "2026-12-04" }),
            "invalid_name",
        ),
        (
            json!({ "name": "x", "kind": "internal", "planned_start": "2026-12-05", "planned_end": "2026-12-04" }),
            "bad_dates",
        ),
        (
            json!({ "name": "x", "kind": "delivery", "planned_start": "2026-12-01", "planned_end": "2026-12-04" }),
            "delivery_exists",
        ),
    ] {
        assert_eq!(
            call(&w, Method::POST, &base, &w.lena_s, Some(body)).await,
            refused(code),
            "{code}"
        );
    }
    let (status, _) = call(
        &w,
        Method::PATCH,
        &format!("{base}/{id}"),
        &w.lena_s,
        Some(json!({ "name": "Grading" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, list) = call(&w, Method::GET, &base, &w.lena_s, None).await;
    let mut ids: Vec<String> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids.len(), 4);
    ids.reverse();
    let (status, _) = call(
        &w,
        Method::POST,
        &format!("{base}/reorder"),
        &w.lena_s,
        Some(json!({ "ids": ids })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, list) = call(&w, Method::GET, &base, &w.lena_s, None).await;
    let got: Vec<String> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(got, ids, "the last milestone is now first");
    // UX D4: a new project starts in date order; putting rows in order by hand makes it the
    // order by hand from then on, so the order given stays.
    let (_, project) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}", w.p1),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(project["milestone_order"], "manual");
    assert_eq!(
        call(
            &w,
            Method::POST,
            &format!("{base}/reorder"),
            &w.lena_s,
            Some(json!({ "ids": [id] }))
        )
        .await,
        refused("bad_order")
    );
    let (status, _) = call(
        &w,
        Method::PUT,
        &format!("{base}/{id}/status"),
        &w.lena_s,
        Some(json!({ "status": "done" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&w, Method::DELETE, &format!("{base}/{id}"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        call(&w, Method::DELETE, &ms_uri(&w, w.delivery), &w.lena_s, None).await,
        refused("delivery_required")
    );
    for action in [
        "milestone.created",
        "milestone.updated",
        "milestone.reordered",
        "milestone.status",
        "milestone.deleted",
    ] {
        assert_eq!(
            scalar_i64(
                &w,
                &format!("select count(*) from app.audit_events where action = '{action}'")
            )
            .await,
            1,
            "{action}"
        );
        // Gate C-6: every milestone entry names its project, the deleted milestone's and the
        // reorder's included (the audit viewer filters by project).
        assert_eq!(
            scalar_i64(
                &w,
                &format!(
                    "select count(*) from app.audit_events where action = '{action}'                      and project_id = '{}' and data ->> 'project' = '{}'",
                    w.p1, w.p1
                )
            )
            .await,
            1,
            "{action} names its project"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn tasks_assignees_and_status_flow(pool: PgPool) {
    let w = world(pool).await;
    let tasks = format!("{}/tasks", ms_uri(&w, w.review));
    let (status, task) = call(
        &w,
        Method::POST,
        &tasks,
        &w.lena_s,
        Some(json!({ "name": "Blocking", "planned_start": "2026-12-06", "planned_end": "2026-12-08", "assignee_user_id": w.arun.as_uuid() })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{task}");
    let tid = task["id"].as_str().unwrap().to_string();
    assert_eq!(
        call(&w, Method::POST, &tasks, &w.lena_s, Some(json!({ "name": "Late", "planned_start": "2026-12-09", "planned_end": "2026-12-12" }))).await,
        refused("task_outside_milestone")
    );
    assert_eq!(
        call(
            &w,
            Method::POST,
            &tasks,
            &w.lena_s,
            Some(
                json!({ "name": "Bad", "planned_start": "2026-12-08", "planned_end": "2026-12-07" })
            )
        )
        .await,
        refused("bad_dates")
    );
    assert_eq!(
        call(&w, Method::POST, &tasks, &w.lena_s, Some(json!({ "name": "Who", "planned_start": "2026-12-06", "planned_end": "2026-12-07", "assignee_user_id": w.riya.as_uuid() }))).await,
        refused("invalid_assignee")
    );
    let one = format!("{tasks}/{tid}");
    let (status, _) = call(
        &w,
        Method::PUT,
        &format!("{one}/status"),
        &w.lena_s,
        Some(json!({ "status": "done" })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/milestones", w.p1),
        &w.lena_s,
        None,
    )
    .await;
    let review = list
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Layout review")
        .unwrap();
    // Plan 4 D18: a review milestone's status follows the review, never its tasks (an
    // internal milestone still rolls up, db planning_edit::milestone_done_when_all_tasks_done).
    assert_eq!(
        review["status"], "not_started",
        "a review milestone does not follow its tasks"
    );
    assert_eq!(review["tasks"][0]["assignee"]["name"], "Arun");
    // Milestone-level assignment and the has_tasks rule.
    let (status, _) = call(
        &w,
        Method::PUT,
        &format!("{}/assignees", ms_uri(&w, w.internal)),
        &w.lena_s,
        Some(json!({ "user_ids": [w.arun.as_uuid()] })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        call(
            &w,
            Method::PUT,
            &format!("{}/status", ms_uri(&w, w.review)),
            &w.lena_s,
            Some(json!({ "status": "in_progress" }))
        )
        .await,
        // Plan 4 D18: a review milestone's status is automatic, tasks or not.
        refused("review_status_automatic")
    );
    let (status, _) = call(
        &w,
        Method::PATCH,
        &one,
        &w.lena_s,
        Some(json!({ "assignee_user_id": null })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(&w, Method::DELETE, &one, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for action in [
        "task.created",
        "task.updated",
        "task.status",
        "task.deleted",
        "milestone.assigned",
    ] {
        assert_eq!(
            scalar_i64(
                &w,
                &format!("select count(*) from app.audit_events where action = '{action}'")
            )
            .await,
            1,
            "{action}"
        );
    }
    // Plan 7 (S2): the Planning page's task edit records what changed, so the assignee hears
    // about new work and new dates (the same shape as the schedule's audit).
    let data: serde_json::Value =
        sqlx::query_scalar("select data from app.audit_events where action = 'task.updated'")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(data["project"], json!(w.p1));
    assert_eq!(data["before"]["assignee"], json!(w.arun.as_uuid()));
    assert!(data["after"]["assignee"].is_null(), "{data}");
    for side in ["before", "after"] {
        assert!(
            data[side]["start"].is_string() && data[side]["end"].is_string(),
            "{data}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_sees_tasks_of_assigned_project_only(pool: PgPool) {
    let w = world(pool).await;
    w.h.studio
        .task(w.review, 0, "Blocking", d(12, 6), d(12, 8), Some(w.arun))
        .await
        .unwrap();
    let (status, list) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/milestones", w.p1),
        &w.arun_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let review = list
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Layout review")
        .unwrap();
    assert_eq!(review["tasks"][0]["name"], "Blocking");
    // The other project is not theirs: the same uniform not-found as an unknown id.
    assert_eq!(
        call(
            &w,
            Method::GET,
            &format!("/api/projects/{}/milestones", w.p2),
            &w.arun_s,
            None
        )
        .await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::GET,
            &format!("/api/projects/{}/milestones", Uuid::now_v7()),
            &w.arun_s,
            None
        )
        .await,
        not_found()
    );
    // An artist cannot edit the plan.
    let new = json!({ "name": "x", "kind": "internal", "planned_start": "2026-12-02", "planned_end": "2026-12-03" });
    assert_eq!(
        call(
            &w,
            Method::POST,
            &format!("/api/projects/{}/milestones", w.p1),
            &w.arun_s,
            Some(new)
        )
        .await,
        not_found()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_milestone_list_has_no_tasks_or_internal_dates(pool: PgPool) {
    let w = world(pool).await;
    w.h.studio
        .task(w.review, 0, "Blocking", d(12, 6), d(12, 8), Some(w.arun))
        .await
        .unwrap();
    // Once the plan has been sent, the client sees the milestones (never before: see the next test).
    set_plan(&w, w.p1, "sent").await;
    let (status, list) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/milestones", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let text = list.to_string();
    for secret in [
        "Blocking",
        "Arun",
        "tasks",
        "assignees",
        "planned_start",
        "planned_end",
    ] {
        assert!(!text.contains(secret), "client list leaks {secret}: {text}");
    }
    let internal = list
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Modelling")
        .unwrap();
    assert_eq!(
        internal
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<std::collections::BTreeSet<_>>(),
        ["agreed", "id", "kind", "name", "position", "status"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    );
    let review = list
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Layout review")
        .unwrap();
    assert_eq!(
        (review["start_date"].as_str(), review["due_date"].as_str()),
        (Some("2026-12-06"), Some("2026-12-10"))
    );
    // Clients cannot edit anything or reach the other project.
    assert_eq!(
        call(
            &w,
            Method::PATCH,
            &ms_uri(&w, w.review),
            &w.riya_s,
            Some(json!({ "name": "x" }))
        )
        .await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::GET,
            &format!("/api/projects/{}/milestones", w.p2),
            &w.riya_s,
            None
        )
        .await,
        not_found()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_draft_plan_is_invisible_to_the_client(pool: PgPool) {
    // Found by the final review: planned dates of an unsent draft used to reach the client.
    let w = world(pool).await;
    let list = format!("/api/projects/{}/milestones", w.p1);
    let project = format!("/api/projects/{}", w.p1);
    let (status, milestones) = call(&w, Method::GET, &list, &w.riya_s, None).await;
    assert_eq!((status, milestones), (StatusCode::OK, json!([])));
    let (_, seen) = call(&w, Method::GET, &project, &w.riya_s, None).await;
    assert!(
        seen.get("delivery_date").is_none(),
        "no delivery date from a draft: {seen}"
    );
    assert!(
        seen.get("health").is_none() && seen.get("late").is_none(),
        "{seen}"
    );
    // The studio still sees its own draft.
    let (_, studio) = call(&w, Method::GET, &project, &w.lena_s, None).await;
    assert_eq!(studio["delivery_date"], "2026-12-15");
    // Sending the plan shows it.
    assert_eq!(
        call(
            &w,
            Method::POST,
            &format!("{project}/plan/send"),
            &w.lena_s,
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, milestones) = call(&w, Method::GET, &list, &w.riya_s, None).await;
    assert_eq!(milestones.as_array().unwrap().len(), 3);
    let (_, seen) = call(&w, Method::GET, &project, &w.riya_s, None).await;
    assert_eq!(seen["delivery_date"], "2026-12-15");
    // A later draft (edited after sending) keeps showing the client the plan they were sent: the
    // unsent date stays hidden (review P-14).
    let (_, body) = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.review),
        &w.lena_s,
        Some(json!({ "planned_end": "2026-12-09" })),
    )
    .await;
    assert_eq!(body["plan_status"], "draft");
    let (_, milestones) = call(&w, Method::GET, &list, &w.riya_s, None).await;
    let review = milestones
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Layout review")
        .unwrap();
    assert_eq!(
        (review["start_date"].as_str(), review["due_date"].as_str()),
        (Some("2026-12-06"), Some("2026-12-10")),
        "{review}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn agreed_date_patch_on_an_unagreed_milestone_is_refused_not_a_500(pool: PgPool) {
    let w = world(pool).await;
    let reply = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.review),
        &w.lena_s,
        Some(json!({ "agreed_date": "2026-12-10" })),
    )
    .await;
    assert_eq!(reply, refused("date_locked"));
    let reply = call(
        &w,
        Method::PATCH,
        &ms_uri(&w, w.internal),
        &w.lena_s,
        Some(json!({ "kind": "review", "agreed_date": "2026-12-05" })),
    )
    .await;
    assert_eq!(reply, refused("date_locked"));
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
async fn assignee_names_hidden_without_view_artist_names(pool: PgPool) {
    let w = world(pool).await;
    let role =
        w.h.studio
            .role(
                Side::Studio,
                "Reader",
                Some(ProjectScope::Assigned),
                &[Cap::ProjectView, Cap::MilestoneViewInternalWork],
            )
            .await
            .unwrap();
    let reader =
        w.h.studio
            .staff("Rae", "rae@xperie.nz", role)
            .await
            .unwrap();
    w.h.studio.assign(w.p1, reader).await.unwrap();
    w.h.studio
        .task(w.review, 0, "Blocking", d(12, 6), d(12, 8), Some(w.arun))
        .await
        .unwrap();
    let reader_s = w.h.session_for(reader).await;
    let (_, list) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/milestones", w.p1),
        &reader_s,
        None,
    )
    .await;
    let review = list
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["name"] == "Layout review")
        .unwrap();
    assert_eq!(
        review["tasks"][0]["name"], "Blocking",
        "they may see the work"
    );
    assert!(review.get("assignees").is_none(), "but not who");
    assert!(review["tasks"][0].get("assignee").is_none());
    assert!(!list.to_string().contains("Arun"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_without_task_assign_cannot_set_assignees(pool: PgPool) {
    let w = world(pool).await;
    let role =
        w.h.studio
            .role(
                Side::Studio,
                "Planner",
                Some(ProjectScope::All),
                &[Cap::ProjectView, Cap::MilestoneEdit, Cap::TaskEdit],
            )
            .await
            .unwrap();
    let planner =
        w.h.studio
            .staff("Pia", "pia@xperie.nz", role)
            .await
            .unwrap();
    let s = w.h.session_for(planner).await;
    let assign = format!("{}/assignees", ms_uri(&w, w.review));
    assert_eq!(
        call(
            &w,
            Method::PUT,
            &assign,
            &s,
            Some(json!({ "user_ids": [w.arun.as_uuid()] }))
        )
        .await,
        not_found()
    );
    let tasks = format!("{}/tasks", ms_uri(&w, w.review));
    let with_person = json!({ "name": "T", "planned_start": "2026-12-06", "planned_end": "2026-12-07", "assignee_user_id": w.arun.as_uuid() });
    assert_eq!(
        call(&w, Method::POST, &tasks, &s, Some(with_person)).await,
        not_found()
    );
    let without =
        json!({ "name": "T", "planned_start": "2026-12-06", "planned_end": "2026-12-07" });
    assert_eq!(
        call(&w, Method::POST, &tasks, &s, Some(without)).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.milestone_assignees").await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assignable_people_are_active_studio_users_for_those_who_may_assign(pool: PgPool) {
    let w = world(pool).await;
    let uri = format!("/api/projects/{}/assignable-people", w.p1);
    let (status, people) = call(&w, Method::GET, &uri, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<&str> = people
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec!["Arun", "Asha", "Lena"],
        "active studio users, alphabetical"
    );
    assert!(!names.contains(&"Riya"), "clients are never assignable");
    assert_eq!(
        call(&w, Method::GET, &uri, &w.arun_s, None).await,
        not_found()
    );
    assert_eq!(
        call(&w, Method::GET, &uri, &w.riya_s, None).await,
        not_found()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn forged_milestone_id_from_another_project_is_404(pool: PgPool) {
    let w = world(pool).await;
    let other: Uuid = sqlx::query_scalar("select id from app.milestones where project_id = $1")
        .bind(w.p2.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    // The lead may edit both projects, but a milestone is only reachable through its own project.
    for (method, suffix, body) in [
        (Method::PATCH, String::new(), Some(json!({ "name": "x" }))),
        (Method::DELETE, String::new(), None),
        (
            Method::PUT,
            "/status".to_string(),
            Some(json!({ "status": "done" })),
        ),
        (
            Method::PUT,
            "/assignees".to_string(),
            Some(json!({ "user_ids": [] })),
        ),
        (
            Method::POST,
            "/tasks".to_string(),
            Some(
                json!({ "name": "t", "planned_start": "2026-12-01", "planned_end": "2026-12-02" }),
            ),
        ),
    ] {
        let uri = format!("/api/projects/{}/milestones/{}{}", w.p1, other, suffix);
        assert_eq!(
            call(&w, method.clone(), &uri, &w.lena_s, body).await,
            not_found(),
            "{method} {suffix}"
        );
    }
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.milestones where name = 'Other'"
        )
        .await,
        1
    );
    // A task id that belongs to another milestone is equally unreachable.
    let task =
        w.h.studio
            .task(w.review, 0, "Blocking", d(12, 6), d(12, 8), None)
            .await
            .unwrap();
    let wrong = format!("{}/tasks/{}", ms_uri(&w, w.internal), task);
    assert_eq!(
        call(&w, Method::DELETE, &wrong, &w.lena_s, None).await,
        not_found()
    );
    let _ = (&w.company, w.lena, &w.asha_s);
}
