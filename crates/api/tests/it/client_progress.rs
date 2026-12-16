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
            // UX review 11.1: the client always sees one studio person, by name and email only;
            // no other studio name, and no studio id at all.
            assert!(body["contact"]["name"].is_string(), "{body}");
            let mut keys: Vec<&str> = body["contact"]
                .as_object()
                .unwrap()
                .keys()
                .map(String::as_str)
                .collect();
            keys.sort_unstable();
            assert_eq!(keys, vec!["email", "name"]);
            let text = body.to_string();
            for id in &studio {
                assert!(!text.contains(&id.to_string()), "studio id {id} in {text}");
            }
            let mut rest = body.clone();
            rest.as_object_mut().unwrap().remove("contact");
            let text = rest.to_string();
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

/// Takes the late count and the state out of every bar (`urgency`), and of nothing else.
fn without_bars(v: &mut Value) {
    match v {
        Value::Object(o) => {
            if let Some(Value::Object(bar)) = o.get_mut("urgency") {
                assert!(bar.remove("late").is_some_and(|n| n.is_u64()));
                assert!(bar.remove("state").is_some_and(|s| s.is_string()));
            }
            o.values_mut().for_each(without_bars);
        }
        Value::Array(a) => a.iter_mut().for_each(without_bars),
        _ => {}
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_overdue_wording_in_api(pool: PgPool) {
    let w = world(pool).await;
    // A week on: the review's feedback day (in 2 days) has passed.
    w.h.clock.set(w.h.clock.now() + chrono::Duration::days(7));
    let (status, body) = w.progress(&w.riya, w.w.alpha).await;
    assert_eq!(status, StatusCode::OK);
    // S3's field `latest_seen` holds "late" in its name; the rule is about wording. The bar
    // (`urgency`) is where the client is told how many working days late, so it is read apart.
    // Only the bar's own `late` count and state may say the word; "overdue" and "penalty" never.
    let mut rest = body.clone();
    without_bars(&mut rest);
    let text = rest.to_string().to_lowercase().replace("latest_seen", "");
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
            "urgency",
            "version_id",
        ]
    );
    assert_eq!(review["urgency"]["state"], json!("late"));
    // SPEC-3: the plan item has its due day too.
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

/// The calendar of the studio the world belongs to, as the routes read it.
async fn working_days(w: &World) -> (Vec<chrono::Weekday>, Vec<chrono::NaiveDate>) {
    let studio: uuid::Uuid = sqlx::query_scalar("select studio_id from app.projects limit 1")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    let mut c = w.h.db.admin.acquire().await.unwrap();
    db::calendar::working_days(&mut c, studio).await.unwrap()
}

fn day_of(v: &Value) -> chrono::NaiveDate {
    v.as_str().unwrap().parse().unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn urgency_agrees_with_the_due_day_the_reminders_use(pool: PgPool) {
    use domain::notify::remind::{Step, step_for};
    use domain::schedule::Calendar;
    use domain::urgency::urgency;
    let w = world(pool).await;
    let (weekdays, holidays) = working_days(&w).await;
    let cal = Calendar {
        weekdays: &weekdays,
        holidays: &holidays,
    };
    // Today, then each day of the next week and a half: the bar is the library's answer for
    // the item's own days, and on the last day the reminders send their "due day" step.
    for days in 0..10 {
        if days > 0 {
            w.h.clock.set(w.h.clock.now() + chrono::Duration::days(1));
        }
        let (status, body) = w.progress(&w.riya, w.w.alpha).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let today = day_of(&body["today"]);
        // The delivery the client agreed to, as the timeline shows it to them.
        let delivery = body["timeline"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["kind"] == json!("delivery") && r["agreed"] == json!(true))
            .map(|r| day_of(&r["due_on"]));
        assert!(delivery.is_some());
        for item in body["needs_you"].as_array().unwrap() {
            let (since, due) = (day_of(&item["since_on"]), day_of(&item["due_on"]));
            let expected = urgency(since, due, today, delivery, &cal);
            assert_eq!(
                item["urgency"],
                serde_json::to_value(expected).unwrap(),
                "{today} {item}"
            );
            if item["urgency"]["state"] == json!("last_day")
                && cal.is_working(today)
                && today > since
            {
                assert_eq!(step_for(today, due, since, &cal), Some(Step::DueDay));
            }
        }
        // The home serves the same bar.
        let res =
            w.h.get("/api/me/home", Some(&format!("xp_session={}", w.riya)))
                .await;
        let home = body_json(res).await;
        let mine: Vec<&Value> = body["needs_you"].as_array().unwrap().iter().collect();
        for item in home["needs_you"].as_array().unwrap() {
            if item["project_id"] == json!(w.w.alpha) {
                assert!(mine.contains(&item), "{item}");
            }
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_delivery_date_is_in_the_bar_only_when_agreed(pool: PgPool) {
    let w = world(pool).await;
    let agreed = w.items(&w.riya, w.w.alpha).await;
    let on = agreed[0]["urgency"]["delivery_on"].clone();
    assert!(
        on.is_string(),
        "the world has an agreed delivery: {agreed:?}"
    );
    // Without an agreed date (the planned one is not a promise) the bar names no delivery.
    let mut tx = w.h.db.admin.begin().await.unwrap();
    sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "update app.milestones set agreed_date = null where project_id = $1 and kind = 'delivery'",
    )
    .bind(w.w.alpha.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    for i in w.items(&w.riya, w.w.alpha).await {
        assert!(i["urgency"].is_object(), "{i}");
        assert!(i["urgency"].get("delivery_on").is_none(), "{i}");
    }
    let res =
        w.h.get("/api/me/home", Some(&format!("xp_session={}", w.riya)))
            .await;
    for i in body_json(res).await["needs_you"].as_array().unwrap() {
        if i["project_id"] == json!(w.w.alpha) {
            assert!(i["urgency"].get("delivery_on").is_none(), "{i}");
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_clients_bar_holds_only_what_the_client_may_see(pool: PgPool) {
    let w = world(pool).await;
    // The only date in it is the agreed delivery the client's own timeline shows.
    let (_, body) = w.progress(&w.riya, w.w.alpha).await;
    let shown: Vec<&Value> = body["timeline"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["kind"] == json!("delivery"))
        .map(|r| &r["due_on"])
        .collect();
    for i in w.items(&w.riya, w.w.alpha).await {
        assert!(shown.contains(&&i["urgency"]["delivery_on"]), "{i}");
        let mut keys: Vec<&str> = i["urgency"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["day", "delivery_on", "late", "left", "state", "total"],
            "{i}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_home_lists_what_is_late_first(pool: PgPool) {
    let w = world(pool).await;
    w.h.clock.set(w.h.clock.now() + chrono::Duration::days(7));
    let res =
        w.h.get("/api/me/home", Some(&format!("xp_session={}", w.riya)))
            .await;
    let home = body_json(res).await;
    let items = home["needs_you"].as_array().unwrap();
    assert!(items.iter().any(|i| i["urgency"]["state"] == json!("late")));
    // Late ones first, the one latest by working days first.
    let late = |i: &Value| {
        if i["urgency"]["state"] == json!("late") {
            i["urgency"]["late"].as_u64().unwrap()
        } else {
            0
        }
    };
    let counts: Vec<u64> = items.iter().map(late).collect();
    assert!(counts.windows(2).all(|p| p[0] >= p[1]), "{counts:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_placeholder_date_is_no_agreed_delivery_for_the_client_either(pool: PgPool) {
    let w = world(pool).await;
    assert!(w.items(&w.riya, w.w.alpha).await[0]["urgency"]["delivery_on"].is_string());
    sqlx::query(
        "update app.milestones set dates_placeholder = true where project_id = $1 and kind = 'delivery'",
    )
    .bind(w.w.alpha.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    for i in w.items(&w.riya, w.w.alpha).await {
        assert!(i["urgency"].get("delivery_on").is_none(), "{i}");
    }
    let res =
        w.h.get("/api/me/home", Some(&format!("xp_session={}", w.riya)))
            .await;
    for i in body_json(res).await["needs_you"].as_array().unwrap() {
        if i["project_id"] == json!(w.w.alpha) {
            assert!(i["urgency"].get("delivery_on").is_none(), "{i}");
        }
    }
}
