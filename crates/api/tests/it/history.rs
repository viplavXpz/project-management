//! Plan 3B Task 7: the per-audience project history (`GET /api/projects/{id}/history`). The
//! client reads how and when a recorded decision was agreed, never who in the studio recorded
//! it; the studio reads the recorder, named only with `people.view_artist_names`.

use crate::common::*;
use crate::record_decisions::{
    World, agreed, call, plan_uri, record_decision, request_move, world,
};
use axum::http::{Method, StatusCode};
use db::testing::{NewFile, NewVersion};
use domain::capability::Cap;
use domain::ids::ProjectId;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;

/// The client confirms the plan (Dec 1, 09:00Z), the studio records the client's approval of a
/// move agreed on Nov 30 (10:00Z), and the studio releases a final (11:00Z).
async fn scenario(w: &World) {
    let (status, _) = call(w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        w,
        Method::POST,
        &plan_uri(w.p1, "/confirm"),
        &w.riya_s,
        Some(json!({ "version": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    w.h.clock.set(t0() + chrono::Duration::hours(1));
    let moved = request_move(w, w.p1, w.review, "2026-12-12").await;
    let (status, _) = record_decision(
        w,
        &moved,
        &w.lena_s,
        true,
        agreed("Riya agreed on the call"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    w.h.clock.set(t0() + chrono::Duration::hours(2));
    let slot =
        w.h.studio
            .slot(w.delivery, 1, "Master 4K", w.lena)
            .await
            .unwrap();
    let file =
        w.h.studio
            .file(NewFile::ready(
                w.p1,
                "final",
                "KES_master_lena_FINAL.mp4",
                w.lena,
            ))
            .await
            .unwrap();
    let version =
        w.h.studio
            .version(NewVersion {
                kind: "final",
                items: &[(slot, file)],
                ..NewVersion::internal(w.delivery, 1, w.lena)
            })
            .await
            .unwrap();
    // Plan 4 D23: releasable once the final review is approved (and a plan confirmed).
    w.h.studio.ready_to_release(w.p1, w.lena).await.unwrap();
    let (status, body) = call(
        w,
        Method::POST,
        &format!("/api/projects/{}/versions/{version}/release", w.p1),
        &w.lena_s,
        None,
    )
    .await;
    assert!(status.is_success(), "{status} {body}");
}

async fn history(w: &World, p: ProjectId, s: &str) -> (StatusCode, Value) {
    call(
        w,
        Method::GET,
        &format!("/api/projects/{p}/history"),
        s,
        None,
    )
    .await
}

fn keys(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(map) => {
            for (k, v) in map {
                out.push(k.clone());
                keys(v, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|v| keys(v, out)),
        _ => {}
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_history_says_recorded_by_the_studio(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w).await;
    let (status, list) = history(&w, w.p1, &w.riya_s).await;
    assert_eq!(status, StatusCode::OK);
    let list = list.as_array().unwrap().clone();
    let kinds: Vec<&str> = list.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    // Newest day first: the release and the confirmation happened on Dec 1, the recorded
    // approval on the day it was agreed (Nov 30).
    assert_eq!(
        kinds,
        vec!["finals_released", "plan_confirmed", "date_change_approved"]
    );

    let released = &list[0];
    assert_eq!(released["by"], json!({ "side": "studio" }));
    assert_eq!(released["happened_on"], "2026-12-01");
    assert!(released.get("on_behalf").is_none());
    assert_eq!(released["facts"]["client_number"], 1);

    let confirmed = &list[1];
    // The reader's own act says "you" on the client's page (UX review 11.5).
    assert_eq!(
        confirmed["by"],
        json!({ "side": "client", "name": "Riya", "by_you": true })
    );
    assert_eq!(confirmed["facts"], json!({ "version": 1 }));
    assert_eq!(confirmed["at"], "2026-12-01T09:00:00Z");
    assert!(confirmed.get("on_behalf").is_none());

    let approved = &list[2];
    assert_eq!(approved["by"], json!({ "side": "studio" }));
    assert_eq!(approved["happened_on"], "2026-11-30");
    assert_eq!(
        approved["on_behalf"],
        json!({ "via": "call", "agreed_on": "2026-11-30", "note": "Riya agreed on the call" })
    );
    assert_eq!(
        approved["facts"],
        json!({ "change_kind": "move", "milestone_name": "Layout review", "from": "2026-12-10", "to": "2026-12-12", "reason": "Assets arrived late" })
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_history_keys_have_no_studio_identity(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w).await;
    let (status, list) = history(&w, w.p1, &w.riya_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 3);
    let mut all = Vec::new();
    keys(&list, &mut all);
    for banned in [
        "recorded_by",
        "recorded_at",
        "actor_id",
        "actor",
        "on_behalf_id",
        "user_id",
        "subject_id",
        "actor_name",
    ] {
        assert!(
            !all.iter().any(|k| k == banned),
            "client key {banned}: {list}"
        );
    }
    let text = list.to_string();
    for studio in [
        w.lena.to_string(),
        w.asha.to_string(),
        w.arun.to_string(),
        "Lena".to_string(),
        "Asha".to_string(),
        "Arun".to_string(),
        "KES_master".to_string(),
    ] {
        assert!(!text.contains(&studio), "{studio} in {text}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_history_names_the_recorder_with_the_capability(pool: PgPool) {
    let w = world(pool).await;
    scenario(&w).await;
    let (status, list) = history(&w, w.p1, &w.lena_s).await;
    assert_eq!(status, StatusCode::OK);
    let approved = &list[2];
    assert_eq!(approved["kind"], "date_change_approved");
    assert_eq!(
        approved["by"],
        json!({ "user_id": w.lena.to_string(), "name": "Lena" })
    );
    assert_eq!(approved["on_behalf"]["recorded_by"]["name"], "Lena");
    assert_eq!(approved["on_behalf"]["recorded_at"], "2026-12-01T10:00:00Z");
    assert_eq!(approved["on_behalf"]["note"], "Riya agreed on the call");
    assert_eq!(
        list[1]["by"],
        json!({ "user_id": w.riya.to_string(), "name": "Riya" })
    );
    assert_eq!(list[0]["by"]["name"], "Lena");

    // Without people.view_artist_names, studio people are "Studio"; client people keep names.
    let role =
        w.h.studio
            .role(
                Side::Studio,
                "Observer",
                Some(ProjectScope::All),
                &[Cap::ProjectView],
            )
            .await
            .unwrap();
    let olu =
        w.h.studio
            .staff("Olu", "olu@xperie.nz", role)
            .await
            .unwrap();
    let olu_s = w.h.session_for(olu).await;
    let (status, list) = history(&w, w.p1, &olu_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list[2]["by"]["name"], "Studio");
    assert_eq!(list[2]["on_behalf"]["recorded_by"]["name"], "Studio");
    assert_eq!(list[0]["by"]["name"], "Studio");
    assert_eq!(list[1]["by"]["name"], "Riya");
    assert!(!list.to_string().contains("Lena"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn other_project_history_is_404(pool: PgPool) {
    let w = world(pool).await;
    let not_found = (StatusCode::NOT_FOUND, json!({ "error": "not_found" }));
    assert_eq!(history(&w, ProjectId::new(), &w.riya_s).await, not_found);
    // Riya is not a member of P2; Arun is not assigned to it.
    assert_eq!(history(&w, w.p2, &w.riya_s).await, not_found);
    assert_eq!(history(&w, w.p2, &w.arun_s).await, not_found);
    let (status, list) = history(&w, w.p1, &w.riya_s).await;
    assert_eq!((status, list), (StatusCode::OK, json!([])));
}
