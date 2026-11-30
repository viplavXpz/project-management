//! Delivery records (review O-13) and the runtime pool's server-side timeouts (review O-16).

use chrono::{Duration, Utc};
use db::deliveries::{self, Purpose, Status};
use db::testing::{NewInvitation, NewUser, TestDb, UserStatus};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_failed_last_delivery_is_reported_to_those_who_see_the_invitation(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let admin_role = s
        .role(
            Side::Studio,
            "Admin",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    let artist_role = s
        .role(
            Side::Studio,
            "Artist",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let admin = s.staff("Asha", "asha@xperie.nz", admin_role).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let client = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let invite = |name: &'static str, email: &'static str| {
        let s = &s;
        async move {
            let user = s
                .user(NewUser {
                    side: Side::Studio,
                    display_name: name,
                    email: Some(email),
                    phone: None,
                    google_sub: None,
                    status: UserStatus::Invited,
                })
                .await
                .unwrap();
            s.invitation(NewInvitation {
                side: Side::Studio,
                identifier: email,
                user_id: user,
                role_id: artist_role,
                project_id: None,
                invited_by: admin,
                expires_at: Utc::now() + Duration::days(7),
            })
            .await
            .unwrap()
        }
    };
    let failed = invite("Nia", "nia@xperie.nz").await;
    let retried = invite("Om", "om@xperie.nz").await;
    let never = invite("Pia", "pia@xperie.nz").await;

    // Written by the runtime role without any user context (as the background sender does).
    let d1 = deliveries::start(&db.app, Purpose::Invitation(failed), "email")
        .await
        .unwrap();
    deliveries::attempt(
        &db.app,
        d1,
        Status::Queued,
        Some("ses error Throttling"),
        None,
    )
    .await
    .unwrap();
    deliveries::attempt(
        &db.app,
        d1,
        Status::Failed,
        Some("ses error Throttling"),
        None,
    )
    .await
    .unwrap();
    // An earlier failure followed by a successful resend: not failed any more.
    let d2 = deliveries::start(&db.app, Purpose::Invitation(retried), "whatsapp")
        .await
        .unwrap();
    deliveries::attempt(
        &db.app,
        d2,
        Status::Failed,
        Some("meta error 131026/0"),
        None,
    )
    .await
    .unwrap();
    let d3 = deliveries::start(&db.app, Purpose::Invitation(retried), "whatsapp")
        .await
        .unwrap();
    deliveries::attempt(&db.app, d3, Status::Sent, None, Some("wamid.1"))
        .await
        .unwrap();
    // Sign-in code deliveries have no invitation and are never readable by xp_app.
    let otp = deliveries::start(&db.app, Purpose::SignInCode(s.id), "email")
        .await
        .unwrap();
    deliveries::attempt(&db.app, otp, Status::Failed, Some("x"), None)
        .await
        .unwrap();

    let (attempts, status, code): (i32, String, Option<String>) = sqlx::query_as(
        "select attempts, status, error_code from app.message_deliveries where id = $1",
    )
    .bind(d1)
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!((attempts, status.as_str()), (2, "failed"));
    assert_eq!(code.as_deref(), Some("ses error Throttling"));

    let ids = [failed, retried, never];
    let seen = with_user(&db.app, admin, async |c| {
        deliveries::failed_invitations(c, &ids).await
    })
    .await
    .unwrap();
    assert_eq!(seen.into_iter().collect::<Vec<_>>(), vec![failed]);

    // Someone who cannot see studio invitations (a client) sees no deliveries either.
    let rows: i64 = with_user(&db.app, client, async |c| {
        sqlx::query_scalar("select count(*) from app.message_deliveries")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(rows, 0);
    let admin_rows: i64 = with_user(&db.app, admin, async |c| {
        sqlx::query_scalar("select count(*) from app.message_deliveries")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(admin_rows, 3, "the sign-in code row stays hidden");
    // And xp_app cannot write the table directly.
    let direct = sqlx::query("update app.message_deliveries set status = 'sent'")
        .execute(&db.app)
        .await;
    assert!(direct.is_err());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_final_delivery_never_changes_and_a_signed_in_caller_stays_in_their_studio(pool: PgPool) {
    // Review O3-11 and B3-7.
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let other = db.studio("Other").await.unwrap();
    let role = s
        .role(
            Side::Studio,
            "Admin",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    let admin = s.staff("Asha", "asha@xperie.nz", role).await.unwrap();

    let sent = deliveries::start(&db.app, Purpose::SignInCode(s.id), "email")
        .await
        .unwrap();
    deliveries::attempt(&db.app, sent, Status::Sent, None, Some("ses-1"))
        .await
        .unwrap();
    deliveries::attempt(&db.app, sent, Status::Failed, Some("late"), None)
        .await
        .unwrap();
    let row: (String, i32, Option<String>) = sqlx::query_as(
        "select status, attempts, error_code from app.message_deliveries where id = $1",
    )
    .bind(sent)
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(row, ("sent".to_string(), 1, None));

    // Under a user context, another studio's delivery can be neither started nor updated.
    let elsewhere = deliveries::start(&db.app, Purpose::SignInCode(other.id), "email")
        .await
        .unwrap();
    let refused = with_user(&db.app, admin, async |c| {
        deliveries::start(c, Purpose::SignInCode(other.id), "email").await
    })
    .await;
    assert!(refused.is_err());
    with_user(&db.app, admin, async |c| {
        deliveries::attempt(c, elsewhere, Status::Failed, Some("x"), None).await
    })
    .await
    .unwrap();
    let status: String =
        sqlx::query_scalar("select status from app.message_deliveries where id = $1")
            .bind(elsewhere)
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(status, "queued");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn runtime_pool_sets_statement_and_idle_transaction_timeouts(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let opts = (*db.app.connect_options()).clone();
    let runtime = db::pool::app_pool_options(1)
        .connect_with(opts)
        .await
        .unwrap();
    let (statement, idle): (String, String) = sqlx::query_as(
        "select current_setting('statement_timeout'), \
                current_setting('idle_in_transaction_session_timeout')",
    )
    .fetch_one(&runtime)
    .await
    .unwrap();
    assert_eq!(statement, "20s");
    assert_eq!(idle, "30s");
    // A runaway statement is cancelled by the server (SQLSTATE 57014).
    sqlx::query("set statement_timeout = '50ms'")
        .execute(&runtime)
        .await
        .unwrap();
    let err = sqlx::query("select pg_sleep(2)")
        .execute(&runtime)
        .await
        .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|d| d.code()).as_deref(),
        Some("57014")
    );
}
