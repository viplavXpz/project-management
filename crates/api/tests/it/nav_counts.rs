//! The sidebar's counts (UI redesign, task A1): `GET /api/me/nav-counts`. A count is there only
//! when the person has the sidebar item, and it is the number the item's own page shows, read by
//! the page's own function. Also `role_name` in `GET /api/me` (ruling R6).
//!
//! `cargo test -p api --test it nav_counts`

use axum::http::{Method, StatusCode};
use chrono::{Duration, NaiveDate};
use db::sales::testing::{self as fx, SalesWorld};
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion};
use domain::capability::Cap;
use domain::clock::Clock;
use domain::ids::{ProjectId, UserId};
use domain::planning::{MilestoneKind, today_ist};
use domain::principal::{ProjectScope, Side};
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

/// The sales world (Asha Admin, Lata Lead, Ravi Rep, Rina Rep, Arun "Artist (limited)") in the
/// harness's studio.
async fn sales_world(h: &Harness) -> SalesWorld {
    let mut c = h.db.admin.acquire().await.unwrap();
    fx::world_in(&h.studio, &mut c, h.roles).await.unwrap()
}

/// `GET uri` as `who`; must answer 200.
async fn get(h: &Harness, who: UserId, uri: &str) -> Value {
    let s = h.session_for(who).await;
    let res = h.call(Method::GET, uri, Some(&s), None).await;
    let status = res.status();
    let body = body_json(res).await;
    assert_eq!(status, StatusCode::OK, "{uri}: {body}");
    body
}

async fn counts(h: &Harness, who: UserId) -> Value {
    get(h, who, "/api/me/nav-counts").await
}

fn keys(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v
        .as_object()
        .unwrap_or_else(|| panic!("not an object: {v}"))
        .keys()
        .cloned()
        .collect();
    k.sort();
    k
}

/// A lead of `owner` (or nobody) at a company of their own, then `set` (SQL assignments) on its
/// row.
async fn lead(
    h: &Harness,
    w: &SalesWorld,
    owner: Option<UserId>,
    name: &str,
    set: &str,
) -> SalesPersonId {
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, owner, &format!("{name} Co"))
        .await
        .unwrap();
    let p = fx::person(&mut c, co, name, "NR", Some("+919876501234"))
        .await
        .unwrap();
    if !set.is_empty() {
        sqlx::query(&format!("update app.sales_people set {set} where id = $1"))
            .bind(p.as_uuid())
            .execute(&mut *c)
            .await
            .unwrap();
    }
    p
}

/// A client company with one project and a client on it.
async fn client_on_a_project(h: &Harness) -> (UserId, ProjectId) {
    let co = h.studio.client_company("Kestrel Films").await.unwrap();
    let client = h
        .studio
        .client(co, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    let p = h.studio.project(co, "KES-1", "Alpha").await.unwrap();
    h.studio
        .member(p, client, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    (client, p)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn each_person_gets_only_the_counts_of_their_own_items(pool: PgPool) {
    let h = harness(pool).await;
    let w = sales_world(&h).await;
    // R11: the staff Artist is the built-in Artist (it runs projects: lands on Home).
    let artist = h
        .studio
        .staff("Mia Artist", "mia@xperie.nz", builtin_artist(&h).await)
        .await
        .unwrap();
    let (client, project) = client_on_a_project(&h).await;

    assert_eq!(keys(&counts(&h, w.rep_a).await), ["inbox", "today"]);
    assert_eq!(
        keys(&counts(&h, w.lead).await),
        ["inbox", "parked", "today"]
    );
    assert_eq!(keys(&counts(&h, artist).await), ["home", "my_work"]);
    assert_eq!(counts(&h, client).await, json!({}));

    // The sales world's "Artist (limited)" (a Freelancer's rights) lands on My work: no Home.
    assert_eq!(keys(&counts(&h, w.artist).await), ["my_work"]);
    // The Admin has every counted item.
    assert_eq!(
        keys(&counts(&h, w.admin).await),
        ["home", "inbox", "my_work", "parked", "today"]
    );
    // A Lead Artist holds work.status_own: My work with or without work.
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    assert_eq!(keys(&counts(&h, lena).await), ["home", "my_work"]);

    // Someone who plans without work.status_own has My work only while work is assigned now.
    let planner_role = h
        .studio
        .role(
            Side::Studio,
            "Planner",
            Some(ProjectScope::All),
            &[Cap::ProjectView, Cap::ScheduleViewAll],
        )
        .await
        .unwrap();
    let planner = h
        .studio
        .staff("Pia Planner", "pia@xperie.nz", planner_role)
        .await
        .unwrap();
    assert_eq!(keys(&counts(&h, planner).await), ["home"]);
    h.studio.assign(project, planner).await.unwrap();
    let today = today_ist(h.clock.now());
    let boards = h
        .studio
        .milestone(
            project,
            0,
            "Boards",
            MilestoneKind::Internal,
            today,
            today + Duration::days(3),
        )
        .await
        .unwrap();
    h.studio
        .task(
            boards,
            0,
            "Sketch",
            today,
            today + Duration::days(2),
            Some(planner),
        )
        .await
        .unwrap();
    let c = counts(&h, planner).await;
    assert_eq!(keys(&c), ["home", "my_work"]);
    assert_eq!(c["my_work"], json!(1));

    // Someone who lands on My work (no planning or Settings rights) always has it.
    let viewer_role = h
        .studio
        .role(
            Side::Studio,
            "Viewer",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let viewer = h
        .studio
        .staff("Vik Viewer", "vik@xperie.nz", viewer_role)
        .await
        .unwrap();
    assert_eq!(counts(&h, viewer).await, json!({ "my_work": 0 }));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_count_is_the_number_its_page_shows(pool: PgPool) {
    let h = harness(pool).await;
    // The studio home's small world (Lena, a Lead Artist; five client projects) and the sales
    // world (its Admin sees every project).
    let small = db::testing_client_home::small(&h.studio, &h.db.app, h.clock.now())
        .await
        .unwrap();
    let w = sales_world(&h).await;

    // Home: the length of the home's "needs you".
    for who in [w.admin, small.lena] {
        let home = get(&h, who, "/api/home/studio").await;
        let needs = home["needs_you"].as_array().unwrap().len();
        assert!(needs > 0, "the world has things that need them: {home}");
        assert_eq!(counts(&h, who).await["home"], json!(needs), "{home}");
    }

    // Today: rep A called two people today (one of them twice), target 50.
    let now = h.clock.now();
    let one = lead(&h, &w, Some(w.rep_a), "One", "").await;
    let two = lead(&h, &w, Some(w.rep_a), "Two", "").await;
    let mut c = h.db.admin.acquire().await.unwrap();
    for (p, result, ago) in [
        (one, "no_answer", 90),
        (one, "answered", 60),
        (two, "busy", 30),
    ] {
        fx::call(&mut c, p, w.rep_a, result, now - Duration::minutes(ago))
            .await
            .unwrap();
    }
    drop(c);
    let today = get(&h, w.rep_a, "/api/sales/today").await;
    assert_eq!(
        (today["called_today"].clone(), today["target"].clone()),
        (json!(2), json!(50))
    );
    // The sidebar shows the same counted calls as Today's meter (`dials_today`): three calls to two
    // people, so a sidebar that showed the people would fail here (round 7, 2.9: tc #6).
    let dials = today["dials_today"].clone();
    assert_eq!(dials, json!(3), "{today}");
    assert_ne!(today["dials_today"], today["called_today"]);
    assert_eq!(
        counts(&h, w.rep_a).await["today"],
        json!({ "called": dials, "target": 50, "due": 0 })
    );
    assert_eq!(
        counts(&h, w.rep_b).await["today"],
        json!({ "called": 0, "target": 50, "due": 0 })
    );

    // Parked: one lead parked; the lead's count is the Parked list's length.
    let parked = lead(
        &h,
        &w,
        Some(w.rep_a),
        "Sana",
        "tries = 5, parked_at = now()",
    )
    .await;
    let list = get(&h, w.lead, "/api/sales/parked").await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(counts(&h, w.lead).await["parked"], json!(1));

    // Brought back: the count goes with it.
    let s = h.session_for(w.lead).await;
    let res = h
        .call(
            Method::POST,
            "/api/sales/parked/bring-back",
            Some(&s),
            Some(json!({ "person_ids": [parked] })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await, json!({ "count": 1 }));
    assert_eq!(counts(&h, w.lead).await["parked"], json!(0));
    let list = get(&h, w.lead, "/api/sales/parked").await;
    assert_eq!(list["items"], json!([]));

    // A closed lead that was parked is not in Parked, nor in its count.
    lead(
        &h,
        &w,
        Some(w.rep_a),
        "Gone",
        "tries = 5, parked_at = now(), status = 'NNF', lane = 'closed'",
    )
    .await;
    assert_eq!(
        get(&h, w.lead, "/api/sales/parked").await["items"],
        json!([])
    );
    assert_eq!(counts(&h, w.lead).await["parked"], json!(0));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_never_sees_parked(pool: PgPool) {
    let h = harness(pool).await;
    let w = sales_world(&h).await;
    lead(
        &h,
        &w,
        Some(w.rep_a),
        "Sana",
        "tries = 5, parked_at = now()",
    )
    .await;
    let c = counts(&h, w.rep_a).await;
    assert!(c.get("parked").is_none(), "{c}");
    // Nor may they open the page.
    let s = h.session_for(w.rep_a).await;
    let res = h
        .call(Method::GET, "/api/sales/parked", Some(&s), None)
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // The lead sees the one lead parked.
    assert_eq!(counts(&h, w.lead).await["parked"], json!(1));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reps_inbox_count_is_the_inbox_badges(pool: PgPool) {
    let h = harness(pool).await;
    let w = sales_world(&h).await;
    lead(&h, &w, Some(w.rep_a), "Ana", "needs_whatsapp_at = now()").await;
    lead(&h, &w, Some(w.rep_a), "Bo", "needs_call_at = now()").await;
    lead(&h, &w, Some(w.rep_b), "Cy", "needs_email_at = now()").await;
    lead(&h, &w, Some(w.rep_a), "Di", "").await;
    for (who, n) in [(w.rep_a, 2), (w.rep_b, 1)] {
        let badge = get(&h, who, "/api/sales/inbox/count").await;
        assert_eq!(badge, json!({ "count": n }));
        assert_eq!(counts(&h, who).await["inbox"], json!(n));
    }
}

/// Lena asks the checker to check draft `number` of `milestone` (made by Lena).
async fn ask_to_check(
    h: &Harness,
    project: ProjectId,
    milestone: domain::ids::MilestoneId,
    number: i32,
    lena: UserId,
    checker: UserId,
) {
    let s = &h.studio;
    let slot = s
        .slot(milestone, number, &format!("Board {number}"), lena)
        .await
        .unwrap();
    let file = s
        .file(NewFile {
            media_kind: "image",
            source_format: "png",
            content_type: "image/png",
            ..NewFile::ready(project, "review", &format!("b{number}.png"), lena)
        })
        .await
        .unwrap();
    let v = s
        .version(NewVersion {
            items: &[(slot, file)],
            ..NewVersion::internal(milestone, number, lena)
        })
        .await
        .unwrap();
    sqlx::query(
        "insert into app.qc_requests (studio_id, project_id, version_id, asked_by, checker_id, asked_at) \
         values ($1, $2, $3, $4, $5, now())",
    )
    .bind(s.id.as_uuid())
    .bind(project.as_uuid())
    .bind(v)
    .bind(lena.as_uuid())
    .bind(checker.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn my_work_counts_what_the_page_lists(pool: PgPool) {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let today = today_ist(h.clock.now());
    let day = |n: i64| -> NaiveDate { today + Duration::days(n) };
    let lena = s
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let meera = s
        .staff("Meera", "meera@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let co = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(co, "Riya", "riya@kestrel.com").await.unwrap();
    let alpha = s.project(co, "KES-1", "Alpha").await.unwrap();
    s.member(alpha, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.assign(alpha, meera).await.unwrap();

    // Two items: a task of Meera's, and a milestone given to her whole.
    let boards = s
        .milestone(alpha, 0, "Boards", MilestoneKind::Internal, day(-2), day(3))
        .await
        .unwrap();
    s.task(boards, 0, "Sketch", day(-2), day(1), Some(meera))
        .await
        .unwrap();
    let colour = s
        .milestone(alpha, 1, "Colour", MilestoneKind::Internal, day(0), day(9))
        .await
        .unwrap();
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(colour.as_uuid())
    .bind(meera.as_uuid())
    .bind(s.id.as_uuid())
    .bind(alpha.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();

    // A client fix given to Meera.
    let review = s
        .milestone(
            alpha,
            2,
            "Layout review",
            MilestoneKind::Review,
            day(-5),
            day(5),
        )
        .await
        .unwrap();
    let slot = s.slot(review, 0, "Hero 16:9", lena).await.unwrap();
    let file = s
        .file(NewFile {
            media_kind: "image",
            source_format: "png",
            content_type: "image/png",
            ..NewFile::ready(alpha, "review", "a1.png", lena)
        })
        .await
        .unwrap();
    let v = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(slot, file)],
            ..NewVersion::internal(review, 1, lena)
        })
        .await
        .unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(v)
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    let round = s.round(v, 1, riya, false, None).await.unwrap();
    let comment = s
        .comment(NewComment {
            status: "open",
            round: Some(round),
            number: Some(1),
            author: riya,
            body: "Make the cap darker",
            ..NewComment::draft(item, riya)
        })
        .await
        .unwrap();
    sqlx::query(
        "insert into app.comment_assignments (comment_id, studio_id, project_id, assignee_id, assigned_by, assigned_at) \
         select id, studio_id, project_id, $2, $3, now() from app.comments where id = $1",
    )
    .bind(comment)
    .bind(meera.as_uuid())
    .bind(lena.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();

    // A draft Lena asked Meera to check.
    ask_to_check(&h, alpha, boards, 1, lena, meera).await;

    let page = get(&h, meera, "/api/me/work").await;
    let groups = page["groups"].as_array().unwrap();
    let n = |key: &str| -> usize {
        groups
            .iter()
            .map(|g| g[key].as_array().unwrap().len())
            .sum()
    };
    let (items, fixes) = (n("items"), n("fixes"));
    let checks = page["checks"].as_array().unwrap().len();
    let drafts = page["drafts"].as_array().unwrap().len();
    assert_eq!((items, fixes, checks), (2, 1, 1), "{page}");
    assert_eq!(
        counts(&h, meera).await,
        json!({ "my_work": items + fixes + checks + drafts })
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn me_names_the_persons_own_role(pool: PgPool) {
    let h = harness(pool).await;
    let w = sales_world(&h).await;
    let artist = h
        .studio
        .staff("Mia Artist", "mia@xperie.nz", builtin_artist(&h).await)
        .await
        .unwrap();
    let (client, _) = client_on_a_project(&h).await;
    for (who, name) in [
        (w.admin, json!("Admin")),
        (w.rep_a, json!("Sales rep")),
        (w.lead, json!("Sales manager")),
        (artist, json!("Artist")),
        (w.artist, json!("Artist (limited)")),
        // A client holds a role per project, never one of their own: none.
        (client, Value::Null),
    ] {
        let me = get(&h, who, "/api/me").await;
        assert_eq!(me["role_name"], name, "{me}");
    }
}
