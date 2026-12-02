//! Plan 6 S1: `GET /api/projects/{id}/progress`, "Needs you" for the client, on the small and
//! big client-home worlds (`db::testing_client_home`). A `FixedClock` at Tue 2026-12-01 09:00
//! UTC (14:30 IST).

use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use db::testing_client_home::{SmallWorld, big, small};
use domain::clock::Clock;
use domain::ids::{ProjectId, UserId};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

struct World {
    h: Harness,
    w: SmallWorld,
    riya: String,
    dev: String,
    lena: String,
    asha: UserId,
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
        asha,
        w,
        h,
    }
}

impl World {
    async fn progress_as(&self, cookie: &str, project: ProjectId) -> (StatusCode, Value) {
        let res = self
            .h
            .get(&format!("/api/projects/{project}/progress"), Some(cookie))
            .await;
        (res.status(), body_json(res).await)
    }

    async fn progress(&self, session: &str, project: ProjectId) -> (StatusCode, Value) {
        self.progress_as(&format!("xp_session={session}"), project)
            .await
    }

    async fn items(&self, session: &str, project: ProjectId) -> Vec<Value> {
        let (status, body) = self.progress(session, project).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["needs_you"].as_array().unwrap().clone()
    }
}

fn kinds(items: &[Value]) -> Vec<&str> {
    items.iter().map(|i| i["kind"].as_str().unwrap()).collect()
}

fn powers(items: &[Value]) -> Vec<(bool, bool)> {
    items
        .iter()
        .map(|i| (i["can_act"] == json!(true), i["can_finish"] == json!(true)))
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn progress_is_client_only(pool: PgPool) {
    let w = world(pool).await;
    let (status, body) = w.progress(&w.riya, w.w.alpha).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["today"], json!("2026-12-01"));
    let not_found = json!({"error": "not_found"});
    // The studio has its own project page: the identical 404, even for its Lead and Admin.
    for s in [&w.lena, &w.asha_s] {
        assert_eq!(
            w.progress(s, w.w.alpha).await,
            (StatusCode::NOT_FOUND, not_found.clone())
        );
    }
    // A client off the project, a project without a client login, unknown and malformed ids.
    assert_eq!(
        w.progress(&w.dev, w.w.beta).await,
        (StatusCode::NOT_FOUND, not_found.clone())
    );
    assert_eq!(
        w.progress(&w.riya, w.w.gamma).await,
        (StatusCode::NOT_FOUND, not_found.clone())
    );
    assert_eq!(
        w.progress(&w.riya, ProjectId::new()).await,
        (StatusCode::NOT_FOUND, not_found.clone())
    );
    let res =
        w.h.get(
            "/api/projects/not-a-uuid/progress",
            Some(&format!("xp_session={}", w.riya)),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // Another company's client.
    let other = w.h.studio.client_company("Elsewhere").await.unwrap();
    let sam =
        w.h.studio
            .client(other, "Sam", "sam@elsewhere.test")
            .await
            .unwrap();
    let sam_s = w.h.session_for(sam).await;
    assert_eq!(
        w.progress(&sam_s, w.w.alpha).await,
        (StatusCode::NOT_FOUND, not_found)
    );
    // Signed out.
    let res =
        w.h.get(&format!("/api/projects/{}/progress", w.w.alpha), None)
            .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn powers_per_project_and_role(pool: PgPool) {
    let w = world(pool).await;
    // Riya leads Alpha: everything is hers to do, plan first, then the change, then the review.
    let alpha = w.items(&w.riya, w.w.alpha).await;
    assert_eq!(
        kinds(&alpha),
        vec!["confirm_plan", "decide_date_change", "review"]
    );
    assert_eq!(powers(&alpha), vec![(true, true); 3]);
    assert_eq!(alpha[1]["blocked_by_plan"], json!(true));
    assert_eq!(alpha[2]["drafts"], json!(2));
    // Riya is a reviewer on Epsilon (client lead only): she can comment, not finish.
    let eps = w.items(&w.riya, w.w.epsilon).await;
    assert_eq!(kinds(&eps), vec!["review"]);
    assert_eq!(powers(&eps), vec![(true, false)]);
    assert!(
        eps[0].get("drafts").is_none(),
        "only people who can send see drafts"
    );
    // Dev reviews Alpha (any member sends): the review is his to finish, the plan and the
    // change are not.
    let dev = w.items(&w.dev, w.w.alpha).await;
    assert_eq!(
        kinds(&dev),
        vec!["confirm_plan", "decide_date_change", "review"]
    );
    assert_eq!(
        powers(&dev),
        vec![(false, false), (false, false), (true, true)]
    );
    assert_eq!(dev[2]["drafts"], json!(2));
    // Nothing waits on Beta; Delta is archived.
    assert!(w.items(&w.riya, w.w.beta).await.is_empty());
    assert!(w.items(&w.riya, w.w.delta).await.is_empty());
}

/// Start a preview of `target` from the Admin's session: the preview's cookie header.
async fn preview(w: &World, target: UserId) -> String {
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{target}"),
            Some(&w.asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "preview must start");
    let cookies = set_cookies(&res);
    let token = cookie_value(&cookies, "xp_session").unwrap();
    let admin = cookie_value(&cookies, "xp_session_admin").unwrap();
    format!("xp_session={token}; xp_session_admin={admin}")
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_sees_the_persons_items(pool: PgPool) {
    let w = world(pool).await;
    let own = w.items(&w.riya, w.w.alpha).await;
    let cookie = preview(&w, w.w.riya).await;
    let (status, body) = w.progress_as(&cookie, w.w.alpha).await;
    assert_eq!(status, StatusCode::OK);
    let seen = body["needs_you"].as_array().unwrap();
    assert_eq!(kinds(seen), kinds(&own));
    assert_eq!(
        powers(seen),
        powers(&own),
        "the person's powers, not blanked"
    );
    assert!(
        seen[2].get("drafts").is_none(),
        "a preview never sees drafts"
    );
    // Every write stays refused.
    let res =
        w.h.send(
            axum::http::Request::post(format!("/api/projects/{}/plan/confirm", w.w.alpha))
                .header(axum::http::header::COOKIE, &cookie)
                .header(axum::http::header::CONTENT_TYPE, "application/json")
                .body(axum::body::Body::from(json!({"version": 2}).to_string()))
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(res).await, json!({"error": "preview_read_only"}));
    let _ = w.asha;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn progress_has_no_studio_ids(pool: PgPool) {
    let w = world(pool).await;
    let studio: Vec<uuid::Uuid> =
        sqlx::query_scalar("select id from app.users where side = 'studio'")
            .fetch_all(&w.h.db.admin)
            .await
            .unwrap();
    assert!(studio.len() >= 2, "Asha and Lena");
    let names: Vec<String> =
        sqlx::query_scalar("select display_name from app.users where side = 'studio'")
            .fetch_all(&w.h.db.admin)
            .await
            .unwrap();
    for (session, projects) in [
        (&w.riya, vec![w.w.alpha, w.w.beta, w.w.delta, w.w.epsilon]),
        (&w.dev, vec![w.w.alpha]),
    ] {
        for p in projects {
            let (status, body) = w.progress(session, p).await;
            assert_eq!(status, StatusCode::OK);
            let text = body.to_string();
            for id in &studio {
                assert!(!text.contains(&id.to_string()), "studio id {id} in {text}");
            }
            for name in &names {
                assert!(
                    !text.contains(name.as_str()),
                    "studio name {name} in {text}"
                );
            }
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn hrefs_follow_d5(pool: PgPool) {
    let w = world(pool).await;
    let a = w.w.alpha;
    let items = w.items(&w.riya, a).await;
    assert_eq!(items[0]["href"], json!(format!("/projects/{a}#plan")));
    assert_eq!(items[0]["subject_id"], json!(a));
    assert_eq!(items[0]["key"], json!(format!("confirm_plan:{a}:2")));
    assert_eq!(items[0]["plan_version"], json!(2));
    assert_eq!(items[0]["plan_update"], json!(true));
    let change = w.w.alpha_change;
    assert_eq!(
        items[1]["href"],
        json!(format!("/projects/{a}#change-{change}"))
    );
    assert_eq!(items[1]["subject_id"], json!(change));
    assert_eq!(items[1]["change_kind"], json!("move"));
    assert_eq!(items[1]["milestone_name"], json!("Final delivery"));
    let v = w.w.alpha_version;
    assert_eq!(
        items[2]["href"],
        json!(format!("/projects/{a}/versions/{v}"))
    );
    assert_eq!(items[2]["subject_id"], json!(v));
    assert_eq!(items[2]["version_id"], json!(v));
    assert_eq!(items[2]["client_number"], json!(1));
    assert_eq!(items[2]["milestone_name"], json!("Hero film"));
    for i in &items {
        assert_eq!(i["project_id"], json!(a));
        assert_eq!(i["project_name"], json!("Alpha"));
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_overdue_wording_in_api(pool: PgPool) {
    let w = world(pool).await;
    // A week on: the review's feedback day (in 2 days) has passed.
    w.h.clock.set(w.h.clock.now() + chrono::Duration::days(7));
    let (status, body) = w.progress(&w.riya, w.w.alpha).await;
    assert_eq!(status, StatusCode::OK);
    // S3's field `latest_seen` holds "late" in its name; the rule is about wording.
    let text = body.to_string().to_lowercase().replace("latest_seen", "");
    for word in ["overdue", "late", "penalty"] {
        assert!(!text.contains(word), "{word} in {text}");
    }
    let review = &body["needs_you"][2];
    let mut keys: Vec<&str> = review
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        vec![
            "blocked_by_plan",
            "can_act",
            "can_finish",
            "can_open",
            "client_lead_present",
            "client_number",
            "drafts",
            "due_on",
            "href",
            "key",
            "kind",
            "milestone_name",
            "project_id",
            "project_name",
            "since_on",
            "subject_id",
            "version_id",
        ]
    );
    // SPEC-3: the plan item has its due day too, and still no lateness.
    assert!(body["needs_you"][0]["due_on"].is_string());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn progress_within_budget(pool: PgPool) {
    let h = harness(pool).await;
    let big = big(&h.studio, &h.db.app, h.clock.now()).await.unwrap();
    let maya = h.session_for(big.maya).await;
    let uri = format!("/api/projects/{}/progress", big.long_run);
    let cookie = format!("xp_session={maya}");
    let mut times = Vec::new();
    let mut size = 0;
    for _ in 0..5 {
        let started = Instant::now();
        let res = h.get(&uri, Some(&cookie)).await;
        let status = res.status();
        let body = body_json(res).await;
        times.push(started.elapsed());
        assert_eq!(status, StatusCode::OK, "{body}");
        size = body.to_string().len();
        assert_eq!(
            body["needs_you"].as_array().unwrap().len(),
            1,
            "one review waits"
        );
    }
    times.sort();
    println!(
        "progress (40 milestones, 300 history entries): p50 {:?}, p95 {:?}, {size} bytes",
        times[2], times[4]
    );
    assert!(times[4] < Duration::from_secs(1), "{times:?}");
    // Every 4th of the twenty projects has a change waiting.
    let first = format!("/api/projects/{}/progress", big.projects[0]);
    let body = body_json(h.get(&first, Some(&cookie)).await).await;
    assert_eq!(
        kinds(body["needs_you"].as_array().unwrap()),
        vec!["decide_date_change", "review"]
    );
}

/// The browser fixture runs after the browser seed (reusing its Lena, Riya and company) and
/// applies a state step (cargo feature `test-endpoints`).
#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_home_fixture_runs_after_the_seed(pool: PgPool) {
    let name: String = sqlx::query_scalar("select current_database()::text")
        .fetch_one(&pool)
        .await
        .unwrap();
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("DATABASE_URL for the test cluster");
    let mut url = url::Url::parse(&base).unwrap();
    url.set_path(&name);
    let h = harness_with(pool, |c| c.migrator_database_url = url.to_string()).await;
    for (body, want) in [
        (json!({"size": "small"}), StatusCode::OK),
        (
            json!({"size": "small", "state": "record_plan"}),
            StatusCode::OK,
        ),
        (
            json!({"size": "small", "state": "nope"}),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (json!({"size": "big"}), StatusCode::OK),
    ] {
        let seed = h.call(Method::POST, "/api/test/seed", None, None).await;
        assert_eq!(seed.status(), StatusCode::OK);
        let res = h
            .call(
                Method::POST,
                "/api/test/client-home-fixture",
                None,
                Some(body.clone()),
            )
            .await;
        let status = res.status();
        let out = body_json(res).await;
        assert_eq!(status, want, "{body}: {out}");
        if body["size"] == json!("small") && status == StatusCode::OK {
            // The seed made its own studio: sign in the way the browser does.
            let res = h
                .call(
                    Method::POST,
                    "/api/test/sign-in-as",
                    None,
                    Some(json!({"email": out["client_lead_email"]})),
                )
                .await;
            assert_eq!(res.status(), StatusCode::NO_CONTENT);
            let s = cookie_value(&set_cookies(&res), "xp_session").unwrap();
            let alpha = out["projects"]["alpha"].as_str().unwrap();
            let res = h
                .get(
                    &format!("/api/projects/{alpha}/progress"),
                    Some(&format!("xp_session={s}")),
                )
                .await;
            let progress = body_json(res).await;
            let n = progress["needs_you"].as_array().unwrap().len();
            assert_eq!(
                n,
                if body.get("state").is_some() { 2 } else { 3 },
                "{progress}"
            );
        }
    }
}
