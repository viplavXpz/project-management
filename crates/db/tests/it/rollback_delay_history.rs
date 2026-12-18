//! Rolling back over 0128 and forward again (deploy/rollback/*.sql, run by deploy/rollback.sh and
//! release.sh). The release before 0128 answers an error when it meets a history kind it does not
//! know, so a rollback sets those rows aside, and the next release puts them back as they were.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::delays::{PauseOutcome, ResumeOutcome, pause, resume, resume_plan};
use db::roles::seed_builtin_roles;
use db::testing::{MemberStatus, StudioFixture, TestDb};
use db::tx::with_user;
use domain::ids::{ProjectId, UserId};
use serde_json::{Value, json};
use sqlx::{PgPool, Row};
use uuid::Uuid;

const SET_ASIDE: &str = include_str!("../../../../deploy/rollback/set-aside-delay-history.sql");
const PUT_BACK: &str = include_str!("../../../../deploy/rollback/put-back-delay-history.sql");

/// The kinds the release before 0128 knows (`HistoryKind::parse` at 79d2bba7); any other is an
/// error there, on the whole page.
const OLD_KINDS: [&str; 12] = [
    "plan_confirmed",
    "date_change_approved",
    "date_change_declined",
    "finals_released",
    "finals_withdrawn",
    "feedback_sent",
    "items_approved",
    "version_approved",
    "extra_round_requested",
    "extra_round_decided",
    "review_reopened",
    "changes_checked",
];

fn d(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, day).unwrap()
}

fn t(day: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, 6, 0, 0).unwrap()
}

/// Run one of the files as the operator does, and return the sentence it prints.
async fn run(pool: &PgPool, sql: &'static str) -> Result<String, sqlx::Error> {
    let mut conn = pool.acquire().await?;
    let out = sqlx::raw_sql(sql).fetch_all(&mut *conn).await;
    if out.is_err() {
        // psql would hang up here.
        sqlx::raw_sql("rollback").execute(&mut *conn).await?;
    }
    out?.last().expect("a sentence").try_get(0)
}

/// Every history row whole, in commit order.
async fn rows(pool: &PgPool) -> Vec<Value> {
    sqlx::query_scalar("select to_jsonb(h) from app.project_history h order by h.seq")
        .fetch_all(pool)
        .await
        .unwrap()
}

async fn n(pool: &PgPool, sql: &'static str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
}

/// A row of a kind every release knows.
async fn released(s: &StudioFixture, p: ProjectId, lead: UserId, day: u32) {
    s.history_row_at(
        p,
        "finals_released",
        "studio",
        Some(lead),
        None,
        Uuid::now_v7(),
        d(day),
        json!({ "label": format!("Final {day}") }),
        t(day),
    )
    .await
    .unwrap();
}

/// What the client's home and project pages read, as the older release reads it: a kind it does not
/// know is an error.
async fn old_release_reads(db: &TestDb, client: UserId, p: ProjectId) -> Result<usize, String> {
    let kinds: Vec<String> = with_user(&db.app, client, async |c| {
        sqlx::query_scalar(
            "select kind from app.project_history where project_id = $1 \
             order by happened_on desc, seq desc limit 50",
        )
        .bind(p.as_uuid())
        .fetch_all(c)
        .await
    })
    .await
    .unwrap();
    match kinds.iter().find(|k| !OLD_KINDS.contains(&k.as_str())) {
        Some(k) => Err(format!("unknown value {k:?}")),
        None => Ok(kinds.len()),
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delay_history_is_set_aside_and_put_back_as_it_was(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lead = s.staff("Lena", "lena@xperie.nz", roles.lead).await.unwrap();
    let company = s.client_company("Brightleaf").await.unwrap();
    let riya = s
        .client(company, "Riya", "riya@brightleaf.com")
        .await
        .unwrap();
    let p = s.project(company, "BRI-1", "Lumen film").await.unwrap();
    s.member(p, riya, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();

    released(&s, p, lead, 1).await;
    let paused = with_user(&db.app, lead, async |c| {
        pause(c, p, Some("Waiting for the \"new\" artwork."), lead, t(2)).await
    })
    .await
    .unwrap();
    assert!(matches!(paused, PauseOutcome::Paused(_)), "{paused:?}");
    released(&s, p, lead, 3).await;
    let resumed = with_user(&db.app, lead, async |c| {
        let days = resume_plan(c, p, d(4)).await?.unwrap().days;
        resume(c, p, false, days, lead, t(4)).await
    })
    .await
    .unwrap();
    assert!(
        matches!(resumed, ResumeOutcome::Resumed { .. }),
        "{resumed:?}"
    );
    s.history_row_at(
        p,
        "dates_shifted",
        "studio",
        Some(lead),
        None,
        Uuid::now_v7(),
        d(5),
        json!({"cause": "client_late", "days": 3, "moves": [{"milestone_name": "Look",
               "from": "2026-12-10", "to": "2026-12-14"}]}),
        t(5),
    )
    .await
    .unwrap();
    let before = rows(&db.admin).await;
    assert_eq!(before.len(), 5);
    assert!(
        old_release_reads(&db, riya, p).await.is_err(),
        "the fault this is for"
    );
    let outbox = n(&db.admin, "select count(*) from app.notify_outbox").await;

    // Back: twice, as rollback.sh does.
    let said = run(&db.admin, SET_ASIDE).await.unwrap();
    assert_eq!(
        said,
        "history rows about pauses and moved dates set aside: 3 (projects: 1)"
    );
    assert_eq!(run(&db.admin, SET_ASIDE).await.unwrap(), said);
    assert_eq!(old_release_reads(&db, riya, p).await, Ok(2));
    // Nobody the portal runs as can read them.
    let notifier = db.notifier_pool().await.unwrap();
    for pool in [&db.app, &notifier] {
        let e = sqlx::query("select 1 from app.rollback_history_held")
            .execute(pool)
            .await
            .unwrap_err();
        assert_eq!(
            e.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501"),
            "{e}"
        );
    }
    // The older release goes on writing, and an email it does not know waits, tried in vain.
    released(&s, p, lead, 6).await;
    sqlx::query(
        "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, \
             send_after, attempts, payload) \
         values ($1, 'project_paused', $2, 'email', 'k', 'held', $3, 40, '{}')",
    )
    .bind(s.id.as_uuid())
    .bind(riya.as_uuid())
    .bind(t(2))
    .execute(&db.admin)
    .await
    .unwrap();

    // Forward: the same rows, in their old places, and nobody is emailed again.
    assert_eq!(
        run(&db.admin, PUT_BACK).await.unwrap(),
        "history rows about pauses and moved dates put back: 3"
    );
    assert_eq!(
        run(&db.admin, PUT_BACK).await.unwrap(),
        "nothing was set aside"
    );
    let after = rows(&db.admin).await;
    assert_eq!(after.len(), 6);
    assert_eq!(after[..5], before[..], "ids, times, order and facts");
    assert_eq!(
        n(&db.admin, "select count(*) from app.notify_outbox").await,
        outbox + 1,
        "only the release written meanwhile"
    );
    assert_eq!(
        n(
            &db.admin,
            "select attempts::bigint from app.notify_sends where idempotency_key = 'k'"
        )
        .await,
        0
    );
    assert_eq!(
        n(
            &db.admin,
            "select count(*) from pg_class where relname = 'rollback_history_held'"
        )
        .await,
        0
    );
    // The emailing trigger is on again, and the history is append-only as before.
    released(&s, p, lead, 7).await;
    assert_eq!(
        n(&db.admin, "select count(*) from app.notify_outbox").await,
        outbox + 2
    );
    let e = with_user(&db.app, lead, async |c| {
        sqlx::query("delete from app.project_history")
            .execute(c)
            .await
    })
    .await;
    assert!(e.is_err());

    // A second rollback works like the first.
    run(&db.admin, SET_ASIDE).await.unwrap();
    assert_eq!(old_release_reads(&db, riya, p).await, Ok(4));
    // A history row that is not its copy stops the way back, and nothing changes.
    sqlx::query(
        "insert into app.project_history (id, studio_id, project_id, kind, at, happened_on, \
             actor_side, actor_id, subject_id, facts) \
         select id, studio_id, project_id, 'finals_released', at, happened_on, actor_side, actor_id, \
                subject_id, '{}' from app.rollback_history_held order by seq limit 1",
    )
    .execute(&db.admin)
    .await
    .unwrap();
    let e = run(&db.admin, PUT_BACK).await.unwrap_err();
    assert!(
        e.to_string()
            .contains("put_back: 1 of 3 history rows would not be as they were"),
        "{e}"
    );
    assert_eq!(
        n(&db.admin, "select count(*) from app.rollback_history_held").await,
        3
    );
}
