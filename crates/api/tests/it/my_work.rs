//! Plan 5 S4: `GET /api/me/work` and `PUT /api/me/work/{tasks|milestones}/{id}/status`.
//!
//! `cargo test -p api --test it my_work::`

use axum::http::{Method, StatusCode};
use chrono::{Duration, NaiveDate};
use db::testing::MemberStatus;
use domain::capability::Cap;
use domain::clock::Clock;
use domain::ids::{MilestoneId, ProjectId, TaskId, UserId};
use domain::planning::{MilestoneKind, today_ist};
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

struct World {
    h: Harness,
    meera: UserId,
    ravi: UserId,
    lead: UserId,
    client: UserId,
    alpha: ProjectId,
    beta: ProjectId,
    today: NaiveDate,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let today = today_ist(h.clock.now());
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let meera = s
        .staff("Meera", "meera@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let ravi = s
        .staff("Ravi", "ravi@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let client = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let alpha = s.project(company, "KES-1", "Alpha").await.unwrap();
    s.member(
        alpha,
        client,
        Some(h.roles.client_lead),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    let beta = s.project(company, "KES-2", "Beta").await.unwrap();
    s.assign(alpha, meera).await.unwrap();
    s.assign(alpha, ravi).await.unwrap();
    s.assign(beta, meera).await.unwrap();
    World {
        h,
        meera,
        ravi,
        lead,
        client,
        alpha,
        beta,
        today,
    }
}

impl World {
    fn day(&self, n: i64) -> NaiveDate {
        self.today + Duration::days(n)
    }

    async fn milestone(
        &self,
        pos: i32,
        name: &str,
        kind: MilestoneKind,
        a: i64,
        b: i64,
    ) -> MilestoneId {
        self.h
            .studio
            .milestone(self.alpha, pos, name, kind, self.day(a), self.day(b))
            .await
            .unwrap()
    }

    async fn whole(&self, m: MilestoneId, user: UserId) {
        sqlx::query(
            "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
             select $1, $2, $3, project_id from app.milestones where id = $1",
        )
        .bind(m.as_uuid())
        .bind(user.as_uuid())
        .bind(self.h.studio.id.as_uuid())
        .execute(&self.h.db.admin)
        .await
        .unwrap();
    }

    async fn beta_milestone(
        &self,
        pos: i32,
        name: &str,
        kind: MilestoneKind,
        a: i64,
        b: i64,
    ) -> MilestoneId {
        self.h
            .studio
            .milestone(self.beta, pos, name, kind, self.day(a), self.day(b))
            .await
            .unwrap()
    }

    async fn task(
        &self,
        m: MilestoneId,
        pos: i32,
        name: &str,
        a: i64,
        b: i64,
        who: Option<UserId>,
    ) -> TaskId {
        self.h
            .studio
            .task(m, pos, name, self.day(a), self.day(b), who)
            .await
            .unwrap()
    }

    async fn get(&self, who: UserId) -> (StatusCode, Value) {
        let s = self.h.session_for(who).await;
        let res = self
            .h
            .call(Method::GET, "/api/me/work", Some(&s), None)
            .await;
        (res.status(), body_json(res).await)
    }

    async fn put(&self, who: UserId, path: &str, status: &str) -> (StatusCode, Value) {
        let s = self.h.session_for(who).await;
        let res = self
            .h
            .call(
                Method::PUT,
                path,
                Some(&s),
                Some(json!({ "status": status })),
            )
            .await;
        (res.status(), body_json(res).await)
    }
}

fn items<'a>(body: &'a Value, group: &str) -> Vec<&'a Value> {
    body["groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["group"] == group)
        .map(|g| g["items"].as_array().unwrap().iter().collect())
        .unwrap_or_default()
}

fn names(list: &[&Value]) -> Vec<String> {
    list.iter()
        .map(|i| i["name"].as_str().unwrap().to_string())
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn my_work_is_only_mine(pool: PgPool) {
    let w = world(pool).await;
    let mine = w
        .milestone(0, "Modelling", MilestoneKind::Internal, -3, 4)
        .await;
    w.whole(mine, w.meera).await;
    let theirs = w
        .milestone(1, "Rigging", MilestoneKind::Internal, -3, 4)
        .await;
    w.whole(theirs, w.ravi).await;
    let split = w
        .milestone(2, "Lighting", MilestoneKind::Internal, 0, 12)
        .await;
    w.task(split, 0, "Key light", 0, 2, Some(w.meera)).await;
    w.task(split, 1, "Fill light", 0, 2, Some(w.ravi)).await;
    w.task(split, 2, "Unassigned", 0, 2, None).await;

    let (status, body) = w.get(w.meera).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["today"], json!(w.today));
    let all: Vec<String> = body["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| names(&g["items"].as_array().unwrap().iter().collect::<Vec<_>>()))
        .collect();
    let mut all_sorted = all.clone();
    all_sorted.sort();
    assert_eq!(all_sorted, vec!["Key light", "Modelling"], "{body}");
    assert_eq!(body["truncated"], false);

    // The other artist sees only theirs; a lead with no work of their own sees nothing.
    let (_, body) = w.get(w.ravi).await;
    let mut got: Vec<String> = body["groups"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| names(&g["items"].as_array().unwrap().iter().collect::<Vec<_>>()))
        .collect();
    got.sort();
    assert_eq!(got, vec!["Fill light", "Rigging"]);
    let (status, body) = w.get(w.lead).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body["groups"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["items"].as_array().unwrap().is_empty())
    );

    // A client gets the identical 404, signed-out too.
    let (status, body) = w.get(w.client).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body, json!({ "error": "not_found" }));
    let res = w.h.call(Method::GET, "/api/me/work", None, None).await;
    assert!(res.status() == StatusCode::UNAUTHORIZED || res.status() == StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn groups_are_in_order_and_carry_the_page_data(pool: PgPool) {
    let w = world(pool).await;
    let late = w
        .milestone(0, "Late one", MilestoneKind::Internal, -9, -2)
        .await;
    w.whole(late, w.meera).await;
    let due = w
        .milestone(1, "Due today", MilestoneKind::Internal, -1, 0)
        .await;
    w.whole(due, w.meera).await;
    let far = w
        .milestone(2, "Far away", MilestoneKind::Internal, 40, 50)
        .await;
    w.whole(far, w.meera).await;

    let (_, body) = w.get(w.meera).await;
    let order: Vec<&str> = body["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["group"].as_str().unwrap())
        .collect();
    assert_eq!(order, vec!["overdue", "today", "this_week", "later"]);
    assert_eq!(names(&items(&body, "overdue")), vec!["Late one"]);
    assert_eq!(names(&items(&body, "today")), vec!["Due today"]);
    assert_eq!(names(&items(&body, "later")), vec!["Far away"]);
    let late = items(&body, "overdue")[0];
    assert_eq!(late["working_days_left"], 0);
    assert_eq!(late["can_set_status"], true);
    assert_eq!(late["kind"], "milestone");
    assert_eq!(late["project"]["code"], "KES-1");
    assert_eq!(
        late["links"]["project"],
        json!(format!("/projects/{}", w.alpha))
    );
    assert!(late["links"]["delivery"].is_null());
    assert_eq!(body["week_end"].as_str().unwrap().len(), 10);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_sets_own_task_status(pool: PgPool) {
    let w = world(pool).await;
    let split = w
        .milestone(0, "Lighting", MilestoneKind::Internal, 0, 12)
        .await;
    let task = w.task(split, 0, "Key light", 0, 2, Some(w.meera)).await;
    let path = format!("/api/me/work/tasks/{task}/status");

    let (status, body) = w.put(w.meera, &path, "in_progress").await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let st: String = sqlx::query_scalar("select status from app.tasks where id = $1")
        .bind(task.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(st, "in_progress");
    let m: String = sqlx::query_scalar("select status from app.milestones where id = $1")
        .bind(split.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(m, "in_progress", "the split milestone follows its tasks");
    let audit: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'task.status' and data->>'source' = 'my_work' and actor_user_id = $1",
    )
    .bind(w.meera.as_uuid())
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(audit, 1);

    let (status, _) = w.put(w.meera, &path, "done").await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // Done work leaves the list.
    let (_, body) = w.get(w.meera).await;
    assert!(
        body["groups"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["items"].as_array().unwrap().is_empty())
    );

    // An internal milestone without tasks: allowed; a milestone with tasks: has_tasks.
    let whole = w
        .milestone(1, "Modelling", MilestoneKind::Internal, 0, 4)
        .await;
    w.whole(whole, w.meera).await;
    let (status, body) = w
        .put(
            w.meera,
            &format!("/api/me/work/milestones/{whole}/status"),
            "in_progress",
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let with_tasks = w
        .milestone(2, "Compositing", MilestoneKind::Internal, 0, 4)
        .await;
    w.whole(with_tasks, w.meera).await;
    w.task(with_tasks, 0, "Comp A", 0, 2, Some(w.ravi)).await;
    let (status, body) = w
        .put(
            w.meera,
            &format!("/api/me/work/milestones/{with_tasks}/status"),
            "done",
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body, json!({ "error": "has_tasks" }));
}

/// "Moved from 8-11 Dec" on every device: the dates of given-out work, from before the first of
/// the moves of the last three days.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moved_dates_say_where_they_were(pool: PgPool) {
    let w = world(pool).await;
    let m = w
        .milestone(0, "Modelling", MilestoneKind::Internal, 1, 3)
        .await;
    let move_to = async |a: i64, b: i64| {
        sqlx::query("update app.milestones set planned_start = $2, planned_end = $3 where id = $1")
            .bind(m.as_uuid())
            .bind(w.day(a))
            .bind(w.day(b))
            .execute(&w.h.db.admin)
            .await
            .unwrap();
    };
    let moved = async || {
        let (_, body) = w.get(w.meera).await;
        let groups = body["groups"].as_array().unwrap();
        let mut all = groups.iter().flat_map(|g| g["items"].as_array().unwrap());
        all.next().expect("the one item")["moved_from"].clone()
    };
    // Nobody had the work yet: nothing moved for anybody.
    move_to(2, 4).await;
    w.whole(m, w.meera).await;
    assert_eq!(moved().await, Value::Null);
    move_to(3, 5).await;
    move_to(6, 8).await;
    assert_eq!(
        moved().await,
        json!({ "start": w.day(2), "end": w.day(4) }),
        "from the first dates"
    );
    move_to(2, 4).await;
    assert_eq!(moved().await, Value::Null, "back where it was");
    move_to(3, 5).await;
    // Eight days before the test's own clock (the database stamps moves with the real time, and
    // the test clock stays on its fixed day).
    sqlx::query("update app.milestones set moved_at = $1 - interval '8 days'")
        .bind(w.h.clock.now())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(moved().await, Value::Null, "old news");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cannot_set_someone_elses_status_404(pool: PgPool) {
    let w = world(pool).await;
    let split = w
        .milestone(0, "Lighting", MilestoneKind::Internal, 0, 12)
        .await;
    let task = w.task(split, 0, "Key light", 0, 2, Some(w.meera)).await;
    let whole = w
        .milestone(1, "Modelling", MilestoneKind::Internal, 0, 4)
        .await;
    w.whole(whole, w.meera).await;
    let unassigned = w.task(split, 1, "Nobody", 0, 2, None).await;

    let t = format!("/api/me/work/tasks/{task}/status");
    let m = format!("/api/me/work/milestones/{whole}/status");
    for who in [w.ravi, w.lead, w.client] {
        for path in [&t, &m] {
            let (status, body) = w.put(who, path, "done").await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert_eq!(body, json!({ "error": "not_found" }));
        }
    }
    let (status, _) = w
        .put(
            w.meera,
            &format!("/api/me/work/tasks/{unassigned}/status"),
            "done",
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = w
        .put(w.meera, "/api/me/work/tasks/not-an-id/status", "done")
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let st: String = sqlx::query_scalar("select status from app.tasks where id = $1")
        .bind(task.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(st, "not_started", "nothing was written");

    // A custom role without the capability: the same 404 for its own task.
    let plain =
        w.h.studio
            .role(
                Side::Studio,
                "Plain",
                Some(ProjectScope::Assigned),
                &[Cap::ProjectView],
            )
            .await
            .unwrap();
    let pat =
        w.h.studio
            .staff("Pat", "pat@xperie.nz", plain)
            .await
            .unwrap();
    w.h.studio.assign(w.alpha, pat).await.unwrap();
    let pats = w.task(split, 2, "Pat's", 0, 2, Some(pat)).await;
    let (status, _) = w
        .put(pat, &format!("/api/me/work/tasks/{pats}/status"), "done")
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, body) = w.get(pat).await;
    let pat_item = items(&body, "today")
        .into_iter()
        .chain(items(&body, "this_week"))
        .next()
        .cloned();
    assert_eq!(
        pat_item.expect("pat sees their task")["can_set_status"],
        false
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn review_and_delivery_milestones_not_settable_here(pool: PgPool) {
    let w = world(pool).await;
    let review = w
        .milestone(0, "Client review", MilestoneKind::Review, 0, 4)
        .await;
    w.whole(review, w.meera).await;
    let delivery = w
        .milestone(1, "Delivery", MilestoneKind::Delivery, 5, 9)
        .await;
    w.whole(delivery, w.meera).await;
    for m in [review, delivery] {
        let (status, body) = w
            .put(
                w.meera,
                &format!("/api/me/work/milestones/{m}/status"),
                "done",
            )
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body, json!({ "error": "status_not_here" }));
    }
    let (_, body) = w.get(w.meera).await;
    for group in ["today", "this_week", "later"] {
        for item in items(&body, group) {
            assert_eq!(item["can_set_status"], false, "{item}");
        }
    }
    // A task inside a review milestone is the artist's own work.
    let r2 = w
        .milestone(2, "Second review", MilestoneKind::Review, 0, 4)
        .await;
    let t = w.task(r2, 0, "Prep cut", 0, 2, Some(w.meera)).await;
    let (status, _) = w
        .put(
            w.meera,
            &format!("/api/me/work/tasks/{t}/status"),
            "in_progress",
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

/// Gate S-1: an artist never finishes a task of a review or delivery milestone from My work:
/// the last one would complete the milestone (Delivered) without the client's approval or the
/// release. They may still start it; `can_set_done` says Done is not offered.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn review_and_delivery_tasks_are_not_finished_here(pool: PgPool) {
    let w = world(pool).await;
    w.h.studio.confirm_plan(w.alpha, w.lead).await.unwrap();
    let delivery = w
        .milestone(0, "Delivery", MilestoneKind::Delivery, 0, 4)
        .await;
    let export = w.task(delivery, 0, "Export", 0, 2, Some(w.meera)).await;
    let review = w
        .milestone(1, "Client review", MilestoneKind::Review, 5, 9)
        .await;
    let cut = w.task(review, 0, "Prep cut", 5, 7, Some(w.meera)).await;
    let internal = w
        .milestone(2, "Lighting", MilestoneKind::Internal, 0, 4)
        .await;
    let key = w.task(internal, 0, "Key light", 0, 2, Some(w.meera)).await;
    for (t, m) in [(export, delivery), (cut, review)] {
        let path = format!("/api/me/work/tasks/{t}/status");
        let (status, body) = w.put(w.meera, &path, "done").await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body, json!({ "error": "status_not_here" }));
        let (st, ms): (String, String) = sqlx::query_as(
            "select t.status, m.status from app.tasks t join app.milestones m on m.id = t.milestone_id where t.id = $1",
        )
        .bind(t.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
        assert_eq!(
            (st.as_str(), ms.as_str()),
            ("not_started", "not_started"),
            "{m}"
        );
        let (status, _) = w.put(w.meera, &path, "in_progress").await;
        assert_eq!(status, StatusCode::NO_CONTENT, "starting it is fine");
    }
    let (_, body) = w.get(w.meera).await;
    let all: Vec<&Value> = ["overdue", "today", "this_week", "later"]
        .iter()
        .flat_map(|g| items(&body, g))
        .collect();
    for item in all {
        let internal = item["milestone"]["kind"] == "internal";
        assert_eq!(item["can_set_status"], true, "{item}");
        assert_eq!(item["can_set_done"], json!(internal), "{item}");
    }
    let (status, _) = w
        .put(w.meera, &format!("/api/me/work/tasks/{key}/status"), "done")
        .await;
    assert_eq!(
        status,
        StatusCode::NO_CONTENT,
        "an internal task is finished here"
    );
}

/// Gate C-6: work whose dates are a template's placeholder stays in My work, never as
/// Overdue: it is listed last under Later with `is_placeholder` ("Dates not set yet").
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn placeholder_work_is_never_overdue(pool: PgPool) {
    let w = world(pool).await;
    let template = w
        .milestone(0, "From template", MilestoneKind::Internal, -20, -10)
        .await;
    w.whole(template, w.meera).await;
    let split = w
        .milestone(1, "Template split", MilestoneKind::Internal, -5, 1)
        .await;
    w.task(split, 0, "Template task", -5, 0, Some(w.meera))
        .await;
    sqlx::query("update app.milestones set dates_placeholder = true where id = any($1)")
        .bind(vec![template.as_uuid(), split.as_uuid()])
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let real = w
        .milestone(2, "Real late", MilestoneKind::Internal, -9, -2)
        .await;
    w.whole(real, w.meera).await;
    let far = w
        .milestone(3, "Far away", MilestoneKind::Internal, 40, 50)
        .await;
    w.whole(far, w.meera).await;
    let (_, body) = w.get(w.meera).await;
    assert_eq!(names(&items(&body, "overdue")), vec!["Real late"]);
    assert_eq!(names(&items(&body, "today")), Vec::<String>::new());
    assert_eq!(
        names(&items(&body, "later")),
        vec!["Far away", "From template", "Template task"],
        "real dates first"
    );
    let later = items(&body, "later");
    assert_eq!(later[0]["is_placeholder"], false);
    assert_eq!(later[1]["is_placeholder"], true);
    assert_eq!(later[2]["is_placeholder"], true);
    assert_eq!(items(&body, "overdue")[0]["is_placeholder"], false);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_is_read_only(pool: PgPool) {
    let w = world(pool).await;
    let split = w
        .milestone(0, "Lighting", MilestoneKind::Internal, 0, 12)
        .await;
    let task = w.task(split, 0, "Key light", 0, 2, Some(w.meera)).await;
    let asha = w.h.admin_user().await;
    let admin_token = w.h.session_for(asha).await;
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.meera),
            Some(&admin_token),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let token = cookie_value(&cookies, "xp_session").unwrap();
    let admin = cookie_value(&cookies, "xp_session_admin").unwrap();
    let cookie = format!("xp_session={token}; xp_session_admin={admin}");
    let req = axum::http::Request::builder()
        .method(Method::PUT)
        .uri(format!("/api/me/work/tasks/{task}/status"))
        .header(axum::http::header::COOKIE, cookie.clone())
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(
            json!({ "status": "done" }).to_string(),
        ))
        .unwrap();
    let res = w.h.send(req).await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        body_json(res).await,
        json!({ "error": "preview_read_only" })
    );
    let st: String = sqlx::query_scalar("select status from app.tasks where id = $1")
        .bind(task.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(st, "not_started");
    // Reading is allowed, and shows the previewed person's work.
    let res = w.h.get("/api/me/work", Some(&cookie)).await;
    assert_eq!(res.status(), StatusCode::OK);
}

/// Built-in roles carry the capability (freshly seeded here, and by 0024 on existing studios,
/// which `schedule_read::migration_0024_indexes_and_grant` runs); a custom role never gets it
/// by itself.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn builtin_roles_gain_work_status_own_custom_roles_do_not(pool: PgPool) {
    let w = world(pool).await;
    let caps = |who: UserId| {
        let h = &w.h;
        async move {
            let s = h.session_for(who).await;
            let res = h.me(&s).await;
            body_json(res).await["studio_caps"].clone()
        }
    };
    for who in [w.meera, w.lead] {
        let c = caps(who).await;
        assert!(
            c.as_array().unwrap().iter().any(|x| x == "work.status_own"),
            "{c}"
        );
    }
    let custom =
        w.h.studio
            .role(
                Side::Studio,
                "Custom",
                Some(ProjectScope::Assigned),
                &[Cap::ProjectView],
            )
            .await
            .unwrap();
    let u =
        w.h.studio
            .staff("Cy", "cy@xperie.nz", custom)
            .await
            .unwrap();
    let c = caps(u).await;
    assert!(
        !c.as_array().unwrap().iter().any(|x| x == "work.status_own"),
        "{c}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delivery_link_needs_final_upload(pool: PgPool) {
    let w = world(pool).await;
    let no_upload =
        w.h.studio
            .role(
                Side::Studio,
                "Packer",
                Some(ProjectScope::Assigned),
                &[Cap::ProjectView, Cap::WorkStatusOwn],
            )
            .await
            .unwrap();
    let pat =
        w.h.studio
            .staff("Pat", "pat@xperie.nz", no_upload)
            .await
            .unwrap();
    w.h.studio.assign(w.alpha, pat).await.unwrap();
    let delivery = w
        .milestone(0, "Delivery", MilestoneKind::Delivery, 1, 5)
        .await;
    let review = w
        .milestone(1, "Client review", MilestoneKind::Review, 1, 5)
        .await;
    for who in [w.meera, pat] {
        w.whole(delivery, who).await;
        w.whole(review, who).await;
    }
    let dt = w
        .beta_milestone(0, "Delivery split", MilestoneKind::Delivery, 1, 5)
        .await;
    w.task(dt, 0, "Master export", 1, 3, Some(w.meera)).await;

    let find = |body: &Value, name: &str| -> Value {
        body["groups"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["items"].as_array().unwrap().clone())
            .find(|i| i["name"] == name)
            .unwrap_or_else(|| panic!("no {name} in {body}"))
    };
    let delivery_url = json!(format!("/projects/{}/delivery", w.alpha));
    let versions_url = json!(format!("/projects/{}/versions", w.alpha));

    let (_, body) = w.get(w.meera).await;
    assert_eq!(find(&body, "Delivery")["links"]["delivery"], delivery_url);
    assert_eq!(
        find(&body, "Master export")["links"]["delivery"],
        json!(format!("/projects/{}/delivery", w.beta))
    );
    assert!(find(&body, "Delivery")["links"]["versions"].is_null());
    assert_eq!(
        find(&body, "Client review")["links"]["versions"],
        versions_url
    );
    assert!(find(&body, "Client review")["links"]["delivery"].is_null());

    let (_, body) = w.get(pat).await;
    assert!(
        find(&body, "Delivery")["links"]["delivery"].is_null(),
        "no final.upload, no Upload masters link"
    );
}

// Plan 5 S5 (D17): client fixes in the same groups.

use db::testing::{NewComment, NewFile, NewVersion, Recorded};
use uuid::Uuid;

impl World {
    /// A review milestone ending `end` days from today, one shared version with one image, and
    /// one round (recorded on a call on `recorded_on` when set).
    async fn review(&self, end: i64, recorded_on: Option<i64>) -> (Uuid, Uuid, Uuid) {
        let s = &self.h.studio;
        let ms = s
            .milestone(
                self.alpha,
                5,
                "Layout review",
                MilestoneKind::Review,
                self.day(-5),
                self.day(end),
            )
            .await
            .unwrap();
        let slot = s.slot(ms, 0, "Hero 16:9", self.lead).await.unwrap();
        let file = s
            .file(NewFile {
                media_kind: "image",
                source_format: "png",
                content_type: "image/png",
                ..NewFile::ready(self.alpha, "review", "a1.png", self.lead)
            })
            .await
            .unwrap();
        let v = s
            .version(NewVersion {
                shared_as: Some(1),
                items: &[(slot, file)],
                ..NewVersion::internal(ms, 1, self.lead)
            })
            .await
            .unwrap();
        let item: Uuid =
            sqlx::query_scalar("select id from app.version_items where version_id = $1")
                .bind(v)
                .fetch_one(&self.h.db.admin)
                .await
                .unwrap();
        let round = s
            .round(
                v,
                1,
                self.client,
                false,
                recorded_on.map(|d| Recorded::call(self.day(d), self.lead)),
            )
            .await
            .unwrap();
        (v, item, round)
    }

    async fn fix(
        &self,
        item: Uuid,
        round: Uuid,
        number: i32,
        logged: bool,
        status: &str,
        to: UserId,
    ) -> Uuid {
        let c = self
            .h
            .studio
            .comment(NewComment {
                status,
                round: (status != "logged").then_some(round),
                number: (status != "logged").then_some(number),
                logged_by: logged.then_some(self.lead),
                author: if logged { self.lead } else { self.client },
                body: "Make the cap darker",
                ..NewComment::draft(item, self.client)
            })
            .await
            .unwrap();
        sqlx::query(
            "insert into app.comment_assignments (comment_id, studio_id, project_id, assignee_id, assigned_by, assigned_at) \
             select id, studio_id, project_id, $2, $3, now() from app.comments where id = $1",
        )
        .bind(c)
        .bind(to.as_uuid())
        .bind(self.lead.as_uuid())
        .execute(&self.h.db.admin)
        .await
        .unwrap();
        c
    }
}

fn fixes<'a>(body: &'a Value, group: &str) -> Vec<&'a Value> {
    body["groups"]
        .as_array()
        .unwrap_or_else(|| panic!("{body}"))
        .iter()
        .find(|g| g["group"] == group)
        .map(|g| g["fixes"].as_array().unwrap().iter().collect())
        .unwrap_or_default()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fixes_join_my_work_groups(pool: PgPool) {
    let w = world(pool).await;
    // Milestone ends in 20 days; the version's feedback day (today) wins: due Today.
    let (v, item, round) = w.review(20, None).await;
    let c = w.fix(item, round, 1, false, "open", w.meera).await;
    let theirs = w.fix(item, round, 2, false, "open", w.ravi).await;
    let (_, body) = w.get(w.meera).await;
    assert_eq!(fixes(&body, "later").len(), 1, "{body}");
    sqlx::query("update app.versions set feedback_due_on = $1 where id = $2")
        .bind(w.today)
        .bind(v)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let (_, body) = w.get(w.meera).await;
    let today = fixes(&body, "today");
    assert_eq!(today.len(), 1, "{body}");
    let f = today[0];
    assert_eq!(f["comment_id"], json!(c));
    assert_eq!(f["number"], 1);
    assert_eq!(f["project"]["code"], "KES-1");
    assert_eq!(f["due"], json!(w.today));
    assert_eq!(
        f["link"],
        json!(format!(
            "/projects/{}/versions/{v}?item={}&comment={c}",
            w.alpha,
            item_file(&w, item).await
        ))
    );
    assert!(f["recorded"].is_null());
    // The one who holds it may pass it on.
    assert_eq!(f["can_pass_on"], json!(true), "{f}");
    // Someone else's fix is theirs alone.
    let (_, body) = w.get(w.ravi).await;
    assert_eq!(fixes(&body, "today")[0]["comment_id"], json!(theirs));
    // Existing groups still carry items.
    assert!(
        body["groups"]
            .as_array()
            .unwrap()
            .iter()
            .all(|g| g["items"].is_array())
    );
    // 0126: on hold, it is not due.
    sqlx::query(
        "insert into app.project_pauses (studio_id, project_id, paused_on, paused_at, paused_by) \
         select studio_id, id, $2, now(), $3 from app.projects where id = $1",
    )
    .bind(w.alpha.as_uuid())
    .bind(w.today)
    .bind(w.lead.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let (_, body) = w.get(w.meera).await;
    assert!(fixes(&body, "today").is_empty(), "{body}");
    assert_eq!(fixes(&body, "later")[0]["on_hold"], json!(true), "{body}");
}

async fn item_file(w: &World, item: Uuid) -> Uuid {
    sqlx::query_scalar("select file_id from app.version_items where id = $1")
        .bind(item)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_feedback_reads_from_the_clients_call(pool: PgPool) {
    let w = world(pool).await;
    let (_, item, round) = w.review(2, Some(-1)).await;
    w.fix(item, round, 3, true, "open", w.meera).await;
    let (_, body) = w.get(w.meera).await;
    let f = fixes(&body, "this_week")
        .into_iter()
        .chain(fixes(&body, "today"))
        .next()
        .expect("a fix");
    assert_eq!(
        f["recorded"],
        json!({ "via": "call", "agreed_on": w.day(-1) })
    );
    // No person's name anywhere on the card.
    let text = f.to_string();
    assert!(!text.contains("Riya") && !text.contains("Lena"), "{text}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unrecorded_logged_comments_never_appear(pool: PgPool) {
    let w = world(pool).await;
    let (_, item, round) = w.review(2, None).await;
    w.fix(item, round, 4, true, "logged", w.meera).await;
    let (status, body) = w.get(w.meera).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for g in body["groups"].as_array().unwrap() {
        assert!(g["fixes"].as_array().unwrap().is_empty(), "{body}");
    }
}

/// Final review S6: a fix that a draft claims is out of the artist's hands: it names the draft and
/// who has it, until the draft is shared.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_fix_in_a_draft_says_which_and_with_whom(pool: PgPool) {
    let w = world(pool).await;
    let (v, item, round) = w.review(20, None).await;
    let c = w.fix(item, round, 1, false, "open", w.meera).await;
    let (_, body) = w.get(w.meera).await;
    assert!(fixes(&body, "later")[0]["in_draft"].is_null(), "{body}");
    let (ms, slot, file): (Uuid, Uuid, Uuid) = sqlx::query_as(
        "select v.milestone_id, vi.slot_id, vi.file_id from app.versions v \
         join app.version_items vi on vi.version_id = v.id where v.id = $1",
    )
    .bind(v)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    let draft =
        w.h.studio
            .version(NewVersion {
                items: &[(slot, file)],
                ..NewVersion::internal(MilestoneId(ms), 2, w.meera)
            })
            .await
            .unwrap();
    sqlx::query("update app.projects set contact_user_id = $1 where id = $2")
        .bind(w.lead.as_uuid())
        .bind(w.alpha.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.comment_addresses (comment_id, version_id, studio_id, project_id, marked_by, marked_at) \
         select id, $2, studio_id, project_id, $3, now() from app.comments where id = $1",
    )
    .bind(c)
    .bind(draft)
    .bind(w.meera.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let lead: String = sqlx::query_scalar("select display_name from app.users where id = $1")
        .bind(w.lead.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    let (_, body) = w.get(w.meera).await;
    assert_eq!(
        fixes(&body, "later")[0]["in_draft"],
        json!({ "number": 2, "with": lead }),
        "{body}"
    );
}

/// The page says "they came straight to you, because you made this film" only when it is true:
/// given by the portal and the holder uploaded the file. A person's gift, a hand-over and "the
/// milestone's only artist" stay plain.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_fix_says_it_came_by_itself_only_for_the_one_who_made_the_film(pool: PgPool) {
    let w = world(pool).await;
    let (_, item, round) = w.review(20, None).await;
    let c = w.fix(item, round, 1, false, "open", w.meera).await;
    let auto = async |on: bool, uploader: UserId| {
        sqlx::query("update app.comment_assignments set auto = $1, assigned_by = case when $1 then null else assigned_by end where comment_id = $2")
            .bind(on)
            .bind(c)
            .execute(&w.h.db.admin)
            .await
            .unwrap();
        sqlx::query("update app.files set uploaded_by = $1")
            .bind(uploader.as_uuid())
            .execute(&w.h.db.admin)
            .await
            .unwrap();
        let (_, body) = w.get(w.meera).await;
        fixes(&body, "later")[0]["auto"].clone()
    };
    // A person gave it: plain, whoever made the file.
    assert_eq!(auto(false, w.meera).await, json!(false));
    // The portal gave it to the one who made the file.
    assert_eq!(auto(true, w.meera).await, json!(true));
    // The portal gave it as the milestone's only artist; someone else made the file: plain.
    assert_eq!(auto(true, w.ravi).await, json!(false));
}

/// Final review, Later: work is not the artist's to be late with while the client has it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn work_with_the_client_is_not_overdue(pool: PgPool) {
    let w = world(pool).await;
    let (v, _, round) = w.review(-2, None).await;
    let ms: Uuid = sqlx::query_scalar("select milestone_id from app.versions where id = $1")
        .bind(v)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    w.whole(MilestoneId(ms), w.meera).await;
    // Their feedback is in: the work is the artist's again, and late.
    let (_, body) = w.get(w.meera).await;
    assert_eq!(
        names(&items(&body, "overdue")),
        vec!["Layout review"],
        "{body}"
    );
    assert!(items(&body, "overdue")[0]["with_client_since"].is_null());
    sqlx::query("delete from app.rounds where id = $1")
        .bind(round)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let (_, body) = w.get(w.meera).await;
    assert!(items(&body, "overdue").is_empty(), "{body}");
    let held = items(&body, "later");
    assert_eq!(names(&held), vec!["Layout review"]);
    assert_eq!(
        held[0]["with_client_since"].as_str().unwrap().len(),
        10,
        "{body}"
    );
}
