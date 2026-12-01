//! Plan 8 H5 over HTTP: personal-data export and erasure (`users.manage`), with the decisions
//! the person made staying in the history under the anonymous name.

use crate::record_decisions::{
    World, agreed, call, p1_dates, plan_uri, record_confirmation, world,
};
use axum::http::{Method, StatusCode, header};
use domain::ids::UserId;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;

fn erase_uri(u: UserId) -> String {
    format!("/api/admin/people/{u}/erase")
}

fn body(name: &str, notes: &[&str]) -> Value {
    json!({ "confirm_name": name, "reason": "Asked by email on 1 Dec", "redact_notes": notes })
}

/// The client confirms the plan in the portal; Lena records nothing.
async fn riya_confirms(w: &World) {
    let (s, _) = call(w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(s, StatusCode::OK);
    let (s, b) = call(
        w,
        Method::POST,
        &plan_uri(w.p1, "/confirm"),
        &w.riya_s,
        Some(json!({"version": 1})),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn privacy_routes_need_users_manage(pool: PgPool) {
    let w = world(pool).await;
    for s in [&w.lena_s, &w.arun_s, &w.riya_s] {
        for (m, uri, b) in [
            (
                Method::GET,
                format!("/api/admin/people/{}/privacy", w.riya),
                None,
            ),
            (
                Method::GET,
                format!("/api/admin/people/{}/data-export", w.riya),
                None,
            ),
            (Method::POST, erase_uri(w.riya), Some(body("Riya", &[]))),
        ] {
            let (status, b) = call(&w, m, &uri, s, b).await;
            assert_eq!(
                (status, b),
                (StatusCode::NOT_FOUND, json!({"error": "not_found"})),
                "{uri}"
            );
        }
    }
    // The Admin: the summary and the export.
    let (status, b) = call(
        &w,
        Method::GET,
        &format!("/api/admin/people/{}/privacy", w.riya),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (b["display_name"].as_str(), b["side"].as_str()),
        (Some("Riya"), Some("client"))
    );
    let res =
        w.h.call(
            Method::GET,
            &format!("/api/admin/people/{}/data-export", w.riya),
            Some(&w.asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let cd = res
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(
        cd.starts_with("attachment;") && !cd.contains("Riya"),
        "{cd}"
    );
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let export: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(export["sections"]["profile"]["email"], "riya@kestrel.com");
    // Audited with counts only, and logged in the ledger.
    let data: Value =
        sqlx::query_scalar("select data from app.audit_events where action = 'privacy.exported'")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert!(!data.to_string().contains("riya"), "{data}");
    assert_eq!(data["sections"]["project_memberships"], 1);
    let n: i64 =
        sqlx::query_scalar("select count(*) from app.privacy_requests where kind = 'export'")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(n, 1);
    // An unknown person or a malformed id is the same 404.
    for id in ["not-a-uuid", "0190d6a2-0000-7000-8000-000000000000"] {
        let (status, _) = call(
            &w,
            Method::GET,
            &format!("/api/admin/people/{id}/data-export"),
            &w.asha_s,
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cannot_erase_self_or_last_admin(pool: PgPool) {
    let w = world(pool).await;
    let (status, b) = call(
        &w,
        Method::POST,
        &erase_uri(w.asha),
        &w.asha_s,
        Some(body("Asha", &[])),
    )
    .await;
    assert_eq!(
        (status, b),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "cannot_erase_self"})
        )
    );
    // A people manager below Admin may not erase the only Admin (nor anyone above them).
    let role =
        w.h.studio
            .role(
                domain::principal::Side::Studio,
                "People",
                Some(domain::principal::ProjectScope::All),
                &[
                    domain::capability::Cap::UsersManage,
                    domain::capability::Cap::ProjectView,
                ],
            )
            .await
            .unwrap();
    let hari =
        w.h.studio
            .staff("Hari", "hari@xperie.nz", role)
            .await
            .unwrap();
    let hari_s = w.h.session_for(hari).await;
    let (status, b) = call(
        &w,
        Method::POST,
        &erase_uri(w.asha),
        &hari_s,
        Some(body("Asha", &[])),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        ["role_exceeds_actor", "last_admin"].contains(&b["error"].as_str().unwrap()),
        "{b}"
    );
    // A second Admin erasing the first is fine; then she is the last one.
    let bea =
        w.h.studio
            .staff("Bea", "bea@xperie.nz", w.h.roles.admin)
            .await
            .unwrap();
    let bea_s = w.h.session_for(bea).await;
    let (status, _) = call(
        &w,
        Method::POST,
        &erase_uri(w.asha),
        &bea_s,
        Some(body("Asha", &[])),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, b) = call(
        &w,
        Method::POST,
        &erase_uri(bea),
        &hari_s,
        Some(body("Bea", &[])),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        ["role_exceeds_actor", "last_admin"].contains(&b["error"].as_str().unwrap()),
        "{b}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn confirm_mismatch(pool: PgPool) {
    let w = world(pool).await;
    for (b, code) in [
        (body("Riya K", &[]), "confirm_mismatch"),
        (
            json!({"confirm_name": "Riya", "reason": "  ", "redact_notes": []}),
            "invalid_reason",
        ),
        (
            json!({"confirm_name": "Riya", "reason": "riya@kestrel.com asked", "redact_notes": []}),
            "reason_has_personal_data",
        ),
    ] {
        let (status, out) = call(&w, Method::POST, &erase_uri(w.riya), &w.asha_s, Some(b)).await;
        assert_eq!(
            (status, out),
            (StatusCode::UNPROCESSABLE_ENTITY, json!({"error": code}))
        );
    }
    let (status, _) = call(
        &w,
        Method::POST,
        &erase_uri(w.riya),
        &w.asha_s,
        Some(json!({"confirm_name": "Riya"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Nothing changed.
    let name: String = sqlx::query_scalar("select display_name from app.users where id = $1")
        .bind(w.riya.as_uuid())
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(name, "Riya");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erased_person_cannot_sign_in(pool: PgPool) {
    let w = world(pool).await;
    riya_confirms(&w).await;
    let (status, _) = call(
        &w,
        Method::POST,
        &erase_uri(w.riya),
        &w.asha_s,
        Some(body("Riya", &[])),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // The old session is gone.
    assert_eq!(w.h.me(&w.riya_s).await.status(), StatusCode::UNAUTHORIZED);
    // Her email no longer finds anyone.
    let found = db::users::find_by_identifier(&w.h.db.app, w.h.studio.id, "riya@kestrel.com")
        .await
        .unwrap();
    assert!(found.is_none());
    // She cannot be reactivated.
    let (status, b) = call(
        &w,
        Method::PATCH,
        &format!("/api/admin/users/{}", w.riya),
        &w.asha_s,
        Some(json!({"status": "active"})),
    )
    .await;
    assert_eq!(
        (status, b),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "person_erased"})
        )
    );
    // Her decision stays, under the anonymous name, for the studio.
    let (status, h) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/history", w.p1),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{h}");
    let text = h.to_string();
    assert!(text.contains("Former client member"), "{text}");
    assert!(!text.contains("Riya"), "{text}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erase_redacts_chosen_note(pool: PgPool) {
    let w = world(pool).await;
    let (status, b) = call(&w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let (status, b) = record_confirmation(
        &w,
        w.p1,
        &w.lena_s,
        json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed("Riya agreed on the call") }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let (_, summary) = call(
        &w,
        Method::GET,
        &format!("/api/admin/people/{}/privacy", w.riya),
        &w.asha_s,
        None,
    )
    .await;
    let note = &summary["notes"][0];
    assert_eq!(
        (note["mentions"].as_bool(), note["redacted"].as_bool()),
        (Some(true), Some(false))
    );
    let id = note["id"].as_str().unwrap().to_string();
    let (status, _) = call(
        &w,
        Method::POST,
        &erase_uri(w.riya),
        &w.asha_s,
        Some(body("Riya", &[&id])),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // The client-facing plan and the studio history read the replacement.
    let (_, plan) = call(&w, Method::GET, &plan_uri(w.p1, ""), &w.lena_s, None).await;
    assert_eq!(
        plan["snapshot"]["on_behalf"]["note"],
        "[Removed at the person's request on 1 Dec 2026]"
    );
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where data::text like '%Riya agreed%'",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(n, 0);
    // A note on another project is refused.
    let lone =
        w.h.studio
            .on_behalf(
                w.p2,
                "plan_confirmation",
                uuid::Uuid::now_v7(),
                "call",
                crate::record_decisions::d(11, 30),
                "x",
                w.lena,
            )
            .await
            .unwrap();
    let dev =
        w.h.studio
            .client(w.company, "Dev", "dev@kestrel.com")
            .await
            .unwrap();
    w.h.studio
        .member(
            w.p1,
            dev,
            Some(w.h.roles.client_lead),
            db::testing::MemberStatus::Active,
        )
        .await
        .unwrap();
    let (status, b) = call(
        &w,
        Method::POST,
        &erase_uri(dev),
        &w.asha_s,
        Some(body("Dev", &[&lone.to_string()])),
    )
    .await;
    assert_eq!(
        (status, b),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "not_on_their_projects"})
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_gets_404(pool: PgPool) {
    let w = world(pool).await;
    for (m, uri) in [
        (Method::GET, format!("/api/admin/people/{}/privacy", w.asha)),
        (
            Method::GET,
            format!("/api/admin/people/{}/data-export", w.riya),
        ),
        (Method::POST, erase_uri(w.lena)),
        (Method::GET, format!("/api/admin/projects/{}/media", w.p1)),
        (
            Method::POST,
            format!("/api/admin/projects/{}/media/delete", w.p1),
        ),
        (
            Method::POST,
            format!("/api/admin/projects/{}/media/restore", w.p1),
        ),
    ] {
        let (status, b) = call(
            &w,
            m,
            &uri,
            &w.riya_s,
            Some(json!({"confirm_code": "KES-1", "confirm_name": "Lena", "reason": "x"})),
        )
        .await;
        assert_eq!(
            (status, b),
            (StatusCode::NOT_FOUND, json!({"error": "not_found"})),
            "{uri}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_erase(pool: PgPool) {
    let w = world(pool).await;
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.lena),
            Some(&w.asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let preview =
        crate::common::cookie_value(&crate::common::set_cookies(&res), "xp_session").unwrap();
    let (status, b) = call(
        &w,
        Method::POST,
        &erase_uri(w.riya),
        &preview,
        Some(body("Riya", &[])),
    )
    .await;
    assert_eq!(
        (status, b),
        (StatusCode::FORBIDDEN, json!({"error": "preview_read_only"}))
    );
}

/// A live PDF export row of project `p` (as the request side would leave it), returning its id.
async fn live_export(w: &World, p: domain::ids::ProjectId) -> uuid::Uuid {
    let now = domain::clock::Clock::now(w.h.clock.as_ref());
    sqlx::query_scalar(
        "insert into app.decision_exports \
           (studio_id, project_id, requested_by, format, rows, fingerprint, created_at, expires_at) \
         values ($1, $2, $3, 'pdf', 3, repeat('a', 64), $4, $4 + interval '24 hours') returning id",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(p.as_uuid())
    .bind(w.lena.as_uuid())
    .bind(now)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap()
}

async fn exports_left(w: &World) -> Vec<uuid::Uuid> {
    sqlx::query_scalar("select id from app.decision_exports order by id")
        .fetch_all(&w.h.db.admin)
        .await
        .unwrap()
}

async fn queued_keys(w: &World) -> Vec<String> {
    sqlx::query_scalar("select object_key from app.gc_queue order by object_key")
        .fetch_all(&w.h.db.admin)
        .await
        .unwrap()
}

/// Gate S-4: an erasure deletes the live decision-history exports of the person's projects (the
/// PDF would still carry their name for 24 hours) and queues their objects for collection.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn erasure_drops_live_exports_of_their_projects(pool: PgPool) {
    let w = world(pool).await;
    riya_confirms(&w).await;
    let theirs = live_export(&w, w.p1).await;
    let other = live_export(&w, w.p2).await;
    let (status, _) = call(
        &w,
        Method::POST,
        &erase_uri(w.riya),
        &w.asha_s,
        Some(body("Riya", &[])),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(exports_left(&w).await, vec![other]);
    let studio = w.h.studio.id.as_uuid();
    let mut expect = vec![
        format!("exports/{studio}/{theirs}/export.pdf"),
        format!("exports/{studio}/{theirs}/source.html"),
    ];
    expect.sort();
    assert_eq!(queued_keys(&w).await, expect);
}

fn redact_uri(u: UserId, note: &str) -> String {
    format!("/api/admin/people/{u}/notes/{note}/redact")
}

/// Gate C-12: an Admin removes a single agreement note on its own, for example one found after
/// the person was erased. It is audited, logged in the privacy ledger (so a restore replays it),
/// and drops the live exports of the note's project (S-4).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_redacts_one_note_after_erasure(pool: PgPool) {
    let w = world(pool).await;
    let (status, b) = call(&w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{b}");
    let (status, b) = record_confirmation(
        &w,
        w.p1,
        &w.lena_s,
        json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed("Riya agreed on the call") }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{b}");
    // Erased without choosing the note.
    let (status, _) = call(
        &w,
        Method::POST,
        &erase_uri(w.riya),
        &w.asha_s,
        Some(body("Riya", &[])),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let export = live_export(&w, w.p1).await;
    let (_, summary) = call(
        &w,
        Method::GET,
        &format!("/api/admin/people/{}/privacy", w.riya),
        &w.asha_s,
        None,
    )
    .await;
    let note = summary["notes"][0]["id"].as_str().unwrap().to_string();
    let reason = json!({ "reason": "Found after the erasure" });

    // Only Admins (users.manage); a Lead gets the uniform 404.
    let (status, _) = call(
        &w,
        Method::POST,
        &redact_uri(w.riya, &note),
        &w.lena_s,
        Some(reason.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A reason is required.
    let (status, b) = call(
        &w,
        Method::POST,
        &redact_uri(w.riya, &note),
        &w.asha_s,
        Some(json!({ "reason": " " })),
    )
    .await;
    assert_eq!(
        (status, b),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "invalid_reason"})
        )
    );
    let (status, b) = call(
        &w,
        Method::POST,
        &redact_uri(w.riya, &note),
        &w.asha_s,
        Some(reason.clone()),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{b}");
    let text: String =
        sqlx::query_scalar("select note from app.on_behalf_records where id = $1::uuid")
            .bind(&note)
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(text, "[Removed at the person's request on 1 Dec 2026]");
    let (kind, subject): (String, Option<uuid::Uuid>) = sqlx::query_as(
        "select kind, subject_user from app.privacy_requests where kind = 'note_redaction'",
    )
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (kind.as_str(), subject),
        ("note_redaction", Some(w.riya.as_uuid()))
    );
    let audited: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'privacy.note_redacted' \
           and target_id = $1::uuid and actor_user_id = $2",
    )
    .bind(&note)
    .bind(w.asha.as_uuid())
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(audited, 1);
    assert!(!exports_left(&w).await.contains(&export));
    // Again: already removed.
    let (status, b) = call(
        &w,
        Method::POST,
        &redact_uri(w.riya, &note),
        &w.asha_s,
        Some(reason.clone()),
    )
    .await;
    assert_eq!(
        (status, b),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "already_redacted"})
        )
    );

    // A restore brings the old text back; the replay removes it again.
    sqlx::query("alter table app.on_behalf_records disable trigger user")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "update app.on_behalf_records set note = 'Riya agreed on the call' where id = $1::uuid",
    )
    .bind(&note)
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    sqlx::query("alter table app.on_behalf_records enable trigger user")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    sqlx::query("select app.privacy_reapply()")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let text: String =
        sqlx::query_scalar("select note from app.on_behalf_records where id = $1::uuid")
            .bind(&note)
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(text, "[Removed at the person's request on 1 Dec 2026]");

    // A note that is not on the person's projects is refused.
    let lone =
        w.h.studio
            .on_behalf(
                w.p2,
                "plan_confirmation",
                uuid::Uuid::now_v7(),
                "call",
                crate::record_decisions::d(11, 30),
                "x",
                w.lena,
            )
            .await
            .unwrap();
    let (status, b) = call(
        &w,
        Method::POST,
        &redact_uri(w.riya, &lone.to_string()),
        &w.asha_s,
        Some(reason),
    )
    .await;
    assert_eq!(
        (status, b),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "not_on_their_projects"})
        )
    );
}

/// Gate S-5: the personal-data export (a GET that writes the ledger and the audit log) refuses a
/// request another site started.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn data_export_refuses_cross_site(pool: PgPool) {
    let w = world(pool).await;
    let uri = format!("/api/admin/people/{}/data-export", w.riya);
    for site in ["cross-site", "same-site"] {
        let res =
            w.h.send(
                axum::http::Request::get(&uri)
                    .header(header::COOKIE, format!("xp_session={}", w.asha_s))
                    .header("sec-fetch-site", site)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{site}");
        assert_eq!(
            crate::common::body_json(res).await,
            json!({"error": "cross_site"})
        );
    }
    let ledger: i64 = sqlx::query_scalar("select count(*) from app.privacy_requests")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(ledger, 0);
    let res =
        w.h.send(
            axum::http::Request::get(&uri)
                .header(header::COOKIE, format!("xp_session={}", w.asha_s))
                .header("sec-fetch-site", "same-origin")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
}
