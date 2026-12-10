//! The sales redesign, Part 2: statuses. The key (`code`) never changes; the shown code and the
//! name are edited; any status but the six the tool sets itself can be removed, its people moved.

use axum::http::{Method, StatusCode};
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
        ("system", json!(false)),
        ("deletable", json!(true)),
        ("people", json!(2)),
    ] {
        assert_eq!(cb[k], v, "{k}: {cb}");
    }
    let unknown = find(&l, "UNKNOWN").unwrap();
    assert_eq!(unknown["label"], "Unknown");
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
    let (st, b) = patch(&h, w.lead, "FOK", json!({ "lane": "closed" })).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        find(b["statuses"].as_array().unwrap(), "FOK").unwrap()["lane"],
        "closed"
    );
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
    // The six stay.
    for key in ["UNKNOWN", "NR", "RE", "NNF", "MS", "CO"] {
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
    // Not to itself, a hidden one or one that is not there.
    patch(&h, w.lead, "COLD", json!({ "hidden": true })).await;
    for to in ["FOK", "COLD", "NOPE"] {
        let (st, r) = remove(&h, w.lead, "FOK", Some(json!({ "move_to": to }))).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{to}");
        assert_eq!(r["code"], "invalid_move_to");
        assert_eq!(r["message"], "Pick another status that is not hidden.");
    }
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
    assert_eq!(bala["status_label"], "Unknown");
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
               Anil Four,98765 00204,Whatever,\n";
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
    assert_eq!(status("Anil Four").await, "UNKNOWN");
}
