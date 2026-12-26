//! Sales CRM Wave 0 Task 3: the sales job runner (`api::sales_jobs`).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use api::sales_jobs::{BoxFuture, Handler, JobError, run_once};
use chrono::{DateTime, Duration, Utc};
use db::sales::jobs::JobCtx;
use db::sales::with_system;
use domain::clock::Clock;
use sqlx::PgPool;

use crate::common::*;

/// Runs per job kind (tests run in parallel; each uses its own kinds).
static RUNS: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
static SLOW: AtomicUsize = AtomicUsize::new(0);

fn bump(kind: &str) {
    let mut g = RUNS.lock().unwrap();
    *g.get_or_insert_with(HashMap::new)
        .entry(kind.to_string())
        .or_default() += 1;
}

fn runs(kind: &str) -> usize {
    RUNS.lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(kind).copied())
        .unwrap_or(0)
}

fn ok_once(_: api::AppState, _: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async {
        bump("test.ok_once");
        Ok(())
    })
}

fn ok_other(_: api::AppState, _: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async {
        bump("test.ok_other");
        Ok(())
    })
}

fn always_retry(_: api::AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        bump("test.always_retry");
        Err(JobError::Retry(format!("attempt {}", ctx.attempt)))
    })
}

fn panics(_: api::AppState, _: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async {
        bump("test.panics");
        panic!("boom");
    })
}

fn slow_race(_: api::AppState, _: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async {
        bump("test.race");
        SLOW.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        Ok(())
    })
}

fn lost(_: api::AppState, _: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async {
        bump("test.lost");
        Ok(())
    })
}

// Its own kind, so its run count is not shared with the re-claim test running beside it.
fn lost_last(_: api::AppState, _: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async {
        bump("test.lost_last");
        Ok(())
    })
}

fn handlers() -> Vec<(&'static str, Handler)> {
    vec![
        ("test.ok_once", ok_once as Handler),
        ("test.ok_other", ok_other as Handler),
        ("test.always_retry", always_retry as Handler),
        ("test.panics", panics as Handler),
        ("test.race", slow_race as Handler),
        ("test.lost", lost as Handler),
    ]
}

async fn enqueue(h: &Harness, kind: &str, key: &str, at: DateTime<Utc>) {
    with_system(&h.state.db, h.studio.id, async |c| {
        db::sales::jobs::enqueue(c, h.studio.id, kind, &serde_json::json!({"n": 1}), key, at).await
    })
    .await
    .unwrap();
}

async fn job(h: &Harness, key: &str) -> (String, i32, DateTime<Utc>, Option<String>) {
    sqlx::query_as(
        "select status, attempts, run_after, last_error from app.sales_jobs where idempotency_key = $1",
    )
    .bind(key)
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_job_runs_once_and_succeeds(pool: PgPool) {
    let h = harness(pool).await;
    let now = h.clock.now();
    enqueue(&h, "test.ok_once", "ok-1", now).await;
    assert_eq!(run_once(&h.state, &handlers(), 2).await, 1);
    assert_eq!(runs("test.ok_once"), 1);
    assert_eq!(job(&h, "ok-1").await.0, "succeeded");
    assert_eq!(run_once(&h.state, &handlers(), 2).await, 0);
    assert_eq!(runs("test.ok_once"), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_same_idempotency_key_enqueues_once(pool: PgPool) {
    let h = harness(pool).await;
    let now = h.clock.now();
    enqueue(&h, "test.ok_other", "same", now).await;
    enqueue(&h, "test.ok_other", "same", now + Duration::hours(1)).await;
    let n: i64 = sqlx::query_scalar("select count(*) from app.sales_jobs")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(job(&h, "same").await.2, now, "the first enqueue stands");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_job_not_yet_due_waits(pool: PgPool) {
    let h = harness(pool).await;
    let now = h.clock.now();
    enqueue(&h, "test.ok_other", "later", now + Duration::minutes(5)).await;
    assert_eq!(run_once(&h.state, &handlers(), 2).await, 0);
    h.clock.set(now + Duration::minutes(5));
    assert_eq!(run_once(&h.state, &handlers(), 2).await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn retry_backs_off_then_goes_dead(pool: PgPool) {
    let h = harness(pool).await;
    let t = h.clock.now();
    enqueue(&h, "test.always_retry", "retry", t).await;
    let mut at = t;
    for (attempt, wait) in [
        (1, Duration::seconds(30)),
        (2, Duration::minutes(2)),
        (3, Duration::minutes(8)),
    ] {
        h.clock.set(at);
        assert_eq!(run_once(&h.state, &handlers(), 1).await, 1);
        let (status, attempts, run_after, error) = job(&h, "retry").await;
        assert_eq!((status.as_str(), attempts), ("queued", attempt));
        assert_eq!(run_after, at + wait, "attempt {attempt}");
        assert_eq!(
            error.as_deref(),
            Some(format!("attempt {attempt}").as_str())
        );
        // Not before it is due.
        h.clock.set(run_after - Duration::seconds(1));
        assert_eq!(run_once(&h.state, &handlers(), 1).await, 0);
        at = run_after;
    }
    h.clock.set(at);
    assert_eq!(run_once(&h.state, &handlers(), 1).await, 1);
    let (status, attempts, ..) = job(&h, "retry").await;
    assert_eq!((status.as_str(), attempts), ("dead", 4));
    h.clock.set(at + Duration::hours(1));
    assert_eq!(run_once(&h.state, &handlers(), 1).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_panic_is_a_retry_and_the_loop_goes_on(pool: PgPool) {
    let h = harness(pool).await;
    let now = h.clock.now();
    enqueue(&h, "test.panics", "boom", now).await;
    enqueue(&h, "test.ok_other", "after-boom", now).await;
    assert_eq!(run_once(&h.state, &handlers(), 2).await, 2);
    let (status, attempts, _, error) = job(&h, "boom").await;
    assert_eq!((status.as_str(), attempts), ("queued", 1));
    assert!(error.unwrap().contains("ended early"));
    assert_eq!(job(&h, "after-boom").await.0, "succeeded");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lost_lease_is_claimed_again(pool: PgPool) {
    let h = harness(pool).await;
    let now = h.clock.now();
    enqueue(&h, "test.lost", "lost", now).await;
    // Another instance claimed it and died.
    let mut c = h.state.db.acquire().await.unwrap();
    let claimed = db::sales::jobs::claim(&mut c, now, api::sales_jobs::LEASE_SECS)
        .await
        .unwrap()
        .unwrap();
    drop(c);
    assert_eq!(claimed.kind, "test.lost");
    assert_eq!(
        run_once(&h.state, &handlers(), 1).await,
        0,
        "the lease still holds"
    );
    h.clock.set(now + Duration::minutes(7));
    assert_eq!(run_once(&h.state, &handlers(), 1).await, 1);
    assert_eq!(runs("test.lost"), 1);
    let (status, attempts, ..) = job(&h, "lost").await;
    assert_eq!(
        (status.as_str(), attempts),
        ("succeeded", 1),
        "the lost run counts"
    );
    // The dead instance's late finish is refused (fenced by the token).
    let mut c = h.state.db.acquire().await.unwrap();
    let late = db::sales::jobs::finish(
        &mut c,
        &claimed,
        &db::sales::jobs::Outcome::Dead {
            error: "late".into(),
        },
        now + Duration::minutes(8),
    )
    .await
    .unwrap();
    assert_eq!(late, None);
    assert_eq!(job(&h, "lost").await.0, "succeeded");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_runners_never_run_the_same_job(pool: PgPool) {
    let h = harness(pool).await;
    let now = h.clock.now();
    enqueue(&h, "test.race", "race", now).await;
    let hs = handlers();
    let (a, b) = tokio::join!(run_once(&h.state, &hs, 2), run_once(&h.state, &hs, 2));
    assert_eq!(a + b, 1);
    assert_eq!(runs("test.race"), 1);
    assert_eq!(job(&h, "race").await.0, "succeeded");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unknown_kind_goes_dead_with_a_reason(pool: PgPool) {
    let h = harness(pool).await;
    let now = h.clock.now();
    enqueue(&h, "test.nobody", "nobody", now).await;
    assert_eq!(run_once(&h.state, &handlers(), 1).await, 1);
    let (status, _, _, error) = job(&h, "nobody").await;
    assert_eq!(status, "dead");
    assert_eq!(error.as_deref(), Some("unknown job kind test.nobody"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_cannot_touch_the_job_table(pool: PgPool) {
    let h = harness(pool).await;
    let rep = h
        .studio
        .sales_staff("Ravi", "ravi@xperie.nz", h.roles.sales_rep)
        .await
        .unwrap();
    let res = db::tx::with_user(&h.state.db, rep, async |c| {
        sqlx::query(
            "insert into app.sales_jobs (studio_id, kind, idempotency_key, run_after, created_at, updated_at) \
             values ($1, 'x.y', 'k', now(), now(), now())",
        )
        .bind(h.studio.id.as_uuid())
        .execute(&mut *c)
        .await
    })
    .await;
    assert!(res.is_err());
    // A rep may enqueue through the function in their own context (a lane's request handler).
    db::tx::with_user(&h.state.db, rep, async |c| {
        db::sales::jobs::enqueue(
            c,
            h.studio.id,
            "test.ok_other",
            &serde_json::json!({}),
            "by-rep",
            h.clock.now(),
        )
        .await
    })
    .await
    .unwrap();
    let n: i64 = db::tx::with_user(&h.state.db, rep, async |c| {
        sqlx::query_scalar("select count(*) from app.sales_jobs")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(n, 0, "a rep does not read the queue");
}

// ---------------------------------------------------------------- Wave 0 review fix round (I5)

/// A handler that panics before it even returns its future.
fn panics_at_once(_: api::AppState, _: JobCtx) -> BoxFuture<Result<(), JobError>> {
    bump("test.panics_at_once");
    panic!("boom before the future");
}

/// The clock the slow-retry handler moves (set by its test).
static MOVED_CLOCK: Mutex<Option<std::sync::Arc<domain::clock::FixedClock>>> = Mutex::new(None);

fn retry_after_ten_minutes(_: api::AppState, _: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async {
        let clock = MOVED_CLOCK.lock().unwrap().clone().unwrap();
        clock.set(clock.now() + Duration::minutes(10));
        Err(JobError::Retry("provider hung".into()))
    })
}

fn slow_slot(_: api::AppState, _: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async {
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        bump("test.slow_slot");
        Ok(())
    })
}

fn quick_slot(_: api::AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        assert_eq!(ctx.kind, "test.quick_slot");
        bump("test.quick_slot");
        // The slow job must still be running when the third job runs.
        if runs("test.quick_slot") == 2 {
            assert_eq!(
                runs("test.slow_slot"),
                0,
                "a free slot waited for the slow job"
            );
        }
        Ok(())
    })
}

fn more_handlers() -> Vec<(&'static str, Handler)> {
    let mut all = handlers();
    all.extend([
        ("test.panics_at_once", panics_at_once as Handler),
        ("test.retry_slowly", retry_after_ten_minutes as Handler),
        ("test.slow_slot", slow_slot as Handler),
        ("test.quick_slot", quick_slot as Handler),
        ("test.lost_last", lost_last as Handler),
    ]);
    all
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_panic_before_the_future_is_a_retry(pool: PgPool) {
    let h = harness(pool).await;
    enqueue(&h, "test.panics_at_once", "sync-boom", h.clock.now()).await;
    assert_eq!(run_once(&h.state, &more_handlers(), 1).await, 1);
    let (status, attempts, run_after, error) = job(&h, "sync-boom").await;
    assert_eq!((status.as_str(), attempts), ("queued", 1));
    assert_eq!(run_after, h.clock.now() + Duration::seconds(30));
    assert!(error.unwrap().contains("ended early"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lost_lease_out_of_attempts_goes_dead(pool: PgPool) {
    let h = harness(pool).await;
    let now = h.clock.now();
    enqueue(&h, "test.lost_last", "lost-last", now).await;
    sqlx::query("update app.sales_jobs set attempts = 3 where idempotency_key = 'lost-last'")
        .execute(&h.db.admin)
        .await
        .unwrap();
    let mut c = h.state.db.acquire().await.unwrap();
    db::sales::jobs::claim(&mut c, now, api::sales_jobs::LEASE_SECS)
        .await
        .unwrap()
        .unwrap();
    drop(c);
    h.clock.set(now + Duration::minutes(7));
    let before = runs("test.lost_last");
    run_once(&h.state, &more_handlers(), 1).await;
    assert_eq!(
        runs("test.lost_last"),
        before,
        "a job out of attempts is not run again"
    );
    let (status, attempts, _, error) = job(&h, "lost-last").await;
    assert_eq!((status.as_str(), attempts), ("dead", 4));
    assert!(error.unwrap().contains("lease"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn back_off_counts_from_the_end_of_the_run(pool: PgPool) {
    let h = harness(pool).await;
    *MOVED_CLOCK.lock().unwrap() = Some(h.clock.clone());
    let start = h.clock.now();
    enqueue(&h, "test.retry_slowly", "slow-retry", start).await;
    assert_eq!(run_once(&h.state, &more_handlers(), 1).await, 1);
    let (status, _, run_after, _) = job(&h, "slow-retry").await;
    assert_eq!(status, "queued");
    assert_eq!(
        run_after,
        start + Duration::minutes(10) + Duration::seconds(30)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_pool_takes_a_job_when_a_slot_frees(pool: PgPool) {
    let h = harness(pool).await;
    let now = h.clock.now();
    enqueue(&h, "test.slow_slot", "slot-slow", now).await;
    enqueue(
        &h,
        "test.quick_slot",
        "slot-quick-1",
        now + Duration::seconds(1),
    )
    .await;
    let handlers = std::sync::Arc::new(more_handlers());
    let mut pool = api::sales_jobs::Pool::new(2);
    h.clock.set(now + Duration::seconds(1));
    assert_eq!(pool.fill(&h.state, &handlers).await, 2);
    // The quick one finishes; a new job arrives while the slow one still runs.
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    enqueue(&h, "test.quick_slot", "slot-quick-2", now).await;
    assert_eq!(
        pool.fill(&h.state, &handlers).await,
        1,
        "the free slot is filled at once"
    );
    pool.wait_all().await;
    assert_eq!(runs("test.quick_slot"), 2);
    assert_eq!(runs("test.slow_slot"), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn periodic_jobs_are_ensured_once_per_period(pool: PgPool) {
    use api::sales_jobs::{Periodic, ensure_periodic};
    let h = harness(pool).await;
    let every = [Periodic {
        kind: "test.ok_other",
        every: Duration::hours(1),
    }];
    let t0 = h.clock.now();
    ensure_periodic(&h.state, &every, t0).await.unwrap();
    ensure_periodic(&h.state, &every, t0 + Duration::minutes(20))
        .await
        .unwrap();
    let n: i64 =
        sqlx::query_scalar("select count(*) from app.sales_jobs where kind = 'test.ok_other'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(n, 1, "one job per period");
    ensure_periodic(&h.state, &every, t0 + Duration::minutes(61))
        .await
        .unwrap();
    let n: i64 =
        sqlx::query_scalar("select count(*) from app.sales_jobs where kind = 'test.ok_other'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        n, 2,
        "the next period gets its own job, even if the last one died"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn finished_jobs_are_purged_after_a_while(pool: PgPool) {
    let h = harness(pool).await;
    let now = h.clock.now();
    enqueue(&h, "test.ok_other", "old-done", now).await;
    assert_eq!(run_once(&h.state, &handlers(), 1).await, 1);
    enqueue(&h, "test.nobody", "old-dead", now).await;
    assert_eq!(run_once(&h.state, &handlers(), 1).await, 1);
    enqueue(
        &h,
        "test.ok_other",
        "still-queued",
        now + Duration::days(60),
    )
    .await;
    let gone = api::sales_jobs::purge(&h.state, now + Duration::days(8))
        .await
        .unwrap();
    assert_eq!(gone, 1, "succeeded jobs go after 7 days");
    let gone = api::sales_jobs::purge(&h.state, now + Duration::days(31))
        .await
        .unwrap();
    assert_eq!(gone, 1, "dead jobs go after 30 days");
    let left: i64 = sqlx::query_scalar("select count(*) from app.sales_jobs")
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(left, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn enqueue_says_whether_it_added(pool: PgPool) {
    let h = harness(pool).await;
    let added = with_system(&h.state.db, h.studio.id, async |c| {
        let a = db::sales::jobs::enqueue(
            c,
            h.studio.id,
            "test.ok_other",
            &serde_json::json!({}),
            "k",
            h.clock.now(),
        )
        .await?;
        let b = db::sales::jobs::enqueue(
            c,
            h.studio.id,
            "test.ok_other",
            &serde_json::json!({}),
            "k",
            h.clock.now(),
        )
        .await?;
        Ok::<_, sqlx::Error>((a, b))
    })
    .await
    .unwrap();
    assert_eq!(added, (true, false));
}

// ---------------------------------------------------------------- Audit of 23 Dec (A15)

/// Holds each mailbox check until the test lets it finish (`MAIL_GATE.notify_one()`), so it is
/// still running while the pool is filled again however slow the runner is. A 300 ms sleep
/// here flaked when the enqueues and the second fill took longer than that (round-2 tc #12).
static MAIL_GATE: std::sync::LazyLock<tokio::sync::Notify> =
    std::sync::LazyLock::new(tokio::sync::Notify::new);

/// Stands in for the mailbox check: runs until the test releases it.
fn slow_mail(_: api::AppState, ctx: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async move {
        assert_eq!(ctx.kind, api::sales_jobs::google::MAILBOX_CHECK);
        MAIL_GATE.notified().await;
        bump("test.slow_mail");
        Ok(())
    })
}

fn beside_mail(_: api::AppState, _: JobCtx) -> BoxFuture<Result<(), JobError>> {
    Box::pin(async {
        bump("test.beside_mail");
        Ok(())
    })
}

/// The mailbox check runs in a lane of its own: never more than one at a time, never in a
/// general slot, so the morning hand-out, reminders and call sync always have both of theirs.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_mailbox_check_has_its_own_slot(pool: PgPool) {
    use api::sales_jobs::google::MAILBOX_CHECK;
    let h = harness(pool).await;
    let now = h.clock.now();
    enqueue(&h, MAILBOX_CHECK, "mail-1", now).await;
    enqueue(&h, MAILBOX_CHECK, "mail-2", now).await;
    let handlers = std::sync::Arc::new(vec![
        (MAILBOX_CHECK, slow_mail as Handler),
        ("test.beside_mail", beside_mail as Handler),
    ]);
    let mut pool = api::sales_jobs::Pool::new(2);
    assert_eq!(
        pool.fill(&h.state, &handlers).await,
        1,
        "two mailbox checks due: one runs, the general slots stay free"
    );
    enqueue(&h, "test.beside_mail", "beside-1", now).await;
    enqueue(&h, "test.beside_mail", "beside-2", now).await;
    assert_eq!(
        pool.fill(&h.state, &handlers).await,
        2,
        "both general slots are free while the mailbox check runs"
    );
    assert_eq!(pool.busy(), 3);
    assert!(pool.full());
    assert_eq!(
        runs("test.slow_mail"),
        0,
        "the mailbox check is still running"
    );
    assert_eq!(job(&h, "mail-2").await.0, "queued", "never two at a time");
    // Let the first mailbox check finish; the second is claimed only once the lane is free.
    MAIL_GATE.notify_one();
    pool.wait_all().await;
    assert_eq!(runs("test.beside_mail"), 2);
    assert_eq!(runs("test.slow_mail"), 1);
    assert_eq!(job(&h, "mail-2").await.0, "queued");
    assert_eq!(pool.fill(&h.state, &handlers).await, 1);
    MAIL_GATE.notify_one();
    pool.wait_all().await;
    assert_eq!(runs("test.slow_mail"), 2);
}

/// The periodic mailbox check (every 3 minutes) is not queued again while one is queued or
/// running; the next period's check is queued once it has finished.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_mailbox_check_is_never_queued_behind_itself(pool: PgPool) {
    use api::sales_jobs::google::{MAILBOX_CHECK, periodic};
    use api::sales_jobs::{MAIL_KINDS, ensure_periodic};
    let h = harness(pool).await;
    let count = || async {
        sqlx::query_scalar::<_, i64>("select count(*) from app.sales_jobs where kind = $1")
            .bind(MAILBOX_CHECK)
            .fetch_one(&h.db.admin)
            .await
            .unwrap()
    };
    let t0 = h.clock.now();
    ensure_periodic(&h.state, &periodic(), t0).await.unwrap();
    assert_eq!(count().await, 1);
    ensure_periodic(&h.state, &periodic(), t0 + Duration::minutes(3))
        .await
        .unwrap();
    assert_eq!(count().await, 1, "the first still waits: no second one");
    // It runs (claimed in the mail lane) for longer than a period.
    let mut tx = h.state.db.begin().await.unwrap();
    let claimed = db::sales::jobs::claim_lane(
        &mut tx,
        t0 + Duration::minutes(3),
        360,
        db::sales::jobs::Lane {
            kinds: MAIL_KINDS,
            only: true,
        },
    )
    .await
    .unwrap()
    .expect("the mailbox check is due");
    tx.commit().await.unwrap();
    assert_eq!(claimed.kind, MAILBOX_CHECK);
    ensure_periodic(&h.state, &periodic(), t0 + Duration::minutes(6))
        .await
        .unwrap();
    assert_eq!(count().await, 1, "it still runs: no second one");
    // The general lane never takes it.
    let mut tx = h.state.db.begin().await.unwrap();
    enqueue(&h, MAILBOX_CHECK, "mail-by-hand", t0).await;
    let general = db::sales::jobs::claim_lane(
        &mut tx,
        t0 + Duration::minutes(6),
        360,
        db::sales::jobs::Lane {
            kinds: MAIL_KINDS,
            only: false,
        },
    )
    .await
    .unwrap();
    tx.rollback().await.unwrap();
    assert!(general.is_none(), "{general:?}");
    sqlx::query("delete from app.sales_jobs where idempotency_key = 'mail-by-hand'")
        .execute(&h.db.admin)
        .await
        .unwrap();
    // Finished: the next period's check is queued.
    sqlx::query(
        "update app.sales_jobs set status = 'succeeded', lease_token = null, \
         lease_expires_at = null, finished_at = now() where id = $1",
    )
    .bind(claimed.id)
    .execute(&h.db.admin)
    .await
    .unwrap();
    ensure_periodic(&h.state, &periodic(), t0 + Duration::minutes(9))
        .await
        .unwrap();
    assert_eq!(count().await, 2);
}

/// Claim the one due job as a runner would (the lease it then holds is what a stop gives back).
async fn claim_due(h: &Harness, now: DateTime<Utc>) -> db::sales::jobs::ClaimedJob {
    let mut c = h.state.db.acquire().await.unwrap();
    db::sales::jobs::claim(&mut c, now, api::sales_jobs::LEASE_SECS)
        .await
        .unwrap()
        .expect("a job is due")
}

/// The fields of a job a give-back may change, with its lease and when it last changed.
async fn job_row(h: &Harness, key: &str) -> serde_json::Value {
    sqlx::query_scalar(
        "select jsonb_build_object('status', status, 'attempts', attempts, 'run_after', run_after, \
           'last_error', last_error, 'lease_token', lease_token, 'updated_at', updated_at, \
           'finished_at', finished_at) \
         from app.sales_jobs where idempotency_key = $1",
    )
    .bind(key)
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

/// Round 6, 9.5: a job a stop cut off ([`api::sales_jobs::give_back`]) is queued again and due
/// at once, with the attempt counted and the reason recorded. A run that recorded its outcome
/// meanwhile is left alone (fenced by its lease token), and a job cut off on its last attempt
/// goes dead, as when its lease runs out.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_job_cut_off_by_a_stop_is_due_again_now(pool: PgPool) {
    use api::sales_jobs::{CUT_OFF_BY_STOP, give_back};
    let h = harness(pool).await;
    let t0 = h.clock.now();
    enqueue(&h, "test.cut", "cut", t0 - Duration::minutes(1)).await;
    let cut = claim_due(&h, t0).await;
    assert_eq!(cut.attempts, 0);
    // The stop comes two minutes into the run.
    let stopped_at = t0 + Duration::minutes(2);
    h.clock.set(stopped_at);
    assert_eq!(give_back(&h.state, std::slice::from_ref(&cut)).await, 1);
    let (status, attempts, run_after, error) = job(&h, "cut").await;
    assert_eq!(
        (status.as_str(), attempts),
        ("queued", 1),
        "the attempt counts"
    );
    assert_eq!(run_after, stopped_at, "due now, not after a back-off");
    assert_eq!(error.as_deref(), Some(CUT_OFF_BY_STOP));
    assert!(
        job_row(&h, "cut").await["lease_token"].is_null(),
        "the lease is let go"
    );
    // The next instance takes it at once.
    let again = claim_due(&h, stopped_at).await;
    assert_eq!((again.id, again.attempts), (cut.id, 1));

    // Fenced: the second run recorded its outcome; a give-back of either lease changes nothing.
    let mut tx = h.state.db.begin().await.unwrap();
    let done = db::sales::jobs::finish(
        &mut tx,
        &again,
        &db::sales::jobs::Outcome::Succeeded,
        stopped_at + Duration::minutes(1),
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(done.as_deref(), Some("succeeded"));
    let finished = job_row(&h, "cut").await;
    h.clock.set(stopped_at + Duration::minutes(5));
    give_back(&h.state, &[again.clone(), cut.clone()]).await;
    assert_eq!(
        job_row(&h, "cut").await,
        finished,
        "a finished job is fenced"
    );

    // Cut off on its last attempt: dead, with the same reason.
    enqueue(&h, "test.cut", "cut-last", t0).await;
    sqlx::query(
        "update app.sales_jobs set attempts = max_attempts - 1 where idempotency_key = 'cut-last'",
    )
    .execute(&h.db.admin)
    .await
    .unwrap();
    let last = claim_due(&h, stopped_at + Duration::minutes(5)).await;
    assert_eq!(last.attempts, last.max_attempts - 1);
    give_back(&h.state, std::slice::from_ref(&last)).await;
    let (status, attempts, _, error) = job(&h, "cut-last").await;
    assert_eq!((status.as_str(), attempts), ("dead", last.max_attempts));
    assert_eq!(error.as_deref(), Some(CUT_OFF_BY_STOP));
}
