//! Plan 8 H7: the watchdog. The checks as pure functions with fake clocks and samples, then whole
//! rounds against a real database as the least-privilege role `xp_ops`: alerts reach Admins
//! through Plan 7's `notify::alerts::raise` (one outbox row, deduped), and the direct fallback
//! email (`ALERT_FALLBACK_EMAIL`) takes over when the database or the notifier is down.
//!
//! `cargo test -p api --test it watchdog::`

use std::sync::Arc;

use api::abuse::BURST_THRESHOLD;
use api::watchdog::checks::{self, SiteProbe, SiteState};
use api::watchdog::{self, Observed, Watchdog, WatchdogConfig, sink};
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::ops::{Archiver, BackupKind, DiskSample, QueueAge};
use domain::clock::Clock;
use providers::CaptureEmail;
use sqlx::PgPool;
use uuid::Uuid;

use crate::record_decisions::{World, world};

const ORIGIN: &str = "https://portal.example.com";
const GIB: i64 = 1024 * 1024 * 1024;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 6, 0, 0).single().unwrap()
}

/// Ten past the hour, 11:40 in India: a tick a minute or two later stays in the same hour
/// (a stuck queue alerts again each hour) and the same IST day (dead jobs alert once a day).
/// The database tests tick at this instant and insert their rows with it, never with the real
/// clock or `now()`: on the real clock a run near 18:30 UTC (India's midnight) raised twice.
fn fixed_now() -> DateTime<Utc> {
    t0() + Duration::minutes(10)
}

fn up() -> SiteProbe {
    SiteProbe {
        api_ok: true,
        web_ok: true,
    }
}

fn down() -> SiteProbe {
    SiteProbe {
        api_ok: false,
        web_ok: true,
    }
}

fn keys(v: &checks::Verdict) -> Vec<(&'static str, String)> {
    v.alerts
        .iter()
        .map(|a| (a.kind, a.dedupe_key.clone()))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Pure checks
// ---------------------------------------------------------------------------------------------

#[test]
fn a_recovered_disk_is_announced_once() {
    // OPS-14: low, still low (no notice), then fine: one "back to normal" notice, then quiet.
    let gib = 1024_i64 * 1024 * 1024;
    let mut low = std::collections::BTreeSet::new();
    let s_low = sample("docker", 5 * gib, 100 * gib);
    let s_ok = sample("docker", 60 * gib, 100 * gib);
    assert!(
        checks::disk_recovered(&mut low, std::slice::from_ref(&s_low), t0(), ORIGIN).is_empty()
    );
    assert!(checks::disk_recovered(&mut low, &[s_low], t0(), ORIGIN).is_empty());
    let back = checks::disk_recovered(&mut low, std::slice::from_ref(&s_ok), t0(), ORIGIN);
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].kind, "SiteRecovered");
    assert!(back[0].title.contains("docker"));
    assert!(checks::disk_recovered(&mut low, &[s_ok], t0(), ORIGIN).is_empty());
}

#[test]
fn second_outage_in_the_same_bucket_alerts_again() {
    // OPS-4: down, up, down again inside one 30-minute bucket: the second outage is a new alert.
    let mut s = SiteState::default();
    checks::site(&mut s, &down(), t0(), ORIGIN);
    let first = checks::site(&mut s, &down(), t0() + Duration::minutes(1), ORIGIN);
    checks::site(&mut s, &up(), t0() + Duration::minutes(3), ORIGIN);
    checks::site(&mut s, &down(), t0() + Duration::minutes(5), ORIGIN);
    let second = checks::site(&mut s, &down(), t0() + Duration::minutes(6), ORIGIN);
    assert_eq!(second.alerts.len(), 1);
    assert_ne!(
        first.alerts[0].dedupe_key, second.alerts[0].dedupe_key,
        "the second outage must not be swallowed by the first one's dedupe window"
    );
}

#[test]
fn site_two_strikes_then_recovered() {
    let mut s = SiteState::default();
    let one = checks::site(&mut s, &down(), t0(), ORIGIN);
    assert!(
        !one.ok && one.alerts.is_empty(),
        "one failed check is not an alert"
    );
    let two = checks::site(&mut s, &down(), t0() + Duration::minutes(1), ORIGIN);
    assert_eq!(two.alerts.len(), 1);
    assert_eq!(two.alerts[0].kind, "SiteDown");
    // It repeats every 30 minutes while down: the same key inside a bucket, a new one after.
    let same = checks::site(&mut s, &down(), t0() + Duration::minutes(2), ORIGIN);
    assert_eq!(same.alerts[0].dedupe_key, two.alerts[0].dedupe_key);
    let later = checks::site(&mut s, &down(), t0() + Duration::minutes(35), ORIGIN);
    assert_ne!(later.alerts[0].dedupe_key, two.alerts[0].dedupe_key);
    // Recovery: one SiteRecovered, then quiet.
    let back = checks::site(&mut s, &up(), t0() + Duration::minutes(40), ORIGIN);
    assert!(back.ok);
    assert_eq!(back.alerts.len(), 1);
    assert_eq!(back.alerts[0].kind, "SiteRecovered");
    let quiet = checks::site(&mut s, &up(), t0() + Duration::minutes(41), ORIGIN);
    assert!(quiet.ok && quiet.alerts.is_empty());
    // A blip (one failure, then up) alerts nothing at all.
    let mut blip = SiteState::default();
    checks::site(&mut blip, &down(), t0(), ORIGIN);
    let ok = checks::site(&mut blip, &up(), t0() + Duration::minutes(1), ORIGIN);
    assert!(ok.ok && ok.alerts.is_empty());
}

fn sample(name: &str, free: i64, total: i64) -> DiskSample {
    DiskSample {
        name: name.into(),
        at: t0(),
        free_bytes: free,
        total_bytes: total,
    }
}

#[test]
fn disk_thresholds() {
    let v = |s: &[DiskSample]| checks::disk(s, t0(), ORIGIN);
    // 100 GiB: 20% free is fine (80 % used); 14% is low (daily); 4% is critical (hourly) and only that.
    assert!(v(&[sample("docker", 20 * GIB, 100 * GIB)]).ok);
    let low = v(&[sample("docker", 14 * GIB, 100 * GIB)]);
    assert_eq!(
        keys(&low),
        vec![("DiskLow", "disk_low:docker:2026-12-02".into())]
    );
    let crit = v(&[sample("docker", 4 * GIB, 100 * GIB)]);
    assert_eq!(
        keys(&crit),
        vec![("DiskFull", "disk_full:docker:2026-12-02T06".into())]
    );
    // 9 GiB free of 200 GiB: below the 10 GiB floor, though 4.5% is also critical; at 12 GiB of
    // 60 GiB (20%) the floor does not bite, and 8 GiB of 60 GiB (13%) is low on both counts.
    assert!(v(&[sample("docker", 12 * GIB, 60 * GIB)]).ok);
    assert_eq!(
        v(&[sample("docker", 8 * GIB, 60 * GIB)]).alerts[0].kind,
        "DiskLow"
    );
    // The 80 GB server (small-server S3): alert once more than 80 % is used (an 80 GiB disk with
    // 15 GiB free is 81 % used; with 17 GiB free it is 79 %).
    assert_eq!(
        keys(&v(&[sample("docker", 15 * GIB, 80 * GIB)])),
        vec![("DiskLow", "disk_low:docker:2026-12-02".into())]
    );
    assert!(v(&[sample("docker", 17 * GIB, 80 * GIB)]).ok);
    // A 20 GiB scratch pool with 4 GiB free (20%): the byte floor is not applied to small disks.
    assert!(v(&[sample("scratch:video", 4 * GIB, 20 * GIB)]).ok);
    // Each disk on its own; the key carries the name.
    let both = v(&[
        sample("docker", 50 * GIB, 100 * GIB),
        sample("scratch:general", GIB, 100 * GIB),
    ]);
    assert_eq!(both.alerts.len(), 1);
    assert!(both.alerts[0].dedupe_key.contains("scratch:general"));
    // Hourly repeat for critical: the key changes with the hour.
    let next = checks::disk(
        &[sample("docker", GIB, 100 * GIB)],
        t0() + Duration::hours(1),
        ORIGIN,
    );
    assert_ne!(next.alerts[0].dedupe_key, crit.alerts[0].dedupe_key);
}

fn run(kind: &str, ok: Option<bool>, ok_ago_h: Option<i64>) -> BackupKind {
    BackupKind {
        kind: kind.into(),
        last_at: Some(t0()),
        last_ok: ok,
        last_ok_at: ok_ago_h.map(|h| t0() - Duration::hours(h)),
        last_bytes: Some(1),
    }
}

#[test]
fn backup_missing_and_failed() {
    let long_ago = t0() - Duration::days(30);
    let fine = [
        run("dump", Some(true), Some(3)),
        run("base", Some(true), Some(5)),
    ];
    assert!(checks::backups(&fine, long_ago, t0(), ORIGIN).ok);
    // The newest dump failed (a good one 20 hours ago exists): failed, not missing.
    let failed = [
        run("dump", Some(false), Some(20)),
        run("base", Some(true), Some(5)),
    ];
    let v = checks::backups(&failed, long_ago, t0(), ORIGIN);
    assert_eq!(
        keys(&v),
        vec![("BackupFailed", "backup_failed:dump:2026-12-02".into())]
    );
    // No good base backup for 27 hours: missing (daily key), even though the last run was ok=false too.
    let stale = [
        run("dump", Some(true), Some(3)),
        run("base", Some(false), Some(27)),
    ];
    let v = checks::backups(&stale, long_ago, t0(), ORIGIN);
    let kinds: Vec<_> = v.alerts.iter().map(|a| a.kind).collect();
    assert_eq!(kinds, vec!["BackupFailed", "BackupMissing"]);
    // Nothing ever recorded: quiet for the first day after the watchdog first ran, then missing.
    let none: [BackupKind; 0] = [];
    assert!(checks::backups(&none, t0() - Duration::hours(3), t0(), ORIGIN).ok);
    let v = checks::backups(&none, t0() - Duration::hours(27), t0(), ORIGIN);
    assert_eq!(v.alerts.len(), 2, "dump and base");
    // A failed restore drill alerts as a failed backup; a missing one does not.
    let drill = [
        run("dump", Some(true), Some(3)),
        run("base", Some(true), Some(5)),
        run("drill", Some(false), None),
    ];
    let v = checks::backups(&drill, long_ago, t0(), ORIGIN);
    assert_eq!(v.alerts.len(), 1);
    assert!(v.alerts[0].title.contains("restore drill"));
}

#[test]
fn archiver_failure_alerts() {
    let a = |failed: Option<i64>, done: Option<i64>| Archiver {
        enabled: true,
        archived_count: 10,
        failed_count: 2,
        last_failed_at: failed.map(|m| t0() - Duration::minutes(m)),
        last_archived_at: done.map(|m| t0() - Duration::minutes(m)),
    };
    assert!(checks::archive(&a(None, Some(2)), t0(), ORIGIN).ok);
    // An old failure followed by a success is fine.
    assert!(checks::archive(&a(Some(10), Some(2)), t0(), ORIGIN).ok);
    // The newest attempt failed.
    let v = checks::archive(&a(Some(1), Some(10)), t0(), ORIGIN);
    assert_eq!(v.alerts[0].kind, "ArchiverFailing");
    // Nothing archived for 31 minutes, no failure either.
    assert_eq!(
        checks::archive(&a(None, Some(31)), t0(), ORIGIN).alerts[0].kind,
        "ArchiverFailing"
    );
    // Archiving off: nothing to say.
    let off = Archiver {
        enabled: false,
        ..a(None, None)
    };
    assert!(checks::archive(&off, t0(), ORIGIN).ok);
    // The text carries counts only.
    let v = checks::archive(&a(Some(1), Some(10)), t0(), ORIGIN);
    assert!(v.alerts[0].detail.contains("2 failed so far"));
}

#[test]
fn tls_expiry() {
    let in_days = |d: i64| Some(t0() + Duration::days(d));
    assert!(
        checks::tls(None, t0(), ORIGIN).ok,
        "not checked is not a problem"
    );
    assert!(checks::tls(in_days(30), t0(), ORIGIN).ok);
    assert!(checks::tls(in_days(14), t0(), ORIGIN).ok);
    let v = checks::tls(in_days(13), t0(), ORIGIN);
    assert_eq!(
        keys(&v),
        vec![("TlsExpiring", "tls_expiring:2026-12-02".into())]
    );
    let gone = checks::tls(in_days(-1), t0(), ORIGIN);
    assert!(gone.alerts[0].detail.contains("has expired"));
    // Daily: the key moves with the IST day.
    let next = checks::tls(in_days(13), t0() + Duration::days(1), ORIGIN);
    assert_ne!(next.alerts[0].dedupe_key, v.alerts[0].dedupe_key);
}

#[test]
fn dead_jobs_once_a_day_without_job_details() {
    assert!(checks::dead_jobs(0, t0(), ORIGIN).ok);
    let v = checks::dead_jobs(3, t0(), ORIGIN);
    assert_eq!(keys(&v), vec![("JobsDead", "jobs_dead:2026-12-02".into())]);
    assert!(v.alerts[0].detail.contains("3 background jobs"));
    assert!(v.alerts[0].detail.contains("/settings/health/jobs"));
}

/// A14: dead sales jobs, and queues whose oldest due item waits too long.
#[test]
fn dead_sales_jobs_and_stuck_queues_alert() {
    assert!(checks::dead_sales_jobs(0, t0(), ORIGIN).ok);
    let v = checks::dead_sales_jobs(2, t0(), ORIGIN);
    assert_eq!(
        keys(&v),
        vec![("JobsDead", "sales_jobs_dead:2026-12-02".into())]
    );
    assert!(v.alerts[0].detail.contains("2 sales background jobs"));
    // Its own key: the media jobs' alert of the same day does not swallow it.
    assert_ne!(
        v.alerts[0].dedupe_key,
        checks::dead_jobs(1, t0(), ORIGIN).alerts[0].dedupe_key
    );

    let age = |queue: &str, waiting: i64, minutes: i64| QueueAge {
        queue: queue.into(),
        waiting,
        oldest: (waiting > 0).then(|| t0() - Duration::minutes(minutes)),
    };
    let moving = [
        age("media_jobs", 5, checks::MEDIA_QUEUE_STUCK_MINUTES),
        age("notify_outbox", 0, 0),
        age("notify_sends", 1, checks::QUEUE_STUCK_MINUTES),
        age("sales_jobs", 3, 29),
    ];
    let v = checks::queues(&moving, t0(), ORIGIN);
    assert!(v.ok && v.alerts.is_empty(), "{v:?}");
    let stuck = [
        age("media_jobs", 2, checks::MEDIA_QUEUE_STUCK_MINUTES + 1),
        age("notify_outbox", 1, 10),
        age("notify_sends", 4, 45),
        age("sales_jobs", 7, 31),
        age("something_else", 9, 999),
    ];
    let v = checks::queues(&stuck, t0(), ORIGIN);
    assert!(!v.ok);
    assert_eq!(
        keys(&v),
        vec![
            ("QueueStuck", "queue_stuck:media_jobs:2026-12-02T06".into()),
            (
                "QueueStuck",
                "queue_stuck:notify_sends:2026-12-02T06".into()
            ),
            ("QueueStuck", "queue_stuck:sales_jobs:2026-12-02T06".into()),
        ]
    );
    assert_eq!(v.alerts[1].title, "Notifications are not going out");
    assert_eq!(v.alerts[2].title, "Background work is stuck");
    assert!(v.alerts[2].detail.contains("7 sales background jobs"));
    assert!(v.alerts[2].detail.contains("waited 31 minutes"));
    assert!(v.detail.contains("sales jobs: 7 waiting, oldest 31 min"));
    // Hourly while it lasts.
    let later = checks::queues(&stuck, t0() + Duration::hours(1), ORIGIN);
    assert_ne!(later.alerts[0].dedupe_key, v.alerts[0].dedupe_key);
    // One line for the System page: a problem when either part is.
    let both = checks::dead_jobs(0, t0(), ORIGIN).and(v);
    assert!(!both.ok);
    assert!(
        both.detail
            .starts_with("no dead jobs in the last 24 hours; ")
    );
    assert_eq!(both.alerts.len(), 3);
}

#[test]
fn tls_end_date_is_read_from_a_certificate() {
    // A self-signed certificate for localhost made for this test (its key was thrown away).
    let der = include_bytes!("watchdog_cert.der");
    let end = api::watchdog::probes::not_after(der).expect("a certificate");
    assert_eq!(
        end,
        Utc.with_ymd_and_hms(2036, 11, 28, 20, 47, 55)
            .single()
            .unwrap()
    );
    assert!(api::watchdog::probes::not_after(b"not a certificate").is_none());
}

#[test]
fn config_reads_the_env_and_refuses_nonsense() {
    let base = |extra: &[(&str, &str)]| {
        let mut v = vec![
            (
                "WATCHDOG_DATABASE_URL",
                "postgres://xp_ops:x@postgres/xperienz",
            ),
            ("APP_ORIGIN", "https://portal.example.com/"),
        ];
        v.extend_from_slice(extra);
        WatchdogConfig::from_lookup(move |k| {
            v.iter()
                .rev()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| v.to_string())
        })
    };
    let c = base(&[("ALERT_FALLBACK_EMAIL", "a@x.com; b@y.com, not-an-address")]).unwrap();
    assert_eq!(c.app_host, "portal.example.com");
    assert_eq!(c.app_origin, "https://portal.example.com");
    assert_eq!(c.fallback_to, vec!["a@x.com", "b@y.com"]);
    assert_eq!(c.tls_addr.as_deref(), Some("caddy:443"));
    assert_eq!(c.interval.as_secs(), 60);
    assert!(!c.expect_backups);
    // Plain http: no certificate to check.
    let local = WatchdogConfig::from_lookup(|k| match k {
        "WATCHDOG_DATABASE_URL" => Some("postgres://x".into()),
        "APP_ORIGIN" => Some("http://localhost:3000".into()),
        _ => None,
    })
    .unwrap();
    assert!(local.tls_addr.is_none());
    assert_eq!(local.app_host, "localhost");
    assert!(base(&[("WATCHDOG_EXPECT_BACKUPS", "maybe")]).is_err());
    assert!(base(&[("WATCHDOG_INTERVAL_SECS", "0")]).is_err());
    assert!(WatchdogConfig::from_lookup(|_| None).is_err());
    // The secrets are not in the debug output.
    let shown = format!(
        "{:?}",
        base(&[("WATCHDOG_HEARTBEAT_URL", "https://hc-ping.com/secret-uuid")]).unwrap()
    );
    assert!(!shown.contains("secret-uuid") && !shown.contains("xp_ops:x"));
}

// ---------------------------------------------------------------------------------------------
// Rounds against the database
// ---------------------------------------------------------------------------------------------

struct Rig {
    w: World,
    dog: Watchdog,
    pool: PgPool,
    email: CaptureEmail,
}

async fn rig(pool: PgPool, fallback: &[&str], backups: bool) -> Rig {
    let w = world(pool).await;
    // No notifier or worker runs here: what the world wrote counts as handled, so the queue
    // check (A14) sees only what a test puts there.
    for sql in [
        "update app.notify_outbox set status = 'done', done_at = now() where status = 'pending'",
        "update app.jobs set status = 'cancelled', finished_at = now() where status = 'queued'",
        "update app.sales_jobs set status = 'succeeded', finished_at = now() where status = 'queued'",
    ] {
        sqlx::query(sql).execute(&w.h.db.admin).await.unwrap();
    }
    let email = CaptureEmail::new();
    let dog = Watchdog::new(
        ORIGIN,
        backups,
        fallback.iter().map(|s| s.to_string()).collect(),
        Arc::new(email.clone()),
        t0(),
    );
    let ops = w.h.db.ops_pool().await.unwrap();
    Rig {
        w,
        dog,
        pool: ops,
        email,
    }
}

fn observed(site: SiteProbe) -> Observed {
    Observed {
        site: Some(site),
        tls_not_after: None,
        docker_disk: Some((50 * GIB, 100 * GIB)),
    }
}

async fn outbox(r: &Rig) -> Vec<(String, String, String)> {
    sqlx::query_as(
        "select action, data ->> 'title', data ->> 'detail' from app.notify_outbox \
         where source = 'alert' order by at, id",
    )
    .fetch_all(&r.w.h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_round_records_the_checks_for_the_system_page(pool: PgPool) {
    let mut r = rig(pool, &[], false).await;
    let rep = r.dog.tick(&r.pool, &observed(up()), t0()).await;
    assert!(rep.db_ok);
    assert_eq!((rep.raised, rep.fallback), (0, 0));
    let rows: Vec<(String, bool)> =
        sqlx::query_as("select kind, ok from app.ops_checks order by kind")
            .fetch_all(&r.w.h.db.admin)
            .await
            .unwrap();
    let kinds: Vec<&str> = rows.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        kinds,
        vec![
            "database", "disk", "jobs", "notifier", "site", "tls", "watchdog"
        ]
    );
    assert!(rows.iter().all(|(_, ok)| *ok));
    // The Docker disk is sampled.
    let n: i64 = sqlx::query_scalar("select count(*) from app.ops_samples where name = 'docker'")
        .fetch_one(&r.w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn alerts_go_through_plan_7_and_dedupe_one_per_window(pool: PgPool) {
    let mut r = rig(pool, &[], false).await;
    // Two failed rounds: SiteDown, once.
    r.dog.tick(&r.pool, &observed(down()), t0()).await;
    let second = r
        .dog
        .tick(&r.pool, &observed(down()), t0() + Duration::minutes(1))
        .await;
    assert_eq!(second.raised, 1);
    // Every further minute in the same 30-minute bucket is the same alert: no new row.
    for m in 2..6 {
        let rep = r
            .dog
            .tick(&r.pool, &observed(down()), t0() + Duration::minutes(m))
            .await;
        assert_eq!(rep.raised, 0, "minute {m}");
    }
    let rows = outbox(&r).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0].0, "site_down");
    assert!(rows[0].2.contains("/settings/health/system"));
    // The page's row says the site is down.
    let (ok, detail): (bool, String) =
        sqlx::query_as("select ok, detail from app.ops_checks where kind = 'site'")
            .fetch_one(&r.w.h.db.admin)
            .await
            .unwrap();
    assert!(!ok);
    assert!(detail.contains("down since"));
    // Back: one recovery alert.
    let back = r
        .dog
        .tick(&r.pool, &observed(up()), t0() + Duration::minutes(7))
        .await;
    assert_eq!(back.raised, 1);
    assert_eq!(outbox(&r).await.last().unwrap().0, "site_recovered");
    // Half an hour of outage later, the repeat is a new alert (a new bucket).
    r.dog
        .tick(&r.pool, &observed(down()), t0() + Duration::minutes(50))
        .await;
    let again = r
        .dog
        .tick(&r.pool, &observed(down()), t0() + Duration::minutes(51))
        .await;
    assert_eq!(again.raised, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_restart_does_not_repeat_what_was_already_alerted(pool: PgPool) {
    let mut r = rig(pool, &[], false).await;
    let obs = Observed {
        docker_disk: Some((3 * GIB, 100 * GIB)),
        ..observed(up())
    };
    assert_eq!(r.dog.tick(&r.pool, &obs, t0()).await.raised, 1);
    // A new process (the table survives it): the same condition raises nothing.
    let mut again = Watchdog::new(ORIGIN, false, vec![], Arc::new(CaptureEmail::new()), t0());
    assert_eq!(
        again
            .tick(&r.pool, &obs, t0() + Duration::minutes(1))
            .await
            .raised,
        0
    );
    assert_eq!(outbox(&r).await.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn backups_and_archive_are_checked_only_when_expected(pool: PgPool) {
    let mut off = rig(pool, &[], false).await;
    off.dog
        .tick(&off.pool, &observed(up()), t0() + Duration::days(3))
        .await;
    assert!(outbox(&off).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn missing_backup_alerts_a_day_after_the_watchdog_first_ran(pool: PgPool) {
    let mut r = rig(pool, &[], true).await;
    r.dog.tick(&r.pool, &observed(up()), t0()).await;
    assert!(outbox(&r).await.is_empty(), "day zero is quiet");
    // The test server archives nothing (archive_mode off): only the dump and base are missing.
    let rep = r
        .dog
        .tick(&r.pool, &observed(up()), t0() + Duration::hours(27))
        .await;
    assert_eq!(rep.raised, 2);
    let kinds: Vec<String> = outbox(&r).await.into_iter().map(|r| r.0).collect();
    assert_eq!(kinds, vec!["backup_missing", "backup_missing"]);
    // A good dump and base backup recorded: quiet again the next day. The runs are dated on
    // the test's clock (`ops_record_backup` stamps `now()`), an hour before the tick, which
    // falls on the next IST day: a missing backup would raise again there.
    let next_day = t0() + Duration::hours(51);
    for k in ["dump", "base"] {
        sqlx::query("select app.ops_record_backup($1, true, 10, 'x')")
            .bind(k)
            .execute(&r.w.h.db.admin)
            .await
            .unwrap();
    }
    sqlx::query("update app.ops_backup_runs set at = $1")
        .bind(next_day - Duration::hours(1))
        .execute(&r.w.h.db.admin)
        .await
        .unwrap();
    let rep = r.dog.tick(&r.pool, &observed(up()), next_day).await;
    assert_eq!(rep.raised, 0);
}

async fn insert_records(w: &World, n: i64, note: &str) {
    let now = w.h.clock.now();
    for i in 0..n {
        sqlx::query(
            "insert into app.on_behalf_records              (studio_id, project_id, subject_kind, subject_id, via, agreed_on, note, recorded_by, recorded_at)              values ($1, $2, 'plan_confirmation', $3, 'call', $4, $5, $6, $7)",
        )
        .bind(w.h.studio.id.as_uuid())
        .bind(w.p1.as_uuid())
        .bind(Uuid::now_v7())
        .bind(NaiveDate::from_ymd_opt(2026, 11, 30).unwrap())
        .bind(note)
        .bind(w.lena.as_uuid())
        .bind(now - Duration::seconds(30 + i))
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bursts_link_prefilters_audit_and_the_text_has_no_notes(pool: PgPool) {
    let mut r = rig(pool, &["owner@example.com"], false).await;
    let sentinel = "SENTINEL-agreement-note-4711";
    insert_records(&r.w, i64::from(BURST_THRESHOLD), sentinel).await;
    let now = r.w.h.clock.now();
    let rep = r.dog.tick(&r.pool, &observed(up()), now).await;
    assert_eq!(rep.raised, 1);
    let rows = outbox(&r).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, "many_decisions_recorded");
    // The link opens the audit log filtered to this recorder's recordings.
    assert!(
        rows[0].2.contains(&format!(
            "{ORIGIN}/settings/audit?recorded=1&actor={}&from=",
            r.w.lena
        )),
        "{}",
        rows[0].2
    );
    // The note never reaches an alert (outbox), the log line or the fallback.
    let all = format!("{rows:?}");
    assert!(!all.contains(sentinel));
    assert!(r.email.sent().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_sign_in_lockout_row_is_raised_even_when_the_api_failed_to(pool: PgPool) {
    let mut r = rig(pool, &[], false).await;
    let now = r.w.h.clock.now();
    sqlx::query(
        "insert into app.ops_sign_in_alerts (studio_id, user_id, day, failures, at) \
         values ($1, $2, '2026-12-01', 20, $3)",
    )
    .bind(r.w.h.studio.id.as_uuid())
    .bind(r.w.riya.as_uuid())
    .bind(now - Duration::minutes(2))
    .execute(&r.w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(r.dog.tick(&r.pool, &observed(up()), now).await.raised, 1);
    let rows = outbox(&r).await;
    assert_eq!(rows[0].0, "many_sign_in_failures");
    assert!(
        rows[0]
            .2
            .contains(&format!("/settings/people/{}/data", r.w.riya))
    );
    assert!(!rows[0].2.contains('@'), "no contact in the text");
    // The API raised it too, with the same key: still one alert.
    let rep = r
        .dog
        .tick(&r.pool, &observed(up()), now + Duration::minutes(1))
        .await;
    assert_eq!(rep.raised, 0);
    assert_eq!(outbox(&r).await.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dead_jobs_are_reported_once_a_day(pool: PgPool) {
    let mut r = rig(pool, &[], false).await;
    let now = fixed_now();
    sqlx::query(
        "insert into app.jobs (studio_id, kind, idempotency_key, run_after, max_attempts, status, attempts, \
           created_at, updated_at, finished_at) \
         values ($1, 'expire_uploads', 'dead-1', $2, 3, 'dead', 3, $2, $2, $2)",
    )
    .bind(r.w.h.studio.id.as_uuid())
    .bind(now - Duration::minutes(5))
    .execute(&r.w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(r.dog.tick(&r.pool, &observed(up()), now).await.raised, 1);
    assert_eq!(
        r.dog
            .tick(&r.pool, &observed(up()), now + Duration::minutes(1))
            .await
            .raised,
        0
    );
    assert_eq!(outbox(&r).await[0].0, "jobs_dead");
}

/// A14: a dead sales job and a sales job waiting 45 minutes both alert, once, and the System
/// page's "jobs" line says so.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dead_sales_jobs_and_a_stuck_queue_are_reported(pool: PgPool) {
    let mut r = rig(pool, &[], false).await;
    // A fixed instant: the ticks below stay in one hour and one IST day whenever the test runs.
    let now = fixed_now();
    assert_eq!(r.dog.tick(&r.pool, &observed(up()), now).await.raised, 0);
    sqlx::query(
        "insert into app.sales_jobs (studio_id, kind, idempotency_key, status, run_after, attempts, \
           created_at, updated_at, finished_at) values \
         ($1, 'day.hand_out', 'dead-1', 'dead', $2, 4, $2, $2, $2), \
         ($1, 'reminders.send', 'late-1', 'queued', $2 - interval '45 minutes', 0, $2, $2, null)",
    )
    .bind(r.w.h.studio.id.as_uuid())
    .bind(now)
    .execute(&r.w.h.db.admin)
    .await
    .unwrap();
    let later = now + Duration::minutes(1);
    assert_eq!(r.dog.tick(&r.pool, &observed(up()), later).await.raised, 2);
    assert_eq!(
        r.dog
            .tick(&r.pool, &observed(up()), later + Duration::minutes(1))
            .await
            .raised,
        0,
        "deduped"
    );
    let kinds: Vec<String> = outbox(&r).await.into_iter().map(|(k, _, _)| k).collect();
    assert!(kinds.contains(&"jobs_dead".to_string()), "{kinds:?}");
    assert!(kinds.contains(&"queue_stuck".to_string()), "{kinds:?}");
    let (ok, detail): (bool, String) =
        sqlx::query_as("select ok, detail from app.ops_checks where kind = 'jobs'")
            .fetch_one(&r.w.h.db.admin)
            .await
            .unwrap();
    assert!(!ok);
    assert!(detail.contains("1 sales jobs dead"), "{detail}");
    assert!(detail.contains("sales jobs: 1 waiting"), "{detail}");
    // The watchdog's own alerts waiting for the notifier are not a stuck queue (they have the
    // notifier check): two hours on, only the sales job is still late.
    let mut c = r.pool.acquire().await.unwrap();
    let ages = db::ops::queue_ages(&mut c, later + Duration::hours(2))
        .await
        .unwrap();
    let waiting: Vec<(&str, i64)> = ages.iter().map(|a| (a.queue.as_str(), a.waiting)).collect();
    assert_eq!(
        waiting,
        vec![
            ("media_jobs", 0),
            ("notify_outbox", 0),
            ("notify_sends", 0),
            ("sales_jobs", 1)
        ]
    );
}

// ---------------------------------------------------------------------------------------------
// The fallback email
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn alerts_reach_fallback_when_db_down(_pool: PgPool) {
    let email = CaptureEmail::new();
    let mut dog = Watchdog::new(
        ORIGIN,
        false,
        vec!["owner@example.com".into(), "second@example.com".into()],
        Arc::new(email.clone()),
        t0(),
    );
    // A pool nobody answers on: the database is down.
    let dead = watchdog::connect("postgres://xp_ops:x@127.0.0.1:1/xperienz")
        .await
        .unwrap();
    let r1 = dog.tick(&dead, &observed(down()), t0()).await;
    assert!(!r1.db_ok);
    assert_eq!(r1.fallback, 0, "one failed round is a blip");
    let r2 = dog
        .tick(&dead, &observed(down()), t0() + Duration::minutes(1))
        .await;
    // Site down and database down, each to both addresses.
    assert_eq!(r2.fallback, 4);
    let sent = email.sent();
    assert_eq!(sent.len(), 4);
    assert!(
        sent.iter()
            .any(|m| m.to == "owner@example.com" && m.subject == "[Xperienz] The site is down")
    );
    assert!(
        sent.iter()
            .any(|m| m.subject == "[Xperienz] The database does not answer")
    );
    assert!(sent[0].text.contains("sent directly by the watchdog"));
    // Within the window the same alerts are not sent again (in-memory dedupe).
    let r3 = dog
        .tick(&dead, &observed(down()), t0() + Duration::minutes(2))
        .await;
    assert_eq!(r3.fallback, 0);
    assert_eq!(email.sent().len(), 4);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn without_fallback_addresses_nothing_is_sent_and_nothing_breaks(_pool: PgPool) {
    let email = CaptureEmail::new();
    let mut dog = Watchdog::new(ORIGIN, false, vec![], Arc::new(email.clone()), t0());
    let dead = watchdog::connect("postgres://xp_ops:x@127.0.0.1:1/xperienz")
        .await
        .unwrap();
    for m in 0..3 {
        let rep = dog
            .tick(&dead, &observed(down()), t0() + Duration::minutes(m))
            .await;
        assert_eq!(rep.fallback, 0);
    }
    assert!(email.sent().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_stalled_notifier_gets_a_direct_email(pool: PgPool) {
    let mut r = rig(pool, &["owner@example.com"], false).await;
    // An alert raised, and nobody sends it.
    r.dog.tick(&r.pool, &observed(down()), t0()).await;
    r.dog
        .tick(&r.pool, &observed(down()), t0() + Duration::minutes(1))
        .await;
    assert!(
        r.email.sent().is_empty(),
        "the notifier has had no time to fail yet"
    );
    let rep = r
        .dog
        .tick(&r.pool, &observed(down()), t0() + Duration::minutes(6))
        .await;
    assert_eq!(rep.fallback, 1);
    let sent = r.email.sent();
    assert_eq!(sent[0].subject, "[Xperienz] Alerts are not being sent");
    assert!(sent[0].text.contains("The site is down"));
    assert!(sent[0].text.contains("notification service"));
    // Once per window.
    let rep = r
        .dog
        .tick(&r.pool, &observed(down()), t0() + Duration::minutes(7))
        .await;
    assert_eq!(rep.fallback, 0);
    // The notifier catches up: the check is healthy again.
    sqlx::query("update app.notify_outbox set status = 'done', done_at = now()")
        .execute(&r.w.h.db.admin)
        .await
        .unwrap();
    r.dog
        .tick(&r.pool, &observed(up()), t0() + Duration::minutes(8))
        .await;
    let ok: bool = sqlx::query_scalar("select ok from app.ops_checks where kind = 'notifier'")
        .fetch_one(&r.w.h.db.admin)
        .await
        .unwrap();
    assert!(ok);
}

#[tokio::test]
async fn fallback_email_text_and_dedupe_window() {
    let email = CaptureEmail::new();
    let mut f = sink::Fallback::new(vec!["a@x.com".into()], Arc::new(email.clone()));
    assert!(f.is_configured());
    let d = api::abuse::AdminAlertDraft {
        kind: "DiskFull",
        dedupe_key: "disk_full:docker:2026-12-02T06".into(),
        count: 1,
        title: "Disk almost full: docker".into(),
        detail: "docker: 1.0 GiB free".into(),
    };
    assert_eq!(f.send(&d, sink::Why::DatabaseDown, t0()).await, 1);
    assert_eq!(
        f.send(&d, sink::Why::DatabaseDown, t0() + Duration::hours(5))
            .await,
        0
    );
    assert_eq!(
        f.send(&d, sink::Why::DatabaseDown, t0() + Duration::hours(7))
            .await,
        1
    );
    let m = &email.sent()[0];
    assert_eq!(m.subject, "[Xperienz] Disk almost full: docker");
    assert!(
        m.text
            .starts_with("Disk almost full: docker\n\ndocker: 1.0 GiB free")
    );
    assert_eq!(
        sink::parse_recipients(" a@x.com,b@y.com ;bad, c d@z.com"),
        vec!["a@x.com", "b@y.com"]
    );
}
