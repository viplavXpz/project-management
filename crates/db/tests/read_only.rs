//! Layer 3 of preview read-only enforcement (Task 10): a transaction opened inside
//! `run_read_only` rejects every write at the database, whatever the application code does.

use db::testing::TestDb;
use db::tx::{run_read_only, with_user, with_user_read_only};
use domain::principal::Side;
use sqlx::PgPool;

async fn some_user(pool: PgPool) -> (TestDb, domain::ids::UserId) {
    let db = TestDb::new(pool).await.unwrap();
    let studio = db.studio("Xperienz").await.unwrap();
    let user = studio
        .user(db::testing::NewUser {
            side: Side::Studio,
            display_name: "Asha",
            email: Some("asha@xperie.nz"),
            phone: None,
            google_sub: None,
            status: db::testing::UserStatus::Active,
        })
        .await
        .unwrap();
    (db, user)
}

fn is_read_only_violation(e: &sqlx::Error) -> bool {
    e.as_database_error()
        .and_then(|d| d.code())
        .is_some_and(|c| c == "25006")
}

const WRITE: &str =
    "update app.users set display_name = 'changed' where id = app.current_user_id()";

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn with_user_inside_run_read_only_cannot_write(pool: PgPool) {
    let (db, user) = some_user(pool).await;
    let r: Result<(), sqlx::Error> = run_read_only(with_user(&db.app, user, async |c| {
        sqlx::query(WRITE).execute(&mut *c).await?;
        Ok(())
    }))
    .await;
    let e = r.expect_err("the write must be refused");
    assert!(
        is_read_only_violation(&e),
        "expected SQLSTATE 25006, got {e}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reads_still_work_in_read_only_and_the_user_context_is_set(pool: PgPool) {
    let (db, user) = some_user(pool).await;
    let name: String = run_read_only(with_user(&db.app, user, async |c| {
        sqlx::query_scalar::<_, String>(
            "select display_name from app.users where id = app.current_user_id()",
        )
        .fetch_one(&mut *c)
        .await
    }))
    .await
    .unwrap();
    assert_eq!(name, "Asha");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn explicit_with_user_read_only_cannot_write_without_the_task_local(pool: PgPool) {
    let (db, user) = some_user(pool).await;
    let r: Result<(), sqlx::Error> = with_user_read_only(&db.app, user, async |c| {
        sqlx::query(WRITE).execute(&mut *c).await?;
        Ok(())
    })
    .await;
    assert!(is_read_only_violation(&r.expect_err("refused")));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn plain_with_user_outside_the_scope_still_writes(pool: PgPool) {
    let (db, user) = some_user(pool).await;
    let r: Result<(), sqlx::Error> = with_user(&db.app, user, async |c| {
        sqlx::query(WRITE).execute(&mut *c).await?;
        Ok(())
    })
    .await;
    r.expect("ordinary requests are unaffected");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_scope_does_not_leak_to_the_next_connection_use(pool: PgPool) {
    let (db, user) = some_user(pool).await;
    let _ = run_read_only(with_user(&db.app, user, async |c| {
        sqlx::query_scalar::<_, i32>("select 1")
            .fetch_one(&mut *c)
            .await
    }))
    .await;
    // Same pool, afterwards, outside the scope: writes work again (no sticky read-only state).
    let r: Result<(), sqlx::Error> = with_user(&db.app, user, async |c| {
        sqlx::query(WRITE).execute(&mut *c).await?;
        Ok(())
    })
    .await;
    r.expect("no read-only state may survive on the pooled connection");
}
