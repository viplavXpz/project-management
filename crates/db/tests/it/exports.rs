//! Plan 8 H3: `app.decision_exports` (migration 0030): the requester alone reads and creates
//! their exports (`xp_app`, forced RLS); the worker reads and finishes them only through the
//! definer functions; expired exports are swept with their object keys; the built-in Lead and
//! Admin of existing studios gain `history.export`.

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::exports::{self, NewPdfExport, pdf_key, source_key};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{ProjectId, UserId};
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;
use uuid::Uuid;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap()
}

const FP: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

struct World {
    db: TestDb,
    s: StudioFixture,
    lena: UserId,
    asha: UserId,
    riya: UserId,
    p1: ProjectId,
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles: BuiltinRoles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lena = s.staff("Lena", "lena@xperie.nz", roles.lead).await.unwrap();
    let asha = s
        .staff("Asha", "asha@xperie.nz", roles.admin)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let p1 = s.project(company, "KES-1", "Alpha").await.unwrap();
    s.member(p1, riya, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    World {
        db,
        s,
        lena,
        asha,
        riya,
        p1,
    }
}

async fn create(w: &World, by: UserId, id: Uuid) -> Result<(), sqlx::Error> {
    with_user(&w.db.app, by, async |c| {
        exports::create_pdf(
            c,
            &NewPdfExport {
                id,
                studio: w.s.id,
                project: w.p1,
                requested_by: by,
                rows: 3,
                fingerprint: FP,
            },
            t0(),
        )
        .await
    })
    .await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_open_export_is_found_for_joining(pool: PgPool) {
    let w = world(pool).await;
    let open = async |by: UserId, at: DateTime<Utc>| {
        with_user(&w.db.app, by, async |c| {
            exports::open_pdf(c, w.p1, at).await
        })
        .await
        .unwrap()
    };
    assert_eq!(open(w.lena, t0()).await, None);
    let id = Uuid::now_v7();
    create(&w, w.lena, id).await.unwrap();
    assert_eq!(open(w.lena, t0() + Duration::seconds(30)).await, Some(id));
    // Only the requester's own, and not one older than the job can run (10 minutes).
    assert_eq!(open(w.asha, t0() + Duration::seconds(30)).await, None);
    assert_eq!(open(w.lena, t0() + Duration::minutes(11)).await, None);
    // Not one that lacks a decision recorded since: the next press makes its own.
    let rows = async |n: i32| {
        sqlx::query("update app.decision_exports set rows = $2 where id = $1")
            .bind(id)
            .bind(n)
            .execute(&w.db.admin)
            .await
            .unwrap();
    };
    rows(0).await;
    assert_eq!(open(w.lena, t0() + Duration::seconds(30)).await, Some(id));
    sqlx::query(
        "insert into app.project_history (studio_id, project_id, kind, at, happened_on, \
         actor_side, subject_id, facts)          values ($1, $2, 'plan_confirmed', $3, '2026-12-01', 'client', $2, '{}')",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(open(w.lena, t0() + Duration::seconds(30)).await, None);
    rows(1).await;
    assert_eq!(open(w.lena, t0() + Duration::seconds(30)).await, Some(id));
    // A finished export is not open.
    sqlx::query("update app.decision_exports set status = 'failed' where id = $1")
        .bind(id)
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(open(w.lena, t0() + Duration::seconds(30)).await, None);
}

fn is_refused(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("42501"))
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn rls_requester_only(pool: PgPool) {
    let w = world(pool).await;
    let id = Uuid::now_v7();
    create(&w, w.lena, id).await.unwrap();
    let mine = with_user(&w.db.app, w.lena, async |c| exports::get(c, id).await)
        .await
        .unwrap()
        .expect("the requester reads it");
    assert_eq!(
        (mine.status.as_str(), mine.rows, mine.project_name.as_str()),
        ("queued", 3, "Alpha")
    );
    assert_eq!(mine.expires_at, t0() + Duration::hours(24));
    // Another studio user (an Admin) and a client member read nothing.
    for other in [w.asha, w.riya] {
        let got = with_user(&w.db.app, other, async |c| exports::get(c, id).await)
            .await
            .unwrap();
        assert!(got.is_none(), "{other}");
    }
    // Nobody inserts for someone else, and a client inserts nothing.
    let forged = with_user(&w.db.app, w.asha, async |c| {
        exports::create_pdf(
            c,
            &NewPdfExport {
                id: Uuid::now_v7(),
                studio: w.s.id,
                project: w.p1,
                requested_by: w.lena,
                rows: 1,
                fingerprint: FP,
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap_err();
    assert!(is_refused(&forged), "{forged}");
    let client = create(&w, w.riya, Uuid::now_v7()).await.unwrap_err();
    assert!(is_refused(&client), "{client}");
    // xp_app cannot finish an export or change it.
    let updated = with_user(&w.db.app, w.lena, async |c| {
        sqlx::query(
            "update app.decision_exports set status = 'ready', object_key = 'x' where id = $1",
        )
        .bind(id)
        .execute(c)
        .await
    })
    .await
    .unwrap_err();
    assert!(is_refused(&updated), "{updated}");
    let done = with_user(&w.db.app, w.lena, async |c| {
        exports::worker_done(c, id, Some(("x", 1)), t0()).await
    })
    .await
    .unwrap_err();
    assert!(is_refused(&done), "{done}");
    // The job carries the id only.
    let payload: serde_json::Value = sqlx::query_scalar(
        "select payload from app.jobs where kind = 'decision_export_pdf' and idempotency_key = $1",
    )
    .bind(format!("export:{id}"))
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(payload, serde_json::json!({ "export_id": id }));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn worker_marks_done_and_failed(pool: PgPool) {
    let w = world(pool).await;
    let worker = w.db.worker_pool().await.unwrap();
    let (a, b) = (Uuid::now_v7(), Uuid::now_v7());
    create(&w, w.lena, a).await.unwrap();
    create(&w, w.lena, b).await.unwrap();

    let src = exports::worker_source(&worker, a).await.unwrap().unwrap();
    assert_eq!(src.studio, w.s.id);
    assert_eq!(src.status, "queued");
    assert_eq!(src.source_key, source_key(w.s.id, a));
    assert_eq!(src.pdf_key, pdf_key(w.s.id, a));
    assert!(
        exports::worker_source(&worker, Uuid::now_v7())
            .await
            .unwrap()
            .is_none()
    );
    // The worker has no direct access to the table.
    let direct = sqlx::query("select 1 from app.decision_exports")
        .execute(&worker)
        .await
        .unwrap_err();
    assert!(is_refused(&direct), "{direct}");

    let mut c = worker.acquire().await.unwrap();
    // Another object's key is refused (nothing changes); the export's own key makes it ready.
    let other = format!("s/{}/p/{}/f/x/original", w.s.id, w.p1);
    assert!(
        !exports::worker_done(&mut c, a, Some((&other, 10)), t0())
            .await
            .unwrap()
    );
    assert!(
        exports::worker_done(&mut c, a, Some((&pdf_key(w.s.id, a), 1234)), t0())
            .await
            .unwrap()
    );
    // Finished once: a second outcome changes nothing.
    assert!(!exports::worker_done(&mut c, a, None, t0()).await.unwrap());
    assert!(exports::worker_done(&mut c, b, None, t0()).await.unwrap());
    // An expired export is not finished.
    let late = Uuid::now_v7();
    create(&w, w.lena, late).await.unwrap();
    assert!(
        !exports::worker_done(
            &mut c,
            late,
            Some((&pdf_key(w.s.id, late), 1)),
            t0() + Duration::hours(25)
        )
        .await
        .unwrap()
    );
    drop(c);

    let read = |id| {
        let w = &w;
        async move {
            with_user(&w.db.app, w.lena, async |c| exports::get(c, id).await)
                .await
                .unwrap()
                .unwrap()
        }
    };
    let ready = read(a).await;
    assert_eq!(ready.status, "ready");
    assert_eq!(
        ready.object_key.as_deref(),
        Some(pdf_key(w.s.id, a).as_str())
    );
    let failed = read(b).await;
    assert_eq!(
        (failed.status.as_str(), failed.object_key),
        ("failed", None)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn expired_exports_are_swept(pool: PgPool) {
    let w = world(pool).await;
    let worker = w.db.worker_pool().await.unwrap();
    let (old, fresh) = (Uuid::now_v7(), Uuid::now_v7());
    create(&w, w.lena, old).await.unwrap();
    create(&w, w.lena, fresh).await.unwrap();
    sqlx::query("update app.decision_exports set created_at = $2, expires_at = $3 where id = $1")
        .bind(fresh)
        .bind(t0() + Duration::hours(2))
        .bind(t0() + Duration::hours(26))
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert!(
        exports::worker_sweep(&worker, t0() + Duration::hours(23))
            .await
            .unwrap()
            .is_empty()
    );
    let mut swept = exports::worker_sweep(&worker, t0() + Duration::hours(24))
        .await
        .unwrap();
    swept.sort_by(|x, y| x.1.cmp(&y.1));
    assert_eq!(
        swept,
        vec![
            (w.s.id, pdf_key(w.s.id, old)),
            (w.s.id, source_key(w.s.id, old))
        ]
    );
    let left: Vec<Uuid> = sqlx::query_scalar("select id from app.decision_exports")
        .fetch_all(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(left, vec![fresh]);
    // xp_app cannot sweep.
    let refused = with_user(&w.db.app, w.lena, async |c| {
        sqlx::query("select * from app.worker_exports_sweep(now())")
            .execute(c)
            .await
    })
    .await
    .unwrap_err();
    assert!(is_refused(&refused), "{refused}");
}

/// 0030: the H3 grant gives `history.export` to the built-in Lead and Admin of existing studios,
/// never to other built-in or custom roles (re-run here on roles made after the migration, as
/// on a database that had them before it).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn builtin_lead_and_admin_gain_history_export(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut builtin = Vec::new();
    for (key, side, scope) in [
        ("admin", Side::Studio, Some(ProjectScope::All)),
        ("lead", Side::Studio, Some(ProjectScope::All)),
        ("artist", Side::Studio, Some(ProjectScope::Assigned)),
        ("freelancer", Side::Studio, Some(ProjectScope::Assigned)),
        ("client_lead", Side::Client, None),
    ] {
        builtin.push((
            key,
            s.builtin_role(key, side, key, scope, &[Cap::ProjectView])
                .await
                .unwrap(),
        ));
    }
    let custom = s
        .role(
            Side::Studio,
            "Custom",
            Some(ProjectScope::All),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let migration = include_str!("../../migrations/0030_hardening.sql");
    let grant = migration
        .split(
            "-- H3 grant: history.export for the built-in Lead and Admin of existing studios (D3).",
        )
        .nth(1)
        .expect("the H3 grant")
        .split("\n----")
        .next()
        .unwrap();
    sqlx::raw_sql(grant).execute(&db.admin).await.unwrap();
    sqlx::raw_sql(grant).execute(&db.admin).await.unwrap(); // idempotent
    let has = |role: domain::ids::RoleId| {
        let db = &db;
        async move {
            sqlx::query_scalar::<_, bool>(
                "select exists (select 1 from app.role_capabilities where role_id = $1 and cap_key = 'history.export')",
            )
            .bind(role.as_uuid())
            .fetch_one(&db.admin)
            .await
            .unwrap()
        }
    };
    for (key, role) in builtin {
        assert_eq!(has(role).await, ["admin", "lead"].contains(&key), "{key}");
    }
    assert!(!has(custom).await, "custom roles are not touched");
    // Freshly seeded: Admin and Lead, and since 9 Dec 2026 (0085) the Artist, who runs their own
    // projects and exports their history.
    for r in db::roles::BUILTIN_ROLES.iter() {
        assert_eq!(
            r.caps().contains(&Cap::HistoryExport),
            ["admin", "lead", "artist"].contains(&r.key),
            "freshly seeded {}",
            r.key
        );
    }
}
