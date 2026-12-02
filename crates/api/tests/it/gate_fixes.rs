//! Gate review of the review-fix branch: releasing access when a milestone goes (REL), adding a
//! task to a finished milestone (B3-2), the client's view of an approved removal (SNAP),
//! reordering a confirmed plan (P3-5), who may preview (S3-2), stand-in providers on a public
//! origin (O3-2) and the smaller backend findings.

use axum::http::{Method, StatusCode};
use domain::capability::Cap;
use domain::ids::{MilestoneId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;
use crate::people_access::{World, call, day, world};

async fn scalar_i64(h: &Harness, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

struct Plan {
    review: MilestoneId,
    extra: MilestoneId,
    delivery: MilestoneId,
    arjun: UserId,
    arjun_s: String,
}

/// Review (2-8 Dec), Extra (9-10 Dec, a review) and Delivery (11-20 Dec) on P1; Artist Arjun is
/// assigned to Extra only (through the API, so he becomes a project member).
async fn plan(w: &World) -> Plan {
    let h = &w.h;
    let review = h
        .studio
        .milestone(
            w.p1,
            0,
            "Review",
            MilestoneKind::Review,
            day(2026, 12, 2),
            day(2026, 12, 8),
        )
        .await
        .unwrap();
    let extra = h
        .studio
        .milestone(
            w.p1,
            1,
            "Extra",
            MilestoneKind::Review,
            day(2026, 12, 9),
            day(2026, 12, 10),
        )
        .await
        .unwrap();
    let delivery = h
        .studio
        .milestone(
            w.p1,
            2,
            "Delivery",
            MilestoneKind::Delivery,
            day(2026, 12, 11),
            day(2026, 12, 20),
        )
        .await
        .unwrap();
    let arjun = h
        .studio
        .staff("Arjun", "arjun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let arjun_s = h.session_for(arjun).await;
    let (status, _) = call(
        h,
        Method::PUT,
        &format!("/api/projects/{}/milestones/{extra}/assignees", w.p1),
        &w.asha_s,
        Some(json!({"user_ids": [arjun]})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    Plan {
        review,
        extra,
        delivery,
        arjun,
        arjun_s,
    }
}

async fn sees_project(w: &World, session: &str) -> bool {
    call(
        &w.h,
        Method::GET,
        &format!("/api/projects/{}", w.p1),
        session,
        None,
    )
    .await
    .0 == StatusCode::OK
}

/// Send the plan as the studio and confirm it as the client lead.
async fn send_and_confirm(w: &World) {
    let base = format!("/api/projects/{}/plan", w.p1);
    let (status, sent) = call(&w.h, Method::POST, &format!("{base}/send"), &w.asha_s, None).await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    let (status, body) = call(
        &w.h,
        Method::POST,
        &format!("{base}/confirm"),
        &w.riya_s,
        Some(json!({"version": sent["version"]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// The studio asks for `kind` on `milestone`; the client lead approves.
async fn approved(w: &World, milestone: MilestoneId, kind: &str) {
    let (status, created) = call(
        &w.h,
        Method::POST,
        &format!("/api/projects/{}/date-changes", w.p1),
        &w.asha_s,
        Some(json!({"milestone_id": milestone, "kind": kind, "reason": "Scope changed"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (status, body) = call(
        &w.h,
        Method::POST,
        &format!(
            "/api/date-changes/{}/decide",
            created["id"].as_str().unwrap()
        ),
        &w.riya_s,
        Some(json!({"approve": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
}

async fn client_milestones(w: &World) -> Vec<Value> {
    let (status, list) = call(
        &w.h,
        Method::GET,
        &format!("/api/projects/{}/milestones", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    list.as_array().unwrap().clone()
}

// ---------------------------------------------------------------------------------------------
// REL: a deleted milestone takes its assignees' project access with it
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deleting_a_milestone_releases_people_left_without_assignments(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let p = plan(&w).await;
    // Fred is on the project only through a task of Review.
    let fred = h
        .studio
        .staff("Fred", "fred@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let fred_s = h.session_for(fred).await;
    let tasks = format!("/api/projects/{}/milestones/{}/tasks", w.p1, p.review);
    let (status, _) = call(h, Method::POST, &tasks, &w.asha_s, Some(json!({"name": "Comp", "planned_start": "2026-12-02", "planned_end": "2026-12-03", "assignee_user_id": fred}))).await;
    assert_eq!(status, StatusCode::CREATED);
    assert!(sees_project(&w, &fred_s).await);

    let (status, _) = call(
        h,
        Method::DELETE,
        &format!(
            "/api/projects/{}/milestones/{}?accept_access_ends=true",
            w.p1, p.extra
        ),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !sees_project(&w, &p.arjun_s).await,
        "Arjun's only assignment went with the milestone"
    );
    assert!(sees_project(&w, &fred_s).await);
    let (status, _) = call(
        h,
        Method::DELETE,
        &format!(
            "/api/projects/{}/milestones/{}?accept_access_ends=true",
            w.p1, p.review
        ),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !sees_project(&w, &fred_s).await,
        "Fred's only task went with the milestone"
    );
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.audit_events where action = 'project_member.released'"
        )
        .await,
        2
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deleting_a_milestone_keeps_people_with_other_assignments(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let p = plan(&w).await;
    let (status, _) = call(
        h,
        Method::PUT,
        &format!("/api/projects/{}/milestones/{}/assignees", w.p1, p.review),
        &w.asha_s,
        Some(json!({"user_ids": [p.arjun]})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(
        h,
        Method::DELETE,
        &format!(
            "/api/projects/{}/milestones/{}?accept_access_ends=true",
            w.p1, p.extra
        ),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(sees_project(&w, &p.arjun_s).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_approved_removal_releases_people_left_without_assignments(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let p = plan(&w).await;
    send_and_confirm(&w).await;
    assert!(sees_project(&w, &p.arjun_s).await);
    approved(&w, p.extra, "remove").await;
    assert_eq!(
        scalar_i64(
            h,
            &format!(
                "select count(*) from app.milestones where id = '{}'",
                p.extra
            )
        )
        .await,
        0
    );
    assert!(
        !sees_project(&w, &p.arjun_s).await,
        "the approval took Arjun's last assignment"
    );
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.audit_events where action = 'project_member.released'"
        )
        .await,
        1
    );
}

// ---------------------------------------------------------------------------------------------
// SNAP: the client's view of a reopened plan shows what they approved
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_approved_removal_disappears_from_the_clients_view(pool: PgPool) {
    let w = world(pool).await;
    let p = plan(&w).await;
    send_and_confirm(&w).await;
    approved(&w, p.extra, "remove").await;
    let names: Vec<String> = client_milestones(&w)
        .await
        .iter()
        .map(|m| m["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, vec!["Review", "Delivery"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_approved_make_internal_shows_as_internal_to_the_client(pool: PgPool) {
    let w = world(pool).await;
    let p = plan(&w).await;
    send_and_confirm(&w).await;
    approved(&w, p.extra, "make_internal").await;
    let list = client_milestones(&w).await;
    let extra = list.iter().find(|m| m["name"] == "Extra").unwrap();
    assert_eq!(extra["kind"], "internal", "{extra}");
    assert!(
        extra.get("due_date").is_none() && extra.get("start_date").is_none(),
        "{extra}"
    );
    assert_eq!(extra["agreed"], false);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_studio_draft_removal_still_stays_hidden_from_the_client(pool: PgPool) {
    // Review P-14 still holds: a milestone the studio deletes while changing a plan that was sent
    // keeps showing until the next send.
    let w = world(pool).await;
    let h = &w.h;
    let p = plan(&w).await;
    let (status, _) = call(
        h,
        Method::POST,
        &format!("/api/projects/{}/plan/send", w.p1),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        h,
        Method::DELETE,
        &format!(
            "/api/projects/{}/milestones/{}?accept_access_ends=true",
            w.p1, p.extra
        ),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<String> = client_milestones(&w)
        .await
        .iter()
        .map(|m| m["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, vec!["Review", "Extra", "Delivery"]);
}

// ---------------------------------------------------------------------------------------------
// B3-2: a finished milestone does not take new tasks
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_task_cannot_be_added_to_a_done_milestone(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let _plan = plan(&w).await;
    // Plan 4 D18: a review milestone follows its review, not its tasks; the rule is shown on an
    // internal milestone.
    let cleanup = h
        .studio
        .milestone(
            w.p1,
            7,
            "Cleanup",
            domain::planning::MilestoneKind::Internal,
            chrono::NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 25).unwrap(),
        )
        .await
        .unwrap();
    let tasks = format!("/api/projects/{}/milestones/{}/tasks", w.p1, cleanup);
    let (status, created) = call(
        h,
        Method::POST,
        &tasks,
        &w.asha_s,
        Some(
            json!({"name": "Blocking", "planned_start": "2026-12-21", "planned_end": "2026-12-22"}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = call(
        h,
        Method::PUT,
        &format!("{tasks}/{}/status", created["id"].as_str().unwrap()),
        &w.asha_s,
        Some(json!({"status": "done"})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        scalar_i64(
            h,
            &format!(
                "select count(*) from app.milestones where id = '{}' and status = 'done'",
                cleanup
            )
        )
        .await,
        1
    );

    let (status, body) = call(
        h,
        Method::POST,
        &tasks,
        &w.asha_s,
        Some(
            json!({"name": "Lighting", "planned_start": "2026-12-23", "planned_end": "2026-12-24"}),
        ),
    )
    .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "milestone_done"})
        )
    );
    assert_eq!(
        scalar_i64(
            h,
            &format!(
                "select count(*) from app.milestones where id = '{}' and status = 'done'",
                cleanup
            )
        )
        .await,
        1
    );
}

// ---------------------------------------------------------------------------------------------
// P3-5: reordering a confirmed plan keeps the client-facing dates in order
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reordering_a_confirmed_plan_out_of_date_order_is_refused(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let p = plan(&w).await;
    send_and_confirm(&w).await;
    let uri = format!("/api/projects/{}/milestones/reorder", w.p1);
    let (status, body) = call(
        h,
        Method::POST,
        &uri,
        &w.asha_s,
        Some(json!({"ids": [p.delivery, p.review, p.extra]})),
    )
    .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "dates_out_of_order"})
        )
    );
    let position: i32 = sqlx::query_scalar("select position from app.milestones where id = $1")
        .bind(p.delivery.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(position, 2, "nothing moved");
    // An internal milestone may still move anywhere.
    let internal = h
        .studio
        .milestone(
            w.p1,
            3,
            "Prep",
            MilestoneKind::Internal,
            day(2026, 12, 1),
            day(2026, 12, 2),
        )
        .await
        .unwrap();
    let (status, body) = call(
        h,
        Method::POST,
        &uri,
        &w.asha_s,
        Some(json!({"ids": [internal, p.review, p.extra, p.delivery]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

// ---------------------------------------------------------------------------------------------
// S3-2: preview needs a role that reaches every project
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn previewing_needs_a_role_that_reaches_every_project(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let role = h
        .studio
        .role(
            Side::Studio,
            "Support",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView, Cap::PreviewAsUse],
        )
        .await
        .unwrap();
    let sam = h.studio.staff("Sam", "sam@xperie.nz", role).await.unwrap();
    let sam_s = h.session_for(sam).await;
    for target in [w.riya, w.asha] {
        let (status, body) = call(
            h,
            Method::POST,
            &format!("/api/admin/preview/{target}"),
            &sam_s,
            None,
        )
        .await;
        assert_eq!(
            (status, body),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({"error": "preview_needs_all_projects"})
            ),
            "{target}"
        );
    }
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.sessions where preview_target_id is not null"
        )
        .await,
        0
    );
}

// ---------------------------------------------------------------------------------------------
// O3-2, O3-3: what staff see about a delivery
// ---------------------------------------------------------------------------------------------

async fn settled_deliveries(h: &Harness) -> Vec<(String, Option<String>)> {
    for _ in 0..300 {
        let rows: Vec<(String, Option<String>)> =
            sqlx::query_as("select status, error_code from app.message_deliveries order by id")
                .fetch_all(&h.db.admin)
                .await
                .unwrap();
        if !rows.is_empty() && rows.iter().all(|r| r.0 != "queued") {
            return rows;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("deliveries did not settle");
}

async fn delivery_failed_shown(h: &Harness, session: &str, name: &str) -> Value {
    let (_, users) = call(h, Method::GET, "/api/admin/users", session, None).await;
    users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["display_name"] == name)
        .unwrap()["invitation_delivery_failed"]
        .clone()
}

async fn invite_sam(h: &Harness, session: &str) {
    let (status, _) = call(
        h,
        Method::POST,
        "/api/admin/invitations/studio",
        session,
        Some(json!({"display_name": "Sam", "email": "sam@xperie.nz", "role_id": h.roles.artist, "is_freelancer": false})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_stand_in_provider_on_a_public_origin_records_the_delivery_as_failed(pool: PgPool) {
    let h = harness_with(pool, |c| {
        c.app_origin = "https://portal.xperie.nz".into();
        c.allow_fake_providers = true;
    })
    .await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;
    invite_sam(&h, &s).await;
    assert_eq!(
        settled_deliveries(&h).await,
        vec![("failed".to_string(), Some("stand_in_provider".to_string()))]
    );
    assert_eq!(delivery_failed_shown(&h, &s, "Sam").await, true);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_delivery_stuck_in_the_queue_shows_as_failed(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;
    invite_sam(&h, &s).await;
    assert_eq!(settled_deliveries(&h).await[0].0, "sent");
    assert_eq!(delivery_failed_shown(&h, &s, "Sam").await, false);
    // The process stopped between two attempts: the row stayed queued.
    sqlx::query("update app.message_deliveries set status = 'queued', updated_at = now() - interval '5 minutes'")
        .execute(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(
        delivery_failed_shown(&h, &s, "Sam").await,
        false,
        "a recent retry may still be under way"
    );
    sqlx::query("update app.message_deliveries set updated_at = now() - interval '20 minutes'")
        .execute(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(delivery_failed_shown(&h, &s, "Sam").await, true);
}

// ---------------------------------------------------------------------------------------------
// S3-9, P3-11, S3-8, S3-6: people and invitations
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_invitation_into_a_stronger_role_cannot_be_resent_or_withdrawn(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let hr = h
        .studio
        .role(
            Side::Studio,
            "HR",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView, Cap::UsersManage],
        )
        .await
        .unwrap();
    let hana = h.studio.staff("Hana", "hana@xperie.nz", hr).await.unwrap();
    let hana_s = h.session_for(hana).await;
    let user = h
        .studio
        .user(db::testing::NewUser {
            side: Side::Studio,
            display_name: "Ola",
            email: Some("ola@xperie.nz"),
            phone: None,
            google_sub: None,
            status: db::testing::UserStatus::Invited,
        })
        .await
        .unwrap();
    let inv = h
        .studio
        .invitation(db::testing::NewInvitation {
            side: Side::Studio,
            identifier: "ola@xperie.nz",
            user_id: user,
            role_id: h.roles.admin,
            project_id: None,
            invited_by: w.asha,
            expires_at: t0() + chrono::Duration::days(7),
        })
        .await
        .unwrap();
    let refused = (
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({"error": "role_exceeds_actor"}),
    );
    assert_eq!(
        call(
            h,
            Method::POST,
            &format!("/api/admin/invitations/{inv}/resend"),
            &hana_s,
            None
        )
        .await,
        refused
    );
    assert_eq!(
        call(
            h,
            Method::DELETE,
            &format!("/api/admin/invitations/{inv}"),
            &hana_s,
            None
        )
        .await,
        refused
    );
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.invitations where revoked_at is not null"
        )
        .await,
        0
    );
    // The Admin may.
    assert_eq!(
        call(
            h,
            Method::DELETE,
            &format!("/api/admin/invitations/{inv}"),
            &w.asha_s,
            None
        )
        .await
        .0,
        StatusCode::OK
    );
}

/// An invited (never signed in) client lead on P1, with a live invitation from Asha.
async fn invited_lead(w: &World) -> (UserId, domain::ids::InvitationId) {
    let h = &w.h;
    let user = h
        .studio
        .user(db::testing::NewUser {
            side: Side::Client,
            display_name: "Nia",
            email: Some("nia@kestrel.com"),
            phone: None,
            google_sub: None,
            status: db::testing::UserStatus::Invited,
        })
        .await
        .unwrap();
    h.studio.link_client(user, w.kestrel).await.unwrap();
    h.studio
        .member(
            w.p1,
            user,
            Some(h.roles.client_lead),
            db::testing::MemberStatus::Invited,
        )
        .await
        .unwrap();
    let inv = h
        .studio
        .invitation(db::testing::NewInvitation {
            side: Side::Client,
            identifier: "nia@kestrel.com",
            user_id: user,
            role_id: h.roles.client_lead,
            project_id: Some(w.p1),
            invited_by: w.asha,
            expires_at: t0() + chrono::Duration::days(7),
        })
        .await
        .unwrap();
    (user, inv)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_last_invited_confirmer_can_be_withdrawn_and_deleted_while_a_plan_waits(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    plan(&w).await;
    let (nia, inv) = invited_lead(&w).await;
    let (status, _) = call(
        h,
        Method::POST,
        &format!("/api/projects/{}/plan/send", w.p1),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // Riya leaves (Nia still counts), so Nia is now the only one who can confirm.
    let (status, _) = call(
        h,
        Method::DELETE,
        &format!("/api/projects/{}/people/{}", w.p1, w.riya),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    // Plan 3B D8: no gate assumes a client login; the studio records the confirmation. The
    // answer names the project now left to the studio (gate C-1).
    let name: String = sqlx::query_scalar("select name from app.projects where id = $1")
        .bind(w.p1.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    let (status, body) = call(
        h,
        Method::DELETE,
        &format!("/api/admin/invitations/{inv}"),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        serde_json::json!({ "notices": [{ "code": "no_client_confirmer", "projects": [name] }] })
    );
    // With the invitation withdrawn, deleting Nia leaves nothing more behind.
    let (status, body) = call(
        h,
        Method::DELETE,
        &format!("/api/admin/users/{nia}"),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, serde_json::json!({ "notices": [] }));
    assert_eq!(scalar_i64(h, "select count(*) from app.invitations where revoked_at is null and user_id is not null and project_id is not null").await, 0);
    assert_eq!(
        scalar_i64(
            h,
            &format!("select count(*) from app.users where id = '{nia}'")
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivating_someone_ends_their_studio_project_memberships(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let p = plan(&w).await;
    let (status, _) = call(
        h,
        Method::PATCH,
        &format!("/api/admin/users/{}", p.arjun),
        &w.asha_s,
        Some(json!({"status": "deactivated"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(scalar_i64(h, &format!("select count(*) from app.project_members where user_id = '{}' and status = 'active'", p.arjun)).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_client_sees_a_change_request_under_the_name_it_was_asked_about(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let p = plan(&w).await;
    send_and_confirm(&w).await;
    let (status, _) = call(
        h,
        Method::POST,
        &format!("/api/projects/{}/date-changes", w.p1),
        &w.asha_s,
        Some(json!({"milestone_id": p.review, "to_date": "2026-12-09", "reason": "Late assets"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    // A rename in the reopened draft the client has not been sent.
    let (status, _) = call(
        h,
        Method::PATCH,
        &format!("/api/projects/{}/milestones/{}", w.p1, p.review),
        &w.asha_s,
        Some(json!({"name": "Secret codename"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let uri = format!("/api/projects/{}/date-changes", w.p1);
    let (_, client) = call(h, Method::GET, &uri, &w.riya_s, None).await;
    assert_eq!(client[0]["milestone_name"], "Review", "{client}");
    let (_, studio) = call(h, Method::GET, &uri, &w.asha_s, None).await;
    assert_eq!(studio[0]["milestone_name"], "Secret codename");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_ended_freelancer_does_not_inherit_the_first_task(pool: PgPool) {
    // Review S3-9: splitting moves a sole whole-milestone assignee onto the first task only
    // when work can still go to them.
    let w = world(pool).await;
    let h = &w.h;
    let p = plan(&w).await;
    let fran = h
        .studio
        .freelancer(
            "Fran",
            "fran@freelance.io",
            h.roles.freelancer,
            day(2027, 1, 31),
        )
        .await
        .unwrap();
    let (status, _) = call(
        h,
        Method::PUT,
        &format!("/api/projects/{}/milestones/{}/assignees", w.p1, p.review),
        &w.asha_s,
        Some(json!({"user_ids": [fran]})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    sqlx::query(
        "update app.studio_memberships set access_ends_on = '2026-11-30' where user_id = $1",
    )
    .bind(fran.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (status, _) = call(
        h,
        Method::POST,
        &format!("/api/projects/{}/milestones/{}/tasks", w.p1, p.review),
        &w.asha_s,
        Some(
            json!({"name": "Blocking", "planned_start": "2026-12-02", "planned_end": "2026-12-03",
                    "accept_access_ends": true}),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        scalar_i64(
            h,
            &format!("select count(*) from app.tasks where assignee_user_id = '{fran}'")
        )
        .await,
        0
    );
}

/// Plan 7 QA-6: Planning-page writes name who they put on the work, so the notifier can tell
/// them (a task created with an assignee; people added to a milestone).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn planning_assignments_are_announced(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let p = plan(&w).await;
    let tasks = format!("/api/projects/{}/milestones/{}/tasks", w.p1, p.review);
    let (status, _) = call(h, Method::POST, &tasks, &w.asha_s, Some(json!({"name": "Comp", "planned_start": "2026-12-02", "planned_end": "2026-12-03", "assignee_user_id": p.arjun}))).await;
    assert_eq!(status, StatusCode::CREATED);
    let created: (String, String) = sqlx::query_as(
        "select (data -> 'after' ->> 'assignee'), (data -> 'after' ->> 'start') from app.audit_events \
         where action = 'task.created' order by at desc limit 1",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(created, (p.arjun.to_string(), "2026-12-02".to_string()));
    let rows: i64 =
        sqlx::query_scalar("select count(*) from app.notify_outbox where action = 'task.created'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(rows, 1, "the outbox copies it");

    let (status, _) = call(
        h,
        Method::PUT,
        &format!("/api/projects/{}/milestones/{}/assignees", w.p1, p.review),
        &w.asha_s,
        Some(json!({"user_ids": [p.arjun]})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let to: Vec<Option<String>> = sqlx::query_scalar(
        "select data ->> 'to' from app.audit_events where action = 'milestone.assigned'          and target_id = $1",
    )
    .bind(p.review.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        to,
        vec![Some(p.arjun.to_string())],
        "one entry per person added"
    );

    // Taking him off names him (`from`), so the notifier tells him it is no longer his
    // (owner answer, 2 Dec 2026).
    let (status, _) = call(
        h,
        Method::PUT,
        &format!("/api/projects/{}/milestones/{}/assignees", w.p1, p.review),
        &w.asha_s,
        Some(json!({"user_ids": []})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let from: Vec<Option<String>> = sqlx::query_scalar(
        "select data ->> 'from' from app.audit_events where action = 'milestone.assigned'          and target_id = $1 and data ? 'from'",
    )
    .bind(p.review.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        from,
        vec![Some(p.arjun.to_string())],
        "one entry per person removed"
    );
}
