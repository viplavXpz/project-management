//! Plan 6 S4: `GET /api/me/home`, the client home, on the small and big client-home worlds
//! (`db::testing_client_home`). A `FixedClock` at Tue 2026-12-01 09:00 UTC (14:30 IST).

use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use db::testing_client_home::{SmallWorld, big, small};
use domain::clock::Clock;
use domain::ids::ProjectId;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

struct World {
    h: Harness,
    w: SmallWorld,
    riya: String,
    dev: String,
    lena: String,
    asha_s: String,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let w = small(&h.studio, &h.db.app, h.clock.now()).await.unwrap();
    World {
        riya: h.session_for(w.riya).await,
        dev: h.session_for(w.dev).await,
        lena: h.session_for(w.lena).await,
        asha_s: h.session_for(asha).await,
        w,
        h,
    }
}

impl World {
    async fn home_as(&self, cookie: &str) -> (StatusCode, Value) {
        let res = self.h.get("/api/me/home", Some(cookie)).await;
        (res.status(), body_json(res).await)
    }

    async fn home(&self, session: &str) -> Value {
        let (status, body) = self.home_as(&format!("xp_session={session}")).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn progress(&self, session: &str, project: ProjectId) -> Value {
        let res = self
            .h
            .get(
                &format!("/api/projects/{project}/progress"),
                Some(&format!("xp_session={session}")),
            )
            .await;
        assert_eq!(res.status(), StatusCode::OK);
        body_json(res).await
    }
}

fn ids(items: &[Value], field: &str) -> Vec<String> {
    items
        .iter()
        .map(|i| i[field].as_str().unwrap().to_string())
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn home_is_client_only(pool: PgPool) {
    let w = world(pool).await;
    let body = w.home(&w.riya).await;
    assert_eq!(body["today"], json!("2026-12-01"));
    assert_eq!(body["first_name"], json!("Riya"));
    let not_found = json!({"error": "not_found"});
    // The studio has its own Projects home: the identical 404, even for its Lead and Admin.
    for s in [&w.lena, &w.asha_s] {
        assert_eq!(
            w.home_as(&format!("xp_session={s}")).await,
            (StatusCode::NOT_FOUND, not_found.clone())
        );
    }
    let res = w.h.get("/api/me/home", None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn home_lists_only_my_active_projects(pool: PgPool) {
    let w = world(pool).await;
    // Riya's world has Alpha, Beta and Epsilon active, Delta archived and Gamma without her.
    // Add the cases the review asked for: a pending invitation, a removed member, another
    // company's project, and a project of her own company she was never added to.
    let s = &w.h.studio;
    let company: Uuid = sqlx::query_scalar("select client_company_id from app.projects where id = $1")
        .bind(w.w.alpha.as_uuid())
        .fetch_one(&s.admin)
        .await
        .unwrap();
    let company = domain::ids::ClientCompanyId(company);
    let role: Uuid = sqlx::query_scalar(
        "select role_id from app.project_members where project_id = $1 and user_id = $2",
    )
    .bind(w.w.alpha.as_uuid())
    .bind(w.w.riya.as_uuid())
    .fetch_one(&s.admin)
    .await
    .unwrap();
    let role = domain::ids::RoleId(role);
    let invited = s.project(company, "CH-6", "Zeta invited").await.unwrap();
    s.member(invited, w.w.riya, Some(role), db::testing::MemberStatus::Invited)
        .await
        .unwrap();
    let removed = s.project(company, "CH-7", "Eta removed").await.unwrap();
    s.member(removed, w.w.riya, Some(role), db::testing::MemberStatus::Removed)
        .await
        .unwrap();
    s.project(company, "CH-8", "Iota never added").await.unwrap();
    let other = s.client_company("Elsewhere").await.unwrap();
    let theirs = s.project(other, "EL-1", "Theta elsewhere").await.unwrap();
    let sam = s.client(other, "Sam", "sam@elsewhere.test").await.unwrap();
    s.member(theirs, sam, Some(role), db::testing::MemberStatus::Active)
        .await
        .unwrap();

    let body = w.home(&w.riya).await;
    let mut got = ids(body["projects"].as_array().unwrap(), "project_id");
    got.sort();
    let mut want: Vec<String> = [w.w.alpha, w.w.beta, w.w.epsilon]
        .iter()
        .map(|p| p.to_string())
        .collect();
    want.sort();
    assert_eq!(got, want, "{body}");
    assert_eq!(body["truncated"], json!(false));
    for item in body["needs_you"].as_array().unwrap() {
        assert_ne!(item["project_id"], json!(w.w.delta));
    }
    // Sam sees his own project only.
    let sam_s = w.h.session_for(sam).await;
    let sams = w.home(&sam_s).await;
    assert_eq!(ids(sams["projects"].as_array().unwrap(), "project_id"), vec![theirs.to_string()]);
    // Dev is a member of Alpha only.
    let devs = w.home(&w.dev).await;
    assert_eq!(
        ids(devs["projects"].as_array().unwrap(), "project_id"),
        vec![w.w.alpha.to_string()]
    );
}

/// The order of D4 across projects: by the day it is due, or else the day it started waiting.
fn urgency(item: &Value) -> String {
    item["due_on"]
        .as_str()
        .or(item["since_on"].as_str())
        .unwrap()
        .to_string()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn home_needs_match_each_projects_progress(pool: PgPool) {
    let w = world(pool).await;
    let body = w.home(&w.riya).await;
    let home_items = body["needs_you"].as_array().unwrap().clone();
    let mut expected: Vec<Value> = Vec::new();
    let mut per_project = 0;
    for p in body["projects"].as_array().unwrap() {
        let id = ProjectId(p["project_id"].as_str().unwrap().parse::<Uuid>().unwrap());
        let progress = w.progress(&w.riya, id).await;
        let items = progress["needs_you"].as_array().unwrap().clone();
        assert_eq!(p["needs"], json!(items.len()), "{p}");
        // The progress line is the project page's.
        assert_eq!(p["steps"], progress["steps"], "{p}");
        assert_eq!(p["detailed"], json!(true));
        per_project += items.len();
        expected.extend(items);
    }
    // The same items, exactly as the project serves them: nothing lost, nothing recomputed.
    assert_eq!(home_items.len(), per_project);
    assert_eq!(per_project, 4, "Alpha: plan, change, review; Epsilon: review");
    for item in &home_items {
        assert!(expected.contains(item), "{item} is not any project's item");
    }
    // Ordered across projects by the day it is due or started waiting (D4, `sort_needs`).
    let order: Vec<String> = home_items.iter().map(urgency).collect();
    let mut sorted = order.clone();
    sorted.sort();
    assert_eq!(order, sorted, "{home_items:?}");
    // Riya is a reviewer on Epsilon: the item is listed with her powers (a muted group in the page).
    let eps = home_items
        .iter()
        .find(|i| i["project_id"] == json!(w.w.epsilon))
        .unwrap();
    assert_eq!((eps["can_act"].clone(), eps["can_finish"].clone()), (json!(true), json!(false)));
    // Dev only comments on Alpha's plan and change: they are listed, not his to act on.
    let devs = w.home(&w.dev).await;
    let dev_items = devs["needs_you"].as_array().unwrap();
    assert_eq!(dev_items.len(), 3);
    assert_eq!(dev_items[0]["can_act"], json!(false));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn home_recent_is_newest_five_across_projects(pool: PgPool) {
    let w = world(pool).await;
    // Six entries on distinct future days across three projects: the newest five win, each
    // with its project, newest first.
    let days = [
        (w.w.alpha, 1),
        (w.w.beta, 2),
        (w.w.epsilon, 3),
        (w.w.alpha, 4),
        (w.w.beta, 5),
        (w.w.epsilon, 6),
    ];
    let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    for (project, n) in days {
        w.h.studio
            .history_row(
                project,
                "plan_confirmed",
                "client",
                Some(w.w.riya),
                None,
                Uuid::now_v7(),
                today + chrono::Duration::days(n),
                json!({"version": 100 + n, "actor_name": "Riya"}),
            )
            .await
            .unwrap();
    }
    let body = w.home(&w.riya).await;
    let recent = body["recent"].as_array().unwrap();
    assert_eq!(recent.len(), 5);
    let versions: Vec<i64> = recent
        .iter()
        .map(|r| r["entry"]["facts"]["version"].as_i64().unwrap())
        .collect();
    assert_eq!(versions, vec![106, 105, 104, 103, 102]);
    let names: Vec<&str> = recent
        .iter()
        .map(|r| r["project_name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["Epsilon", "Beta", "Alpha", "Epsilon", "Beta"]);
    assert_eq!(recent[0]["project_id"], json!(w.w.epsilon));
    // The client shape: never a recorder, never a studio id.
    let text = body.to_string();
    for id in sqlx::query_scalar::<_, Uuid>("select id from app.users where side = 'studio'")
        .fetch_all(&w.h.db.admin)
        .await
        .unwrap()
    {
        assert!(!text.contains(&id.to_string()), "studio id in the home");
    }
    assert!(!text.contains("Lena"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn home_preview_sees_the_persons_home_without_drafts(pool: PgPool) {
    let w = world(pool).await;
    let own = w.home(&w.riya).await;
    assert!(
        own["needs_you"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i.get("drafts").is_some()),
        "Riya sees the team's drafts on Alpha's review"
    );
    let res = w
        .h
        .call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.w.riya),
            Some(&w.asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let cookies = set_cookies(&res);
    let cookie = format!(
        "xp_session={}; xp_session_admin={}",
        cookie_value(&cookies, "xp_session").unwrap(),
        cookie_value(&cookies, "xp_session_admin").unwrap()
    );
    let (status, seen) = w.home_as(&cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(seen["first_name"], json!("Riya"));
    assert_eq!(seen["needs_you"].as_array().unwrap().len(), own["needs_you"].as_array().unwrap().len());
    assert!(
        seen["needs_you"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i.get("drafts").is_none()),
        "a preview never sees drafts"
    );
}

/// More projects than the detail limit: the 30 most recently active have their lines, the rest
/// are plain cards (D19).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn home_truncates_after_30(pool: PgPool) {
    let h = harness(pool).await;
    let world = big(&h.studio, &h.db.app, h.clock.now()).await.unwrap();
    // 21 active projects with history; add 12 quiet ones (33 in all).
    let company: Uuid = sqlx::query_scalar("select client_company_id from app.projects where id = $1")
        .bind(world.projects[0].as_uuid())
        .fetch_one(&h.studio.admin)
        .await
        .unwrap();
    for n in 0..12 {
        let p = h
            .studio
            .project(
                domain::ids::ClientCompanyId(company),
                &format!("QUIET-{n:02}"),
                &format!("Quiet {n:02}"),
            )
            .await
            .unwrap();
        sqlx::query(
            "insert into app.project_members (project_id, user_id, studio_id, role_id, status) \
             select $1, user_id, studio_id, role_id, status from app.project_members \
             where project_id = $2 and user_id = $3",
        )
        .bind(p.as_uuid())
        .bind(world.projects[0].as_uuid())
        .bind(world.maya.as_uuid())
        .execute(&h.studio.admin)
        .await
        .unwrap();
    }
    let maya = h.session_for(world.maya).await;
    let res = h
        .get("/api/me/home", Some(&format!("xp_session={maya}")))
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    let projects = body["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 33);
    assert_eq!(body["truncated"], json!(true));
    let detailed = projects.iter().filter(|p| p["detailed"] == json!(true)).count();
    assert_eq!(detailed, 30);
    // The plain ones are the quietest: no line, no items, listed after the detailed ones.
    let plain: Vec<&Value> = projects.iter().filter(|p| p["detailed"] == json!(false)).collect();
    assert_eq!(plain.len(), 3);
    for p in &plain {
        assert_eq!(p["steps"], json!([]));
        assert_eq!(p["needs"], json!(0));
    }
    assert!(projects[30..].iter().all(|p| p["detailed"] == json!(false)));
    // Every big project (with history) is among the detailed ones.
    for p in &world.projects {
        let entry = projects
            .iter()
            .find(|e| e["project_id"] == json!(p))
            .unwrap();
        assert_eq!(entry["detailed"], json!(true));
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn home_within_budget(pool: PgPool) {
    let h = harness(pool).await;
    let world = big(&h.studio, &h.db.app, h.clock.now()).await.unwrap();
    let maya = h.session_for(world.maya).await;
    let cookie = format!("xp_session={maya}");
    let mut times = Vec::new();
    let mut size = 0;
    for _ in 0..5 {
        let started = Instant::now();
        let res = h.get("/api/me/home", Some(&cookie)).await;
        let status = res.status();
        let body = body_json(res).await;
        times.push(started.elapsed());
        assert_eq!(status, StatusCode::OK, "{body}");
        size = body.to_string().len();
        assert_eq!(body["projects"].as_array().unwrap().len(), 21);
        assert_eq!(body["truncated"], json!(false));
        assert_eq!(body["recent"].as_array().unwrap().len(), 5);
        // 21 projects with a review waiting each, and a change on every 4th of the twenty.
        let items = body["needs_you"].as_array().unwrap();
        assert_eq!(items.len(), 21 + 5, "{} items", items.len());
    }
    times.sort();
    println!(
        "home (21 projects, 8-40 milestones each): p50 {:?}, p95 {:?}, {size} bytes",
        times[2], times[4]
    );
    // Plan 6 budget: p50 150 ms, p95 300 ms (debug build; the loaders are batched).
    assert!(times[2] < Duration::from_millis(150), "p50 over budget: {times:?}");
    assert!(times[4] < Duration::from_millis(300), "p95 over budget: {times:?}");
}
