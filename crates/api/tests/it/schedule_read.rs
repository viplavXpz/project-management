//! Plan 5 S1: `GET /api/schedule`, the studio timeline's read window.
//!
//! `cargo test -p api --test it schedule_read::` (the big-seed budget test needs
//! `--features test-endpoints`).

use axum::http::{Method, StatusCode};
use chrono::{NaiveDate, TimeZone, Utc};
use db::testing::MemberStatus;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use domain::schedule::MAX_BARS;
use serde_json::Value;
use sqlx::PgPool;

use crate::common::*;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

async fn schedule(h: &Harness, session: &str, from: &str, to: &str) -> (StatusCode, Value) {
    let res = h
        .call(
            Method::GET,
            &format!("/api/schedule?from={from}&to={to}"),
            Some(session),
            None,
        )
        .await;
    let status = res.status();
    (status, body_json(res).await)
}

async fn assign_whole(h: &Harness, project: ProjectId, m: MilestoneId, user: UserId) {
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(m.as_uuid())
    .bind(user.as_uuid())
    .bind(h.studio.id.as_uuid())
    .bind(project.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    h.studio.assign(project, user).await.ok();
}

fn ids(list: &Value) -> Vec<String> {
    let mut out: Vec<String> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["id"].as_str().unwrap().to_string())
        .collect();
    out.sort();
    out
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn schedule_is_studio_only_and_scoped(pool: PgPool) {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let artist = s
        .staff("Arjun", "arjun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let viewer_role = s
        .role(
            Side::Studio,
            "Coordinator",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView, Cap::ScheduleViewAll],
        )
        .await
        .unwrap();
    let viewer = s.staff("Vik", "vik@xperie.nz", viewer_role).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let client = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let alpha = s.project(company, "KES-1", "Alpha").await.unwrap();
    let beta = s.project(company, "KES-2", "Beta").await.unwrap();
    s.member(
        alpha,
        client,
        Some(h.roles.client_lead),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    s.assign(alpha, artist).await.unwrap();
    s.assign(alpha, viewer).await.unwrap();
    let ma = s
        .milestone(
            alpha,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let mb = s
        .milestone(
            beta,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();

    for who in [client, artist] {
        let session = h.session_for(who).await;
        let (status, body) = schedule(&h, &session, "2026-12-01", "2026-12-14").await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(body, serde_json::json!({ "error": "not_found" }));
    }
    // Signed out: like every other route.
    let res = h
        .call(
            Method::GET,
            "/api/schedule?from=2026-12-01&to=2026-12-14",
            None,
            None,
        )
        .await;
    assert!(res.status() == StatusCode::UNAUTHORIZED || res.status() == StatusCode::NOT_FOUND);

    let (status, body) = schedule(&h, &h.session_for(lead).await, "2026-12-01", "2026-12-14").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let mut both = vec![ma.to_string(), mb.to_string()];
    both.sort();
    assert_eq!(ids(&body["milestones"]), both);
    assert_eq!(body["can_edit"], true);
    assert_eq!(body["milestones"][0]["editable"], true);

    let (status, body) =
        schedule(&h, &h.session_for(viewer).await, "2026-12-01", "2026-12-14").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        ids(&body["milestones"]),
        vec![ma.to_string()],
        "an Assigned-scope viewer sees only its projects"
    );
    assert_eq!(body["can_edit"], false);
    assert_eq!(
        body["milestones"][0]["editable"], false,
        "read-only timeline"
    );
    assert_eq!(ids(&body["projects"]), vec![alpha.to_string()]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn names_need_the_capability(pool: PgPool) {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let nameless_caps: Vec<Cap> = studio_offerable_caps()
        .into_iter()
        .filter(|c| *c != Cap::PeopleViewArtistNames)
        .collect();
    let role = s
        .role(
            Side::Studio,
            "Planner",
            Some(ProjectScope::All),
            &nameless_caps,
        )
        .await
        .unwrap();
    let planner = s.staff("Pia", "pia@xperie.nz", role).await.unwrap();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let artist = s
        .staff("Arjun", "arjun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let p = s.project(company, "KES-1", "Alpha").await.unwrap();
    let m = s
        .milestone(
            p,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    assign_whole(&h, p, m, artist).await;

    let (status, body) = schedule(
        &h,
        &h.session_for(planner).await,
        "2026-12-01",
        "2026-12-14",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["names_visible"], false);
    let people = body["people"].as_array().unwrap();
    assert!(!people.is_empty());
    assert!(people.iter().all(|p| p["name"].is_null()), "{people:?}");
    assert!(!body.to_string().contains("Arjun"), "no name anywhere");

    let (_, body) = schedule(&h, &h.session_for(lead).await, "2026-12-01", "2026-12-14").await;
    assert_eq!(body["names_visible"], true);
    assert!(
        body["people"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "Arjun")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn window_limits(pool: PgPool) {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let session = h.session_for(lead).await;
    for (from, to, code) in [
        ("2026-12-02", "2026-12-01", "bad_window"),
        ("2026-12-01", "not-a-date", "bad_window"),
        ("2026-01-01", "2027-02-05", "window_too_large"),
        ("1999-12-31", "2000-01-02", "invalid_date"),
    ] {
        let (status, body) = schedule(&h, &session, from, to).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{from}..{to}: {body}"
        );
        assert_eq!(body["error"], code, "{from}..{to}");
    }
    let res = h
        .call(
            Method::GET,
            "/api/schedule?from=2026-12-01",
            Some(&session),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "bad_window");
    let (status, _) = schedule(&h, &session, "2026-01-01", "2027-02-04").await;
    assert_eq!(status, StatusCode::OK, "400 days");
    let (status, body) = schedule(&h, &session, "2026-12-01", "2026-12-01").await;
    assert_eq!(status, StatusCode::OK, "one day");
    assert_eq!(body["from"], "2026-12-01");
    assert_eq!(body["to"], "2026-12-01");

    let company = s.client_company("Kestrel").await.unwrap();
    let p = s.project(company, "KES-1", "Alpha").await.unwrap();
    let m = s
        .milestone(p, 0, "Huge", MilestoneKind::Internal, d(12, 1), d(12, 31))
        .await
        .unwrap();
    sqlx::query(
        "insert into app.tasks (studio_id, milestone_id, project_id, position, name, planned_start, planned_end) \
         select $1, $2, $3, g, 'T' || g, $4, $4 from generate_series(0, $5 - 1) g",
    )
    .bind(s.id.as_uuid())
    .bind(m.as_uuid())
    .bind(p.as_uuid())
    .bind(d(12, 2))
    .bind(i32::try_from(MAX_BARS).unwrap())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (status, body) = schedule(&h, &session, "2026-12-01", "2026-12-14").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "schedule_too_large");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn today_is_ist(pool: PgPool) {
    let h = harness(pool).await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let session = h.session_for(lead).await;
    h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 1, 18, 29, 59).unwrap());
    let (_, body) = schedule(&h, &session, "2026-12-01", "2026-12-14").await;
    assert_eq!(body["today"], "2026-12-01", "23:59:59 IST");
    h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 1, 18, 30, 0).unwrap());
    let (_, body) = schedule(&h, &session, "2026-12-01", "2026-12-14").await;
    assert_eq!(body["today"], "2026-12-02", "midnight IST");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn overbooked_intervals_in_response(pool: PgPool) {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let asha = s
        .staff("Asha", "asha@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let p = s.project(company, "KES-1", "Alpha").await.unwrap();
    let q = s.project(company, "KES-2", "Beta").await.unwrap();
    // Asha: a whole internal milestone Tue 1 .. Fri 4 Dec on Alpha, and a task Thu 3 .. Mon 7
    // Dec on Beta (Saturday is a working day in the default calendar; Sunday 6 is not).
    let whole = s
        .milestone(
            p,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 4),
        )
        .await
        .unwrap();
    assign_whole(&h, p, whole, asha).await;
    let split = s
        .milestone(
            q,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 10),
        )
        .await
        .unwrap();
    let task = s
        .task(split, 0, "Key light", d(12, 3), d(12, 7), Some(asha))
        .await
        .unwrap();
    h.studio.assign(q, asha).await.unwrap();
    // A client-review window of hers overlapping both never counts (owner answer 5).
    let review = s
        .milestone(
            p,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 9),
        )
        .await
        .unwrap();
    assign_whole(&h, p, review, asha).await;

    let (status, body) = schedule(&h, &h.session_for(lead).await, "2026-12-01", "2026-12-14").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let over = body["overbooked"].as_array().unwrap();
    assert_eq!(over.len(), 1, "{over:?}");
    assert_eq!(over[0]["person"], asha.to_string());
    assert_eq!(over[0]["start"], "2026-12-03");
    assert_eq!(over[0]["end"], "2026-12-04");
    let mut items: Vec<(String, String)> = over[0]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["kind"].as_str().unwrap().to_string(),
                i["id"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    items.sort();
    assert_eq!(
        items,
        vec![
            ("milestone".to_string(), whole.to_string()),
            ("task".to_string(), task.to_string())
        ]
    );

    // The interval is cut to the window, on working days.
    let (_, body) = schedule(&h, &h.session_for(lead).await, "2026-12-04", "2026-12-14").await;
    assert_eq!(body["overbooked"][0]["start"], "2026-12-04");
    assert_eq!(body["overbooked"][0]["end"], "2026-12-04");
}

/// D11: the by-project row header joins `GET /api/projects`. A Sent plan whose client has no
/// login still says it is the client's turn (the studio records their answer: Plan 3B).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn turn_counts_right_without_client_login(pool: PgPool) {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let lead = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let session = h.session_for(lead).await;
    let company = s.client_company("Atlas").await.unwrap();
    let c = s.project(company, "SCH-C", "Atlas reel").await.unwrap();
    s.milestone(
        c,
        0,
        "Storyboard",
        MilestoneKind::Internal,
        d(12, 1),
        d(12, 8),
    )
    .await
    .unwrap();
    s.milestone(
        c,
        1,
        "Delivery",
        MilestoneKind::Delivery,
        d(12, 9),
        d(12, 15),
    )
    .await
    .unwrap();
    let res = h
        .call(
            Method::POST,
            &format!("/api/projects/{c}/plan/send"),
            Some(&session),
            None,
        )
        .await;
    assert!(res.status().is_success(), "{}", res.status());
    let members: i64 = sqlx::query_scalar(
        "select count(*) from app.project_members where project_id = $1 and role_id is not null",
    )
    .bind(c.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(members, 0, "no client login");
    let res = h
        .call(Method::GET, "/api/projects", Some(&session), None)
        .await;
    let list = body_json(res).await;
    let row = list
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["code"] == "SCH-C")
        .unwrap()
        .clone();
    assert_eq!(row["plan_status"], "sent");
    assert_eq!(row["turn"], "client", "{row}");
}

#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn year_window_within_budget(pool: PgPool) {
    let h = owner_harness(pool).await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let res = h
        .call(
            Method::POST,
            "/api/test/schedule-fixture",
            None,
            Some(serde_json::json!({ "size": "big" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let seeded = body_json(res).await;
    assert_eq!(seeded["milestones"], 2000, "{seeded}");
    assert_eq!(seeded["tasks"], 3000, "{seeded}");

    let session = h.session_for(lead).await;
    let today =
        chrono::NaiveDate::parse_from_str(seeded["today"].as_str().unwrap(), "%Y-%m-%d").unwrap();
    let from = today - chrono::Duration::days(30);
    let to = from + chrono::Duration::days(364);
    let uri = format!("/api/schedule?from={from}&to={to}");
    let mut times: Vec<std::time::Duration> = Vec::new();
    let mut size = 0;
    let mut bars = 0;
    for _ in 0..5 {
        let started = std::time::Instant::now();
        let res = h.call(Method::GET, &uri, Some(&session), None).await;
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = http_body_util::BodyExt::collect(res.into_body())
            .await
            .unwrap()
            .to_bytes();
        times.push(started.elapsed());
        size = bytes.len();
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        bars = v["milestones"].as_array().unwrap().len() + v["tasks"].as_array().unwrap().len();
    }
    times.sort();
    let p50 = times[2];
    let p95 = times[4];
    println!(
        "schedule year window (big seed): {bars} bars, {size} bytes, p50 {p50:?}, p95 {p95:?}, all {times:?}"
    );
    assert!(bars > 3000, "a year of the big seed: {bars} bars");
    assert!(
        times.iter().all(|t| *t < std::time::Duration::from_secs(1)),
        "{times:?}"
    );
}

#[cfg(feature = "test-endpoints")]
async fn owner_harness(pool: PgPool) -> Harness {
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
    harness_with(pool, |c| c.migrator_database_url = url.to_string()).await
}

/// The small fixture the browser tests start from reads back as described.
#[cfg(feature = "test-endpoints")]
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn small_fixture_reads_back(pool: PgPool) {
    let h = owner_harness(pool).await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let res = h
        .call(
            Method::POST,
            "/api/test/schedule-fixture",
            None,
            Some(serde_json::json!({ "size": "small" })),
        )
        .await;
    let status = res.status();
    let fx = body_json(res).await;
    assert_eq!(status, StatusCode::OK, "{fx}");
    let today = NaiveDate::parse_from_str(fx["today"].as_str().unwrap(), "%Y-%m-%d").unwrap();
    let from = today - chrono::Duration::days(7);
    let to = today + chrono::Duration::days(27);
    let (status, body) = schedule(
        &h,
        &h.session_for(lead).await,
        &from.to_string(),
        &to.to_string(),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let over = body["overbooked"].as_array().unwrap();
    assert_eq!(over.len(), 1, "one double-booking: {over:?}");
    assert_eq!(over[0]["person"], fx["people"]["meera"]["id"]);
    assert_eq!(body["holidays"][0]["date"], fx["holiday"]);
    let review = body["milestones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == fx["milestones"]["a_review"])
        .unwrap();
    assert_eq!(review["agreed_how"]["recorded"], true, "{review}");
    assert_eq!(review["agreed_how"]["via"], "call");
    let delivery = body["milestones"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == fx["milestones"]["a_delivery"])
        .unwrap();
    assert_eq!(delivery["pending_change"]["kind"], "move", "{delivery}");
    let plans: Vec<(String, String)> = body["projects"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["code"].as_str().unwrap().to_string(),
                p["plan_status"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        plans,
        vec![
            ("SCH-A".to_string(), "confirmed".to_string()),
            ("SCH-B".to_string(), "sent".to_string()),
            ("SCH-C".to_string(), "draft".to_string()),
        ]
    );
    let comp = body["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == fx["tasks"]["comp"])
        .unwrap();
    assert!(comp.get("assignee").is_none(), "unassigned task: {comp}");
}
