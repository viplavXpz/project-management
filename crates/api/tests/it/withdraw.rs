//! Plan 3B Task 8: withdrawing released finals (D11), the delivery shapes that carry it, and no
//! gate that assumes a client login (D8).

use axum::http::{Method, StatusCode};
use db::testing::{MemberStatus, NewFile, NewVersion, UserStatus};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;
use crate::media_access::{MediaWorld, all_keys, assert_no_internal_keys, snapshot, world};

/// A final master in an unreleased final version on the Delivery milestone: (version, file).
async fn final_master(w: &MediaWorld) -> (Uuid, Uuid) {
    // Plan 4 D23: releasable once the final review is approved (and a plan confirmed).
    w.h.studio.ready_to_release(w.p1, w.lead).await.unwrap();
    let slot =
        w.h.studio
            .slot(w.delivery_ms, 1, "Master 4K", w.lead)
            .await
            .unwrap();
    let mut f = NewFile::ready(w.p1, "final", "KES_master_arjun_FINAL.mov", w.lead);
    f.source_format = "mov";
    f.content_type = "video/quicktime";
    f.size_bytes = 4096;
    let file = w.h.studio.file(f).await.unwrap();
    let version =
        w.h.studio
            .version(NewVersion {
                kind: "final",
                items: &[(slot, file)],
                ..NewVersion::internal(w.delivery_ms, 1, w.lead)
            })
            .await
            .unwrap();
    (version, file)
}

fn version_uri(w: &MediaWorld, version: Uuid, action: &str) -> String {
    format!("/api/projects/{}/versions/{version}/{action}", w.p1)
}

async fn release(w: &MediaWorld, version: Uuid) {
    let res = w
        .call(
            Method::POST,
            &version_uri(w, version, "release"),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "release");
}

async fn withdraw(w: &MediaWorld, version: Uuid, s: &str, reason: &str) -> (StatusCode, Value) {
    let res = w
        .call(
            Method::POST,
            &version_uri(w, version, "withdraw"),
            s,
            Some(json!({ "reason": reason })),
        )
        .await;
    let status = res.status();
    let body = if status == StatusCode::NO_CONTENT {
        Value::Null
    } else {
        body_json(res).await
    };
    (status, body)
}

fn refused(code: &str) -> (StatusCode, Value) {
    (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code }))
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdraw_flow_and_audit(pool: PgPool) {
    let w = world(pool).await;
    let (version, _) = final_master(&w).await;

    // Not released yet; a review version is not a final.
    assert_eq!(
        withdraw(&w, version, &w.lead_s, "Wrong grade.").await,
        refused("not_released")
    );
    assert_eq!(
        withdraw(&w, w.shared_version, &w.lead_s, "Wrong grade.").await,
        refused("not_final")
    );

    release(&w, version).await;
    // The reason is required and at most 300 characters.
    assert_eq!(
        withdraw(&w, version, &w.lead_s, "   ").await,
        refused("withdraw_reason_required")
    );
    assert_eq!(
        withdraw(&w, version, &w.lead_s, &"x".repeat(301)).await,
        refused("withdraw_reason_too_long")
    );
    // A missing or malformed body is a bad request, and writes nothing.
    let res = w
        .call(
            Method::POST,
            &version_uri(&w, version, "withdraw"),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = w
        .call(
            Method::POST,
            &version_uri(&w, version, "withdraw"),
            &w.lead_s,
            Some(json!({ "reason": 7 })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert!(w.audit("version.withdrawn").await.is_empty());

    // Allowed on an archived project: taking something back is always possible.
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(
        withdraw(
            &w,
            version,
            &w.lead_s,
            "  Wrong colour grade, corrected files follow.  "
        )
        .await,
        (StatusCode::NO_CONTENT, Value::Null)
    );
    assert_eq!(
        withdraw(&w, version, &w.lead_s, "Again.").await,
        refused("not_released"),
        "an already withdrawn final"
    );

    let logged = w.audit("version.withdrawn").await;
    assert_eq!(logged.len(), 1);
    assert!(logged[0]["before"]["released_at"].is_string(), "{logged:?}");
    assert_eq!(logged[0]["after"]["withdrawn"], true);
    assert_eq!(
        logged[0]["after"]["reason"],
        "Wrong colour grade, corrected files follow."
    );
    let (released, withdrawn, reason, ever): (bool, bool, Option<String>, bool) = sqlx::query_as(
        "select released_at is not null, withdrawn_at is not null, withdraw_reason, ever_released \
         from app.versions where id = $1",
    )
    .bind(version)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert!(!released && withdrawn && ever);
    assert_eq!(
        reason.as_deref(),
        Some("Wrong colour grade, corrected files follow.")
    );
    let history: Vec<String> = sqlx::query_scalar(
        "select kind from app.project_history where subject_id = $1 order by at, id",
    )
    .bind(version)
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(history, ["finals_released", "finals_withdrawn"]);

    // Another project's path, and an unknown version: 404.
    let res = w
        .call(
            Method::POST,
            &format!("/api/projects/{}/versions/{version}/withdraw", w.p2),
            &w.lead_s,
            Some(json!({ "reason": "x" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let (status, _) = withdraw(&w, Uuid::now_v7(), &w.lead_s, "x").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_download_after_withdraw_is_404(pool: PgPool) {
    let w = world(pool).await;
    let (version, file) = final_master(&w).await;
    release(&w, version).await;
    let res = w
        .call(Method::POST, &w.download_uri(w.p1, file), &w.client_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);

    assert_eq!(
        withdraw(&w, version, &w.lead_s, "Wrong grade.").await.0,
        StatusCode::NO_CONTENT
    );
    let unknown = snapshot(
        w.call(
            Method::POST,
            &w.download_uri(w.p1, Uuid::now_v7()),
            &w.client_s,
            None,
        )
        .await,
    )
    .await;
    let after = snapshot(
        w.call(Method::POST, &w.download_uri(w.p1, file), &w.client_s, None)
            .await,
    )
    .await;
    assert_eq!(after, unknown, "a withdrawn master is the uniform 404");

    // The studio keeps the file and its download log.
    let res = w
        .call(Method::POST, &w.download_uri(w.p1, file), &w.lead_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let (_, studio) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.lead_s)
        .await;
    let log = studio["downloads"].as_array().unwrap();
    assert_eq!(log.len(), 2, "{studio}");
    assert_eq!(log[0]["who"], "Riya");
    assert_eq!(log[0]["side"], "client");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_manifest_after_withdraw_is_404(pool: PgPool) {
    let w = world(pool).await;
    let (version, file) = final_master(&w).await;
    release(&w, version).await;
    let (status, _) = w.get_json(&w.manifest_uri(w.p1, file), &w.client_s).await;
    assert_eq!(status, StatusCode::OK);

    assert_eq!(
        withdraw(&w, version, &w.lead_s, "Wrong grade.").await.0,
        StatusCode::NO_CONTENT
    );
    let unknown = snapshot(
        w.call(
            Method::GET,
            &w.manifest_uri(w.p1, Uuid::now_v7()),
            &w.client_s,
            None,
        )
        .await,
    )
    .await;
    let after = snapshot(
        w.call(Method::GET, &w.manifest_uri(w.p1, file), &w.client_s, None)
            .await,
    )
    .await;
    assert_eq!(after, unknown);
    let (status, _) = w.get_json(&w.manifest_uri(w.p1, file), &w.lead_s).await;
    assert_eq!(status, StatusCode::OK, "the studio still sees it");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn rerelease_keeps_client_number(pool: PgPool) {
    let w = world(pool).await;
    let (version, file) = final_master(&w).await;
    release(&w, version).await;
    assert_eq!(
        withdraw(&w, version, &w.lead_s, "Released by mistake.")
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    release(&w, version).await;

    let (_, delivery) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.client_s)
        .await;
    assert_eq!(
        delivery["finals"].as_array().unwrap().len(),
        1,
        "{delivery}"
    );
    assert_eq!(delivery["finals"][0]["client_number"], 1);
    assert_eq!(delivery["withdrawn"], json!([]), "released again");
    let res = w
        .call(Method::POST, &w.download_uri(w.p1, file), &w.client_s, None)
        .await;
    assert_eq!(res.status(), StatusCode::OK);

    let (_, studio) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.lead_s)
        .await;
    let f = &studio["finals"][0];
    assert_eq!(f["client_number"], 1);
    assert_eq!(f["ever_released"], true);
    assert!(f["released_at"].is_string());
    assert_eq!(f["withdrawn_at"], Value::Null);
    assert_eq!(f["withdraw_reason"], Value::Null);

    let released = w.audit("version.released").await;
    assert_eq!(released.len(), 2);
    assert!(released[0].get("rerelease").is_none());
    assert_eq!(released[1]["rerelease"], true);
    assert_eq!(released[1]["after"]["client_number"], 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdraw_needs_version_share(pool: PgPool) {
    let w = world(pool).await;
    let (version, _) = final_master(&w).await;
    release(&w, version).await;

    let unknown = snapshot(
        w.call(
            Method::POST,
            &version_uri(&w, Uuid::now_v7(), "withdraw"),
            &w.artist_s,
            Some(json!({ "reason": "x" })),
        )
        .await,
    )
    .await;
    for s in [&w.artist_s, &w.viewer_s, &w.client_s, &w.other_client_s] {
        let res = snapshot(
            w.call(
                Method::POST,
                &version_uri(&w, version, "withdraw"),
                s,
                Some(json!({ "reason": "x" })),
            )
            .await,
        )
        .await;
        assert_eq!(res, unknown, "without version.share: the uniform 404");
    }
    // Before the body is read: a caller without the right never learns about the body rules.
    let res = w
        .call(
            Method::POST,
            &version_uri(&w, version, "withdraw"),
            &w.artist_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    let before = w.audit_count().await;
    let cookie = w.preview_cookie(w.lead).await;
    let res = w
        .send_cookie(
            Method::POST,
            &version_uri(&w, version, "withdraw"),
            &cookie,
            Some(json!({ "reason": "x" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(res).await["error"], "preview_read_only");
    assert_eq!(w.audit_count().await, before, "no audit rows");
    let released: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("select released_at from app.versions where id = $1")
            .bind(version)
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert!(released.is_some(), "still released");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delivery_shapes_after_withdraw(pool: PgPool) {
    let w = world(pool).await;
    let (version, _) = final_master(&w).await;
    sqlx::query("update app.versions set label = 'Cinema cut' where id = $1")
        .bind(version)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    release(&w, version).await;
    let (_, delivery) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.client_s)
        .await;
    assert_eq!(delivery["withdrawn"], json!([]));
    assert_eq!(delivery["finals"].as_array().unwrap().len(), 1);

    assert_eq!(
        withdraw(
            &w,
            version,
            &w.lead_s,
            "Wrong colour grade, corrected files follow."
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    let (status, delivery) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.client_s)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(delivery["finals"], json!([]));
    let withdrawn = delivery["withdrawn"].as_array().unwrap();
    assert_eq!(withdrawn.len(), 1, "{delivery}");
    let line = withdrawn[0].as_object().unwrap();
    let mut keys: Vec<&str> = line.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["client_number", "label", "reason", "withdrawn_at"]);
    assert_eq!(line["client_number"], 1);
    assert_eq!(line["label"], "Cinema cut");
    assert_eq!(
        line["reason"],
        "Wrong colour grade, corrected files follow."
    );
    assert!(line["withdrawn_at"].is_string());

    // No studio identity, no original names, no version ids of hidden versions.
    assert_no_internal_keys(&delivery);
    let mut all = Vec::new();
    all_keys(&delivery, &mut all);
    for bad in [
        "withdrawn_by",
        "released_by",
        "actor_id",
        "id",
        "milestone_id",
    ] {
        assert!(!all.iter().any(|k| k == bad), "client JSON has `{bad}`");
    }
    let text = delivery.to_string();
    for bad in [
        "Lena",
        "lena@xperie.nz",
        &w.lead.as_uuid().to_string(),
        &version.to_string(),
        "arjun",
    ] {
        assert!(!text.contains(bad), "client JSON has {bad}: {text}");
    }

    let (_, studio) = w
        .get_json(&format!("/api/projects/{}/delivery", w.p1), &w.lead_s)
        .await;
    let f = &studio["finals"][0];
    assert_eq!(f["id"], json!(version));
    assert_eq!(f["released_at"], Value::Null);
    assert_eq!(f["ever_released"], true);
    assert!(f["withdrawn_at"].is_string());
    assert_eq!(
        f["withdraw_reason"],
        "Wrong colour grade, corrected files follow."
    );
    assert_eq!(f["client_number"], 1);
    assert_eq!(
        f["items"][0]["original_name"], "KES_master_arjun_FINAL.mov",
        "the studio keeps the masters"
    );
}

/// An invited client lead on P1 with a live invitation: (user, invitation).
async fn invited_client(
    w: &crate::people_access::World,
    name: &str,
    email: &str,
) -> (domain::ids::UserId, Uuid) {
    let h = &w.h;
    let user = h
        .studio
        .user(db::testing::NewUser {
            side: domain::principal::Side::Client,
            display_name: name,
            email: Some(email),
            phone: None,
            google_sub: None,
            status: UserStatus::Invited,
        })
        .await
        .unwrap();
    h.studio.link_client(user, w.kestrel).await.unwrap();
    h.studio
        .member(w.p1, user, Some(h.roles.client_lead), MemberStatus::Invited)
        .await
        .unwrap();
    let inv = h
        .studio
        .invitation(db::testing::NewInvitation {
            side: domain::principal::Side::Client,
            identifier: email,
            user_id: user,
            role_id: h.roles.client_lead,
            project_id: Some(w.p1),
            invited_by: w.asha,
            expires_at: t0() + chrono::Duration::days(7),
        })
        .await
        .unwrap();
    (user, inv.as_uuid())
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_list_reports_no_confirmer_as_information(pool: PgPool) {
    use crate::people_access::{call, world};
    // Plan 3B D8: while a sent plan waits, every way the last client confirmer can go is
    // allowed (withdrawing their invitation, deleting the invitee, taking them off the project,
    // deactivating them); the people list reports `has_confirmer: false` as information.
    let w = world(pool).await;
    let h = &w.h;
    sqlx::query(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '[]', $3, now())",
    )
    .bind(h.studio.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(w.asha.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (_mia, mia_inv) = invited_client(&w, "Mia", "mia@kestrel.com").await;
    let (noor, _) = invited_client(&w, "Noor", "noor@kestrel.com").await;
    let people = format!("/api/projects/{}/people", w.p1);
    let has_confirmer = async || {
        let (status, body) = call(h, Method::GET, &people, &w.asha_s, None).await;
        assert_eq!(status, StatusCode::OK);
        body["has_confirmer"].as_bool().unwrap()
    };
    assert!(has_confirmer().await);

    // Riya (active) leaves; Mia's invitation is withdrawn; Noor, an invitee, is deleted.
    let (status, body) = call(
        h,
        Method::DELETE,
        &format!("/api/projects/{}/people/{}", w.p1, w.riya),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, body) = call(
        h,
        Method::DELETE,
        &format!("/api/admin/invitations/{mia_inv}"),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(has_confirmer().await, "Noor's invitation is still live");
    let (status, body) = call(
        h,
        Method::DELETE,
        &format!("/api/admin/users/{noor}"),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!has_confirmer().await);

    // Deactivating a client person who is no longer a confirmer anywhere is allowed too, and so
    // is deactivating one who still is (Riya is still the lead of another waiting project).
    let p2 = h.studio.project(w.kestrel, "P2", "Second").await.unwrap();
    h.studio
        .member(p2, w.riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '[]', $3, now())",
    )
    .bind(h.studio.id.as_uuid())
    .bind(p2.as_uuid())
    .bind(w.asha.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (status, body) = call(
        h,
        Method::PATCH,
        &format!("/api/admin/users/{}", w.riya),
        &w.asha_s,
        Some(json!({"status": "deactivated"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = call(
        h,
        Method::GET,
        &format!("/api/projects/{p2}/people"),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(body["has_confirmer"], false, "{body}");
    // Nothing waiting was touched: the plans still wait for the studio to record them.
    let waiting: i64 =
        sqlx::query_scalar("select count(*) from app.plan_snapshots where status = 'sent'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(waiting, 2);
}
