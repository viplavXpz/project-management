//! CRM feedback, 14 Dec: edit and delete your own history entries ("like Slack"). The latest
//! outcome can be changed or deleted, which puts the lead back as it was before it.

use axum::http::{Method, StatusCode};
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::people::{person_of, send, setup};
use crate::common::*;

async fn page(h: &Harness, who: UserId, p: SalesPersonId) -> Vec<Value> {
    let (st, b) = send(
        h,
        who,
        Method::GET,
        &format!("/api/sales/people/{p}/timeline"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b["items"].as_array().unwrap().clone()
}

async fn note(h: &Harness, who: UserId, p: SalesPersonId, text: &str) -> String {
    let (st, b) = send(
        h,
        who,
        Method::POST,
        &format!("/api/sales/people/{p}/notes"),
        Some(json!({ "text": text })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    b["id"].as_str().unwrap().to_string()
}

async fn edit(h: &Harness, who: UserId, id: &str, body: Value) -> (StatusCode, Value) {
    send(
        h,
        who,
        Method::PATCH,
        &format!("/api/sales/timeline/{id}"),
        Some(body),
    )
    .await
}

async fn delete(h: &Harness, who: UserId, id: &str) -> (StatusCode, Value) {
    send(
        h,
        who,
        Method::DELETE,
        &format!("/api/sales/timeline/{id}"),
        None,
    )
    .await
}

async fn wrap(h: &Harness, who: UserId, p: SalesPersonId, body: Value) -> Value {
    let (st, b) = send(
        h,
        who,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        Some(body),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b
}

/// (status, tries, follow_up_on, calls)
async fn lead(h: &Harness, p: SalesPersonId) -> (String, i32, Option<String>, i64) {
    sqlx::query_as(
        "select p.status, p.tries, p.follow_up_on::text, \
           (select count(*) from app.sales_calls where person_id = p.id) \
         from app.sales_people p where p.id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

async fn anita(h: &Harness, w: &db::sales::testing::SalesWorld) -> SalesPersonId {
    person_of(
        h,
        w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "UNKNOWN",
        "+919876501234",
    )
    .await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn you_can_edit_and_delete_your_own_note(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    let id = note(&h, w.rep_a, p, "Called, busy").await;
    let (st, b) = edit(&h, w.rep_a, &id, json!({ "text": "Called, in a meeting" })).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    let items = page(&h, w.rep_a, p).await;
    assert_eq!(items[0]["summary"], "Called, in a meeting");
    assert_eq!(items[0]["edited"], true);
    assert_eq!(items[0]["mine"], true);
    let (st, _) = delete(&h, w.rep_a, &id).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    assert!(
        page(&h, w.rep_a, p)
            .await
            .iter()
            .all(|i| i["id"] != json!(id))
    );
}

/// The audit entries a delete leaves: (action, actor, target lead, data).
async fn traces(h: &Harness) -> Vec<(String, Option<uuid::Uuid>, Option<uuid::Uuid>, Value)> {
    sqlx::query_as(
        "select action, actor_user_id, target_id, data from app.audit_events \
         where action in ('sales.note_deleted', 'sales.outcome_deleted') order by id",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_deleted_note_and_a_deleted_outcome_leave_their_words_in_the_audit_log(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    let id = note(&h, w.rep_a, p, "Wants a quote").await;
    // A refused delete leaves nothing.
    delete(&h, w.lead, &id).await;
    assert!(traces(&h).await.is_empty());
    let (st, b) = delete(&h, w.rep_a, &id).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");

    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false, "remark": "No pickup" }),
    )
    .await;
    let outcome = page(&h, w.rep_a, p).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let call: uuid::Uuid =
        sqlx::query_scalar("select id from app.sales_calls where person_id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let (st, b) = delete(&h, w.rep_a, &outcome).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");

    let rows = traces(&h).await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    for (_, actor, target, _) in &rows {
        assert_eq!(*actor, Some(w.rep_a.as_uuid()));
        assert_eq!(*target, Some(p.as_uuid()));
    }
    let (action, _, _, data) = &rows[0];
    assert_eq!(action, "sales.note_deleted");
    assert_eq!(data["entry_id"], json!(id));
    assert_eq!(data["kind"], "note");
    assert_eq!(data["text"], "Wants a quote");
    assert_eq!(data["call_id"], Value::Null);
    assert!(data["at"].is_string(), "{data}");
    let (action, _, _, data) = &rows[1];
    assert_eq!(action, "sales.outcome_deleted");
    assert_eq!(data["entry_id"], json!(outcome));
    assert_eq!(data["kind"], "call");
    assert_eq!(data["text"], "No pickup");
    assert_eq!(data["status"], "NR");
    assert_eq!(data["call_id"], json!(call));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn someone_elses_note_is_403_for_everyone_even_the_sales_lead(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    let id = note(&h, w.rep_a, p, "Mine").await;
    let (st, b) = edit(&h, w.lead, &id, json!({ "text": "Theirs" })).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
    assert_eq!(b["error"], "not_your_entry");
    let (st, _) = delete(&h, w.lead, &id).await;
    assert_eq!(st, StatusCode::FORBIDDEN);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_next_action_entry_cannot_be_edited(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::PATCH,
        &format!("/api/sales/people/{p}"),
        Some(json!({ "updated_at": d["updated_at"], "follow_up_on": "2030-01-10", "follow_up_action": "email" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let id = page(&h, w.rep_a, p).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, b) = edit(&h, w.rep_a, &id, json!({ "text": "x" })).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(b["error"], "cannot_edit");
    let (st, _) = delete(&h, w.rep_a, &id).await;
    assert_eq!(st, StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_edited_note_keeps_its_earlier_text_in_data_not_on_the_page(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    let id = note(&h, w.rep_a, p, "First words").await;
    edit(&h, w.rep_a, &id, json!({ "text": "Second words" })).await;
    let data: Value = sqlx::query_scalar("select data from app.sales_timeline where id = $1::uuid")
        .bind(&id)
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(data["edits"][0]["text"], "First words");
    assert!(page(&h, w.rep_a, p).await[0]["data"].get("edits").is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deleting_your_latest_phone_outcome_puts_the_lead_back_and_removes_the_call(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    assert_eq!(lead(&h, p).await, ("NR".into(), 1, None, 1));
    let items = page(&h, w.rep_a, p).await;
    assert_eq!(items[0]["can_undo"], true);
    let id = items[0]["id"].as_str().unwrap().to_string();
    let (st, b) = delete(&h, w.rep_a, &id).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    assert_eq!(lead(&h, p).await, ("UNKNOWN".into(), 0, None, 0));
    // A fresh lead again: back in Today's fresh section (review finding 1).
    let (_, today) = send(&h, w.rep_a, Method::GET, "/api/sales/today", None).await;
    let fresh = today["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "fresh")
        .expect("a fresh section");
    assert!(
        fresh["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|i| i["person_id"] == json!(p)),
        "{today}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn changing_the_latest_outcome_rewrites_it_in_place(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false, "remark": "No pickup" }),
    )
    .await;
    let before = page(&h, w.rep_a, p).await[0].clone();
    let id = before["id"].as_str().unwrap().to_string();
    let (st, b) = edit(
        &h,
        w.rep_a,
        &id,
        json!({ "connected": true, "status": { "code": "CB", "follow_up_on": "2030-01-10" } }),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    let after = page(&h, w.rep_a, p).await[0].clone();
    assert_eq!(after["id"], before["id"]);
    assert_eq!(after["at"], before["at"]);
    assert_eq!(after["edited"], true);
    assert_eq!(after["data"]["connected"], true);
    let (status, _, follow, calls) = lead(&h, p).await;
    assert_eq!(
        (status.as_str(), follow.as_deref(), calls),
        ("CB", Some("2030-01-10"), 1)
    );
    let result: String =
        sqlx::query_scalar("select result from app.sales_calls where person_id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(result, "answered");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_browser_call_outcome_can_be_changed_but_not_deleted(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    let call: uuid::Uuid = sqlx::query_scalar(
        "insert into app.sales_calls (studio_id, person_id, rep_id, direction, source, number_e164, started_at) \
         select studio_id, id, $2, 'out', 'browser', '+919876501234', now() from app.sales_people where id = $1 \
         returning id",
    )
    .bind(p.as_uuid())
    .bind(w.rep_a.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "browser", "call_id": call, "connected": false }),
    )
    .await;
    let id = page(&h, w.rep_a, p).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, b) = delete(&h, w.rep_a, &id).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(b["error"], "real_call");
    let (st, b) = edit(
        &h,
        w.rep_a,
        &id,
        json!({ "connected": true, "status": { "code": "DC" } }),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_is_refused_after_a_later_change_by_someone_else(pool: PgPool) {
    // Review focus 1.
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    let id = page(&h, w.rep_a, p).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, b) = send(
        &h,
        w.lead,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        Some(json!({ "code": "NC" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let items = page(&h, w.rep_a, p).await;
    let outcome = items.iter().find(|i| i["id"] == json!(id)).unwrap();
    assert_eq!(outcome["can_undo"], false);
    let (st, b) = delete(&h, w.rep_a, &id).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(b["error"], "cannot_edit");
    let (st, _) = edit(&h, w.rep_a, &id, json!({ "text": "Left a voicemail" })).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_outcome_saved_before_this_release_lets_you_edit_its_note_only(pool: PgPool) {
    // Review focus 2: no snapshot.
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    sqlx::query("update app.sales_timeline set data = data - 'before' where person_id = $1")
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let items = page(&h, w.rep_a, p).await;
    assert_eq!(items[0]["can_undo"], false);
    let id = items[0]["id"].as_str().unwrap().to_string();
    assert_eq!(delete(&h, w.rep_a, &id).await.0, StatusCode::CONFLICT);
    assert_eq!(
        edit(&h, w.rep_a, &id, json!({ "text": "Voicemail" }))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_handed_on_outcome_cannot_be_undone(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    sqlx::query(
        "update app.sales_timeline set data = data || '{\"handed_on\": true}' where person_id = $1",
    )
    .bind(p.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let items = page(&h, w.rep_a, p).await;
    assert_eq!(items[0]["can_undo"], false);
    let id = items[0]["id"].as_str().unwrap().to_string();
    assert_eq!(delete(&h, w.rep_a, &id).await.0, StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_older_outcomes_note_edit_keeps_its_attempt(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false, "client_key": uuid::Uuid::now_v7() }),
    )
    .await;
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false, "client_key": uuid::Uuid::now_v7() }),
    )
    .await;
    let items = page(&h, w.rep_a, p).await;
    let older = items
        .iter()
        .filter(|i| i["kind"] == "call")
        .nth(1)
        .unwrap()
        .clone();
    assert_eq!(older["can_undo"], false);
    let id = older["id"].as_str().unwrap().to_string();
    let (st, _) = edit(&h, w.rep_a, &id, json!({ "text": "Rang twice" })).await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    let again = page(&h, w.rep_a, p).await;
    let edited = again.iter().find(|i| i["id"] == json!(id)).unwrap();
    let summary = edited["summary"].as_str().unwrap();
    assert!(summary.contains("attempt 1."), "{summary}");
    assert!(summary.ends_with("Rang twice"), "{summary}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_change_to_no_answer_follows_the_wrap_up_rule(pool: PgPool) {
    // Review finding 2: Answered + DC changed to No answer is NR on a fresh lead, not DC again.
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": true, "status": { "code": "DC" } }),
    )
    .await;
    let id = page(&h, w.rep_a, p).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, b) = edit(&h, w.rep_a, &id, json!({ "connected": false })).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    let (status, tries, _, _) = lead(&h, p).await;
    assert_eq!((status.as_str(), tries), ("NR", 1));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_changed_close_no_longer_counts_as_lost(pool: PgPool) {
    // Review finding 3: Numbers read data.lost_reason.
    let (h, w) = setup(pool).await;
    let p = anita(&h, &w).await;
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": true, "status": { "code": "NI", "lost_reason": "Budget" } }),
    )
    .await;
    let id = page(&h, w.rep_a, p).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, b) = edit(
        &h,
        w.rep_a,
        &id,
        json!({ "status": { "code": "CB", "follow_up_on": "2030-01-10" } }),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    let data: Value = sqlx::query_scalar("select data from app.sales_timeline where id = $1::uuid")
        .bind(&id)
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert!(data["lost_reason"].is_null(), "{data}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_miss_changed_to_call_back_on_a_qualified_lead_keeps_its_status(pool: PgPool) {
    // Round 4, 1.2: a miss never changes a qualified lead's status, through Change outcome too.
    let (h, w) = setup(pool).await;
    let p = person_of(
        &h,
        &w,
        w.rep_a,
        "Test Co",
        "Qualified Lead",
        "DC",
        "+919876501234",
    )
    .await;
    wrap(
        &h,
        w.rep_a,
        p,
        json!({ "source": "phone", "connected": false }),
    )
    .await;
    let id = page(&h, w.rep_a, p).await[0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, b) = edit(
        &h,
        w.rep_a,
        &id,
        json!({ "status": { "code": "CB", "follow_up_on": "2030-01-10" } }),
    )
    .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    assert_eq!(
        lead(&h, p).await,
        ("DC".to_string(), 0, Some("2030-01-10".to_string()), 1)
    );
}

/// (status, lane, tries, next try set, parked, follow-up date)
async fn closed_state(
    h: &Harness,
    p: SalesPersonId,
) -> (String, String, i32, bool, bool, Option<String>) {
    sqlx::query_as(
        "select status, lane, tries, next_try_at is not null, parked_at is not null, \
           follow_up_on::text from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

/// Round 5, 1.2 (data #2): Undo and Change outcome put the lead back at the lane its status has
/// now, not the snapshot's. A lead saved at Not contactable while it was open (before 0144) comes
/// back closed, with no retry, no park and no next action; and with no tries (round 6, 1.3).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undo_and_change_put_an_old_open_not_contactable_back_closed(pool: PgPool) {
    let (h, w) = setup(pool).await;
    // As the release before left it: NC in the working lane, with a retry and a next action.
    let old_nc = "update app.sales_people set lane = 'working', tries = 2, \
                  next_try_at = '2026-12-03 10:30+05:30', last_try_at = '2026-12-01 10:30+05:30', \
                  follow_up_on = '2026-12-04', follow_up_action = 'call' where id = $1";
    let undone = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "NC",
        "+919876501234",
    )
    .await;
    let changed = person_of(
        &h,
        &w,
        w.rep_a,
        "Lumen",
        "Rohan Shah",
        "NC",
        "+919876501235",
    )
    .await;
    for p in [undone, changed] {
        sqlx::query(old_nc)
            .bind(p.as_uuid())
            .execute(&h.db.admin)
            .await
            .unwrap();
        // The rep reaches them: Find other KDM, saved with the old NC in its snapshot.
        wrap(
            &h,
            w.rep_a,
            p,
            json!({ "source": "phone", "connected": true, "status": { "code": "FOK" } }),
        )
        .await;
    }
    let latest = |p: SalesPersonId| {
        let h = &h;
        async move {
            page(h, w.rep_a, p).await[0]["id"]
                .as_str()
                .unwrap()
                .to_string()
        }
    };
    let id = latest(undone).await;
    let (st, b) = delete(&h, w.rep_a, &id).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    assert_eq!(
        closed_state(&h, undone).await,
        ("NC".into(), "closed".into(), 0, false, false, None),
        "back at NC, closed, with no tries (round 6, 1.3)"
    );
    // Changed into a miss: the lead is put back as it was, so at NC, closed, and the miss on a
    // closed lead counts no try and plans no retry.
    let id = latest(changed).await;
    let (st, b) = edit(&h, w.rep_a, &id, json!({ "connected": false })).await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    assert_eq!(
        closed_state(&h, changed).await,
        ("NC".into(), "closed".into(), 0, false, false, None),
        "back at NC, closed, no try"
    );
}

/// Round 6, 1.1 (sdr #4): a miss on Not contactable changed to "Call back on…" judges the try on
/// the lead before the call (closed): nobody reached it, so it reopens at No response with the day
/// and try 1, as a fresh miss with that choice does; on Not interested it reopens as a Call back
/// with no try.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_miss_on_a_closed_lead_changed_to_call_back_is_judged_on_the_closed_lead(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let nc = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "NC",
        "+919876501234",
    )
    .await;
    let ni = person_of(
        &h,
        &w,
        w.rep_a,
        "Lumen",
        "Rohan Shah",
        "NI",
        "+919876501235",
    )
    .await;
    for p in [nc, ni] {
        wrap(
            &h,
            w.rep_a,
            p,
            json!({ "source": "phone", "connected": false }),
        )
        .await;
        let id = page(&h, w.rep_a, p).await[0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let (st, b) = edit(
            &h,
            w.rep_a,
            &id,
            json!({ "status": { "code": "CB", "follow_up_on": "2030-01-10" } }),
        )
        .await;
        assert_eq!(st, StatusCode::NO_CONTENT, "{b}");
    }
    assert_eq!(
        closed_state(&h, nc).await,
        (
            "NR".into(),
            "working".into(),
            1,
            false,
            false,
            Some("2030-01-10".into())
        ),
        "never reached: No response with the day, try 1"
    );
    assert_eq!(
        closed_state(&h, ni).await,
        (
            "CB".into(),
            "working".into(),
            0,
            false,
            false,
            Some("2030-01-10".into())
        ),
        "reached once: a call-back, no try"
    );
}
