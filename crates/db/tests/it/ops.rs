//! Plan 8 H7: the watchdog's database side (migration 0031): the least-privilege role `xp_ops`,
//! the check and disk tables, the reads, and the System page's reads for `xp_app`.

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::roles::seed_builtin_roles;
use db::testing::{StudioFixture, TestDb};
use db::tx::with_user;
use domain::ids::UserId;
use sqlx::PgPool;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 6, 0, 0).single().unwrap()
}

struct World {
    db: TestDb,
    s: StudioFixture,
    admin: UserId,
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    drop(conn);
    let admin = s
        .staff("Asha", "asha@xperie.nz", roles.admin)
        .await
        .unwrap();
    World { db, s, admin }
}

fn denied(e: &sqlx::Error) -> bool {
    e.to_string().contains("permission denied")
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ops_role_can_only_execute_ops_functions(pool: PgPool) {
    let w = world(pool).await;
    let ops = w.db.ops_pool().await.unwrap();
    // No table rights at all: not the people, not the new tables, not the backup runs.
    for table in [
        "app.users",
        "app.ops_checks",
        "app.ops_samples",
        "app.ops_backup_runs",
        "app.ops_sign_in_alerts",
        "app.notify_outbox",
        "app.jobs",
    ] {
        let e = sqlx::query(&format!("select 1 from {table} limit 1"))
            .execute(&ops)
            .await
            .unwrap_err();
        assert!(denied(&e), "{table}: {e}");
    }
    // No privilege on any table, view or sequence of the schema, and it owns nothing.
    let (grants, owned): (i64, i64) = sqlx::query_as(
        "select (select count(*) from information_schema.role_table_grants                  where grantee = 'xp_ops' and table_schema = 'app'),                 (select count(*) from pg_class c join pg_roles r on r.oid = c.relowner                  where r.rolname = 'xp_ops')",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!((grants, owned), (0, 0));
    // It may run what the watchdog needs.
    let mut c = ops.acquire().await.unwrap();
    db::ops::report_check(&mut c, "site", true, "ok", t0())
        .await
        .unwrap();
    db::ops::backup_status(&mut c).await.unwrap();
    db::ops::record_bursts(&mut c, Duration::minutes(15), 10, t0())
        .await
        .unwrap();
    db::ops::archiver(&mut c).await.unwrap();
    db::ops::dead_jobs(&mut c, t0() - Duration::days(1))
        .await
        .unwrap();
    db::ops::stuck_alerts(&mut c, t0(), Duration::minutes(3))
        .await
        .unwrap();
    // Audit of 23 Dec (A14): the sales jobs' dead letter and the queues' ages.
    db::ops::dead_sales_jobs(&mut c, t0() - Duration::days(1))
        .await
        .unwrap();
    let queues: Vec<String> = db::ops::queue_ages(&mut c, t0())
        .await
        .unwrap()
        .into_iter()
        .map(|q| q.queue)
        .collect();
    assert_eq!(
        queues,
        vec!["media_jobs", "notify_outbox", "notify_sends", "sales_jobs"]
    );
    db::ops::sign_in_alerts_since(&mut c, t0() - Duration::minutes(15))
        .await
        .unwrap();
    // It raises Admin alerts through Plan 7's entry point (every kind Plan 8 appends).
    for (i, kind) in [
        "site_down",
        "site_recovered",
        "disk_low",
        "disk_full",
        "backup_failed",
        "backup_missing",
        "jobs_dead",
        "tls_expiring",
        "archiver_failing",
        "notifier_stalled",
        "ops_test",
        "queue_stuck",
    ]
    .iter()
    .enumerate()
    {
        let raised: bool =
            sqlx::query_scalar("select app.notify_raise_alert(null, $1, $2, 'T', 'D', $3)")
                .bind(kind)
                .bind(format!("k{i}"))
                .bind(t0())
                .fetch_one(&mut *c)
                .await
                .unwrap();
        assert!(raised, "{kind}");
    }
    // It cannot forge a backup outcome, and it cannot call the System page's reads or the
    // functions of other roles.
    for call in [
        "select app.ops_record_backup('dump', true, 1, 'forged')",
        "select * from app.ops_system_checks()",
        "select app.notify_unsubscribe(gen_random_uuid(), 'x', 'email')",
        "select app.on_behalf_recorded_since(gen_random_uuid(), now())",
    ] {
        let e = sqlx::query(call).execute(&mut *c).await.unwrap_err();
        assert!(denied(&e), "{call}: {e}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn worker_can_report_disk_only(pool: PgPool) {
    let w = world(pool).await;
    let worker = w.db.worker_pool().await.unwrap();
    let mut c = worker.acquire().await.unwrap();
    db::ops::report_disk(&mut c, "scratch:video", 50, 100)
        .await
        .unwrap();
    for call in [
        "select * from app.ops_disk_latest()",
        "select app.ops_check_report('site', true, '', now())",
        "select * from app.ops_archiver()",
        "select * from app.ops_stuck_alerts(now(), interval '1 minute')",
        "select * from app.ops_system_disk()",
        "select * from app.ops_samples",
    ] {
        let e = sqlx::query(call).execute(&mut *c).await.unwrap_err();
        assert!(denied(&e), "{call}: {e}");
    }
    // A bad name or size is refused, not stored.
    assert!(
        db::ops::report_disk(&mut c, "Bad Name", 1, 2)
            .await
            .is_err()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn check_since_moves_only_when_the_result_changes(pool: PgPool) {
    let w = world(pool).await;
    let mut c = w.db.admin.acquire().await.unwrap();
    db::ops::report_check(&mut c, "site", true, "ok", t0())
        .await
        .unwrap();
    db::ops::report_check(
        &mut c,
        "site",
        true,
        "still ok",
        t0() + Duration::minutes(1),
    )
    .await
    .unwrap();
    db::ops::report_check(
        &mut c,
        "site",
        false,
        "api down",
        t0() + Duration::minutes(2),
    )
    .await
    .unwrap();
    db::ops::report_check(
        &mut c,
        "site",
        false,
        "api down",
        t0() + Duration::minutes(3),
    )
    .await
    .unwrap();
    db::ops::report_check(&mut c, "disk", true, "", t0())
        .await
        .unwrap();
    let rows = with_user(&w.db.app, w.admin, async |c| {
        db::ops::system_checks(c).await
    })
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    let site = rows.iter().find(|r| r.kind == "site").unwrap();
    assert!(!site.ok);
    assert_eq!(site.since, t0() + Duration::minutes(2));
    assert_eq!(site.checked_at, t0() + Duration::minutes(3));
    assert_eq!(site.detail, "api down");
    // A long detail is cut; a bad kind is refused.
    db::ops::report_check(&mut c, "disk", true, &"x".repeat(900), t0())
        .await
        .unwrap();
    assert!(
        db::ops::report_check(&mut c, "Not A Kind", true, "", t0())
            .await
            .is_err()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn disk_samples_replace_within_five_minutes_and_expire(pool: PgPool) {
    let w = world(pool).await;
    let mut c = w.db.admin.acquire().await.unwrap();
    db::ops::report_disk(&mut c, "docker", 900, 1000)
        .await
        .unwrap();
    db::ops::report_disk(&mut c, "docker", 800, 1000)
        .await
        .unwrap();
    db::ops::report_disk(&mut c, "scratch:general", 10, 100)
        .await
        .unwrap();
    let n: i64 = sqlx::query_scalar("select count(*) from app.ops_samples where name = 'docker'")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 1, "the second report replaces the first");
    // Older than 5 minutes: a new row; older than 7 days: gone with the next report.
    sqlx::query(
        "update app.ops_samples set at = now() - interval '10 minutes' where name = 'docker'",
    )
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.ops_samples (name, at, free_bytes, total_bytes) \
         values ('docker', now() - interval '9 days', 1, 2)",
    )
    .execute(&w.db.admin)
    .await
    .unwrap();
    db::ops::report_disk(&mut c, "docker", 700, 1000)
        .await
        .unwrap();
    let rows: Vec<(i64,)> =
        sqlx::query_as("select free_bytes from app.ops_samples where name = 'docker' order by at")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(rows, vec![(800,), (700,)]);
    // The latest per name, from the last two hours only.
    sqlx::query(
        "update app.ops_samples set at = now() - interval '3 hours' where name = 'scratch:general'",
    )
    .execute(&w.db.admin)
    .await
    .unwrap();
    let latest = db::ops::disk_latest(&mut c).await.unwrap();
    assert_eq!(latest.len(), 1);
    assert_eq!(
        (latest[0].name.as_str(), latest[0].free_bytes),
        ("docker", 700)
    );
    // The page reads the same through xp_app.
    let page = with_user(&w.db.app, w.admin, async |c| db::ops::system_disk(c).await)
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dead_jobs_stuck_alerts_and_sign_in_rows(pool: PgPool) {
    let w = world(pool).await;
    // Two dead jobs (one old), one succeeded.
    for (key, status, ago) in [("a", "dead", 1), ("b", "dead", 40), ("c", "succeeded", 1)] {
        sqlx::query(
            "insert into app.jobs (studio_id, kind, idempotency_key, run_after, max_attempts, \
                                   status, attempts, updated_at, finished_at) \
             values ($1, 'expire_uploads', $2, now(), 3, $3, 3, now() - make_interval(hours => $4), now())",
        )
        .bind(w.s.id.as_uuid())
        .bind(key)
        .bind(status)
        .bind(ago)
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    let ops = w.db.ops_pool().await.unwrap();
    let mut c = ops.acquire().await.unwrap();
    let (n, newest) = db::ops::dead_jobs(&mut c, Utc::now() - Duration::hours(24))
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert!(newest.is_some());
    let (none, no_newest) = db::ops::dead_jobs(&mut c, Utc::now() + Duration::hours(1))
        .await
        .unwrap();
    assert_eq!((none, no_newest), (0, None));

    // Alerts the notifier has not picked up for 3 minutes are "stuck".
    sqlx::query_scalar::<_, bool>(
        "select app.notify_raise_alert(null, 'backup_failed', 'k1', 'Backups failing', 'D', $1)",
    )
    .bind(t0())
    .fetch_one(&mut *c)
    .await
    .unwrap();
    let fresh = db::ops::stuck_alerts(&mut c, t0() + Duration::minutes(2), Duration::minutes(3))
        .await
        .unwrap();
    assert!(fresh.is_empty());
    let stuck = db::ops::stuck_alerts(&mut c, t0() + Duration::minutes(4), Duration::minutes(3))
        .await
        .unwrap();
    assert_eq!(stuck.len(), 1);
    assert_eq!(
        (stuck[0].kind.as_str(), stuck[0].title.as_str()),
        ("backup_failed", "Backups failing")
    );
    sqlx::query("update app.notify_outbox set status = 'done', done_at = now()")
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert!(
        db::ops::stuck_alerts(&mut c, t0() + Duration::hours(1), Duration::minutes(3))
            .await
            .unwrap()
            .is_empty()
    );

    // The sign-in lockout rows since a time.
    sqlx::query(
        "insert into app.ops_sign_in_alerts (studio_id, user_id, day, failures, at) \
         values ($1, $2, '2026-12-02', 20, $3)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.admin.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let rows = db::ops::sign_in_alerts_since(&mut c, t0() - Duration::minutes(15))
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].user_id, rows[0].failures), (w.admin, 20));
    assert!(
        db::ops::sign_in_alerts_since(&mut c, t0() + Duration::minutes(1))
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn archiver_reports_state(pool: PgPool) {
    let w = world(pool).await;
    let a = db::ops::archiver(&mut w.db.admin.acquire().await.unwrap())
        .await
        .unwrap();
    // The test server archives nothing.
    assert!(!a.enabled);
    assert_eq!(a.failed_count, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn system_reads_are_for_studio_people_only(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query_scalar::<_, ()>("select app.ops_check_report('site', true, 'ok', $1)")
        .bind(t0())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    sqlx::query_scalar::<_, uuid::Uuid>(
        "select app.ops_record_backup('dump', true, 1000, 'x.dump')",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    // A studio person reads the checks and the backups.
    let (checks, backups, archiver) = with_user(&w.db.app, w.admin, async |c| {
        Ok::<_, sqlx::Error>((
            db::ops::system_checks(c).await?,
            db::ops::system_backups(c).await?,
            db::ops::system_archiver(c).await?,
        ))
    })
    .await
    .unwrap();
    assert_eq!(checks.len(), 1);
    assert_eq!(
        backups.iter().filter(|b| b.last_ok == Some(true)).count(),
        1
    );
    assert!(archiver.is_some());
    // A client reads nothing.
    let company = w.s.client_company("Lumen").await.unwrap();
    let client =
        w.s.client(company, "Riya", "riya@lumen.test")
            .await
            .unwrap();
    let (checks, backups) = with_user(&w.db.app, client, async |c| {
        Ok::<_, sqlx::Error>((
            db::ops::system_checks(c).await?,
            db::ops::system_backups(c).await?,
        ))
    })
    .await
    .unwrap();
    assert!(checks.is_empty() && backups.is_empty());
    // Without a signed-in user: nothing either, and the tables stay closed.
    let none = db::ops::system_checks(&mut w.db.app.acquire().await.unwrap())
        .await
        .unwrap();
    assert!(none.is_empty());
    for table in ["app.ops_checks", "app.ops_samples"] {
        let e = sqlx::query(&format!("select 1 from {table}"))
            .execute(&w.db.app)
            .await
            .unwrap_err();
        assert!(denied(&e), "{table}: {e}");
    }
}
