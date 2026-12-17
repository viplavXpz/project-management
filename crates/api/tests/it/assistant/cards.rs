//! Change cards (design 5.2, 5.3; Task 3.1): the model's change calls of one turn become one
//! stored card, in words the server writes, with warnings from what the routes will really do.
//! Nothing is applied here (Task 3.2 applies a confirmed card).

use axum::http::{Method, StatusCode};
use chrono::{Duration, NaiveDate};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use providers::gemini::ChatReply;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::kit::*;
use crate::common::*;

pub(super) const PREPARED: &str = "Here's what I'll do. Nothing changes until you confirm.";
pub(super) const NOT_PREPARED: &str = "This step couldn't be prepared";
pub(super) const CARDS: &str = "/api/assistant/cards";

pub(super) struct World {
    pub(super) h: Harness,
    pub(super) lead: String,
    pub(super) other_lead: String,
    pub(super) artist: String,
    pub(super) artist_id: UserId,
    /// Alpha (Kestrel): Layout review (client-facing) and Modelling (internal), plan in Draft.
    pub(super) p1: ProjectId,
    pub(super) review: MilestoneId,
    pub(super) modelling: MilestoneId,
}

pub(super) fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

pub(super) async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let s = h.studio.clone();
    let lead_id = s
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let other_id = s
        .staff("Leo Lead", "leo@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let artist_id = s
        .staff("Ari Artist", "ari@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let p1 = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    s.assign(p1, artist_id).await.unwrap();
    let review = s
        .milestone(
            p1,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let modelling = s
        .milestone(
            p1,
            2,
            "Modelling",
            MilestoneKind::Internal,
            d(12, 7),
            d(12, 11),
        )
        .await
        .unwrap();
    switch_on(&h, 100, 20_000_000).await;
    World {
        lead: h.session_for(lead_id).await,
        other_lead: h.session_for(other_id).await,
        artist: h.session_for(artist_id).await,
        artist_id,
        h,
        p1,
        review,
        modelling,
    }
}

/// The model calls these tools in one turn.
pub(super) fn turn(calls: Vec<(&str, Value)>) -> ChatReply {
    ChatReply {
        text: Some("Sure, doing that now.".into()),
        tool_calls: calls.into_iter().map(|(n, a)| (n.to_string(), a)).collect(),
        signatures: vec![],
        tokens_in: 10,
        tokens_out: 5,
    }
}

/// `[{n, text, warning?}]` as the card shows them.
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

pub(super) async fn card_of(w: &World, session: &str, calls: Vec<(&str, Value)>) -> Value {
    // A line that can't be prepared is shown back to the model once: it sends the same list
    // again (an unused second answer is dropped).
    // What the person typed holds every value of the calls (a contact must be in their words).
    let typed = format!("Please do it: {}", json!(calls));
    w.h.gemini.push(turn(calls.clone()));
    w.h.gemini.push(turn(calls));
    let (status, body) = chat(&w.h, session, ask(&typed)).await;
    w.h.gemini.clear();
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["reply"], PREPARED, "{body}");
    body["card"].clone()
}

pub(super) async fn get_card(w: &World, session: &str, id: &str) -> (StatusCode, Value) {
    let res =
        w.h.call(Method::GET, &format!("{CARDS}/{id}"), Some(session), None)
            .await;
    (res.status(), body_json(res).await)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn change_calls_become_one_card_and_nothing_changes(pool: PgPool) {
    let w = world(pool).await;
    let audited = async || -> i64 {
        sqlx::query_scalar("select count(*) from app.audit_events")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap()
    };
    let audit_before = audited().await;
    let set_people = json!({
        "project_id": w.p1, "milestone_id": w.modelling, "user_ids": [w.artist_id]
    });
    let calls = vec![
        // A read in the same turn still runs; it is not a line.
        ("project_overview", json!({ "project_id": w.p1 })),
        ("assign_people", set_people.clone()),
        ("send_plan", json!({ "project_id": w.p1 })),
        // Not a date: the line says it couldn't be prepared, the chat goes on.
        (
            "set_milestone_dates",
            json!({ "project_id": w.p1, "milestone_id": w.review, "planned_start": "soon" }),
        ),
    ];
    // The model is shown why line 3 couldn't be prepared, and sends the same list again.
    w.h.gemini.push(turn(calls.clone()));
    w.h.gemini.push(turn(calls));
    let (status, body) = chat(&w.h, &w.lead, ask("Put Ari on modelling and send the plan")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["reply"], PREPARED);
    let card = &body["card"];
    assert_eq!(
        lines(card),
        vec![
            line(1, "Put Ari Artist on Modelling (Alpha)", None),
            line(
                2,
                "Send Alpha's plan to the client",
                Some("The client is notified")
            ),
            line(
                3,
                "Set a milestone's dates",
                Some(&format!(
                    "{NOT_PREPARED}: the first day isn't a day (YYYY-MM-DD)"
                ))
            ),
        ]
    );
    assert_eq!(card["expires_at"], "2026-12-01T09:30:00.000Z");
    assert_eq!(card["state"], "open");
    // Asked once more, with what became of each call; then the card ends the message.
    let reqs = w.h.gemini.requests();
    assert_eq!(reqs.len(), 2);
    for t in ["create_project", "assign_people", "send_plan", "move_dates"] {
        assert!(tool_names(&reqs[0]).contains(&t), "{t} not offered");
    }
    assert_eq!(
        results(&reqs[1], "set_milestone_dates"),
        vec![json!({
            "step": 3,
            "prepared": false,
            "why": "the first day isn't a day (YYYY-MM-DD)",
            "next": "Fix this step and send the whole list again, or ask the person.",
        })]
    );
    assert_eq!(
        results(&reqs[1], "send_plan"),
        vec![json!({ "step": 2, "prepared": true, "line": "Send Alpha's plan to the client" })]
    );
    assert!(results(&reqs[1], "project_overview")[0]["project"].is_object());
    assert_eq!(
        body["history"],
        json!([
            { "role": "user", "text": "Put Ari on modelling and send the plan" },
            // The model's words of the turn shown back for repair.
            { "role": "model", "text": "Sure, doing that now." },
            { "role": "model", "text": PREPARED },
            { "role": "card", "id": card["id"] }
        ])
    );

    // Stored for its maker, with the calls as the model made them.
    let id: Uuid = card["id"].as_str().unwrap().parse().unwrap();
    let (state, stored): (String, Value) =
        sqlx::query_as("select state, lines from app.assistant_cards where id = $1")
            .bind(id)
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(state, "open");
    assert_eq!(stored[0]["tool"], "assign_people");
    assert_eq!(stored[0]["args"], set_people);
    assert_eq!(stored[1]["tool"], "send_plan");
    assert_eq!(
        stored[2]["warning"],
        format!("{NOT_PREPARED}: the first day isn't a day (YYYY-MM-DD)")
    );

    // Nothing changed.
    let (plan, assignees): (String, i64) = sqlx::query_as(
        "select (select plan_status from app.projects where id = $1), \
                (select count(*) from app.milestone_assignees where milestone_id = $2)",
    )
    .bind(w.p1.as_uuid())
    .bind(w.modelling.as_uuid())
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!((plan.as_str(), assignees), ("draft", 0));
    assert_eq!(audited().await, audit_before);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_artist_is_offered_only_their_own_changes(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(w.modelling.as_uuid())
    .bind(w.artist_id.as_uuid())
    .bind(w.h.studio.id.as_uuid())
    .bind(w.p1.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let card = card_of(
        &w,
        &w.artist,
        vec![
            (
                "set_my_status",
                json!({ "milestone_id": w.modelling, "status": "in_progress" }),
            ),
            // Not theirs: the route would refuse it, so it is not prepared.
            (
                "set_my_status",
                json!({ "milestone_id": w.review, "status": "done" }),
            ),
        ],
    )
    .await;
    assert_eq!(
        lines(&card),
        vec![
            line(1, "Mark Modelling (Alpha) as in progress", None),
            line(
                2,
                "Set the status of my work",
                Some(&format!(
                    "{NOT_PREPARED}: that isn't one of your tasks or milestones"
                ))
            ),
        ]
    );
    let offered = tool_names(&w.h.gemini.requests()[0]);
    assert!(offered.contains(&"set_my_status"));
    for t in ["create_project", "send_plan", "invite_client", "move_dates"] {
        assert!(!offered.contains(&t), "{t} offered to an artist");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn warnings_follow_the_real_effect(pool: PgPool) {
    let w = world(pool).await;
    // Maya was invited to Alpha and has not signed in yet.
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/projects/{}/invitations", w.p1),
            Some(&w.lead),
            Some(json!({
                "display_name": "Maya Menon",
                "email": "maya@kestrel.com",
                "role_id": w.h.roles.client_lead,
            })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);

    let new_project = |send_now: bool| {
        json!({
            "company_name": "Kestrel",
            "name": "Gamma",
            "delivery_date": "2026-12-15",
            "client_person": { "name": "Dev Das", "contact": "dev@kestrel.com", "send_now": send_now }
        })
    };
    let card = card_of(
        &w,
        &w.lead,
        vec![
            // The invitation route sends at once.
            (
                "invite_client",
                json!({ "project_id": w.p1, "display_name": "Riya Rao", "email": "riya@kestrel.com" }),
            ),
            // Without send_now the invitation goes with the plan: nobody is emailed now.
            ("create_project", new_project(false)),
            ("create_project", new_project(true)),
            // Line 2's new project; Dev waits for its plan.
            ("send_plan", json!({ "project_id": "$2.project_id" })),
            // Maya and Riya (line 1) have not signed in.
            ("send_plan", json!({ "project_id": w.p1 })),
            // The plan is sent by line 5 when this runs.
            (
                "set_milestone_dates",
                json!({ "project_id": w.p1, "milestone_id": w.review,
                        "planned_start": "2026-12-02", "planned_end": "2026-12-08" }),
            ),
            // Line 6 took it back: a Draft changes freely.
            (
                "set_milestone_dates",
                json!({ "project_id": w.p1, "milestone_id": w.review, "planned_end": "2026-12-09" }),
            ),
        ],
    )
    .await;
    assert_eq!(
        lines(&card),
        vec![
            line(
                1,
                "Invite Riya Rao (riya@kestrel.com) to Alpha as Client lead",
                Some("Emails Riya Rao")
            ),
            line(
                2,
                "Create the project Gamma for Kestrel, delivering Tue 15 Dec, with Dev Das \
                 (dev@kestrel.com) as the first client person. Assumed: 3 feedback rounds",
                None
            ),
            line(
                3,
                "Create the project Gamma for Kestrel, delivering Tue 15 Dec, with Dev Das \
                 (dev@kestrel.com) as the first client person. Assumed: 3 feedback rounds",
                Some("Emails Dev Das")
            ),
            line(
                4,
                "Send Gamma's plan to the client",
                Some(
                    "The client is notified. Re-sends the invitation to 1 person who hasn't \
                     signed in"
                )
            ),
            line(
                5,
                "Send Alpha's plan to the client",
                Some(
                    "The client is notified. Re-sends the invitation to 2 people who haven't \
                     signed in"
                )
            ),
            line(
                6,
                "Set Layout review (Alpha) to Wed 2 Dec – Tue 8 Dec",
                Some("Takes the plan back from the client")
            ),
            line(7, "Set Layout review (Alpha) to end Wed 9 Dec", None),
        ]
    );

    // A plan already sent: a client-facing milestone's dates take it back; an internal one's
    // do not.
    sqlx::query("update app.projects set plan_status = 'sent' where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let card = card_of(
        &w,
        &w.lead,
        vec![
            (
                "set_milestone_dates",
                json!({ "project_id": w.p1, "milestone_id": w.modelling,
                        "planned_start": "2026-12-08", "planned_end": "2026-12-11" }),
            ),
            (
                "move_dates",
                json!({ "project_id": w.p1, "item": { "kind": "milestone", "id": w.review },
                        "dates": { "start": "2026-12-02", "end": "2026-12-04" } }),
            ),
        ],
    )
    .await;
    assert_eq!(
        lines(&card),
        vec![
            line(1, "Set Modelling (Alpha) to Tue 8 Dec – Fri 11 Dec", None),
            line(
                2,
                "Move Layout review (Alpha) to Wed 2 Dec – Fri 4 Dec",
                Some("Takes the plan back from the client")
            ),
        ]
    );
    // The schedule change carries what the person saw, as the page sends it.
    let id: Uuid = card["id"].as_str().unwrap().parse().unwrap();
    let stored: Value = sqlx::query_scalar("select lines from app.assistant_cards where id = $1")
        .bind(id)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(
        stored[1]["args"]["expected"],
        json!({ "start": "2026-12-01", "end": "2026-12-05", "assignees": [] })
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_card_belongs_to_its_maker(pool: PgPool) {
    let w = world(pool).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![("send_plan", json!({ "project_id": w.p1 }))],
    )
    .await;
    let id = card["id"].as_str().unwrap().to_string();

    let (status, body) = get_card(&w, &w.lead, &id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body, card);

    for other in [&w.other_lead, &w.artist] {
        let (status, body) = get_card(&w, other, &id).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
        assert_eq!(body, json!({ "error": "not_found" }));
    }
    for unknown in [Uuid::now_v7().to_string(), "nope".to_string()] {
        let (status, _) = get_card(&w, &w.lead, &unknown).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    // Signed out.
    let res =
        w.h.call(Method::GET, &format!("{CARDS}/{id}"), None, None)
            .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_card_expires_after_30_minutes(pool: PgPool) {
    let w = world(pool).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![("send_plan", json!({ "project_id": w.p1 }))],
    )
    .await;
    let id = card["id"].as_str().unwrap().to_string();
    assert_eq!(card["expires_at"], "2026-12-01T09:30:00.000Z");
    let (made, ends): (chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>) =
        sqlx::query_as("select created_at, expires_at from app.assistant_cards where id = $1")
            .bind(id.parse::<Uuid>().unwrap())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!((made, ends - made), (t0(), Duration::minutes(30)));

    w.h.clock.set(t0() + Duration::minutes(29));
    let (_, body) = get_card(&w, &w.lead, &id).await;
    assert_eq!(body["state"], "open");

    w.h.clock.set(t0() + Duration::minutes(31));
    let (status, body) = get_card(&w, &w.lead, &id).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "expired");
    assert_eq!(body["expires_at"], "2026-12-01T09:30:00.000Z");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_line_says_if_it_was_prepared_and_where_to_edit_it(pool: PgPool) {
    let w = world(pool).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![
            (
                "assign_people",
                json!({ "project_id": w.p1, "milestone_id": w.modelling, "user_ids": [w.artist_id] }),
            ),
            (
                "set_milestone_dates",
                json!({ "project_id": w.p1, "milestone_id": w.review, "planned_start": "soon" }),
            ),
        ],
    )
    .await;
    let lines = card["lines"].as_array().unwrap();
    assert_eq!(lines[0]["prepared"], true, "{card}");
    assert_eq!(
        lines[0]["edit_href"],
        format!("/projects/{}#milestone-{}", w.p1, w.modelling),
        "{card}"
    );
    assert_eq!(lines[1]["prepared"], false, "{card}");
    assert!(lines[1].get("edit_href").is_none(), "{card}");
    // The raw arguments stay on the server.
    assert!(lines[0].get("args").is_none() && lines[0].get("tool").is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn create_project_card_shows_every_term(pool: PgPool) {
    let w = world(pool).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![
            // Every term the model may send, none of them the usual.
            (
                "create_project",
                json!({
                    "company_name": "  kestrel ",
                    "name": "  Gamma \n  launch\tfilm ",
                    "code": "KES-2",
                    "job_type": "3D product video",
                    "round_limit": 1,
                    "feedback_send_mode": "client_lead_only",
                    "delivery_date": "2026-12-15",
                    "client_person": {
                        "name": "Dev Das", "contact": "dev@kestrel.com",
                        "role_id": w.h.roles.client_reviewer
                    }
                }),
            ),
            // No company by that name: a new one is made.
            (
                "create_project",
                json!({ "company_name": "Nimbus", "name": "Delta", "round_limit": 0 }),
            ),
            // The usual terms are not spelled out.
            (
                "create_project",
                json!({ "company_name": "Kestrel", "name": "Epsilon", "round_limit": 3,
                        "feedback_send_mode": "any_member" }),
            ),
            (
                "assign_comments",
                json!({ "project_id": w.p1, "comment_ids": [Uuid::now_v7(), Uuid::now_v7()],
                        "user_id": w.artist_id, "skip_disputed": false }),
            ),
            (
                "assign_comments",
                json!({ "project_id": w.p1, "comment_ids": [Uuid::now_v7()],
                        "user_id": w.artist_id }),
            ),
        ],
    )
    .await;
    assert_eq!(
        lines(&card),
        vec![
            line(
                1,
                "Create the project Gamma launch film for Kestrel, code KES-2, job type 3D \
                 product video, delivering Tue 15 Dec, 1 feedback round (usual 3), only client \
                 leads send feedback, with Dev Das (dev@kestrel.com) as the first client person, \
                 role Client reviewer",
                None
            ),
            line(
                2,
                "Create the project Delta for a new client company: Nimbus, no feedback rounds \
                 (usual 3)",
                Some("No delivery date yet: its milestones get dates to set later")
            ),
            line(
                3,
                "Create the project Epsilon for Kestrel",
                Some("No delivery date yet: its milestones get dates to set later")
            ),
            line(
                4,
                "Give 2 client comments on Alpha to Ari Artist, including ones the client team \
                 disagrees on",
                None
            ),
            line(5, "Give 1 client comment on Alpha to Ari Artist", None),
        ]
    );
    // What is sent is what the line says.
    let id: Uuid = card["id"].as_str().unwrap().parse().unwrap();
    let stored: Value = sqlx::query_scalar("select lines from app.assistant_cards where id = $1")
        .bind(id)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(stored[0]["args"]["name"], "Gamma launch film");
    // The studio's own Kestrel, by its id: never a second company of that name.
    assert!(
        stored[0]["args"].get("company_name").is_none(),
        "{}",
        stored[0]
    );
    let kestrel: Uuid = sqlx::query_scalar("select id from app.companies where name = 'Kestrel'")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(stored[0]["args"]["company_id"], json!(kestrel));
    assert_eq!(stored[1]["args"]["company_name"], "Nimbus");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_name_the_route_would_refuse_is_not_prepared_and_says_why(pool: PgPool) {
    let w = world(pool).await;
    let long = "a".repeat(121);
    let card = card_of(
        &w,
        &w.lead,
        vec![
            (
                "create_project",
                json!({ "company_name": "Kestrel", "name": long }),
            ),
            (
                "create_project",
                json!({ "company_name": "x".repeat(121), "name": "Gamma" }),
            ),
            (
                "create_project",
                json!({ "company_name": "Kestrel", "name": "Gamma", "round_limit": 25 }),
            ),
            (
                "create_project",
                json!({ "company_name": "Kestrel", "name": "Gamma", "code": "KES 2" }),
            ),
            (
                "create_project",
                json!({ "company_name": "Kestrel", "name": "Gam\u{202E}ma" }),
            ),
        ],
    )
    .await;
    assert_eq!(
        lines(&card),
        vec![
            line(
                1,
                "Create a project",
                Some(&format!(
                    "{NOT_PREPARED}: the project name is longer than 120 characters"
                ))
            ),
            line(
                2,
                "Create a project",
                Some(&format!(
                    "{NOT_PREPARED}: the client company's name is longer than 120 characters"
                ))
            ),
            line(
                3,
                "Create a project",
                Some(&format!(
                    "{NOT_PREPARED}: feedback rounds must be a number from 0 to 20"
                ))
            ),
            line(
                4,
                "Create a project",
                Some(&format!(
                    "{NOT_PREPARED}: a project code has only letters, digits, dashes, \
                     underscores and dots, up to 40"
                ))
            ),
            line(
                5,
                "Create a project",
                Some(&format!(
                    "{NOT_PREPARED}: the project name has hidden characters"
                ))
            ),
        ]
    );
    assert!(
        card["lines"]
            .as_array()
            .unwrap()
            .iter()
            .all(|l| l["prepared"] == false)
    );
}
