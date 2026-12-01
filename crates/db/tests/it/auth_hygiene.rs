//! Plan 8 H6: the purge of old sign-in rows (as the worker role) and the daily ceiling on wrong
//! codes (`app.auth_verify_otp` with a cap, `db::auth_hygiene::failures_today`).

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::auth_hygiene::{
    FAILED_GUESSES_PER_DAY, PurgeCounts, failure_window, failures_today, purge,
};
use db::otp::{FailureCap, VerifyOutcome, verify};
use db::roles::seed_builtin_roles;
use db::testing::{StudioFixture, TestDb};
use sqlx::PgPool;
use uuid::Uuid;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 6, 0, 0).single().unwrap()
}

async fn setup(pool: PgPool) -> (TestDb, StudioFixture) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    seed_builtin_roles(&mut conn, s.id).await.unwrap();
    (db, s)
}

async fn challenge(
    db: &TestDb,
    s: &StudioFixture,
    identifier: &str,
    expires: DateTime<Utc>,
) -> Uuid {
    sqlx::query_scalar("select app.auth_create_otp_challenge($1, $2, 'email', $3, $4, $5)")
        .bind(s.id.as_uuid())
        .bind(identifier)
        .bind(vec![1u8; 32])
        .bind(vec![2u8; 32])
        .bind(expires)
        .fetch_one(&db.app)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn purge_respects_retention(pool: PgPool) {
    let (db, s) = setup(pool).await;
    let now = t0();
    let studio = s.id.as_uuid();
    // Challenges: expired 25 h ago (gone), 23 h ago (kept), live (kept).
    for exp in [
        now - Duration::hours(25),
        now - Duration::hours(23),
        now + Duration::minutes(5),
    ] {
        challenge(&db, &s, "riya@kestrel.com", exp).await;
    }
    // Send log: 49 h (gone), 47 h (kept).
    for ago in [49, 47] {
        sqlx::query(
            "insert into app.otp_send_log (studio_id, identifier, ip, sent_at) \
             values ($1, 'riya@kestrel.com', '203.0.113.9', $2)",
        )
        .bind(studio)
        .bind(now - Duration::hours(ago))
        .execute(&db.admin)
        .await
        .unwrap();
    }
    // Sessions: expired 31 days ago (gone), 29 days ago (kept), live (kept).
    let company = s.client_company("Kestrel").await.unwrap();
    let user = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    for exp in [
        now - Duration::days(31),
        now - Duration::days(29),
        now + Duration::days(1),
    ] {
        sqlx::query(
            "insert into app.sessions (studio_id, user_id, token_hash, expires_at, last_seen_at) \
             values ($1, $2, $3, $4, $4)",
        )
        .bind(studio)
        .bind(user.as_uuid())
        .bind(Uuid::now_v7().as_bytes().repeat(2))
        .bind(exp)
        .execute(&db.admin)
        .await
        .unwrap();
    }
    // Invitation throttle: 8 days (gone), 6 days (kept).
    for ago in [8, 6] {
        sqlx::query(
            "insert into app.invite_throttle_log (studio_id, kind, subject, at) \
             values ($1, 'delivery', 'riya@kestrel.com', $2)",
        )
        .bind(studio)
        .bind(now - Duration::days(ago))
        .execute(&db.admin)
        .await
        .unwrap();
    }

    // The app role cannot purge; the worker can.
    let refused = sqlx::query("select app.auth_purge($1)")
        .bind(now)
        .execute(&db.app)
        .await;
    assert!(refused.is_err(), "xp_app must not run the purge");
    let worker = db.worker_pool().await.unwrap();
    let counts = purge(&worker, now).await.unwrap();
    assert_eq!(
        counts,
        PurgeCounts {
            challenges: 1,
            send_log: 1,
            sessions: 1,
            invite_log: 1
        }
    );
    let left: (i64, i64, i64, i64) = sqlx::query_as(
        "select (select count(*) from app.otp_challenges), (select count(*) from app.otp_send_log), \
                (select count(*) from app.sessions), (select count(*) from app.invite_throttle_log)",
    )
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(left, (2, 1, 2, 1));
    // Idempotent.
    assert_eq!(purge(&worker, now).await.unwrap().total(), 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn failures_today_counts_across_codes(pool: PgPool) {
    let (db, s) = setup(pool).await;
    let now = t0();
    let cap = FailureCap {
        max: FAILED_GUESSES_PER_DAY,
        window: failure_window(),
    };
    let wrong = vec![9u8; 32];
    let bind = vec![2u8; 32];
    let attempt = async |id: Uuid, code: &[u8], at: DateTime<Utc>| {
        verify(&db.app, id, code, &bind, at, 5, cap).await.unwrap()
    };

    // An old challenge (outside the window) with 4 wrong codes does not count.
    let old = challenge(&db, &s, "riya@kestrel.com", now - Duration::hours(30)).await;
    sqlx::query("update app.otp_challenges set attempts = 4, failed_attempts = 4 where id = $1")
        .bind(old)
        .execute(&db.admin)
        .await
        .unwrap();

    // Four fresh codes, five wrong guesses each (burned) = 20 failures.
    for i in 0..4 {
        let id = challenge(&db, &s, "riya@kestrel.com", now + Duration::minutes(10)).await;
        for _ in 0..5 {
            assert_eq!(
                attempt(id, &wrong, now + Duration::minutes(i)).await,
                VerifyOutcome::Failed
            );
        }
    }
    let mut conn = db.admin.acquire().await.unwrap();
    assert_eq!(
        failures_today(&mut conn, s.id, "riya@kestrel.com", now, None)
            .await
            .unwrap(),
        20
    );
    assert_eq!(
        failures_today(&mut conn, s.id, "other@kestrel.com", now, None)
            .await
            .unwrap(),
        0
    );

    // A fresh challenge with the right code is refused now, and nothing is counted.
    let fresh = challenge(&db, &s, "riya@kestrel.com", now + Duration::minutes(10)).await;
    assert_eq!(
        attempt(fresh, &[1u8; 32], now + Duration::minutes(5)).await,
        VerifyOutcome::TooManyAttempts
    );
    let (attempts, consumed): (i32, bool) = sqlx::query_as(
        "select attempts, consumed_at is not null from app.otp_challenges where id = $1",
    )
    .bind(fresh)
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!((attempts, consumed), (0, false));

    // Another identifier is unaffected; a successful code is not a failure.
    let other = challenge(&db, &s, "other@kestrel.com", now + Duration::minutes(10)).await;
    assert!(matches!(
        attempt(other, &[1u8; 32], now).await,
        VerifyOutcome::Verified(_)
    ));
    assert_eq!(
        failures_today(&mut conn, s.id, "other@kestrel.com", now, None)
            .await
            .unwrap(),
        0
    );

    // A day later the window has passed: the right code works again.
    let later = now + Duration::hours(25);
    let next = challenge(&db, &s, "riya@kestrel.com", later + Duration::minutes(10)).await;
    assert!(matches!(
        attempt(next, &[1u8; 32], later).await,
        VerifyOutcome::Verified(_)
    ));

    // The runtime roles cannot ask for counts directly.
    let refused = sqlx::query("select app.otp_failures_today($1, 'x', $2, interval '1 day', null)")
        .bind(s.id.as_uuid())
        .bind(now)
        .execute(&db.app)
        .await;
    assert!(refused.is_err());
}

/// A challenge for `identifier` requested by the browser `binding` (code hash `[1; 32]`).
async fn challenge_from(
    db: &TestDb,
    s: &StudioFixture,
    identifier: &str,
    binding: u8,
    expires: DateTime<Utc>,
) -> Uuid {
    sqlx::query_scalar("select app.auth_create_otp_challenge($1, $2, 'email', $3, $4, $5)")
        .bind(s.id.as_uuid())
        .bind(identifier)
        .bind(vec![1u8; 32])
        .bind(vec![binding; 32])
        .bind(expires)
        .fetch_one(&db.app)
        .await
        .unwrap()
}

/// Gate S-1/C-5: the ceiling counts per identifier AND browser. Twenty failures from one
/// browser cap that browser only; another browser with no failures signs in with the right
/// code. The identifier's failures across browsers reach the alert threshold once per day.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ceiling_is_per_browser(pool: PgPool) {
    let (db, s) = setup(pool).await;
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let now = t0();
    let cap = FailureCap {
        max: FAILED_GUESSES_PER_DAY,
        window: failure_window(),
    };
    let wrong = vec![9u8; 32];
    let mut alerted = Vec::new();
    for i in 0..4 {
        let id = challenge_from(&db, &s, "riya@kestrel.com", 7, now + Duration::minutes(10)).await;
        for _ in 0..5 {
            match verify(
                &db.app,
                id,
                &wrong,
                &[7u8; 32],
                now + Duration::minutes(i),
                5,
                cap,
            )
            .await
            .unwrap()
            {
                VerifyOutcome::Failed => {}
                VerifyOutcome::FailedAlert { user, failures } => alerted.push((user, failures)),
                other => panic!("{other:?}"),
            }
        }
    }
    // The twentieth failure of the identifier raised the alert, once.
    assert_eq!(alerted, vec![(riya, 20)]);
    let mut conn = db.admin.acquire().await.unwrap();
    assert_eq!(
        failures_today(&mut conn, s.id, "riya@kestrel.com", now, Some(&[7u8; 32]))
            .await
            .unwrap(),
        20
    );
    assert_eq!(
        failures_today(&mut conn, s.id, "riya@kestrel.com", now, Some(&[8u8; 32]))
            .await
            .unwrap(),
        0
    );
    // The guessing browser is capped, even with the right code.
    let fresh = challenge_from(&db, &s, "riya@kestrel.com", 7, now + Duration::minutes(10)).await;
    assert_eq!(
        verify(&db.app, fresh, &[1u8; 32], &[7u8; 32], now, 5, cap)
            .await
            .unwrap(),
        VerifyOutcome::TooManyAttempts
    );
    // Riya's own browser is not.
    let own = challenge_from(&db, &s, "riya@kestrel.com", 8, now + Duration::minutes(10)).await;
    assert!(matches!(
        verify(&db.app, own, &[1u8; 32], &[8u8; 32], now, 5, cap)
            .await
            .unwrap(),
        VerifyOutcome::Verified(_)
    ));
    let rows: i64 = sqlx::query_scalar("select count(*) from app.ops_sign_in_alerts")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(rows, 1);
}
