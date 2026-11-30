//! Plan 3B gate fixes over HTTP: a second record for one decision is a 409 (S-2), recording
//! from Draft needs `plan.send` (C-2) and matches the names and order the Lead saw (C-6), the
//! agreed day may be up to a year before the project (P-1), studio ids stay hidden with the
//! names (S-5), the history pages back (C-8) and carries the recorded day (P-4) and the reason
//! (P-5), versions name milestones as the client was shown them (P-6), and the people screens
//! say who is the last one able to decide (C-11, C-1).

use crate::record_decisions::{
    World, agreed, call, p1_dates, plan_uri, record_confirmation, record_decision, request_move,
    world,
};
use axum::http::{Method, StatusCode};
use db::testing::{MemberStatus, NewVersion};
use domain::capability::Cap;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

async fn send(w: &World, p: domain::ids::ProjectId) {
    let (status, body) = call(w, Method::POST, &plan_uri(p, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

async fn history(
    w: &World,
    p: domain::ids::ProjectId,
    s: &str,
    query: &str,
) -> (StatusCode, Value) {
    call(
        w,
        Method::GET,
        &format!("/api/projects/{p}/history{query}"),
        s,
        None,
    )
    .await
}

/// A studio user with a custom role holding exactly `caps` on every project.
async fn staff_with(w: &World, name: &str, caps: &[Cap]) -> String {
    let role =
        w.h.studio
            .role(Side::Studio, name, Some(ProjectScope::All), caps)
            .await
            .unwrap();
    let user =
        w.h.studio
            .staff(name, &format!("{}@xperie.nz", name.to_lowercase()), role)
            .await
            .unwrap();
    w.h.session_for(user).await
}

// ------------------------------------------------------------------------------------ S-2

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_record_for_one_decision_is_409(pool: PgPool) {
    let w = world(pool).await;
    send(&w, w.p1).await;
    let snapshot: Uuid =
        sqlx::query_scalar("select id from app.plan_snapshots where status = 'sent'")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    // A stray record for the sent snapshot (written outside the API).
    w.h.studio
        .on_behalf(
            w.p1,
            "plan_confirmation",
            snapshot,
            "call",
            crate::record_decisions::d(11, 30),
            "stray",
            w.lena,
        )
        .await
        .unwrap();
    let (status, body) = record_confirmation(
        &w,
        w.p1,
        &w.lena_s,
        json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed("Agreed on the call") }),
    )
    .await;
    assert_eq!(
        (status, body),
        (StatusCode::CONFLICT, json!({ "error": "already_recorded" }))
    );
}

// ------------------------------------------------------------------------------- C-2, C-6

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recording_from_draft_needs_plan_send(pool: PgPool) {
    let w = world(pool).await;
    let recorder = staff_with(&w, "Rec", &[Cap::ProjectView, Cap::ClientDecisionRecord]).await;
    let body = json!({ "dates": p1_dates(&w), "agreed": agreed("Agreed on the call") });
    let (status, out) = record_confirmation(&w, w.p1, &recorder, body.clone()).await;
    assert_eq!(
        (status, out),
        (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
    );
    // From Sent the record capability is enough.
    send(&w, w.p1).await;
    let (status, out) = record_confirmation(
        &w,
        w.p1,
        &recorder,
        json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed("Agreed on the call") }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recording_from_draft_checks_names_and_order(pool: PgPool) {
    let w = world(pool).await;
    let named = |review: &str| {
        json!([
            { "milestone_id": w.review.as_uuid(), "due_date": "2026-12-10", "name": review },
            { "milestone_id": w.delivery.as_uuid(), "due_date": "2026-12-15", "name": "Final delivery" },
        ])
    };
    let mut reversed = p1_dates(&w);
    reversed.as_array_mut().unwrap().reverse();
    for dates in [named("Layout check"), reversed] {
        let (status, out) = record_confirmation(
            &w,
            w.p1,
            &w.lena_s,
            json!({ "dates": dates, "agreed": agreed("Agreed on the call") }),
        )
        .await;
        assert_eq!(
            (status, out),
            (StatusCode::CONFLICT, json!({ "error": "plan_changed" }))
        );
    }
    let (status, out) = record_confirmation(
        &w,
        w.p1,
        &w.lena_s,
        json!({ "dates": named("Layout review"), "agreed": agreed("Agreed on the call") }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{out}");
}

// ------------------------------------------------------------------------------------ P-1

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn agreed_day_may_be_up_to_a_year_before_the_project(pool: PgPool) {
    let w = world(pool).await;
    send(&w, w.p1).await;
    let body = |day: &str| {
        json!({ "version": 1, "dates": p1_dates(&w),
                "agreed": { "via": "email", "agreed_on": day, "note": "Carried over" } })
    };
    // The projects were created on 2026-11-01 (IST); today is 2026-12-01.
    for (day, code) in [
        ("2025-10-31", "agreed_too_long_ago"),
        ("2026-12-02", "agreed_in_future"),
    ] {
        let (status, out) = record_confirmation(&w, w.p1, &w.lena_s, body(day)).await;
        assert_eq!(
            (status, out),
            (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code })),
            "{day}"
        );
    }
    let (status, out) = record_confirmation(&w, w.p1, &w.lena_s, body("2025-11-01")).await;
    assert_eq!(status, StatusCode::OK, "{out}");
}

// ------------------------------------------------------------------------- S-5, P-4, P-5, C-8

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn history_hides_studio_ids_with_names_and_tells_when_recorded(pool: PgPool) {
    let w = world(pool).await;
    send(&w, w.p1).await;
    let (status, _) = call(
        &w,
        Method::POST,
        &plan_uri(w.p1, "/confirm"),
        &w.riya_s,
        Some(json!({ "version": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let moved = request_move(&w, w.p1, w.review, "2026-12-12").await;
    let (status, _) = record_decision(&w, &moved, &w.lena_s, true, agreed("Riya agreed")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The client: the recorded day next to the agreed day, and the studio's reason (P-4, P-5).
    let (status, list) = history(&w, w.p1, &w.riya_s, "").await;
    assert_eq!(status, StatusCode::OK);
    let approved = list
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "date_change_approved")
        .unwrap_or_else(|| panic!("{list}"));
    assert_eq!(approved["happened_on"], "2026-11-30");
    assert_eq!(approved["at"], "2026-12-01T09:00:00Z");
    assert_eq!(approved["facts"]["reason"], "Assets arrived late");
    let confirmed = list
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "plan_confirmed")
        .unwrap();
    assert_eq!(confirmed["happened_on"], "2026-12-01");

    // A studio viewer without people.view_artist_names: "Studio", and no id (S-5).
    let olu = staff_with(&w, "Olu", &[Cap::ProjectView]).await;
    let (status, list) = history(&w, w.p1, &olu, "").await;
    assert_eq!(status, StatusCode::OK);
    let approved = list
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "date_change_approved")
        .unwrap();
    assert_eq!(approved["by"], json!({ "name": "Studio" }));
    assert_eq!(
        approved["on_behalf"]["recorded_by"],
        json!({ "name": "Studio" })
    );
    assert_eq!(approved["at"], "2026-12-01T09:00:00Z");
    assert!(!list.to_string().contains(&w.lena.to_string()), "{list}");
    // Client people keep their id and name.
    let confirmed = list
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "plan_confirmed")
        .unwrap();
    assert_eq!(
        confirmed["by"],
        json!({ "user_id": w.riya.to_string(), "name": "Riya" })
    );
    // The same rule on the date-change list (decided_by) of that viewer.
    let (_, changes) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/date-changes", w.p1),
        &olu,
        None,
    )
    .await;
    assert_eq!(
        changes[0]["decided_by"],
        json!({ "name": "Studio" }),
        "{changes}"
    );
    assert_eq!(
        changes[0]["on_behalf"]["recorded_by"],
        json!({ "name": "Studio" }),
        "{changes}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn history_pages_with_a_cursor(pool: PgPool) {
    let w = world(pool).await;
    let version =
        w.h.studio
            .version(NewVersion::internal(w.delivery, 1, w.lena))
            .await
            .unwrap();
    // 205 releases, one a minute (written by the owner).
    sqlx::query(
        "insert into app.project_history (studio_id, project_id, kind, at, happened_on, \
         actor_side, actor_id, subject_id, facts) \
         select p.studio_id, p.id, 'finals_released', \
                timestamptz '2026-11-20 00:00Z' + make_interval(mins => n), '2026-11-20', \
                'studio', $2, $3, jsonb_build_object('client_number', n) \
         from app.projects p, generate_series(1, 205) n where p.id = $1",
    )
    .bind(w.p1.as_uuid())
    .bind(w.lena.as_uuid())
    .bind(version)
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let (status, first) = history(&w, w.p1, &w.riya_s, "").await;
    assert_eq!(status, StatusCode::OK);
    let first = first.as_array().unwrap().clone();
    assert_eq!(first.len(), 200);
    assert_eq!(first[0]["facts"]["client_number"], 205);
    let last = first[199]["id"].as_str().unwrap();
    let (status, rest) = history(&w, w.p1, &w.riya_s, &format!("?before={last}")).await;
    assert_eq!(status, StatusCode::OK);
    let numbers: Vec<i64> = rest
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["facts"]["client_number"].as_i64().unwrap())
        .collect();
    assert_eq!(numbers, vec![5, 4, 3, 2, 1]);
    // A cursor that is not an entry of this project.
    let (status, _) = history(&w, w.p1, &w.riya_s, &format!("?before={}", Uuid::now_v7())).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = history(&w, w.p1, &w.riya_s, "?before=nope").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

// ------------------------------------------------------------------------------------ P-6

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_versions_use_the_name_the_client_was_shown(pool: PgPool) {
    let w = world(pool).await;
    send(&w, w.p1).await;
    w.h.studio
        .version(NewVersion {
            shared_as: Some(1),
            ..NewVersion::internal(w.review, 1, w.lena)
        })
        .await
        .unwrap();
    // A rename the studio has not sent yet stays hidden from the client, in the list and the
    // page, as on the client's plan.
    sqlx::query("update app.milestones set name = 'Look review' where id = $1")
        .bind(w.review.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let (_, list) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/versions", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(list[0]["milestone_name"], "Layout review", "{list}");
    let id = list[0]["id"].as_str().unwrap();
    let (_, one) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/versions/{id}", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(one["milestone_name"], "Layout review");
    let (_, plan) = call(&w, Method::GET, &plan_uri(w.p1, ""), &w.riya_s, None).await;
    assert!(plan.to_string().contains("Layout review"));
}

// ------------------------------------------------------------------------------- C-11, C-1

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_screens_name_the_last_decider(pool: PgPool) {
    let w = world(pool).await;
    let people = async |s: &str| -> Value {
        let (status, body) = call(
            &w,
            Method::GET,
            &format!("/api/projects/{}/people", w.p1),
            s,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    };
    let riya_row = |body: &Value| -> Value {
        body["people"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "Riya")
            .cloned()
            .unwrap_or_else(|| panic!("{body}"))
    };
    let admin_riya = async || -> Value {
        let (status, body) = call(&w, Method::GET, "/api/admin/users", &w.asha_s, None).await;
        assert_eq!(status, StatusCode::OK);
        body.as_array()
            .unwrap()
            .iter()
            .find(|u| u["display_name"] == "Riya")
            .cloned()
            .unwrap()
    };
    // Nothing waits: nobody is the last decider.
    assert_eq!(riya_row(&people(&w.lena_s).await)["last_decider"], false);
    assert!(
        admin_riya()
            .await
            .get("projects_left_without_decider")
            .is_none()
    );

    // A sent plan waits for Riya alone.
    send(&w, w.p1).await;
    assert_eq!(riya_row(&people(&w.lena_s).await)["last_decider"], true);
    assert_eq!(
        admin_riya().await["projects_left_without_decider"],
        json!(["Alpha"])
    );

    // Once confirmed, a pending date change waits for a `date_change.decide` holder.
    let (status, _) = call(
        &w,
        Method::POST,
        &plan_uri(w.p1, "/confirm"),
        &w.riya_s,
        Some(json!({ "version": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(riya_row(&people(&w.lena_s).await)["last_decider"], false);
    request_move(&w, w.p1, w.review, "2026-12-12").await;
    assert_eq!(riya_row(&people(&w.lena_s).await)["last_decider"], true);
    assert_eq!(
        admin_riya().await["projects_left_without_decider"],
        json!(["Alpha"])
    );

    // A second person who can decide: neither is the last one.
    let dev =
        w.h.studio
            .client(w.company, "Dev", "dev@kestrel.com")
            .await
            .unwrap();
    w.h.studio
        .member(w.p1, dev, Some(w.h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let body = people(&w.lena_s).await;
    assert_eq!(riya_row(&body)["last_decider"], false);
    assert!(
        admin_riya()
            .await
            .get("projects_left_without_decider")
            .is_none()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivating_the_last_decider_answers_with_a_notice(pool: PgPool) {
    let w = world(pool).await;
    send(&w, w.p1).await;
    let (status, body) = call(
        &w,
        Method::PATCH,
        &format!("/api/admin/users/{}", w.riya),
        &w.asha_s,
        Some(json!({ "status": "deactivated" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"], "deactivated");
    assert_eq!(
        body["notices"],
        json!([{ "code": "no_client_confirmer", "projects": ["Alpha"] }])
    );
    // Nothing waits on anyone else: no notice.
    let (status, body) = call(
        &w,
        Method::PATCH,
        &format!("/api/admin/users/{}", w.arun),
        &w.asha_s,
        Some(json!({ "status": "deactivated" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("notices").is_none(), "{body}");
}
