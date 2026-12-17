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

async fn studio_with_roles(db: &TestDb) -> (db::testing::StudioFixture, db::roles::BuiltinRoles) {
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = db::roles::seed_builtin_roles(&mut conn, s.id)
        .await
        .unwrap();
    (s, roles)
}

/// O1 (retest NEW-2): a rejected, aborted or expired upload keeps its file row and has its
/// original queued for collection on purpose; only a live file that is not rejected counts.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn o1_allows_rejected_uploads_but_still_catches_real_orphans(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let (s, roles) = studio_with_roles(&db).await;
    let ben = s.staff("Ben", "ben@xperie.nz", roles.lead).await.unwrap();
    let company = s.client_company("Lumen").await.unwrap();
    let project = s.project(company, "LUM-1", "Lobby").await.unwrap();
    let mut rejected = db::testing::NewFile::ready(project, "review", "gone.mp4", ben);
    rejected.status = "rejected";
    let rejected = s.file(rejected).await.unwrap();
    sqlx::query(
        "insert into app.gc_queue (object_key, studio_id, reason, not_before) \
         select object_key, studio_id, 'upload_rejected', now() from app.files where id = $1",
    )
    .bind(rejected)
    .execute(&db.admin)
    .await
    .unwrap();
    assert_eq!(
        db.invariant_violations().await.unwrap(),
        Vec::<String>::new(),
        "a rejected upload queued for GC is legitimate"
    );

    // A ready file queued for GC is a real orphan.
    let ready = s
        .file(db::testing::NewFile::ready(project, "review", "a.mp4", ben))
        .await
        .unwrap();
    sqlx::query(
        "insert into app.gc_queue (object_key, studio_id, reason, not_before) \
         select object_key, studio_id, 'test', now() from app.files where id = $1",
    )
    .bind(ready)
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

/// S9 (retest NEW-3): DATA-5 lets a client read the company links of their whole company, so a
/// same-company colleague who is not on the project is no violation.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn s9_follows_the_company_wide_client_users_policy(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let (s, roles) = studio_with_roles(&db).await;
    let company = s.client_company("Lumen").await.unwrap();
    let project = s.project(company, "LUM-1", "Lobby").await.unwrap();
    let ana = s.client(company, "Ana", "ana@lumen.test").await.unwrap();
    let _colleague = s.client(company, "Bo", "bo@lumen.test").await.unwrap();
    s.member(
        project,
        ana,
        Some(roles.client_lead),
        db::testing::MemberStatus::Active,
    )
    .await
    .unwrap();
    let v = db.invariant_violations().await.unwrap();
    assert!(
        !v.iter().any(|l| l.starts_with("S9")),
        "company colleague links are readable by policy: {v:?}"
    );

    // Another company's link must stay invisible to Ana.
    let other = s.client_company("Other").await.unwrap();
    let _stranger = s.client(other, "Cy", "cy@other.test").await.unwrap();
    let v = db.invariant_violations().await.unwrap();
    assert!(!v.iter().any(|l| l.starts_with("S9")), "{v:?}");
}

/// S1 on `audit_events` (17 Dec, CI shard 2 after `sales-team.spec.ts`): a sales rep who
/// onboards a company makes a draft project they are not on, and its `project.created` and
/// `sales.onboarded` entries are their own. The audit policy lets a studio user read their own
/// entries (DATA-6, migration 0032: "their own entries"), which the per-person limits count
/// (`exports::exported_since`, `ops::test_alerts_since`), so that is no leak; anyone else's
/// entry on a project outside theirs still is.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn s1_allows_a_studio_users_own_audit_entries_but_still_catches_others(pool: PgPool) {
    use db::sales::lead::onboard::{self as onboard, Outcome};
    use db::sales::testing as fx;
    use db::tx::with_user;
    use domain::sales::lead::onboard::Checked;

    let db = TestDb::new(pool).await.unwrap();
    let (s, roles) = studio_with_roles(&db).await;
    let mut c = db.admin.acquire().await.unwrap();
    let w = fx::world_in(&s, &mut c, roles).await.unwrap();
    let company = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let anu = fx::person(&mut c, company, "Anu Rao", "DC", Some("+919800000001"))
        .await
        .unwrap();
    drop(c);

    // Rep A onboards the company, as `POST /api/sales/onboard` does.
    let req = Checked {
        company_id: company.as_uuid(),
        project_name: "Launch film".into(),
        contacts: vec![anu.as_uuid()],
        use_client_company_id: None,
    };
    let now = chrono::Utc::now();
    let outcome = with_user(&db.app, w.rep_a, async |c| {
        onboard::onboard(c, w.studio, w.rep_a, None, &req, now).await
    })
    .await
    .unwrap();
    let Outcome::Done(done) = outcome else {
        panic!("onboarding must succeed: {outcome:?}");
    };
    let project = done.project_id;

    let seen = async |user| -> Vec<String> {
        with_user(&db.app, user, async |c| {
            sqlx::query_scalar::<_, String>(
                "select action from app.audit_events where project_id = $1 order by action",
            )
            .bind(project)
            .fetch_all(&mut *c)
            .await
        })
        .await
        .unwrap()
    };
    // The rep reads their own two entries of the project; the other rep reads none.
    assert_eq!(seen(w.rep_a).await, ["project.created", "sales.onboarded"]);
    assert_eq!(seen(w.rep_b).await, Vec::<String>::new());
    let v = db.invariant_violations().await.unwrap();
    assert!(
        !v.iter().any(|l| l.starts_with("S1")),
        "a studio user's own audit entries are readable by policy: {v:?}"
    );

    // Someone else's entry on that project stays hidden from the rep ...
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at) \
         values ($1, $2, 'project.updated', 'project', $3, '{}', now())",
    )
    .bind(w.studio.as_uuid())
    .bind(w.admin.as_uuid())
    .bind(project)
    .execute(&db.admin)
    .await
    .unwrap();
    assert_eq!(seen(w.rep_a).await, ["project.created", "sales.onboarded"]);
    assert_eq!(
        db.invariant_violations().await.unwrap(),
        Vec::<String>::new()
    );

    // ... and if a policy ever let it through, S1 still says so.
    sqlx::query(
        "create policy test_leak on app.audit_events as permissive for select to xp_app \
         using (actor_user_id is distinct from app.current_user_id())",
    )
    .execute(&db.admin)
    .await
    .unwrap();
    let v = db.invariant_violations().await.unwrap();
    assert!(
        v.iter()
            .any(|l| l
                .starts_with("S1 studio sees rows of projects outside their own: audit_events")),
        "{v:?}"
    );
}
