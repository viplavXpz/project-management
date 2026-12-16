//! Plan 6 S3: where things stand on `GET /api/projects/{id}/progress` (next from us, latest
//! seen, withdrawn finals, the recent five) and the history behind "See all history". On the
//! small client-home world (`db::testing_client_home`), a `FixedClock` at Tue 2026-12-01 09:00
//! UTC.

use axum::http::StatusCode;
use chrono::Duration;
use db::testing::MemberStatus;
use db::testing_client_home::{SmallWorld, small, step};
use domain::clock::Clock;
use domain::ids::ProjectId;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

struct World {
    h: Harness,
    w: SmallWorld,
    riya: String,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let w = small(&h.studio, &h.db.app, h.clock.now()).await.unwrap();
    World {
        riya: h.session_for(w.riya).await,
        w,
        h,
    }
}

impl World {
    async fn get_as(&self, session: &str, uri: &str) -> (StatusCode, Value) {
        let res = self
            .h
            .get(uri, Some(&format!("xp_session={session}")))
            .await;
        (res.status(), body_json(res).await)
    }

    async fn progress(&self, project: ProjectId) -> Value {
        let (status, body) = self
            .get_as(&self.riya, &format!("/api/projects/{project}/progress"))
            .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn step(&self, name: &str) {
        step(&self.h.db.app, &self.w, name, self.h.clock.now())
            .await
            .unwrap();
    }

    /// Add history entries to `project` until it has `total` (all by Riya, long ago).
    async fn fill_history(&self, project: ProjectId, total: usize) {
        let have: i64 =
            sqlx::query_scalar("select count(*) from app.project_history where project_id = $1")
                .bind(project.as_uuid())
                .fetch_one(&self.h.db.admin)
                .await
                .unwrap();
        let have = usize::try_from(have).unwrap();
        assert!(have <= total, "{have} entries already, wanted {total}");
        for n in 0..(total - have) {
            let back = 400 + i64::try_from(n).unwrap();
            self.h
                .studio
                .history_row(
                    project,
                    "plan_confirmed",
                    "client",
                    Some(self.w.riya),
                    None,
                    uuid::Uuid::now_v7(),
                    self.w.today - Duration::days(back),
                    json!({"version": n + 1, "actor_name": "Riya"}),
                )
                .await
                .unwrap();
        }
    }
}

fn entries(body: &Value) -> &Vec<Value> {
    body["recent_history"].as_array().unwrap()
}

/// Takes out every `added_by` that names `contact`: the one studio person a client reads by
/// name (UX review 11.1). Any other name stays, for the caller to catch.
fn strip_added_by(v: &mut Value, contact: &str) {
    match v {
        Value::Object(o) => {
            if o.get("added_by") == Some(&json!(contact)) {
                o.remove("added_by");
            }
            o.values_mut().for_each(|x| strip_added_by(x, contact));
        }
        Value::Array(a) => a.iter_mut().for_each(|x| strip_added_by(x, contact)),
        _ => {}
    }
}

/// The history with the reader's own "by you" mark left out (UX review 11.5).
fn without_by_you(v: &Value) -> Value {
    let mut v = v.clone();
    for e in v.as_array_mut().unwrap() {
        if let Some(by) = e.get_mut("by").and_then(Value::as_object_mut) {
            by.remove("by_you");
        }
    }
    v
}

fn ids(v: &Value) -> Vec<Value> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].clone())
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recent_five_then_more(pool: PgPool) {
    let w = world(pool).await;
    // Epsilon has no history of its own: exactly five entries, then six.
    w.fill_history(w.w.epsilon, 5).await;
    let body = w.progress(w.w.epsilon).await;
    assert_eq!(entries(&body).len(), 5);
    assert_eq!(body["history_more"], json!(false));
    w.fill_history(w.w.epsilon, 6).await;
    let body = w.progress(w.w.epsilon).await;
    assert_eq!(entries(&body).len(), 5, "only the newest five");
    assert_eq!(body["history_more"], json!(true));
    // The five are the newest five of the full history, in its order.
    let (status, all) = w
        .get_as(&w.riya, &format!("/api/projects/{}/history", w.w.epsilon))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(all.as_array().unwrap().len(), 6);
    assert_eq!(ids(&all)[..5], ids(&body["recent_history"])[..]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_entry_in_recent_carries_on_behalf_without_recorder(pool: PgPool) {
    let w = world(pool).await;
    w.step("record_approval").await;
    let body = w.progress(w.w.alpha).await;
    let first = &entries(&body)[0];
    assert_eq!(first["kind"], json!("version_approved"));
    assert_eq!(first["by"], json!({"side": "studio"}));
    let behalf = first["on_behalf"]
        .as_object()
        .expect("recorded for the client");
    let mut keys: Vec<&str> = behalf.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, vec!["agreed_on", "note", "via"], "no recorder");
    assert_eq!(behalf["via"], json!("call"));
    assert_eq!(behalf["note"], json!("Agreed on the review call."));
    // UX review 11.1: the client always sees a studio person (here Lena, who started the
    // project), and may read that it was she who wrote the answer down. No other studio person
    // is named, and no studio person is identified, anywhere in the response.
    assert_eq!(body["contact"]["name"], json!("Lena"));
    let mut rest = body.clone();
    rest.as_object_mut().unwrap().remove("contact");
    strip_added_by(&mut rest, "Lena");
    let text = rest.to_string();
    let studio: Vec<uuid::Uuid> =
        sqlx::query_scalar("select id from app.users where side = 'studio'")
            .fetch_all(&w.h.db.admin)
            .await
            .unwrap();
    for id in studio {
        assert!(!text.contains(&id.to_string()), "studio id {id} in {text}");
    }
    assert!(!text.contains("Lena"), "{text}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdrawn_finals_listed_with_reason_no_name(pool: PgPool) {
    let w = world(pool).await;
    let body = w.progress(w.w.beta).await;
    let finals = body["withdrawn_finals"].as_array().unwrap();
    assert_eq!(finals.len(), 1, "{body}");
    assert_eq!(finals[0]["client_number"], json!(1));
    assert_eq!(
        finals[0]["reason"],
        json!("The colour grade was wrong; a corrected master follows.")
    );
    assert_eq!(
        finals[0]["withdrawn_on"],
        json!(w.w.today - Duration::days(1))
    );
    let mut keys: Vec<&str> = finals[0]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert!(
        keys == vec!["client_number", "reason", "withdrawn_on"]
            || keys == vec!["client_number", "label", "reason", "withdrawn_on"],
        "{keys:?}"
    );
    // Never who took it back (the client's studio contact, UX review 11.1, is named only as that).
    assert!(!finals[0].to_string().contains("Lena"));
    let mut rest = body.clone();
    rest.as_object_mut().unwrap().remove("contact");
    strip_added_by(&mut rest, "Lena");
    assert!(!rest.to_string().contains("Lena"), "{rest}");
    // A project with nothing taken back says so with an empty list, never a missing key.
    assert_eq!(w.progress(w.w.alpha).await["withdrawn_finals"], json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn next_from_us_follows_plan_order(pool: PgPool) {
    let w = world(pool).await;
    // Alpha: "Hero film" is with the client, so the studio's next is the extra review. It was added
    // while the delivery's move waited for the client, so it went before the delivery (CLIENT-13).
    let a = w.progress(w.w.alpha).await;
    assert_eq!(a["next_from_us"]["milestone_name"], json!("Extra review"));
    assert_eq!(a["next_from_us"]["kind"], json!("review"));
    assert_eq!(
        a["next_from_us"]["due_on"],
        json!(w.w.today + Duration::days(20))
    );
    // Only the first plan was confirmed: this one's date is not agreed yet.
    assert_eq!(a["next_from_us"]["agreed"], json!(false));
    // Beta: "Look review" is with the studio (feedback sent): the studio's turn.
    let b = w.progress(w.w.beta).await;
    assert_eq!(b["next_from_us"]["milestone_name"], json!("Look review"));
    // Epsilon: its review is with the client.
    let e = w.progress(w.w.epsilon).await;
    assert_eq!(e["next_from_us"]["milestone_name"], json!("Final delivery"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn latest_seen_waiting_and_recorded_approval(pool: PgPool) {
    let w = world(pool).await;
    let a = w.progress(w.w.alpha).await;
    let seen = &a["latest_seen"];
    assert_eq!(seen["version_id"], json!(w.w.alpha_version));
    assert_eq!(seen["client_number"], json!(1));
    assert_eq!(seen["milestone_name"], json!("Hero film"));
    assert_eq!(seen["state"], json!("with_client"));
    assert_eq!(seen["shared_on"], json!(w.w.today - Duration::days(1)));
    assert!(seen.get("on_behalf").is_none() && seen.get("approved_on").is_none());

    // Beta's newest share is "Hero review", approved on a call: recorded, agreed two days ago.
    let b = w.progress(w.w.beta).await;
    let seen = &b["latest_seen"];
    assert_eq!(seen["version_id"], json!(w.w.beta_approved));
    assert_eq!(seen["state"], json!("approved"));
    assert_eq!(seen["approved_on"], json!(w.w.today - Duration::days(2)));
    assert_eq!(
        seen["on_behalf"],
        json!({"via": "call", "agreed_on": w.w.today - Duration::days(2)})
    );

    // Recording Alpha's approval changes its line in the same read.
    w.step("record_approval").await;
    let seen = &w.progress(w.w.alpha).await["latest_seen"];
    assert_eq!(seen["state"], json!("approved"));
    assert_eq!(seen["on_behalf"]["via"], json!("call"));
    assert_eq!(seen["on_behalf"]["agreed_on"], json!(w.w.today));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invited_later_sees_full_history(pool: PgPool) {
    let w = world(pool).await;
    // Decisions recorded for the client before anyone new is invited.
    w.step("record_plan").await;
    w.step("record_approval").await;
    let (_, riya_history) = w
        .get_as(&w.riya, &format!("/api/projects/{}/history", w.w.alpha))
        .await;
    let riya_ids = ids(&riya_history);
    assert!(riya_ids.len() >= 2, "{riya_history}");

    // Nia joins Alpha afterwards, as a client lead of the same company.
    let company: uuid::Uuid =
        sqlx::query_scalar("select client_company_id from app.client_users where user_id = $1")
            .bind(w.w.riya.as_uuid())
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    let nia =
        w.h.studio
            .client(
                domain::ids::ClientCompanyId(company),
                "Nia",
                "nia@kestrel.com",
            )
            .await
            .unwrap();
    w.h.studio
        .member(
            w.w.alpha,
            nia,
            Some(w.w.roles.client_lead),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    let nia_s = w.h.session_for(nia).await;

    // Everything recorded before she joined is hers to read: the same history, entry for entry,
    // and the same recent five and standing on the project page.
    let (status, history) = w
        .get_as(&nia_s, &format!("/api/projects/{}/history", w.w.alpha))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&history), riya_ids);
    let (status, nia_progress) = w
        .get_as(&nia_s, &format!("/api/projects/{}/progress", w.w.alpha))
        .await;
    assert_eq!(status, StatusCode::OK);
    let riya_progress = w.progress(w.w.alpha).await;
    for key in ["latest_seen", "next_from_us", "needs_you"] {
        assert_eq!(nia_progress[key], riya_progress[key], "{key}");
    }
    // The same entries; only the reader's own acts say "you" (UX review 11.5), so Riya's read
    // marks hers and Nia's does not.
    assert_eq!(
        without_by_you(&nia_progress["recent_history"]),
        without_by_you(&riya_progress["recent_history"])
    );
    assert!(
        !nia_progress["recent_history"]
            .to_string()
            .contains("by_you"),
        "Nia did none of them"
    );
    let recent = entries(&nia_progress);
    assert!(
        recent
            .iter()
            .any(|e| e["kind"] == json!("version_approved") && e["on_behalf"].is_object())
    );
    assert!(
        recent
            .iter()
            .any(|e| e["kind"] == json!("plan_confirmed") && e["on_behalf"].is_object())
    );
}
