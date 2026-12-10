//! Custom roles and user administration (Task 9): the capability catalogue, role CRUD with its
//! guardrails, user role/status/end-date changes, the last-admin rule (including under
//! concurrency), the uniform 404, audit trail and "no cached permissions".
//! Runs under a real `xp_app` login (forced RLS) with a `FixedClock`.

use std::collections::BTreeSet;
use std::time::Duration;

use crate::common::*;
use axum::{
    body::Body,
    http::{Method, Request, Response, StatusCode, header},
};
use chrono::NaiveDate;
use db::testing::{MemberStatus, NewUser, UserStatus};
use db::tx::with_user;
use domain::capability::{Cap, Sides, client_offerable_caps, studio_offerable_caps};
use domain::ids::{ProjectId, RoleId, UserId};
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;
use strum::IntoEnumIterator;
use tower::ServiceExt;
use uuid::Uuid;

struct World {
    h: Harness,
    asha: UserId,
    asha_s: String,
    lena: UserId,
    lena_s: String,
    arun: UserId,
    arun_s: String,
    riya: UserId,
    riya_s: String,
    p1: ProjectId,
}

/// Admin Asha (the only Admin), Lead Lena, Artist Arun (assigned to P1), Client lead Riya on P1.
async fn world(pool: PgPool) -> World {
    let mut h = harness(pool).await;
    // These tests are about the built-in roles themselves: the real Artist, not the worlds'
    // "Artist (limited)".
    h.roles.artist = builtin_artist(&h).await;
    let asha = h.admin_user().await;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let arun = h
        .studio
        .staff("Arun", "arun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let kestrel = h.studio.client_company("Kestrel").await.unwrap();
    let p1 = h
        .studio
        .project(kestrel, "P1", "Launch film")
        .await
        .unwrap();
    h.studio.assign(p1, arun).await.unwrap();
    let riya = h
        .studio
        .client(kestrel, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(p1, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    World {
        asha_s: h.session_for(asha).await,
        lena_s: h.session_for(lena).await,
        arun_s: h.session_for(arun).await,
        riya_s: h.session_for(riya).await,
        h,
        asha,
        lena,
        arun,
        riya,
        p1,
    }
}

async fn call(
    h: &Harness,
    method: Method,
    uri: &str,
    session: Option<&str>,
    body: Option<Value>,
) -> Response<Body> {
    let mut req = Request::builder().method(method).uri(uri);
    if let Some(s) = session {
        req = req.header(header::COOKIE, format!("xp_session={s}"));
    }
    let body = match body {
        Some(b) => {
            req = req.header(header::CONTENT_TYPE, "application/json");
            Body::from(b.to_string())
        }
        None => Body::empty(),
    };
    h.send(req.body(body).unwrap()).await
}

async fn get(h: &Harness, uri: &str, s: &str) -> Response<Body> {
    call(h, Method::GET, uri, Some(s), None).await
}
async fn post(h: &Harness, uri: &str, s: &str, body: Value) -> Response<Body> {
    call(h, Method::POST, uri, Some(s), Some(body)).await
}
async fn patch(h: &Harness, uri: &str, s: &str, body: Value) -> Response<Body> {
    call(h, Method::PATCH, uri, Some(s), Some(body)).await
}
async fn delete(h: &Harness, uri: &str, s: &str) -> Response<Body> {
    call(h, Method::DELETE, uri, Some(s), None).await
}

fn not_found_body() -> Value {
    json!({"error": "not_found"})
}

fn err(code: &str) -> Value {
    json!({ "error": code })
}

/// Assert status and body of a response in one go.
async fn expect(res: Response<Body>, status: StatusCode, body: Value) {
    assert_eq!(res.status(), status);
    assert_eq!(body_json(res).await, body);
}

async fn expect_422(res: Response<Body>, code: &str) {
    expect(res, StatusCode::UNPROCESSABLE_ENTITY, err(code)).await;
}

fn keys(v: &Value) -> BTreeSet<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap().to_string())
        .collect()
}

fn set(caps: &[Cap]) -> BTreeSet<String> {
    caps.iter().map(|c| c.key().to_string()).collect()
}

async fn count(h: &Harness, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

async fn role_by_name(h: &Harness, name: &str) -> RoleId {
    RoleId(
        sqlx::query_scalar::<_, Uuid>("select id from app.roles where name = $1")
            .bind(name)
            .fetch_one(&h.db.admin)
            .await
            .unwrap(),
    )
}

async fn caps_in_db(h: &Harness, role: RoleId) -> BTreeSet<String> {
    sqlx::query_scalar::<_, String>("select cap_key from app.role_capabilities where role_id = $1")
        .bind(role.as_uuid())
        .fetch_all(&h.db.admin)
        .await
        .unwrap()
        .into_iter()
        .collect()
}

/// `(actor, target_id, data)` of every audit event with this action, oldest first.
async fn audit(h: &Harness, action: &str) -> Vec<(Option<Uuid>, Option<Uuid>, Value)> {
    let rows: Vec<(Option<Uuid>, Option<Uuid>, String)> = sqlx::query_as(
        "select actor_user_id, target_id, data::text from app.audit_events \
         where action = $1 order by id",
    )
    .bind(action)
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    rows.into_iter()
        .map(|(a, t, d)| (a, t, serde_json::from_str(&d).unwrap()))
        .collect()
}

fn new_role(side: &str, name: &str, caps: &[Cap]) -> Value {
    let caps: Vec<&str> = caps.iter().map(|c| c.key()).collect();
    if side == "studio" {
        json!({"side": side, "name": name, "project_scope": "assigned", "caps": caps})
    } else {
        json!({"side": side, "name": name, "caps": caps})
    }
}

// ---------------------------------------------------------------------------------------------
// Brief tests
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_role_rejects_locked_caps(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        new_role(
            "client",
            "Sneaky",
            &[Cap::ProjectView, Cap::VersionViewInternal],
        ),
    )
    .await;
    expect_422(res, "locked_cap_for_client_role").await;
    assert_eq!(
        count(h, "select count(*) from app.roles where name = 'Sneaky'").await,
        0
    );
    // Every studio-only capability is refused on its own, and so is a PATCH adding one.
    for cap in Cap::iter().filter(|c| c.meta().sides == Sides::StudioOnly) {
        let res = post(
            h,
            "/api/admin/roles",
            &w.asha_s,
            new_role("client", "Probe", &[Cap::ProjectView, cap]),
        )
        .await;
        expect_422(res, "locked_cap_for_client_role").await;
    }
    let res = patch(
        h,
        &format!("/api/admin/roles/{}", h.roles.client_reviewer),
        &w.asha_s,
        json!({"caps": ["project.view", "files.view_internal"]}),
    )
    .await;
    expect_422(res, "locked_cap_for_client_role").await;
    assert_eq!(
        caps_in_db(h, h.roles.client_reviewer).await,
        set(&[
            Cap::ProjectView,
            Cap::VersionViewShared,
            Cap::CommentCreate,
            Cap::BriefUpload,
            Cap::FinalDownload
        ])
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_capabilities_list_hides_locked(pool: PgPool) {
    let w = world(pool).await;
    let res = get(&w.h, "/api/admin/capabilities", &w.asha_s).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    let flat = |side: &str| -> BTreeSet<String> {
        body[side]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|g| g["caps"].as_array().unwrap())
            .map(|c| c["key"].as_str().unwrap().to_string())
            .collect()
    };
    let client = flat("client");
    let offered: BTreeSet<String> = client_offerable_caps()
        .iter()
        .map(|c| c.key().to_string())
        .collect();
    assert_eq!(client, offered, "exactly the client-offerable capabilities");
    for cap in Cap::iter().filter(|c| c.meta().sides == Sides::StudioOnly) {
        assert!(
            !client.contains(cap.key()),
            "{} must not be listed for client roles",
            cap.key()
        );
    }
    let studio = flat("studio");
    assert_eq!(
        studio,
        studio_offerable_caps()
            .iter()
            .map(|c| c.key().to_string())
            .collect::<BTreeSet<_>>()
    );
    for cap in Cap::iter().filter(|c| c.meta().sides == Sides::ClientOnly) {
        assert!(!studio.contains(cap.key()), "{} is client-only", cap.key());
    }
    // Shape: groups of {key, label}; groups are not repeated.
    let first = &body["client"][0];
    assert!(first["group"].is_string());
    assert!(first["caps"][0]["key"].is_string() && first["caps"][0]["label"].is_string());
    let groups: Vec<&str> = body["studio"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["group"].as_str().unwrap())
        .collect();
    assert_eq!(groups.len(), groups.iter().collect::<BTreeSet<_>>().len());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cannot_delete_builtin(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let all = [
        h.roles.admin,
        h.roles.lead,
        h.roles.artist,
        h.roles.freelancer,
        h.roles.client_lead,
        h.roles.client_reviewer,
    ];
    let before = count(h, "select count(*) from app.role_capabilities").await;
    for role in all {
        let res = delete(h, &format!("/api/admin/roles/{role}"), &w.asha_s).await;
        expect_422(res, "builtin_role_not_deletable").await;
    }
    assert_eq!(
        count(h, "select count(*) from app.roles where is_builtin").await,
        8 // six studio built-ins and the two sales roles (not listed in the roles admin)
    );
    assert_eq!(
        count(h, "select count(*) from app.role_capabilities").await,
        before
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cannot_delete_role_in_use(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    // Studio role held by a user.
    let colorist = h
        .studio
        .role(
            Side::Studio,
            "Colorist",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let cleo = h
        .studio
        .staff("Cleo", "cleo@xperie.nz", colorist)
        .await
        .unwrap();
    let res = delete(h, &format!("/api/admin/roles/{colorist}"), &w.asha_s).await;
    expect_422(res, "role_in_use").await;
    // Client role held by a project member.
    let viewer = h
        .studio
        .role(Side::Client, "Viewer", None, &[Cap::ProjectView])
        .await
        .unwrap();
    let kestrel: Uuid = sqlx::query_scalar("select client_company_id from app.projects limit 1")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    let vik = h
        .studio
        .client(kestrel.into(), "Vik", "vik@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(w.p1, vik, Some(viewer), MemberStatus::Active)
        .await
        .unwrap();
    let res = delete(h, &format!("/api/admin/roles/{viewer}"), &w.asha_s).await;
    expect_422(res, "role_in_use").await;
    // A role referenced only by an invitation, even a pending one, is in use too.
    let temp = h
        .studio
        .role(
            Side::Studio,
            "Temp",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    h.invited_staff("Ivy", "ivy@xperie.nz", w.asha).await;
    sqlx::query("update app.invitations set role_id = $1 where identifier = 'ivy@xperie.nz'")
        .bind(temp.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let res = delete(h, &format!("/api/admin/roles/{temp}"), &w.asha_s).await;
    expect_422(res, "role_in_use").await;
    // Nothing was deleted; once nobody holds it, the role goes.
    assert_eq!(
        count(
            h,
            "select count(*) from app.roles where name in ('Colorist','Viewer','Temp')"
        )
        .await,
        3
    );
    sqlx::query("delete from app.studio_memberships where user_id = $1")
        .bind(cleo.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let res = delete(h, &format!("/api/admin/roles/{colorist}"), &w.asha_s).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn last_admin_cannot_be_downgraded_or_deactivated(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = format!("/api/admin/users/{}", w.asha);
    // Downgrade the only Admin.
    let res = patch(h, &uri, &w.asha_s, json!({"role_id": h.roles.lead})).await;
    expect_422(res, "last_admin").await;
    // Deactivate the only Admin: refused, and their session survives (rolled back together).
    let res = patch(h, &uri, &w.asha_s, json!({"status": "deactivated"})).await;
    expect_422(res, "last_admin").await;
    assert_eq!(h.me(&w.asha_s).await.status(), StatusCode::OK);
    assert_eq!(
        count(
            h,
            "select count(*) from app.audit_events where action like 'user.%'"
        )
        .await,
        0,
        "a refused change leaves no audit entry"
    );

    // Editing a role's capabilities counts too: Asha moves to a custom role holding both caps.
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        json!({"side": "studio", "name": "Ops", "project_scope": "all",
               "caps": ["project.view", "users.manage", "roles.manage"]}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let ops = RoleId(
        body_json(res).await["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap(),
    );
    // Moving the Admin to Ops is fine (Ops holds both), and the Admin role then holds nobody.
    let res = patch(h, &uri, &w.asha_s, json!({"role_id": ops})).await;
    assert_eq!(res.status(), StatusCode::OK);
    // Removing either capability from Ops would leave no Admin.
    for kept in [
        json!(["project.view", "users.manage"]),
        json!(["project.view", "roles.manage"]),
    ] {
        let res = patch(
            h,
            &format!("/api/admin/roles/{ops}"),
            &w.asha_s,
            json!({"caps": kept}),
        )
        .await;
        expect_422(res, "last_admin").await;
    }
    assert_eq!(
        caps_in_db(h, ops).await,
        set(&[Cap::ProjectView, Cap::UsersManage, Cap::RolesManage])
    );
    // Deleting a role cannot dodge it either: Ops is held, so it is refused anyway.
    let res = delete(h, &format!("/api/admin/roles/{ops}"), &w.asha_s).await;
    expect_422(res, "role_in_use").await;

    // With a second Admin the first can be downgraded, and then the second is the last.
    let bela = h
        .studio
        .staff("Bela", "bela@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    // (Bela, a full Admin, makes the change: Asha's narrower Ops role may not grant Lead.)
    let bela_s = h.session_for(bela).await;
    let res = patch(h, &uri, &bela_s, json!({"role_id": h.roles.lead})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = patch(
        h,
        &format!("/api/admin/users/{bela}"),
        &bela_s,
        json!({"status": "deactivated"}),
    )
    .await;
    expect_422(res, "last_admin").await;
}

/// FX1 (DATA-2): taking one's own `users.manage` and deactivating oneself in one request must not
/// report a deactivation the database refused; and one may drop `roles.manage` from one's own
/// role (another Admin remains).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn changes_to_ones_own_capabilities_are_whole_or_refused(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let bela = h
        .studio
        .staff("Bela", "bela@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.asha),
        &w.asha_s,
        json!({"role_id": h.roles.lead, "status": "deactivated"}),
    )
    .await;
    expect_422(res, "change_role_and_status_separately").await;
    assert_eq!(h.me(&w.asha_s).await.status(), StatusCode::OK);
    assert_eq!(admin_count(h).await, 2);

    let ops = h
        .studio
        .role(
            Side::Studio,
            "Ops",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    sqlx::query("update app.studio_memberships set role_id = $2 where user_id = $1")
        .bind(bela.as_uuid())
        .bind(ops.as_uuid())
        .execute(&h.db.admin)
        .await
        .unwrap();
    let bela_s = h.session_for(bela).await;
    let res = patch(
        h,
        &format!("/api/admin/roles/{ops}"),
        &bela_s,
        json!({"caps": ["project.view", "users.manage", "milestone.edit"]}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        caps_in_db(h, ops).await,
        set(&[Cap::ProjectView, Cap::UsersManage, Cap::MilestoneEdit])
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn copy_builtin_then_edit(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        json!({"side": "client", "name": "Client viewer", "copy_from": h.roles.client_reviewer}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let created = body_json(res).await;
    let reviewer_caps = caps_in_db(h, h.roles.client_reviewer).await;
    assert_eq!(keys(&created["caps"]), reviewer_caps, "copied capabilities");
    assert_eq!(created["is_builtin"], json!(false));
    assert_eq!(created["name"], json!("Client viewer"));
    assert!(
        created.get("project_scope").is_none(),
        "client roles have no scope"
    );
    let viewer = RoleId(created["id"].as_str().unwrap().parse().unwrap());

    // Remove comment.create from the copy; the original stays as it was.
    let remaining: Vec<&str> = reviewer_caps
        .iter()
        .map(String::as_str)
        .filter(|k| *k != "comment.create")
        .collect();
    let res = patch(
        h,
        &format!("/api/admin/roles/{viewer}"),
        &w.asha_s,
        json!({"caps": remaining}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(!keys(&body_json(res).await["caps"]).contains("comment.create"));
    assert_eq!(caps_in_db(h, h.roles.client_reviewer).await, reviewer_caps);

    // A member holding it reads the project but cannot create comments.
    let kestrel: Uuid = sqlx::query_scalar("select client_company_id from app.projects limit 1")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    let dev = h
        .studio
        .client(kestrel.into(), "Dev", "dev@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(w.p1, dev, Some(viewer), MemberStatus::Active)
        .await
        .unwrap();
    let dev_s = h.session_for(dev).await;
    let res = get(h, &format!("/api/projects/{}", w.p1), &dev_s).await;
    assert_eq!(res.status(), StatusCode::OK);
    let me = body_json(h.me(&dev_s).await).await;
    let caps = keys(&me["project_caps"][w.p1.to_string()]);
    assert!(caps.contains("project.view"));
    assert!(!caps.contains("comment.create"));

    // Name is required; a copy must stay on the source's side; the copy of a studio built-in
    // carries its scope.
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        json!({"side": "client", "copy_from": h.roles.client_reviewer}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        json!({"side": "studio", "name": "Wrong side", "copy_from": h.roles.client_reviewer}),
    )
    .await;
    expect_422(res, "side_mismatch").await;
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        json!({"side": "studio", "name": "Lead copy", "copy_from": h.roles.lead}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let lead_copy = body_json(res).await;
    assert_eq!(lead_copy["project_scope"], json!("all"));
    assert_eq!(keys(&lead_copy["caps"]), caps_in_db(h, h.roles.lead).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn capability_removal_applies_on_next_request(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = format!("/api/projects/{}", w.p1);
    // Arun's session is open and works.
    assert_eq!(get(h, &uri, &w.arun_s).await.status(), StatusCode::OK);
    assert_eq!(get(h, &uri, &w.arun_s).await.status(), StatusCode::OK);

    // The Artist role loses project.view.
    let artist = caps_in_db(h, h.roles.artist).await;
    let rest: Vec<&str> = artist
        .iter()
        .map(String::as_str)
        .filter(|k| *k != "project.view")
        .collect();
    let res = patch(
        h,
        &format!("/api/admin/roles/{}", h.roles.artist),
        &w.asha_s,
        json!({"caps": rest}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    // The very next request: the uniform 404, same bytes as a project that does not exist.
    let res = get(h, &uri, &w.arun_s).await;
    let status = res.status();
    let gone = body_json(res).await;
    assert_eq!((status, &gone), (StatusCode::NOT_FOUND, &not_found_body()));
    let res = get(h, &format!("/api/projects/{}", ProjectId::new()), &w.arun_s).await;
    assert_eq!(body_json(res).await, gone);
    // The session itself is still valid, and /api/me reflects the removal.
    let me = h.me(&w.arun_s).await;
    assert_eq!(me.status(), StatusCode::OK);
    assert!(!keys(&body_json(me).await["studio_caps"]).contains("project.view"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn role_changes_audited_with_before_after(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        new_role("studio", "Colorist", &[Cap::ProjectView, Cap::TaskEdit]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    let id = body_json(res).await["id"].as_str().unwrap().to_string();

    let res = patch(
        h,
        &format!("/api/admin/roles/{id}"),
        &w.asha_s,
        json!({"name": "Senior colorist", "caps": ["project.view", "version.upload"]}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    // A no-op patch writes nothing.
    let res = patch(
        h,
        &format!("/api/admin/roles/{id}"),
        &w.asha_s,
        json!({"name": "Senior colorist"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);

    let res = delete(h, &format!("/api/admin/roles/{id}"), &w.asha_s).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let created = audit(h, "role.created").await;
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].0, Some(w.asha.as_uuid()));
    assert_eq!(created[0].1.map(|u| u.to_string()), Some(id.clone()));
    assert_eq!(created[0].2["after"]["name"], json!("Colorist"));
    assert_eq!(
        keys(&created[0].2["after"]["caps"]),
        set(&[Cap::ProjectView, Cap::TaskEdit])
    );

    let updated = audit(h, "role.updated").await;
    assert_eq!(updated.len(), 1, "the no-op patch is not audited");
    let data = &updated[0].2;
    assert_eq!(data["before"]["name"], json!("Colorist"));
    assert_eq!(data["after"]["name"], json!("Senior colorist"));
    assert_eq!(
        keys(&data["before"]["caps"]),
        set(&[Cap::ProjectView, Cap::TaskEdit])
    );
    assert_eq!(
        keys(&data["after"]["caps"]),
        set(&[Cap::ProjectView, Cap::VersionUpload])
    );
    assert_eq!(data["after"]["project_scope"], json!("assigned"));

    let deleted = audit(h, "role.deleted").await;
    assert_eq!(deleted.len(), 1);
    assert_eq!(deleted[0].2["before"]["name"], json!("Senior colorist"));
    assert_eq!(
        keys(&deleted[0].2["before"]["caps"]),
        set(&[Cap::ProjectView, Cap::VersionUpload])
    );
}

// ---------------------------------------------------------------------------------------------
// Extra tests
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_role_rejects_client_only_caps(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    for cap in Cap::iter().filter(|c| c.meta().sides == Sides::ClientOnly) {
        let res = post(
            h,
            "/api/admin/roles",
            &w.asha_s,
            new_role("studio", "Hybrid", &[Cap::ProjectView, cap]),
        )
        .await;
        expect_422(res, "locked_cap_for_studio_role").await;
    }
    assert_eq!(
        count(h, "select count(*) from app.roles where name = 'Hybrid'").await,
        0
    );
    let res = patch(
        h,
        &format!("/api/admin/roles/{}", h.roles.lead),
        &w.asha_s,
        json!({"caps": ["project.view", "version.approve"]}),
    )
    .await;
    expect_422(res, "locked_cap_for_studio_role").await;
    assert!(
        !caps_in_db(h, h.roles.lead)
            .await
            .contains("version.approve")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unknown_capability_rejected(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    for bad in [
        "nope.nothing",
        "project.View",
        "",
        "project.view; drop table x",
    ] {
        let res = post(
            h,
            "/api/admin/roles",
            &w.asha_s,
            json!({"side": "studio", "name": "X", "project_scope": "assigned", "caps": ["project.view", bad]}),
        )
        .await;
        expect_422(res, "unknown_capability").await;
        let res = patch(
            h,
            &format!("/api/admin/roles/{}", h.roles.lead),
            &w.asha_s,
            json!({"caps": [bad]}),
        )
        .await;
        expect_422(res, "unknown_capability").await;
    }
    assert_eq!(
        count(h, "select count(*) from app.roles where name = 'X'").await,
        0
    );
}

/// Every admin route, as `(method, uri, body)`.
fn admin_routes(role: RoleId, user: UserId) -> Vec<(Method, String, Option<Value>)> {
    vec![
        (Method::GET, "/api/admin/capabilities".into(), None),
        (Method::GET, "/api/admin/roles".into(), None),
        (
            Method::POST,
            "/api/admin/roles".into(),
            Some(new_role("studio", "Intruder", &[Cap::ProjectView])),
        ),
        (
            Method::PATCH,
            format!("/api/admin/roles/{role}"),
            Some(json!({"name": "Hacked"})),
        ),
        (Method::DELETE, format!("/api/admin/roles/{role}"), None),
        (Method::GET, "/api/admin/users".into(), None),
        (
            Method::PATCH,
            format!("/api/admin/users/{user}"),
            Some(json!({"status": "deactivated"})),
        ),
    ]
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_side_principal_gets_404_on_every_admin_route(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    for (method, uri, body) in admin_routes(h.roles.client_reviewer, w.lena) {
        let res = call(h, method.clone(), &uri, Some(&w.riya_s), body).await;
        assert_eq!(
            res.status(),
            StatusCode::NOT_FOUND,
            "{method} {uri} must be the uniform 404 for a client user"
        );
        assert_eq!(body_json(res).await, not_found_body());
    }
    // Nothing changed.
    assert_eq!(
        count(
            h,
            "select count(*) from app.roles where name in ('Intruder','Hacked')"
        )
        .await,
        0
    );
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where status = 'deactivated'"
        )
        .await,
        0
    );
    // Unauthenticated: 401, as everywhere.
    let res = call(h, Method::GET, "/api/admin/users", None, None).await;
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lead_without_roles_manage_gets_404_on_roles_routes(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    for (method, uri, body) in admin_routes(h.roles.artist, w.arun) {
        let res = call(h, method.clone(), &uri, Some(&w.lena_s), body).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{method} {uri}");
        assert_eq!(body_json(res).await, not_found_body());
    }
    // Same for an artist.
    let res = get(h, "/api/admin/roles", &w.arun_s).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // The 404 is the same bytes whether or not the target exists.
    let res = patch(
        h,
        &format!("/api/admin/roles/{}", RoleId::new()),
        &w.lena_s,
        json!({"name": "x"}),
    )
    .await;
    expect(res, StatusCode::NOT_FOUND, not_found_body()).await;
    assert_eq!(
        count(
            h,
            "select count(*) from app.roles where name in ('Intruder','Hacked')"
        )
        .await,
        0
    );
}

/// Two locks: without the matching capability the route answers the uniform 404 (`can()`), and
/// the database refuses the write itself (FX1, DATA-2).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_role_without_roles_manage_cap_gets_404_and_rls_refuses_too(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    // "Almost admin": every studio capability except roles.manage.
    let almost: Vec<Cap> = studio_offerable_caps()
        .into_iter()
        .filter(|c| *c != Cap::RolesManage)
        .collect();
    let almost_role = h
        .studio
        .role(
            Side::Studio,
            "Almost admin",
            Some(ProjectScope::All),
            &almost,
        )
        .await
        .unwrap();
    let amy = h
        .studio
        .staff("Amy", "amy@xperie.nz", almost_role)
        .await
        .unwrap();
    let amy_s = h.session_for(amy).await;
    // As xp_app she reads every role but may not write one.
    let (visible, inserted) = with_user(&h.db.app, amy, async |c| {
        let visible: i64 = sqlx::query_scalar("select count(*) from app.roles")
            .fetch_one(&mut *c)
            .await?;
        sqlx::query("savepoint probe").execute(&mut *c).await?;
        let inserted = sqlx::query(
            "insert into app.roles (studio_id, side, name, project_scope) \
             values (app.current_studio_id(), 'studio', 'RLS probe', 'assigned')",
        )
        .execute(&mut *c)
        .await
        .is_ok();
        sqlx::query("rollback to savepoint probe")
            .execute(&mut *c)
            .await?;
        Ok::<_, sqlx::Error>((visible, inserted))
    })
    .await
    .unwrap();
    assert!(visible >= 6 && !inserted, "RLS lets her read, not write");
    for (method, uri, body) in admin_routes(h.roles.lead, w.arun)
        .into_iter()
        .filter(|(_, uri, _)| uri.contains("/roles") || uri.contains("capabilities"))
    {
        let res = call(h, method.clone(), &uri, Some(&amy_s), body).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{method} {uri}");
        assert_eq!(body_json(res).await, not_found_body());
    }
    // She does hold users.manage: the users routes work for her.
    assert_eq!(
        get(h, "/api/admin/users", &amy_s).await.status(),
        StatusCode::OK
    );
    // And the converse: roles.manage without users.manage cannot reach the users routes.
    let roles_only = h
        .studio
        .role(
            Side::Studio,
            "Roles only",
            Some(ProjectScope::All),
            &[Cap::ProjectView, Cap::RolesManage],
        )
        .await
        .unwrap();
    let ron = h
        .studio
        .staff("Ron", "ron@xperie.nz", roles_only)
        .await
        .unwrap();
    let ron_s = h.session_for(ron).await;
    assert_eq!(
        get(h, "/api/admin/roles", &ron_s).await.status(),
        StatusCode::OK
    );
    for (method, uri, body) in admin_routes(h.roles.lead, w.arun)
        .into_iter()
        .filter(|(_, uri, _)| uri.contains("/users"))
    {
        let res = call(h, method.clone(), &uri, Some(&ron_s), body).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{method} {uri}");
    }
    assert_eq!(
        count(
            h,
            "select count(*) from app.roles where name in ('Intruder','Hacked','RLS probe')"
        )
        .await,
        0
    );
    assert_eq!(
        count(
            h,
            "select count(*) from app.users where status = 'deactivated'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn editing_builtin_admin_caps_rejected_with_clean_422_before_db_guard(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let admin_uri = format!("/api/admin/roles/{}", h.roles.admin);
    let before = caps_in_db(h, h.roles.admin).await;
    assert_eq!(before, set(&studio_offerable_caps()));

    // Removing a capability, changing the scope: clean 422s, not a database error.
    let res = patch(h, &admin_uri, &w.asha_s, json!({"caps": ["project.view"]})).await;
    expect_422(res, "admin_role_fixed").await;
    let res = patch(
        h,
        &admin_uri,
        &w.asha_s,
        json!({"project_scope": "assigned"}),
    )
    .await;
    expect_422(res, "admin_role_fixed").await;
    assert_eq!(caps_in_db(h, h.roles.admin).await, before);
    // Sending the unchanged set is accepted and changes nothing.
    let all: Vec<String> = before.iter().cloned().collect();
    let res = patch(h, &admin_uri, &w.asha_s, json!({"caps": all})).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(caps_in_db(h, h.roles.admin).await, before);

    // Other built-ins: capabilities and name are editable, scope is fixed.
    let lead_uri = format!("/api/admin/roles/{}", h.roles.lead);
    let res = patch(
        h,
        &lead_uri,
        &w.asha_s,
        json!({"project_scope": "assigned"}),
    )
    .await;
    expect_422(res, "builtin_scope_fixed").await;
    let res = patch(
        h,
        &lead_uri,
        &w.asha_s,
        json!({"name": "Studio lead", "caps": ["project.view"]}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(caps_in_db(h, h.roles.lead).await, set(&[Cap::ProjectView]));
    let scope: String = sqlx::query_scalar("select project_scope from app.roles where id = $1")
        .bind(h.roles.lead.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(scope, "all");
    // The same scope value is accepted (idempotent save from a form).
    let res = patch(h, &lead_uri, &w.asha_s, json!({"project_scope": "all"})).await;
    assert_eq!(res.status(), StatusCode::OK);

    // The database is the second lock: even bypassing the API, xp_app cannot do it.
    let denied = with_user(&h.db.app, w.asha, async |c| {
        sqlx::query("delete from app.role_capabilities where role_id = $1")
            .bind(h.roles.admin.as_uuid())
            .execute(&mut *c)
            .await
            .map(|_| ())
    })
    .await;
    let rows = count(h, "select count(*) from app.role_capabilities where role_id in (select id from app.roles where builtin_key = 'admin')").await;
    assert!(
        denied.is_ok() && rows as usize == before.len(),
        "policy hides rows, deletes nothing"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reactivating_never_accepted_user_rejected(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let (ivy, _inv) = h.invited_staff("Ivy", "ivy@xperie.nz", w.asha).await;
    let uri = format!("/api/admin/users/{ivy}");
    // Activating an invited user by hand would skip the sign-in proof.
    let res = patch(h, &uri, &w.asha_s, json!({"status": "active"})).await;
    expect_422(res, "never_accepted").await;
    // Deactivate, then try to reactivate: still never accepted.
    let res = patch(h, &uri, &w.asha_s, json!({"status": "deactivated"})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = patch(h, &uri, &w.asha_s, json!({"status": "active"})).await;
    expect_422(res, "never_accepted").await;
    let status: String = sqlx::query_scalar("select status from app.users where id = $1")
        .bind(ivy.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "deactivated");
    assert_eq!(audit(h, "user.reactivated").await.len(), 0);

    // A user who was active (signed in, so last_active_at is set) can be reactivated.
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.lena),
        &w.asha_s,
        json!({"status": "deactivated"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(h.me(&w.lena_s).await.status(), StatusCode::UNAUTHORIZED);
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.lena),
        &w.asha_s,
        json!({"status": "active"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["status"], json!("active"));
    let re = audit(h, "user.reactivated").await;
    assert_eq!(re.len(), 1);
    assert_eq!(re[0].0, Some(w.asha.as_uuid()));
    assert_eq!(re[0].1, Some(w.lena.as_uuid()));
    assert_eq!(re[0].2["before"]["status"], json!("deactivated"));
    assert_eq!(re[0].2["after"]["status"], json!("active"));
    let new_s = h.session_for(w.lena).await;
    assert_eq!(h.me(&new_s).await.status(), StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn freelancer_cannot_get_all_scope_role(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let fay = h
        .studio
        .freelancer(
            "Fay",
            "fay@gmail.com",
            h.roles.freelancer,
            NaiveDate::from_ymd_opt(2026, 12, 31).unwrap(),
        )
        .await
        .unwrap();
    let uri = format!("/api/admin/users/{fay}");
    for all_scope in [h.roles.lead, h.roles.admin] {
        let res = patch(h, &uri, &w.asha_s, json!({"role_id": all_scope})).await;
        expect_422(res, "freelancer_requires_assigned_scope").await;
    }
    // Since 9 Dec 2026 the built-in Artist runs projects, which no freelancer may (0085).
    let res = patch(h, &uri, &w.asha_s, json!({"role_id": h.roles.artist})).await;
    expect_422(res, "role_not_allowed_for_freelancer").await;

    // Widening a role a freelancer holds to every project is refused too.
    let contractor = h
        .studio
        .role(
            Side::Studio,
            "Contractor",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let res = patch(h, &uri, &w.asha_s, json!({"role_id": contractor})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = patch(
        h,
        &format!("/api/admin/roles/{contractor}"),
        &w.asha_s,
        json!({"project_scope": "all"}),
    )
    .await;
    expect_422(res, "freelancer_requires_assigned_scope").await;
    let scope: String = sqlx::query_scalar("select project_scope from app.roles where id = $1")
        .bind(contractor.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(scope, "assigned");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn role_name_unique_per_side_409(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        new_role("studio", "Colorist", &[Cap::ProjectView]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    // Same name (any case, padded), same side: 409.
    for dup in [
        "Colorist",
        "colorist",
        "  COLORIST ",
        "Lead Artist",
        "admin",
    ] {
        let res = post(
            h,
            "/api/admin/roles",
            &w.asha_s,
            new_role("studio", dup, &[Cap::ProjectView]),
        )
        .await;
        expect(res, StatusCode::CONFLICT, err("name_taken")).await;
    }
    // The other side may reuse it.
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        new_role("client", "Colorist", &[Cap::ProjectView]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    // Renaming into an existing name is a 409; renaming to itself is fine.
    let colorist = role_by_name(h, "Colorist").await;
    let uri = format!("/api/admin/roles/{}", h.roles.lead);
    let res = patch(h, &uri, &w.asha_s, json!({"name": "Artist"})).await;
    expect(res, StatusCode::CONFLICT, err("name_taken")).await;
    let res = patch(h, &uri, &w.asha_s, json!({"name": "Lead Artist"})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let _ = colorist;
    // Invalid names.
    for bad in ["", "   ", &"x".repeat(81), "tab\there"] {
        let res = post(
            h,
            "/api/admin/roles",
            &w.asha_s,
            new_role("studio", bad, &[Cap::ProjectView]),
        )
        .await;
        expect_422(res, "invalid_name").await;
    }
    let res = patch(h, &uri, &w.asha_s, json!({"name": "  "})).await;
    expect_422(res, "invalid_name").await;
    // Boundary: 80 characters is fine.
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        new_role("studio", &"y".repeat(80), &[Cap::ProjectView]),
    )
    .await;
    assert_eq!(res.status(), StatusCode::CREATED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivate_via_patch_ends_sessions_and_audits(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    assert_eq!(h.me(&w.lena_s).await.status(), StatusCode::OK);
    let lena2 = h.session_for(w.lena).await;
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.lena),
        &w.asha_s,
        json!({"status": "deactivated"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["status"], json!("deactivated"));
    for s in [&w.lena_s, &lena2] {
        assert_eq!(h.me(s).await.status(), StatusCode::UNAUTHORIZED);
    }
    assert_eq!(
        count(
            h,
            &format!(
                "select count(*) from app.sessions where user_id = '{}'",
                w.lena
            )
        )
        .await,
        0
    );
    let rows = audit(h, "user.deactivated").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, Some(w.asha.as_uuid()));
    assert_eq!(rows[0].1, Some(w.lena.as_uuid()));
    assert_eq!(rows[0].2["before"]["status"], json!("active"));
    assert_eq!(rows[0].2["after"]["status"], json!("deactivated"));
    // Deactivating again changes and audits nothing.
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.lena),
        &w.asha_s,
        json!({"status": "deactivated"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(audit(h, "user.deactivated").await.len(), 1);
    // A client user can be deactivated too (their access is also ended).
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.riya),
        &w.asha_s,
        json!({"status": "deactivated"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(h.me(&w.riya_s).await.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn users_list_shows_email_or_phone_so_people_can_be_told_apart(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let phone_only = h
        .studio
        .user(NewUser {
            side: Side::Studio,
            display_name: "Pia",
            email: None,
            phone: Some("+919876543210"),
            google_sub: None,
            status: UserStatus::Invited,
        })
        .await
        .unwrap();
    let list = body_json(get(h, "/api/admin/users", &w.asha_s).await).await;
    let find = |id: UserId| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == json!(id))
            .unwrap_or_else(|| panic!("user {id} not listed"))
            .clone()
    };
    let asha = find(w.asha);
    assert_eq!(asha["email"], json!("asha@xperie.nz"));
    assert!(asha.get("phone").is_none(), "absent, not null");
    let pia = find(phone_only);
    assert_eq!(pia["phone"], json!("+919876543210"));
    assert!(pia.get("email").is_none(), "absent, not null");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn users_list_includes_pending_invitation_id_and_last_active(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let (ivy, inv) = h.invited_staff("Ivy", "ivy@xperie.nz", w.asha).await;
    let fay = h
        .studio
        .freelancer(
            "Fay",
            "fay@gmail.com",
            h.roles.freelancer,
            NaiveDate::from_ymd_opt(2026, 12, 31).unwrap(),
        )
        .await
        .unwrap();
    let res = get(h, "/api/admin/users", &w.asha_s).await;
    assert_eq!(res.status(), StatusCode::OK);
    let list = body_json(res).await;
    let find = |id: UserId| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == json!(id))
            .unwrap_or_else(|| panic!("user {id} not listed"))
            .clone()
    };

    let ivy_row = find(ivy);
    assert_eq!(ivy_row["pending_invitation_id"], json!(inv));
    assert_eq!(ivy_row["status"], json!("invited"));
    assert_eq!(ivy_row["side"], json!("studio"));
    assert_eq!(ivy_row["role_name"], json!("Lead Artist"));
    assert!(
        ivy_row.get("last_active_at").is_none(),
        "never signed in: absent, not null"
    );
    assert_eq!(ivy_row["is_freelancer"], json!(false));

    let asha = find(w.asha);
    assert_eq!(asha["role_name"], json!("Admin"));
    assert_eq!(asha["status"], json!("active"));
    assert_eq!(asha["last_active_at"], json!("2026-12-01T09:00:00.000Z"));
    assert!(asha.get("pending_invitation_id").is_none());

    let fay_row = find(fay);
    assert_eq!(fay_row["is_freelancer"], json!(true));
    assert_eq!(fay_row["access_ends_on"], json!("2026-12-31"));

    let riya = find(w.riya);
    assert_eq!(riya["side"], json!("client"));
    assert!(riya.get("role_name").is_none() && riya.get("role_id").is_none());
    assert_eq!(list.as_array().unwrap().len(), 6);
    // The Admin view shows each person's email or phone (ruling: so two people with the same
    // name can be told apart), but never secrets.
    let text = list.to_string();
    for needle in ["google_sub", "token", "hash", "secret"] {
        assert!(
            !text.contains(needle),
            "unexpected {needle} in the user list"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn last_admin_guard_counts_only_active_users(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    // A deactivated Admin and an invited Admin do not count.
    let dee = h
        .studio
        .staff("Dee", "dee@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    h.studio
        .set_user_status(dee, UserStatus::Deactivated)
        .await
        .unwrap();
    let inv_admin = h
        .studio
        .user(NewUser {
            side: Side::Studio,
            display_name: "Ina",
            email: Some("ina@xperie.nz"),
            phone: None,
            google_sub: None,
            status: UserStatus::Invited,
        })
        .await
        .unwrap();
    h.studio
        .membership(inv_admin, h.roles.admin, false, None)
        .await
        .unwrap();
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.asha),
        &w.asha_s,
        json!({"role_id": h.roles.lead}),
    )
    .await;
    expect_422(res, "last_admin").await;
    // Once a second Admin is active, the first may step down.
    h.studio
        .set_user_status(dee, UserStatus::Active)
        .await
        .unwrap();
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.asha),
        &w.asha_s,
        json!({"role_id": h.roles.lead}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    // A user whose role holds only one of the two capabilities is no Admin either.
    let half = h
        .studio
        .role(
            Side::Studio,
            "Half admin",
            Some(ProjectScope::All),
            &[Cap::ProjectView, Cap::UsersManage],
        )
        .await
        .unwrap();
    h.studio
        .set_user_status(inv_admin, UserStatus::Active)
        .await
        .unwrap();
    // Dee is the only full Admin now (Ina is active too: two). Move Ina to Half admin.
    let dee_s = h.session_for(dee).await;
    let res = patch(
        h,
        &format!("/api/admin/users/{inv_admin}"),
        &dee_s,
        json!({"role_id": half}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = patch(
        h,
        &format!("/api/admin/users/{dee}"),
        &dee_s,
        json!({"role_id": h.roles.lead}),
    )
    .await;
    expect_422(res, "last_admin").await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delete_role_cascades_its_capabilities_only_for_custom_roles(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        new_role(
            "studio",
            "Temp role",
            &[Cap::ProjectView, Cap::TaskEdit, Cap::VersionUpload],
        ),
    )
    .await;
    let id = RoleId(
        body_json(res).await["id"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap(),
    );
    assert_eq!(caps_in_db(h, id).await.len(), 3);
    let total_before = count(h, "select count(*) from app.role_capabilities").await;
    let res = delete(h, &format!("/api/admin/roles/{id}"), &w.asha_s).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(caps_in_db(h, id).await.len(), 0);
    assert_eq!(
        count(h, "select count(*) from app.role_capabilities").await,
        total_before - 3
    );
    // Deleting again: the role is gone.
    let res = delete(h, &format!("/api/admin/roles/{id}"), &w.asha_s).await;
    expect(res, StatusCode::NOT_FOUND, not_found_body()).await;
    // A built-in keeps its capabilities.
    let artist = caps_in_db(h, h.roles.artist).await;
    let res = delete(
        h,
        &format!("/api/admin/roles/{}", h.roles.artist),
        &w.asha_s,
    )
    .await;
    expect_422(res, "builtin_role_not_deletable").await;
    assert_eq!(caps_in_db(h, h.roles.artist).await, artist);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cross_studio_role_ids_are_404(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let other = h.db.studio("Other studio").await.unwrap();
    let mut conn = h.db.admin.acquire().await.unwrap();
    let other_roles = db::roles::seed_builtin_roles(&mut conn, other.id)
        .await
        .unwrap();
    drop(conn);
    let their_custom = other
        .role(
            Side::Studio,
            "Theirs",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let their_user = other
        .staff("Olly", "olly@other.example", other_roles.admin)
        .await
        .unwrap();
    let their_caps = caps_in_db(h, their_custom).await;

    for (method, uri, body) in [
        (
            Method::PATCH,
            format!("/api/admin/roles/{their_custom}"),
            Some(json!({"name": "Mine now"})),
        ),
        (
            Method::PATCH,
            format!("/api/admin/roles/{}", other_roles.lead),
            Some(json!({"caps": ["project.view"]})),
        ),
        (
            Method::DELETE,
            format!("/api/admin/roles/{their_custom}"),
            None,
        ),
        (
            Method::PATCH,
            format!("/api/admin/users/{their_user}"),
            Some(json!({"status": "deactivated"})),
        ),
    ] {
        let res = call(h, method.clone(), &uri, Some(&w.asha_s), body).await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{method} {uri}");
        assert_eq!(body_json(res).await, not_found_body());
    }
    // Copying from another studio's role: 404, as for an unknown id.
    let res = post(
        h,
        "/api/admin/roles",
        &w.asha_s,
        json!({"side": "studio", "name": "Snoop", "copy_from": other_roles.admin}),
    )
    .await;
    expect(res, StatusCode::NOT_FOUND, not_found_body()).await;
    // Assigning another studio's role to my user is indistinguishable from an unknown role.
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.lena),
        &w.asha_s,
        json!({"role_id": their_custom}),
    )
    .await;
    let theirs = (res.status(), body_json(res).await);
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.lena),
        &w.asha_s,
        json!({"role_id": RoleId::new()}),
    )
    .await;
    assert_eq!(theirs, (res.status(), body_json(res).await));
    assert_eq!(theirs.0, StatusCode::UNPROCESSABLE_ENTITY);
    // Lists show only this studio, and nothing of the other studio changed.
    let list = body_json(get(h, "/api/admin/roles", &w.asha_s).await).await;
    assert!(
        list.as_array()
            .unwrap()
            .iter()
            .all(|r| r["id"] != json!(their_custom) && r["name"] != json!("Theirs"))
    );
    let users = body_json(get(h, "/api/admin/users", &w.asha_s).await).await;
    assert!(users.to_string().find("Olly").is_none());
    assert_eq!(caps_in_db(h, their_custom).await, their_caps);
    assert_eq!(
        count(
            h,
            "select count(*) from app.roles where name in ('Mine now','Snoop')"
        )
        .await,
        0
    );
    let other_status: String = sqlx::query_scalar("select status from app.users where id = $1")
        .bind(their_user.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(other_status, "active");
}

// ---------------------------------------------------------------------------------------------
// User changes
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn user_role_change_audited_side_checked_and_applies_next_request(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let uri = format!("/api/admin/users/{}", w.lena);
    // Lena (Lead) can see all projects.
    let p1 = format!("/api/projects/{}", w.p1);
    assert_eq!(get(h, &p1, &w.lena_s).await.status(), StatusCode::OK);
    // Wrong side: a client role for a studio user; any role for a client user.
    let res = patch(h, &uri, &w.asha_s, json!({"role_id": h.roles.client_lead})).await;
    expect_422(res, "side_mismatch").await;
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.riya),
        &w.asha_s,
        json!({"role_id": h.roles.client_reviewer}),
    )
    .await;
    expect_422(res, "side_mismatch").await;
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.riya),
        &w.asha_s,
        json!({"role_id": h.roles.lead}),
    )
    .await;
    expect_422(res, "side_mismatch").await;
    assert_eq!(audit(h, "user.role_changed").await.len(), 0);
    // Lead -> Artist: her sessions end (review S-12); signed in again, she is no longer on P1.
    let res = patch(h, &uri, &w.asha_s, json!({"role_id": h.roles.artist})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    assert_eq!(body["role_name"], json!("Artist"));
    assert_eq!(
        get(h, &p1, &w.lena_s).await.status(),
        StatusCode::UNAUTHORIZED
    );
    let lena_again = h.session_for(w.lena).await;
    assert_eq!(
        get(h, &p1, &lena_again).await.status(),
        StatusCode::NOT_FOUND
    );
    // Same role again: no change, no audit.
    let res = patch(h, &uri, &w.asha_s, json!({"role_id": h.roles.artist})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let rows = audit(h, "user.role_changed").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, Some(w.asha.as_uuid()));
    assert_eq!(rows[0].1, Some(w.lena.as_uuid()));
    assert_eq!(rows[0].2["before"]["role_name"], json!("Lead Artist"));
    assert_eq!(rows[0].2["after"]["role_name"], json!("Artist"));
    assert_eq!(
        keys(&rows[0].2["before"]["caps"]),
        caps_in_db(h, h.roles.lead).await
    );
    assert_eq!(
        keys(&rows[0].2["after"]["caps"]),
        caps_in_db(h, h.roles.artist).await
    );
    // Empty and unknown-field bodies are rejected; unknown user is the uniform 404.
    let res = patch(h, &uri, &w.asha_s, json!({})).await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = patch(
        h,
        &uri,
        &w.asha_s,
        json!({"is_freelancer": true, "status": "active"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    let res = patch(
        h,
        &format!("/api/admin/users/{}", UserId::new()),
        &w.asha_s,
        json!({"status": "deactivated"}),
    )
    .await;
    expect(res, StatusCode::NOT_FOUND, not_found_body()).await;
    let res = patch(
        h,
        "/api/admin/users/not-a-uuid",
        &w.asha_s,
        json!({"status": "active"}),
    )
    .await;
    expect(res, StatusCode::NOT_FOUND, not_found_body()).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn access_end_change_audited_and_validated(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let fay = h
        .studio
        .freelancer(
            "Fay",
            "fay@gmail.com",
            h.roles.freelancer,
            NaiveDate::from_ymd_opt(2026, 12, 10).unwrap(),
        )
        .await
        .unwrap();
    let uri = format!("/api/admin/users/{fay}");
    let res = patch(h, &uri, &w.asha_s, json!({"access_ends_on": "2026-12-31"})).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["access_ends_on"], json!("2026-12-31"));
    let rows = audit(h, "user.access_end_changed").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].2["before"]["access_ends_on"], json!("2026-12-10"));
    assert_eq!(rows[0].2["after"]["access_ends_on"], json!("2026-12-31"));
    // Today (IST) is allowed; yesterday is not; staff and client users have no end date.
    let res = patch(h, &uri, &w.asha_s, json!({"access_ends_on": "2026-12-01"})).await;
    assert_eq!(res.status(), StatusCode::OK);
    let res = patch(h, &uri, &w.asha_s, json!({"access_ends_on": "2026-11-30"})).await;
    expect_422(res, "access_end_invalid").await;
    for user in [w.lena, w.riya] {
        let res = patch(
            h,
            &format!("/api/admin/users/{user}"),
            &w.asha_s,
            json!({"access_ends_on": "2026-12-31"}),
        )
        .await;
        expect_422(res, "access_end_invalid").await;
    }
    assert_eq!(audit(h, "user.access_end_changed").await.len(), 2);
}

// ---------------------------------------------------------------------------------------------
// Concurrency: the last-admin rule must hold when two changes race
// ---------------------------------------------------------------------------------------------

async fn admin_count(h: &Harness) -> i64 {
    count(
        h,
        "select count(*) from app.users u join app.studio_memberships m on m.user_id = u.id \
         where u.status = 'active' and m.role_id = (select id from app.roles where builtin_key = 'admin')",
    )
    .await
}

fn downgrade(
    h: &Harness,
    session: &str,
    target: UserId,
) -> tokio::task::JoinHandle<Response<Body>> {
    let app = h.app.clone();
    let session = session.to_string();
    let lead = h.roles.lead;
    tokio::spawn(async move {
        let req = Request::patch(format!("/api/admin/users/{target}"))
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::COOKIE, format!("xp_session={session}"))
            .body(Body::from(json!({"role_id": lead}).to_string()))
            .unwrap();
        app.oneshot(req).await.unwrap()
    })
}

/// Free-running race: whichever way the two requests interleave, never both succeed and one
/// Admin always remains. (A loser authenticated after the winner committed is simply 404.)
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn racing_downgrades_never_leave_zero_admins(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let bela = h
        .studio
        .staff("Bela", "bela@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    let bela_s = h.session_for(bela).await;
    for round in 0..6 {
        for u in [w.asha, bela] {
            sqlx::query("update app.studio_memberships set role_id = $2 where user_id = $1")
                .bind(u.as_uuid())
                .bind(h.roles.admin.as_uuid())
                .execute(&h.db.admin)
                .await
                .unwrap();
        }
        let (a, b) = tokio::join!(downgrade(h, &w.asha_s, bela), downgrade(h, &bela_s, w.asha));
        let (a, b) = (a.unwrap(), b.unwrap());
        assert!(
            !(a.status() == StatusCode::OK && b.status() == StatusCode::OK),
            "round {round}: both downgrades succeeded"
        );
        assert_eq!(admin_count(h).await, 1, "round {round}: one Admin remains");
    }
}

/// Deterministic race: hold the studio's admin-set lock in another transaction, let both
/// requests authenticate and queue behind it, then release. They run one after the other, so
/// exactly one succeeds and the other is `last_admin`; without the lock both would see the
/// other Admin still in place and both would commit.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn queued_downgrades_of_the_last_two_admins_are_serialised(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let bela = h
        .studio
        .staff("Bela", "bela@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    let bela_s = h.session_for(bela).await;

    let mut holder = h.db.app.begin().await.unwrap();
    db::tx::set_local_user(&mut holder, w.asha).await.unwrap();
    db::roles::lock_admin_set(&mut holder).await.unwrap();

    let mut a = downgrade(h, &w.asha_s, bela);
    let mut b = downgrade(h, &bela_s, w.asha);
    assert!(
        tokio::time::timeout(Duration::from_millis(600), &mut a)
            .await
            .is_err(),
        "the first change must wait while the lock is held"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut b)
            .await
            .is_err(),
        "the second change must wait too"
    );
    holder.commit().await.unwrap();

    let a = tokio::time::timeout(Duration::from_secs(20), a)
        .await
        .expect("released")
        .unwrap();
    let b = tokio::time::timeout(Duration::from_secs(20), b)
        .await
        .expect("released")
        .unwrap();
    let mut statuses = vec![a.status(), b.status()];
    statuses.sort();
    // The second actor lost `users.manage` to the first change while waiting: the database no
    // longer lets them write (FX1, DATA-2), which is the uniform 404.
    assert_eq!(statuses, vec![StatusCode::OK, StatusCode::NOT_FOUND]);
    let loser = if a.status() == StatusCode::OK { b } else { a };
    assert_eq!(body_json(loser).await, not_found_body());
    assert_eq!(admin_count(h).await, 1);
}

/// An Admin who deactivates themselves (another Admin remains) is audited, their sessions end,
/// and the response is still built: after the status change they can no longer see the studio.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_can_deactivate_themselves_when_another_admin_remains(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let bela = h
        .studio
        .staff("Bela", "bela@xperie.nz", h.roles.admin)
        .await
        .unwrap();
    let res = patch(
        h,
        &format!("/api/admin/users/{}", w.asha),
        &w.asha_s,
        json!({"status": "deactivated"}),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(body_json(res).await["status"], json!("deactivated"));
    assert_eq!(h.me(&w.asha_s).await.status(), StatusCode::UNAUTHORIZED);
    let rows = audit(h, "user.deactivated").await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, Some(w.asha.as_uuid()));
    assert_eq!(rows[0].1, Some(w.asha.as_uuid()));
    // Bela is now the last Admin.
    let bela_s = h.session_for(bela).await;
    let res = patch(
        h,
        &format!("/api/admin/users/{bela}"),
        &bela_s,
        json!({"status": "deactivated"}),
    )
    .await;
    expect_422(res, "last_admin").await;
}

/// Final review: a role counts people, not their project memberships.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_role_counts_each_person_once(pool: PgPool) {
    let w = world(pool).await;
    let h = &w.h;
    let people = async || -> i64 {
        let res = h
            .call(Method::GET, "/api/admin/roles", Some(&w.asha_s), None)
            .await;
        let body = body_json(res).await;
        let list = body.as_array().unwrap_or_else(|| panic!("{body}"));
        list.iter()
            .find(|r| r["id"] == json!(h.roles.client_lead))
            .unwrap()["member_count"]
            .as_i64()
            .unwrap()
    };
    let before = people().await;
    assert!(before > 0);
    let riya: Uuid =
        sqlx::query_scalar("select id from app.users where email = 'riya@kestrel.com'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    let kestrel: Uuid = sqlx::query_scalar("select client_company_id from app.projects limit 1")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    let second = h
        .studio
        .project(kestrel.into(), "P9", "Second film")
        .await
        .unwrap();
    h.studio
        .member(
            second,
            riya.into(),
            Some(h.roles.client_lead),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    assert_eq!(people().await, before);
}
