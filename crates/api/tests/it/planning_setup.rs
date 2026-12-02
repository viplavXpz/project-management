//! Project setup over HTTP: companies, projects, templates, the working calendar and the
//! computed stage/health/turn on the project reads. Runs under a real `xp_app` login with a
//! `FixedClock` at Tue 2026-12-01 09:00 UTC (14:30 IST).

use crate::common::*;
use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::MemberStatus;
use domain::ids::{ClientCompanyId, ProjectId, UserId};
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
    asha_s: String,
    lena_s: String,
    arun_s: String,
    riya_s: String,
    arun: UserId,
}

/// Admin Asha, Lead Lena, Artist Arun (assigned to nothing), client lead Riya on a project "Alpha".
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
    let alpha = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let riya = h
        .studio
        .client(company, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(alpha, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    World {
        asha_s: h.session_for(asha).await,
        lena_s: h.session_for(lena).await,
        arun_s: h.session_for(arun).await,
        riya_s: h.session_for(riya).await,
        arun,
        company,
        h,
    }
}

async fn get(w: &World, uri: &str, s: &str) -> (StatusCode, Value) {
    let res = w.h.call(Method::GET, uri, Some(s), None).await;
    (res.status(), body_json(res).await)
}

async fn send(
    w: &World,
    method: Method,
    uri: &str,
    s: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let res = w.h.call(method, uri, Some(s), body).await;
    (res.status(), body_json(res).await)
}

fn not_found() -> Value {
    json!({ "error": "not_found" })
}

async fn count(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lead_creates_project_from_template(pool: PgPool) {
    let w = world(pool).await;
    // A company, a template, then a project from both.
    let (status, company) = send(
        &w,
        Method::POST,
        "/api/companies",
        &w.lena_s,
        Some(json!({ "name": "Falcon Films" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{company}");
    let (status, template) = send(
        &w,
        Method::POST,
        "/api/templates",
        &w.lena_s,
        Some(json!({ "name": "3D product video", "items": [
            { "name": "Layout review", "kind": "review" },
            { "name": "Lighting", "kind": "internal" },
            { "name": "Final delivery", "kind": "delivery" },
        ]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{template}");
    let (status, created) = send(
        &w,
        Method::POST,
        "/api/projects",
        &w.lena_s,
        Some(json!({
            "company_id": company["id"], "code": "FAL-1", "name": "Spring launch",
            "job_type": "3D video", "round_limit": 4, "feedback_send_mode": "client_lead_only",
            "template_id": template["id"],
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let id = created["id"].as_str().unwrap().to_string();
    let (status, project) = get(&w, &format!("/api/projects/{id}"), &w.lena_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(project["code"], "FAL-1");
    assert_eq!(project["client_company_name"], "Falcon Films");
    assert_eq!(project["job_type"], "3D video");
    assert_eq!(
        (
            project["round_limit"].as_i64(),
            project["feedback_send_mode"].as_str()
        ),
        (Some(4), Some("client_lead_only"))
    );
    assert_eq!(
        (
            project["stage"].as_str(),
            project["turn"].as_str(),
            project["plan_status"].as_str()
        ),
        (Some("setting_up"), Some("studio"), Some("draft"))
    );
    assert_eq!(
        project["delivery_date"], "2026-12-01",
        "the template's delivery milestone, dated today IST"
    );
    let kinds: Vec<(String, String)> = sqlx::query_as(
        "select name, kind from app.milestones where project_id = $1 order by position",
    )
    .bind(Uuid::parse_str(&id).unwrap())
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(kinds.len(), 3);
    assert_eq!(
        kinds[2],
        ("Final delivery".to_string(), "delivery".to_string())
    );
    for action in ["company.created", "template.created", "project.created"] {
        assert_eq!(
            count(
                &w,
                &format!("select count(*) from app.audit_events where action = '{action}'")
            )
            .await,
            1,
            "{action}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_cannot_create_project_404(pool: PgPool) {
    let w = world(pool).await;
    let body = json!({ "company_id": w.company.as_uuid(), "code": "X-1", "name": "Nope" });
    for method_uri in [
        (Method::POST, "/api/projects"),
        (Method::POST, "/api/companies"),
        (Method::POST, "/api/templates"),
    ] {
        let (status, reply) = send(
            &w,
            method_uri.0,
            method_uri.1,
            &w.arun_s,
            Some(body.clone()),
        )
        .await;
        assert_eq!(
            (status, reply),
            (StatusCode::NOT_FOUND, not_found()),
            "{}",
            method_uri.1
        );
    }
    assert_eq!(
        count(&w, "select count(*) from app.projects where code = 'X-1'").await,
        0
    );
    let _ = w.arun;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_call_company_template_or_calendar_routes_404(pool: PgPool) {
    let w = world(pool).await;
    for (method, uri) in [
        (Method::GET, "/api/companies"),
        (Method::POST, "/api/companies"),
        (Method::GET, "/api/templates"),
        (Method::POST, "/api/projects"),
        (Method::GET, "/api/projects/counters"),
        (Method::GET, "/api/admin/calendar"),
        (Method::PUT, "/api/admin/calendar"),
    ] {
        let (status, reply) = send(&w, method.clone(), uri, &w.riya_s, Some(json!({}))).await;
        assert_eq!(
            (status, reply),
            (StatusCode::NOT_FOUND, not_found()),
            "{method} {uri}"
        );
    }
    // A Lead is not an Admin: no calendar.
    let (status, _) = get(&w, "/api/admin/calendar", &w.lena_s).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn creation_errors_are_specific(pool: PgPool) {
    let w = world(pool).await;
    let company = w.company.as_uuid();
    let post =
        async |body: Value| send(&w, Method::POST, "/api/projects", &w.lena_s, Some(body)).await;
    let ok = post(json!({ "company_id": company, "code": "A-1", "name": "One" })).await;
    assert_eq!(ok.0, StatusCode::CREATED);
    let dup = post(json!({ "company_id": company, "code": "A-1", "name": "Again" })).await;
    assert_eq!(
        dup,
        (StatusCode::CONFLICT, json!({ "error": "code_taken" }))
    );
    let cases = [
        (
            json!({ "company_id": company, "code": "  ", "name": "x" }),
            "invalid_code",
        ),
        (
            json!({ "company_id": company, "code": "B-1", "name": "" }),
            "invalid_name",
        ),
        (
            json!({ "company_id": company, "code": "B-2", "name": "x", "round_limit": 99 }),
            "invalid_round_limit",
        ),
        (
            json!({ "company_id": company, "code": "B-3", "name": "x", "round_limit": -1 }),
            "invalid_round_limit",
        ),
        (
            json!({ "company_id": company, "code": "B-4", "name": "x", "feedback_send_mode": "anyone" }),
            "invalid_send_mode",
        ),
        (
            json!({ "company_id": Uuid::now_v7(), "code": "B-5", "name": "x" }),
            "unknown_company",
        ),
        (
            json!({ "company_id": company, "code": "B-6", "name": "x", "template_id": Uuid::now_v7() }),
            "unknown_template",
        ),
    ];
    for (body, code) in cases {
        let reply = post(body).await;
        assert_eq!(
            reply,
            (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code })),
            "{code}"
        );
    }
    let (status, reply) = send(
        &w,
        Method::POST,
        "/api/projects",
        &w.lena_s,
        Some(json!({ "nonsense": true })),
    )
    .await;
    assert_eq!(
        (status, reply),
        (
            StatusCode::BAD_REQUEST,
            json!({ "error": "invalid_request", "field": "nonsense" })
        )
    );
    // Only the first project was created.
    assert_eq!(
        count(
            &w,
            "select count(*) from app.projects where code like 'A-%' or code like 'B-%'"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn project_codes_ignore_case_and_have_no_spaces(pool: PgPool) {
    // QA A-3: "QA-A1" and "qa-a1" were two different projects; codes with spaces were accepted.
    let w = world(pool).await;
    let company = w.company.as_uuid();
    let post = async |code: &str| {
        send(
            &w,
            Method::POST,
            "/api/projects",
            &w.lena_s,
            Some(json!({ "company_id": company, "code": code, "name": "x" })),
        )
        .await
    };
    assert_eq!(post("QA-A1").await.0, StatusCode::CREATED);
    assert_eq!(
        post("qa-a1").await,
        (StatusCode::CONFLICT, json!({ "error": "code_taken" }))
    );
    assert_eq!(
        post("KES-1").await,
        (StatusCode::CONFLICT, json!({ "error": "code_taken" })),
        "the seeded project's code"
    );
    assert_eq!(
        post("QA A5").await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "invalid_code" })
        )
    );
    assert_eq!(
        post("  QA-A6  ").await.0,
        StatusCode::CREATED,
        "surrounding spaces are trimmed"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn control_characters_in_free_text_are_refused_not_a_500(pool: PgPool) {
    // Final-review minor: a NUL in any free text used to reach PostgreSQL and come back as a 500.
    let w = world(pool).await;
    let company = w.company.as_uuid();
    let cases = [
        (
            "/api/projects",
            json!({ "company_id": company, "code": "QA-N1", "name": "bad\u{0}name" }),
            // Plan 8 H6: refused for every route before the handler (`security::json_strings`).
            "bad_characters",
        ),
        (
            "/api/projects",
            json!({ "company_id": company, "code": "QA\u{0}N2", "name": "ok" }),
            "bad_characters",
        ),
        (
            "/api/companies",
            json!({ "name": "Bad\u{0}Co" }),
            "bad_characters",
        ),
    ];
    for (uri, body, code) in cases {
        assert_eq!(
            send(&w, Method::POST, uri, &w.lena_s, Some(body)).await,
            (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code })),
            "{uri}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn company_names_and_templates_reject_duplicates_and_bad_lists(pool: PgPool) {
    let w = world(pool).await;
    let (status, reply) = send(
        &w,
        Method::POST,
        "/api/companies",
        &w.lena_s,
        Some(json!({ "name": "KESTREL" })),
    )
    .await;
    assert_eq!(
        (status, reply),
        (StatusCode::CONFLICT, json!({ "error": "name_taken" }))
    );
    let no_delivery =
        json!({ "name": "T1", "items": [{ "name": "Only review", "kind": "review" }] });
    let (status, reply) = send(
        &w,
        Method::POST,
        "/api/templates",
        &w.lena_s,
        Some(no_delivery),
    )
    .await;
    assert_eq!(
        (status, reply),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "delivery_required" })
        )
    );
    let empty = json!({ "name": "T2", "items": [] });
    let (status, reply) = send(&w, Method::POST, "/api/templates", &w.lena_s, Some(empty)).await;
    assert_eq!(
        (status, reply),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "empty_plan" })
        )
    );
    // Apply twice: the second time the project is no longer empty.
    let ok = json!({ "name": "T3", "items": [{ "name": "Delivery", "kind": "delivery" }] });
    let (_, tpl) = send(&w, Method::POST, "/api/templates", &w.lena_s, Some(ok)).await;
    let (_, created) = send(
        &w,
        Method::POST,
        "/api/projects",
        &w.lena_s,
        Some(json!({ "company_id": w.company.as_uuid(), "code": "T-1", "name": "T" })),
    )
    .await;
    let uri = format!(
        "/api/projects/{}/templates/{}/apply",
        created["id"].as_str().unwrap(),
        tpl["id"].as_str().unwrap()
    );
    let (first, _) = send(
        &w,
        Method::POST,
        &uri,
        &w.lena_s,
        Some(json!({ "start_date": "2026-12-10" })),
    )
    .await;
    assert_eq!(first, StatusCode::NO_CONTENT);
    let (second, reply) = send(&w, Method::POST, &uri, &w.lena_s, Some(json!({}))).await;
    assert_eq!(
        (second, reply),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "project_not_empty" })
        )
    );
    // Deleting the template leaves the project's milestones alone.
    let (status, _) = send(
        &w,
        Method::DELETE,
        &format!("/api/templates/{}", tpl["id"].as_str().unwrap()),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        count(
            &w,
            "select count(*) from app.milestones where name = 'Delivery'"
        )
        .await,
        1
    );
}

/// A project with one Delivery milestone at the given dates, plan state and optional pending request.
async fn project_with_delivery(
    w: &World,
    code: &str,
    planned_end: NaiveDate,
    agreed: Option<NaiveDate>,
    plan: &str,
) -> ProjectId {
    let s = &w.h.studio;
    let p = s.project(w.company, code, code).await.unwrap();
    let m = s
        .milestone(
            p,
            0,
            "Delivery",
            MilestoneKind::Delivery,
            d(11, 1),
            planned_end,
        )
        .await
        .unwrap();
    if let Some(date) = agreed {
        s.agree(m, date).await.unwrap();
    }
    sqlx::query("update app.projects set plan_status = $2 where id = $1")
        .bind(p.as_uuid())
        .bind(plan)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    p
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn list_counters_and_computed_fields_match_the_projects(pool: PgPool) {
    let w = world(pool).await;
    // Clock: Tuesday 1 Dec 2026 (IST); this week is Mon 30 Nov to Sun 6 Dec.
    let on_track_this_week =
        project_with_delivery(&w, "A", d(12, 3), Some(d(12, 3)), "confirmed").await;
    let late = project_with_delivery(&w, "B", d(11, 20), Some(d(11, 20)), "confirmed").await;
    let waiting = project_with_delivery(&w, "C", d(12, 20), None, "sent").await;
    let at_risk = project_with_delivery(&w, "F", d(12, 20), Some(d(12, 20)), "confirmed").await;
    let delivered = project_with_delivery(&w, "D", d(11, 20), Some(d(11, 20)), "confirmed").await;
    let archived = project_with_delivery(&w, "E", d(11, 20), Some(d(11, 20)), "confirmed").await;
    sqlx::query(
        "update app.milestones set status = 'done', completed_at = now() where project_id = $1",
    )
    .bind(delivered.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(archived.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let milestone: Uuid = sqlx::query_scalar("select id from app.milestones where project_id = $1")
        .bind(at_risk.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.date_change_requests (studio_id, project_id, milestone_id, from_date, to_date, reason, requested_by, requested_at) \
         values ($1, $2, $3, '2026-12-20', '2026-12-24', 'Assets late', $4, now())",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(at_risk.as_uuid())
    .bind(milestone)
    .bind(w.arun.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();

    let (status, list) = get(&w, "/api/projects", &w.asha_s).await;
    assert_eq!(status, StatusCode::OK);
    let by_code = |code: &str| -> Value {
        list.as_array()
            .unwrap()
            .iter()
            .find(|p| p["code"] == code)
            .cloned()
            .unwrap_or_else(|| panic!("no {code}"))
    };
    let summary = |code: &str| {
        let p = by_code(code);
        (
            p["stage"].as_str().unwrap().to_string(),
            p["health"].as_str().unwrap().to_string(),
            p["turn"].as_str().unwrap().to_string(),
        )
    };
    assert_eq!(
        summary("A"),
        ("in_production".into(), "on_track".into(), "studio".into())
    );
    assert_eq!(
        summary("B"),
        ("in_production".into(), "late".into(), "studio".into())
    );
    assert_eq!(
        summary("C"),
        ("setting_up".into(), "on_track".into(), "client".into())
    );
    assert_eq!(
        summary("F"),
        ("with_client".into(), "at_risk".into(), "client".into())
    );
    assert_eq!(summary("D").0, "delivered");
    assert!(
        list.as_array().unwrap().iter().all(|p| p["code"] != "E"),
        "archived hidden by default"
    );
    assert_eq!(by_code("A")["delivery_date"], "2026-12-03");
    // Archived projects stay readable and can be listed on request.
    let (_, with_archived) = get(&w, "/api/projects?include_archived=true", &w.asha_s).await;
    assert!(
        with_archived
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["code"] == "E" && p["archived"] == true)
    );
    let (status, direct) = get(&w, &format!("/api/projects/{archived}"), &w.asha_s).await;
    assert_eq!(
        (status, direct["archived"].clone()),
        (StatusCode::OK, json!(true))
    );

    let (status, counters) = get(&w, "/api/projects/counters", &w.asha_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        counters,
        json!({ "waiting_on_client": 2, "at_risk": 1, "late": 1, "due_this_week": 1, "client_overdue": 0 })
    );
    let _ = (on_track_this_week, late, waiting);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_and_client_project_detail_shapes_differ(pool: PgPool) {
    let w = world(pool).await;
    let alpha: Uuid = sqlx::query_scalar("select id from app.projects where code = 'KES-1'")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.projects set job_type = '3D video' where id = $1")
        .bind(alpha)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let (_, client) = get(&w, &format!("/api/projects/{alpha}"), &w.riya_s).await;
    let text = client.to_string();
    for secret in [
        "KES-1",
        "Kestrel",
        "3D video",
        "client_company_name",
        "job_type",
        "feedback_send_mode",
        "code",
    ] {
        assert!(!text.contains(secret), "client body leaks {secret}: {text}");
    }
    let (_, studio) = get(&w, &format!("/api/projects/{alpha}"), &w.lena_s).await;
    assert_eq!(studio["job_type"], "3D video");
    // The studio note is shown to both audiences once posted.
    sqlx::query(
        "insert into app.studio_notes (studio_id, project_id, body, posted_by, posted_at) \
         select studio_id, id, 'Render queue is busy', $2, now() from app.projects where id = $1",
    )
    .bind(alpha)
    .bind(w.arun.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let (_, client) = get(&w, &format!("/api/projects/{alpha}"), &w.riya_s).await;
    assert_eq!(client["studio_note"]["body"], "Render queue is busy");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn edit_and_archive_need_their_capabilities_and_are_audited(pool: PgPool) {
    let w = world(pool).await;
    let alpha: Uuid = sqlx::query_scalar("select id from app.projects where code = 'KES-1'")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    let uri = format!("/api/projects/{alpha}");
    // The artist (not assigned) and the client get the uniform 404.
    for s in [&w.arun_s, &w.riya_s] {
        let (status, reply) = send(
            &w,
            Method::PATCH,
            &uri,
            s,
            Some(json!({ "name": "Hacked" })),
        )
        .await;
        assert_eq!((status, reply), (StatusCode::NOT_FOUND, not_found()));
        let (status, _) = send(&w, Method::POST, &format!("{uri}/archive"), s, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    let (status, _) = send(
        &w,
        Method::PATCH,
        &uri,
        &w.lena_s,
        Some(json!({ "name": "Alpha v2", "job_type": "", "round_limit": 5 })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, p) = get(&w, &uri, &w.lena_s).await;
    assert_eq!(
        (p["name"].as_str(), p["round_limit"].as_i64()),
        (Some("Alpha v2"), Some(5))
    );
    let (status, _) = send(&w, Method::POST, &format!("{uri}/archive"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, p) = get(&w, &uri, &w.lena_s).await;
    assert_eq!(p["archived"], true);
    let (status, _) = send(
        &w,
        Method::POST,
        &format!("{uri}/unarchive"),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    for action in ["project.updated", "project.archived", "project.unarchived"] {
        assert_eq!(
            count(
                &w,
                &format!("select count(*) from app.audit_events where action = '{action}'")
            )
            .await,
            1,
            "{action}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn calendar_round_trip_requires_settings_manage(pool: PgPool) {
    let w = world(pool).await;
    let (status, cal) = get(&w, "/api/admin/calendar", &w.asha_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        cal,
        json!({ "weekdays": [1, 2, 3, 4, 5, 6], "day_start": "09:00", "day_end": "18:00", "holidays": [] })
    );
    let next = json!({
        "weekdays": [1, 2, 3, 4, 5],
        "day_start": "10:00", "day_end": "19:00",
        "holidays": [{ "date": "2026-12-25", "name": "Christmas" }, { "date": "2027-01-26", "name": "Republic Day" }],
    });
    let (status, saved) = send(
        &w,
        Method::PUT,
        "/api/admin/calendar",
        &w.asha_s,
        Some(next.clone()),
    )
    .await;
    assert_eq!((status, saved), (StatusCode::OK, next));
    for (body, code) in [
        (
            json!({ "weekdays": [], "day_start": "09:00", "day_end": "18:00", "holidays": [] }),
            "invalid_weekdays",
        ),
        (
            json!({ "weekdays": [8], "day_start": "09:00", "day_end": "18:00", "holidays": [] }),
            "invalid_weekdays",
        ),
        (
            json!({ "weekdays": [1], "day_start": "18:00", "day_end": "09:00", "holidays": [] }),
            "invalid_hours",
        ),
        (
            json!({ "weekdays": [1], "day_start": "nine", "day_end": "18:00", "holidays": [] }),
            "invalid_hours",
        ),
        (
            json!({ "weekdays": [1], "day_start": "09:00", "day_end": "18:00", "holidays": [{ "date": "2026-12-25", "name": " " }] }),
            "invalid_holidays",
        ),
    ] {
        let reply = send(
            &w,
            Method::PUT,
            "/api/admin/calendar",
            &w.asha_s,
            Some(body),
        )
        .await;
        assert_eq!(
            reply,
            (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code })),
            "{code}"
        );
    }
    assert_eq!(
        count(
            &w,
            "select count(*) from app.audit_events where action = 'calendar.updated'"
        )
        .await,
        1
    );
}
