//! FX8 (DATA-9): the data invariant checker (scripts/invariants.sql) as a harness: it must pass
//! on a database built through the writers and catch a planted violation, so the CI step and
//! the opt-in teardown (`TestDb::assert_invariants`) cannot silently check nothing.

use db::testing::TestDb;
use sqlx::PgPool;

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn checker_passes_on_a_clean_studio_and_catches_a_planted_violation(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = db::roles::seed_builtin_roles(&mut conn, s.id)
        .await
        .unwrap();
    drop(conn);
    s.staff("Asha", "asha@xperie.nz", roles.admin)
        .await
        .unwrap();
    assert_eq!(
        db.invariant_violations().await.unwrap(),
        Vec::<String>::new()
    );

    // A GC-queue entry for an object key a live file still uses (invariant O1).
    let company = s.client_company("Lumen").await.unwrap();
    let project = s.project(company, "LUM-1", "Lobby").await.unwrap();
    let asha = s.staff("Ben", "ben@xperie.nz", roles.lead).await.unwrap();
    let file = s
        .file(db::testing::NewFile::ready(
            project, "review", "a.mp4", asha,
        ))
        .await
        .unwrap();
    sqlx::query(
        "insert into app.gc_queue (object_key, studio_id, reason, not_before) \
         select object_key, studio_id, 'test', now() from app.files where id = $1",
    )
    .bind(file)
    .execute(&db.admin)
    .await
    .unwrap();
    let v = db.invariant_violations().await.unwrap();
    assert!(
        v.iter()
            .any(|l| l.starts_with("O1 GC queue entry for a live file original")),
        "{v:?}"
    );
}
