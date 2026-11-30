//! Nobody can hand out more than they hold (review C-1, C-3): a narrow admin role cannot make
//! itself or anyone else Admin, edit a role beyond its own, or preview someone stronger.

use crate::common::*;
use axum::http::{Method, StatusCode};
use domain::capability::Cap;
use domain::principal::{ProjectScope, Side};
use serde_json::json;
use sqlx::PgPool;

/// A staff member whose role holds only `users.manage` (plus whatever `extra` adds).
async fn hr(h: &Harness, extra: &[Cap]) -> (domain::ids::UserId, String) {
    let mut caps = vec![Cap::UsersManage];
    caps.extend_from_slice(extra);
    let role = h
        .studio
        .role(Side::Studio, "HR", Some(ProjectScope::Assigned), &caps)
        .await
        .unwrap();
    let user = h
        .studio
        .staff("Hana", "hana@xperie.nz", role)
        .await
        .unwrap();
    let token = h.session_for(user).await;
    (user, token)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_narrow_role_cannot_make_itself_admin(pool: PgPool) {
    let h = harness(pool).await;
    let (me, token) = hr(&h, &[]).await;
    let res = h
        .call(
            Method::PATCH,
            &format!("/api/admin/users/{me}"),
            Some(&token),
            Some(json!({"role_id": h.roles.admin})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "role_exceeds_actor");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_narrow_role_cannot_give_someone_else_a_stronger_role(pool: PgPool) {
    let h = harness(pool).await;
    let (_, token) = hr(&h, &[]).await;
    let artist = h
        .studio
        .staff("Ravi", "ravi@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let res = h
        .call(
            Method::PATCH,
            &format!("/api/admin/users/{artist}"),
            Some(&token),
            Some(json!({"role_id": h.roles.admin})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "role_exceeds_actor");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_narrow_role_cannot_deactivate_someone_stronger(pool: PgPool) {
    let h = harness(pool).await;
    let (_, token) = hr(&h, &[]).await;
    let admin = h.admin_user().await;
    let res = h
        .call(
            Method::PATCH,
            &format!("/api/admin/users/{admin}"),
            Some(&token),
            Some(json!({"status": "deactivated"})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "role_exceeds_actor");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_narrow_role_cannot_invite_staff_as_admin(pool: PgPool) {
    let h = harness(pool).await;
    let (_, token) = hr(&h, &[]).await;
    let res = h
        .call(
            Method::POST,
            "/api/admin/invitations/studio",
            Some(&token),
            Some(json!({
                "display_name": "New Hire",
                "email": "newhire@xperie.nz",
                "role_id": h.roles.admin,
                "is_freelancer": false
            })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "role_exceeds_actor");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_role_manager_cannot_add_capabilities_it_lacks(pool: PgPool) {
    let h = harness(pool).await;
    let role = h
        .studio
        .role(
            Side::Studio,
            "Role keeper",
            Some(ProjectScope::Assigned),
            &[Cap::RolesManage],
        )
        .await
        .unwrap();
    let user = h.studio.staff("Kai", "kai@xperie.nz", role).await.unwrap();
    let token = h.session_for(user).await;
    // Its own role.
    let res = h
        .call(
            Method::PATCH,
            &format!("/api/admin/roles/{role}"),
            Some(&token),
            Some(json!({"caps": ["roles.manage", "users.manage"]})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "role_exceeds_actor");
    // A new studio role.
    let res = h
        .call(
            Method::POST,
            "/api/admin/roles",
            Some(&token),
            Some(
                json!({"side": "studio", "name": "Sneaky", "project_scope": "assigned",
                        "caps": ["users.manage"]}),
            ),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "role_exceeds_actor");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_full_admin_still_assigns_any_role(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let token = h.session_for(admin).await;
    let artist = h
        .studio
        .staff("Ravi", "ravi@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let res = h
        .call(
            Method::PATCH,
            &format!("/api/admin/users/{artist}"),
            Some(&token),
            Some(json!({"role_id": h.roles.lead})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_of_someone_stronger_is_refused(pool: PgPool) {
    let h = harness(pool).await;
    let role = h
        .studio
        .role(
            Side::Studio,
            "Previewer",
            Some(ProjectScope::All),
            &[Cap::PreviewAsUse, Cap::ProjectView],
        )
        .await
        .unwrap();
    let pat = h.studio.staff("Pat", "pat@xperie.nz", role).await.unwrap();
    let token = h.session_for(pat).await;
    let admin = h.admin_user().await;
    let res = h
        .call(
            Method::POST,
            &format!("/api/admin/preview/{admin}"),
            Some(&token),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "preview_target_stronger");
}
