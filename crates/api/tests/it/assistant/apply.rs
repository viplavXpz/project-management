//! Confirming a change card (design 5.2, 5.3; Task 3.2): each ticked line runs through its real
//! route, in-process, as the person, so permissions, rate limits, audit entries and "ask first"
//! answers behave as a click in the page. Audit entries are marked "via the helper".

use axum::http::{Method, StatusCode};
use chrono::Duration;
use domain::clock::Clock;
use domain::ids::UserId;
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::cards::{CARDS, NOT_PREPARED, World, card_of, d, get_card, world};
use crate::common::*;

async fn post(w: &World, session: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let res = w.h.call(Method::POST, uri, Some(session), body).await;
    (res.status(), body_json(res).await)
}

async fn confirm(w: &World, session: &str, card: &str, lines: &[u16]) -> (StatusCode, Value) {
    post(
        w,
        session,
        &format!("{CARDS}/{card}/confirm"),
        Some(json!({ "lines": lines })),
    )
    .await
}

async fn answer(w: &World, session: &str, card: &str, body: Value) -> (StatusCode, Value) {
    post(w, session, &format!("{CARDS}/{card}/answer"), Some(body)).await
}

fn id_of(card: &Value) -> String {
    card["id"].as_str().unwrap().to_string()
}

/// What became of each line, by its `outcome`.
fn kinds(body: &Value) -> Vec<String> {
    body["outcomes"]
        .as_array()
        .unwrap_or_else(|| panic!("no outcomes: {body}"))
        .iter()
        .map(|o| o["outcome"].as_str().unwrap().to_string())
        .collect()
}

/// The newest audit entry's id (0: none yet).
async fn last_audit(w: &World) -> i64 {
    sqlx::query_scalar("select coalesce(max(id), 0) from app.audit_events")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

/// `(action, via_assistant)` of the audit entries after `since`, in order.
async fn audited_since(w: &World, since: i64) -> Vec<(String, bool)> {
    sqlx::query_as("select action, via_assistant from app.audit_events where id > $1 order by id")
        .bind(since)
        .fetch_all(&w.h.db.admin)
        .await
        .unwrap()
}

async fn card_state(w: &World, card: &str) -> String {
    sqlx::query_scalar("select state from app.assistant_cards where id = $1")
        .bind(card.parse::<Uuid>().unwrap())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

async fn plan_status(w: &World) -> String {
    sqlx::query_scalar("select plan_status from app.projects where id = $1")
        .bind(w.p1.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

async fn assignees(w: &World, milestone: impl Into<Uuid>) -> Vec<Uuid> {
    sqlx::query_scalar(
        "select user_id from app.milestone_assignees where milestone_id = $1 order by user_id",
    )
    .bind(milestone.into())
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap()
}

/// Alpha gets its final delivery, so its plan can be sent.
async fn with_delivery(w: &World) {
    w.h.studio
        .milestone(
            w.p1,
            3,
            "Final delivery",
            MilestoneKind::Delivery,
            d(12, 14),
            d(12, 14),
        )
        .await
        .unwrap();
}

/// How many milestones Alpha has named Compositing (the one a card line adds).
async fn new_milestones(w: &World) -> i64 {
    sqlx::query_scalar(
        "select count(*) from app.milestones where project_id = $1 and name = 'Compositing'",
    )
    .bind(w.p1.as_uuid())
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap()
}

async fn staff(w: &World, name: &str, email: &str) -> UserId {
    w.h.studio
        .staff(name, email, w.h.roles.artist)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_three_line_card_applies_in_order_and_is_audited_via_the_helper(pool: PgPool) {
    let w = world(pool).await;
    with_delivery(&w).await;
    let asha = staff(&w, "Asha Rao", "asha.rao@xperie.nz").await;
    // A change from the page first: not via the helper.
    let res =
        w.h.call(
            Method::PUT,
            &format!(
                "/api/projects/{}/milestones/{}/assignees",
                w.p1, w.modelling
            ),
            Some(&w.lead),
            Some(json!({ "user_ids": [w.artist_id] })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let before = last_audit(&w).await;
    assert_eq!(
        audited_since(&w, 0).await.last().unwrap(),
        &("milestone.assigned".to_string(), false)
    );

    let card = card_of(
        &w,
        &w.lead,
        vec![
            (
                "add_milestone",
                json!({ "project_id": w.p1, "name": "Compositing", "kind": "internal",
                        "planned_start": "2026-12-08", "planned_end": "2026-12-10" }),
            ),
            (
                "assign_people",
                json!({ "project_id": w.p1, "milestone_id": w.review, "user_ids": [asha] }),
            ),
            ("send_plan", json!({ "project_id": w.p1 })),
        ],
    )
    .await;
    let id = id_of(&card);
    let (status, body) = confirm(&w, &w.lead, &id, &[1, 2, 3]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["applied", "applied", "applied"], "{body}");
    assert_eq!(body["outcomes"][0]["n"], 1);

    // Each line did what the page does.
    assert_eq!(new_milestones(&w).await, 1);
    assert_eq!(assignees(&w, w.review).await, vec![asha.as_uuid()]);
    assert_eq!(plan_status(&w).await, "sent");
    assert_eq!(card_state(&w, &id).await, "done");
    let (_, read) = get_card(&w, &w.lead, &id).await;
    assert_eq!(read["state"], "done");
    assert_eq!(kinds(&read), ["applied", "applied", "applied"]);

    // Audited as usual, in line order, every entry marked "via the helper".
    let rows = audited_since(&w, before).await;
    let actions: Vec<&str> = rows.iter().map(|(a, _)| a.as_str()).collect();
    let at = |a: &str| {
        actions
            .iter()
            .position(|x| *x == a)
            .unwrap_or_else(|| panic!("no {a} in {actions:?}"))
    };
    assert!(
        at("milestone.created") < at("milestone.assigned"),
        "{actions:?}"
    );
    assert!(at("milestone.assigned") < at("plan.sent"), "{actions:?}");
    assert!(rows.iter().all(|(_, via)| *via), "{rows:?}");

    // The page again afterwards: not via the helper.
    let res =
        w.h.call(
            Method::PUT,
            &format!(
                "/api/projects/{}/milestones/{}/assignees",
                w.p1, w.modelling
            ),
            Some(&w.lead),
            Some(json!({ "user_ids": [w.artist_id, asha] })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let after = audited_since(&w, before).await;
    assert_eq!(
        after.last().unwrap(),
        &("milestone.assigned".to_string(), false)
    );
}

/// A card stored for the artist as if its lines were prepared (the model is never offered
/// `send_plan` without `plan.send`): the route checks again and refuses.
async fn stored_card(w: &World, user: UserId, lines: Value) -> String {
    let id = Uuid::now_v7();
    let now = w.h.clock.now();
    sqlx::query(
        "insert into app.assistant_cards (id, studio_id, user_id, lines, created_at, expires_at) \
         values ($1, $2, $3, $4, $5, $6)",
    )
    .bind(id)
    .bind(w.h.studio.id.as_uuid())
    .bind(user.as_uuid())
    .bind(lines)
    .bind(now)
    .bind(now + Duration::minutes(30))
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    id.to_string()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_artist_card_line_to_send_the_plan_fails_with_the_portals_sentence_and_stops(
    pool: PgPool,
) {
    let w = world(pool).await;
    let id = stored_card(
        &w,
        w.artist_id,
        json!([
            { "n": 1, "tool": "send_plan", "args": { "project_id": w.p1 },
              "text": "Send Alpha's plan to the client", "prepared": true },
            { "n": 2, "tool": "set_my_status",
              "args": { "milestone_id": w.modelling, "status": "in_progress" },
              "text": "Mark Modelling (Alpha) as in progress", "prepared": true }
        ]),
    )
    .await;
    let before = last_audit(&w).await;
    let (status, body) = confirm(&w, &w.artist, &id, &[1, 2]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["failed", "not_applied"], "{body}");
    let failed = &body["outcomes"][0];
    assert_eq!(failed["status"], 404);
    assert_eq!(failed["code"], "not_found");
    assert_eq!(
        failed["message"],
        "That doesn't exist, or you no longer have access to it."
    );
    assert!(body["outcomes"][1]["reason"].is_string(), "{body}");
    assert_eq!(plan_status(&w).await, "draft");
    assert!(audited_since(&w, before).await.is_empty());
    assert_eq!(card_state(&w, &id).await, "done");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_failed_middle_line_marks_the_rest_not_applied(pool: PgPool) {
    let w = world(pool).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![
            (
                "set_milestone_dates",
                json!({ "project_id": w.p1, "milestone_id": w.modelling,
                        "planned_start": "2026-12-08", "planned_end": "2026-12-14" }),
            ),
            (
                "set_milestone_dates",
                json!({ "project_id": w.p1, "milestone_id": w.review, "planned_end": "2026-12-06" }),
            ),
            ("send_plan", json!({ "project_id": w.p1 })),
        ],
    )
    .await;
    // Someone moves the review after the card was made: line 2 is out of date.
    sqlx::query("update app.milestones set planned_end = '2026-12-04' where id = $1")
        .bind(w.review.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let (status, body) = confirm(&w, &w.lead, &id_of(&card), &[1, 2, 3]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["applied", "failed", "not_applied"], "{body}");
    assert_eq!(body["outcomes"][1]["status"], 409);
    assert_eq!(body["outcomes"][1]["code"], "milestone_changed");
    let modelling: (chrono::NaiveDate, chrono::NaiveDate) =
        sqlx::query_as("select planned_start, planned_end from app.milestones where id = $1")
            .bind(w.modelling.as_uuid())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(modelling, (d(12, 8), d(12, 14)));
    assert_eq!(plan_status(&w).await, "draft");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn confirm_twice_gives_409(pool: PgPool) {
    let w = world(pool).await;
    with_delivery(&w).await;
    let send = || vec![("send_plan", json!({ "project_id": w.p1 }))];
    let card = card_of(&w, &w.lead, send()).await;
    let id = id_of(&card);
    // Signed out, or someone else: refused before any line runs.
    let res =
        w.h.call(
            Method::POST,
            &format!("{CARDS}/{id}/confirm"),
            None,
            Some(json!({ "lines": [1] })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    let (status, _) = confirm(&w, &w.other_lead, &id, &[1]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(plan_status(&w).await, "draft");

    let (status, body) = confirm(&w, &w.lead, &id, &[1]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["applied"]);
    let (status, body) = confirm(&w, &w.lead, &id, &[1]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "card_used");
    assert!(body["message"].is_string(), "{body}");

    // A newer card cancels the open one: only one can be confirmed.
    let older = id_of(&card_of(&w, &w.lead, send()).await);
    let newer = id_of(&card_of(&w, &w.lead, send()).await);
    let (_, read) = get_card(&w, &w.lead, &older).await;
    assert_eq!(read["state"], "cancelled");
    let (status, body) = confirm(&w, &w.lead, &older, &[1]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "card_used");

    // Cancelled by the person: the same.
    let res =
        w.h.call(
            Method::POST,
            &format!("{CARDS}/{newer}/cancel"),
            Some(&w.lead),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let (status, body) = confirm(&w, &w.lead, &newer, &[1]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "card_used");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_expired_card_gives_410(pool: PgPool) {
    let w = world(pool).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![("send_plan", json!({ "project_id": w.p1 }))],
    )
    .await;
    w.h.clock.set(w.h.clock.now() + Duration::minutes(31));
    let (status, body) = confirm(&w, &w.lead, &id_of(&card), &[1]).await;
    assert_eq!(status, StatusCode::GONE, "{body}");
    assert_eq!(body["error"], "card_expired");
    assert_eq!(plan_status(&w).await, "draft");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn rate_limits_apply_as_in_the_page(pool: PgPool) {
    let w = world(pool).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![(
            "invite_client",
            json!({ "project_id": w.p1, "display_name": "Riya Rao", "email": "riya@kestrel.com" }),
        )],
    )
    .await;
    let invite = |i: usize| {
        json!({
            "display_name": format!("Client {i}"),
            "email": format!("c{i}@kestrel.com"),
            "role_id": w.h.roles.client_lead,
        })
    };
    let uri = format!("/api/projects/{}/invitations", w.p1);
    for i in 0..30 {
        let res =
            w.h.call(Method::POST, &uri, Some(&w.lead), Some(invite(i)))
                .await;
        assert_eq!(res.status(), StatusCode::CREATED, "invite {i}");
    }
    // The 31st in the hour, from the card: refused as the page is.
    let (status, body) = confirm(&w, &w.lead, &id_of(&card), &[1]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["failed"], "{body}");
    assert_eq!(body["outcomes"][0]["status"], 429);
    assert_eq!(body["outcomes"][0]["code"], "rate_limited");
    let res =
        w.h.call(Method::POST, &uri, Some(&w.lead), Some(invite(31)))
            .await;
    assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
    let riya: i64 = sqlx::query_scalar(
        "select count(*) from app.invitations where identifier = 'riya@kestrel.com'",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(riya, 0);
}

/// The review gets a client date of 6 Dec and the plan is confirmed; the card moves the review
/// past it, then puts Ari on Modelling.
async fn crossing_card(w: &World) -> String {
    w.h.studio.agree(w.review, d(12, 6)).await.unwrap();
    sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let card = card_of(
        w,
        &w.lead,
        vec![
            (
                "move_dates",
                json!({ "project_id": w.p1, "item": { "kind": "milestone", "id": w.review },
                        "dates": { "start": "2026-12-01", "end": "2026-12-08" } }),
            ),
            (
                "assign_people",
                json!({ "project_id": w.p1, "milestone_id": w.modelling, "user_ids": [w.artist_id] }),
            ),
        ],
    )
    .await;
    id_of(&card)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_date_in_the_way_asks_and_answer_continues(pool: PgPool) {
    let w = world(pool).await;
    let id = crossing_card(&w).await;
    let (status, body) = confirm(&w, &w.lead, &id, &[1, 2]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["asked", "waiting"], "{body}");
    let asked = &body["outcomes"][0];
    assert_eq!(
        asked["question"],
        "Layout review's client date is 6 Dec. This would move Layout review's end to 8 Dec."
    );
    assert_eq!(
        asked["choices"],
        json!([
            { "id": "ask_client", "label": "Ask the client", "needs_reason": true },
            { "id": "record_form", "label": "Open the record form", "needs_reason": false }
        ])
    );
    assert_eq!(card_state(&w, &id).await, "asked");
    assert!(assignees(&w, w.modelling).await.is_empty());
    // Waiting for the answer: Confirm again is refused.
    let (status, _) = confirm(&w, &w.lead, &id, &[1, 2]).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // "Ask the client" needs the reason the client reads.
    let (status, body) = answer(
        &w,
        &w.lead,
        &id,
        json!({ "line": 1, "choice": "ask_client" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "invalid_reason");
    let (status, body) = answer(
        &w,
        &w.lead,
        &id,
        json!({ "line": 2, "choice": "ask_client" }),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "not the line that asked: {body}"
    );
    let (status, body) = answer(&w, &w.lead, &id, json!({ "line": 1, "choice": "nope" })).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "invalid_choice");
    assert_eq!(card_state(&w, &id).await, "asked");

    let before = last_audit(&w).await;
    let (status, body) = answer(
        &w,
        &w.lead,
        &id,
        json!({ "line": 1, "choice": "ask_client", "reason": "The lighting needs two more days" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["applied", "applied"], "{body}");
    let rows = audited_since(&w, before).await;
    assert!(rows.len() >= 2, "the request and the assignment: {rows:?}");
    assert!(rows.iter().all(|(_, via)| *via), "{rows:?}");
    let asked: i64 =
        sqlx::query_scalar("select count(*) from app.date_change_requests where milestone_id = $1")
            .bind(w.review.as_uuid())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(asked, 1);
    let review: (chrono::NaiveDate, chrono::NaiveDate) =
        sqlx::query_as("select planned_start, planned_end from app.milestones where id = $1")
            .bind(w.review.as_uuid())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(review, (d(12, 1), d(12, 5)), "asking moves nothing yet");
    assert_eq!(
        assignees(&w, w.modelling).await,
        vec![w.artist_id.as_uuid()]
    );
    assert_eq!(card_state(&w, &id).await, "done");
    let (status, body) = answer(
        &w,
        &w.lead,
        &id,
        json!({ "line": 1, "choice": "ask_client", "reason": "Again" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "card_used");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recording_the_clients_agreement_opens_the_record_form_and_ends_the_run(pool: PgPool) {
    let w = world(pool).await;
    let id = crossing_card(&w).await;
    let (status, body) = confirm(&w, &w.lead, &id, &[1, 2]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = answer(
        &w,
        &w.lead,
        &id,
        json!({ "line": 1, "choice": "record_form" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["open_record_form", "not_applied"], "{body}");
    assert_eq!(body["outcomes"][0]["project_id"], json!(w.p1));
    assert_eq!(body["outcomes"][0]["milestone_id"], json!(w.review));
    assert!(assignees(&w, w.modelling).await.is_empty());
    assert_eq!(card_state(&w, &id).await, "done");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn someone_losing_access_is_asked_first_and_the_answer_continues(pool: PgPool) {
    let w = world(pool).await;
    // Neha's only work on Alpha is Modelling.
    let neha = staff(&w, "Neha Nair", "neha@xperie.nz").await;
    let res =
        w.h.call(
            Method::PUT,
            &format!(
                "/api/projects/{}/milestones/{}/assignees",
                w.p1, w.modelling
            ),
            Some(&w.lead),
            Some(json!({ "user_ids": [neha] })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let card = card_of(
        &w,
        &w.lead,
        vec![(
            "assign_people",
            json!({ "project_id": w.p1, "milestone_id": w.modelling, "user_ids": [w.artist_id] }),
        )],
    )
    .await;
    let id = id_of(&card);
    let (status, body) = confirm(&w, &w.lead, &id, &[1]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["asked"], "{body}");
    assert_eq!(
        body["outcomes"][0]["question"],
        "This was the last work Neha Nair had on this project, so their access to it ends when you save."
    );
    assert_eq!(
        body["outcomes"][0]["choices"],
        json!([{ "id": "end_access", "label": "Confirm and end access", "needs_reason": false }])
    );
    assert_eq!(assignees(&w, w.modelling).await, vec![neha.as_uuid()]);
    let (status, body) = answer(
        &w,
        &w.lead,
        &id,
        json!({ "line": 1, "choice": "end_access" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["applied"], "{body}");
    assert_eq!(
        assignees(&w, w.modelling).await,
        vec![w.artist_id.as_uuid()]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn line_2_uses_line_1s_new_milestone(pool: PgPool) {
    let w = world(pool).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![
            (
                "add_milestone",
                json!({ "project_id": w.p1, "name": "Compositing", "kind": "internal",
                        "planned_start": "2026-12-08", "planned_end": "2026-12-10" }),
            ),
            (
                "assign_people",
                json!({ "project_id": w.p1, "milestone_id": "$1.milestone_id",
                        "user_ids": [w.artist_id] }),
            ),
            // Not prepared: never sent, and it stops nothing.
            (
                "set_milestone_dates",
                json!({ "project_id": w.p1, "milestone_id": w.review, "planned_start": "soon" }),
            ),
            // Not ticked.
            ("send_plan", json!({ "project_id": w.p1 })),
        ],
    )
    .await;
    let before = last_audit(&w).await;
    let (status, body) = confirm(&w, &w.lead, &id_of(&card), &[1, 2, 3]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let rows = audited_since(&w, before).await;
    let actions: Vec<&str> = rows.iter().map(|(a, _)| a.as_str()).collect();
    assert_eq!(
        actions,
        ["milestone.created", "milestone.assigned"],
        "{rows:?}"
    );
    assert!(rows.iter().all(|(_, via)| *via), "{rows:?}");
    assert_eq!(
        kinds(&body),
        ["applied", "applied", "not_applied", "not_applied"],
        "{body}"
    );
    assert_eq!(body["outcomes"][2]["reason"], NOT_PREPARED);
    // Line 2 acted on the milestone line 1 made.
    let compositing: Uuid = sqlx::query_scalar(
        "select id from app.milestones where project_id = $1 and name = 'Compositing'",
    )
    .bind(w.p1.as_uuid())
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        assignees(&w, compositing).await,
        vec![w.artist_id.as_uuid()]
    );
    assert_eq!(plan_status(&w).await, "draft", "line 4 was not ticked");
}

/// A card as the helper stored it before "draft only": line 1 creates a project, line 2 names
/// that project as `"$1.project_id"`. `expires_in` minutes from now (negative: already past).
async fn old_create_project_card(w: &World, expires_in: i64) -> String {
    let id = Uuid::now_v7();
    let now = w.h.clock.now();
    let lines = json!([
        { "n": 1, "tool": "create_project",
          "args": { "company_name": "Kestrel", "name": "Gamma", "delivery_date": "2026-12-15" },
          "text": "Create the project Gamma for Kestrel, delivering Tue 15 Dec. Assumed: 3 \
                   feedback rounds",
          "warning": null, "prepared": true },
        { "n": 2, "tool": "invite_client",
          "args": { "project_id": "$1.project_id", "display_name": "Dev Das",
                    "email": "dev@kestrel.com", "role_id": w.h.roles.client_lead },
          "text": "Invite Dev Das (dev@kestrel.com) to Gamma as Client lead",
          "warning": "Emails Dev Das", "prepared": true }
    ]);
    // Typed, so a drift from what the code reads fails here and not in production.
    let lines: Vec<domain::assistant::card::CardLine> = serde_json::from_value(lines).unwrap();
    let lines = serde_json::to_value(lines).unwrap();
    db::tx::with_user(&w.h.db.app, w.lead_id, async |c| {
        db::assistant::insert_card(
            c,
            w.h.studio.id,
            w.lead_id,
            id,
            &lines,
            now - Duration::minutes(30) + Duration::minutes(expires_in),
            now + Duration::minutes(expires_in),
        )
        .await
    })
    .await
    .unwrap();
    id.to_string()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_card_stored_before_draft_only_still_shows_and_applies(pool: PgPool) {
    let w = world(pool).await;
    let id = old_create_project_card(&w, 30).await;

    // It still shows, both lines, as stored.
    let (status, read) = get_card(&w, &w.lead, &id).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["state"], "open", "{read}");
    let shown: Vec<&str> = read["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        shown,
        [
            "Create the project Gamma for Kestrel, delivering Tue 15 Dec. Assumed: 3 feedback \
             rounds",
            "Invite Dev Das (dev@kestrel.com) to Gamma as Client lead"
        ]
    );

    // Confirm replays both through the routes, as the person.
    let before = last_audit(&w).await;
    let (status, body) = confirm(&w, &w.lead, &id, &[1, 2]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["applied", "applied"], "{body}");
    let gamma: Vec<Uuid> = sqlx::query_scalar("select id from app.projects where name = 'Gamma'")
        .fetch_all(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(gamma.len(), 1);
    // Line 2 acted on the project line 1 made.
    let invited: Option<Uuid> = sqlx::query_scalar(
        "select project_id from app.invitations where identifier = 'dev@kestrel.com'",
    )
    .fetch_optional(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(invited, Some(gamma[0]));
    // Audited, in order, every entry marked "via the helper".
    let rows = audited_since(&w, before).await;
    let actions: Vec<&str> = rows.iter().map(|(a, _)| a.as_str()).collect();
    let at = |a: &str| {
        actions
            .iter()
            .position(|x| x.starts_with(a))
            .unwrap_or_else(|| panic!("no {a} in {actions:?}"))
    };
    assert!(at("project.created") < at("invitation."), "{actions:?}");
    assert!(rows.iter().all(|(_, via)| *via), "{rows:?}");
    assert_eq!(card_state(&w, &id).await, "done");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_card_stored_before_draft_only_expires_cleanly(pool: PgPool) {
    let w = world(pool).await;
    // Its 30 minutes ran out a minute ago.
    let id = old_create_project_card(&w, -1).await;
    let before = last_audit(&w).await;
    let projects: i64 = sqlx::query_scalar("select count(*) from app.projects")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();

    let (status, read) = get_card(&w, &w.lead, &id).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["state"], "expired", "{read}");
    assert_eq!(read["lines"].as_array().unwrap().len(), 2, "{read}");

    let (status, body) = confirm(&w, &w.lead, &id, &[1, 2]).await;
    assert_eq!(status, StatusCode::GONE, "{body}");
    assert_eq!(body["error"], "card_expired");
    // Nothing was written.
    let after: i64 = sqlx::query_scalar("select count(*) from app.projects")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(after, projects);
    let gamma: i64 = sqlx::query_scalar("select count(*) from app.projects where name = 'Gamma'")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(gamma, 0);
    assert!(audited_since(&w, before).await.is_empty());
}

/// The stored outcomes of a card, by `outcome` (`null` for a line with none).
async fn stored_kinds(w: &World, card: &str) -> Vec<Option<String>> {
    let outcomes: Option<Value> =
        sqlx::query_scalar("select outcomes from app.assistant_cards where id = $1")
            .bind(card.parse::<Uuid>().unwrap())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    outcomes
        .map(|o| {
            o.as_array()
                .unwrap()
                .iter()
                .map(|x| x["outcome"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Past the card's 30 minutes and any run that could still be going.
fn long_after(w: &World) {
    w.h.clock.set(w.h.clock.now() + Duration::hours(3));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_run_whose_last_write_fails_keeps_what_it_did(pool: PgPool) {
    let w = world(pool).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![(
            "add_milestone",
            json!({ "project_id": w.p1, "name": "Compositing", "kind": "internal",
                    "planned_start": "2026-12-08", "planned_end": "2026-12-10" }),
        )],
    )
    .await;
    let id = id_of(&card);
    // The database refuses the card's last write (a pool or statement timeout on a small server).
    sqlx::raw_sql(
        "create function app.test_refuse_done() returns trigger language plpgsql as $$ \
         begin if new.state = 'done' then raise exception 'injected'; end if; return new; end $$; \
         create trigger test_refuse_done before update on app.assistant_cards \
         for each row execute function app.test_refuse_done();",
    )
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let (status, body) = confirm(&w, &w.lead, &id, &[1]).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{body}");
    assert_eq!(body["error"], "apply_interrupted");
    assert_eq!(kinds(&body), ["applied"], "{body}");
    let message = body["message"].as_str().unwrap();
    assert!(!message.contains("nothing was changed"), "{message}");
    assert!(message.contains("line 1"), "{message}");
    // What it did is kept, line by line.
    assert_eq!(card_state(&w, &id).await, "applying");
    assert_eq!(stored_kinds(&w, &id).await, [Some("applied".to_string())]);
    assert_eq!(new_milestones(&w).await, 1);

    // Once no run can still be going, the card reads as interrupted, with what was kept; it can
    // be neither confirmed nor cancelled again.
    long_after(&w);
    let (_, read) = get_card(&w, &w.lead, &id).await;
    assert_eq!(read["state"], "interrupted", "{read}");
    assert_eq!(kinds(&read), ["applied"]);
    let (status, _) = confirm(&w, &w.lead, &id, &[1]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let res =
        w.h.call(
            Method::POST,
            &format!("{CARDS}/{id}/cancel"),
            Some(&w.lead),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_interrupted_run_keeps_what_each_line_did(pool: PgPool) {
    let w = world(pool).await;
    // A second project for line 2, so holding it leaves line 1 free to run.
    let nimbus = w.h.studio.client_company("Nimbus").await.unwrap();
    let p2 = w.h.studio.project(nimbus, "NIM-1", "Beta").await.unwrap();
    let card = card_of(
        &w,
        &w.lead,
        vec![
            (
                "add_milestone",
                json!({ "project_id": w.p1, "name": "Compositing", "kind": "internal",
                    "planned_start": "2026-12-08", "planned_end": "2026-12-10" }),
            ),
            (
                "add_milestone",
                json!({ "project_id": p2, "name": "Compositing", "kind": "internal",
                        "planned_start": "2026-12-08", "planned_end": "2026-12-10" }),
            ),
        ],
    )
    .await;
    let id = id_of(&card);
    // Line 2 waits on Beta, held elsewhere; the Confirm's caller goes away meanwhile (as a
    // restart would end the run).
    let mut hold = w.h.db.admin.begin().await.unwrap();
    sqlx::query("select 1 from app.projects where id = $1 for update")
        .bind(p2.as_uuid())
        .execute(&mut *hold)
        .await
        .unwrap();
    let gone = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        confirm(&w, &w.lead, &id, &[1, 2]),
    )
    .await;
    assert!(gone.is_err(), "line 2 is still waiting");
    // Line 1's outcome is already kept; line 2 has none.
    let mut kept = Vec::new();
    for _ in 0..50 {
        kept = stored_kinds(&w, &id).await;
        if kept.first().is_some_and(Option::is_some) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(kept, [Some("applied".to_string()), None]);
    assert_eq!(card_state(&w, &id).await, "applying");
    long_after(&w);
    let (_, read) = get_card(&w, &w.lead, &id).await;
    assert_eq!(read["state"], "interrupted", "{read}");
    assert_eq!(kinds(&read), ["applied", "unknown"], "{read}");
    assert_eq!(read["outcomes"][1]["reason"], "Unknown — check the page.");

    // Let the run end, so the test leaves nothing running.
    hold.rollback().await.unwrap();
    for _ in 0..100 {
        if card_state(&w, &id).await != "applying" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// Confirm, answer and cancel of `card` as `session`: each answer's status.
async fn all_three(w: &World, session: &str, card: &str) -> Vec<StatusCode> {
    let mut out = Vec::new();
    for (path, body) in [
        ("confirm", Some(json!({ "lines": [1] }))),
        ("answer", Some(json!({ "line": 1, "choice": "end_access" }))),
        ("cancel", None),
    ] {
        let res =
            w.h.call(
                Method::POST,
                &format!("{CARDS}/{card}/{path}"),
                Some(session),
                body,
            )
            .await;
        out.push(res.status());
    }
    out
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_preview_or_a_freelancer_runs_nothing(pool: PgPool) {
    let w = world(pool).await;
    with_delivery(&w).await;
    let send = json!([{ "n": 1, "tool": "send_plan", "args": { "project_id": w.p1 },
                        "text": "Send Alpha's plan to the client", "prepared": true }]);
    // An Admin previewing Ari, on Ari's card.
    let card = stored_card(&w, w.artist_id, send.clone()).await;
    let asha = w.h.admin_user().await;
    let asha_s = w.h.session_for(asha).await;
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.artist_id),
            Some(&asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "the preview starts");
    let preview = cookie_value(&set_cookies(&res), "xp_session").unwrap();
    assert_eq!(
        all_three(&w, &preview, &card).await,
        [StatusCode::FORBIDDEN; 3]
    );
    assert_eq!(card_state(&w, &card).await, "open");
    // A freelancer, on their own card: the uniform 404.
    let fay =
        w.h.studio
            .freelancer(
                "Fay Freelance",
                "fay@example.com",
                w.h.roles.lead,
                d(12, 31),
            )
            .await
            .unwrap();
    let fay_s = w.h.session_for(fay).await;
    let card = stored_card(&w, fay, send).await;
    assert_eq!(
        all_three(&w, &fay_s, &card).await,
        [StatusCode::NOT_FOUND; 3]
    );
    assert_eq!(card_state(&w, &card).await, "open");
    assert_eq!(plan_status(&w).await, "draft");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unanswered_question_expires_with_the_card(pool: PgPool) {
    let w = world(pool).await;
    let id = crossing_card(&w).await;
    let (status, body) = confirm(&w, &w.lead, &id, &[1, 2]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["asked", "waiting"], "{body}");
    w.h.clock.set(w.h.clock.now() + Duration::minutes(31));
    let (_, read) = get_card(&w, &w.lead, &id).await;
    assert_eq!(read["state"], "expired", "{read}");
    let (status, body) = answer(
        &w,
        &w.lead,
        &id,
        json!({ "line": 1, "choice": "ask_client", "reason": "Two more days" }),
    )
    .await;
    assert_eq!(status, StatusCode::GONE, "{body}");
    assert!(assignees(&w, w.modelling).await.is_empty());
}

/// The studio's switch, set straight in the table.
async fn switch(w: &World, on: bool) {
    sqlx::query("update app.assistant_settings set enabled = $2 where studio_id = $1")
        .bind(w.h.studio.id.as_uuid())
        .bind(on)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
}

const OFF: &str = "The helper is switched off. An admin can turn it on in Settings, AI helper.";

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn confirm_after_switch_off_is_refused(pool: PgPool) {
    let w = world(pool).await;
    with_delivery(&w).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![("send_plan", json!({ "project_id": w.p1 }))],
    )
    .await;
    let id = id_of(&card);
    switch(&w, false).await;
    let (status, body) = confirm(&w, &w.lead, &id, &[1]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "assistant_off");
    assert_eq!(body["message"], OFF);
    assert_eq!(plan_status(&w).await, "draft");
    assert_eq!(card_state(&w, &id).await, "open");
    // Reading and cancelling still work.
    let (status, read) = get_card(&w, &w.lead, &id).await;
    assert_eq!(status, StatusCode::OK, "{read}");
    assert_eq!(read["state"], "open");
    let res =
        w.h.call(
            Method::POST,
            &format!("{CARDS}/{id}/cancel"),
            Some(&w.lead),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn answer_after_switch_off_is_refused(pool: PgPool) {
    let w = world(pool).await;
    let id = crossing_card(&w).await;
    let (status, body) = confirm(&w, &w.lead, &id, &[1, 2]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(kinds(&body), ["asked", "waiting"], "{body}");
    switch(&w, false).await;
    let (status, body) = answer(
        &w,
        &w.lead,
        &id,
        json!({ "line": 1, "choice": "ask_client", "reason": "Two more days" }),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"], "assistant_off");
    assert_eq!(body["message"], OFF);
    assert_eq!(card_state(&w, &id).await, "asked");
    assert!(assignees(&w, w.modelling).await.is_empty());
    // Switched back on, the answer goes through.
    switch(&w, true).await;
    let (status, body) = answer(
        &w,
        &w.lead,
        &id,
        json!({ "line": 1, "choice": "ask_client", "reason": "Two more days" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_double_confirm_at_once_runs_the_lines_once(pool: PgPool) {
    let w = world(pool).await;
    with_delivery(&w).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![("send_plan", json!({ "project_id": w.p1 }))],
    )
    .await;
    let id = id_of(&card);
    let before = last_audit(&w).await;
    let (a, b) = tokio::join!(
        confirm(&w, &w.lead, &id, &[1]),
        confirm(&w, &w.lead, &id, &[1])
    );
    let mut statuses = [a.0, b.0];
    statuses.sort();
    assert_eq!(
        statuses,
        [StatusCode::OK, StatusCode::CONFLICT],
        "{} / {}",
        a.1,
        b.1
    );
    let used = if a.0 == StatusCode::CONFLICT {
        &a.1
    } else {
        &b.1
    };
    assert_eq!(used["error"], "card_used");
    let sent: Vec<String> = audited_since(&w, before)
        .await
        .into_iter()
        .map(|(a, _)| a)
        .filter(|a| a == "plan.sent")
        .collect();
    assert_eq!(sent.len(), 1, "the line ran once");
    assert_eq!(plan_status(&w).await, "sent");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_audit_page_says_which_rows_came_via_the_helper(pool: PgPool) {
    let w = world(pool).await;
    with_delivery(&w).await;
    let card = card_of(
        &w,
        &w.lead,
        vec![("send_plan", json!({ "project_id": w.p1 }))],
    )
    .await;
    let (status, body) = confirm(&w, &w.lead, &id_of(&card), &[1]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // A click in the page.
    let res =
        w.h.call(
            Method::PUT,
            &format!(
                "/api/projects/{}/milestones/{}/assignees",
                w.p1, w.modelling
            ),
            Some(&w.lead),
            Some(json!({ "user_ids": [w.artist_id] })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let admin = w.h.admin_user().await;
    let admin_s = w.h.session_for(admin).await;
    let res =
        w.h.call(Method::GET, "/api/admin/audit", Some(&admin_s), None)
            .await;
    assert_eq!(res.status(), StatusCode::OK);
    let page = body_json(res).await;
    let via = |action: &str| -> Value {
        page["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["action"] == action)
            .unwrap_or_else(|| panic!("no {action}: {page}"))["via_assistant"]
            .clone()
    };
    assert_eq!(via("plan.sent"), json!(true));
    assert_eq!(via("milestone.assigned"), json!(false));
}
