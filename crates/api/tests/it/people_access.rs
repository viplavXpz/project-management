//! People, access and invitations (review fixes, tasks 14-19, S-6, S-10): real outcomes for
//! studio inviters, Workspace addresses refused on project invitations, removed people stay
//! removed for client inviters, the client People list hides the inviter's own pending
//! invitations, never-accepted invitees can be deleted, who can confirm, changing a client's
//! project role, studio people on a project, and what deactivation and access end do.

use crate::common::*;
use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::{MemberStatus, NewVersion, UserStatus};
use domain::ids::{ClientCompanyId, MilestoneId, ProjectId, RoleId, UserId};
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;

pub struct World {
    pub h: Harness,
    pub asha: UserId,
    pub asha_s: String,
    pub riya: UserId,
    pub riya_s: String,
    pub kestrel: ClientCompanyId,
    pub osprey: ClientCompanyId,
    pub p1: ProjectId,
}

/// Admin Asha; Riya (Client lead, active) on P1 of Kestrel; Osprey is another company.
pub async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let asha_s = h.session_for(asha).await;
    let kestrel = h.studio.client_company("Kestrel").await.unwrap();
    let osprey = h.studio.client_company("Osprey").await.unwrap();
    let p1 = h
        .studio
        .project(kestrel, "P1", "Launch film")
        .await
        .unwrap();
    let riya = h
        .studio
        .client(kestrel, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(p1, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let riya_s = h.session_for(riya).await;
    World {
        h,
        asha,
        asha_s,
        riya,
        riya_s,
        kestrel,
        osprey,
        p1,
    }
}

pub fn day(y: i32, m: u32, d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, d).unwrap()
}

pub async fn call(
    h: &Harness,
    method: Method,
    uri: &str,
    s: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let res = h.call(method, uri, Some(s), body).await;
    let status = res.status();
    (status, body_json(res).await)
}

fn invite(name: &str, email: &str, role: RoleId) -> Value {
    json!({"display_name": name, "email": email, "role_id": role})
}

pub async fn scalar_i64(h: &Harness, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

pub async fn member_status(h: &Harness, project: ProjectId, user: UserId) -> Option<String> {
    sqlx::query_scalar(
        "select status from app.project_members where project_id = $1 and user_id = $2",
    )
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .fetch_optional(&h.db.admin)
    .await
    .unwrap()
}

// ---------------------------------------------------------------------------------------------
// Task 14: invitations
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_inviter_gets_the_real_outcome_on_project_invitations(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    h.studio
        .freelancer(
            "Fred",
            "fred@freelance.io",
            h.roles.freelancer,
            day(2027, 1, 31),
        )
        .await
        .unwrap();
    h.studio
        .client(w.osprey, "Omar", "omar@osprey.com")
        .await
        .unwrap();
    let gone = h
        .studio
        .client(w.kestrel, "Gita", "gita@kestrel.com")
        .await
        .unwrap();
    h.studio
        .set_user_status(gone, UserStatus::Deactivated)
        .await
        .unwrap();
    let mia = h
        .studio
        .client(w.kestrel, "Mia", "mia@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(
            w.p1,
            mia,
            Some(h.roles.client_reviewer),
            MemberStatus::Active,
        )
        .await
        .unwrap();

    let uri = format!("/api/projects/{}/invitations", w.p1);
    for (email, code) in [
        ("fred@freelance.io", "is_staff"),
        ("omar@osprey.com", "belongs_to_other_company"),
        ("gita@kestrel.com", "user_deactivated"),
        ("mia@kestrel.com", "already_member"),
    ] {
        let (status, body) = call(
            h,
            Method::POST,
            &uri,
            &w.asha_s,
            Some(invite("X", email, h.roles.client_reviewer)),
        )
        .await;
        assert_eq!(
            (status, body),
            (StatusCode::CONFLICT, json!({"error": code})),
            "{email}"
        );
    }
    let (status, _) = call(
        h,
        Method::POST,
        &uri,
        &w.asha_s,
        Some(invite("Neha", "neha@kestrel.com", h.roles.client_reviewer)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    // The client lead still gets the one identical answer for all of them (R21a).
    for email in [
        "fred@freelance.io",
        "omar@osprey.com",
        "gita@kestrel.com",
        "mia@kestrel.com",
        "new@kestrel.com",
    ] {
        let (status, body) = call(
            h,
            Method::POST,
            &uri,
            &w.riya_s,
            Some(invite("X", email, h.roles.client_reviewer)),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{email}");
        assert_eq!(body["status"], "invited");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn project_invitations_refuse_workspace_addresses(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = format!("/api/projects/{}/invitations", w.p1);
    for s in [&w.asha_s, &w.riya_s] {
        for email in ["new.hire@xperie.nz", "Someone@XPERIE.NZ"] {
            let (status, body) = call(
                h,
                Method::POST,
                &uri,
                s,
                Some(invite("New", email, h.roles.client_reviewer)),
            )
            .await;
            assert_eq!(
                (status, body),
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    json!({"error": "workspace_address"})
                )
            );
        }
    }
    assert_eq!(scalar_i64(h, "select count(*) from app.users where email::text ilike '%@xperie.nz' and display_name = 'New'").await, 0);
    // The studio route is where staff are invited, and it still works.
    let (status, _) = call(
        h,
        Method::POST,
        "/api/admin/invitations/studio",
        &w.asha_s,
        Some(json!({"display_name": "New", "email": "new.hire@xperie.nz", "role_id": h.roles.lead, "is_freelancer": false})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_inviter_cannot_bring_back_someone_the_studio_removed(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let mia = h
        .studio
        .client(w.kestrel, "Mia", "mia@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(
            w.p1,
            mia,
            Some(h.roles.client_reviewer),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    let (status, _) = call(
        h,
        Method::DELETE,
        &format!("/api/projects/{}/people/{mia}", w.p1),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let uri = format!("/api/projects/{}/invitations", w.p1);
    let (removed_status, removed_body) = call(
        h,
        Method::POST,
        &uri,
        &w.riya_s,
        Some(invite("Mia", "mia@kestrel.com", h.roles.client_lead)),
    )
    .await;
    let (new_status, new_body) = call(
        h,
        Method::POST,
        &uri,
        &w.riya_s,
        Some(invite("Nia", "nia@kestrel.com", h.roles.client_lead)),
    )
    .await;
    assert_eq!(
        (removed_status, removed_body),
        (new_status, new_body),
        "identical answer (R21a)"
    );
    assert_eq!(
        member_status(h, w.p1, mia).await.as_deref(),
        Some("removed"),
        "nothing written"
    );
    let live = format!(
        "select count(*) from app.invitations where user_id = '{mia}' and revoked_at is null and accepted_at is null"
    );
    assert_eq!(scalar_i64(h, &live).await, 0);

    // The studio can bring them back.
    let (status, _) = call(
        h,
        Method::POST,
        &uri,
        &w.asha_s,
        Some(invite("Mia", "mia@kestrel.com", h.roles.client_reviewer)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        member_status(h, w.p1, mia).await.as_deref(),
        Some("invited")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_client_people_list_does_not_tell_real_and_concealed_invitations_apart(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    h.studio
        .client(w.osprey, "Omar", "omar@osprey.com")
        .await
        .unwrap();
    let uri = format!("/api/projects/{}/invitations", w.p1);
    let people = format!("/api/projects/{}/people", w.p1);
    let (_, before) = call(h, Method::GET, &people, &w.riya_s, None).await;
    // A real invitation and a concealed one (another company's client) look the same afterwards.
    for email in ["neha@kestrel.com", "omar@osprey.com"] {
        let (status, _) = call(
            h,
            Method::POST,
            &uri,
            &w.riya_s,
            Some(invite("Someone", email, h.roles.client_reviewer)),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED);
        let (_, after) = call(h, Method::GET, &people, &w.riya_s, None).await;
        assert_eq!(after, before, "{email}: the inviter's list must not change");
    }
    // The studio sees the real invitation.
    let (_, studio) = call(h, Method::GET, &people, &w.asha_s, None).await;
    let names: Vec<&str> = studio["people"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"Someone"), "{studio}");
    // An invitation the studio sent is shown to the client lead as invited.
    let (status, _) = call(
        h,
        Method::POST,
        &uri,
        &w.asha_s,
        Some(invite(
            "Kiran",
            "kiran@kestrel.com",
            h.roles.client_reviewer,
        )),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, after) = call(h, Method::GET, &people, &w.riya_s, None).await;
    let kiran = after["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Kiran")
        .cloned();
    assert_eq!(
        kiran.map(|k| k["status"].clone()),
        Some(json!("invited")),
        "{after}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_admin_can_delete_a_never_accepted_invitee(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    // A client lead invited a new studio hire's address by mistake (before Workspace addresses
    // were refused): the address is now a client invitee, blocking the staff invitation.
    let uri = format!("/api/projects/{}/invitations", w.p1);
    let (status, _) = call(
        h,
        Method::POST,
        &uri,
        &w.riya_s,
        Some(invite("Hire", "hire@freelance.io", h.roles.client_reviewer)),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let invitee: uuid::Uuid =
        sqlx::query_scalar("select id from app.users where email = 'hire@freelance.io'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();

    // Not for a client, not for someone who got in, not for an unknown id.
    let user_uri = format!("/api/admin/users/{invitee}");
    let (status, _) = call(h, Method::DELETE, &user_uri, &w.riya_s, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = call(
        h,
        Method::DELETE,
        &format!("/api/admin/users/{}", w.riya),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "has_signed_in"})
        )
    );
    let (status, _) = call(
        h,
        Method::DELETE,
        &format!("/api/admin/users/{}", uuid::Uuid::now_v7()),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = call(h, Method::DELETE, &user_uri, &w.asha_s, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        scalar_i64(
            h,
            &format!("select count(*) from app.users where id = '{invitee}'")
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            h,
            &format!("select count(*) from app.invitations where user_id = '{invitee}'")
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(h, &format!("select count(*) from app.audit_events where action = 'user.deleted' and target_id = '{invitee}'")).await,
        1
    );
    // The address is free again.
    let (status, _) = call(
        h,
        Method::POST,
        "/api/admin/invitations/studio",
        &w.asha_s,
        Some(json!({"display_name": "Hire", "email": "hire@freelance.io", "role_id": h.roles.freelancer, "is_freelancer": true, "access_ends_on": "2027-01-31"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

// ---------------------------------------------------------------------------------------------
// S-10: display names
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn display_names_refuse_line_breaks_bidi_controls_and_links(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = format!("/api/projects/{}/invitations", w.p1);
    for name in [
        "Riya\nClick here",
        "Riya\u{202E}moc.evil",
        "Visit https://evil.example",
        "Riya evil.com",
    ] {
        for (route, body) in [
            (
                uri.as_str(),
                invite(name, "x@kestrel.com", h.roles.client_reviewer),
            ),
            (
                "/api/admin/invitations/studio",
                json!({"display_name": name, "email": "x@xperie.nz", "role_id": h.roles.lead, "is_freelancer": false}),
            ),
        ] {
            let (status, out) = call(h, Method::POST, route, &w.asha_s, Some(body)).await;
            assert_eq!(
                (status, out),
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    json!({"error": "invalid_display_name"})
                ),
                "{name:?} {route}"
            );
        }
    }
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.users where email in ('x@kestrel.com', 'x@xperie.nz')"
        )
        .await,
        0
    );
}

// ---------------------------------------------------------------------------------------------
// S-6 / P-10: client contact details
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_contact_details_need_view_client_contacts(pool: PgPool) {
    use domain::capability::Cap;
    use domain::principal::{ProjectScope, Side};
    let w = world(pool).await;
    let h = &w.h;
    let coord = h
        .studio
        .role(
            Side::Studio,
            "Coordinator",
            Some(ProjectScope::All),
            &[Cap::ProjectView, Cap::ClientInvite],
        )
        .await
        .unwrap();
    let cora = h
        .studio
        .staff("Cora", "cora@xperie.nz", coord)
        .await
        .unwrap();
    let cora_s = h.session_for(cora).await;
    let people = format!("/api/projects/{}/people", w.p1);
    let (status, body) = call(h, Method::GET, &people, &cora_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let riya = &body["people"][0];
    assert_eq!(riya["name"], "Riya");
    assert!(
        riya.get("email").is_none() && riya.get("phone").is_none(),
        "{body}"
    );
    let (_, body) = call(h, Method::GET, &people, &w.asha_s, None).await;
    assert_eq!(body["people"][0]["email"], "riya@kestrel.com");
}

// ---------------------------------------------------------------------------------------------
// Task 17: who can confirm
// ---------------------------------------------------------------------------------------------

pub async fn invited_member(
    w: &World,
    name: &str,
    email: &str,
    role: RoleId,
    expires: chrono::DateTime<chrono::Utc>,
    revoked: bool,
) -> UserId {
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
        .member(w.p1, user, Some(role), MemberStatus::Invited)
        .await
        .unwrap();
    let inv = h
        .studio
        .invitation(db::testing::NewInvitation {
            side: domain::principal::Side::Client,
            identifier: email,
            user_id: user,
            role_id: role,
            project_id: Some(w.p1),
            invited_by: w.asha,
            expires_at: expires,
        })
        .await
        .unwrap();
    if revoked {
        sqlx::query(
            "update app.invitations set revoked_at = expires_at - interval '1 day' where id = $1",
        )
        .bind(inv.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    }
    user
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn has_a_confirmer_counts_only_people_who_can_still_get_in(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let people = format!("/api/projects/{}/people", w.p1);
    let (_, body) = call(h, Method::GET, &people, &w.asha_s, None).await;
    assert_eq!(body["has_confirmer"], true);
    assert_eq!(body["people"][0]["can_confirm"], true);
    let roles: Vec<(String, bool)> = body["roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["name"].as_str().unwrap().to_string(),
                r["can_confirm"].as_bool().unwrap(),
            )
        })
        .collect();
    assert!(
        roles.contains(&("Client lead".into(), true))
            && roles.contains(&("Client reviewer".into(), false)),
        "{roles:?}"
    );

    // Riya leaves; an expired and a withdrawn invitation of client leads do not count.
    h.studio
        .set_member_status(w.p1, w.riya, MemberStatus::Removed)
        .await
        .unwrap();
    let now = t0();
    invited_member(
        &w,
        "Old",
        "old@kestrel.com",
        h.roles.client_lead,
        now - chrono::Duration::days(1),
        false,
    )
    .await;
    invited_member(
        &w,
        "Gone",
        "gone@kestrel.com",
        h.roles.client_lead,
        now + chrono::Duration::days(3),
        true,
    )
    .await;
    let (_, body) = call(h, Method::GET, &people, &w.asha_s, None).await;
    assert_eq!(body["has_confirmer"], false, "{body}");
    // Sending is not refused for it (Plan 3B D8): the studio records the client's confirmation.
    // Task 7 adds the `no_client_confirmer` notice and its own test.
    h.studio
        .milestone(
            w.p1,
            0,
            "Delivery",
            MilestoneKind::Delivery,
            day(2026, 12, 10),
            day(2026, 12, 20),
        )
        .await
        .unwrap();
    let (status, body) = call(
        h,
        Method::POST,
        &format!("/api/projects/{}/plan/send", w.p1),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // A live invitation counts.
    invited_member(
        &w,
        "New",
        "new@kestrel.com",
        h.roles.client_lead,
        now + chrono::Duration::days(3),
        false,
    )
    .await;
    let (_, body) = call(h, Method::GET, &people, &w.asha_s, None).await;
    assert_eq!(body["has_confirmer"], true);
}

async fn sent_plan(w: &World) {
    sqlx::query(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '[]', $3, now())",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(w.asha.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_last_confirmer_can_go_and_the_studio_records(pool: PgPool) {
    // Plan 3B D8: no gate assumes a client login. The last client person who could confirm the
    // sent plan may change role, leave and be deactivated; the people list says nobody can
    // confirm (information for the warning), and the studio records the client's decision.
    let w = world(pool).await;
    let h = &w.h;
    sent_plan(&w).await;
    let person = format!("/api/projects/{}/people/{}", w.p1, w.riya);
    let people = format!("/api/projects/{}/people", w.p1);
    let (status, _) = call(
        h,
        Method::PATCH,
        &person,
        &w.asha_s,
        Some(json!({"role_id": h.roles.client_reviewer})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = call(h, Method::GET, &people, &w.asha_s, None).await;
    assert_eq!(body["has_confirmer"], false, "{body}");
    let (status, _) = call(
        h,
        Method::PATCH,
        &person,
        &w.asha_s,
        Some(json!({"role_id": h.roles.client_lead})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call(h, Method::DELETE, &person, &w.asha_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        member_status(h, w.p1, w.riya).await.as_deref(),
        Some("removed")
    );
    let (status, _) = call(
        h,
        Method::PATCH,
        &format!("/api/admin/users/{}", w.riya),
        &w.asha_s,
        Some(json!({"status": "deactivated"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = call(h, Method::GET, &people, &w.asha_s, None).await;
    assert_eq!(body["has_confirmer"], false, "{body}");
    // The plan still waits, for the studio to record the client's confirmation.
    let waiting: i64 = sqlx::query_scalar(
        "select count(*) from app.plan_snapshots where project_id = $1 and status = 'sent'",
    )
    .bind(w.p1.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(waiting, 1);
}

// ---------------------------------------------------------------------------------------------
// Task 18: change a client person's project role
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_studio_can_change_a_client_persons_project_role(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let mia = h
        .studio
        .client(w.kestrel, "Mia", "mia@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(
            w.p1,
            mia,
            Some(h.roles.client_reviewer),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    let uri = format!("/api/projects/{}/people/{mia}", w.p1);
    // Not for a client lead; not to a studio role.
    let (status, _) = call(
        h,
        Method::PATCH,
        &uri,
        &w.riya_s,
        Some(json!({"role_id": h.roles.client_lead})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body) = call(
        h,
        Method::PATCH,
        &uri,
        &w.asha_s,
        Some(json!({"role_id": h.roles.lead})),
    )
    .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "role_side_mismatch"})
        )
    );

    let (status, _) = call(
        h,
        Method::PATCH,
        &uri,
        &w.asha_s,
        Some(json!({"role_id": h.roles.client_lead})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, people) = call(
        h,
        Method::GET,
        &format!("/api/projects/{}/people", w.p1),
        &w.asha_s,
        None,
    )
    .await;
    let row = people["people"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "Mia")
        .unwrap()
        .clone();
    assert_eq!(
        (row["role_name"].clone(), row["can_confirm"].clone()),
        (json!("Client lead"), json!(true))
    );
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.audit_events where action = 'project_member.role_changed'"
        )
        .await,
        1
    );

    // An invited person's pending invitation follows, so accepting keeps the new role.
    let nia = invited_member(
        &w,
        "Nia",
        "nia@kestrel.com",
        h.roles.client_reviewer,
        t0() + chrono::Duration::days(3),
        false,
    )
    .await;
    let (status, _) = call(
        h,
        Method::PATCH,
        &format!("/api/projects/{}/people/{nia}", w.p1),
        &w.asha_s,
        Some(json!({"role_id": h.roles.client_lead})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let inv_role: uuid::Uuid =
        sqlx::query_scalar("select role_id from app.invitations where user_id = $1")
            .bind(nia.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(inv_role, h.roles.client_lead.as_uuid());
}

// ---------------------------------------------------------------------------------------------
// Task 19: studio people on a project; Task 15: deactivation; Task 16: access end
// ---------------------------------------------------------------------------------------------

pub struct Work {
    pub arjun: UserId,
    pub arjun_s: String,
    pub review: MilestoneId,
    pub other: MilestoneId,
}

/// Artist Arjun (assigned scope) is a member of P1 through one milestone and one task.
pub async fn work(w: &World) -> Work {
    let h = &w.h;
    let arjun = h
        .studio
        .staff("Arjun", "arjun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let arjun_s = h.session_for(arjun).await;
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
    let other = h
        .studio
        .milestone(
            w.p1,
            1,
            "Delivery",
            MilestoneKind::Delivery,
            day(2026, 12, 9),
            day(2026, 12, 20),
        )
        .await
        .unwrap();
    h.studio.assign(w.p1, arjun).await.unwrap();
    sqlx::query("insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) values ($1, $2, $3, $4)")
        .bind(review.as_uuid())
        .bind(arjun.as_uuid())
        .bind(h.studio.id.as_uuid())
        .bind(w.p1.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    h.studio
        .task(
            other,
            0,
            "Comp",
            day(2026, 12, 10),
            day(2026, 12, 12),
            Some(arjun),
        )
        .await
        .unwrap();
    Work {
        arjun,
        arjun_s,
        review,
        other,
    }
}

pub async fn assignments(h: &Harness, user: UserId) -> (i64, i64) {
    (
        scalar_i64(
            h,
            &format!("select count(*) from app.milestone_assignees where user_id = '{user}'"),
        )
        .await,
        scalar_i64(
            h,
            &format!("select count(*) from app.tasks where assignee_user_id = '{user}'"),
        )
        .await,
    )
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_people_on_a_project_can_be_listed_and_removed(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let wk = work(&w).await;
    let project = format!("/api/projects/{}", w.p1);
    assert_eq!(
        call(h, Method::GET, &project, &wk.arjun_s, None).await.0,
        StatusCode::OK
    );
    let list = format!("{project}/studio-people");
    let (status, body) = call(h, Method::GET, &list, &w.asha_s, None).await;
    assert_eq!(status, StatusCode::OK);
    // UX 10.7: each person's role, and whether they lead the project (its contact), made it,
    // or reach every project by their role.
    assert_eq!(
        body,
        json!([{
            "user_id": wk.arjun,
            "name": "Arjun",
            "is_freelancer": false,
            "role_name": "Artist (limited)",
            "contact": false,
            "creator": false,
            "reaches_all": false
        }])
    );
    // Clients never see it.
    assert_eq!(
        call(h, Method::GET, &list, &w.riya_s, None).await.0,
        StatusCode::NOT_FOUND
    );

    let (status, _) = call(
        h,
        Method::DELETE,
        &format!("{list}/{}", wk.arjun),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(assignments(h, wk.arjun).await, (0, 0));
    assert_eq!(
        call(h, Method::GET, &project, &wk.arjun_s, None).await.0,
        StatusCode::NOT_FOUND
    );
    let (_, body) = call(h, Method::GET, &list, &w.asha_s, None).await;
    assert_eq!(body, json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_last_unassignment_ends_project_access(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let wk = work(&w).await;
    let project = format!("/api/projects/{}", w.p1);
    let assignees = format!("{project}/milestones/{}/assignees", wk.review);
    // One assignment left (the task): access stays.
    let (status, _) = call(
        h,
        Method::PUT,
        &assignees,
        &w.asha_s,
        Some(json!({"user_ids": []})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        call(h, Method::GET, &project, &wk.arjun_s, None).await.0,
        StatusCode::OK
    );
    // The task is unassigned: no assignment left, access ends.
    let task: uuid::Uuid =
        sqlx::query_scalar("select id from app.tasks where assignee_user_id = $1")
            .bind(wk.arjun.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let (status, _) = call(
        h,
        Method::PATCH,
        &format!("{project}/milestones/{}/tasks/{task}", wk.other),
        &w.asha_s,
        Some(json!({"assignee_user_id": null, "accept_access_ends": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        call(h, Method::GET, &project, &wk.arjun_s, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.audit_events where action = 'project_member.released'"
        )
        .await,
        1
    );
    // Assigning again brings access back.
    let (status, _) = call(
        h,
        Method::PUT,
        &assignees,
        &w.asha_s,
        Some(json!({"user_ids": [wk.arjun]})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        call(h, Method::GET, &project, &wk.arjun_s, None).await.0,
        StatusCode::OK
    );
}

/// Audit 23 Dec, round 3, 3.1: the project's creator or contact leads it (D1), so moving their
/// last milestone and task to someone else never takes them off it, with or without consent.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_the_leads_last_work_keeps_the_lead_on_the_project(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let wk = work(&w).await;
    // Built-in Artists: they assign work, and share on the projects they lead.
    let artist = builtin_artist(h).await;
    sqlx::query("update app.studio_memberships set role_id = $2 where user_id = $1")
        .bind(wk.arjun.as_uuid())
        .bind(artist.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let omar = h
        .studio
        .staff("Omar", "omar@xperie.nz", artist)
        .await
        .unwrap();
    let omar_s = h.session_for(omar).await;
    h.studio.assign(w.p1, omar).await.unwrap();
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", artist)
        .await
        .unwrap();
    h.studio.assign(w.p1, lena).await.unwrap();
    // Arjun made the project; Lena is the client's contact.
    sqlx::query("update app.projects set created_by = $2, contact_user_id = $3 where id = $1")
        .bind(w.p1.as_uuid())
        .bind(wk.arjun.as_uuid())
        .bind(lena.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let lena_s = h.session_for(lena).await;
    let lena_task = h
        .studio
        .task(
            wk.other,
            1,
            "Grade",
            day(2026, 12, 13),
            day(2026, 12, 14),
            Some(lena),
        )
        .await
        .unwrap();
    let project = format!("/api/projects/{}", w.p1);
    // Omar, an artist, takes the milestone with consent: nobody is asked about, nobody goes.
    let (status, body) = call(
        h,
        Method::PUT,
        &format!("{project}/milestones/{}/assignees", wk.review),
        &omar_s,
        Some(json!({"user_ids": [omar], "accept_access_ends": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    // ...and the creator's last task, without consent: no question names the Lead.
    let task: uuid::Uuid =
        sqlx::query_scalar("select id from app.tasks where assignee_user_id = $1")
            .bind(wk.arjun.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let (status, body) = call(
        h,
        Method::PATCH,
        &format!("{project}/milestones/{}/tasks/{task}", wk.other),
        &omar_s,
        Some(json!({"assignee_user_id": omar})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    // The contact's only task goes too, with consent.
    let (status, body) = call(
        h,
        Method::DELETE,
        &format!(
            "{project}/milestones/{}/tasks/{lena_task}?accept_access_ends=true",
            wk.other
        ),
        &omar_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(assignments(h, wk.arjun).await, (0, 0));
    assert_eq!(assignments(h, lena).await, (0, 0));
    for (who, s) in [(wk.arjun, &wk.arjun_s), (lena, &lena_s)] {
        assert_eq!(member_status(h, w.p1, who).await.as_deref(), Some("active"));
        let (status, me) = call(h, Method::GET, "/api/me", s, None).await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            me["project_caps"][w.p1.to_string()]
                .as_array()
                .is_some_and(|c| c.iter().any(|k| k == "version.share")),
            "{me}"
        );
    }
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.audit_events where action = 'project_member.released'"
        )
        .await,
        0
    );
    // An assignment-only artist still goes with their last work: asked first.
    let (status, body) = call(
        h,
        Method::PUT,
        &format!("{project}/milestones/{}/assignees", wk.review),
        &w.asha_s,
        Some(json!({"user_ids": [lena]})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, body) = call(
        h,
        Method::PATCH,
        &format!("{project}/milestones/{}/tasks/{task}", wk.other),
        &w.asha_s,
        Some(json!({"assignee_user_id": lena})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["people"][0]["user_id"], json!(omar), "{body}");
}

/// A review draft on `milestone`, made by `by`. Returns its id.
async fn draft(h: &Harness, milestone: MilestoneId, by: UserId) -> uuid::Uuid {
    h.studio
        .version(NewVersion {
            milestone,
            kind: "review",
            number: 1,
            shared_as: None,
            released: false,
            created_by: by,
            items: &[],
        })
        .await
        .unwrap()
}

/// `(status, guest)` of `user`'s membership of `project`.
async fn membership(h: &Harness, project: ProjectId, user: UserId) -> (String, bool) {
    sqlx::query_as(
        "select status, guest from app.project_members where project_id = $1 and user_id = $2",
    )
    .bind(project.as_uuid())
    .bind(user.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

/// Audit 23 Dec, round 4, 7.1 (tc #3): the studio deletes a milestone whose only assignees are
/// the project's creator and an artist asked to check a draft, accepting that access ends. The
/// creator stays a Lead; the artist stays as a guest with the check still asked. One
/// `project_member.guest_added`, no `project_member.released`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deleting_a_milestone_keeps_the_creator_and_open_review_work(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let wk = work(&w).await;
    let artist = builtin_artist(h).await;
    let cleo = h
        .studio
        .staff("Cleo", "cleo@xperie.nz", artist)
        .await
        .unwrap();
    h.studio.assign(w.p1, cleo).await.unwrap();
    sqlx::query("update app.projects set created_by = $2 where id = $1")
        .bind(w.p1.as_uuid())
        .bind(cleo.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let omar = h
        .studio
        .staff("Omar", "omar@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    h.studio.assign(w.p1, omar).await.unwrap();
    let extra = h
        .studio
        .milestone(
            w.p1,
            2,
            "Extra",
            MilestoneKind::Internal,
            day(2026, 12, 21),
            day(2026, 12, 22),
        )
        .await
        .unwrap();
    for who in [cleo, omar] {
        sqlx::query(
            "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
             values ($1, $2, $3, $4)",
        )
        .bind(extra.as_uuid())
        .bind(who.as_uuid())
        .bind(h.studio.id.as_uuid())
        .bind(w.p1.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    }
    // Omar was asked to check Arjun's draft on another milestone.
    let v = draft(h, wk.review, wk.arjun).await;
    sqlx::query(
        "insert into app.qc_requests (studio_id, project_id, version_id, asked_by, checker_id, \
         asked_at) select studio_id, project_id, id, $2, $3, now() from app.versions where id = $1",
    )
    .bind(v)
    .bind(wk.arjun.as_uuid())
    .bind(omar.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (status, body) = call(
        h,
        Method::DELETE,
        &format!(
            "/api/projects/{}/milestones/{extra}?accept_access_ends=true",
            w.p1
        ),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(membership(h, w.p1, cleo).await, ("active".into(), false));
    let cleo_s = h.session_for(cleo).await;
    let (_, me) = call(h, Method::GET, "/api/me", &cleo_s, None).await;
    assert!(
        me["project_caps"][w.p1.to_string()]
            .as_array()
            .is_some_and(|c| c.iter().any(|k| k == "version.share")),
        "{me}"
    );
    assert_eq!(membership(h, w.p1, omar).await, ("active".into(), true));
    assert_eq!(
        scalar_i64(
            h,
            &format!(
                "select count(*) from app.qc_requests where version_id = '{v}' and state = 'asked'"
            )
        )
        .await,
        1
    );
    let kept: Vec<Value> = sqlx::query_scalar(
        "select data from app.audit_events where action = 'project_member.guest_added'",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        kept,
        vec![json!({ "user": omar, "reason": "review_work_open" })]
    );
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.audit_events where action = 'project_member.released'"
        )
        .await,
        0
    );
}

/// Audit 23 Dec, round 4, 7.2: a share someone pressed does not keep them on as a guest once
/// their last work moves away. They are asked about first and released, and the share is refused
/// at the end of its hold, as before.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_waiting_share_alone_does_not_keep_someone_on(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let wk = work(&w).await;
    // Arjun pressed Share on his draft: it waits out the hold.
    let v = draft(h, wk.review, wk.arjun).await;
    sqlx::query(
        "insert into app.pending_shares (version_id, studio_id, project_id, milestone_id, \
         asked_by, asked_at, due_at) \
         select id, studio_id, project_id, milestone_id, $2, $3, $3 from app.versions \
         where id = $1",
    )
    .bind(v)
    .bind(wk.arjun.as_uuid())
    .bind(domain::clock::Clock::now(&*h.clock))
    .execute(&h.db.admin)
    .await
    .unwrap();
    let project = format!("/api/projects/{}", w.p1);
    let (status, body) = call(
        h,
        Method::PUT,
        &format!("{project}/milestones/{}/assignees", wk.review),
        &w.asha_s,
        Some(json!({"user_ids": []})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let task: uuid::Uuid =
        sqlx::query_scalar("select id from app.tasks where assignee_user_id = $1")
            .bind(wk.arjun.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let task_uri = format!("{project}/milestones/{}/tasks/{task}", wk.other);
    // His last work: he is named first, the share does not count as work.
    let (status, body) = call(
        h,
        Method::PATCH,
        &task_uri,
        &w.asha_s,
        Some(json!({"assignee_user_id": null})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["people"][0]["user_id"], json!(wk.arjun), "{body}");
    let (status, body) = call(
        h,
        Method::PATCH,
        &task_uri,
        &w.asha_s,
        Some(json!({"assignee_user_id": null, "accept_access_ends": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(
        membership(h, w.p1, wk.arjun).await,
        ("removed".into(), false)
    );
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.audit_events where action = 'project_member.guest_added'"
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.audit_events where action = 'project_member.released'"
        )
        .await,
        1
    );
    // The hold ends: refused, nothing reaches the client.
    let ran = h.five_minutes_later().await;
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert!(
        matches!(ran[0].1, db::share_queue::Ran::Refused(_)),
        "{ran:?}"
    );
    assert_eq!(
        scalar_i64(h, "select count(*) from app.pending_shares").await,
        0
    );
    assert_eq!(
        scalar_i64(
            h,
            &format!(
                "select count(*) from app.versions where id = '{v}' and visibility = 'internal'"
            )
        )
        .await,
        1
    );
}

/// A studio comment by `by` on a new draft of `milestone`, given to `to` and left at `status`.
async fn comment_given_to(
    h: &Harness,
    by: UserId,
    (project, milestone): (ProjectId, MilestoneId),
    to: UserId,
    status: &str,
) -> uuid::Uuid {
    let file = h
        .studio
        .file(db::testing::NewFile::ready(
            project, "review", "hero.mp4", by,
        ))
        .await
        .unwrap();
    let slot = h.studio.slot(milestone, 0, "Hero", by).await.unwrap();
    let v = h
        .studio
        .version(NewVersion {
            items: &[(slot, file)],
            ..NewVersion::internal(milestone, 9, by)
        })
        .await
        .unwrap();
    let item: uuid::Uuid =
        sqlx::query_scalar("select id from app.version_items where version_id = $1")
            .bind(v)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let comment = h
        .studio
        .comment(db::testing::NewComment {
            side: "studio",
            status: "open",
            body: "Fix the cap",
            ..db::testing::NewComment::draft(item, by)
        })
        .await
        .unwrap();
    sqlx::query(
        "insert into app.comment_assignments (comment_id, studio_id, project_id, assignee_id, \
         assigned_by, assigned_at) select id, studio_id, project_id, $2, $3, now() \
         from app.comments where id = $1",
    )
    .bind(comment)
    .bind(to.as_uuid())
    .bind(by.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    sqlx::query("update app.comments set status = $2 where id = $1")
        .bind(comment)
        .bind(status)
        .execute(&h.db.admin)
        .await
        .unwrap();
    comment
}

/// Audit 23 Dec, round 5, 6.3: deleting a milestone takes off the project whoever had only that
/// work there, and with them the comments still given to them (here a resolved one), as taking
/// someone off by hand does: one `comment.unassigned` audit row, reason `left_project`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_milestone_delete_takes_the_closed_comments_of_whoever_goes(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let wk = work(&w).await;
    let omar = h
        .studio
        .staff("Omar", "omar@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    h.studio.assign(w.p1, omar).await.unwrap();
    let extra = h
        .studio
        .milestone(
            w.p1,
            2,
            "Extra",
            MilestoneKind::Internal,
            day(2026, 12, 21),
            day(2026, 12, 22),
        )
        .await
        .unwrap();
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(extra.as_uuid())
    .bind(omar.as_uuid())
    .bind(h.studio.id.as_uuid())
    .bind(w.p1.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let comment = comment_given_to(h, w.asha, (w.p1, wk.review), omar, "resolved").await;
    let (status, body) = call(
        h,
        Method::DELETE,
        &format!(
            "/api/projects/{}/milestones/{extra}?accept_access_ends=true",
            w.p1
        ),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(membership(h, w.p1, omar).await, ("removed".into(), false));
    assert_eq!(
        scalar_i64(
            h,
            &format!("select count(*) from app.comment_assignments where assignee_id = '{omar}'")
        )
        .await,
        0
    );
    let unassigned: Vec<(uuid::Uuid, Value)> = sqlx::query_as(
        "select target_id, data from app.audit_events where action = 'comment.unassigned'",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        unassigned,
        vec![(
            comment,
            json!({ "project": w.p1, "before": { "assignee": omar }, "after": { "assignee": null }, "reason": "left_project" })
        )]
    );
}

/// Audit 23 Dec, round 5, 6.5: `app.keeps_as_guest` and `app.guest_is_spent` count a waiting share
/// differently, on purpose. Arjun's last work goes while a fix given to him is open and his own
/// share waits: he stays as a guest for the fix. Once the fix is resolved he still stays, because
/// his share waits out its hold; when it is gone he is let go.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_guest_whose_share_waits_stays_until_the_hold_ends(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let wk = work(&w).await;
    let comment = comment_given_to(h, w.asha, (w.p1, wk.review), wk.arjun, "open").await;
    let v = draft(h, wk.review, wk.arjun).await;
    sqlx::query(
        "insert into app.pending_shares (version_id, studio_id, project_id, milestone_id, \
         asked_by, asked_at, due_at) \
         select id, studio_id, project_id, milestone_id, $2, $3, $3 from app.versions \
         where id = $1",
    )
    .bind(v)
    .bind(wk.arjun.as_uuid())
    .bind(domain::clock::Clock::now(&*h.clock))
    .execute(&h.db.admin)
    .await
    .unwrap();
    let project = format!("/api/projects/{}", w.p1);
    let (status, body) = call(
        h,
        Method::PUT,
        &format!("{project}/milestones/{}/assignees", wk.review),
        &w.asha_s,
        Some(json!({"user_ids": []})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let task: uuid::Uuid =
        sqlx::query_scalar("select id from app.tasks where assignee_user_id = $1")
            .bind(wk.arjun.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let (status, body) = call(
        h,
        Method::PATCH,
        &format!("{project}/milestones/{}/tasks/{task}", wk.other),
        &w.asha_s,
        Some(json!({"assignee_user_id": null, "accept_access_ends": true})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(membership(h, w.p1, wk.arjun).await, ("active".into(), true));

    let spent = async || -> i32 {
        sqlx::query_scalar("select app.release_spent_guests(now())")
            .fetch_one(&h.db.admin)
            .await
            .unwrap()
    };
    sqlx::query("update app.comments set status = 'resolved' where id = $1")
        .bind(comment)
        .execute(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(spent().await, 0, "the share still waits");
    assert_eq!(membership(h, w.p1, wk.arjun).await, ("active".into(), true));
    sqlx::query("delete from app.pending_shares where version_id = $1")
        .bind(v)
        .execute(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(spent().await, 1, "nothing keeps him now");
    assert_eq!(
        membership(h, w.p1, wk.arjun).await,
        ("removed".into(), true)
    );
}

/// Audit 23 Dec, round 3, 3.4: setting the contact and taking the creator or contact off the
/// project follow one rule: the project's `version.share` or `users.manage` (migration 0145's).
/// A role reaching every project without either does neither.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_rule_sets_the_contact_and_removes_the_lead(pool: PgPool) {
    use domain::capability::Cap;
    use domain::principal::{ProjectScope, Side};
    let w = world(pool).await;
    let h = &w.h;
    let wk = work(&w).await;
    sqlx::query("update app.projects set created_by = $2 where id = $1")
        .bind(w.p1.as_uuid())
        .bind(wk.arjun.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let base = [
        Cap::ProjectView,
        Cap::ProjectEdit,
        Cap::TaskAssign,
        Cap::PeopleViewArtistNames,
    ];
    let coordinator = h
        .studio
        .role(Side::Studio, "Coordinator", Some(ProjectScope::All), &base)
        .await
        .unwrap();
    let people = h
        .studio
        .role(
            Side::Studio,
            "People manager",
            Some(ProjectScope::All),
            &[base.as_slice(), &[Cap::UsersManage]].concat(),
        )
        .await
        .unwrap();
    let pat = h
        .studio
        .staff("Pat", "pat@xperie.nz", coordinator)
        .await
        .unwrap();
    let pat_s = h.session_for(pat).await;
    let uma = h
        .studio
        .staff("Uma", "uma@xperie.nz", people)
        .await
        .unwrap();
    let uma_s = h.session_for(uma).await;
    let contact = format!("/api/projects/{}/contact", w.p1);
    let remove = format!("/api/projects/{}/studio-people/{}", w.p1, wk.arjun);

    // Pat reaches every project but neither leads nor manages people.
    let (status, body) = call(h, Method::GET, &contact, &pat_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["can_set"], json!(false));
    let clear = json!({ "user_id": null });
    assert_eq!(
        call(h, Method::PUT, &contact, &pat_s, Some(clear.clone()))
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(h, Method::DELETE, &remove, &pat_s, None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        member_status(h, w.p1, wk.arjun).await.as_deref(),
        Some("active")
    );

    // Uma manages people: she may do both.
    let (status, body) = call(h, Method::GET, &contact, &uma_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["can_set"], json!(true));
    let (status, body) = call(h, Method::PUT, &contact, &uma_s, Some(clear)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let (status, body) = call(h, Method::DELETE, &remove, &uma_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(
        member_status(h, w.p1, wk.arjun).await.as_deref(),
        Some("removed")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivating_someone_removes_their_assignments(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let wk = work(&w).await;
    let (status, _) = call(
        h,
        Method::PATCH,
        &format!("/api/admin/users/{}", wk.arjun),
        &w.asha_s,
        Some(json!({"status": "deactivated"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(assignments(h, wk.arjun).await, (0, 0));
    assert_eq!(
        scalar_i64(
            h,
            "select count(*) from app.audit_events where action = 'user.assignments_removed'"
        )
        .await,
        1
    );
    // The milestone is not frozen: its assignees can be saved again.
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let (status, _) = call(
        h,
        Method::PUT,
        &format!("/api/projects/{}/milestones/{}/assignees", w.p1, wk.review),
        &w.asha_s,
        Some(json!({"user_ids": [lena]})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_whose_access_ended_is_marked_not_assignable_and_not_previewable(
    pool: PgPool,
) {
    let w = world(pool).await;
    let h = &w.h;
    let wk = work(&w).await;
    // t0 is 1 Dec 2026: access that ended on 30 Nov is over.
    let fran = h
        .studio
        .freelancer(
            "Fran",
            "fran@freelance.io",
            h.roles.freelancer,
            day(2026, 11, 30),
        )
        .await
        .unwrap();
    let fern = h
        .studio
        .freelancer(
            "Fern",
            "fern@freelance.io",
            h.roles.freelancer,
            day(2027, 1, 31),
        )
        .await
        .unwrap();

    let (_, users) = call(h, Method::GET, "/api/admin/users", &w.asha_s, None).await;
    let ended = |name: &str| {
        users
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["display_name"] == name)
            .unwrap()["access_ended"]
            .clone()
    };
    assert_eq!((ended("Fran"), ended("Fern")), (json!(true), json!(false)));

    let (_, people) = call(
        h,
        Method::GET,
        &format!("/api/projects/{}/assignable-people", w.p1),
        &w.asha_s,
        None,
    )
    .await;
    let ids: Vec<&str> = people
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["user_id"].as_str().unwrap())
        .collect();
    assert!(
        !ids.contains(&fran.to_string().as_str()) && ids.contains(&fern.to_string().as_str()),
        "{people}"
    );
    let (status, body) = call(
        h,
        Method::PUT,
        &format!("/api/projects/{}/milestones/{}/assignees", w.p1, wk.review),
        &w.asha_s,
        Some(json!({"user_ids": [wk.arjun, fran]})),
    )
    .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "invalid_assignee"})
        )
    );
    let (status, body) = call(
        h,
        Method::POST,
        &format!("/api/admin/preview/{fran}"),
        &w.asha_s,
        None,
    )
    .await;
    assert_eq!(
        (status, body),
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({"error": "preview_access_ended"})
        )
    );

    // Moving the end date (or changing the role) ends the person's sessions.
    let fern_s = h.session_for(fern).await;
    assert_eq!(h.me(&fern_s).await.status(), StatusCode::OK);
    let (status, _) = call(
        h,
        Method::PATCH,
        &format!("/api/admin/users/{fern}"),
        &w.asha_s,
        Some(json!({"access_ends_on": "2027-02-28"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(h.me(&fern_s).await.status(), StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        h,
        Method::PATCH,
        &format!("/api/admin/users/{}", wk.arjun),
        &w.asha_s,
        Some(json!({"role_id": h.roles.lead})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(h.me(&wk.arjun_s).await.status(), StatusCode::UNAUTHORIZED);
}

/// Final review S1: how each active person is told now: the channels they have, and whether it
/// is night for them. A client inviter gets none of it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_say_how_they_are_told_now(pool: PgPool) {
    use domain::clock::Clock;
    let w = world(pool).await;
    let h = &w.h;
    let path = format!("/api/projects/{}/people", w.p1);
    let riya = async || -> Value {
        let (status, body) = call(h, Method::GET, &path, &w.asha_s, None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let people = body["people"].as_array().unwrap();
        people.iter().find(|p| p["name"] == "Riya").unwrap()["told"].clone()
    };
    // 20:30 UTC: 02:00 in India, 15:30 in New York, 21:30 or 22:30 in Berlin.
    let late = h
        .clock
        .now()
        .date_naive()
        .and_hms_opt(20, 30, 0)
        .unwrap()
        .and_utc();
    h.clock.set(late);
    // Email only, in the studio's zone until hers is known.
    assert_eq!(
        riya().await,
        json!({ "email": true, "whatsapp": false, "quiet": true })
    );
    // Her own zone decides; a number counts once she saw the WhatsApp notice.
    for (tz, quiet) in [("America/New_York", false), ("Europe/Berlin", true)] {
        sqlx::query(
            "insert into app.notify_profiles \
               (user_id, studio_id, time_zone, time_zone_source, whatsapp_informed_at) \
             select id, studio_id, $2, 'manual', now() from app.users where id = $1 \
             on conflict (user_id) do update set time_zone = excluded.time_zone, \
               time_zone_source = 'manual', whatsapp_informed_at = now()",
        )
        .bind(w.riya.as_uuid())
        .bind(tz)
        .execute(&h.db.admin)
        .await
        .unwrap();
        sqlx::query("update app.users set phone = '+919800000017' where id = $1")
            .bind(w.riya.as_uuid())
            .execute(&h.db.admin)
            .await
            .unwrap();
        assert_eq!(
            riya().await,
            json!({ "email": true, "whatsapp": true, "quiet": quiet }),
            "{tz}"
        );
    }
    // She said STOP, and her address bounced.
    sqlx::query(
        "update app.notify_profiles set whatsapp_opted_out_at = now(), \
           whatsapp_opt_out_source = 'portal', email_suppressed_at = now(), \
           email_suppressed_reason = 'bounce', email_suppressed_address = 'RIYA@kestrel.com' \
         where user_id = $1",
    )
    .bind(w.riya.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let told = riya().await;
    assert_eq!(
        (&told["email"], &told["whatsapp"]),
        (&json!(false), &json!(false))
    );
    let (_, body) = call(h, Method::GET, &path, &w.riya_s, None).await;
    assert!(!body.to_string().contains("told"), "{body}");
}
