//! Access lifecycle (Task 7): freelancer access ends at IST midnight; deactivation signs a user
//! out everywhere. Runs under a real `xp_app` login with a `FixedClock`.

mod common;

use axum::http::StatusCode;
use chrono::{NaiveDate, TimeZone, Utc};
use common::*;
use db::tx::with_user;
use domain::clock::Clock;
use sqlx::PgPool;

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn freelancer_access_ends_at_ist_midnight(pool: PgPool) {
    let h = harness(pool).await;
    let day = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
    let fran = h
        .studio
        .freelancer("Fran", "fran@example.com", h.roles.freelancer, day)
        .await
        .unwrap();
    h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 15, 9, 0, 0).unwrap());
    let session = h.session_for(fran).await;

    // The last second of 2026-12-15 in IST is 18:29:59 UTC.
    h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 15, 18, 29, 59).unwrap());
    assert_eq!(h.me(&session).await.status(), StatusCode::OK);

    // IST midnight (18:30:00 UTC) ends access.
    h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 15, 18, 30, 0).unwrap());
    assert_eq!(h.me(&session).await.status(), StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivated_user_signed_out_everywhere(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let bystander = h
        .studio
        .staff("Bo", "bo@xperie.nz", h.roles.lead)
        .await
        .unwrap();

    let (a, b) = (h.session_for(lead).await, h.session_for(lead).await);
    let other = h.session_for(bystander).await;
    for s in [&a, &b, &other] {
        assert_eq!(h.me(s).await.status(), StatusCode::OK);
    }

    let now = h.clock.now();
    let changed = with_user(&h.db.app, admin, async |c| {
        db::users::deactivate(c, lead, now).await
    })
    .await
    .unwrap();
    assert!(changed);

    // Every session of the user is gone (not merely rejected).
    let left: i64 = sqlx::query_scalar("select count(*) from app.sessions where user_id = $1")
        .bind(lead.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(left, 0);
    for s in [&a, &b] {
        assert_eq!(h.me(s).await.status(), StatusCode::UNAUTHORIZED);
    }
    // Other users are untouched.
    assert_eq!(h.me(&other).await.status(), StatusCode::OK);

    let (status, at): (String, Option<chrono::DateTime<Utc>>) =
        sqlx::query_as("select status, deactivated_at from app.users where id = $1")
            .bind(lead.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(status, "deactivated");
    assert_eq!(at, Some(now));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivate_writes_audit_event_and_is_idempotent(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let now = h.clock.now();
    for expected in [true, false] {
        let changed = with_user(&h.db.app, admin, async |c| {
            db::users::deactivate(c, lead, now).await
        })
        .await
        .unwrap();
        assert_eq!(changed, expected, "second call changes nothing");
    }
    let rows: Vec<(String, Option<uuid::Uuid>, Option<uuid::Uuid>, String)> = sqlx::query_as(
        "select action, actor_user_id, target_id, target_type from app.audit_events \
         where action = 'user.deactivated'",
    )
    .fetch_all(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![(
            "user.deactivated".to_string(),
            Some(admin.as_uuid()),
            Some(lead.as_uuid()),
            "user".to_string()
        )],
        "exactly one audit event, by the acting admin"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivate_also_ends_previews_of_the_user(pool: PgPool) {
    let h = harness(pool).await;
    let admin = h.admin_user().await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    // A preview session: the admin previewing `lead`.
    let token = auth::session::SessionToken::generate().unwrap();
    let now = h.clock.now();
    db::sessions::create(
        &h.db.app,
        db::sessions::NewSession {
            studio_id: h.studio.id,
            user_id: admin,
            token_hash: &token.hash(),
            now,
            expires_at: now + auth::session::session_ttl(),
            user_agent: None,
            preview_target: Some(lead),
        },
    )
    .await
    .unwrap();
    with_user(&h.db.app, admin, async |c| {
        db::users::deactivate(c, lead, now).await
    })
    .await
    .unwrap();
    assert_eq!(
        h.me(&token.encode()).await.status(),
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivate_without_a_user_context_changes_nothing(pool: PgPool) {
    let h = harness(pool).await;
    let lead = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let session = h.session_for(lead).await;
    let now = h.clock.now();
    // A connection with no RLS context sees no users: nothing is deactivated, no session deleted.
    let mut conn = h.db.app.acquire().await.unwrap();
    let changed = db::users::deactivate(&mut conn, lead, now).await.unwrap();
    assert!(!changed);
    drop(conn);
    assert_eq!(h.me(&session).await.status(), StatusCode::OK);
}
