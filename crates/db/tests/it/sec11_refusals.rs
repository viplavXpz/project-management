//! FIN-B (SEC-11): the definer functions that end things need the right capability, and say no
//! (false / nothing) to everyone else: a studio reader without upload rights, and a client.
//! Each test first proves the call works for someone allowed, so a refusal is not an accident of
//! the fixture.

use chrono::NaiveDate;
use db::roles::seed_builtin_roles;
use db::testing::{MemberStatus, NewVersion, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;
use uuid::Uuid;

struct W {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    reader: UserId,
    client: UserId,
    project: ProjectId,
    milestone: domain::ids::MilestoneId,
}

async fn world(pool: PgPool) -> W {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    drop(conn);
    let lead = s.staff("Lena", "lena@xperie.nz", roles.lead).await.unwrap();
    let reader_role = s
        .role(
            Side::Studio,
            "Reader",
            Some(ProjectScope::All),
            &[
                Cap::ProjectView,
                Cap::VersionViewInternal,
                Cap::MilestoneViewInternalWork,
            ],
        )
        .await
        .unwrap();
    let reader = s.staff("Rey", "rey@xperie.nz", reader_role).await.unwrap();
    let company = s.client_company("Lumen").await.unwrap();
    let client = s.client(company, "Ravi", "ravi@lumen.in").await.unwrap();
    let project = s.project(company, "LUM-1", "Lobby").await.unwrap();
    s.member(
        project,
        client,
        Some(roles.client_lead),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    let d = |day| NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
    let milestone = s
        .milestone(project, 0, "Review", MilestoneKind::Review, d(1), d(5))
        .await
        .unwrap();
    W {
        db,
        s,
        lead,
        reader,
        client,
        project,
        milestone,
    }
}

async fn call(w: &W, by: UserId, sql: &str, bind: Uuid) -> bool {
    with_user(&w.db.app, by, async |c| {
        sqlx::query_scalar(sql).bind(bind).fetch_one(c).await
    })
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn soft_delete_version_needs_an_upload_capability(pool: PgPool) {
    let w = world(pool).await;
    let sql = "select app.soft_delete_version($1, now())";
    let v =
        w.s.version(NewVersion::internal(w.milestone, 1, w.lead))
            .await
            .unwrap();
    assert!(!call(&w, w.reader, sql, v).await, "reader without upload");
    assert!(!call(&w, w.client, sql, v).await, "client");
    assert!(live_version(&w, v).await);
    assert!(call(&w, w.lead, sql, v).await, "lead may");
    assert!(!live_version(&w, v).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn soft_delete_slot_needs_an_upload_capability(pool: PgPool) {
    let w = world(pool).await;
    let sql = "select app.soft_delete_slot($1, now())";
    let slot = w.s.slot(w.milestone, 0, "Master", w.lead).await.unwrap();
    assert!(
        !call(&w, w.reader, sql, slot).await,
        "reader without upload"
    );
    assert!(!call(&w, w.client, sql, slot).await, "client");
    let gone: bool =
        sqlx::query_scalar("select deleted_at is not null from app.slots where id = $1")
            .bind(slot)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert!(!gone);
    assert!(call(&w, w.lead, sql, slot).await, "lead may");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn release_unassigned_needs_the_right_to_change_assignments(pool: PgPool) {
    let w = world(pool).await;
    // An assigned-scope member with no assignment left.
    let roles_admin = w.s.staff("Arun", "arun@xperie.nz", {
        let mut conn = w.db.admin.acquire().await.unwrap();
        let id: Uuid = sqlx::query_scalar("select id from app.roles where builtin_key = 'artist'")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        domain::ids::RoleId(id)
    });
    let arun = roles_admin.await.unwrap();
    w.s.assign(w.project, arun).await.unwrap();
    let sql = "select count(*) from app.release_unassigned($1, array[$2]::uuid[])";
    let count = async |by: UserId| -> i64 {
        with_user(&w.db.app, by, async |c| {
            sqlx::query_scalar(sql)
                .bind(w.project.as_uuid())
                .bind(arun.as_uuid())
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    };
    let status = async || -> String {
        sqlx::query_scalar("select status from app.project_members where user_id = $1")
            .bind(arun.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap()
    };
    assert_eq!(count(w.reader).await, 0, "reader");
    assert_eq!(count(w.client).await, 0, "client outside the window");
    assert_eq!(status().await, "active");
    assert_eq!(count(w.lead).await, 1, "lead may");
    assert_eq!(status().await, "removed");
}

async fn live_version(w: &W, v: Uuid) -> bool {
    sqlx::query_scalar("select deleted_at is null from app.versions where id = $1")
        .bind(v)
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}
