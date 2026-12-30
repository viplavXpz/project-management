//! Invitations (Task 8): studio staff/freelancer invitations, client project invitations,
//! revoke/resend, delivery without any token, acceptance by normal sign-in and the audit trail.
//! Runs under a real `xp_app` login (forced RLS) with fake providers and a `FixedClock`.

use std::time::Duration;

use crate::common::*;
use axum::{
    body::Body,
    http::{Request, Response, StatusCode, header},
};
use chrono::{DateTime, Utc};
use db::testing::MemberStatus;
use db::tx::with_user;
use domain::capability::Cap;
use domain::clock::Clock;
use domain::ids::{ClientCompanyId, ProjectId, RoleId, UserId};
use domain::principal::{ProjectScope, Side};
use providers::EmailMessage;
use serde_json::{Value, json};
use sqlx::PgPool;

/// Where a client invitation leads when nothing waits yet: the project itself (owner answer 3).
fn project_link(p: ProjectId) -> String {
    format!("http://localhost:5173/projects/{p}")
}

struct World {
    h: Harness,
    asha: UserId,
    asha_s: String,
    riya: UserId,
    riya_s: String,
    kestrel: ClientCompanyId,
    p1: ProjectId,
    p2: ProjectId,
}

/// Admin Asha; Riya (Client lead, active) on P1 of Kestrel; P2 belongs to Osprey (Riya has no
/// access to it).
async fn world(pool: PgPool) -> World {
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
    let p2 = h.studio.project(osprey, "P2", "Brand reel").await.unwrap();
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
        p1,
        p2,
    }
}

async fn post(h: &Harness, uri: &str, session: Option<&str>, body: Value) -> Response<Body> {
    let mut req = Request::post(uri).header(header::CONTENT_TYPE, "application/json");
    if let Some(s) = session {
        req = req.header(header::COOKIE, format!("xp_session={s}"));
    }
    h.send(req.body(Body::from(body.to_string())).unwrap())
        .await
}

async fn post_empty(h: &Harness, uri: &str, session: Option<&str>) -> Response<Body> {
    let mut req = Request::post(uri);
    if let Some(s) = session {
        req = req.header(header::COOKIE, format!("xp_session={s}"));
    }
    h.send(req.body(Body::empty()).unwrap()).await
}

async fn delete(h: &Harness, uri: &str, session: Option<&str>) -> Response<Body> {
    let mut req = Request::delete(uri);
    if let Some(s) = session {
        req = req.header(header::COOKIE, format!("xp_session={s}"));
    }
    h.send(req.body(Body::empty()).unwrap()).await
}

async fn emails(h: &Harness, expect: usize) -> Vec<EmailMessage> {
    for _ in 0..200 {
        if h.email.sent().len() >= expect {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    h.email.sent()
}

async fn whatsapps(h: &Harness, expect: usize) -> Vec<(String, String, Vec<String>)> {
    for _ in 0..200 {
        if h.wa.sent().len() >= expect {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    h.wa.sent()
}

fn first_code(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    for i in 0..chars.len() {
        let run: String = chars[i..]
            .iter()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if (i == 0 || !chars[i - 1].is_ascii_digit()) && run.len() == 6 {
            return run;
        }
    }
    panic!("no 6-digit code in {text:?}");
}

/// Complete a code sign-in by email; returns the session cookie value.
async fn sign_in_code(h: &Harness, email: &str) -> String {
    let before = h.email.sent().len();
    let res = post(
        h,
        "/api/auth/code/request",
        None,
        json!({"identifier": email, "channel": "email"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    let bind = cookie_value(&set_cookies(&res), "xp_otp_bind").expect("bind cookie");
    let challenge = body_json(res).await["challenge_id"].clone();
    let sent = emails(h, before + 1).await;
    assert!(sent.len() > before, "no sign-in code was sent to {email}");
    let code = first_code(&sent[before].text);
    let res = h
        .send(
            Request::post("/api/auth/code/verify")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("xp_otp_bind={bind}"))
                .body(Body::from(
                    json!({"challenge_id": challenge, "code": code}).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    cookie_value(&set_cookies(&res), "xp_session").expect("session cookie")
}

fn project_invite(name: &str, email: &str, role: RoleId) -> Value {
    json!({"display_name": name, "email": email, "role_id": role})
}

fn staff_invite(name: &str, email: &str, role: RoleId) -> Value {
    json!({"display_name": name, "email": email, "role_id": role, "is_freelancer": false})
}

fn not_found_body() -> Value {
    json!({"error": "not_found"})
}

async fn audit_actions(
    h: &Harness,
) -> Vec<(String, Option<uuid::Uuid>, String, Option<uuid::Uuid>)> {
    sqlx::query_as(
        "select action, actor_user_id, target_type, target_id from app.audit_events \
         where action like 'invitation.%' order by id",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap()
}

async fn count(h: &Harness, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

/// The live (not accepted, not revoked) invitation id for `identifier`, read from the database:
/// the project route never returns one to a client-side inviter.
async fn pending_id(h: &Harness, identifier: &str) -> String {
    sqlx::query_scalar::<_, uuid::Uuid>(
        "select id from app.invitations where identifier = $1          and accepted_at is null and revoked_at is null order by created_at desc, id desc limit 1",
    )
    .bind(identifier)
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
    .to_string()
}

fn id_of(v: &Value) -> String {
    v["id"].as_str().expect("response id").to_string()
}

// ---------------------------------------------------------------------------------------------
// Brief tests
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_invite_then_code_sign_in_activates_membership(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "Dev@Kestrel.com", h.roles.client_reviewer),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);

    // The user and membership exist from invite time, not yet active (R5).
    let (ustatus, mstatus): (String, String) = sqlx::query_as(
        "select u.status, pm.status from app.users u \
         join app.project_members pm on pm.user_id = u.id where u.email = 'dev@kestrel.com'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!((ustatus.as_str(), mstatus.as_str()), ("invited", "invited"));
    // The invitee's company is the project's company.
    let company: uuid::Uuid = sqlx::query_scalar(
        "select cu.client_company_id from app.client_users cu \
         join app.users u on u.id = cu.user_id where u.email = 'dev@kestrel.com'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(company, w.kestrel.as_uuid());

    let sent = emails(h, 1).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "dev@kestrel.com");

    let session = sign_in_code(h, "dev@kestrel.com").await;
    let projects = h
        .get("/api/projects", Some(&format!("xp_session={session}")))
        .await;
    assert_eq!(projects.status(), StatusCode::OK);
    let list = body_json(projects).await;
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![w.p1.to_string()]);
    let (ustatus, mstatus): (String, String) = sqlx::query_as(
        "select u.status, pm.status from app.users u \
         join app.project_members pm on pm.user_id = u.id where u.email = 'dev@kestrel.com'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!((ustatus.as_str(), mstatus.as_str()), ("active", "active"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invitation_link_never_authenticates(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let sent = emails(h, 1).await;
    let link = sent[0]
        .text
        .split_whitespace()
        .find(|t| t.starts_with("http"))
        .expect("a link in the invitation email")
        .trim_end_matches('.');
    assert_eq!(link, project_link(w.p1));

    // Requesting the link (path as the browser would) with no cookie authenticates nothing.
    let path = link.strip_prefix("http://localhost:5173").unwrap();
    let res = h.get(path, None).await;
    assert!(set_cookies(&res).is_empty());
    let res = h.get(&format!("/api{path}"), None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(
        cookie_value(&set_cookies(&res), "xp_session").is_none(),
        "the link must not start a session"
    );
    assert_eq!(
        h.get("/api/me", None).await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(count(h, "select count(*) from app.sessions where user_id in (select id from app.users where email = 'dev@kestrel.com')").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invite_expires_after_7_days(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let expires: DateTime<Utc> = sqlx::query_scalar(
        "select expires_at from app.invitations where identifier = 'dev@kestrel.com'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(expires, t0() + chrono::Duration::days(7));
    assert_eq!(emails(h, 1).await.len(), 1);

    h.clock
        .set(t0() + chrono::Duration::days(7) + chrono::Duration::seconds(1));
    let before = count(h, "select count(*) from app.otp_challenges").await;
    let res = post(
        h,
        "/api/auth/code/request",
        None,
        json!({"identifier": "dev@kestrel.com", "channel": "email"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    assert_eq!(
        emails(h, 2).await.len(),
        1,
        "nothing is sent for an expired invitation"
    );
    // Only a decoy challenge (no code is deliverable): exactly one new row.
    assert_eq!(
        count(h, "select count(*) from app.otp_challenges").await,
        before + 1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_lead_can_invite_colleague_to_own_project_only(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let body = body_json(res).await;
    // Per-audience (R21a): a client lead's response carries only a status and the expiry,
    // never an invitation id.
    let mut keys: Vec<&String> = body.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["expires_at", "status"]);
    assert_eq!(body["status"], "invited");

    let other = post(
        h,
        &format!("/api/projects/{}/invitations", w.p2),
        Some(&w.riya_s),
        project_invite("Eve", "eve@osprey.com", h.roles.client_reviewer),
    )
    .await;
    assert_eq!(other.status(), StatusCode::NOT_FOUND);
    assert_eq!(body_json(other).await, not_found_body());
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where email = 'eve@osprey.com'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cannot_invite_client_with_studio_role(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    // FX1 (DATA-5): a client cannot even see studio roles, so it is an unknown role to them.
    assert_eq!(body_json(res).await, json!({"error": "unknown_role"}));
    // And the reverse on the studio route: a client role for staff.
    let res = post(
        h,
        "/api/admin/invitations/studio",
        Some(&w.asha_s),
        staff_invite("Sam", "sam@xperie.nz", h.roles.client_lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await, json!({"error": "role_side_mismatch"}));
    assert_eq!(count(h, "select count(*) from app.invitations").await, 0);
    assert_eq!(count(h, "select count(*) from app.users").await, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn staff_invite_requires_workspace_domain(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = "/api/admin/invitations/studio";
    let res = post(
        h,
        uri,
        Some(&w.asha_s),
        staff_invite("X", "x@gmail.com", h.roles.lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body_json(res).await,
        json!({"error": "workspace_email_required"})
    );
    // A subdomain or look-alike is not the workspace domain.
    for e in ["x@sub.xperie.nz", "x@xperie.nz.evil.com", "x@notxperie.nz"] {
        let res = post(h, uri, Some(&w.asha_s), staff_invite("X", e, h.roles.lead)).await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{e}");
    }
    // Nobody is invited by phone alone (30 Dec 2026): the email is required.
    let res = post(
        h,
        uri,
        Some(&w.asha_s),
        json!({"display_name":"X","phone":"+919876543210","role_id":h.roles.lead,"is_freelancer":false}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        body_json(res).await,
        json!({"error": "invalid_request", "field": "email"})
    );
    // The domain match is case-insensitive.
    let res = post(
        h,
        uri,
        Some(&w.asha_s),
        staff_invite("Meera", "Meera@XPERIE.NZ", h.roles.lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let (status, side, freelancer): (String, String, bool) = sqlx::query_as(
        "select u.status, u.side, m.is_freelancer from app.users u \
         join app.studio_memberships m on m.user_id = u.id where u.email = 'meera@xperie.nz'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (status.as_str(), side.as_str(), freelancer),
        ("invited", "studio", false)
    );
    // Staff are invited to sign in with Google.
    let sent = emails(h, 1).await;
    assert_eq!(sent.len(), 1);
    assert!(sent[0].text.contains("Google"), "{}", sent[0].text);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn audit_records_invite_and_accept(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let inv_id = pending_id(h, "dev@kestrel.com").await;
    emails(h, 1).await;
    sign_in_code(h, "dev@kestrel.com").await;

    let dev: uuid::Uuid =
        sqlx::query_scalar("select id from app.users where email = 'dev@kestrel.com'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let rows = audit_actions(h).await;
    let inv_uuid: uuid::Uuid = inv_id.parse().unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "invitation.created".to_string(),
                Some(w.riya.as_uuid()),
                "invitation".to_string(),
                Some(inv_uuid)
            ),
            (
                "invitation.accepted".to_string(),
                Some(dev),
                "invitation".to_string(),
                Some(inv_uuid)
            ),
        ]
    );
    // The audit timestamps come from the injected clock.
    let at: DateTime<Utc> =
        sqlx::query_scalar("select at from app.audit_events where action = 'invitation.accepted'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(at, h.clock.now());
}

// ---------------------------------------------------------------------------------------------
// Extras
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn revoked_invitation_cannot_be_accepted(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    let _ = res;
    let inv = pending_id(h, "dev@kestrel.com").await;
    assert_eq!(emails(h, 1).await.len(), 1);

    // Staff (Admin) revoke an invitation to a client project.
    let res = delete(h, &format!("/api/admin/invitations/{inv}"), Some(&w.asha_s)).await;
    assert_eq!(res.status(), StatusCode::OK);
    let revoked: bool = sqlx::query_scalar(
        "select revoked_at is not null from app.invitations where id = $1::uuid",
    )
    .bind(&inv)
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert!(revoked);

    // No code is sent and no session can be created for the invitee.
    let res = post(
        h,
        "/api/auth/code/request",
        None,
        json!({"identifier": "dev@kestrel.com", "channel": "email"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    assert_eq!(emails(h, 2).await.len(), 1);
    let (ustatus, mstatus): (String, String) = sqlx::query_as(
        "select u.status, pm.status from app.users u \
         join app.project_members pm on pm.user_id = u.id where u.email = 'dev@kestrel.com'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!((ustatus.as_str(), mstatus.as_str()), ("invited", "invited"));

    // Revoking twice (or resending a revoked one) is the uniform 404.
    let res = delete(h, &format!("/api/admin/invitations/{inv}"), Some(&w.asha_s)).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = post_empty(
        h,
        &format!("/api/admin/invitations/{inv}/resend"),
        Some(&w.asha_s),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);

    let actions: Vec<String> = audit_actions(h).await.into_iter().map(|r| r.0).collect();
    assert_eq!(actions, ["invitation.created", "invitation.revoked"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resend_resets_expiry_and_resends_same_message(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    let _ = res;
    let inv = pending_id(h, "dev@kestrel.com").await;
    assert_eq!(emails(h, 1).await.len(), 1);

    // Let it expire, then resend.
    h.clock.set(t0() + chrono::Duration::days(8));
    let res = post_empty(
        h,
        &format!("/api/admin/invitations/{inv}/resend"),
        Some(&w.asha_s),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    let want = t0() + chrono::Duration::days(15);
    let got: DateTime<Utc> = body["expires_at"].as_str().unwrap().parse().unwrap();
    assert_eq!(got, want);
    let stored: DateTime<Utc> =
        sqlx::query_scalar("select expires_at from app.invitations where id = $1::uuid")
            .bind(&inv)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(stored, want);

    let sent = emails(h, 2).await;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], sent[1], "the same message is sent again");

    // The resent invitation works again.
    let session = sign_in_code(h, "dev@kestrel.com").await;
    let me = h.me(&session).await;
    assert_eq!(me.status(), StatusCode::OK);
    let actions: Vec<String> = audit_actions(h).await.into_iter().map(|r| r.0).collect();
    assert_eq!(
        actions,
        [
            "invitation.created",
            "invitation.resent",
            "invitation.accepted"
        ]
    );
    // An accepted invitation can no longer be resent or revoked.
    let res = post_empty(
        h,
        &format!("/api/admin/invitations/{inv}/resend"),
        Some(&w.asha_s),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_reviewer_without_client_invite_cap_gets_404_on_project_invite(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let reviewer = h
        .studio
        .client(w.kestrel, "Rev", "rev@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(
            w.p1,
            reviewer,
            Some(h.roles.client_reviewer),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    // A custom client role without client.invite, also an active member of P1.
    let viewer_role = h
        .studio
        .role(
            Side::Client,
            "Viewer",
            None,
            &[Cap::ProjectView, Cap::CommentCreate],
        )
        .await
        .unwrap();
    let viewer = h
        .studio
        .client(w.kestrel, "Vi", "vi@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(w.p1, viewer, Some(viewer_role), MemberStatus::Active)
        .await
        .unwrap();

    let unknown = post(
        h,
        &format!("/api/projects/{}/invitations", uuid::Uuid::now_v7()),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    let unknown_status = unknown.status();
    let unknown_bytes = axum_bytes(unknown).await;

    for user in [reviewer, viewer] {
        // RLS alone would let this user see P1 (the second lock is can()).
        let visible: i64 = with_user(&h.db.app, user, async |c| {
            sqlx::query_scalar::<_, i64>("select count(*) from app.projects where id = $1")
                .bind(w.p1.as_uuid())
                .fetch_one(c)
                .await
        })
        .await
        .unwrap();
        assert_eq!(visible, 1, "P1 is RLS-visible to the member");

        let s = h.session_for(user).await;
        let res = post(
            h,
            &format!("/api/projects/{}/invitations", w.p1),
            Some(&s),
            project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
        )
        .await;
        assert_eq!(res.status(), unknown_status);
        assert_eq!(axum_bytes(res).await, unknown_bytes);
    }
    assert_eq!(count(h, "select count(*) from app.invitations").await, 0);
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where email = 'dev@kestrel.com'"
        )
        .await,
        0
    );
}

async fn axum_bytes(res: Response<Body>) -> Vec<u8> {
    use http_body_util::BodyExt;
    res.into_body().collect().await.unwrap().to_bytes().to_vec()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_roles_without_the_needed_cap_get_404(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    // Lead: has client.invite on every project but not users.manage.
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let lena_s = h.session_for(lena).await;
    // A studio role with users.manage but not client.invite, scope all.
    let hr_role = h
        .studio
        .role(
            Side::Studio,
            "HR",
            Some(ProjectScope::All),
            &[Cap::ProjectView, Cap::UsersManage],
        )
        .await
        .unwrap();
    let hr = h
        .studio
        .staff("Hana", "hana@xperie.nz", hr_role)
        .await
        .unwrap();
    let hr_s = h.session_for(hr).await;

    let studio_uri = "/api/admin/invitations/studio";
    let res = post(
        h,
        studio_uri,
        Some(&lena_s),
        staff_invite("N", "n@xperie.nz", h.roles.lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(body_json(res).await, not_found_body());
    // A client lead cannot reach the studio route either.
    let res = post(
        h,
        studio_uri,
        Some(&w.riya_s),
        staff_invite("N", "n@xperie.nz", h.roles.lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // Not signed in: 401, as everywhere.
    let res = post(
        h,
        studio_uri,
        None,
        staff_invite("N", "n@xperie.nz", h.roles.lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // Lead may invite client members on any project; HR (users.manage only) may not.
    let uri = format!("/api/projects/{}/invitations", w.p1);
    let body = project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer);
    assert_eq!(
        post(h, &uri, Some(&hr_s), body.clone()).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        post(h, &uri, Some(&lena_s), body).await.status(),
        StatusCode::CREATED
    );
    // HR cannot revoke a client invitation either.
    let inv: uuid::Uuid = sqlx::query_scalar("select id from app.invitations")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    let res = delete(h, &format!("/api/admin/invitations/{inv}"), Some(&hr_s)).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = delete(h, &format!("/api/admin/invitations/{inv}"), Some(&lena_s)).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lead_cannot_invite_studio_staff_without_users_manage(pool: PgPool) {
    // Decision: the studio route answers the uniform 404 to anyone without users.manage
    // (the route's existence is not for them), never a 403/422.
    let w = world(pool).await;
    let h = &w.h;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let s = h.session_for(lena).await;
    let res = post(
        h,
        "/api/admin/invitations/studio",
        Some(&s),
        staff_invite("N", "n@xperie.nz", h.roles.lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(count(h, "select count(*) from app.invitations").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invitation_message_has_no_token_or_query_params(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    // Email invitee.
    post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    // An invitee with a phone too: the email and a WhatsApp copy.
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        json!({"display_name":"Pia","email":"pia@kestrel.com","phone":"98765 43210","role_id":h.roles.client_reviewer}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let mail = emails(h, 2).await;
    let wa = whatsapps(h, 1).await;
    assert_eq!(mail.len(), 2);
    assert_eq!(wa.len(), 1);

    assert_eq!(wa[0].0, "+919876543210");
    assert_eq!(wa[0].1, "xp_invitation");
    let mut texts = vec![mail[0].subject.clone(), mail[0].text.clone()];
    texts.extend(wa[0].2.clone());
    // The HTML part has the same link and no other (its styles have colours, hence no `#` check).
    // The layout repeats it (the button, Outlook's drawing of the button, the written-out link).
    let html = mail[0].html.as_deref().unwrap();
    let mut hrefs: Vec<&str> = html
        .split("href=\"")
        .skip(1)
        .map(|r| r.split('"').next().unwrap())
        .collect();
    hrefs.dedup();
    assert_eq!(hrefs, [project_link(w.p1)]);
    assert!(!html.contains("token") && !html.contains('?'));
    for t in &texts {
        assert!(!t.contains('?'), "query string in {t:?}");
        assert!(!t.contains('#'), "fragment in {t:?}");
        assert!(!t.contains("token"), "token in {t:?}");
    }
    for t in [&mail[0].text, &wa[0].2.join(" ")] {
        let links: Vec<&str> = t
            .split_whitespace()
            .filter(|w| w.starts_with("http"))
            .collect();
        assert_eq!(links.len(), 1, "{t:?}");
        assert_eq!(links[0].trim_end_matches('.'), project_link(w.p1));
        // No long random-looking token anywhere in the message.
        assert!(
            !t.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|w| w.len() >= 20),
            "{t:?}"
        );
    }
    // The schema has no token column on invitations.
    let cols: Vec<String> = sqlx::query_scalar(
        "select column_name from information_schema.columns \
         where table_schema = 'app' and table_name = 'invitations'",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert!(
        !cols
            .iter()
            .any(|c| c.contains("token") || c.contains("secret"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn freelancer_invite_requires_future_end_date(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = "/api/admin/invitations/studio";
    let role = h.roles.freelancer;
    let fl = |email: &str, end: Option<&str>| {
        let mut b =
            json!({"display_name":"Fran","email":email,"role_id":role,"is_freelancer":true});
        if let Some(d) = end {
            b["access_ends_on"] = json!(d);
        }
        b
    };
    // t0 = 2026-12-01 09:00 UTC = 14:30 IST on 2026-12-01.
    for (end, why) in [
        (None, "missing end date"),
        (Some("2026-11-30"), "past end date"),
        (Some("not-a-date"), "garbage"),
    ] {
        let res = post(h, uri, Some(&w.asha_s), fl("fran@example.com", end)).await;
        assert!(
            res.status() == StatusCode::UNPROCESSABLE_ENTITY
                || res.status() == StatusCode::BAD_REQUEST,
            "{why}: {}",
            res.status()
        );
    }
    let res = post(
        h,
        uri,
        Some(&w.asha_s),
        fl("fran@example.com", Some("2026-11-30")),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await, json!({"error": "access_end_invalid"}));
    let res = post(h, uri, Some(&w.asha_s), fl("fran@example.com", None)).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(count(h, "select count(*) from app.invitations").await, 0);

    // A staff (non-freelancer) invite must not carry an end date.
    let res = post(
        h,
        uri,
        Some(&w.asha_s),
        json!({"display_name":"S","email":"s@xperie.nz","role_id":h.roles.lead,"is_freelancer":false,"access_ends_on":"2027-01-01"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Today (IST) is allowed; email outside the workspace domain is fine for a freelancer.
    let res = post(
        h,
        uri,
        Some(&w.asha_s),
        fl("fran@example.com", Some("2026-12-01")),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    // With a phone as well.
    let res = post(
        h,
        uri,
        Some(&w.asha_s),
        json!({"display_name":"Gus","email":"gus@example.com","phone":"+919812345678","role_id":role,"is_freelancer":true,"access_ends_on":"2027-01-15"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);

    let (is_fl, ends): (bool, chrono::NaiveDate) = sqlx::query_as(
        "select m.is_freelancer, m.access_ends_on from app.users u \
         join app.studio_memberships m on m.user_id = u.id where u.email = 'fran@example.com'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert!(is_fl);
    assert_eq!(ends.to_string(), "2026-12-01");

    // Freelancers sign in with an email code, not Google.
    // The two sends run off the request path, in no fixed order.
    let sent = emails(h, 2).await;
    let mut to: Vec<&str> = sent.iter().map(|m| m.to.as_str()).collect();
    to.sort_unstable();
    assert_eq!(to, ["fran@example.com", "gus@example.com"]);
    for m in &sent {
        assert!(!m.text.contains("Google"), "{}", m.text);
    }
    assert_eq!(whatsapps(h, 1).await.len(), 1);
}

/// What a caller can observe of a response: status, headers and body bytes.
async fn snapshot(res: Response<Body>) -> (StatusCode, Vec<(String, String)>, Vec<u8>) {
    let status = res.status();
    let mut headers: Vec<(String, String)> = res
        .headers()
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    headers.sort();
    (status, headers, axum_bytes(res).await)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn duplicate_invite_does_not_reveal_existing_user_to_client_lead(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    // Existing people: studio staff, another company's client, a colleague in Riya's company
    // who belongs to another project (P3), and an active member of P1.
    h.studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    // A studio user outside the Workspace domains (Workspace addresses are refused outright).
    h.studio
        .freelancer(
            "Fred",
            "fred@freelance.io",
            h.roles.freelancer,
            chrono::NaiveDate::from_ymd_opt(2027, 1, 31).unwrap(),
        )
        .await
        .unwrap();
    let osprey = h.studio.client_company("Osprey 2").await.unwrap();
    h.studio
        .client(osprey, "Omar", "omar@osprey.com")
        .await
        .unwrap();
    let p3 = h.studio.project(w.kestrel, "P3", "Teaser").await.unwrap();
    let sam = h
        .studio
        .client(w.kestrel, "Sam", "sam@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(p3, sam, Some(h.roles.client_reviewer), MemberStatus::Active)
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
    let mut snaps = Vec::new();
    for email in [
        "neha@kestrel.com",
        "sam@kestrel.com",
        "fred@freelance.io",
        "omar@osprey.com",
        "mia@kestrel.com",
    ] {
        let res = post(
            h,
            &uri,
            Some(&w.riya_s),
            project_invite("Anyone", email, h.roles.client_reviewer),
        )
        .await;
        snaps.push((email, snapshot(res).await));
    }
    let first = &snaps[0].1;
    assert_eq!(first.0, StatusCode::CREATED);
    for (email, snap) in &snaps {
        assert_eq!(
            snap, first,
            "{email}: response differs from a brand new invite"
        );
    }
    let body: Value = serde_json::from_slice(&first.2).unwrap();
    let mut keys: Vec<&String> = body.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(keys, ["expires_at", "status"], "no id of any kind: {body}");

    // The same-company colleague on another project gets P1 attached (invited, pending).
    let (mstatus, ustatus): (String, String) = sqlx::query_as(
        "select pm.status, u.status from app.project_members pm \
         join app.users u on u.id = pm.user_id where pm.user_id = $1 and pm.project_id = $2",
    )
    .bind(sam.as_uuid())
    .bind(w.p1.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!((mstatus.as_str(), ustatus.as_str()), ("invited", "active"));
    let _ = pending_id(h, "sam@kestrel.com").await;
    // Nothing changed for staff, the other company's client or the active member.
    assert_eq!(
        count(h, "select count(*) from app.project_members where user_id in (select id from app.users where email in ('fred@freelance.io','omar@osprey.com'))").await,
        0
    );
    assert_eq!(
        count(h, "select count(*) from app.invitations where identifier in ('fred@freelance.io','omar@osprey.com','mia@kestrel.com')").await,
        0
    );
    let status: String = sqlx::query_scalar(
        "select status from app.project_members where project_id = $1 and user_id = $2",
    )
    .bind(w.p1.as_uuid())
    .bind(mia.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(status, "active");
    // Only the two real invitations were delivered.
    let sent = emails(h, 2).await;
    let mut to: Vec<&str> = sent.iter().map(|m| m.to.as_str()).collect();
    to.sort();
    assert_eq!(to, ["neha@kestrel.com", "sam@kestrel.com"]);

    // A client lead can never revoke or resend, whatever the id: real or random, always the
    // same uniform 404 (no oracle for what exists).
    let mut ids = vec![
        pending_id(h, "neha@kestrel.com").await,
        pending_id(h, "sam@kestrel.com").await,
    ];
    ids.extend((0..3).map(|_| uuid::Uuid::now_v7().to_string()));
    let mut observed = Vec::new();
    for id in &ids {
        let uri = format!("/api/admin/invitations/{id}");
        observed.push(snapshot(delete(h, &uri, Some(&w.riya_s)).await).await);
        let uri = format!("/api/admin/invitations/{id}/resend");
        observed.push(snapshot(post_empty(h, &uri, Some(&w.riya_s)).await).await);
    }
    assert_eq!(observed[0].0, StatusCode::NOT_FOUND);
    assert!(observed.iter().all(|o| o == &observed[0]));
    assert_eq!(
        count(
            h,
            "select count(*) from app.invitations where revoked_at is not null"
        )
        .await,
        0
    );

    // An Admin on the studio route is told plainly.
    let studio = "/api/admin/invitations/studio";
    let res = post(
        h,
        studio,
        Some(&w.asha_s),
        staff_invite("Lena", "lena@xperie.nz", h.roles.lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(body_json(res).await, json!({"error": "already_exists"}));
    let res = post(
        h,
        studio,
        Some(&w.asha_s),
        staff_invite("Newbie", "newbie@xperie.nz", h.roles.lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let res = post(
        h,
        studio,
        Some(&w.asha_s),
        staff_invite("Newbie", "newbie@xperie.nz", h.roles.lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(body_json(res).await, json!({"error": "already_invited"}));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_lead_cannot_grant_role_exceeding_own_caps(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = format!("/api/projects/{}/invitations", w.p1);
    // A limited inviter: may invite, but cannot approve versions or confirm plans.
    let limited_role = h
        .studio
        .role(
            Side::Client,
            "Limited lead",
            None,
            &[Cap::ProjectView, Cap::CommentCreate, Cap::ClientInvite],
        )
        .await
        .unwrap();
    let limited = h
        .studio
        .client(w.kestrel, "Lim", "lim@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(w.p1, limited, Some(limited_role), MemberStatus::Active)
        .await
        .unwrap();
    let limited_s = h.session_for(limited).await;
    // A custom role with a cap the built-in Client lead lacks (files.view_internal).
    let wide = h
        .studio
        .role(
            Side::Client,
            "Wide",
            None,
            &[Cap::ProjectView, Cap::FilesViewInternal],
        )
        .await
        .unwrap();

    for (session, role, why) in [
        (&limited_s, h.roles.client_lead, "version.approve and more"),
        (&w.riya_s, wide, "a cap the built-in lead lacks"),
    ] {
        let res = post(
            h,
            &uri,
            Some(session),
            project_invite("X", "x@kestrel.com", role),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{why}");
        assert_eq!(
            body_json(res).await,
            json!({"error": "role_exceeds_inviter"})
        );
    }
    // The answer depends only on inviter and role: the same for an existing user.
    let res = post(
        h,
        &uri,
        Some(&limited_s),
        project_invite("Riya", "riya@kestrel.com", h.roles.client_lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where email = 'x@kestrel.com'"
        )
        .await,
        0
    );
    assert_eq!(count(h, "select count(*) from app.invitations").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_lead_can_grant_subset_role(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = format!("/api/projects/{}/invitations", w.p1);
    let subset = h
        .studio
        .role(
            Side::Client,
            "Commenter",
            None,
            &[Cap::ProjectView, Cap::CommentCreate],
        )
        .await
        .unwrap();
    // The built-in reviewer, a custom subset, and the lead's own role (equal set) all pass.
    for (i, role) in [h.roles.client_reviewer, subset, h.roles.client_lead]
        .into_iter()
        .enumerate()
    {
        let res = post(
            h,
            &uri,
            Some(&w.riya_s),
            project_invite("P", &format!("p{i}@kestrel.com"), role),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CREATED, "role #{i}");
    }
    assert_eq!(count(h, "select count(*) from app.invitations").await, 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_lead_can_grant_any_client_role(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let lena_s = h.session_for(lena).await;
    let wide = h
        .studio
        .role(
            Side::Client,
            "Wide",
            None,
            &[
                Cap::ProjectView,
                Cap::FilesViewInternal,
                Cap::VersionApprove,
            ],
        )
        .await
        .unwrap();
    let uri = format!("/api/projects/{}/invitations", w.p1);
    for (i, role) in [h.roles.client_lead, wide].into_iter().enumerate() {
        let res = post(
            h,
            &uri,
            Some(&lena_s),
            project_invite("P", &format!("p{i}@kestrel.com"), role),
        )
        .await;
        assert_eq!(res.status(), StatusCode::CREATED, "role #{i}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_staff_with_client_invite_can_revoke_and_resend_project_invitation(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let lena_s = h.session_for(lena).await;
    post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    let inv = pending_id(h, "dev@kestrel.com").await;
    let uri = format!("/api/admin/invitations/{inv}/resend");
    assert_eq!(
        post_empty(h, &uri, Some(&lena_s)).await.status(),
        StatusCode::OK
    );
    let uri = format!("/api/admin/invitations/{inv}");
    assert_eq!(
        delete(h, &uri, Some(&lena_s)).await.status(),
        StatusCode::OK
    );
    let actions: Vec<(String, Option<uuid::Uuid>)> = audit_actions(h)
        .await
        .into_iter()
        .map(|r| (r.0, r.1))
        .collect();
    assert_eq!(
        actions,
        [
            ("invitation.created".to_string(), Some(w.riya.as_uuid())),
            ("invitation.resent".to_string(), Some(lena.as_uuid())),
            ("invitation.revoked".to_string(), Some(lena.as_uuid())),
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_role_cannot_revoke_or_resend(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    // Rob: a second client lead of P1 (holds client.invite on P1), the inviter's peer.
    let rob = h
        .studio
        .client(w.kestrel, "Rob", "rob@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(w.p1, rob, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let rob_s = h.session_for(rob).await;
    post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    let inv = pending_id(h, "dev@kestrel.com").await;
    for s in [&w.riya_s, &rob_s] {
        let a = delete(h, &format!("/api/admin/invitations/{inv}"), Some(s)).await;
        let b = post_empty(h, &format!("/api/admin/invitations/{inv}/resend"), Some(s)).await;
        assert_eq!(a.status(), StatusCode::NOT_FOUND);
        assert_eq!(b.status(), StatusCode::NOT_FOUND);
        assert_eq!(body_json(a).await, not_found_body());
    }
    assert_eq!(
        count(
            h,
            "select count(*) from app.invitations where revoked_at is not null"
        )
        .await,
        0
    );
    assert_eq!(emails(h, 1).await.len(), 1, "no resend happened");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invite_requests_throttled_per_inviter_counting_concealed_attempts(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let lena_s = h.session_for(lena).await;
    let uri = format!("/api/projects/{}/invitations", w.p1);
    let role = h.roles.client_reviewer;
    // (Workspace addresses are refused outright; another company's client is concealed.)
    let osprey = h.studio.client_company("Osprey 3").await.unwrap();
    h.studio
        .client(osprey, "Omar", "omar@osprey.com")
        .await
        .unwrap();
    // 30 requests, half of them concealed (an existing user of another company): all answer 201.
    for i in 0..30 {
        let email = if i % 2 == 0 {
            "omar@osprey.com".to_string()
        } else {
            format!("u{i}@kestrel.com")
        };
        let res = post(h, &uri, Some(&w.riya_s), project_invite("U", &email, role)).await;
        assert_eq!(res.status(), StatusCode::CREATED, "request {i}");
    }
    // The 31st is refused whatever the target: concealed or brand new.
    let mut seen = Vec::new();
    for email in ["omar@osprey.com", "fresh@kestrel.com"] {
        let res = post(h, &uri, Some(&w.riya_s), project_invite("U", email, role)).await;
        seen.push(snapshot(res).await);
    }
    assert_eq!(seen[0].0, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(seen[0], seen[1]);
    assert_eq!(
        serde_json::from_slice::<Value>(&seen[0].2).unwrap(),
        json!({"error": "rate_limited"})
    );
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where email = 'fresh@kestrel.com'"
        )
        .await,
        0
    );
    // The limit is per inviter.
    let res = post(
        h,
        &uri,
        Some(&lena_s),
        project_invite("U", "other@kestrel.com", role),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    // And per hour of the injected clock.
    h.clock
        .set(t0() + chrono::Duration::hours(1) + chrono::Duration::seconds(1));
    let res = post(
        h,
        &uri,
        Some(&w.riya_s),
        project_invite("U", "fresh@kestrel.com", role),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn target_delivery_cap_suppresses_send_but_answers_identically(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let lena_s = h.session_for(lena).await;
    let uri = format!("/api/projects/{}/invitations", w.p1);
    // Four invitations to one target from two inviters: all answer the same, three are sent.
    let mut snaps = Vec::new();
    for s in [&w.riya_s, &lena_s, &w.riya_s, &lena_s] {
        let res = post(
            h,
            &uri,
            Some(s),
            project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
        )
        .await;
        snaps.push(snapshot(res).await);
    }
    assert_eq!(snaps[0].0, StatusCode::CREATED);
    assert!(snaps.iter().all(|s| s == &snaps[0]));
    assert_eq!(emails(h, 3).await.len(), 3);
    // The rows were still created/refreshed: one live invitation.
    assert_eq!(
        count(h, "select count(*) from app.invitations where identifier = 'dev@kestrel.com' and accepted_at is null and revoked_at is null").await,
        1
    );
    // A resend counts against the same cap: answered 200, nothing sent.
    let inv = pending_id(h, "dev@kestrel.com").await;
    let uri = format!("/api/admin/invitations/{inv}/resend");
    assert_eq!(
        post_empty(h, &uri, Some(&w.asha_s)).await.status(),
        StatusCode::OK
    );
    assert_eq!(emails(h, 4).await.len(), 3);
    // 24 hours later the cap is free again.
    h.clock
        .set(t0() + chrono::Duration::hours(24) + chrono::Duration::seconds(1));
    assert_eq!(
        post_empty(h, &uri, Some(&w.asha_s)).await.status(),
        StatusCode::OK
    );
    assert_eq!(emails(h, 4).await.len(), 4);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_invites_same_identifier_one_row_both_201(pool: PgPool) {
    // Bounded stress variant. It adds a guarantee the deterministic lost-race test does not:
    // with many requests really in flight on separate connections (inviters Riya and Asha),
    // every one answers 201, no request fails, and the end state is one user, one membership
    // and exactly one live invitation, whatever the interleaving. (The deterministic ordering
    // of the race itself is `lost_race_does_not_leave_aborted_transaction`.)
    let w = world(pool).await;
    let h = &w.h;
    let uri = format!("/api/projects/{}/invitations", w.p1);
    let role = h.roles.client_reviewer;
    for round in 0..3 {
        let email = format!("c{round}@kestrel.com");
        let mut tasks = tokio::task::JoinSet::new();
        for i in 0..8 {
            let app = h.app.clone();
            let session = if i % 2 == 0 {
                w.riya_s.clone()
            } else {
                w.asha_s.clone()
            };
            let req = Request::post(&uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("xp_session={session}"))
                .body(Body::from(project_invite("C", &email, role).to_string()))
                .unwrap();
            tasks.spawn(async move {
                use tower::ServiceExt;
                app.oneshot(req).await.unwrap().status()
            });
        }
        while let Some(status) = tasks.join_next().await {
            assert_eq!(status.unwrap(), StatusCode::CREATED, "{email}");
        }
        let users = format!("select count(*) from app.users where email = '{email}'");
        assert_eq!(count(h, &users).await, 1);
        let live = format!(
            "select count(*) from app.invitations where identifier = '{email}'              and accepted_at is null and revoked_at is null"
        );
        assert_eq!(count(h, &live).await, 1, "{email}");
        let members = format!(
            "select count(*) from app.project_members pm              join app.users u on u.id = pm.user_id where u.email = '{email}'"
        );
        assert_eq!(count(h, &members).await, 1);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lost_race_does_not_leave_aborted_transaction(pool: PgPool) {
    use db::invitations::{Actor, ProjectInvite, ProjectOutcome, create_project};
    use db::tx::set_local_user;
    use domain::identifier::Identifier;

    let w = world(pool).await;
    let h = &w.h;
    let now = h.clock.now();
    let role = h.roles.client_reviewer;
    let identifier = Identifier::Email("race@kestrel.com".into());

    // Transaction 1 (Admin) invites and has not committed yet.
    let mut tx1 = h.db.app.begin().await.unwrap();
    set_local_user(&mut tx1, w.asha).await.unwrap();
    let first = create_project(
        &mut tx1,
        Actor {
            user: w.asha,
            preview_of: None,
        },
        db::invitations::InviterSide::Studio,
        w.p1,
        w.kestrel,
        &ProjectInvite {
            display_name: "R",
            identifier: &identifier,
            phone: None,
            role_id: role,
        },
        now,
    )
    .await
    .unwrap();
    assert!(matches!(first, ProjectOutcome::Created(_)));

    // Transaction 2 (Riya) invites the same identifier concurrently: it must wait, then carry
    // on with the committed user instead of failing or poisoning its transaction.
    let pool2 = h.db.app.clone();
    let (riya, p1, company) = (w.riya, w.p1, w.kestrel);
    let t2 = tokio::spawn(async move {
        let identifier = Identifier::Email("race@kestrel.com".into());
        let mut tx = pool2.begin().await?;
        set_local_user(&mut tx, riya).await?;
        let out = create_project(
            &mut tx,
            Actor {
                user: riya,
                preview_of: None,
            },
            db::invitations::InviterSide::Client,
            p1,
            company,
            &ProjectInvite {
                display_name: "R",
                identifier: &identifier,
                phone: None,
                role_id: role,
            },
            now,
        )
        .await?;
        tx.commit().await?;
        Ok::<_, sqlx::Error>(out)
    });
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(
        !t2.is_finished(),
        "tx2 should be waiting on tx1's unique key"
    );
    tx1.commit().await.unwrap();
    let second = t2
        .await
        .unwrap()
        .expect("tx2 must commit cleanly, not abort");
    // The loser is not concealed and not dropped: it carries on and creates its invitation.
    assert!(
        matches!(second, ProjectOutcome::Created(_)),
        "loser must be Created, got {second:?}"
    );

    assert_eq!(
        count(
            h,
            "select count(*) from app.users where email = 'race@kestrel.com'"
        )
        .await,
        1
    );
    assert_eq!(
        count(h, "select count(*) from app.invitations where identifier = 'race@kestrel.com' and accepted_at is null and revoked_at is null").await,
        1
    );

    // Both rows exist: the winner's is superseded (revoked), the loser's is the live one, and
    // it was written by the loser and persisted by its commit (not rolled back).
    let rows: Vec<(uuid::Uuid, bool)> = sqlx::query_as(
        "select invited_by, revoked_at is not null from app.invitations          where identifier = 'race@kestrel.com' order by created_at, id",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![(w.asha.as_uuid(), true), (w.riya.as_uuid(), false)]
    );
    // The audit trail has both creations (the loser's audit entry persisted too).
    assert_eq!(
        count(h, "select count(*) from app.audit_events where action = 'invitation.created' and actor_user_id in (select id from app.users where email in ('asha@xperie.nz','riya@kestrel.com'))").await,
        2
    );
    let member: String = sqlx::query_scalar(
        "select pm.status from app.project_members pm join app.users u on u.id = pm.user_id          where u.email = 'race@kestrel.com'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(member, "invited");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invite_to_other_studios_project_is_404(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let other = h.db.studio("Other studio").await.unwrap();
    let company = other.client_company("Foreign").await.unwrap();
    let foreign = other
        .project(company, "F1", "Foreign project")
        .await
        .unwrap();
    for s in [&w.asha_s, &w.riya_s] {
        let res = post(
            h,
            &format!("/api/projects/{foreign}/invitations"),
            Some(s),
            project_invite("Dev", "dev@foreign.com", h.roles.client_reviewer),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert_eq!(body_json(res).await, not_found_body());
    }
    // A malformed id is the same 404.
    let res = post(
        h,
        "/api/projects/not-a-uuid/invitations",
        Some(&w.asha_s),
        project_invite("Dev", "dev@foreign.com", h.roles.client_reviewer),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    assert_eq!(count(h, "select count(*) from app.invitations").await, 0);
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn google_bind_writes_invitation_accepted_audit(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        "/api/admin/invitations/studio",
        Some(&w.asha_s),
        staff_invite("Meera", "meera@xperie.nz", h.roles.lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let inv: uuid::Uuid = id_of(&body_json(res).await).parse().unwrap();

    // Complete the Google flow with the fake verifier.
    let res = h.get("/api/auth/google/start", None).await;
    assert_eq!(res.status(), StatusCode::FOUND);
    let loc = url::Url::parse(&location(&res)).unwrap();
    let pairs: std::collections::HashMap<String, String> = loc
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let cookie = format!(
        "xp_google_oauth={}",
        cookie_value(&set_cookies(&res), "xp_google_oauth").unwrap()
    );
    h.google.queue(Ok(valid_claims(
        &pairs["nonce"],
        "sub-meera",
        "meera@xperie.nz",
        t0(),
    )));
    let res = h
        .get(
            &format!(
                "/api/auth/google/callback?code=c&state={}",
                enc(&pairs["state"])
            ),
            Some(&cookie),
        )
        .await;
    assert_eq!(res.status(), StatusCode::FOUND);
    assert_eq!(location(&res), "/");

    let rows = audit_actions(h).await;
    let meera: uuid::Uuid =
        sqlx::query_scalar("select id from app.users where email = 'meera@xperie.nz'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0].0, "invitation.created");
    assert_eq!(rows[0].1, Some(w.asha.as_uuid()));
    assert_eq!(
        rows[1],
        (
            "invitation.accepted".into(),
            Some(meera),
            "invitation".into(),
            Some(inv)
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn code_signin_writes_invitation_accepted_audit(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        "/api/admin/invitations/studio",
        Some(&w.asha_s),
        json!({"display_name":"Fran","email":"fran@example.com","role_id":h.roles.freelancer,
               "is_freelancer":true,"access_ends_on":"2027-01-31"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let inv: uuid::Uuid = id_of(&body_json(res).await).parse().unwrap();
    emails(h, 1).await;
    let session = sign_in_code(h, "fran@example.com").await;
    assert_eq!(h.me(&session).await.status(), StatusCode::OK);

    let fran: uuid::Uuid =
        sqlx::query_scalar("select id from app.users where email = 'fran@example.com'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let rows = audit_actions(h).await;
    assert_eq!(
        rows.last().unwrap(),
        &(
            "invitation.accepted".to_string(),
            Some(fran),
            "invitation".to_string(),
            Some(inv)
        )
    );
    // Accepting twice is not possible, so exactly one accepted entry exists.
    assert_eq!(
        rows.iter().filter(|r| r.0 == "invitation.accepted").count(),
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reinviting_after_revoke_reuses_the_invited_user(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = "/api/admin/invitations/studio";
    let body = staff_invite("Meera", "meera@xperie.nz", h.roles.lead);
    let res = post(h, uri, Some(&w.asha_s), body.clone()).await;
    let inv = id_of(&body_json(res).await);
    let res = delete(h, &format!("/api/admin/invitations/{inv}"), Some(&w.asha_s)).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = post(h, uri, Some(&w.asha_s), body).await;
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_ne!(id_of(&body_json(res).await), inv);
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where email = 'meera@xperie.nz'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            h,
            "select count(*) from app.invitations where accepted_at is null and revoked_at is null"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invalid_input_is_rejected_without_writes(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = format!("/api/projects/{}/invitations", w.p1);
    let role = w.h.roles.client_reviewer;
    for (body, want) in [
        (
            json!({"display_name":"","email":"a@kestrel.com","role_id":role}),
            "invalid_display_name",
        ),
        (
            json!({"display_name":"A","email":"+919876543210","role_id":role}),
            "invalid_identifier",
        ),
        (
            json!({"display_name":"A","email":"a@kestrel.com","phone":"not a phone","role_id":role}),
            "invalid_phone",
        ),
        (
            json!({"display_name":"A","email":"a@kestrel.com","phone":"a@kestrel.com","role_id":role}),
            "invalid_phone",
        ),
        (
            json!({"display_name":"A","email":"not-an-email","role_id":role}),
            "invalid_identifier",
        ),
        (
            json!({"display_name":"A","email":"a@kestrel.com","role_id":uuid::Uuid::now_v7()}),
            "unknown_role",
        ),
    ] {
        let res = post(h, &uri, Some(&w.riya_s), body.clone()).await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body_json(res).await, json!({"error": want}), "{body}");
    }
    let res = h
        .send(
            Request::post(&uri)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("xp_session={}", w.riya_s))
                .body(Body::from("{not json"))
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    // No email: refused, and the answer names the field (a phone alone is not enough).
    for body in [
        json!({"display_name":"A","role_id":role}),
        json!({"display_name":"A","phone":"+919876543210","role_id":role}),
    ] {
        let res = post(h, &uri, Some(&w.riya_s), body.clone()).await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(
            body_json(res).await,
            json!({"error": "invalid_request", "field": "email"}),
            "{body}"
        );
    }
    assert_eq!(count(h, "select count(*) from app.invitations").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn freelancer_cannot_hold_a_role_that_reaches_every_project(pool: PgPool) {
    // A freelancer signs in with a code, never Google, so they may only hold a role scoped to
    // assigned projects (not Admin/Lead).
    let w = world(pool).await;
    let h = &w.h;
    for role in [h.roles.admin, h.roles.lead] {
        let res = post(
            h,
            "/api/admin/invitations/studio",
            Some(&w.asha_s),
            json!({"display_name":"Fran","email":"fran@example.com","role_id":role,
                   "is_freelancer":true,"access_ends_on":"2027-01-31"}),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body_json(res).await,
            json!({"error": "role_not_allowed_for_freelancer"})
        );
    }
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where email = 'fran@example.com'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn revoke_and_resend_follow_the_invitation_scope(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let lena_s = h.session_for(lena).await;

    // A studio invitation by the Admin: only users.manage may revoke or resend it.
    let res = post(
        h,
        "/api/admin/invitations/studio",
        Some(&w.asha_s),
        staff_invite("Meera", "meera@xperie.nz", h.roles.lead),
    )
    .await;
    let studio_inv = id_of(&body_json(res).await);
    // An invitation to P2 (Osprey), made by the Admin.
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p2),
        Some(&w.asha_s),
        project_invite("Eve", "eve@osprey.com", h.roles.client_reviewer),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let p2_inv = pending_id(h, "eve@osprey.com").await;

    for who in [&lena_s, &w.riya_s] {
        for inv in [&studio_inv] {
            let r = delete(h, &format!("/api/admin/invitations/{inv}"), Some(who)).await;
            assert_eq!(r.status(), StatusCode::NOT_FOUND);
            let r = post_empty(
                h,
                &format!("/api/admin/invitations/{inv}/resend"),
                Some(who),
            )
            .await;
            assert_eq!(r.status(), StatusCode::NOT_FOUND);
        }
    }
    // Riya (lead of P1 only) cannot see or touch P2's invitation; same 404 as an unknown id.
    let unknown = delete(
        h,
        &format!("/api/admin/invitations/{}", uuid::Uuid::now_v7()),
        Some(&w.riya_s),
    )
    .await;
    let (us, ub) = (unknown.status(), axum_bytes(unknown).await);
    let r = delete(
        h,
        &format!("/api/admin/invitations/{p2_inv}"),
        Some(&w.riya_s),
    )
    .await;
    assert_eq!((r.status(), axum_bytes(r).await), (us, ub.clone()));
    let r = post_empty(
        h,
        &format!("/api/admin/invitations/{p2_inv}/resend"),
        Some(&w.riya_s),
    )
    .await;
    assert_eq!((r.status(), axum_bytes(r).await), (us, ub));
    assert_eq!(
        count(
            h,
            "select count(*) from app.invitations where revoked_at is not null"
        )
        .await,
        0
    );
    // Lead has client.invite on all projects (scope all): may manage P2's invitation.
    let r = delete(
        h,
        &format!("/api/admin/invitations/{p2_inv}"),
        Some(&lena_s),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);
    // The Admin may revoke the studio invitation.
    let r = delete(
        h,
        &format!("/api/admin/invitations/{studio_inv}"),
        Some(&w.asha_s),
    )
    .await;
    assert_eq!(r.status(), StatusCode::OK);
    // Malformed id: the same 404.
    let r = delete(h, "/api/admin/invitations/not-a-uuid", Some(&w.asha_s)).await;
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
}

/// NEW-3: a pending invitation to a project that was archived afterwards is answered like an
/// expired one: no sign-in, no membership, the invitation stays unconsumed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invitation_to_an_archived_project_is_no_longer_valid(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        project_invite("Dev", "dev@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let before = emails(h, 1).await.len();
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();

    let res = post(
        h,
        "/api/auth/code/request",
        None,
        json!({"identifier": "dev@kestrel.com", "channel": "email"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    let bind = cookie_value(&set_cookies(&res), "xp_otp_bind").expect("bind cookie");
    let challenge = body_json(res).await["challenge_id"].clone();
    let sent = emails(h, before + 1).await;
    let code = first_code(&sent[before].text);
    let res = h
        .send(
            Request::post("/api/auth/code/verify")
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::COOKIE, format!("xp_otp_bind={bind}"))
                .body(Body::from(
                    json!({"challenge_id": challenge, "code": code}).to_string(),
                ))
                .unwrap(),
        )
        .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_json(res).await["error"], "invalid_code");
    let (ustatus, mstatus, accepted): (String, String, bool) = sqlx::query_as(
        "select u.status, pm.status, i.accepted_at is not null from app.users u \
         join app.project_members pm on pm.user_id = u.id \
         join app.invitations i on i.user_id = u.id where u.email = 'dev@kestrel.com'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (ustatus.as_str(), mstatus.as_str(), accepted),
        ("invited", "invited", false)
    );
}

// ---------------------------------------------------------------------------------------------
// Sales-only invitations (sales CRM Wave 2, lane N): a new person who only uses sales gets a
// sales grant and no studio membership.
// ---------------------------------------------------------------------------------------------

const SALES_URI: &str = "/api/admin/invitations/sales";

/// GET as a signed-in person (`session` is the cookie value).
async fn get_as(h: &Harness, uri: &str, session: &str) -> Response<Body> {
    h.get(uri, Some(&format!("xp_session={session}"))).await
}

fn sales_invite(name: &str, email: &str, role: RoleId) -> Value {
    json!({"display_name": name, "email": email, "role_id": role})
}

/// The Google sign-in flow with the fake verifier: the session, or `None` when refused.
async fn google_sign_in(h: &Harness, sub: &str, email: &str) -> Option<String> {
    let res = h.get("/api/auth/google/start", None).await;
    assert_eq!(res.status(), StatusCode::FOUND);
    let loc = url::Url::parse(&location(&res)).unwrap();
    let pairs: std::collections::HashMap<String, String> = loc
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let cookie = format!(
        "xp_google_oauth={}",
        cookie_value(&set_cookies(&res), "xp_google_oauth").unwrap()
    );
    h.google
        .queue(Ok(valid_claims(&pairs["nonce"], sub, email, h.clock.now())));
    let res = h
        .get(
            &format!(
                "/api/auth/google/callback?code=c&state={}",
                enc(&pairs["state"])
            ),
            Some(&cookie),
        )
        .await;
    assert_eq!(res.status(), StatusCode::FOUND);
    if location(&res) == "/sign-in?error=not_invited" {
        return None;
    }
    assert_eq!(location(&res), "/");
    cookie_value(&set_cookies(&res), "xp_session")
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|s| s.as_str().unwrap().to_string())
        .collect()
}

/// Add `cap` to the studio role of `user`.
async fn give_cap(h: &Harness, user: UserId, cap: &str) {
    sqlx::query(
        "insert into app.role_capabilities (role_id, studio_id, cap_key) \
         select role_id, studio_id, $2 from app.studio_memberships where user_id = $1",
    )
    .bind(user.as_uuid())
    .bind(cap)
    .execute(&h.db.admin)
    .await
    .unwrap();
}

/// A custom studio role that manages people and holds no sales capability ("HR").
async fn hr_person(h: &Harness) -> (UserId, String) {
    let role = h
        .studio
        .role(
            Side::Studio,
            "HR",
            Some(ProjectScope::All),
            &[Cap::ProjectView, Cap::UsersManage],
        )
        .await
        .unwrap();
    let hr = h
        .studio
        .staff("Hana", "hana@xperie.nz", role)
        .await
        .unwrap();
    let s = h.session_for(hr).await;
    (hr, s)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_invites_a_sales_rep_who_signs_in_as_sales_only(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        SALES_URI,
        Some(&w.asha_s),
        sales_invite("Rhea", "rhea@xperie.nz", h.roles.sales_rep),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let body = body_json(res).await;
    let inv: uuid::Uuid = id_of(&body).parse().unwrap();
    assert!(body["expires_at"].as_str().is_some());

    // An invited user with a sales grant and no studio membership.
    let (status, grant, memberships): (String, uuid::Uuid, i64) = sqlx::query_as(
        "select u.status, g.role_id, \
                (select count(*) from app.studio_memberships m where m.user_id = u.id) \
         from app.users u join app.sales_grants g on g.user_id = u.id \
         where u.email = 'rhea@xperie.nz' and u.side = 'studio'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(status, "invited");
    assert_eq!(grant, h.roles.sales_rep.as_uuid());
    assert_eq!(memberships, 0);

    // Staff sign in with Google: the message says so, and carries no token.
    let sent = emails(h, 1).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "rhea@xperie.nz");
    assert!(
        sent[0].text.contains("Google Workspace"),
        "{}",
        sent[0].text
    );

    // The People list shows her one role: the sales role.
    let users = body_json(get_as(h, "/api/admin/users", &w.asha_s).await).await;
    let rhea = users
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["display_name"] == "Rhea")
        .expect("Rhea is listed");
    assert_eq!(rhea["role_name"], "Sales rep");
    assert_eq!(rhea["role_id"], h.roles.sales_rep.to_string());
    assert_eq!(rhea["role_area"], "sales");
    assert!(rhea.get("sales_role_name").is_none(), "{rhea}");
    assert_eq!(rhea["pending_invitation_id"], inv.to_string());

    let rhea_id: uuid::Uuid =
        sqlx::query_scalar("select id from app.users where email = 'rhea@xperie.nz'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();

    // Google sign-in accepts the invitation: a sales-only person.
    let session = google_sign_in(h, "sub-rhea", "rhea@xperie.nz")
        .await
        .expect("the invitee signs in");
    let me = body_json(h.me(&session).await).await;
    assert_eq!(me["user_id"], rhea_id.to_string());
    assert_eq!(strings(&me["studio_caps"]), Vec::<String>::new());
    assert_eq!(strings(&me["sales_caps"]), ["sales.use"]);
    assert_eq!(
        get_as(h, "/api/sales/today", &session).await.status(),
        StatusCode::OK
    );
    // Nothing of the studio side.
    for uri in [
        "/api/schedule?from=2026-12-01&to=2026-12-14",
        "/api/admin/users",
        "/api/admin/roles",
    ] {
        assert_eq!(
            get_as(h, uri, &session).await.status(),
            StatusCode::NOT_FOUND,
            "{uri}"
        );
    }
    let projects = get_as(h, "/api/projects", &session).await;
    assert_eq!(projects.status(), StatusCode::OK);
    assert_eq!(body_json(projects).await, json!([]));
    assert_eq!(
        count(
            h,
            "select count(*) from app.studio_memberships m join app.users u on u.id = m.user_id \
             where u.email = 'rhea@xperie.nz'"
        )
        .await,
        0
    );

    // The same invitation audit as a studio invitation.
    let rows = audit_actions(h).await;
    let actions: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
    assert_eq!(actions, ["invitation.created", "invitation.accepted"]);
    assert_eq!(rows[0].1, Some(w.asha.as_uuid()));
    assert_eq!(rows[1].1, Some(rhea_id));
    assert_eq!(rows[1].3, Some(inv));
    let data: Value =
        sqlx::query_scalar("select data from app.audit_events where action = 'invitation.created'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(data["side"], "studio");
    assert_eq!(data["area"], "sales");
    assert_eq!(data["role_id"], h.roles.sales_rep.to_string());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_sales_lead_invitation_gives_every_sales_capability(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        SALES_URI,
        Some(&w.asha_s),
        sales_invite("Sana", "sana@xperie.nz", h.roles.sales_lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let session = google_sign_in(h, "sub-sana", "sana@xperie.nz")
        .await
        .expect("signed in");
    let me = body_json(h.me(&session).await).await;
    assert_eq!(strings(&me["studio_caps"]), Vec::<String>::new());
    assert_eq!(strings(&me["sales_caps"]).len(), 8);
    // A sales lead sees the team's Today.
    assert_eq!(
        get_as(h, "/api/sales/today", &session).await.status(),
        StatusCode::OK
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_someone_holding_the_roles_capabilities_may_invite_into_it(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let (hr, hr_s) = hr_person(h).await;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let lena_s = h.session_for(lena).await;

    // Without users.manage: the uniform 404, before the body is read.
    for body in [
        sales_invite("N", "n@xperie.nz", h.roles.sales_rep),
        json!({"nonsense": true}),
    ] {
        let res = post(h, SALES_URI, Some(&lena_s), body).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert_eq!(body_json(res).await, not_found_body());
    }
    let res = post(
        h,
        SALES_URI,
        Some(&w.riya_s),
        sales_invite("N", "n@xperie.nz", h.roles.sales_rep),
    )
    .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = post(
        h,
        SALES_URI,
        None,
        sales_invite("N", "n@xperie.nz", h.roles.sales_rep),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // users.manage but no sales capability: neither sales role.
    for role in [h.roles.sales_rep, h.roles.sales_lead] {
        let res = post(
            h,
            SALES_URI,
            Some(&hr_s),
            sales_invite("N", "n@xperie.nz", role),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body_json(res).await, json!({"error": "role_exceeds_actor"}));
    }
    // With sales.use on their studio role (one role per person: never a grant beside it): a
    // Sales rep, never a Sales lead.
    give_cap(h, hr, "sales.use").await;
    let res = post(
        h,
        SALES_URI,
        Some(&hr_s),
        sales_invite("N", "n@xperie.nz", h.roles.sales_lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await, json!({"error": "role_exceeds_actor"}));
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where email = 'n@xperie.nz'"
        )
        .await,
        0
    );
    let res = post(
        h,
        SALES_URI,
        Some(&hr_s),
        sales_invite("N", "n@xperie.nz", h.roles.sales_rep),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);

    // An invitation into a Sales lead (sent by the Admin) is not HR's to resend or withdraw.
    let res = post(
        h,
        SALES_URI,
        Some(&w.asha_s),
        sales_invite("Sana", "sana@xperie.nz", h.roles.sales_lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let inv = id_of(&body_json(res).await);
    let res = post_empty(
        h,
        &format!("/api/admin/invitations/{inv}/resend"),
        Some(&hr_s),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await, json!({"error": "role_exceeds_actor"}));
    let res = delete(h, &format!("/api/admin/invitations/{inv}"), Some(&hr_s)).await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    // The Admin may.
    let res = delete(h, &format!("/api/admin/invitations/{inv}"), Some(&w.asha_s)).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_and_sales_roles_never_cross(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    // A sales-area role is never put on a studio membership: the studio route refuses it.
    for freelancer in [false, true] {
        let mut body = staff_invite("N", "n@xperie.nz", h.roles.sales_rep);
        body["is_freelancer"] = json!(freelancer);
        if freelancer {
            body["access_ends_on"] = json!("2027-01-31");
        }
        let res = post(h, "/api/admin/invitations/studio", Some(&w.asha_s), body).await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body_json(res).await, json!({"error": "role_area_mismatch"}));
    }
    // And a studio role (or a client role) is never a sales grant.
    for role in [h.roles.lead, h.roles.admin, h.roles.client_lead] {
        let res = post(
            h,
            SALES_URI,
            Some(&w.asha_s),
            sales_invite("N", "n@xperie.nz", role),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(body_json(res).await, json!({"error": "role_area_mismatch"}));
    }
    let res = post(
        h,
        SALES_URI,
        Some(&w.asha_s),
        sales_invite("N", "n@xperie.nz", RoleId(uuid::Uuid::now_v7())),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await, json!({"error": "unknown_role"}));
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where email = 'n@xperie.nz'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sales_invitation_input_is_checked(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let role = h.roles.sales_rep;
    for (body, want) in [
        // Staff sign in with Google: a Workspace address is required.
        (
            sales_invite("N", "n@gmail.com", role),
            "workspace_email_required",
        ),
        (
            sales_invite("", "n@xperie.nz", role),
            "invalid_display_name",
        ),
        (
            sales_invite("N", "not-an-email", role),
            "invalid_identifier",
        ),
    ] {
        let res = post(h, SALES_URI, Some(&w.asha_s), body.clone()).await;
        assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body_json(res).await, json!({"error": want}), "{body}");
    }
    // No phone and no freelancer fields: the body is exactly name, email and role.
    let res = post(
        h,
        SALES_URI,
        Some(&w.asha_s),
        json!({"display_name":"N","email":"n@xperie.nz","role_id":role,"is_freelancer":false}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    assert_eq!(count(h, "select count(*) from app.invitations").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sales_invitation_resend_revoke_and_expiry(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let body = sales_invite("Rhea", "rhea@xperie.nz", h.roles.sales_rep);
    let res = post(h, SALES_URI, Some(&w.asha_s), body.clone()).await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let inv = id_of(&body_json(res).await);
    assert_eq!(emails(h, 1).await.len(), 1);

    // A second invitation while this one lives: already invited.
    let res = post(h, SALES_URI, Some(&w.asha_s), body.clone()).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(body_json(res).await, json!({"error": "already_invited"}));

    // Resend: a fresh 7 days and the same message again.
    h.clock.set(t0() + chrono::Duration::days(3));
    let res = post_empty(
        h,
        &format!("/api/admin/invitations/{inv}/resend"),
        Some(&w.asha_s),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let sent = emails(h, 2).await;
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].text, sent[1].text);
    let expires: DateTime<Utc> =
        sqlx::query_scalar("select expires_at from app.invitations where id = $1::uuid")
            .bind(&inv)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(expires, t0() + chrono::Duration::days(10));

    // Revoke: the invitation no longer signs anyone in.
    let res = delete(h, &format!("/api/admin/invitations/{inv}"), Some(&w.asha_s)).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(
        google_sign_in(h, "sub-rhea", "rhea@xperie.nz")
            .await
            .is_none()
    );

    // Invited again: the same user row and grant, now as a Sales lead.
    let res = post(
        h,
        SALES_URI,
        Some(&w.asha_s),
        sales_invite("Rhea", "rhea@xperie.nz", h.roles.sales_lead),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_ne!(id_of(&body_json(res).await), inv);
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where email = 'rhea@xperie.nz'"
        )
        .await,
        1
    );
    let role: uuid::Uuid = sqlx::query_scalar(
        "select g.role_id from app.sales_grants g join app.users u on u.id = g.user_id \
         where u.email = 'rhea@xperie.nz'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(role, h.roles.sales_lead.as_uuid());

    // Expired: no sign-in, and it can be sent again.
    h.clock.set(t0() + chrono::Duration::days(11));
    assert!(
        google_sign_in(h, "sub-rhea", "rhea@xperie.nz")
            .await
            .is_none()
    );
    let res = post(
        h,
        SALES_URI,
        Some(&w.asha_s),
        sales_invite("Rhea", "rhea@xperie.nz", h.roles.sales_rep),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let session = google_sign_in(h, "sub-rhea", "rhea@xperie.nz")
        .await
        .expect("the new invitation signs her in");
    let me = body_json(h.me(&session).await).await;
    assert_eq!(strings(&me["sales_caps"]), ["sales.use"]);

    let actions: Vec<String> = audit_actions(h).await.into_iter().map(|r| r.0).collect();
    assert_eq!(
        actions,
        [
            "invitation.created",
            "invitation.resent",
            "invitation.revoked",
            "invitation.created",
            "invitation.created",
            "invitation.accepted"
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn someone_who_already_has_an_account_is_told_so(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    // An active member of the studio: their role is changed in Admin > People instead.
    h.studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let res = post(
        h,
        SALES_URI,
        Some(&w.asha_s),
        sales_invite("Lena", "lena@xperie.nz", h.roles.sales_rep),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(body_json(res).await, json!({"error": "already_exists"}));

    // Someone with a live studio invitation: already invited, either way round.
    let res = post(
        h,
        "/api/admin/invitations/studio",
        Some(&w.asha_s),
        staff_invite("Meera", "meera@xperie.nz", h.roles.artist),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let res = post(
        h,
        SALES_URI,
        Some(&w.asha_s),
        sales_invite("Meera", "meera@xperie.nz", h.roles.sales_rep),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(body_json(res).await, json!({"error": "already_invited"}));
    let res = post(
        h,
        SALES_URI,
        Some(&w.asha_s),
        sales_invite("Rhea", "rhea@xperie.nz", h.roles.sales_rep),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let res = post(
        h,
        "/api/admin/invitations/studio",
        Some(&w.asha_s),
        staff_invite("Rhea", "rhea@xperie.nz", h.roles.artist),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    assert_eq!(body_json(res).await, json!({"error": "already_invited"}));
    // A client user.
    let res = post(
        h,
        SALES_URI,
        Some(&w.asha_s),
        sales_invite("Riya", "riya@kestrel.com", h.roles.sales_rep),
    )
    .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        body_json(res).await,
        json!({"error": "workspace_email_required"})
    );
    assert_eq!(count(h, "select count(*) from app.sales_grants").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_sales_roles_offered_are_the_ones_the_inviter_may_give(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = "/api/admin/invitations/sales-roles";
    let names = |v: &Value| -> Vec<String> {
        v["roles"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap().to_string())
            .collect()
    };
    let res = get_as(h, uri, &w.asha_s).await;
    assert_eq!(res.status(), StatusCode::OK);
    let all = body_json(res).await;
    assert_eq!(names(&all), ["Sales rep", "Sales manager"]);
    assert_eq!(all["roles"][0]["id"], h.roles.sales_rep.to_string());
    assert_eq!(all["roles"][0]["builtin_key"], "sales_rep");

    let (hr, hr_s) = hr_person(h).await;
    let res = get_as(h, uri, &hr_s).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(names(&body_json(res).await), Vec::<String>::new());
    give_cap(h, hr, "sales.use").await;
    let res = get_as(h, uri, &hr_s).await;
    assert_eq!(names(&body_json(res).await), ["Sales rep"]);

    // Without users.manage: 404.
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let lena_s = h.session_for(lena).await;
    assert_eq!(
        get_as(h, uri, &lena_s).await.status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        get_as(h, uri, &w.riya_s).await.status(),
        StatusCode::NOT_FOUND
    );
}

// ---------------------------------------------------------------------------------------------
// 30 Dec 2026: invitations by email, with an optional WhatsApp copy
// ---------------------------------------------------------------------------------------------

/// `(channel, status)` of every delivery of the invitation for `identifier`, once `n` of them
/// have settled (sent or failed), by channel (the sends run side by side).
async fn settled_deliveries(h: &Harness, identifier: &str, n: usize) -> Vec<(String, String)> {
    let sql = "select d.channel, d.status from app.message_deliveries d \
               join app.invitations i on i.id = d.invitation_id \
               where i.identifier = $1 order by d.channel, d.id";
    let mut rows: Vec<(String, String)> = Vec::new();
    for _ in 0..300 {
        rows = sqlx::query_as(sql)
            .bind(identifier)
            .fetch_all(&h.db.admin)
            .await
            .unwrap();
        if rows.iter().filter(|(_, s)| s != "queued").count() >= n {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    rows
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_invitation_with_a_phone_goes_by_email_and_as_a_whatsapp_copy(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.asha_s),
        json!({"display_name":"Dev","email":"Dev@Kestrel.com","phone":"98765 43210",
               "role_id":h.roles.client_reviewer}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let mail = emails(h, 1).await;
    assert_eq!(mail.len(), 1);
    assert_eq!(mail[0].to, "dev@kestrel.com");
    // The copy is today's invitation template: who invites, and the link.
    let wa = whatsapps(h, 1).await;
    assert_eq!(wa.len(), 1);
    let asha_name: String = sqlx::query_scalar("select display_name from app.users where id = $1")
        .bind(w.asha.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(
        wa[0],
        (
            "+919876543210".to_string(),
            "xp_invitation".to_string(),
            vec![asha_name, project_link(w.p1)]
        )
    );
    // One person, with both; the invitation is matched by the email.
    let (email, phone): (Option<String>, Option<String>) =
        sqlx::query_as("select email::text, phone from app.users where display_name = 'Dev'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(email.as_deref(), Some("dev@kestrel.com"));
    assert_eq!(phone.as_deref(), Some("+919876543210"));
    assert_eq!(
        settled_deliveries(h, "dev@kestrel.com", 2).await,
        [
            ("email".to_string(), "sent".to_string()),
            ("whatsapp".to_string(), "sent".to_string())
        ]
    );
    // Without a phone: the email alone.
    h.wa.clear();
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.asha_s),
        project_invite("Ben", "ben@kestrel.com", h.roles.client_reviewer),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(emails(h, 2).await.len(), 2);
    assert!(whatsapps(h, 1).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_failed_whatsapp_copy_still_invites_and_the_email_goes(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    h.wa.refuse_next_template(providers::whatsapp::FakeRefusal::Rejected(
        "not a WhatsApp number".into(),
    ));
    let res = post(
        h,
        "/api/admin/invitations/studio",
        Some(&w.asha_s),
        json!({"display_name":"Gus","email":"gus@example.com","phone":"+919812345678",
               "role_id":h.roles.freelancer,"is_freelancer":true,"access_ends_on":"2027-01-15"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let id: uuid::Uuid = body_json(res).await["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(emails(h, 1).await[0].to, "gus@example.com");
    assert!(whatsapps(h, 1).await.is_empty());
    assert_eq!(
        settled_deliveries(h, "gus@example.com", 2).await,
        [
            ("email".to_string(), "sent".to_string()),
            ("whatsapp".to_string(), "failed".to_string())
        ]
    );
    // The email is what counts: the invitation is not "Delivery failed".
    let failed = db::deliveries::failed_invitations(&h.db.admin, &[domain::ids::InvitationId(id)])
        .await
        .unwrap();
    assert!(failed.is_empty(), "{failed:?}");
    // And Gus signs in with the email.
    sign_in_code(h, "gus@example.com").await;
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where email = 'gus@example.com' and status = 'active'"
        )
        .await,
        1
    );
}

/// Someone invited by phone alone before 30 Dec, who never signed in: invited again with an
/// email (and the same phone) by the studio, their record gets the email and they sign in with
/// it. A client-side inviter changes nobody's record: their invitation makes a person of the
/// email, without the phone, and sends no copy.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_invitation_by_email_reaches_someone_invited_by_phone_before(pool: PgPool) {
    use db::testing::{NewInvitation, NewUser, UserStatus};
    let w = world(pool).await;
    let h = &w.h;
    let old_phone = async |name: &'static str, phone: &'static str| {
        let user = h
            .studio
            .user(NewUser {
                side: Side::Client,
                display_name: name,
                email: None,
                phone: Some(phone),
                google_sub: None,
                status: UserStatus::Invited,
            })
            .await
            .unwrap();
        h.studio.link_client(user, w.kestrel).await.unwrap();
        h.studio
            .member(
                w.p1,
                user,
                Some(h.roles.client_reviewer),
                MemberStatus::Invited,
            )
            .await
            .unwrap();
        h.studio
            .invitation(NewInvitation {
                side: Side::Client,
                identifier: phone,
                user_id: user,
                role_id: h.roles.client_reviewer,
                project_id: Some(w.p1),
                invited_by: w.asha,
                expires_at: t0() + chrono::Duration::days(7),
            })
            .await
            .unwrap();
        user
    };
    let pia = old_phone("Pia", "+919876543210").await;
    let users = count(h, "select count(*) from app.users").await;

    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.asha_s),
        json!({"display_name":"Pia","email":"pia@kestrel.com","phone":"+91 98765 43210",
               "role_id":h.roles.client_reviewer}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    assert_eq!(count(h, "select count(*) from app.users").await, users);
    let email: Option<String> =
        sqlx::query_scalar("select email::text from app.users where id = $1")
            .bind(pia.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(email.as_deref(), Some("pia@kestrel.com"));
    // The old invitation by phone gave way to the one by email.
    assert_eq!(
        count(
            h,
            "select count(*) from app.invitations where identifier = '+919876543210' \
             and revoked_at is null"
        )
        .await,
        0
    );
    emails(h, 1).await;
    assert_eq!(whatsapps(h, 1).await.len(), 1);
    sign_in_code(h, "pia@kestrel.com").await;
    let status: String = sqlx::query_scalar("select status from app.users where id = $1")
        .bind(pia.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "active");

    // Riya (client lead) invites Oli, once invited by phone: a new person of the email.
    let oli = old_phone("Oli", "+919800000002").await;
    h.wa.clear();
    let before = h.email.sent().len();
    let res = post(
        h,
        &format!("/api/projects/{}/invitations", w.p1),
        Some(&w.riya_s),
        json!({"display_name":"Oli","email":"oli@kestrel.com","phone":"+919800000002",
               "role_id":h.roles.client_reviewer}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let (email, phone): (Option<String>, Option<String>) =
        sqlx::query_as("select email::text, phone from app.users where id = $1")
            .bind(oli.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!((email, phone.as_deref()), (None, Some("+919800000002")));
    let phone: Option<String> =
        sqlx::query_scalar("select phone from app.users where email = 'oli@kestrel.com'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(phone, None);
    assert_eq!(emails(h, before + 1).await.len(), before + 1);
    assert!(whatsapps(h, 1).await.is_empty());
}
