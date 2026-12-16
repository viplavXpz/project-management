//! Sales redesign Part 2 (0090): a status's shown code beside its key, and removing a status
//! with its people moved, as `xp_app` under forced RLS.

use chrono::{DateTime, TimeZone, Utc};
use db::sales::testing::{self as fx, SalesWorld};
use db::testing::TestDb;
use db::tx::with_user;
use domain::ids::UserId;
use sqlx::PgPool;
use uuid::Uuid;

fn t(h: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 10, h, 0, 0).unwrap()
}

async fn setup(pool: PgPool) -> (TestDb, SalesWorld) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    (db, w)
}

async fn shown(db: &TestDb, w: &SalesWorld, key: &str) -> Option<String> {
    sqlx::query_scalar(
        "select short_code from app.sales_statuses where studio_id = $1 and code = $2",
    )
    .bind(w.studio.as_uuid())
    .bind(key)
    .fetch_optional(&db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_status_has_a_shown_code_unique_in_the_studio(pool: PgPool) {
    let (db, w) = setup(pool).await;
    assert_eq!(shown(&db, &w, "CB").await.as_deref(), Some("CB"));
    // UX review 2.4 (0099): "New lead" is shown as NEW; its key stays UNKNOWN.
    assert_eq!(shown(&db, &w, "UNKNOWN").await.as_deref(), Some("NEW"));
    // The one seeded key longer than twelve.
    assert_eq!(
        shown(&db, &w, "DC_IRRELEVANT").await.as_deref(),
        Some("DC_IRREL")
    );
    let bad = |code: &'static str, key: &'static str| {
        let db = &db;
        let w = &w;
        async move {
            sqlx::query(
                "update app.sales_statuses set short_code = $3 where studio_id = $1 and code = $2",
            )
            .bind(w.studio.as_uuid())
            .bind(key)
            .bind(code)
            .execute(&db.admin)
            .await
        }
    };
    // Lower case, too long, a space: refused; taken: refused.
    for c in ["cb", "ABCDEFGHIJKLM", "A B", ""] {
        assert!(bad(c, "CB").await.is_err(), "{c}");
    }
    assert!(bad("NI", "CB").await.is_err());
    // A digit first and `_` are fine; the key stays.
    bad("2_CALL", "CB").await.unwrap();
    assert_eq!(shown(&db, &w, "CB").await.as_deref(), Some("2_CALL"));
    // A row written without one shows its key.
    sqlx::query(
        "insert into app.sales_statuses (studio_id, code, label, lane) values ($1, 'HOT', 'Hot', 'working')",
    )
    .bind(w.studio.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    assert_eq!(shown(&db, &w, "HOT").await.as_deref(), Some("HOT"));
}

async fn people_on(db: &TestDb, w: &SalesWorld, key: &str) -> i64 {
    sqlx::query_scalar("select count(*) from app.sales_people where studio_id = $1 and status = $2")
        .bind(w.studio.as_uuid())
        .bind(key)
        .fetch_one(&db.admin)
        .await
        .unwrap()
}

async fn remove(
    db: &TestDb,
    who: UserId,
    key: &str,
    move_to: Option<&str>,
) -> Result<Vec<(Uuid, Option<Uuid>)>, sqlx::Error> {
    let (key, move_to) = (key.to_string(), move_to.map(str::to_string));
    with_user(&db.app, who, async |c| {
        sqlx::query_as("select * from app.sales_status_remove($1, $2, $3)")
            .bind(&key)
            .bind(&move_to)
            .bind(t(10))
            .fetch_all(&mut *c)
            .await
    })
    .await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn removing_a_status_moves_everyones_people_and_writes_their_timeline(pool: PgPool) {
    let (db, w) = setup(pool).await;
    let mut c = db.admin.acquire().await.unwrap();
    let a = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let b = fx::company(&mut c, w.studio, Some(w.rep_b), "Beta")
        .await
        .unwrap();
    let pa = fx::person(&mut c, a, "Asha", "FOK", None).await.unwrap();
    let pb = fx::person(&mut c, b, "Bala", "FOK", None).await.unwrap();
    let keep = fx::person(&mut c, b, "Chitra", "CB", None).await.unwrap();
    sqlx::query("update app.sales_people set follow_up_on = '2026-12-20', next_try_at = now() where id = $1")
        .bind(pb.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    // A staged Apollo row that named the status, and one that did not.
    let job: Uuid = sqlx::query_scalar(
        "insert into app.sales_import_jobs (studio_id, source, created_at) values ($1, 'apollo', now()) returning id",
    )
    .bind(w.studio.as_uuid())
    .fetch_one(&mut *c)
    .await
    .unwrap();
    for (n, status) in [(2, "FOK"), (3, "CB")] {
        sqlx::query("insert into app.sales_import_rows (studio_id, job_id, n, data) values ($1, $2, $3, $4)")
            .bind(w.studio.as_uuid())
            .bind(job)
            .bind(n)
            .bind(serde_json::json!({ "mapped": { "name": "X", "status": status } }))
            .execute(&mut *c)
            .await
            .unwrap();
    }
    drop(c);

    // The count the settings screen asks for: everyone's people, for the sales lead only.
    let count = |who: UserId| {
        let db = &db;
        async move {
            with_user(&db.app, who, async |c| {
                sqlx::query_scalar::<_, Option<i64>>("select app.sales_status_people('FOK')")
                    .fetch_one(&mut *c)
                    .await
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(count(w.lead).await, Some(2));
    assert_eq!(count(w.rep_a).await, None);

    // A rep may not remove a status; nobody removes one of the nine.
    assert!(remove(&db, w.rep_a, "FOK", Some("CB")).await.is_err());
    for key in ["UNKNOWN", "NR", "RE", "NNF", "MS", "CO", "DC", "FU", "CB"] {
        let e = remove(&db, w.lead, key, Some("CB")).await.unwrap_err();
        assert!(e.to_string().contains("system_status"), "{key}: {e}");
    }
    // Not to itself, one that does not exist, a hidden one, nor to the three set one person at
    // a time (a meeting, a discovery call, onboarded): the database refuses them itself.
    sqlx::query(
        "update app.sales_statuses set hidden = true where studio_id = $1 and code = 'COLD'",
    )
    .bind(w.studio.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    for to in ["FOK", "NOPE", "COLD", "MS", "DC", "CO"] {
        let e = remove(&db, w.lead, "FOK", Some(to)).await.unwrap_err();
        assert!(e.to_string().contains("invalid_move_to"), "{to}: {e}");
    }
    assert_eq!(people_on(&db, &w, "FOK").await, 2, "nothing moved");

    // To Not interested (closed): both people move, their follow-ups and retries go.
    let mut moved = remove(&db, w.lead, "FOK", Some("NI")).await.unwrap();
    moved.sort();
    let mut want = vec![
        (pa.as_uuid(), Some(w.rep_a.as_uuid())),
        (pb.as_uuid(), Some(w.rep_b.as_uuid())),
    ];
    want.sort();
    assert_eq!(moved, want);
    assert_eq!(people_on(&db, &w, "FOK").await, 0);
    assert_eq!(people_on(&db, &w, "NI").await, 2);
    assert_eq!(shown(&db, &w, "FOK").await, None);
    let (lane, fu, retry): (String, Option<chrono::NaiveDate>, Option<DateTime<Utc>>) =
        sqlx::query_as(
            "select lane, follow_up_on, next_try_at from app.sales_people where id = $1",
        )
        .bind(pb.as_uuid())
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!((lane.as_str(), fu, retry), ("closed", None, None));
    let status_of_keep: String =
        sqlx::query_scalar("select status from app.sales_people where id = $1")
            .bind(keep.as_uuid())
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(status_of_keep, "CB");
    // One entry per moved person, by name, by the lead.
    let entries: Vec<(Uuid, Option<Uuid>, String, serde_json::Value)> = sqlx::query_as(
        "select person_id, actor_id, summary, data from app.sales_timeline where kind = 'status' order by person_id",
    )
    .fetch_all(&db.admin)
    .await
    .unwrap();
    assert_eq!(entries.len(), 2);
    for (_, actor, summary, data) in &entries {
        assert_eq!(*actor, Some(w.lead.as_uuid()));
        assert_eq!(
            summary,
            "Status changed from Find other KDM to Not interested: the status Find other KDM was removed"
        );
        assert_eq!(data["from"], "FOK");
        assert_eq!(data["to"], "NI");
        assert_eq!(data["from_label"], "Find other KDM");
        assert_eq!(data["to_label"], "Not interested");
    }
    // The staged row that named it names the new one.
    let staged: Vec<String> = sqlx::query_scalar(
        "select data #>> '{mapped,status}' from app.sales_import_rows order by n",
    )
    .fetch_all(&db.admin)
    .await
    .unwrap();
    assert_eq!(staged, ["NI", "CB"]);

    // A status nobody is on goes without a move.
    assert!(remove(&db, w.lead, "COLD", None).await.unwrap().is_empty());
    assert_eq!(shown(&db, &w, "COLD").await, None);
    // One with people and no move is refused by the database (the API asks first).
    let e = remove(&db, w.lead, "NI", None).await.unwrap_err();
    assert!(!e.to_string().contains("system_status"), "{e}");
    assert_eq!(people_on(&db, &w, "NI").await, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_key_once_used_on_the_timeline_stays_taken(pool: PgPool) {
    let (db, w) = setup(pool).await;
    let used = |key: &'static str| {
        let db = &db;
        async move {
            with_user(&db.app, w.lead, async |c| {
                sqlx::query_scalar::<_, bool>("select app.sales_status_key_used($1)")
                    .bind(key)
                    .fetch_one(&mut *c)
                    .await
            })
            .await
            .unwrap()
        }
    };
    assert!(used("CB").await);
    assert!(!used("HOT").await);
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Alpha")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Asha", "UNKNOWN", None)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, kind, summary, data) \
         values ($1, $2, now(), 'status', 'x', '{\"from\": \"HOT\", \"to\": \"UNKNOWN\"}')",
    )
    .bind(w.studio.as_uuid())
    .bind(p.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);
    assert!(used("HOT").await);
}
