//! Sales redesign Part 2 (0090): a status's shown code beside its key, and removing a status
//! with its people moved, as `xp_app` under forced RLS.

use crate::find::{label, migrate, seeded_studio, url_with_db};
use chrono::{DateTime, TimeZone, Utc};
use db::sales::testing::{self as fx, SalesWorld};
use db::testing::TestDb;
use db::tx::with_user;
use domain::ids::UserId;
use sqlx::Connection;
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

// ---------------------------------------------------------------- Words and FU (0132)

/// A studio at 0131 with the built-in Sales lead role, `role` and the FU label `fu`.
async fn studio_before_0132(c: &mut sqlx::PgConnection, name: &str, role: &str, fu: &str) -> Uuid {
    let id = seeded_studio(c, name).await;
    sqlx::query(
        "insert into app.roles (studio_id, side, name, project_scope, is_builtin, builtin_key, area) \
         values ($1, 'studio', $2, 'all', true, 'sales_lead', 'sales')",
    )
    .bind(id)
    .bind(role)
    .execute(&mut *c)
    .await
    .unwrap();
    sqlx::query("update app.sales_statuses set label = $2 where studio_id = $1 and code = 'FU'")
        .bind(id)
        .bind(fu)
        .execute(&mut *c)
        .await
        .unwrap();
    id
}

/// The Sales lead role's name, FU's label and whether FU asks for a date.
async fn words(c: &mut sqlx::PgConnection, studio: Uuid) -> (String, String, bool) {
    sqlx::query_as(
        "select r.name, s.label, s.needs_follow_up from app.roles r \
         join app.sales_statuses s on s.studio_id = r.studio_id and s.code = 'FU' \
         where r.studio_id = $1 and r.builtin_key = 'sales_lead'",
    )
    .bind(studio)
    .fetch_one(c)
    .await
    .unwrap()
}

async fn hidden(c: &mut sqlx::PgConnection, studio: Uuid) -> bool {
    sqlx::query_scalar(
        "select hidden from app.sales_statuses where studio_id = $1 and code = 'UNKNOWN'",
    )
    .bind(studio)
    .fetch_one(c)
    .await
    .unwrap()
}

#[tokio::test]
async fn the_new_words_replace_only_the_default_ones() {
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("MIGRATOR_DATABASE_URL");
    let name = format!("xp_words_{}", Uuid::now_v7().simple());
    let mut server = sqlx::PgConnection::connect(&base).await.unwrap();
    sqlx::query(&format!("create database \"{name}\" template template0"))
        .execute(&mut server)
        .await
        .unwrap();
    let url = url_with_db(&base, &name);
    upgrade_words(&url).await;
    let _ = sqlx::query(&format!("drop database \"{name}\" with (force)"))
        .execute(&mut server)
        .await;
}

async fn upgrade_words(url: &str) {
    migrate(url, |v| v <= 131).await;
    let mut c = sqlx::PgConnection::connect(url).await.unwrap();
    let untouched =
        studio_before_0132(&mut c, "Untouched", "Sales lead", "Fresh unqualified lead").await;
    let renamed = studio_before_0132(&mut c, "Renamed", "Head of sales", "Cold call").await;
    // One lead still holds UNKNOWN here.
    let holding =
        studio_before_0132(&mut c, "Holding", "Sales lead", "Fresh unqualified lead").await;
    sqlx::query(
        "insert into app.sales_people (studio_id, name, status, lane) \
         values ($1, 'Old Lead', 'UNKNOWN', 'working')",
    )
    .bind(holding)
    .execute(&mut c)
    .await
    .unwrap();
    c.close().await.unwrap();

    migrate(url, |v| v == 132).await;

    let mut c = sqlx::PgConnection::connect(url).await.unwrap();
    assert_eq!(
        words(&mut c, untouched).await,
        (
            "Sales manager".into(),
            "Fresh Unqualified Lead".into(),
            false
        )
    );
    assert_eq!(
        words(&mut c, renamed).await,
        ("Head of sales".into(), "Cold call".into(), false),
        "names an Admin changed stay; FU needs no date all the same"
    );
    assert!(hidden(&mut c, untouched).await);
    assert!(!hidden(&mut c, holding).await);
    // A studio made after the release.
    let fresh = seeded_studio(&mut c, "Fresh").await;
    assert_eq!(label(&mut c, fresh, "FU").await, "Fresh Unqualified Lead");
    assert_eq!(label(&mut c, fresh, "UNKNOWN").await, "New lead");
    assert!(hidden(&mut c, fresh).await);
    let asks: bool = sqlx::query_scalar(
        "select needs_follow_up from app.sales_statuses where studio_id = $1 and code = 'FU'",
    )
    .bind(fresh)
    .fetch_one(&mut c)
    .await
    .unwrap();
    assert!(!asks);
    c.close().await.ok();
}

// ---------------------------------------------------------------- 0132 to 0134 on live's state

#[tokio::test]
async fn an_upgrade_from_lives_state_keeps_what_the_studio_has() {
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("MIGRATOR_DATABASE_URL");
    let name = format!("xp_live_{}", Uuid::now_v7().simple());
    let mut server = sqlx::PgConnection::connect(&base).await.unwrap();
    sqlx::query(&format!("create database \"{name}\" template template0"))
        .execute(&mut server)
        .await
        .unwrap();
    let url = url_with_db(&base, &name);
    upgrade_live(&url).await;
    let _ = sqlx::query(&format!("drop database \"{name}\" with (force)"))
        .execute(&mut server)
        .await;
}

/// (code, label, hidden) of the studio's statuses, in order.
async fn all_statuses(c: &mut sqlx::PgConnection, studio: Uuid) -> Vec<(String, String, bool)> {
    sqlx::query_as(
        "select code, label, hidden from app.sales_statuses where studio_id = $1 \
         order by position, code",
    )
    .bind(studio)
    .fetch_all(c)
    .await
    .unwrap()
}

async fn upgrade_live(url: &str) {
    migrate(url, |v| v <= 131).await;
    let mut c = sqlx::PgConnection::connect(url).await.unwrap();
    let live = studio_before_0132(&mut c, "Live", "Sales lead", "Fresh unqualified lead").await;
    // Another studio where somebody already made a "Sales manager" role.
    let taken = studio_before_0132(&mut c, "Taken", "Sales lead", "Fresh unqualified lead").await;
    sqlx::query(
        "insert into app.roles (studio_id, side, name, project_scope, is_builtin, area) \
         values ($1, 'studio', 'Sales manager', 'all', false, 'sales')",
    )
    .bind(taken)
    .execute(&mut c)
    .await
    .unwrap();
    sqlx::query(
        "delete from app.sales_statuses where studio_id = $1 and code in ('UNKNOWN', 'UNFIT')",
    )
    .bind(live)
    .execute(&mut c)
    .await
    .unwrap();
    sqlx::query(
        "update app.sales_statuses set hidden = true \
         where studio_id = $1 and code in ('NNF', 'IN', 'RE')",
    )
    .bind(live)
    .execute(&mut c)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.sales_people (studio_id, name, status, lane) \
         values ($1, 'Fresh Lead', 'FU', 'working')",
    )
    .bind(live)
    .execute(&mut c)
    .await
    .unwrap();
    let before = all_statuses(&mut c, live).await;
    c.close().await.unwrap();

    migrate(url, |v| (132..=134).contains(&v)).await;

    let mut c = sqlx::PgConnection::connect(url).await.unwrap();
    let want: Vec<(String, String, bool)> = before
        .into_iter()
        .map(|(code, label, hidden)| match code.as_str() {
            "FU" => (code, "Fresh Unqualified Lead".into(), hidden),
            _ => (code, label, hidden),
        })
        .collect();
    assert_eq!(all_statuses(&mut c, live).await, want);
    let fresh: String = sqlx::query_scalar(
        "insert into app.sales_people (studio_id, name) values ($1, 'New Lead') returning status",
    )
    .bind(live)
    .fetch_one(&mut c)
    .await
    .unwrap();
    assert_eq!(fresh, "FU");
    assert_eq!(words(&mut c, live).await.0, "Sales manager");
    assert_eq!(
        words(&mut c, taken).await.0,
        "Sales lead",
        "the name is taken"
    );
    let templates: (i64, i64, i64) = sqlx::query_as(
        "select (select count(*) from app.sales_wa_templates \
                  where studio_id = $1 and name like 'meeting_reminder%'), \
                (select count(*) from app.sales_wa_templates \
                  where studio_id = $1 and name like 'meeting_reminder%' and active), \
                (select count(*) from app.sales_email_templates \
                  where studio_id = $1 and name = 'Meeting reminder' and active)",
    )
    .bind(live)
    .fetch_one(&mut c)
    .await
    .unwrap();
    assert_eq!(templates, (2, 0, 1));
    // The words migration run a second time changes nothing.
    let roles = async |c: &mut sqlx::PgConnection| -> Vec<(Uuid, String)> {
        sqlx::query_as("select id, name from app.roles order by id")
            .fetch_all(c)
            .await
            .unwrap()
    };
    let (roles_once, statuses_once) = (roles(&mut c).await, all_statuses(&mut c, live).await);
    sqlx::raw_sql(include_str!("../../migrations/0132_words_and_fu.sql"))
        .execute(&mut c)
        .await
        .unwrap();
    assert_eq!(roles(&mut c).await, roles_once);
    assert_eq!(all_statuses(&mut c, live).await, statuses_once);
    c.close().await.ok();
}
