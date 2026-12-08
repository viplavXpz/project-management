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
