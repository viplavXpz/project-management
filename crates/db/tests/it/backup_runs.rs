//! Plan 8 H8: backup outcomes (`app.ops_backup_runs`, `app.ops_record_backup`,
//! `app.ops_backup_status`). The scripts call the recorder as the superuser; the application
//! roles must be unable to forge or hide an outcome.

use db::testing::TestDb;
use sqlx::PgPool;

async fn record(
    pool: &PgPool,
    kind: &str,
    ok: bool,
    bytes: Option<i64>,
    detail: &str,
) -> sqlx::Result<()> {
    sqlx::query("select app.ops_record_backup($1, $2, $3, $4)")
        .bind(kind)
        .bind(ok)
        .bind(bytes)
        .bind(detail)
        .execute(pool)
        .await
        .map(|_| ())
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ops_record_backup_owner_only(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    // The owner (and the superuser the scripts use) records.
    record(&db.admin, "dump", true, Some(1234), "xperienz-1.dump")
        .await
        .unwrap();
    let (n,): (i64,) = sqlx::query_as("select count(*) from app.ops_backup_runs")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(n, 1);
    // A kind outside dump/base/drill is refused, and so is a long detail line's overflow (cut).
    assert!(record(&db.admin, "other", true, None, "").await.is_err());
    record(&db.admin, "base", false, None, &"x".repeat(900))
        .await
        .unwrap();
    let (len,): (i32,) =
        sqlx::query_as("select char_length(detail) from app.ops_backup_runs where kind = 'base'")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(len, 500);
    // The runtime role can neither call the recorder nor read or write the table.
    let denied = record(&db.app, "dump", true, None, "forged")
        .await
        .unwrap_err();
    assert!(denied.to_string().contains("permission denied"), "{denied}");
    assert!(
        sqlx::query("select * from app.ops_backup_runs")
            .execute(&db.app)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("delete from app.ops_backup_runs")
            .execute(&db.app)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("select * from app.ops_backup_status()")
            .execute(&db.app)
            .await
            .is_err()
    );
    // The media worker role has no access either.
    let worker = db.worker_pool().await.unwrap();
    assert!(record(&worker, "dump", true, None, "forged").await.is_err());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn watchdog_reads_backup_status(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    // Nothing recorded yet: every kind is listed, with no instants.
    let rows: Vec<(String, Option<bool>)> =
        sqlx::query_as("select kind, last_ok from app.ops_backup_status() order by kind")
            .fetch_all(&db.admin)
            .await
            .unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|(_, ok)| ok.is_none()));

    record(&db.admin, "base", true, Some(5_000_000), "ok")
        .await
        .unwrap();
    record(&db.admin, "base", false, None, "wal-g failed")
        .await
        .unwrap();
    record(&db.admin, "dump", true, Some(99), "ok")
        .await
        .unwrap();
    let rows: Vec<(String, Option<bool>, bool, Option<i64>)> = sqlx::query_as(
        "select kind, last_ok, last_ok_at is not null, last_bytes
         from app.ops_backup_status() order by kind",
    )
    .fetch_all(&db.admin)
    .await
    .unwrap();
    // base: the newest run failed, but a good one exists (and its size); dump: good; drill: none.
    assert_eq!(rows[0], ("base".into(), Some(false), true, Some(5_000_000)));
    assert_eq!(rows[1], ("drill".into(), None, false, None));
    assert_eq!(rows[2], ("dump".into(), Some(true), true, Some(99)));

    // The watchdog's role may read it once H7 has created the role.
    let has_role: bool =
        sqlx::query_scalar("select exists (select 1 from pg_roles where rolname = 'xp_ops')")
            .fetch_one(&db.admin)
            .await
            .unwrap();
    if has_role {
        let can: bool = sqlx::query_scalar(
            "select has_function_privilege('xp_ops', 'app.ops_backup_status()', 'execute')",
        )
        .fetch_one(&db.admin)
        .await
        .unwrap();
        assert!(can, "xp_ops cannot execute app.ops_backup_status()");
    }
}
