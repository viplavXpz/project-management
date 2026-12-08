//! STUDIO-1: a runtime pool connection must never go back to the pool inside a transaction
//! (a request cancelled mid-transaction), where `RESET app.user_id` kept postponing the server's
//! 30 s idle-in-transaction guard and the stuck transaction held locks and a pool slot.

use std::future::Future;
use std::task::Poll;
use std::time::Duration;

use db::testing::TestDb;
use db::tx::with_user;
use domain::ids::UserId;
use sqlx::{Executor, PgPool};
use uuid::Uuid;

async fn runtime_pool(db: &TestDb) -> PgPool {
    let opts = (*db.app.connect_options()).clone();
    db::pool::app_pool_options(1)
        .connect_with(opts)
        .await
        .unwrap()
}

/// `xp_app` backends of this test database left idle inside a transaction, waiting up to 5 s
/// for the pool's release work (it runs in a spawned task) to settle.
async fn stuck_backends(db: &TestDb) -> i64 {
    let mut n = 0;
    for _ in 0..50 {
        n = sqlx::query_scalar(
            "select count(*) from pg_stat_activity \
             where usename = 'xp_app' and datname = current_database() \
               and state like 'idle in transaction%'",
        )
        .fetch_one(&db.admin)
        .await
        .unwrap();
        if n == 0 {
            return 0;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    n
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_connection_returned_inside_a_transaction_is_closed(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let runtime = runtime_pool(&db).await;
    let mut conn = runtime.acquire().await.unwrap();
    let leaked: i32 = sqlx::query_scalar("select pg_backend_pid()")
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    // What a future dropped mid-`BEGIN` leaves behind: the server is in a transaction that
    // sqlx's rollback-on-drop does not know about.
    conn.execute("begin").await.unwrap();
    conn.execute("select set_config('app.user_id', 'someone', true)")
        .await
        .unwrap();
    drop(conn);

    assert_eq!(
        stuck_backends(&db).await,
        0,
        "a transaction outlived its request"
    );
    let next: i32 = sqlx::query_scalar("select pg_backend_pid()")
        .fetch_one(&runtime)
        .await
        .unwrap();
    assert_ne!(
        next, leaked,
        "the connection left in a transaction was reused"
    );
    let ctx: String =
        sqlx::query_scalar("select coalesce(current_setting('app.user_id', true), '')")
            .fetch_one(&runtime)
            .await
            .unwrap();
    assert_eq!(ctx, "");
}

/// The real cancellation, made deterministic: `BEGIN` is sent (first poll) and the future is
/// dropped before the server's answer is read. sqlx then has no transaction to roll back.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_request_cancelled_while_beginning_leaves_no_open_transaction(pool: PgPool) {
    use sqlx::Connection;
    let db = TestDb::new(pool).await.unwrap();
    let runtime = runtime_pool(&db).await;
    let mut cancelled = 0;
    for _ in 0..60 {
        let mut conn = runtime.acquire().await.unwrap();
        {
            // Polls `begin` exactly once, then drops it. (A zero timeout does not do that: its
            // timer fires on the next millisecond tick, and a fast server answers `BEGIN` first.)
            let mut begin = std::pin::pin!(conn.begin());
            let pending =
                std::future::poll_fn(|cx| Poll::Ready(begin.as_mut().poll(cx).is_pending())).await;
            if pending {
                cancelled += 1;
            }
        }
        drop(conn);
        let mut next = runtime.acquire().await.unwrap();
        assert!(
            db::pool::is_idle(&mut next).await.unwrap(),
            "a connection was reused inside a cancelled request's transaction"
        );
    }
    assert!(
        cancelled > 0,
        "no BEGIN was cancelled: the test proves nothing"
    );
    assert_eq!(stuck_backends(&db).await, 0);
}

/// A request cancelled at many different points (before, during and after `BEGIN`, mid-query)
/// never leaves a connection idle in a transaction, and the pool keeps serving.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn requests_cancelled_mid_transaction_leave_no_open_transaction(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let runtime = runtime_pool(&db).await;
    let user = UserId(Uuid::nil());
    for step in 0..40u64 {
        let work = with_user(&runtime, user, async |c| {
            sqlx::query("select pg_sleep(0.02)")
                .execute(&mut *c)
                .await?;
            sqlx::query("select 1").execute(&mut *c).await?;
            Ok::<_, sqlx::Error>(())
        });
        // From "dropped at the first poll" to "finished": a spread of cancellation points.
        let _ = tokio::time::timeout(Duration::from_micros(step * step * 25), work).await;
    }
    assert_eq!(
        stuck_backends(&db).await,
        0,
        "a cancelled request left a transaction open"
    );
    // The one-connection pool still serves a request, outside any transaction.
    let fine = with_user(&runtime, user, async |c| {
        db::pool::is_idle(&mut *c).await.map(|idle| !idle)
    })
    .await
    .unwrap();
    assert!(
        fine,
        "inside with_user the connection is in its own transaction"
    );
    let mut conn = runtime.acquire().await.unwrap();
    assert!(db::pool::is_idle(&mut conn).await.unwrap());
}

/// The server's guard ends a transaction left idle: with the pool no longer touching such a
/// connection, nothing postpones it (shortened here from 30 s).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_idle_transaction_guard_ends_a_stuck_transaction(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let runtime = runtime_pool(&db).await;
    let mut conn = runtime.acquire().await.unwrap();
    conn.execute("set idle_in_transaction_session_timeout = '300ms'")
        .await
        .unwrap();
    conn.execute("begin").await.unwrap();
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert!(
        sqlx::query("select 1").execute(&mut *conn).await.is_err(),
        "the server should have ended the idle transaction"
    );
    drop(conn);
    // The broken connection is not reused.
    let one: i32 = sqlx::query_scalar("select 1")
        .fetch_one(&runtime)
        .await
        .unwrap();
    assert_eq!(one, 1);
}

/// STUDIO-1 on the other runtime pools: the notifier, the worker and the watchdog build theirs
/// with `guarded_pool_options`; a connection that comes back inside a transaction is closed.
/// The control (plain options, what those pools used before) reuses the stuck connection, so
/// the test can tell the guard from its absence.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_runtime_pool_closes_a_connection_returned_in_a_transaction(pool: PgPool) {
    use sqlx::postgres::PgPoolOptions;
    let db = TestDb::new(pool).await.unwrap();
    for role in ["xp_worker", "xp_notifier", "xp_ops"] {
        for guarded in [false, true] {
            let options = if guarded {
                db::pool::guarded_pool_options(1, Duration::from_secs(5))
            } else {
                PgPoolOptions::new().max_connections(1)
            };
            let pool = options
                .after_connect(move |conn, _meta| {
                    Box::pin(async move {
                        sqlx::query(&format!("set role {role}"))
                            .execute(conn)
                            .await?;
                        Ok(())
                    })
                })
                .connect_with((*db.admin.connect_options()).clone())
                .await
                .unwrap();
            let mut conn = pool.acquire().await.unwrap();
            let leaked: i32 = sqlx::query_scalar("select pg_backend_pid()")
                .fetch_one(&mut *conn)
                .await
                .unwrap();
            conn.execute("begin").await.unwrap();
            drop(conn);
            // Give the release task time to run, then take the connection again.
            tokio::time::sleep(Duration::from_millis(300)).await;
            let mut next = pool.acquire().await.unwrap();
            let pid: i32 = sqlx::query_scalar("select pg_backend_pid()")
                .fetch_one(&mut *next)
                .await
                .unwrap();
            let idle = db::pool::is_idle(&mut next).await.unwrap();
            if guarded {
                assert_ne!(pid, leaked, "{role}: the stuck connection was reused");
                assert!(idle, "{role}: a connection came back inside a transaction");
            } else {
                assert_eq!(pid, leaked, "{role}: control: plain options reuse it");
                assert!(!idle, "{role}: control: still inside the transaction");
            }
            drop(next);
            pool.close().await;
        }
    }
}
