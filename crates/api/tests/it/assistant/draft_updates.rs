//! One project being set up is one draft: a follow-up changes the open draft under the same id,
//! what the model leaves out stays (the person's own edits on the Create screen included), and the
//! screen saves its edits back without either side losing anything in silence. A contact typed on
//! the screen is kept and never told to the model.

use std::time::Duration;

use axum::http::{Method, StatusCode};
use domain::clock::Clock;
use providers::gemini::{ChatRequest, Message};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::draft_chat::{
    DRAFTS, KESTREL, World, asked, codes, draft_result, drafts, get, kestrel_args, world,
};
use super::kit::*;
use crate::common::*;

async fn put(w: &World, session: &str, id: &str, body: Value) -> (StatusCode, Value) {
    let uri = format!("{DRAFTS}/{id}");
    let res = w.h.call(Method::PUT, &uri, Some(session), Some(body)).await;
    (res.status(), body_json(res).await)
}

async fn opened(w: &World, id: &str) -> Value {
    let (status, v) = get(w, &w.lena, &format!("{DRAFTS}/{id}")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

/// Save `edit` of the stored draft as the screen does: over the version it read.
async fn save(w: &World, id: &str, edit: impl FnOnce(&mut Value)) -> Value {
    let now = opened(w, id).await;
    let mut draft = now["draft"].clone();
    edit(&mut draft);
    let body = json!({
        "version": now["version"], "draft": draft, "helper_fields": now["helper_fields"],
    });
    let (status, saved) = put(w, &w.lena, id, body).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    saved
}

/// Lena's Kestrel draft (Asha on Modelling, Riya at the client): the first answer, and its id.
async fn first_draft(w: &World) -> (Value, String) {
    w.h.gemini.push(drafts(kestrel_args()));
    w.h.gemini.push(say("Drafted."));
    let (status, body) = chat(&w.h, &w.lena, asked(KESTREL, json!([]))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let id = body["draft"]["id"].as_str().expect("a draft").to_string();
    (body, id)
}

/// Ask for `text` after `before`; the model answers with one `draft_project` call.
async fn follow_up(w: &World, before: &Value, text: &str, args: Value) -> (Value, Value) {
    let n = w.h.gemini.requests().len();
    w.h.gemini.push(drafts(args));
    w.h.gemini.push(say("Changed."));
    let (status, body) = chat(&w.h, &w.lena, asked(text, before["history"].clone())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let result = draft_result(&w.h.gemini.requests()[n + 1]);
    (body, result)
}

fn names(v: &Value) -> Vec<(String, Vec<String>)> {
    let text = |v: &Value| v["name"].as_str().unwrap().to_string();
    v["preview"]["plan"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            let people = r["people"].as_array().unwrap().iter().map(text).collect();
            (text(r), people)
        })
        .collect()
}

fn row(name: &str, people: &[&str]) -> (String, Vec<String>) {
    (
        name.to_string(),
        people.iter().map(|p| p.to_string()).collect(),
    )
}

/// Everything the model was given in `req`, as one text.
fn all_text(req: &ChatRequest) -> String {
    format!("{}\n{:?}", req.system, req.history)
}

async fn stored(w: &World) -> i64 {
    sqlx::query_scalar("select count(*) from app.assistant_drafts")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_follow_up_changes_the_same_draft_and_keeps_the_rest(pool: PgPool) {
    let w = world(pool).await;
    let (first, id) = first_draft(&w).await;
    // Only what was asked: the date, and one person on one milestone.
    let (second, result) = follow_up(
        &w,
        &first,
        "Move the delivery to 5 March 2027, Neha Singh helps on modelling",
        json!({
            "delivery_date": "2027-03-05",
            "assignments": [{ "milestone": "Modelling", "people": ["Neha Singh"] }]
        }),
    )
    .await;
    assert_eq!(second["draft"]["id"], id, "the same draft");
    assert_eq!(second["draft"]["href"], first["draft"]["href"]);
    assert_eq!(stored(&w).await, 1);
    assert!(result["changed"].as_str().unwrap().contains("open draft"));
    let now = opened(&w, &id).await;
    assert_eq!(now["version"], 2);
    assert_eq!(now["draft"]["name"], "Spring film");
    assert_eq!(now["draft"]["company"]["name"], "Kestrel Foods");
    assert_eq!(now["draft"]["delivery_date"], "2027-03-05");
    assert_eq!(
        now["draft"]["client_people"][0]["contact"],
        "riya@kestrel.example"
    );
    assert_eq!(
        names(&now),
        [
            row("Modelling", &["Asha Rao", "Neha Singh"]),
            row("Layout review", &[]),
            row("Final delivery", &[])
        ]
    );
    // The conversation holds it once.
    let kept: Vec<&Value> = second["history"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "draft")
        .collect();
    assert_eq!(kept.len(), 1, "{}", second["history"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_milestone_is_renamed_added_moved_and_removed_with_its_people(pool: PgPool) {
    let w = world(pool).await;
    let (first, id) = first_draft(&w).await;
    let (_, result) = follow_up(
        &w,
        &first,
        "Rename modelling to Sculpt, add Lighting after the layout review with Neha Kapoor, drop nothing",
        json!({ "milestone_changes": [
            { "action": "change", "milestone": "Modelling", "new_name": "Sculpt" },
            { "action": "add", "milestone": "Lighting", "after": "Layout review", "add_people": ["Neha Kapoor"] },
            { "action": "add", "milestone": "Brief", "before": "Sculpt" },
            { "action": "remove", "milestone": "Final delivery" }
        ]}),
    )
    .await;
    assert_eq!(codes(&result["not_used"]), ["final_delivery_stays"]);
    let now = opened(&w, &id).await;
    assert_eq!(
        names(&now),
        [
            row("Brief", &[]),
            row("Sculpt", &["Asha Rao"]),
            row("Layout review", &[]),
            row("Lighting", &["Neha Kapoor"]),
            row("Final delivery", &[])
        ]
    );
    // The plan is the project's own now, and says which template it came from.
    assert_eq!(now["preview"]["template"], Value::Null);
    assert!(now["draft"]["template_id"].is_string());
    let marks = now["helper_fields"].as_array().unwrap();
    for m in [
        "milestones[0]",
        "milestones[1]",
        "milestones[1].people",
        "milestones[3]",
    ] {
        assert!(marks.contains(&json!(m)), "{m}: {marks:?}");
    }
    assert!(!marks.contains(&json!("milestones[2]")), "{marks:?}");

    // Taken out again, moved, and someone swapped: the others' people stay where they are.
    let before = json!({ "history": [{ "role": "draft", "id": id }] });
    follow_up(
        &w,
        &before,
        "Drop the brief, put lighting first, Neha Singh sculpts instead of Asha",
        json!({ "milestone_changes": [
            { "action": "remove", "milestone": "Brief" },
            { "milestone": "Lighting", "before": "Sculpt" },
            { "milestone": "Sculpt", "add_people": ["Neha Singh"], "remove_people": ["Asha"] }
        ]}),
    )
    .await;
    assert_eq!(
        names(&opened(&w, &id).await),
        [
            row("Lighting", &["Neha Kapoor"]),
            row("Sculpt", &["Neha Singh"]),
            row("Layout review", &[]),
            row("Final delivery", &[])
        ]
    );

    // Naming the template it came from again wipes nothing; going back to it is asked for.
    let (_, _) = follow_up(
        &w,
        &before,
        "two review rounds",
        json!({ "template": "Product film", "round_limit": 2 }),
    )
    .await;
    let now = opened(&w, &id).await;
    assert_eq!(names(&now)[0], row("Lighting", &["Neha Kapoor"]));
    assert_eq!(now["preview"]["settings"]["round_limit"], 2);
    let (_, result) = follow_up(
        &w,
        &before,
        "go back to the template's plan",
        json!({ "clear": ["milestones", "round_limit", "colour"] }),
    )
    .await;
    let mut said = codes(&result["not_used"]);
    said.sort();
    assert_eq!(
        said,
        ["people_left_out", "people_left_out", "unknown_field"]
    );
    let now = opened(&w, &id).await;
    assert_eq!(now["preview"]["template"]["name"], "Product film");
    assert_eq!(now["preview"]["settings"]["round_limit"], 3, "the usual");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_persons_own_edits_are_kept_and_their_contacts_are_never_told(pool: PgPool) {
    let w = world(pool).await;
    let (first, id) = first_draft(&w).await;
    let saved = save(&w, &id, |d| {
        d["name"] = json!("Spring launch film");
        d["brief_note"] = json!("The jar is confidential until April");
        d["client_people"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "name": "Dev Shah", "contact": "+91 98765 43210" }));
        d["client_people"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "name": "mira@kestrel.example", "contact": "mira@kestrel.example" }));
    })
    .await;
    assert_eq!(saved["version"], 2);
    let n = w.h.gemini.requests().len();
    let (_, result) = follow_up(
        &w,
        &first,
        "Deliver 5 March 2027 and Dev Shah is also a client lead",
        json!({
            "delivery_date": "2027-03-05",
            "client_people": [{ "name": "Dev Shah" }]
        }),
    )
    .await;
    assert_eq!(result["not_used"], json!([]), "he has a contact already");
    let now = opened(&w, &id).await;
    assert_eq!(now["draft"]["name"], "Spring launch film");
    assert_eq!(now["draft"]["delivery_date"], "2027-03-05");
    assert_eq!(
        now["draft"]["brief_note"],
        "The jar is confidential until April"
    );
    let contacts: Vec<&str> = now["draft"]["client_people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["contact"].as_str().unwrap())
        .collect();
    assert_eq!(
        contacts,
        [
            "riya@kestrel.example",
            "+91 98765 43210",
            "mira@kestrel.example"
        ]
    );
    // What the person changed is theirs; what the helper changed is marked.
    let marks = now["helper_fields"].as_array().unwrap();
    assert!(!marks.contains(&json!("name")), "{marks:?}");
    assert!(marks.contains(&json!("delivery_date")), "{marks:?}");

    // The model reads what the draft holds now, the new name included, and that Dev has a
    // contact; never the contact itself, nor the studio's note.
    for req in &w.h.gemini.requests()[n..] {
        let text = all_text(req);
        assert!(text.contains("Spring launch film"), "{text}");
        assert!(text.contains("Dev Shah"));
        assert!(text.contains("has_contact"));
        for secret in ["98765", "43210", "mira@", "confidential"] {
            assert!(!text.contains(secret), "{secret} was told:\n{text}");
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_contact_stays_refused_unless_typed_and_notes_are_added_to(pool: PgPool) {
    let w = world(pool).await;
    let (first, id) = first_draft(&w).await;
    save(&w, &id, |d| d["brief_note"] = json!("Typed by hand.")).await;
    let (_, result) = follow_up(
        &w,
        &first,
        "Add to the brief that it is vertical. Remove nobody.",
        json!({
            "brief_note_add": "Vertical.",
            "client_people": [
                { "name": "Riya Shah", "contact": "made.up@kestrel.example" },
                { "name": "Zara", "contact": "zara@kestrel.example" }
            ],
            "remove_client_people": ["Nobody Known"]
        }),
    )
    .await;
    assert_eq!(
        codes(&result["not_used"]),
        [
            "unknown_client_person",
            "contact_not_typed",
            "contact_not_typed"
        ]
    );
    assert_eq!(result["draft"]["has_brief_note"], true);
    assert_eq!(result["draft"]["brief_note"], Value::Null);
    let now = opened(&w, &id).await;
    assert_eq!(now["draft"]["brief_note"], "Typed by hand.\nVertical.");
    assert_eq!(
        now["draft"]["client_people"],
        json!([{ "name": "Riya Shah", "contact": "riya@kestrel.example" }])
    );
    let (_, _) = follow_up(
        &w,
        &first,
        "Take Riya out and clear the note",
        json!({ "remove_client_people": ["Riya"], "clear": ["brief_note"] }),
    )
    .await;
    let now = opened(&w, &id).await;
    assert!(now["draft"].get("client_people").is_none(), "{now}");
    assert!(now["draft"].get("brief_note").is_none(), "{now}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn another_project_is_another_draft_and_the_open_one_stays(pool: PgPool) {
    let w = world(pool).await;
    let (first, id) = first_draft(&w).await;
    let (second, result) = follow_up(
        &w,
        &first,
        "Also set up another project, Autumn film for Kestrel Foods, deliver 12 March 2027",
        json!({ "new_project": true, "company": "Kestrel Foods", "name": "Autumn film",
                "delivery_date": "2027-03-12" }),
    )
    .await;
    let other = second["draft"]["id"].as_str().unwrap().to_string();
    assert_ne!(other, id);
    assert!(result["changed"].as_str().unwrap().contains("new draft"));
    // Nothing of the first one is in it, and nothing of it is in the first.
    let new = opened(&w, &other).await;
    assert!(new["draft"].get("client_people").is_none(), "{new}");
    assert_eq!(names(&new)[0], row("Modelling", &[]));
    let old = opened(&w, &id).await;
    assert_eq!(
        (&old["draft"]["name"], &old["version"]),
        (&json!("Spring film"), &json!(1))
    );

    // Both are in the conversation: the newest is the open one.
    let (third, _) = follow_up(&w, &second, "two rounds", json!({ "round_limit": 2 })).await;
    assert_eq!(third["draft"]["id"], other);
    // Unless the person has the first one on the Create screen.
    w.h.gemini.push(drafts(json!({ "round_limit": 1 })));
    w.h.gemini.push(say("Changed."));
    let mut ask = asked("one round here", third["history"].clone());
    ask["context"]["draftId"] = json!(id);
    let (_, fourth) = chat(&w.h, &w.lena, ask).await;
    assert_eq!(fourth["draft"]["id"], id);
    assert_eq!(opened(&w, &id).await["draft"]["round_limit"], 1);
    assert_eq!(opened(&w, &other).await["draft"]["round_limit"], 2);

    // A change and another project in one message: the change is kept, the other is for next.
    let n = w.h.gemini.requests().len();
    w.h.gemini.push(drafts(json!({ "round_limit": 4 })));
    w.h.gemini
        .push(drafts(json!({ "new_project": true, "name": "Third" })));
    w.h.gemini.push(say("Changed."));
    let before = stored(&w).await;
    let (_, _) = chat(
        &w.h,
        &w.lena,
        asked("four rounds, and a third film", third["history"].clone()),
    )
    .await;
    let told = results(&w.h.gemini.requests()[n + 2], "draft_project");
    assert_eq!(told[1]["error"], "one_project_per_message");
    assert_eq!(stored(&w).await, before);
    assert_eq!(opened(&w, &other).await["draft"]["round_limit"], 4);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_used_or_expired_draft_is_never_changed(pool: PgPool) {
    let w = world(pool).await;
    let (first, id) = first_draft(&w).await;
    let draft = opened(&w, &id).await["draft"].clone();
    let res =
        w.h.call(Method::POST, DRAFTS, Some(&w.lena), Some(draft.clone()))
            .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let before = opened(&w, &id).await;
    // The helper makes a new one.
    let (second, _) = follow_up(
        &w,
        &first,
        "Deliver 5 March 2027",
        json!({ "name": "Next film", "delivery_date": "2027-03-05" }),
    )
    .await;
    let other = second["draft"]["id"].as_str().unwrap().to_string();
    assert_ne!(other, id);
    assert_eq!(opened(&w, &id).await["draft"], before["draft"]);
    // The screen is refused.
    let body = json!({ "version": before["version"], "draft": { "name": "Again" } });
    let (status, e) = put(&w, &w.lena, &id, body).await;
    assert_eq!(
        (status, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("draft_used"))
    );

    // Every change starts the day again; a day after the last one it is gone.
    w.h.clock.set(w.h.clock.now() + chrono::Duration::hours(20));
    save(&w, &other, |d| d["round_limit"] = json!(2)).await;
    w.h.clock.set(w.h.clock.now() + chrono::Duration::hours(20));
    assert_eq!(opened(&w, &other).await["draft"]["round_limit"], 2);
    w.h.clock.set(w.h.clock.now() + chrono::Duration::hours(25));
    let body = json!({ "version": 2, "draft": { "name": "Late" } });
    let (status, e) = put(&w, &w.lena, &other, body).await;
    assert_eq!(
        (status, e["error"].as_str()),
        (StatusCode::GONE, Some("draft_expired"))
    );
    let (third, _) = follow_up(&w, &second, "one round", json!({ "round_limit": 1 })).await;
    assert_ne!(third["draft"]["id"], other);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_save_is_the_makers_alone_and_never_over_a_newer_version(pool: PgPool) {
    let w = world(pool).await;
    let (_, id) = first_draft(&w).await;
    let body = |version: i32, name: &str| json!({ "version": version, "draft": { "name": name } });
    for (session, what) in [(&w.leo, "another Lead"), (&w.limited, "no project.create")] {
        let (status, _) = put(&w, session, &id, body(1, "Theirs")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{what}");
    }
    for no_such in [Uuid::now_v7().to_string(), "not-an-id".into()] {
        let (status, _) = put(&w, &w.lena, &no_such, body(1, "X")).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
    assert_eq!(opened(&w, &id).await["draft"]["name"], "Spring film");
    // Two tabs on the same version: the second is told, and nothing of it is saved.
    let (status, saved) = put(&w, &w.lena, &id, body(1, "Tab one")).await;
    assert_eq!((status, &saved["version"]), (StatusCode::OK, &json!(2)));
    let (status, e) = put(&w, &w.lena, &id, body(1, "Tab two")).await;
    assert_eq!(
        (status, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("draft_changed"))
    );
    let now = opened(&w, &id).await;
    assert_eq!(now["draft"]["name"], "Tab one");
    // A mark is kept only while the part holds what the helper put there.
    let body = json!({
        "version": 2, "draft": { "name": "Tab one" },
        "helper_fields": ["name", "round_limit", "nonsense", "milestones[1].people", "milestones[x]"]
    });
    let (status, _) = put(&w, &w.lena, &id, body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        opened(&w, &id).await["helper_fields"],
        json!(["milestones[1].people"])
    );
    let huge = json!({ "version": 3, "draft": { "brief_note": "x".repeat(200_000) } });
    let (status, _) = put(&w, &w.lena, &id, huge).await;
    assert!(status.is_client_error(), "{status}");
    assert_eq!(opened(&w, &id).await["version"], 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_save_while_the_helper_works_loses_neither_side(pool: PgPool) {
    let w = world(pool).await;
    let (first, id) = first_draft(&w).await;
    let n = w.h.gemini.requests().len();
    w.h.gemini.push(drafts(json!({
        "name": "The helper's name",
        "delivery_date": "2027-03-05",
        "milestone_changes": [
            { "milestone": "Layout review", "add_people": ["Neha Kapoor"] },
            { "action": "add", "milestone": "Lighting" }
        ]
    })));
    // Its words take a while: the person renames the project and adds a person meanwhile.
    w.h.gemini
        .push_slow(say("Changed."), Duration::from_millis(1500));
    let message = chat(
        &w.h,
        &w.lena,
        asked(
            "Rename it and deliver 5 March 2027",
            first["history"].clone(),
        ),
    );
    let edit = async {
        while w.h.gemini.requests().len() < n + 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        save(&w, &id, |d| {
            d["name"] = json!("My name");
            d["round_limit"] = json!(5);
            d["assignments"]
                .as_array_mut()
                .unwrap()
                .push(json!({ "row": 2, "people": [w.lena_id.as_uuid()] }));
        })
        .await
    };
    let ((status, body), saved) = tokio::join!(message, edit);
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(saved["version"], 2);
    assert_eq!(body["draft"]["id"], id);
    let now = opened(&w, &id).await;
    assert_eq!(now["version"], 3);
    // Both sides are there; where both changed the name, the person's stays and it is said.
    assert_eq!(now["draft"]["name"], "My name");
    assert_eq!(now["draft"]["round_limit"], 5);
    assert_eq!(now["draft"]["delivery_date"], "2027-03-05");
    assert_eq!(
        names(&now),
        [
            row("Modelling", &["Asha Rao"]),
            row("Layout review", &["Neha Kapoor"]),
            row("Lighting", &[]),
            row("Final delivery", &["Lena Fernandes"])
        ]
    );
    assert_eq!(
        now["notes"],
        json!([{ "code": "changed_meanwhile", "field": "name", "given": "name" }])
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn what_the_person_added_meanwhile_is_not_cleared(pool: PgPool) {
    let w = world(pool).await;
    let (first, id) = first_draft(&w).await;
    let n = w.h.gemini.requests().len();
    w.h.gemini
        .push(drafts(json!({ "clear": ["client_people", "people"] })));
    w.h.gemini
        .push_slow(say("Cleared."), Duration::from_millis(1500));
    let message = chat(
        &w.h,
        &w.lena,
        asked("Take everyone off", first["history"].clone()),
    );
    let edit = async {
        while w.h.gemini.requests().len() < n + 2 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        save(&w, &id, |d| {
            let dev = json!({ "name": "Dev Shah", "contact": "+91 98765 43210" });
            d["client_people"].as_array_mut().unwrap().push(dev);
            let lena = json!({ "row": 1, "people": [w.lena_id.as_uuid()] });
            d["assignments"].as_array_mut().unwrap().push(lena);
        })
        .await
    };
    let ((status, body), _) = tokio::join!(message, edit);
    assert_eq!(status, StatusCode::OK, "{body}");
    let now = opened(&w, &id).await;
    let clients = now["draft"]["client_people"].as_array().unwrap();
    assert_eq!(clients.len(), 1, "{now}");
    assert_eq!(clients[0]["name"], "Dev Shah");
    assert_eq!(names(&now)[0], row("Modelling", &[]));
    assert_eq!(names(&now)[1], row("Layout review", &["Lena Fernandes"]));
    assert_eq!(
        codes(&now["notes"]),
        ["changed_meanwhile", "changed_meanwhile"]
    );
}

/// People are kept by their row's place, so a draft with people on it names its template: the
/// studio's usual one changing does not move them to other milestones.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_stay_on_their_milestones_when_the_usual_template_changes(pool: PgPool) {
    let w = world(pool).await;
    let res =
        w.h.call(
            Method::POST,
            "/api/templates",
            Some(&w.lena),
            Some(json!({ "name": "Short social", "items": [
                { "name": "Animation", "kind": "internal", "length_days": 4 },
                { "name": "Final delivery", "kind": "delivery", "length_days": 1 }
            ]})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let used = async |name: &str| {
        sqlx::query(
            "update app.milestone_templates set last_used_at = clock_timestamp() where name = $1",
        )
        .bind(name)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    };
    used("Product film").await;
    let mut args = kestrel_args();
    args.as_object_mut().unwrap().remove("template");
    w.h.gemini.push(drafts(args));
    w.h.gemini.push(say("Drafted."));
    let (_, first) = chat(&w.h, &w.lena, asked(KESTREL, json!([]))).await;
    let id = first["draft"]["id"].as_str().unwrap().to_string();
    used("Short social").await;
    follow_up(&w, &first, "two rounds", json!({ "round_limit": 2 })).await;
    let now = opened(&w, &id).await;
    assert_eq!(names(&now)[0], row("Modelling", &["Asha Rao"]), "{now}");
    let marks = now["helper_fields"].as_array().unwrap();
    assert!(!marks.contains(&json!("template_id")), "nobody named it");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_listed_plan_has_one_final_delivery_on_the_delivery_date(pool: PgPool) {
    let w = world(pool).await;
    w.h.gemini.push(drafts(json!({
        "company": "Kestrel Foods", "name": "Stills",
        "milestones": [
            { "name": "Modelling", "people": ["Asha"] },
            { "name": "Delivery of stills" },
            { "name": "Final delivery", "end": "2027-02-26" }
        ]
    })));
    w.h.gemini.push(say("Drafted."));
    let (_, body) = chat(
        &w.h,
        &w.lena,
        asked("Stills for Kestrel, final delivery 26 Feb 2027", json!([])),
    )
    .await;
    let id = body["draft"]["id"].as_str().unwrap().to_string();
    let now = opened(&w, &id).await;
    let kinds: Vec<&str> = now["draft"]["milestones"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["internal", "internal", "delivery"]);
    assert_eq!(now["draft"]["delivery_date"], "2027-02-26");
    assert_eq!(now["preview"]["ready"], true, "{now}");
    // The delivery date moves it.
    follow_up(
        &w,
        &body,
        "deliver 5 March",
        json!({ "delivery_date": "2027-03-05" }),
    )
    .await;
    let now = opened(&w, &id).await;
    assert_eq!(now["preview"]["ready"], true, "{now}");
    assert_eq!(now["preview"]["plan"][2]["end"], "2027-03-05");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_projects_in_one_message_are_not_both_said_to_be_made(pool: PgPool) {
    let w = world(pool).await;
    let one = json!({ "company": "Kestrel Foods", "name": "Spring film" });
    let two = json!({ "new_project": true, "company": "Kestrel Foods", "name": "Autumn film" });
    w.h.gemini.push(drafts(one));
    w.h.gemini.push(drafts(two));
    w.h.gemini.push(say("Spring film is drafted. Autumn next?"));
    let (_, body) = chat(
        &w.h,
        &w.lena,
        asked(
            "Set up Spring film and Autumn film for Kestrel Foods",
            json!([]),
        ),
    )
    .await;
    let told = results(&w.h.gemini.requests()[2], "draft_project");
    assert_eq!(told[1]["error"], "one_project_per_message");
    let id = body["draft"]["id"].as_str().unwrap().to_string();
    assert_eq!(opened(&w, &id).await["draft"]["name"], "Spring film");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_page_begun_by_hand_is_what_the_helper_goes_on_from(pool: PgPool) {
    let w = world(pool).await;
    let company: Uuid = sqlx::query_scalar("select id from app.companies where name = $1")
        .bind("Kestrel Foods")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    let uri = format!("{DRAFTS}/store");
    let typed = json!({ "draft": {
        "company": { "id": company }, "name": "By hand",
        "client_people": [{ "name": "Riya Shah", "contact": "riya@kestrel.example" }]
    }});
    let res =
        w.h.call(Method::POST, &uri, Some(&w.lena), Some(typed.clone()))
            .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let id = body_json(res).await["id"].as_str().unwrap().to_string();
    let res =
        w.h.call(Method::POST, &uri, Some(&w.limited), Some(typed))
            .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    let n = w.h.gemini.requests().len();
    w.h.gemini.push(drafts(
        json!({ "company": "kestrel foods", "delivery_date": "2027-02-26" }),
    ));
    w.h.gemini.push(say("Filled in."));
    let (status, body) = chat(
        &w.h,
        &w.lena,
        json!({
            "context": { "route": "/projects/new", "title": "New project", "guides": [], "draftId": id },
            "flow": "draft", "history": [], "text": "For Kestrel Foods, deliver 26 Feb 2027",
        }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["draft"]["id"], id);
    assert_eq!(body["draft"]["ready"], true, "{body}");
    let now = opened(&w, &id).await;
    assert_eq!(now["draft"]["name"], "By hand");
    // The company picked from the list stays the one picked.
    assert_eq!(now["draft"]["company"], json!({ "id": company }));
    assert_eq!(now["helper_fields"], json!(["delivery_date"]));
    // The model was told of it, as the record just before the message.
    let req = &w.h.gemini.requests()[n];
    let record = req.history.iter().rev().nth(1);
    assert!(
        matches!(record, Some(Message::Model(t)) if t.contains("the open draft") && t.contains("By hand")),
        "{record:?}"
    );
    assert!(!all_text(req).contains("riya@"));
    // Someone else's draft named as the one on screen is nothing to them.
    w.h.gemini.push(say("Hello."));
    let mut ask = asked("Hi", json!([]));
    ask["context"]["draftId"] = json!(id);
    let n = w.h.gemini.requests().len();
    let (status, _) = chat(&w.h, &w.leo, ask).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!all_text(&w.h.gemini.requests()[n]).contains("By hand"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_tabs_pressing_create_make_one_project(pool: PgPool) {
    let w = world(pool).await;
    let (_, id) = first_draft(&w).await;
    let mut one = opened(&w, &id).await["draft"].clone();
    one["client_people"] = json!([]);
    let mut two = one.clone();
    two["name"] = json!("The other tab");
    let create = |d: Value| w.h.call(Method::POST, DRAFTS, Some(&w.lena), Some(d));
    let (a, b) = tokio::join!(create(one), create(two));
    let mut said = [a.status(), b.status()];
    said.sort();
    assert_eq!(
        said,
        [StatusCode::CREATED, StatusCode::UNPROCESSABLE_ENTITY]
    );
    let made: i64 = sqlx::query_scalar(
        "select count(*) from app.projects where name in ('Spring film', 'The other tab')",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(made, 1);
}
