//! Plan 5 S2: `POST /api/projects/{id}/schedule/change`, the schedule's one write route.
//!
//! `cargo test -p api --test it schedule_change::`

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::MemberStatus;
use domain::capability::Cap;
use domain::clock::Clock;
use domain::ids::{MilestoneId, ProjectId, TaskId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

async fn post(w: &World, session: &str, project: ProjectId, body: Value) -> (StatusCode, Value) {
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/projects/{project}/schedule/change"),
            Some(session),
            Some(body),
        )
        .await;
    let status = res.status();
    (status, body_json(res).await)
}

fn move_milestone(m: MilestoneId, from: (&str, &str), to: (&str, &str)) -> Value {
    json!({
        "item": { "kind": "milestone", "id": m },
        "dates": { "start": to.0, "end": to.1 },
        "expected": { "start": from.0, "end": from.1, "assignees": [] },
        "accept": [],
    })
}

fn move_task(t: TaskId, from: (&str, &str), to: (&str, &str), assignee: Option<UserId>) -> Value {
    json!({
        "item": { "kind": "task", "id": t },
        "dates": { "start": to.0, "end": to.1 },
        "expected": { "start": from.0, "end": from.1, "assignees": assignee.into_iter().collect::<Vec<_>>() },
        "accept": [],
    })
}

struct World {
    h: Harness,
    lead: UserId,
    alpha: ProjectId,
    beta: ProjectId,
    plain: MilestoneId,
    other: MilestoneId,
    task: TaskId,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let alpha = s.project(company, "KES-1", "Alpha").await.unwrap();
    let beta = s.project(company, "KES-2", "Beta").await.unwrap();
    let plain = s
        .milestone(
            alpha,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(12, 7),
            d(12, 11),
        )
        .await
        .unwrap();
    let split = s
        .milestone(
            alpha,
            1,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 14),
            d(12, 18),
        )
        .await
        .unwrap();
    let task = s
        .task(split, 0, "Rig", d(12, 14), d(12, 15), None)
        .await
        .unwrap();
    let other = s
        .milestone(
            beta,
            0,
            "Comp",
            MilestoneKind::Internal,
            d(12, 7),
            d(12, 11),
        )
        .await
        .unwrap();
    World {
        h,
        lead,
        alpha,
        beta,
        plain,
        other,
        task,
    }
}

async fn stored(w: &World, m: MilestoneId) -> (NaiveDate, NaiveDate) {
    sqlx::query_as("select planned_start, planned_end from app.milestones where id = $1")
        .bind(m.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_free_move_applies_and_answers_what_happened(pool: PgPool) {
    let w = world(pool).await;
    let session = w.h.session_for(w.lead).await;
    let (status, body) = post(
        &w,
        &session,
        w.alpha,
        move_milestone(
            w.plain,
            ("2026-12-07", "2026-12-11"),
            ("2026-12-08", "2026-12-12"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "applied");
    assert_eq!(body["plan_status"], "draft");
    assert_eq!(body["shifted_tasks"], 0);
    assert_eq!(body["released"], json!([]));
    assert_eq!(body["warnings"], json!([]));
    assert_eq!(stored(&w, w.plain).await, (d(12, 8), d(12, 12)));

    let (status, body) = post(
        &w,
        &session,
        w.alpha,
        move_task(
            w.task,
            ("2026-12-14", "2026-12-15"),
            ("2026-12-15", "2026-12-16"),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // A refusal is a 422 with its code and writes nothing.
    for (what, body, code) in [
        (
            "end before start",
            move_milestone(
                w.plain,
                ("2026-12-08", "2026-12-12"),
                ("2026-12-10", "2026-12-09"),
            ),
            "bad_dates",
        ),
        (
            "nothing to change",
            move_milestone(
                w.plain,
                ("2026-12-08", "2026-12-12"),
                ("2026-12-08", "2026-12-12"),
            ),
            "nothing_to_change",
        ),
        (
            "a date nobody means",
            move_milestone(
                w.plain,
                ("2026-12-08", "2026-12-12"),
                ("2999-01-01", "2999-01-02"),
            ),
            "invalid_date",
        ),
    ] {
        let (status, res) = post(&w, &session, w.alpha, body).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{what}: {res}");
        assert_eq!(res["error"], code, "{what}");
    }
    assert_eq!(stored(&w, w.plain).await, (d(12, 8), d(12, 12)));
    // Not even JSON of the right shape: the plain bad request.
    let (status, _) = post(&w, &session, w.alpha, json!({ "item": "nope" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn needs_schedule_edit_and_project_caps(pool: PgPool) {
    let w = world(pool).await;
    let s = w.h.studio.clone();
    let body = || {
        move_milestone(
            w.plain,
            ("2026-12-07", "2026-12-11"),
            ("2026-12-08", "2026-12-12"),
        )
    };
    let role = |name: &'static str, caps: Vec<Cap>| {
        let s = s.clone();
        async move {
            s.role(Side::Studio, name, Some(ProjectScope::All), &caps)
                .await
                .unwrap()
        }
    };
    // Sees the schedule and may edit milestones on projects, but lacks `schedule.edit`.
    let view_only = role(
        "Viewer",
        vec![
            Cap::ProjectView,
            Cap::ScheduleViewAll,
            Cap::MilestoneEdit,
            Cap::TaskEdit,
            Cap::TaskAssign,
        ],
    )
    .await;
    let viewer = s.staff("Vik", "vik@xperie.nz", view_only).await.unwrap();
    let session = w.h.session_for(viewer).await;
    let (status, res) = post(&w, &session, w.alpha, body()).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{res}");
    assert_eq!(res, json!({ "error": "not_found" }));

    // `schedule.edit` and task caps, but no `milestone.edit`: milestone dates are the same 404,
    // task dates inside the milestone work, and growing the milestone is refused with a code
    // the web can explain (gate C-2), not the 404 it reads as "someone changed it".
    let tasks_only = role(
        "Tasks",
        vec![
            Cap::ProjectView,
            Cap::ScheduleViewAll,
            Cap::ScheduleEdit,
            Cap::TaskEdit,
        ],
    )
    .await;
    let tasker = s.staff("Tara", "tara@xperie.nz", tasks_only).await.unwrap();
    let session = w.h.session_for(tasker).await;
    let (status, _) = post(&w, &session, w.alpha, body()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, res) = post(
        &w,
        &session,
        w.alpha,
        move_task(
            w.task,
            ("2026-12-14", "2026-12-15"),
            ("2026-12-15", "2026-12-16"),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{res}");
    let mut grow = move_task(
        w.task,
        ("2026-12-15", "2026-12-16"),
        ("2026-12-17", "2026-12-22"),
        None,
    );
    grow["accept"] = json!(["extends_milestone"]);
    let (status, res) = post(&w, &session, w.alpha, grow).await;
    assert_eq!(
        status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "stretching the milestone needs milestone.edit: {res}"
    );
    assert_eq!(res, json!({ "error": "needs_milestone_edit" }));
    // Nor may they reassign: that is `task.assign`.
    let mut assign = move_task(
        w.task,
        ("2026-12-15", "2026-12-16"),
        ("2026-12-15", "2026-12-16"),
        None,
    );
    assign["assignee"] = json!({ "from": null, "to": tasker });
    assign["dates"] = Value::Null;
    let (status, _) = post(&w, &session, w.alpha, assign).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The lead may do all of it.
    let session = w.h.session_for(w.lead).await;
    let mut assign = move_task(
        w.task,
        ("2026-12-15", "2026-12-16"),
        ("2026-12-15", "2026-12-16"),
        None,
    );
    assign["assignee"] = json!({ "from": null, "to": w.lead });
    assign["dates"] = Value::Null;
    let (status, res) = post(&w, &session, w.alpha, assign).await;
    assert_eq!(status, StatusCode::OK, "{res}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_change_the_schedule(pool: PgPool) {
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
    let (status, res) = post(
        &w,
        &token.encode(),
        w.alpha,
        move_milestone(
            w.plain,
            ("2026-12-07", "2026-12-11"),
            ("2026-12-08", "2026-12-12"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{res}");
    assert_eq!(res["error"], "preview_read_only");
    assert_eq!(stored(&w, w.plain).await, (d(12, 7), d(12, 11)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_gets_not_found(pool: PgPool) {
    let w = world(pool).await;
    let s = w.h.studio.clone();
    let company = s.client_company("Lumen").await.unwrap();
    let client = s.client(company, "Riya", "riya@lumen.com").await.unwrap();
    s.member(
        w.alpha,
        client,
        Some(w.h.roles.client_lead),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    let session = w.h.session_for(client).await;
    let (status, res) = post(
        &w,
        &session,
        w.alpha,
        move_milestone(
            w.plain,
            ("2026-12-07", "2026-12-11"),
            ("2026-12-08", "2026-12-12"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(res, json!({ "error": "not_found" }));
    // Signed out too.
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/projects/{}/schedule/change", w.alpha),
            None,
            Some(json!({})),
        )
        .await;
    assert!(matches!(
        res.status(),
        StatusCode::NOT_FOUND | StatusCode::UNAUTHORIZED
    ));
    assert_eq!(stored(&w, w.plain).await, (d(12, 7), d(12, 11)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn forged_ids_from_another_project_are_404(pool: PgPool) {
    let w = world(pool).await;
    let session = w.h.session_for(w.lead).await;
    // Beta's milestone through Alpha's path, and one that does not exist: the same answer.
    for id in [w.other, MilestoneId::new()] {
        let (status, res) = post(
            &w,
            &session,
            w.alpha,
            move_milestone(
                id,
                ("2026-12-07", "2026-12-11"),
                ("2026-12-08", "2026-12-12"),
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{res}");
        assert_eq!(res, json!({ "error": "not_found" }));
    }
    // A task of Alpha through Beta's path.
    let (status, _) = post(
        &w,
        &session,
        w.beta,
        move_task(
            w.task,
            ("2026-12-14", "2026-12-15"),
            ("2026-12-15", "2026-12-16"),
            None,
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(stored(&w, w.other).await, (d(12, 7), d(12, 11)));
    // An unknown project path too.
    let (status, _) = post(
        &w,
        &session,
        ProjectId::new(),
        move_milestone(
            w.plain,
            ("2026-12-07", "2026-12-11"),
            ("2026-12-08", "2026-12-12"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn consent_round_trip(pool: PgPool) {
    let w = world(pool).await;
    let session = w.h.session_for(w.lead).await;
    let review =
        w.h.studio
            .milestone(
                w.alpha,
                2,
                "Layout review",
                MilestoneKind::Review,
                d(12, 21),
                d(12, 23),
            )
            .await
            .unwrap();
    sqlx::query("update app.projects set plan_status = 'sent' where id = $1")
        .bind(w.alpha.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let mut body = move_milestone(
        review,
        ("2026-12-21", "2026-12-23"),
        ("2026-12-22", "2026-12-24"),
    );
    let (status, res) = post(&w, &session, w.alpha, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "needs_consent");
    assert_eq!(res["needs"], json!(["withdraws_sent_plan"]));
    assert!(res.get("crossing").is_none_or(Value::is_null));
    assert_eq!(
        stored(&w, review).await,
        (d(12, 21), d(12, 23)),
        "nothing written yet"
    );
    // An unknown consent is a bad request, not silently ignored.
    body["accept"] = json!(["force"]);
    let (status, _) = post(&w, &session, w.alpha, body.clone()).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    body["accept"] = json!(["withdraws_sent_plan"]);
    let (status, res) = post(&w, &session, w.alpha, body).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "applied");
    assert_eq!(res["plan_status"], "draft");
    assert_eq!(stored(&w, review).await, (d(12, 22), d(12, 24)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_crossing_answers_who_may_do_what(pool: PgPool) {
    let w = world(pool).await;
    let session = w.h.session_for(w.lead).await;
    let review =
        w.h.studio
            .milestone(
                w.alpha,
                2,
                "Layout review",
                MilestoneKind::Review,
                d(12, 21),
                d(12, 23),
            )
            .await
            .unwrap();
    w.h.studio.agree(review, d(12, 24)).await.unwrap();
    w.h.studio.confirm_plan(w.alpha, w.lead).await.unwrap();
    let mut body = move_milestone(
        review,
        ("2026-12-21", "2026-12-23"),
        ("2026-12-22", "2026-12-26"),
    );
    body["accept"] = json!(["withdraws_sent_plan", "extends_milestone"]);
    let (status, res) = post(&w, &session, w.alpha, body).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "needs_consent");
    let c = &res["crossing"];
    assert_eq!(c["milestone"], json!(review));
    assert_eq!(c["milestone_name"], "Layout review");
    assert_eq!(c["agreed"], "2026-12-24");
    assert_eq!(c["wanted"], "2026-12-26");
    assert!(c["blocked"].is_null());
    assert_eq!(c["can_request"], true);
    assert_eq!(c["can_record"], true);
    // Where it would land if the client agrees (gate C-1); a milestone has no task name.
    assert_eq!(
        c["wanted_span"],
        json!({ "start": "2026-12-22", "end": "2026-12-26" })
    );
    assert!(c.get("task_name").is_none());
    assert_eq!(
        stored(&w, review).await,
        (d(12, 21), d(12, 23)),
        "the agreed date holds"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn stale_expected_is_409(pool: PgPool) {
    let w = world(pool).await;
    let session = w.h.session_for(w.lead).await;
    let (status, res) = post(
        &w,
        &session,
        w.alpha,
        move_milestone(
            w.plain,
            ("2026-12-06", "2026-12-10"),
            ("2026-12-08", "2026-12-12"),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{res}");
    assert_eq!(res["error"], "schedule_changed");
    assert_eq!(stored(&w, w.plain).await, (d(12, 7), d(12, 11)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reassigning_answers_who_lost_access(pool: PgPool) {
    let w = world(pool).await;
    let s = w.h.studio.clone();
    let arjun = s
        .staff("Arjun", "arjun@xperie.nz", w.h.roles.artist)
        .await
        .unwrap();
    let meera = s
        .staff("Meera", "meera@xperie.nz", w.h.roles.artist)
        .await
        .unwrap();
    sqlx::query("update app.tasks set assignee_user_id = $2 where id = $1")
        .bind(w.task.as_uuid())
        .bind(arjun.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    s.assign(w.alpha, arjun).await.unwrap();
    let session = w.h.session_for(w.lead).await;
    let mut body = json!({
        "item": { "kind": "task", "id": w.task },
        "assignee": { "from": arjun, "to": meera },
        "expected": { "start": "2026-12-14", "end": "2026-12-15", "assignees": [arjun] },
        "accept": [],
    });
    // Gate QA-2: it is his last work on the project, so he would lose access: asked first,
    // naming him, and nothing is written.
    let (status, res) = post(&w, &session, w.alpha, body.clone()).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "needs_consent");
    assert_eq!(res["needs"], json!(["removes_access"]));
    assert_eq!(
        res["removes_access"],
        json!({ "id": arjun, "name": "Arjun" })
    );
    let who: Option<uuid::Uuid> =
        sqlx::query_scalar("select assignee_user_id from app.tasks where id = $1")
            .bind(w.task.as_uuid())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(who, Some(arjun.as_uuid()));
    body["accept"] = json!(["removes_access"]);
    let (status, res) = post(&w, &session, w.alpha, body).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "applied");
    assert_eq!(res["released"], json!([{ "id": arjun, "name": "Arjun" }]));
}

/// Round 7 (5.3, owner B16): only the project's Lead takes a colleague off it, so the schedule
/// asks a non-Lead nothing about a colleague's access: moving Arjun's last work to Meera is
/// applied at once and Arjun stays on the project. Omar's own last work still asks about Omar.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_colleague_is_not_asked_about_access_that_does_not_end(pool: PgPool) {
    let w = world(pool).await;
    let s = w.h.studio.clone();
    let planner = s
        .role(
            Side::Studio,
            "Planner",
            Some(ProjectScope::Assigned),
            &[
                Cap::ProjectView,
                Cap::PeopleViewArtistNames,
                Cap::ScheduleViewAll,
                Cap::ScheduleEdit,
                Cap::MilestoneEdit,
                Cap::TaskEdit,
                Cap::TaskAssign,
            ],
        )
        .await
        .unwrap();
    let omar = s.staff("Omar", "omar@xperie.nz", planner).await.unwrap();
    let arjun = s
        .staff("Arjun", "arjun@xperie.nz", w.h.roles.artist)
        .await
        .unwrap();
    let meera = s
        .staff("Meera", "meera@xperie.nz", w.h.roles.artist)
        .await
        .unwrap();
    for u in [omar, arjun] {
        s.assign(w.alpha, u).await.unwrap();
    }
    sqlx::query("update app.tasks set assignee_user_id = $2 where id = $1")
        .bind(w.task.as_uuid())
        .bind(arjun.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let active = async |user: UserId| -> bool {
        sqlx::query_scalar(
            "select exists (select 1 from app.project_members \
                            where project_id = $1 and user_id = $2 and status = 'active')",
        )
        .bind(w.alpha.as_uuid())
        .bind(user.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
    };
    let reassign = |from: UserId, to: UserId| {
        json!({
            "item": { "kind": "task", "id": w.task },
            "assignee": { "from": from, "to": to },
            "expected": { "start": "2026-12-14", "end": "2026-12-15", "assignees": [from] },
            "accept": [],
        })
    };
    let session = w.h.session_for(omar).await;
    let (status, res) = post(&w, &session, w.alpha, reassign(arjun, meera)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "applied", "{res}");
    assert_eq!(res["released"], json!([]), "{res}");
    assert!(active(arjun).await, "Arjun stays on the project");

    // His own last work: asked first, naming only himself.
    let (status, res) = post(&w, &session, w.alpha, reassign(meera, omar)).await;
    assert_eq!(
        (status, res["status"].clone()),
        (StatusCode::OK, json!("applied")),
        "{res}"
    );
    let (status, res) = post(&w, &session, w.alpha, reassign(omar, meera)).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "needs_consent", "{res}");
    assert_eq!(res["needs"], json!(["removes_access"]));
    assert_eq!(res["removes_access"], json!({ "id": omar, "name": "Omar" }));
}

/// Audit 23 Dec, round 5, 6.2: the Schedule asks the question release answers
/// (`app.keeps_as_guest`). A share Arjun pressed and that still waits does not keep him on the
/// project (round 4, 7.2), so moving his last work to Meera asks for `removes_access` first.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_waiting_share_does_not_skip_the_access_question(pool: PgPool) {
    let w = world(pool).await;
    let s = w.h.studio.clone();
    let arjun = s
        .staff("Arjun", "arjun@xperie.nz", w.h.roles.artist)
        .await
        .unwrap();
    let meera = s
        .staff("Meera", "meera@xperie.nz", w.h.roles.artist)
        .await
        .unwrap();
    sqlx::query("update app.tasks set assignee_user_id = $2 where id = $1")
        .bind(w.task.as_uuid())
        .bind(arjun.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    s.assign(w.alpha, arjun).await.unwrap();
    // Arjun's draft on a review milestone of Alpha waits out its hold.
    let look = s
        .milestone(
            w.alpha,
            2,
            "Look",
            MilestoneKind::Review,
            d(12, 21),
            d(12, 22),
        )
        .await
        .unwrap();
    let v = s
        .version(db::testing::NewVersion::internal(look, 1, arjun))
        .await
        .unwrap();
    sqlx::query(
        "insert into app.pending_shares (version_id, studio_id, project_id, milestone_id, \
         asked_by, asked_at, due_at) \
         select id, studio_id, project_id, milestone_id, $2, $3, $3 from app.versions \
         where id = $1",
    )
    .bind(v)
    .bind(arjun.as_uuid())
    .bind(w.h.clock.now())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let session = w.h.session_for(w.lead).await;
    let body = json!({
        "item": { "kind": "task", "id": w.task },
        "assignee": { "from": arjun, "to": meera },
        "expected": { "start": "2026-12-14", "end": "2026-12-15", "assignees": [arjun] },
        "accept": [],
    });
    let (status, res) = post(&w, &session, w.alpha, body).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    assert_eq!(res["status"], "needs_consent", "{res}");
    assert_eq!(res["needs"], json!(["removes_access"]));
    assert_eq!(
        res["removes_access"],
        json!({ "id": arjun, "name": "Arjun" })
    );
}

/// Gate S-6: changing a task's assignee from the schedule needs `task.edit` too, as on the
/// project page; the read says so in `can_assign`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn task_reassign_needs_task_edit_too(pool: PgPool) {
    let w = world(pool).await;
    let s = w.h.studio.clone();
    let role = s
        .role(
            Side::Studio,
            "Assigner",
            Some(ProjectScope::All),
            &[
                Cap::ProjectView,
                Cap::ScheduleViewAll,
                Cap::ScheduleEdit,
                Cap::TaskAssign,
            ],
        )
        .await
        .unwrap();
    let pia = s.staff("Pia", "pia@xperie.nz", role).await.unwrap();
    let session = w.h.session_for(pia).await;
    let body = json!({
        "item": { "kind": "task", "id": w.task },
        "assignee": { "from": null, "to": w.lead },
        "expected": { "start": "2026-12-14", "end": "2026-12-15", "assignees": [] },
        "accept": [],
    });
    let (status, res) = post(&w, &session, w.alpha, body).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{res}");
    let res =
        w.h.call(
            Method::GET,
            "/api/schedule?from=2026-12-01&to=2026-12-31",
            Some(&session),
            None,
        )
        .await;
    let view = body_json(res).await;
    let task = view["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == json!(w.task))
        .cloned()
        .unwrap();
    assert_eq!(
        (task["can_assign"].clone(), task["can_stretch"].clone()),
        (json!(false), json!(false))
    );
    // A whole milestone (no tasks) is still given out with `task.assign` alone.
    let res =
        w.h.call(
            Method::GET,
            "/api/schedule?from=2026-12-01&to=2026-12-31",
            Some(&w.h.session_for(w.lead).await),
            None,
        )
        .await;
    let view = body_json(res).await;
    let task = view["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == json!(w.task))
        .cloned()
        .unwrap();
    assert_eq!(
        (task["can_assign"].clone(), task["can_stretch"].clone()),
        (json!(true), json!(true))
    );
}

/// Gate C-4: the refusals of a whole-milestone reassignment have their own codes.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_reassign_codes(pool: PgPool) {
    let w = world(pool).await;
    let session = w.h.session_for(w.lead).await;
    let split =
        sqlx::query_scalar::<_, uuid::Uuid>("select milestone_id from app.tasks where id = $1")
            .bind(w.task.as_uuid())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    let body = json!({
        "item": { "kind": "milestone", "id": split },
        "assignee": { "from": null, "to": w.lead },
        "expected": { "start": "2026-12-14", "end": "2026-12-18", "assignees": [] },
        "accept": [],
    });
    let (status, res) = post(&w, &session, w.alpha, body).await;
    assert_eq!(
        (status, res),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "assign_its_tasks" })
        )
    );
    let take = json!({
        "item": { "kind": "milestone", "id": w.plain },
        "assignee": { "from": null, "to": w.lead },
        "expected": { "start": "2026-12-07", "end": "2026-12-11", "assignees": [] },
        "accept": [],
    });
    let (status, res) = post(&w, &session, w.alpha, take).await;
    assert_eq!(status, StatusCode::OK, "{res}");
    let again = json!({
        "item": { "kind": "milestone", "id": w.plain },
        "assignee": { "from": null, "to": w.lead },
        "expected": { "start": "2026-12-07", "end": "2026-12-11", "assignees": [w.lead] },
        "accept": [],
    });
    let (status, res) = post(&w, &session, w.alpha, again).await;
    assert_eq!(
        (status, res),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "already_assigned" })
        )
    );
}
