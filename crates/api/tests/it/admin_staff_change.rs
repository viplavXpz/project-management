//! Part A of the one-company plan: an Admin makes a freelancer a staff member, and a staff
//! member a freelancer.

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::{NewUser, UserStatus};
use domain::ids::UserId;
use domain::principal::Side;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

async fn post(h: &Harness, by: UserId, uri: &str, body: Value) -> (StatusCode, Value) {
    let s = h.session_for(by).await;
    let res = h.call(Method::POST, uri, Some(&s), Some(body)).await;
    (res.status(), body_json(res).await)
}

fn far() -> NaiveDate {
    NaiveDate::from_ymd_opt(2099, 1, 1).unwrap()
}

async fn pending_for(h: &Harness, email: &str) -> Vec<db::users::PendingInvitation> {
    db::users::find_pending_invitations(
        &h.db.admin,
        h.studio.id,
        email,
        domain::clock::Clock::now(&*h.clock),
    )
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_made_staff_can_link_google_and_code_sign_in_stops(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let f = h
        .studio
        .freelancer("Fiona Free", "f@studio.test", h.roles.freelancer, far())
        .await
        .unwrap();
    let f_session = h.session_for(f).await;
    let artist = builtin_artist(&h).await;
    let (st, v) = post(
        &h,
        admin,
        &format!("/api/admin/users/{f}/make-staff"),
        json!({ "role_id": artist }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["is_freelancer"], false);
    assert_eq!(v["access_ends_on"], Value::Null);
    assert_eq!(v["role_name"], "Artist");
    // The staff sign-in rule: a pending studio invitation for exactly this email.
    let pending = pending_for(&h, "f@studio.test").await;
    assert_eq!(
        pending
            .iter()
            .filter(|i| i.side == Side::Studio && i.user_id == f)
            .count(),
        1
    );
    // A code sign-in answers as for an unknown address (no account told apart).
    let ask = async |who: &str| {
        h.call(
            Method::POST,
            "/api/auth/code/request",
            None,
            Some(json!({ "identifier": who, "channel": "email" })),
        )
        .await
        .status()
    };
    assert_eq!(ask("f@studio.test").await, ask("nobody@studio.test").await);
    // Their old sessions are gone.
    assert_eq!(h.me(&f_session).await.status(), StatusCode::UNAUTHORIZED);
    // Audited.
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'user.made_staff'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_with_no_email_is_refused(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let f = h
        .studio
        .user(NewUser {
            side: Side::Studio,
            display_name: "Wasim WhatsApp",
            email: None,
            phone: Some("+919800000999"),
            google_sub: None,
            status: UserStatus::Active,
        })
        .await
        .unwrap();
    h.studio
        .membership(f, h.roles.freelancer, true, Some(far()))
        .await
        .unwrap();
    let artist = builtin_artist(&h).await;
    let (st, v) = post(
        &h,
        admin,
        &format!("/api/admin/users/{f}/make-staff"),
        json!({ "role_id": artist }),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "email_required");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn made_staff_then_google_with_another_email_is_refused_and_the_invitation_stays(
    pool: PgPool,
) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let f = h
        .studio
        .freelancer("Fiona Free", "f@studio.test", h.roles.freelancer, far())
        .await
        .unwrap();
    let artist = builtin_artist(&h).await;
    let (st, _) = post(
        &h,
        admin,
        &format!("/api/admin/users/{f}/make-staff"),
        json!({ "role_id": artist }),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    // The lookup google.rs uses finds no invitation for another address; this one stays.
    assert_eq!(pending_for(&h, "other@x.test").await.len(), 0);
    assert_eq!(pending_for(&h, "f@studio.test").await.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn staff_made_freelancer_loses_google_and_gets_an_end_date(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let artist_role = builtin_artist(&h).await;
    let a = h
        .studio
        .staff("Arjun Artist", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let uri = format!("/api/admin/users/{a}/make-freelancer");
    // No date: refused.
    let (st, v) = post(&h, admin, &uri, json!({ "role_id": h.roles.freelancer })).await;
    assert_eq!(
        (st, v["error"].clone()),
        (StatusCode::UNPROCESSABLE_ENTITY, json!("end_date_required"))
    );
    // A role that reaches every project: refused.
    let (st, v) = post(
        &h,
        admin,
        &uri,
        json!({ "role_id": h.roles.lead, "access_ends_on": far() }),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "freelancer_requires_assigned_scope");
    let (st, v) = post(
        &h,
        admin,
        &uri,
        json!({ "role_id": h.roles.freelancer, "access_ends_on": far() }),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["is_freelancer"], true);
    assert_eq!(v["access_ends_on"], json!(far()));
    let jobs: i64 =
        sqlx::query_scalar("select count(*) from app.sales_jobs where kind = 'google.forget'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert!(jobs >= 1, "the Google forget job is queued");
    // Again: already a freelancer.
    let (st, v) = post(
        &h,
        admin,
        &uri,
        json!({ "role_id": h.roles.freelancer, "access_ends_on": far() }),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "already_a_freelancer");
    // The Admin themself: own_role.
    let (st, v) = post(
        &h,
        admin,
        &format!("/api/admin/users/{admin}/make-freelancer"),
        json!({ "role_id": h.roles.freelancer, "access_ends_on": far() }),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "own_role");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_with_an_open_lead_must_move_it_first(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let rep = h
        .studio
        .sales_staff("Ravi Rep", "ravi@xperie.nz", h.roles.sales_rep)
        .await
        .unwrap();
    let mut c = h.db.admin.acquire().await.unwrap();
    db::sales::testing::person_alone(&mut c, h.studio.id, Some(rep), "Open Lead", "UNKNOWN", None)
        .await
        .unwrap();
    drop(c);
    let (st, v) = post(
        &h,
        admin,
        &format!("/api/admin/users/{rep}/make-freelancer"),
        json!({ "role_id": h.roles.freelancer, "access_ends_on": far() }),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    assert_eq!(v["error"], "move_leads_first");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn someone_who_is_not_a_freelancer_is_refused(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let artist_role = builtin_artist(&h).await;
    let a = h
        .studio
        .staff("Arjun Artist", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let (st, v) = post(
        &h,
        admin,
        &format!("/api/admin/users/{a}/make-staff"),
        json!({ "role_id": artist_role }),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(v["error"], "not_a_freelancer");
}
