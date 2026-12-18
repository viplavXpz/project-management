//! The helper made honest (AI helper audit, Phase 0): it can read the studio's templates,
//! companies (clients and prospects), the people work can go to and the client roles; it can add,
//! rename and remove milestones, start a plan from a template, set sharing and project details;
//! a card sets a new milestone up with `$N` references; a new project is drafted with
//! `draft_project`, never created by a card; every refusal says why; the model sees what became
//! of its calls once, to put them right; and it remembers its cards.

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use providers::gemini::Message;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use api::assistant::cards::DRAFT_ONLY;

use super::cards::{CARDS, NOT_PREPARED, PREPARED, World, card_of, d, turn, world};
use super::kit::*;
use crate::common::*;

/// `(n, text, warning)` of each line.
fn lines(card: &Value) -> Vec<(u64, String, Option<String>)> {
    card["lines"]
        .as_array()
        .unwrap_or_else(|| panic!("no lines: {card}"))
        .iter()
        .map(|l| {
            (
                l["n"].as_u64().unwrap(),
                l["text"].as_str().unwrap().to_string(),
                l.get("warning").and_then(Value::as_str).map(str::to_string),
            )
        })
        .collect()
}

fn line(n: u64, text: &str, warning: Option<&str>) -> (u64, String, Option<String>) {
    (n, text.to_string(), warning.map(str::to_string))
}

fn refused(n: u64, label: &str, why: &str) -> (u64, String, Option<String>) {
    (n, label.to_string(), Some(format!("{NOT_PREPARED}: {why}")))
}

async fn confirm(w: &World, session: &str, card: &Value) -> (StatusCode, Value) {
    let n: Vec<u64> = card["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["n"].as_u64().unwrap())
        .collect();
    let res =
        w.h.call(
            Method::POST,
            &format!("{CARDS}/{}/confirm", card["id"].as_str().unwrap()),
            Some(session),
            Some(json!({ "lines": n })),
        )
        .await;
    (res.status(), body_json(res).await)
}

fn outcomes(body: &Value) -> Vec<String> {
    body["outcomes"]
        .as_array()
        .unwrap_or_else(|| panic!("no outcomes: {body}"))
        .iter()
        .map(|o| o["outcome"].as_str().unwrap().to_string())
        .collect()
}

fn codes(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap_or_else(|| panic!("not a list: {v}"))
        .iter()
        .map(|n| n["code"].as_str().unwrap().to_string())
        .collect()
}

async fn project_count(w: &World) -> i64 {
    sqlx::query_scalar("select count(*) from app.projects")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

/// The person asks for a project; the model calls `draft_project` with `args` and then says its
/// piece. Returns what the model was told of the draft. No card is made.
async fn drafted(w: &World, session: &str, text: &str, args: Value) -> Value {
    w.h.gemini.push(calls("draft_project", args));
    w.h.gemini.push(say("Drafted. Review it and press Create."));
    let (status, body) = chat(&w.h, session, ask(text)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("card").is_none(), "{body}");
    assert!(body["draft"]["id"].is_string(), "{body}");
    let all = results(w.h.gemini.requests().last().unwrap(), "draft_project");
    assert_eq!(all.len(), 1, "{all:?}");
    all[0].clone()
}

/// The studio's templates: Product film (Modelling, Layout review, Final delivery) and Short
/// social (Edit, Final delivery), Short social the last one used. `(product_film, short_social)`.
async fn templates(w: &World) -> (Uuid, Uuid) {
    let make = async |name: &str, items: Value| -> Uuid {
        let res =
            w.h.call(
                Method::POST,
                "/api/templates",
                Some(&w.lead),
                Some(json!({ "name": name, "items": items })),
            )
            .await;
        let status = res.status();
        let body = body_json(res).await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        body["id"].as_str().unwrap().parse().unwrap()
    };
    let film = make(
        "Product film",
        json!([
            { "name": "Modelling", "kind": "internal", "length_days": 5 },
            { "name": "Layout review", "kind": "review", "length_days": 3 },
            { "name": "Final delivery", "kind": "delivery", "length_days": 1 }
        ]),
    )
    .await;
    let social = make(
        "Short social",
        json!([
            { "name": "Edit", "kind": "internal" },
            { "name": "Final delivery", "kind": "delivery" }
        ]),
    )
    .await;
    sqlx::query("update app.milestone_templates set last_used_at = now() where id = $1")
        .bind(social)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    (film, social)
}

/// A prospect sales holds, `name`: a company with its sales part and no client date.
async fn prospect(w: &World, name: &str) -> Uuid {
    let id: Uuid = sqlx::query_scalar(
        "insert into app.companies (studio_id, name, country) values ($1, $2, 'IN') returning id",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(name)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    sqlx::query("insert into app.company_sales (company_id, studio_id) values ($1, $2)")
        .bind(id)
        .bind(w.h.studio.id.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    id
}

/// `(name, planned_start, planned_end)` of a project's milestones, in order.
async fn plan_of(w: &World, project: Uuid) -> Vec<(String, NaiveDate, NaiveDate)> {
    sqlx::query_as(
        "select name, planned_start, planned_end from app.milestones where project_id = $1 \
         order by position",
    )
    .bind(project)
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap()
}

async fn people_on(w: &World, project: Uuid, milestone: &str) -> Vec<Uuid> {
    sqlx::query_scalar(
        "select a.user_id from app.milestone_assignees a join app.milestones m \
         on m.id = a.milestone_id where m.project_id = $1 and m.name = $2",
    )
    .bind(project)
    .bind(milestone)
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_new_reads_give_templates_companies_people_and_roles(pool: PgPool) {
    let w = world(pool).await;
    let (film, social) = templates(&w).await;
    let fay =
        w.h.studio
            .freelancer(
                "Fay Free",
                "fay@example.com",
                w.h.roles.freelancer,
                d(12, 31) + chrono::Duration::days(60),
            )
            .await
            .unwrap();
    w.h.gemini.push(super::cards::turn(vec![
        ("list_templates", json!({})),
        ("find_company", json!({ "name": "kes" })),
        ("client_roles", json!({})),
        ("assignable_people", json!({})),
        ("assignable_people", json!({ "name": "fay" })),
        ("assignable_people", json!({ "project_id": w.p1 })),
    ]));
    w.h.gemini.push(say("Here is what I found."));
    let (status, body) = chat(&w.h, &w.lead, ask("Who and what is there?")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let req = &w.h.gemini.requests()[1];

    // Templates, the usual one marked.
    let t = &results(req, "list_templates")[0]["templates"];
    let by_name = |name: &str| {
        t.as_array()
            .unwrap()
            .iter()
            .find(|x| x["name"] == name)
            .cloned()
            .unwrap()
    };
    assert_eq!(by_name("Product film")["id"], json!(film));
    assert_eq!(by_name("Product film")["usual"], false);
    assert_eq!(by_name("Short social")["id"], json!(social));
    assert_eq!(by_name("Short social")["usual"], true);
    assert_eq!(
        by_name("Product film")["milestones"][1],
        json!({ "name": "Layout review", "kind": "review", "working_days": 3 })
    );

    // Companies: id, name and stage only.
    let found = &results(req, "find_company")[0]["companies"];
    assert_eq!(
        found.as_array().unwrap().len(),
        1,
        "only Kestrel matches: {found}"
    );
    assert_eq!(found[0]["name"], "Kestrel");
    assert_eq!(found[0]["stage"], "client");
    assert_eq!(
        found[0].as_object().unwrap().len(),
        3,
        "no people, no contacts: {found}"
    );

    // Client roles, with what each may do.
    let roles = &results(req, "client_roles")[0]["roles"];
    assert!(
        roles
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["name"] == "Client lead"
                && r["can"].as_array().is_some_and(|c| !c.is_empty())),
        "{roles}"
    );

    // People: staff only, unless a name is given; with a project, its own picker's list.
    let people = results(req, "assignable_people");
    let names = |v: &Value| -> Vec<String> {
        v["people"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_string())
            .collect()
    };
    let staff = names(&people[0]);
    assert!(staff.contains(&"Ari Artist".to_string()), "{staff:?}");
    assert!(!staff.contains(&"Fay Free".to_string()), "{staff:?}");
    assert!(people[0]["people"][0].get("role").is_some());
    let named = &people[1]["people"];
    assert_eq!(named.as_array().unwrap().len(), 1, "{named}");
    assert_eq!(named[0]["user_id"], json!(fay));
    assert_eq!(named[0]["freelancer"], true);
    assert!(named[0]["access_ends_on"].is_string());
    let on_alpha = names(&people[2]);
    assert!(on_alpha.contains(&"Ari Artist".to_string()), "{on_alpha:?}");
    assert!(!on_alpha.contains(&"Fay Free".to_string()), "{on_alpha:?}");
    // Staff first, the least busy first.
    assert!(
        people[0]["people"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["freelancer"] == false)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_new_reads_follow_the_persons_rights(pool: PgPool) {
    let w = world(pool).await;
    w.h.gemini.push(say("Hello."));
    let (status, _) = chat(&w.h, &w.artist, ask("Hi")).await;
    assert_eq!(status, StatusCode::OK);
    let offered = tool_names(&w.h.gemini.requests()[0]);
    for t in [
        "list_templates",
        "find_company",
        "assignable_people",
        "client_roles",
        "add_milestone",
        "set_sharing",
        "update_project",
    ] {
        assert!(!offered.contains(&t), "{t} offered to a limited artist");
    }
}

/// A prospect sales holds is the company a draft names: it is one record, said to be a prospect,
/// and drafting writes nothing (no second company, no project, nobody made a client).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_drafted_project_for_a_prospect_names_the_one_company_and_writes_nothing(pool: PgPool) {
    let w = world(pool).await;
    let pine = prospect(&w, "Pine Labs").await;
    let admin =
        w.h.studio
            .staff("Asha Admin", "asha@xperie.nz", w.h.roles.admin)
            .await
            .unwrap();
    let admin = w.h.session_for(admin).await;
    // The Admin sees the prospect when searching.
    w.h.gemini.push(super::cards::turn(vec![(
        "find_company",
        json!({ "name": "pine" }),
    )]));
    w.h.gemini.push(say("Pine Labs is a prospect."));
    let (status, _) = chat(&w.h, &admin, ask("Is Pine Labs ours?")).await;
    assert_eq!(status, StatusCode::OK);
    let found = &results(&w.h.gemini.requests()[1], "find_company")[0]["companies"];
    assert_eq!(
        found,
        &json!([{ "id": pine, "name": "Pine Labs", "stage": "prospect" }])
    );

    let result = drafted(
        &w,
        &admin,
        "Pine one for Pine Labs, delivering 22 Dec",
        json!({ "company": "pine labs", "name": "Pine one", "delivery_date": "2026-12-22" }),
    )
    .await;
    assert_eq!(
        result["draft"]["company"],
        json!({ "name": "Pine Labs", "status": "prospect" }),
        "{result}"
    );
    assert!(
        !codes(&result["problems"]).contains(&"company_ambiguous".to_string()),
        "{result}"
    );
    // One record, still a prospect: drafting made no second company and no client.
    let (count, clients): (i64, i64) = sqlx::query_as(
        "select count(*), count(client_since) from app.companies where lower(name) = 'pine labs'",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!((count, clients), (1, 0));
    let made: i64 = sqlx::query_scalar("select count(*) from app.projects where name = 'Pine one'")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(made, 0);
}

/// A card sets a new milestone up with the lines after it: `"$N.milestone_id"` (and the
/// milestone's name) name it before it exists, and the lines are confirmed and applied in order.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_card_adds_a_milestone_and_sets_it_up_in_one_go(pool: PgPool) {
    let w = world(pool).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![
            (
                "add_milestone",
                json!({ "project_id": w.p1, "name": "Lighting", "kind": "internal",
                        "planned_start": "2026-12-14", "planned_end": "2026-12-18" }),
            ),
            (
                "assign_people",
                json!({ "project_id": w.p1, "milestone_id": "$1.milestone_id",
                        "user_ids": [w.artist_id] }),
            ),
            (
                "set_milestone_dates",
                json!({ "project_id": w.p1, "milestone_name": "lighting",
                        "planned_start": "2026-12-15", "planned_end": "2026-12-18" }),
            ),
            (
                "add_milestone",
                json!({ "project_id": w.p1, "name": "Grade", "kind": "internal",
                        "planned_start": "2026-12-21", "planned_end": "2026-12-22" }),
            ),
            (
                "assign_people",
                json!({ "project_id": w.p1, "milestone_id": "$4.milestone_id",
                        "user_ids": [w.artist_id] }),
            ),
        ],
    )
    .await;
    let shown = lines(&card);
    assert_eq!(shown.len(), 5, "{shown:?}");
    assert_eq!(
        shown[0],
        line(
            1,
            "Add the milestone Lighting (internal, Mon 14 Dec – Fri 18 Dec) to Alpha",
            None
        )
    );
    assert_eq!(
        shown[1],
        line(2, "Put Ari Artist on Lighting (Alpha)", None)
    );
    assert!(shown[2].1.starts_with("Set Lighting (Alpha)"), "{shown:?}");
    assert!(
        shown[3].1.starts_with("Add the milestone Grade"),
        "{shown:?}"
    );
    assert_eq!(shown[4], line(5, "Put Ari Artist on Grade (Alpha)", None));
    assert!(
        card["lines"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["prepared"] == true),
        "{card}"
    );
    let before: i64 = sqlx::query_scalar("select coalesce(max(id), 0) from app.audit_events")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    let (status, body) = confirm(&w, &w.lead, &card).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(outcomes(&body), ["applied"; 5], "{body}");
    let plan = plan_of(&w, w.p1.as_uuid()).await;
    let span = |name: &str| {
        let m = plan.iter().find(|m| m.0 == name).unwrap();
        (m.1, m.2)
    };
    // The dates line ran after the add: its dates are the ones that stand.
    assert_eq!(span("Lighting"), (d(12, 15), d(12, 18)));
    assert_eq!(span("Grade"), (d(12, 21), d(12, 22)));
    for name in ["Lighting", "Grade"] {
        assert_eq!(
            people_on(&w, w.p1.as_uuid(), name).await,
            vec![w.artist_id.as_uuid()],
            "{name}"
        );
    }
    // Every write went through the routes as the person, marked "via the helper".
    let (written, unmarked): (i64, i64) = sqlx::query_as(
        "select count(*), count(*) filter (where not via_assistant) from app.audit_events \
         where id > $1",
    )
    .bind(before)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert!(written >= 3, "{written}");
    assert_eq!(unmarked, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_new_changes_work_on_existing_projects(pool: PgPool) {
    let w = world(pool).await;
    let (film, _) = templates(&w).await;
    let kestrel: Uuid = sqlx::query_scalar("select id from app.companies where name = 'Kestrel'")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    let beta =
        w.h.studio
            .project(domain::ids::ClientCompanyId(kestrel), "KES-9", "Beta")
            .await
            .unwrap();
    let card = card_of(
        &w,
        &w.lead,
        vec![
            (
                "apply_template",
                json!({ "project_id": beta, "template_id": film }),
            ),
            (
                "rename_milestone",
                json!({ "project_id": beta, "milestone_name": "Layout review", "new_name": "Look review" }),
            ),
            (
                "remove_milestone",
                json!({ "project_id": w.p1, "milestone_id": w.modelling }),
            ),
            (
                "rename_milestone",
                json!({ "project_id": w.p1, "milestone_name": "layout review", "kind": "internal" }),
            ),
            (
                "update_project",
                json!({ "project_id": w.p1, "name": "Alpha two", "feedback_send_mode": "client_lead_only" }),
            ),
            (
                "set_sharing",
                json!({ "project_id": w.p1, "share_by": "lead" }),
            ),
        ],
    )
    .await;
    assert_eq!(
        lines(&card),
        vec![
            line(
                1,
                "Start Beta's plan from the template Product film: Modelling, Layout review and \
                 Final delivery (dates still to set)",
                None
            ),
            line(2, "Rename Layout review (Beta) to Look review", None),
            line(
                3,
                "Remove Modelling from Alpha's plan",
                Some("Removes it and its tasks for good")
            ),
            line(4, "Make Layout review (Alpha) an internal milestone", None),
            line(
                5,
                "Change Alpha: rename it Alpha two and only client leads send feedback",
                None
            ),
            line(
                6,
                "Set sharing on Alpha two: the Lead Artist shares with the client; QC by a \
                 colleague optional",
                None
            ),
        ]
    );
    let (status, body) = confirm(&w, &w.lead, &card).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(outcomes(&body), ["applied"; 6], "{body}");
    let names: Vec<String> = plan_of(&w, beta.as_uuid())
        .await
        .into_iter()
        .map(|m| m.0)
        .collect();
    assert_eq!(names, ["Modelling", "Look review", "Final delivery"]);
    let alpha: Vec<(String, String)> = sqlx::query_as(
        "select name, kind from app.milestones where project_id = $1 order by position",
    )
    .bind(w.p1.as_uuid())
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        alpha,
        [("Layout review".to_string(), "internal".to_string())]
    );
    let (name, mode, share_by): (String, String, String) =
        sqlx::query_as("select name, feedback_send_mode, share_by from app.projects where id = $1")
            .bind(w.p1.as_uuid())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (name.as_str(), mode.as_str(), share_by.as_str()),
        ("Alpha two", "client_lead_only", "lead")
    );
}

/// Every line the server cannot prepare says why, in words the person and the model can act on
/// (a `create_project` call among them: it is never a card's work).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_refusal_says_why(pool: PgPool) {
    let w = world(pool).await;
    let (film, _) = templates(&w).await;
    w.h.studio.agree(w.review, d(12, 5)).await.unwrap();
    let card = card_of(
        &w,
        &w.lead,
        vec![
            (
                "set_milestone_dates",
                json!({ "project_id": w.p1, "milestone_name": "Lighting", "planned_end": "2026-12-20" }),
            ),
            (
                "apply_template",
                json!({ "project_id": w.p1, "template_id": film }),
            ),
            (
                "remove_milestone",
                json!({ "project_id": w.p1, "milestone_id": w.review }),
            ),
            (
                "add_milestone",
                json!({ "project_id": w.p1, "name": "Grade", "kind": "sideways",
                        "planned_start": "2026-12-14", "planned_end": "2026-12-15" }),
            ),
            ("send_plan", json!({ "project_id": "$1.project_id" })),
            (
                "add_milestone",
                json!({ "project_id": w.p1, "name": "Grading", "kind": "internal",
                        "planned_start": "2026-12-14", "planned_end": "2026-12-15" }),
            ),
            (
                "assign_people",
                json!({ "project_id": w.p1, "milestone_id": "$6.milestone_id",
                        "user_ids": [w.artist_id] }),
            ),
            ("send_plan", json!({ "project_id": "$6.project_id" })),
            (
                "add_milestone",
                json!({ "project_id": w.p1, "name": "Final delivery", "kind": "delivery",
                        "planned_start": "2026-12-23", "planned_end": "2026-12-23" }),
            ),
            (
                "add_milestone",
                json!({ "project_id": w.p1, "name": "Second delivery", "kind": "delivery",
                        "planned_start": "2026-12-24", "planned_end": "2026-12-24" }),
            ),
        ],
    )
    .await;
    let shown = lines(&card);
    assert_eq!(shown.len(), 10, "{shown:?}");
    let expected = [
        (
            1,
            "Set a milestone's dates",
            "Alpha has no milestone called Lighting",
        ),
        (
            2,
            "Start a plan from a template",
            "Alpha already has milestones: a template starts only an empty plan",
        ),
        (
            3,
            "Remove a milestone",
            "the client agreed Layout review's date: removing it needs their agreement (a date \
             change request on the project page)",
        ),
        (
            4,
            "Add a milestone",
            "its kind must be internal, review or delivery",
        ),
        (
            5,
            "Send the plan",
            "it needs step 1, which couldn't be prepared",
        ),
        (8, "Send the plan", "step 6 gives no project_id"),
        (10, "Add a milestone", "Alpha already has a final delivery"),
    ];
    for (n, label, why) in expected {
        assert_eq!(shown[n as usize - 1], refused(n, label, why), "{shown:?}");
    }
    // The ones that could be prepared have no refusal.
    for n in [6, 7, 9] {
        let warning = shown[n - 1].2.as_deref().unwrap_or_default();
        assert!(!warning.contains(NOT_PREPARED), "{shown:?}");
    }
    assert!(
        shown[5].1.starts_with("Add the milestone Grading"),
        "{shown:?}"
    );
    assert_eq!(shown[6].1, "Put Ari Artist on Grading (Alpha)");
    assert!(
        shown[8].1.starts_with("Add the milestone Final delivery"),
        "{shown:?}"
    );
}

/// A card never creates a project: `create_project` is offered to nobody, and a scripted call
/// to it is no prepared line (it says a new project is drafted), and nothing is written.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_card_never_creates_a_project(pool: PgPool) {
    let w = world(pool).await;
    w.h.gemini.push(say("Hello."));
    let (status, _) = chat(&w.h, &w.lead, ask("Hi")).await;
    assert_eq!(status, StatusCode::OK);
    let offered = tool_names(&w.h.gemini.requests()[0]);
    assert!(offered.contains(&"draft_project"), "{offered:?}");
    assert!(!offered.contains(&"create_project"), "{offered:?}");

    // A model that calls it anyway is told to draft instead; nothing runs, no card is made.
    let before = project_count(&w).await;
    let n = w.h.gemini.requests().len();
    w.h.gemini.push(calls(
        "create_project",
        json!({ "company_name": "Kestrel", "name": "Gamma", "delivery_date": "2026-12-31" }),
    ));
    w.h.gemini.push(say(
        "A new project is drafted: tell me the delivery date and I'll fill it in.",
    ));
    let (status, body) = chat(&w.h, &w.lead, ask("Make a project Gamma for Kestrel")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("card").is_none(), "{body}");
    let told = results(&w.h.gemini.requests()[n + 1], "create_project");
    assert_eq!(told[0]["error"], "not_offered", "{told:?}");
    assert_eq!(told[0]["why"], DRAFT_ONLY);
    assert_eq!(project_count(&w).await, before);
}

/// The model is shown why a line was not prepared, once, and its fixed list becomes the card; a
/// second refusal stays on the card; a repair turn that asks a question keeps what was prepared.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_model_sees_why_once_and_fixes_its_list(pool: PgPool) {
    let w = world(pool).await;
    w.h.gemini.push(turn(vec![(
        "add_milestone",
        json!({ "project_id": w.p1, "name": "Lighting", "kind": "internal",
                "planned_start": "2026-12-18", "planned_end": "2026-12-14" }),
    )]));
    w.h.gemini.push(turn(vec![(
        "add_milestone",
        json!({ "project_id": w.p1, "name": "Lighting", "kind": "internal",
                "planned_start": "2026-12-14", "planned_end": "2026-12-18" }),
    )]));
    let (status, body) = chat(&w.h, &w.lead, ask("Add Lighting to Alpha")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["reply"], PREPARED);
    assert_eq!(
        lines(&body["card"]),
        vec![line(
            1,
            "Add the milestone Lighting (internal, Mon 14 Dec – Fri 18 Dec) to Alpha",
            None
        )]
    );
    let reqs = w.h.gemini.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(
        results(&reqs[1], "add_milestone"),
        vec![json!({
            "step": 1,
            "prepared": false,
            "why": "the first day is after the last day",
            "next": "Fix this step and send the whole list again, or ask the person.",
        })]
    );

    // Only once: a second refusal is shown on the card as it is.
    let bad = || {
        turn(vec![
            ("send_plan", json!({ "project_id": w.p1 })),
            (
                "set_milestone_dates",
                json!({ "project_id": w.p1, "milestone_name": "Nope", "planned_end": "2026-12-20" }),
            ),
        ])
    };
    w.h.gemini.push(bad());
    w.h.gemini.push(bad());
    let (_, body) = chat(&w.h, &w.lead, ask("Again")).await;
    assert_eq!(body["reply"], PREPARED);
    assert_eq!(w.h.gemini.requests().len(), 4);
    assert_eq!(body["card"]["lines"][1]["prepared"], false);

    // A repair turn that asks a question instead keeps the card of what could be prepared.
    w.h.gemini.push(bad());
    w.h.gemini.push(say("Which milestone do you mean?"));
    let (_, body) = chat(&w.h, &w.lead, ask("Once more")).await;
    assert_eq!(body["reply"], "Which milestone do you mean?");
    assert_eq!(body["card"]["lines"][0]["prepared"], true, "{body}");
    assert_eq!(
        body["history"].as_array().unwrap().last().unwrap()["role"],
        "card"
    );
}

/// The helper remembers its confirmed cards in the conversation (what each line became, the new
/// milestone's id included), where the card stood, and never reads back someone else's card.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_helper_remembers_its_cards_and_what_became_of_them(pool: PgPool) {
    let w = world(pool).await;
    w.h.gemini.push(turn(vec![(
        "add_milestone",
        json!({ "project_id": w.p1, "name": "Lighting", "kind": "internal",
                "planned_start": "2026-12-14", "planned_end": "2026-12-18" }),
    )]));
    let (_, first) = chat(&w.h, &w.lead, ask("Add Lighting to Alpha")).await;
    let (status, done) = confirm(&w, &w.lead, &first["card"]).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    let lighting: Uuid = sqlx::query_scalar(
        "select id from app.milestones where project_id = $1 and name = 'Lighting'",
    )
    .bind(w.p1.as_uuid())
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();

    // Someone else's card in the history is not read back.
    w.h.gemini
        .push(turn(vec![("send_plan", json!({ "project_id": w.p1 }))]));
    let (_, theirs) = chat(&w.h, &w.other_lead, ask("Send Alpha's plan")).await;
    let mut history = first["history"].as_array().unwrap().clone();
    history.push(json!({ "role": "card", "id": theirs["card"]["id"] }));

    w.h.gemini.push(say("Lighting is added."));
    let (status, body) = chat(
        &w.h,
        &w.lead,
        json!({ "context": context(), "history": history, "text": "What did you do?" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let req = w.h.gemini.requests().last().unwrap().clone();
    let memories: Vec<String> = req
        .history
        .iter()
        .filter_map(|m| match m {
            Message::Model(t) if t.starts_with("[A change card I proposed earlier") => {
                Some(t.clone())
            }
            _ => None,
        })
        .collect();
    assert_eq!(memories.len(), 1, "{:?}", req.history);
    assert!(memories[0].contains("confirmed"), "{}", memories[0]);
    assert!(
        memories[0].contains(&format!(
            "1. Add the milestone Lighting (internal, Mon 14 Dec – Fri 18 Dec) to Alpha: done \
             (the new milestone's id: {lighting})"
        )),
        "{}",
        memories[0]
    );
    // It stands where the card was: after the helper's words that made it.
    let at = req
        .history
        .iter()
        .position(|m| matches!(m, Message::Model(t) if t.starts_with("[A change card")))
        .unwrap();
    assert_eq!(req.history[at - 1], Message::Model(PREPARED.into()));
    // The card stays in the history sent back.
    assert!(
        body["history"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["role"] == "card" && m["id"] == first["card"]["id"])
    );
}

/// An artist who may create projects is told, in the draft, that they are put on every milestone.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_artist_drafting_a_project_is_told_they_are_on_every_milestone(pool: PgPool) {
    let w = world(pool).await;
    let role = builtin_artist(&w.h).await;
    let asha =
        w.h.studio
            .staff("Asha Artist", "asha.a@xperie.nz", role)
            .await
            .unwrap();
    let asha = w.h.session_for(asha).await;
    let result = drafted(
        &w,
        &asha,
        "Own film for Kestrel, delivering 31 Dec",
        json!({ "company": "Kestrel", "name": "Own film", "delivery_date": "2026-12-31",
                "milestones": [
                    { "name": "Modelling" },
                    { "name": "Final delivery", "kind": "delivery" }
                ] }),
    )
    .await;
    let assumed = result["draft"]["assumed"].as_array().unwrap();
    assert!(
        assumed.contains(&json!("creator_on_milestones")),
        "{assumed:?}"
    );
}

/// A template made by SQL (the API refuses these shapes): `(name, kind)` of each row.
async fn raw_template(w: &World, name: &str, items: &[(&str, &str)]) -> Uuid {
    let studio = w.h.studio.id.as_uuid();
    let id: Uuid = sqlx::query_scalar(
        "insert into app.milestone_templates (studio_id, name) values ($1, $2) returning id",
    )
    .bind(studio)
    .bind(name)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    for (i, (n, k)) in items.iter().enumerate() {
        sqlx::query(
            "insert into app.template_milestones (template_id, studio_id, position, name, kind, \
             length_days) values ($1, $2, $3, $4, $5, 2)",
        )
        .bind(id)
        .bind(studio)
        .bind(i as i32)
        .bind(n)
        .bind(k)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    }
    id
}

/// Review finding 1: two prospects of one name are never picked for a new project: the draft
/// blocks on it and suggests each one, for the person to choose.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_draft_never_picks_between_prospects_of_one_name(pool: PgPool) {
    let w = world(pool).await;
    prospect(&w, "Pine Labs").await;
    prospect(&w, "Pine Labs").await;
    let admin =
        w.h.studio
            .staff("Asha Admin", "asha@xperie.nz", w.h.roles.admin)
            .await
            .unwrap();
    let admin = w.h.session_for(admin).await;
    let result = drafted(
        &w,
        &admin,
        "Pine one for Pine Labs, delivering 22 Dec",
        json!({ "company": "Pine Labs", "name": "Pine one", "delivery_date": "2026-12-22" }),
    )
    .await;
    let ambiguous: Vec<&Value> = result["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["code"] == "company_ambiguous")
        .collect();
    assert_eq!(ambiguous.len(), 1, "{result}");
    assert_eq!(ambiguous[0]["blocking"], true);
    let uses: Vec<&Value> = result["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["code"] == "use_company")
        .collect();
    assert_eq!(uses.len(), 2, "{result}");
    assert!(uses.iter().all(|s| s["name"] == "Pine Labs"), "{uses:?}");
    // Neither was picked.
    assert_eq!(result["draft"]["company"]["status"], "ambiguous");
}

/// Review finding 2: a template with no delivery gets a Final delivery row added at the end of
/// the draft's plan, said to be the server's; a template that has its delivery gets none.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_template_without_a_delivery_gets_a_final_delivery_row_at_the_end(pool: PgPool) {
    let w = world(pool).await;
    let (_, _social) = templates(&w).await;
    raw_template(
        &w,
        "Bare",
        &[("Edit", "internal"), ("Client look", "review")],
    )
    .await;
    let draft = |template: &str| {
        json!({ "company": "Kestrel", "name": "Gamma", "delivery_date": "2026-12-31",
                "template": template })
    };
    let result = drafted(&w, &w.lead, "Gamma for Kestrel on Bare", draft("Bare")).await;
    assert_eq!(result["draft"]["template"], "Bare", "{result}");
    let plan = result["draft"]["plan"].as_array().unwrap();
    let names: Vec<&str> = plan.iter().map(|r| r["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Edit", "Client look", "Final delivery"], "{result}");
    let last = plan.last().unwrap();
    assert_eq!(last["kind"], "delivery");
    assert_eq!(last["added_by_the_server"], true);
    assert!(
        plan[..2].iter().all(|r| r["added_by_the_server"] == false),
        "{plan:?}"
    );

    // A template that has its delivery needs no extra row.
    let result = drafted(
        &w,
        &w.lead,
        "Gamma for Kestrel on Short social",
        draft("Short social"),
    )
    .await;
    let plan = result["draft"]["plan"].as_array().unwrap();
    assert_eq!(plan.len(), 2, "{result}");
    assert_eq!(plan[1]["name"], "Final delivery");
    assert!(
        plan.iter().all(|r| r["added_by_the_server"] == false),
        "{plan:?}"
    );
}

/// Review finding 11: two milestones of one name on a new project are a question, not a pick:
/// the draft says the name is ambiguous and puts nobody on either row.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_name_shared_by_two_new_milestones_is_said_back_not_picked(pool: PgPool) {
    let w = world(pool).await;
    raw_template(
        &w,
        "Twice",
        &[
            ("Polish", "internal"),
            ("Polish", "internal"),
            ("Final delivery", "delivery"),
        ],
    )
    .await;
    let result = drafted(
        &w,
        &w.lead,
        "Gamma for Kestrel on Twice, Ari on Polish",
        json!({ "company": "Kestrel", "name": "Gamma", "delivery_date": "2026-12-31",
                "template": "Twice",
                "assignments": [{ "milestone": "Polish", "people": ["Ari"] }] }),
    )
    .await;
    let notes = &result["not_used"];
    assert!(
        codes(notes).contains(&"ambiguous_milestone".to_string()),
        "{notes}"
    );
    let plan = result["draft"]["plan"].as_array().unwrap();
    assert_eq!(plan.len(), 3, "{result}");
    assert!(
        plan.iter().all(|r| r["people"] == json!([])),
        "nobody on either Polish: {plan:?}"
    );
}

/// Review finding 6: the people finder takes whole words of two letters or more.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_people_finder_matches_whole_words_of_two_letters(pool: PgPool) {
    let w = world(pool).await;
    let fay =
        w.h.studio
            .freelancer(
                "Fay Free",
                "fay@example.com",
                w.h.roles.freelancer,
                d(12, 31) + chrono::Duration::days(60),
            )
            .await
            .unwrap();
    w.h.gemini.push(turn(vec![
        ("assignable_people", json!({ "name": "a" })),
        ("assignable_people", json!({ "name": "Fay" })),
        ("assignable_people", json!({ "name": "ay" })),
    ]));
    w.h.gemini.push(say("Done."));
    let (status, body) = chat(&w.h, &w.lead, ask("Who is Fay?")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let found = results(&w.h.gemini.requests()[1], "assignable_people");
    let ids = |v: &Value| -> Vec<Value> { v["people"].as_array().unwrap().to_vec() };
    assert!(
        ids(&found[0]).is_empty(),
        "one letter names nobody: {found:?}"
    );
    let named = ids(&found[1]);
    assert_eq!(named.len(), 1, "{found:?}");
    assert_eq!(named[0]["user_id"], json!(fay));
    assert!(ids(&found[2]).is_empty(), "part of a word: {found:?}");
}

/// Review finding 7: the brief's words are not sent to the model.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_project_overview_leaves_out_the_brief_note(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "update app.projects set brief_note = 'Secret pricing: zebra-quartz-77' where id = $1",
    )
    .bind(w.p1.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    w.h.gemini.push(turn(vec![(
        "project_overview",
        json!({ "project_id": w.p1 }),
    )]));
    w.h.gemini.push(say("Here it is."));
    let (status, body) = chat(&w.h, &w.lead, ask("Tell me about Alpha")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let got = &results(&w.h.gemini.requests()[1], "project_overview")[0];
    assert_eq!(got["project"]["name"], "Alpha", "{got}");
    assert!(got["project"].get("brief_note").is_none(), "{got}");
    assert!(!got.to_string().contains("zebra-quartz-77"), "{got}");
}

const TOO_BIG: &str = "That needed more reading than one message allows. Please ask about one \
                       project, or a shorter period.";

/// Review finding 5: a repair turn over the reading cap says so and keeps the prepared lines.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_repair_turn_over_the_reading_cap_still_returns_the_prepared_card(pool: PgPool) {
    let w = world(pool).await;
    // Each list stays under one read's cap (`read_tools::MAX_RESULT_CHARS`) while eight of them
    // pass the message's (0125 made every project row a little longer).
    sqlx::query(
        "insert into app.projects (studio_id, client_company_id, code, name) \
         select $1, client_company_id, 'BIG-' || g, 'A very long project name to fill the answer ' \
         || repeat('x', 60) || g from app.projects, generate_series(1, 100) g where code = 'KES-1'",
    )
    .bind(w.h.studio.id.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let mut calls: Vec<(&str, Value)> = (0..8).map(|_| ("list_projects", json!({}))).collect();
    calls.push((
        "update_project",
        json!({ "project_id": w.p1, "round_limit": 2 }),
    ));
    calls.push((
        "set_milestone_dates",
        json!({ "project_id": w.p1, "milestone_name": "Nope", "planned_end": "2026-12-20" }),
    ));
    w.h.gemini.push(turn(calls));
    w.h.gemini.push(say("Unused."));
    let (status, body) = chat(&w.h, &w.lead, ask("Change Alpha")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["reply"], TOO_BIG, "{body}");
    assert_eq!(body["card"]["lines"][0]["prepared"], true, "{body}");
    assert_eq!(body["card"]["lines"][1]["prepared"], false, "{body}");
    assert_eq!(w.h.gemini.requests().len(), 1, "no second turn was asked");
}

/// Phase 3 review: an email or number the person never typed is refused on a card, as on a draft.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_card_refuses_a_contact_the_person_never_typed(pool: PgPool) {
    let w = world(pool).await;
    let invite = (
        "invite_client",
        json!({ "project_id": w.p1, "display_name": "Riya Rao", "email": "riya.rao@kestrel.com" }),
    );
    w.h.gemini.push(turn(vec![invite.clone()]));
    w.h.gemini.push(turn(vec![invite]));
    let (status, body) = chat(
        &w.h,
        &w.lead,
        ask("Invite Riya Rao to Alpha, her email is riya@kestrel.com"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let shown = lines(&body["card"]);
    assert_eq!(shown.len(), 1, "{body}");
    assert_eq!(
        shown[0].2.as_deref(),
        Some(
            format!(
                "{NOT_PREPARED}: that email address or phone number isn't one the person typed: \
                 use only what they wrote, or ask them for it"
            )
            .as_str()
        ),
        "{body}"
    );
}
