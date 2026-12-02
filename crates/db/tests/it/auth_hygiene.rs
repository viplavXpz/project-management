//! Plan 8 H6: the purge of old sign-in rows (as the worker role) and the daily ceiling on wrong
//! codes (`app.auth_verify_otp` with a cap, `db::auth_hygiene::failures_today`).

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::auth_hygiene::{
    CROSS_BROWSER_SLOWDOWN_AFTER, CROSS_BROWSER_STOP_AFTER, FAILED_GUESSES_PER_DAY, PurgeCounts,
    failure_cap, failure_window, failures_today, purge,
};
use db::otp::{FailureCap, KnownDevice, SendLimits, VerifyOutcome, reserve_send, verify};
use db::roles::seed_builtin_roles;
use db::testing::{StudioFixture, TestDb};
use domain::ids::UserId;
use sqlx::PgPool;
use uuid::Uuid;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 6, 0, 0).single().unwrap()
}

/// Only the per-browser ceiling of 0030 (the cross-browser throttles out of reach).
fn per_browser_only() -> FailureCap {
    FailureCap {
        max: FAILED_GUESSES_PER_DAY,
        window: failure_window(),
        slow_after: 1_000,
        stop_after: 1_000,
    }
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
    let cap = per_browser_only();
    let wrong = vec![9u8; 32];
    let bind = vec![2u8; 32];
    let attempt = async |id: Uuid, code: &[u8], at: DateTime<Utc>| {
        verify(&db.app, id, code, &bind, None, at, 5, cap)
            .await
            .unwrap()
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

/// Gate S-1/C-5 with the SEC-1 ruling: the ceiling counts per identifier AND browser, so the
/// guessing browser is capped; the failures across browsers stop every browser that is not a
/// known device and raise the alert once per day; the person's known device still signs in.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ceiling_is_per_browser(pool: PgPool) {
    let (db, s) = setup(pool).await;
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let ana = s.client(company, "Ana", "ana@kestrel.com").await.unwrap();
    let now = t0();
    // The per-browser ceiling and the stop at the same count; no slowdown.
    let cap = FailureCap {
        slow_after: 1_000,
        stop_after: FAILED_GUESSES_PER_DAY,
        ..per_browser_only()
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
                None,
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
    // The guessing browser is capped, even with the right code, even claiming to be known.
    let fresh = challenge_from(&db, &s, "riya@kestrel.com", 7, now + Duration::minutes(10)).await;
    assert_eq!(
        verify(
            &db.app,
            fresh,
            &[1u8; 32],
            &[7u8; 32],
            Some(device(riya, 1, 0)),
            now,
            5,
            cap
        )
        .await
        .unwrap(),
        VerifyOutcome::TooManyAttempts
    );
    // A browser that never signed in is stopped too; another person's known device is no key.
    let own = challenge_from(&db, &s, "riya@kestrel.com", 8, now + Duration::minutes(10)).await;
    for known in [None, Some(device(ana, 1, 0)), Some(device(riya, 1, 7))] {
        assert_eq!(
            verify(&db.app, own, &[1u8; 32], &[8u8; 32], known, now, 5, cap)
                .await
                .unwrap(),
            VerifyOutcome::TooManyAttempts,
            "{known:?}"
        );
    }
    // Riya's own known device signs in.
    assert!(matches!(
        verify(
            &db.app,
            own,
            &[1u8; 32],
            &[8u8; 32],
            Some(device(riya, 1, 0)),
            now,
            5,
            cap
        )
        .await
        .unwrap(),
        VerifyOutcome::Verified(_)
    ));
    let rows: Vec<(UserId, String)> =
        sqlx::query_as("select user_id, kind from app.ops_sign_in_alerts")
            .fetch_all(&db.admin)
            .await
            .unwrap()
            .into_iter()
            .map(|(u, k): (Uuid, String)| (UserId(u), k))
            .collect();
    assert_eq!(rows, vec![(riya, "wrong_codes".to_string())]);
}

/// SEC-1 ruling: guessing from fresh browsers (one wrong code each) is slowed from the 10th
/// failure across browsers (15 s, doubling) and stopped at the 30th, for unknown identifiers
/// alike; refused attempts count nothing; the person's known device is not slowed or stopped.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fresh_browsers_are_slowed_then_stopped(pool: PgPool) {
    let (db, s) = setup(pool).await;
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let cap = failure_cap();
    assert_eq!((cap.slow_after, cap.stop_after), (10, 30));
    let wrong = vec![9u8; 32];
    let mut now = t0();
    let mut browser: u8 = 10;
    // One wrong code from each new browser.
    let guess = async |identifier: &str, b: u8, at: DateTime<Utc>| {
        let id = challenge_from(&db, &s, identifier, b, at + Duration::minutes(10)).await;
        (
            id,
            verify(&db.app, id, &wrong, &[b; 32], None, at, 5, cap)
                .await
                .unwrap(),
        )
    };
    for _ in 0..CROSS_BROWSER_SLOWDOWN_AFTER {
        browser += 1;
        assert_eq!(
            guess("riya@kestrel.com", browser, now).await.1,
            VerifyOutcome::Failed
        );
    }
    // The 11th attempt, from yet another browser, at once: wait 15 s, nothing counted.
    browser += 1;
    let (id, outcome) = guess("riya@kestrel.com", browser, now).await;
    assert_eq!(
        outcome,
        VerifyOutcome::Wait {
            retry_after_secs: 15
        }
    );
    // Even with the right code.
    assert_eq!(
        verify(&db.app, id, &[1u8; 32], &[browser; 32], None, now, 5, cap)
            .await
            .unwrap(),
        VerifyOutcome::Wait {
            retry_after_secs: 15
        }
    );
    let mut conn = db.admin.acquire().await.unwrap();
    assert_eq!(
        failures_today(&mut conn, s.id, "riya@kestrel.com", now, None)
            .await
            .unwrap(),
        CROSS_BROWSER_SLOWDOWN_AFTER
    );
    // Riya's known device is not slowed.
    let mine = challenge_from(&db, &s, "riya@kestrel.com", 1, now + Duration::minutes(10)).await;
    assert!(matches!(
        verify(
            &db.app,
            mine,
            &[1u8; 32],
            &[1u8; 32],
            Some(device(riya, 1, 0)),
            now,
            5,
            cap
        )
        .await
        .unwrap(),
        VerifyOutcome::Verified(_)
    ));
    // After the wait the next guess counts, and the wait doubles.
    now += Duration::seconds(15);
    assert_eq!(
        guess("riya@kestrel.com", browser, now).await.1,
        VerifyOutcome::Failed
    );
    browser += 1;
    assert_eq!(
        guess("riya@kestrel.com", browser, now + Duration::seconds(29))
            .await
            .1,
        VerifyOutcome::Wait {
            retry_after_secs: 1
        }
    );
    // Keep guessing, each time after the (capped) wait: the 30th failure alerts, once.
    let mut alerts = Vec::new();
    for _ in (CROSS_BROWSER_SLOWDOWN_AFTER + 1)..CROSS_BROWSER_STOP_AFTER {
        now += Duration::minutes(15);
        browser += 1;
        match guess("riya@kestrel.com", browser, now).await.1 {
            VerifyOutcome::Failed => {}
            VerifyOutcome::FailedAlert { user, failures } => alerts.push((user, failures)),
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(alerts, vec![(riya, CROSS_BROWSER_STOP_AFTER)]);
    // Stopped for new browsers for the rest of the day, right code or not ...
    now += Duration::hours(1);
    let late = challenge_from(&db, &s, "riya@kestrel.com", 99, now + Duration::minutes(10)).await;
    assert_eq!(
        verify(&db.app, late, &[1u8; 32], &[99u8; 32], None, now, 5, cap)
            .await
            .unwrap(),
        VerifyOutcome::TooManyAttempts
    );
    // ... but not for Riya's known device.
    assert!(matches!(
        verify(
            &db.app,
            late,
            &[1u8; 32],
            &[99u8; 32],
            Some(device(riya, 1, 0)),
            now,
            5,
            cap
        )
        .await
        .unwrap(),
        VerifyOutcome::Verified(_)
    ));

    // An identifier with no account is slowed the same way (nothing reveals who has one).
    for b in 0..CROSS_BROWSER_SLOWDOWN_AFTER {
        assert_eq!(
            guess("ghost@kestrel.com", 150 + b as u8, now).await.1,
            VerifyOutcome::Failed
        );
    }
    assert_eq!(
        guess("ghost@kestrel.com", 200, now).await.1,
        VerifyOutcome::Wait {
            retry_after_secs: 15
        }
    );
}

fn device(user: UserId, n: u128, generation: i32) -> KnownDevice {
    KnownDevice {
        user,
        device: uuid::Uuid::from_u128(n),
        generation,
    }
}

fn limits() -> SendLimits {
    SendLimits {
        browser_window: Duration::minutes(15),
        browser_max: 3,
        global_window: Duration::hours(1),
        global_max: 10,
        ip_window: Duration::hours(1),
        ip_max: 60,
    }
}

/// SEC-2 ruling: code requests count per (identifier, browser) under a looser per-identifier
/// ceiling; reaching the ceiling alerts once per day; a known device is not limited.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_limits_count_per_browser_under_a_ceiling(pool: PgPool) {
    let (db, s) = setup(pool).await;
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let ana = s.client(company, "Ana", "ana@kestrel.com").await.unwrap();
    let now = t0();
    let send = async |b: u8, known: Option<KnownDevice>| {
        reserve_send(
            &db.app,
            s.id,
            "riya@kestrel.com",
            Some("203.0.113.9"),
            &[b; 32],
            known,
            now,
            limits(),
        )
        .await
        .unwrap()
    };
    // One browser: 3 codes, then refused; that is no alert (it is this browser's own limit).
    for _ in 0..3 {
        assert!(send(1, None).await.allowed);
    }
    let refused = send(1, None).await;
    assert!(!refused.allowed);
    assert_eq!(refused.alert, None);
    // Another browser still gets codes (someone else's requests do not use up the person's).
    for b in 2..=4 {
        for _ in 0..(if b == 4 { 1 } else { 3 }) {
            assert!(send(b, None).await.allowed, "browser {b}");
        }
    }
    // 10 sends: the ceiling refuses new browsers and alerts once.
    let first = send(5, None).await;
    assert!(!first.allowed);
    assert_eq!(first.alert, Some(riya));
    let again = send(6, None).await;
    assert_eq!((again.allowed, again.alert), (false, None));
    // Riya's known device is not limited; Ana's cookie is no key to Riya's codes.
    assert!(send(7, Some(device(riya, 1, 0))).await.allowed);
    assert!(!send(7, Some(device(ana, 1, 0))).await.allowed);
    // XSEC-5: the device has the hourly ceiling to itself, whatever browser binding it sends with;
    // another device of hers is not touched; an older generation is an unknown browser.
    for b in 20..29 {
        assert!(send(b, Some(device(riya, 1, 0))).await.allowed, "{b}");
    }
    assert!(!send(30, Some(device(riya, 1, 0))).await.allowed);
    assert!(send(31, Some(device(riya, 2, 0))).await.allowed);
    sqlx::query("update app.users set phone = '+919812345678' where id = $1")
        .bind(riya.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    assert!(!send(32, Some(device(riya, 2, 0))).await.allowed);
    assert!(send(33, Some(device(riya, 2, 1))).await.allowed);
    let kind: String = sqlx::query_scalar("select kind from app.ops_sign_in_alerts")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(kind, "code_requests");
    // An hour later new browsers get codes again.
    let later = reserve_send(
        &db.app,
        s.id,
        "riya@kestrel.com",
        None,
        &[8u8; 32],
        None,
        now + Duration::minutes(61),
        limits(),
    )
    .await
    .unwrap();
    assert!(later.allowed);
}

/// XSEC-5: wrong codes count per (identifier, device), so a known device cannot rotate its
/// browser binding to keep guessing; the person's other device still signs in.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn known_device_failures_count_per_device(pool: PgPool) {
    let (db, s) = setup(pool).await;
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let now = t0();
    let cap = db::auth_hygiene::failure_cap();
    let mut tried = 0;
    for b in 1..=10u8 {
        let id = challenge_from(&db, &s, "riya@kestrel.com", b, now + Duration::minutes(10)).await;
        for _ in 0..4 {
            let known = Some(device(riya, 1, 0));
            let out = verify(&db.app, id, &[9u8; 32], &[b; 32], known, now, 5, cap)
                .await
                .unwrap();
            if out == VerifyOutcome::TooManyAttempts {
                break;
            }
            tried += 1;
        }
    }
    assert_eq!(tried, FAILED_GUESSES_PER_DAY);
    let id = challenge_from(&db, &s, "riya@kestrel.com", 50, now + Duration::minutes(10)).await;
    for (known, ok) in [(device(riya, 1, 0), false), (device(riya, 2, 0), true)] {
        let out = verify(
            &db.app,
            id,
            &[1u8; 32],
            &[50u8; 32],
            Some(known),
            now,
            5,
            cap,
        )
        .await
        .unwrap();
        assert_eq!(matches!(out, VerifyOutcome::Verified(_)), ok, "{out:?}");
    }
}
