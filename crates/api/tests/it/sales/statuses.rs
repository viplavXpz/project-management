//! The sales redesign, Part 2: statuses. The key (`code`) never changes; the shown code and the
//! name are edited; any status but the six the tool sets itself can be removed, its people moved.

use axum::http::{Method, StatusCode};
use domain::clock::Clock;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::people::{person_of, send, setup};
use crate::common::*;

async fn list(h: &Harness, who: UserId) -> Vec<Value> {
    let (st, b) = send(h, who, Method::GET, "/api/sales/statuses", None).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    b["statuses"].as_array().unwrap().clone()
}

fn find<'a>(l: &'a [Value], key: &str) -> Option<&'a Value> {
    l.iter().find(|s| s["code"] == key)
}

async fn create(h: &Harness, who: UserId, body: Value) -> (StatusCode, Value) {
    send(
        h,
        who,
        Method::POST,
        "/api/sales/settings/statuses",
        Some(body),
    )
    .await
}

async fn patch(h: &Harness, who: UserId, key: &str, body: Value) -> (StatusCode, Value) {
    send(
        h,
        who,
        Method::PATCH,
        &format!("/api/sales/settings/statuses/{key}"),
        Some(body),
    )
    .await
}

async fn remove(h: &Harness, who: UserId, key: &str, body: Option<Value>) -> (StatusCode, Value) {
    send(
        h,
        who,
        Method::DELETE,
        &format!("/api/sales/settings/statuses/{key}"),
        body,
    )
    .await
}

/// The year's Numbers totals and the board, as the sales lead sees them.
async fn numbers_and_board(h: &Harness, lead: UserId) -> (Value, Value) {
    let (st, b) = send(
        h,
        lead,
        Method::GET,
        "/api/sales/numbers?by=rep&from=2026-01-01&to=2026-12-31",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (st, board) = send(h, lead, Method::GET, "/api/sales/board", None).await;
    assert_eq!(st, StatusCode::OK, "{board}");
    (b["totals"].clone(), board)
}

async fn status_of(h: &Harness, p: SalesPersonId) -> String {
    sqlx::query_scalar("select status from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_list_gives_key_shown_code_name_and_what_may_be_done(pool: PgPool) {
    let (h, w) = setup(pool).await;
    person_of(&h, &w, w.rep_a, "A", "Asha", "CB", "+919876500001").await;
    person_of(&h, &w, w.rep_b, "B", "Bala", "CB", "+919876500002").await;
    let l = list(&h, w.lead).await;
    assert_eq!(l.len(), 21);
    let cb = find(&l, "CB").unwrap();
    for (k, v) in [
        ("short_code", json!("CB")),
        ("label", json!("Call back")),
        ("lane", json!("working")),
        ("colour", json!("yellow")),
        ("needs_follow_up", json!(true)),
        ("quick_button", json!(true)),
        ("hidden", json!(false)),
        ("position", json!(2)),
        // "Later today" saves a call back: protected (ruling 13).
        ("system", json!(true)),
        ("deletable", json!(false)),
        ("people", json!(2)),
    ] {
        assert_eq!(cb[k], v, "{k}: {cb}");
    }
    let fok = find(&l, "FOK").unwrap();
    assert_eq!(
        (fok["system"].as_bool(), fok["deletable"].as_bool()),
        (Some(false), Some(true))
    );
    let unknown = find(&l, "UNKNOWN").unwrap();
    assert_eq!(unknown["label"], "New lead");
    assert_eq!(unknown["system"], true);
    assert_eq!(unknown["deletable"], false);
    assert_eq!(find(&l, "DC_IRRELEVANT").unwrap()["short_code"], "DC_IRREL");
    // A rep reads the list too (the outcome form); the count is of the people they see.
    let l = list(&h, w.rep_a).await;
    assert_eq!(find(&l, "CB").unwrap()["people"], 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_status_gets_its_code_as_key_or_the_code_and_a_digit(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let base = json!({ "label": "Hot prospect", "short_code": "HP", "lane": "working",
                       "needs_follow_up": true, "quick_button": false, "hidden": false });
    let (st, b) = create(&h, w.lead, base.clone()).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["key"], "HP");
    let hp = find(b["statuses"].as_array().unwrap(), "HP")
        .unwrap()
        .clone();
    assert_eq!(hp["short_code"], "HP");
    assert_eq!(hp["label"], "Hot prospect");
    assert_eq!(hp["system"], false);
    assert_eq!(hp["deletable"], true);
    assert_eq!(hp["position"], 21, "last");
    // Taken shown code, in any case.
    let (st, b) = create(
        &h,
        w.lead,
        json!({ "label": "Hot", "short_code": "hp", "lane": "working",
        "needs_follow_up": false, "quick_button": false, "hidden": false }),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(b["code"], "code_taken");
    assert_eq!(b["message"], "Another status already has that code.");
    // Against the rule.
    for bad in ["H P", "ABCDEFGHIJKLM", "É"] {
        let (st, b) = create(
            &h,
            w.lead,
            json!({ "label": "Hot", "short_code": bad, "lane": "working",
            "needs_follow_up": false, "quick_button": false, "hidden": false }),
        )
        .await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert_eq!(b["code"], "invalid_code");
        assert_eq!(b["message"], "Use 1 to 12 of A to Z, 0 to 9 and _.");
    }
    // The shown code CB is freed by a re-code; a new status takes it, its key gets a digit.
    let (st, b) = patch(&h, w.lead, "CB", json!({ "short_code": "RB" })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let (st, b) = create(
        &h,
        w.lead,
        json!({ "label": "Call back later", "short_code": "CB",
        "lane": "working", "needs_follow_up": true, "quick_button": false, "hidden": false }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["key"], "CB2");
    assert_eq!(
        find(b["statuses"].as_array().unwrap(), "CB2").unwrap()["short_code"],
        "CB"
    );
    // No code given: the suggestion from the name.
    let (st, b) = create(
        &h,
        w.lead,
        json!({ "label": "Asked for a brochure", "lane": "working",
        "needs_follow_up": false, "quick_button": false, "hidden": false }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["key"], "AFAB");
    // A rep may not.
    let (st, _) = create(&h, w.rep_a, base).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn changing_a_code_or_name_edits_one_status_and_is_audited(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(&h, &w, w.rep_a, "A", "Asha", "NR", "+919876500001").await;
    // A system status can be re-coded and renamed.
    let (st, b) = patch(
        &h,
        w.lead,
        "NR",
        json!({ "short_code": "NOANS", "label": "No answer" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let nr = find(b["statuses"].as_array().unwrap(), "NR")
        .unwrap()
        .clone();
    assert_eq!(
        (nr["short_code"].as_str(), nr["label"].as_str()),
        (Some("NOANS"), Some("No answer"))
    );
    // Nothing stored changes: the person is still on the key.
    assert_eq!(status_of(&h, p).await, "NR");
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    assert_eq!(
        (
            d["status"].as_str(),
            d["status_code"].as_str(),
            d["status_label"].as_str()
        ),
        (Some("NR"), Some("NOANS"), Some("No answer"))
    );
    // Taken, and the rule.
    let (st, b) = patch(&h, w.lead, "NR", json!({ "short_code": "CB" })).await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("code_taken"))
    );
    let (st, b) = patch(&h, w.lead, "NR", json!({ "short_code": "no ans" })).await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("invalid_code"))
    );
    // Its own code again is fine.
    let (st, _) = patch(&h, w.lead, "NR", json!({ "short_code": "NOANS" })).await;
    assert_eq!(st, StatusCode::OK);
    // The tool's six keep their lane; the others may change it.
    let (st, b) = patch(&h, w.lead, "MS", json!({ "lane": "working" })).await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("lane_fixed"))
    );
    let (st, _) = patch(
        &h,
        w.lead,
        "MS",
        json!({ "lane": "meeting", "hidden": true }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    // A new lane takes the people on the status with it (everyone's, the closed lane clearing
    // their follow-up and next try).
    let f = person_of(&h, &w, w.rep_b, "F", "Farah", "FOK", "+919876500009").await;
    sqlx::query(
        "update app.sales_people set follow_up_on = '2026-12-20', next_try_at = now() where id = $1",
    )
    .bind(f.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (st, b) = patch(&h, w.lead, "FOK", json!({ "lane": "closed" })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        find(b["statuses"].as_array().unwrap(), "FOK").unwrap()["lane"],
        "closed"
    );
    let (lane, fu, retry): (
        String,
        Option<chrono::NaiveDate>,
        Option<chrono::DateTime<chrono::Utc>>,
    ) = sqlx::query_as(
        "select lane, follow_up_on, next_try_at from app.sales_people where id = $1",
    )
    .bind(f.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!((lane.as_str(), fu, retry), ("closed", None, None));
    // DC and FU are among the protected now: their lane stays.
    for key in ["DC", "FU", "CB"] {
        let (st, b) = patch(&h, w.lead, key, json!({ "lane": "closed" })).await;
        assert_eq!(
            (st, b["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("lane_fixed")),
            "{key}"
        );
    }
    // Six quick buttons at most (CB, FP, FOK, DC, MS, NI are on).
    let (st, b) = patch(&h, w.lead, "MB", json!({ "quick_button": true })).await;
    assert_eq!(
        (st, b["code"].as_str()),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            Some("too_many_quick_buttons")
        )
    );
    // Unknown key.
    let (st, _) = patch(&h, w.lead, "NOPE", json!({ "label": "x" })).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    let (st, _) = patch(&h, w.rep_a, "NR", json!({ "label": "x" })).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // Audited like the old list change.
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'sales.settings_changed' \
         and data ->> 'key' = 'statuses' and data ->> 'status' = 'NR'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(n, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn move_up_and_down_reorder_the_list(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let order = |l: &[Value]| -> Vec<String> {
        l.iter()
            .take(4)
            .map(|s| s["code"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(
        order(&list(&h, w.lead).await),
        ["UNKNOWN", "NC", "CB", "FU"]
    );
    let (st, b) = patch(&h, w.lead, "CB", json!({ "move": "up" })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        order(b["statuses"].as_array().unwrap()),
        ["UNKNOWN", "CB", "NC", "FU"]
    );
    let (_, b) = patch(&h, w.lead, "UNKNOWN", json!({ "move": "down" })).await;
    assert_eq!(
        order(b["statuses"].as_array().unwrap()),
        ["CB", "UNKNOWN", "NC", "FU"]
    );
    // The first cannot go up: nothing changes.
    let (st, b) = patch(&h, w.lead, "CB", json!({ "move": "up" })).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        order(b["statuses"].as_array().unwrap()),
        ["CB", "UNKNOWN", "NC", "FU"]
    );
    let positions: Vec<i64> = b["statuses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["position"].as_i64().unwrap())
        .collect();
    assert_eq!(positions, (0..21).collect::<Vec<i64>>());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn removing_a_status_moves_its_people_and_cleans_up(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let a = person_of(&h, &w, w.rep_a, "A", "Asha", "FOK", "+919876500001").await;
    let b = person_of(&h, &w, w.rep_b, "B", "Bala", "FOK", "+919876500002").await;
    // The nine stay.
    for key in ["UNKNOWN", "NR", "RE", "NNF", "MS", "CO", "DC", "FU", "CB"] {
        let (st, r) = remove(&h, w.lead, key, Some(json!({ "move_to": "CB" }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{key}");
        assert_eq!(r["code"], "system_status");
        assert_eq!(
            r["message"],
            "The tool sets this status itself. Hide it instead."
        );
    }
    // People on it: where to?
    let (st, r) = remove(&h, w.lead, "FOK", None).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    assert_eq!(r["code"], "move_to_required");
    assert_eq!(r["people"], 2);
    assert_eq!(r["message"], "Pick a status to move its 2 people to.");
    // Not to itself, a hidden one, one that is not there, nor to a meeting, a discovery call or
    // onboarded (set one person at a time; they count in Numbers and on the board).
    patch(&h, w.lead, "COLD", json!({ "hidden": true })).await;
    let before = numbers_and_board(&h, w.lead).await;
    for to in ["FOK", "COLD", "NOPE", "MS", "DC", "CO"] {
        let (st, r) = remove(&h, w.lead, "FOK", Some(json!({ "move_to": to }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{to}");
        assert_eq!(r["code"], "invalid_move_to");
        assert_eq!(
            r["message"],
            "Pick another status that is not hidden. People are not moved to a meeting, a discovery call or onboarded this way."
        );
    }
    assert_eq!(
        (status_of(&h, a).await, status_of(&h, b).await),
        ("FOK".into(), "FOK".into())
    );
    let entries: i64 = sqlx::query_scalar("select count(*) from app.sales_timeline")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(entries, 0, "nothing written");
    assert_eq!(
        numbers_and_board(&h, w.lead).await,
        before,
        "Numbers and the board unchanged"
    );
    // A rep may not.
    let (st, _) = remove(&h, w.rep_a, "FOK", Some(json!({ "move_to": "CB" }))).await;
    assert_eq!(st, StatusCode::NOT_FOUND);

    let (st, r) = remove(&h, w.lead, "FOK", Some(json!({ "move_to": "NI" }))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["moved"], 2);
    let l = r["statuses"].as_array().unwrap();
    assert!(find(l, "FOK").is_none());
    // FOK was a quick button: gone with it.
    let quick: Vec<&str> = l
        .iter()
        .filter(|s| s["quick_button"] == true)
        .map(|s| s["code"].as_str().unwrap())
        .collect();
    assert_eq!(quick, ["CB", "FP", "DC", "MS", "NI"]);
    assert_eq!(status_of(&h, a).await, "NI");
    assert_eq!(status_of(&h, b).await, "NI");
    // Each person's timeline says so, by name.
    let (_, t) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{a}/timeline"),
        None,
    )
    .await;
    assert_eq!(
        t["items"][0]["summary"],
        "Status changed from Find other KDM to Not interested: the status Find other KDM was removed"
    );
    assert_eq!(t["items"][0]["actor_name"], "Lata Lead");
    // Nobody on it: no move needed.
    let (st, r) = remove(&h, w.lead, "LO", None).await;
    assert_eq!((st, r["moved"].as_i64()), (StatusCode::OK, Some(0)));
    let (st, _) = remove(&h, w.lead, "LO", None).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    // Audited.
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'sales.settings_changed' \
         and data ->> 'key' = 'statuses' and data ->> 'change' = 'removed'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(n, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_open_outcome_form_saves_on_a_recoded_status_and_is_refused_plainly_on_a_removed_one(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    let p = person_of(&h, &w, w.rep_a, "A", "Asha", "UNKNOWN", "+919876500001").await;
    // The rep opens the lead: the form holds the keys.
    let (_, s) = send(&h, w.rep_a, Method::GET, "/api/sales/statuses", None).await;
    assert!(find(s["statuses"].as_array().unwrap(), "CB").is_some());
    // Meanwhile the lead re-codes and renames Call back, and removes Future prospect.
    patch(
        &h,
        w.lead,
        "CB",
        json!({ "short_code": "RB", "label": "Ring back" }),
    )
    .await;
    let (st, r) = remove(&h, w.lead, "FP", None).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    // Saving Call back lands on the renamed status.
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        Some(json!({ "source": "phone", "connected": true,
                     "status": { "code": "CB", "follow_up_on": "2026-12-20" } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(status_of(&h, p).await, "CB");
    let (_, d) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{p}"),
        None,
    )
    .await;
    assert_eq!(
        (d["status_code"].as_str(), d["status_label"].as_str()),
        (Some("RB"), Some("Ring back"))
    );
    // Saving the removed one is refused in plain words, nothing saved.
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        Some(json!({ "source": "phone", "connected": true,
                     "status": { "code": "FP", "follow_up_on": "2026-12-20" } })),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    assert_eq!(r["code"], "status_gone");
    assert_eq!(r["message"], "That status was removed. Pick another.");
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        Some(json!({ "code": "FP", "follow_up_on": "2026-12-20" })),
    )
    .await;
    assert_eq!(
        (st, r["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("status_gone"))
    );
    assert_eq!(status_of(&h, p).await, "CB");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_status_shown_comes_with_its_code_and_name(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(&h, &w, w.rep_a, "Alpha", "Asha", "CB", "+919876500001").await;
    person_of(&h, &w, w.rep_a, "Beta", "Bala", "UNKNOWN", "+919876500002").await;
    patch(
        &h,
        w.lead,
        "CB",
        json!({ "short_code": "RB", "label": "Ring back" }),
    )
    .await;
    // The People list, and its filter by the shown code first, then the key, any case.
    for q in ["rb", "RB", "cb"] {
        let (_, l) = send(
            &h,
            w.rep_a,
            Method::GET,
            &format!("/api/sales/people?status={q}"),
            None,
        )
        .await;
        let items = l["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{q}: {l}");
        assert_eq!(items[0]["status"], "CB");
        assert_eq!(items[0]["status_code"], "RB");
        assert_eq!(items[0]["status_label"], "Ring back");
    }
    // A shown code wins over a key: a new status shown as CB takes the filter.
    create(
        &h,
        w.lead,
        json!({ "label": "Cold back", "short_code": "CB", "lane": "working",
        "needs_follow_up": false, "quick_button": false, "hidden": false }),
    )
    .await;
    let (_, l) = send(
        &h,
        w.rep_a,
        Method::GET,
        "/api/sales/people?status=CB",
        None,
    )
    .await;
    assert_eq!(l["items"].as_array().unwrap().len(), 0, "{l}");
    // The unknown status is never shown as UNKNOWN.
    let (_, l) = send(&h, w.rep_a, Method::GET, "/api/sales/people", None).await;
    let bala = l["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["name"] == "Bala")
        .unwrap();
    assert_eq!(bala["status_label"], "New lead");
    // The company page's people and a colleague on the person page.
    let co: uuid::Uuid =
        sqlx::query_scalar("select company_id from app.sales_people where id = $1")
            .bind(p.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let (st, c) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/companies/{co}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!(c["people"][0]["status_label"], "Ring back", "{c}");
    assert_eq!(c["people"][0]["status_code"], "RB");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_import_reads_the_shown_code_first_then_the_key(pool: PgPool) {
    let l = super::imports::setup(pool).await;
    // CB is shown as RB; a new status is shown as CB.
    patch(&l.h, l.w.lead, "CB", json!({ "short_code": "RB" })).await;
    let (st, b) = create(
        &l.h,
        l.w.lead,
        json!({ "label": "Cold back", "short_code": "CB",
        "lane": "working", "needs_follow_up": false, "quick_button": false, "hidden": false }),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let csv = "KDM Name,Contact No,Status,Follow Up Date\n\
               Anil One,98765 00201,rb,2026-12-20\n\
               Anil Two,98765 00202,CB,\n\
               Anil Three,98765 00203,Call back,2026-12-20\n\
               Anil Four,98765 00204,Whatever,\n\
               Anil Five,98765 00205,NEW,\n\
               Anil Six,98765 00206,,\n";
    let v = l
        .import("statuses.csv", csv.as_bytes().to_vec(), "Codes", false)
        .await;
    assert_eq!(v["state"], "done", "{v}");
    let status = |name: &'static str| {
        let l = &l;
        async move {
            sqlx::query_scalar::<_, String>("select status from app.sales_people where name = $1")
                .bind(name)
                .fetch_one(&l.h.db.admin)
                .await
                .unwrap()
        }
    };
    assert_eq!(status("Anil One").await, "CB");
    assert_eq!(status("Anil Two").await, "CB2");
    assert_eq!(status("Anil Three").await, "CB");
    // A code nobody knows, "New lead" and an empty cell all start at FU.
    for name in ["Anil Four", "Anil Five", "Anil Six"] {
        assert_eq!(status(name).await, "FU", "{name}");
    }
    // Only the unrecognised one says so on the lead.
    let notes: Vec<(String, String)> = sqlx::query_as(
        "select p.name, t.summary from app.sales_timeline t \
         join app.sales_people p on p.id = t.person_id \
         where t.kind = 'note' and t.summary like 'The file''s status%'",
    )
    .fetch_all(&l.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        notes,
        [(
            "Anil Four".to_string(),
            "The file's status \"Whatever\" was not recognised, so this lead starts as \
             Fresh Unqualified Lead."
                .to_string()
        )]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_settings_holder_who_does_not_see_everyone_still_moves_everyones_people(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let a = person_of(&h, &w, w.rep_a, "A", "Asha", "FOK", "+919876500001").await;
    let b = person_of(&h, &w, w.rep_b, "B", "Bala", "FOK", "+919876500002").await;
    // A custom studio role with the sales settings but not `sales.see_all`.
    let role = h
        .studio
        .role(
            domain::principal::Side::Studio,
            "Sales admin",
            Some(domain::principal::ProjectScope::Assigned),
            &[
                domain::capability::Cap::SalesUse,
                domain::capability::Cap::SalesSettings,
            ],
        )
        .await
        .unwrap();
    let sam = h
        .studio
        .staff("Sam Settings", "sam@xperie.nz", role)
        .await
        .unwrap();
    let (_, people) = send(&h, sam, Method::GET, "/api/sales/people", None).await;
    assert_eq!(people["items"], json!([]), "sees nobody: {people}");
    // The count is everyone's all the same.
    let l = list(&h, sam).await;
    assert_eq!(find(&l, "FOK").unwrap()["people"], 2);
    let (st, r) = remove(&h, sam, "FOK", None).await;
    assert_eq!(
        (st, r["people"].as_i64()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some(2))
    );
    let (st, r) = remove(&h, sam, "FOK", Some(json!({ "move_to": "NI" }))).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["moved"], 2);
    assert_eq!(
        (status_of(&h, a).await, status_of(&h, b).await),
        ("NI".into(), "NI".into())
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_incoming_call_card_names_a_recoded_status(pool: PgPool) {
    let t = super::calls::calling(pool).await;
    sqlx::query(
        "update app.sales_people set status = 'CB', follow_up_on = '2026-12-20' where id = $1",
    )
    .bind(t.anita.as_uuid())
    .execute(&t.h.db.admin)
    .await
    .unwrap();
    let (st, b) = patch(
        &t.h,
        t.w.lead,
        "CB",
        json!({ "short_code": "RB", "label": "Ring back" }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let id = t.start().await;
    let (st, c) = t
        .call(
            Method::GET,
            &format!("/api/sales/calls/{id}/caller"),
            &t.rep_a,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{c}");
    assert_eq!(c["status"], "CB");
    assert_eq!(c["status_code"], "RB");
    assert_eq!(c["status_label"], "Ring back");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_wrap_up_waiting_on_a_removal_is_refused_plainly(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let p = person_of(&h, &w, w.rep_a, "A", "Asha", "UNKNOWN", "+919876500001").await;
    // The lead's removal of Future prospect is under way (its rows locked, not yet committed).
    let mut tx = h.db.app.begin().await.unwrap();
    db::tx::set_local_user(&mut tx, w.lead).await.unwrap();
    db::sales::crm::status::remove_status(&mut tx, w.lead, "FP", None, h.clock.now())
        .await
        .unwrap();
    // Meanwhile the rep saves Future prospect: the save waits on the removal, then finds it gone.
    let uri = format!("/api/sales/people/{p}/wrap-up");
    let save = send(
        &h,
        w.rep_a,
        Method::POST,
        &uri,
        Some(json!({ "source": "phone", "connected": true,
                     "status": { "code": "FP", "follow_up_on": "2026-12-20" } })),
    );
    let commit = async {
        tokio::time::sleep(std::time::Duration::from_millis(700)).await;
        tx.commit().await.unwrap();
    };
    let ((st, r), ()) = tokio::join!(save, commit);
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    assert_eq!(r["code"], "status_gone");
    assert_eq!(r["message"], "That status was removed. Pick another.");
    assert_eq!(status_of(&h, p).await, "UNKNOWN");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recoding_dc_keeps_the_closer_and_the_discovery_count(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let imogen = db::sales::testing::sales_user(
        &h.studio,
        "Imogen Closer",
        "imogen.closer@studio.example",
        h.roles.sales_rep,
    )
    .await
    .unwrap();
    let (st, b) = send(
        &h,
        w.lead,
        Method::PUT,
        "/api/sales/settings/follow-ups",
        Some(
            json!({ "later_today_hours": 3, "whatsapp_template": "cgi_call_followup",
                     "closer_id": imogen }),
        ),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let old = person_of(&h, &w, w.rep_b, "Old", "Omar Old", "DC", "+919876500002").await;
    let anita = person_of(
        &h,
        &w,
        w.rep_a,
        "Brightleaf",
        "Anita Rao",
        "MS",
        "+919876500001",
    )
    .await;
    // A discovery call written before the re-code (keys only, as entries were then).
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, actor_id, kind, summary, data) \
         values ($1, $2, '2026-12-09 10:00+05:30', $3, 'status', 'MS → DC', '{\"from\": \"MS\", \"to\": \"DC\"}')",
    )
    .bind(w.studio.as_uuid())
    .bind(old.as_uuid())
    .bind(w.rep_b.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    // The lead re-codes and renames Discovery call done (and Meeting scheduled).
    for (key, code, label) in [
        ("DC", "DISC", "Discovery done"),
        ("MS", "MEET", "Meeting booked"),
    ] {
        let (st, b) = patch(
            &h,
            w.lead,
            key,
            json!({ "short_code": code, "label": label }),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{b}");
    }
    // The shown code is not a key: a save names the key.
    h.clock.set(super::retry::ist((2026, 12, 10), 16, 0));
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{anita}/status"),
        Some(json!({ "code": "DISC" })),
    )
    .await;
    assert_eq!(
        (st, r["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("status_gone"))
    );
    let (st, r) = send(
        &h,
        w.rep_a,
        Method::POST,
        &format!("/api/sales/people/{anita}/status"),
        Some(json!({ "code": "DC" })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    while api::sales_jobs::run_once(&h.state, &api::sales_jobs::handlers(), 2).await > 0 {}
    // Still goes to the closer.
    let owner: Option<uuid::Uuid> =
        sqlx::query_scalar("select owner_id from app.sales_people where id = $1")
            .bind(anita.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(owner, Some(imogen.as_uuid()));
    // Both discovery calls count, the old one and the new.
    let (st, b) = send(
        &h,
        w.lead,
        Method::GET,
        "/api/sales/numbers?by=rep&from=2026-12-01&to=2026-12-31",
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["totals"]["discovery_done"], 2, "{b}");
}

async fn lane_row(
    h: &Harness,
    p: SalesPersonId,
) -> (
    String,
    Option<chrono::NaiveDate>,
    Option<chrono::DateTime<chrono::Utc>>,
) {
    sqlx::query_as("select lane, follow_up_on, next_try_at from app.sales_people where id = $1")
        .bind(p.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lane_change_moves_its_people_records_it_and_refuses_the_meeting_lane_with_people(
    pool: PgPool,
) {
    let (h, w) = setup(pool).await;
    let a = person_of(&h, &w, w.rep_a, "A", "Asha", "FOK", "+919876500001").await;
    let b = person_of(&h, &w, w.rep_b, "B", "Bala", "FOK", "+919876500002").await;
    let set_follow_up = async |p: SalesPersonId| {
        sqlx::query(
            "update app.sales_people set follow_up_on = '2026-12-20', next_try_at = now() where id = $1",
        )
        .bind(p.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    };
    set_follow_up(a).await;
    set_follow_up(b).await;
    let hints = async |topic: &str, user: UserId| -> i64 {
        sqlx::query_scalar("select count(*) from app.live_events where topic = $1 and user_id = $2")
            .bind(topic)
            .bind(user.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap()
    };

    // To the meeting lane with people on it: refused, nothing changes.
    let (st, r) = patch(&h, w.lead, "FOK", json!({ "lane": "meeting" })).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{r}");
    assert_eq!(r["code"], "meeting_lane_has_people");
    assert_eq!(r["people"], 2);
    assert_eq!(
        r["message"],
        "People on this status would have no meeting time. Move them one at a time."
    );
    let l = list(&h, w.lead).await;
    assert_eq!(find(&l, "FOK").unwrap()["lane"], "working");
    assert_eq!(lane_row(&h, a).await.0, "working");
    // Nobody on it: allowed.
    let (st, r) = patch(&h, w.lead, "MB", json!({ "lane": "meeting" })).await;
    assert_eq!((st, r["moved"].as_i64()), (StatusCode::OK, Some(0)), "{r}");

    // To closed: both reps' people move, their follow-up and next try go.
    let before = (
        hints("sales_today", w.rep_a).await,
        hints("sales_today", w.rep_b).await,
    );
    let (st, r) = patch(&h, w.lead, "FOK", json!({ "lane": "closed" })).await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["moved"], 2);
    for p in [a, b] {
        assert_eq!(lane_row(&h, p).await, ("closed".into(), None, None));
    }
    // Their owners' open screens hear of it.
    assert!(hints("sales_today", w.rep_a).await > before.0);
    assert!(hints("sales_today", w.rep_b).await > before.1);
    assert!(hints("sales_person", w.rep_b).await > 0);
    // One timeline entry each, in words, by the lead.
    let (_, t) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{a}/timeline"),
        None,
    )
    .await;
    let e = &t["items"][0];
    assert_eq!(
        e["summary"],
        "Find other KDM now counts as closed: the follow-up and next try were cleared",
        "{t}"
    );
    assert_eq!(e["actor_name"], "Lata Lead");
    assert_eq!(
        (
            e["data"]["lane_from"].as_str(),
            e["data"]["lane_to"].as_str()
        ),
        (Some("working"), Some("closed"))
    );
    assert_eq!(e["data"]["lane_changed"], true);
    assert_eq!(
        (e["data"]["from"].as_str(), e["data"]["to"].as_str()),
        (Some("FOK"), Some("FOK"))
    );

    // Back to working: people keep the follow-up they have.
    set_follow_up(a).await;
    let (st, r) = patch(&h, w.lead, "FOK", json!({ "lane": "working" })).await;
    assert_eq!((st, r["moved"].as_i64()), (StatusCode::OK, Some(2)), "{r}");
    let (lane, fu, _) = lane_row(&h, a).await;
    assert_eq!(
        (lane.as_str(), fu.map(|d| d.to_string())),
        ("working", Some("2026-12-20".into()))
    );
    let (_, t) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{a}/timeline"),
        None,
    )
    .await;
    assert_eq!(
        t["items"][0]["summary"],
        "Find other KDM now counts as working"
    );

    // Audited with the lanes and the count; a change without a lane says so too.
    patch(&h, w.lead, "FOK", json!({ "label": "Other contact" })).await;
    let lanes: Vec<serde_json::Value> = sqlx::query_scalar(
        "select data -> 'lane' from app.audit_events where action = 'sales.settings_changed' \
         and data ->> 'status' = 'FOK' order by at, id",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        lanes,
        [
            json!({ "from": "working", "to": "closed", "people": 2 }),
            json!({ "from": "closed", "to": "working", "people": 2 }),
            serde_json::Value::Null,
        ]
    );
}
