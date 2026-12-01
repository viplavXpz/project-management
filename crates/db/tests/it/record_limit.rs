//! Plan 8 H4: the recorder's own count behind the record limit (D7) and the burst query behind
//! the "many decisions recorded quickly" alert (D9). Under the real `xp_app` login.

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::ops::record_bursts;
use db::roles::seed_builtin_roles;
use db::testing::{StudioFixture, TestDb};
use db::tx::with_user;
use domain::ids::{ProjectId, UserId};
use sqlx::PgPool;
use uuid::Uuid;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 6, 0, 0).single().unwrap()
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lena: UserId,
    mira: UserId,
    p1: ProjectId,
    p2: ProjectId,
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    drop(conn);
    let lena = s.staff("Lena", "lena@xperie.nz", roles.lead).await.unwrap();
    let mira = s.staff("Mira", "mira@xperie.nz", roles.lead).await.unwrap();
    let company = s.client_company("Lumen").await.unwrap();
    let p1 = s.project(company, "LUM", "Lobby").await.unwrap();
    let p2 = s.project(company, "NOV", "Tower").await.unwrap();
    World {
        db,
        s,
        lena,
        mira,
        p1,
        p2,
    }
}

/// `n` records by `by` on `project`, the last at `last`, one minute apart, written by the owner.
async fn records(w: &World, project: ProjectId, by: UserId, n: i64, last: DateTime<Utc>) {
    for i in 0..n {
        sqlx::query(
            "insert into app.on_behalf_records \
             (studio_id, project_id, subject_kind, subject_id, via, agreed_on, note, recorded_by, recorded_at) \
             values ($1, $2, 'plan_confirmation', $3, 'call', $4, 'SENTINEL-NOTE agreed on the call', $5, $6)",
        )
        .bind(w.s.id.as_uuid())
        .bind(project.as_uuid())
        .bind(Uuid::now_v7())
        .bind(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap())
        .bind(by.as_uuid())
        .bind(last - Duration::minutes(i))
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
}

async fn count_as(w: &World, caller: UserId, of: UserId, since: DateTime<Utc>) -> i64 {
    with_user(&w.db.app, caller, async |c| {
        db::on_behalf::recorded_since(c, of, since).await
    })
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_since_counts_only_mine(pool: PgPool) {
    let w = world(pool).await;
    // Lena: 3 on P1 and 2 on P2 within the hour, 4 more two hours ago. Mira: 5 within the hour.
    records(&w, w.p1, w.lena, 3, t0() - Duration::minutes(5)).await;
    records(&w, w.p2, w.lena, 2, t0() - Duration::minutes(10)).await;
    records(&w, w.p1, w.lena, 4, t0() - Duration::hours(2)).await;
    records(&w, w.p2, w.mira, 5, t0() - Duration::minutes(1)).await;

    let since = t0() - Duration::hours(1);
    assert_eq!(
        count_as(&w, w.lena, w.lena, since).await,
        5,
        "across projects"
    );
    assert_eq!(count_as(&w, w.mira, w.mira, since).await, 5);
    // Nobody reads someone else's count.
    assert_eq!(count_as(&w, w.lena, w.mira, since).await, 0);
    assert_eq!(count_as(&w, w.mira, w.lena, since).await, 0);
    // The window is exclusive at its start.
    assert_eq!(
        count_as(&w, w.lena, w.lena, t0() - Duration::minutes(6)).await,
        1,
        "only the record at 5 minutes ago is after 6 minutes ago"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bursts_threshold_and_window(pool: PgPool) {
    let w = world(pool).await;
    // Lena: 6 on P1 and 5 on NOV within 15 minutes = 11. Mira: 9 within 15 minutes, plus 5 an
    // hour earlier (outside the window).
    records(&w, w.p1, w.lena, 6, t0() - Duration::minutes(1)).await;
    records(&w, w.p2, w.lena, 5, t0() - Duration::minutes(2)).await;
    records(&w, w.p1, w.mira, 9, t0()).await;
    records(&w, w.p1, w.mira, 5, t0() - Duration::hours(1)).await;
    // A record after `now` is not in the window either.
    records(&w, w.p1, w.mira, 1, t0() + Duration::minutes(1)).await;

    let mut conn = w.db.admin.acquire().await.unwrap();
    let rows = record_bursts(&mut conn, Duration::minutes(15), 10, t0())
        .await
        .unwrap();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let b = &rows[0];
    assert_eq!(b.recorded_by, w.lena);
    assert_eq!(b.studio, w.s.id);
    assert_eq!(b.name, "Lena");
    assert_eq!(b.n, 11);
    assert_eq!(b.projects, vec!["LUM".to_string(), "NOV".to_string()]);
    assert_eq!(b.last_at, t0() - Duration::minutes(1));
    assert_eq!(b.first_at, t0() - Duration::minutes(6));
    assert!(!format!("{rows:?}").contains("SENTINEL"), "never a note");

    // Mira reaches the threshold at 9; nobody at 12.
    let at9 = record_bursts(&mut conn, Duration::minutes(15), 9, t0())
        .await
        .unwrap();
    assert_eq!(
        at9.iter().map(|b| b.recorded_by).collect::<Vec<_>>(),
        vec![w.lena, w.mira]
    );
    assert!(
        record_bursts(&mut conn, Duration::minutes(15), 12, t0())
            .await
            .unwrap()
            .is_empty()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bursts_need_ops_role(pool: PgPool) {
    let w = world(pool).await;
    records(&w, w.p1, w.lena, 10, t0()).await;
    let err = with_user(&w.db.app, w.lena, async |c| {
        record_bursts(c, Duration::minutes(15), 1, t0()).await
    })
    .await
    .expect_err("xp_app cannot run the burst query");
    let code = err
        .as_database_error()
        .and_then(|d| d.code())
        .map(|c| c.to_string());
    assert_eq!(code.as_deref(), Some("42501"), "{err}");
}
