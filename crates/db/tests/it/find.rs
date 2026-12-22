//! UI redesign (task A2, migration 0091): Find's reads (`db::find`) as `xp_app` under forced
//! row-level security, and the first status's default name "New lead".
//!
//! `cargo test -p db --test it -- find`

use std::borrow::Cow;

use db::find::{self, Pattern};
use db::sales::testing::{self as fx, SalesWorld};
use db::testing::TestDb;
use db::tx::with_user_read_only;
use domain::ids::UserId;
use sqlx::migrate::{Migration, Migrator};
use sqlx::{Connection, PgConnection, PgPool};
use uuid::Uuid;

// ---------------------------------------------------------------- "New lead" (0091)

pub(crate) fn url_with_db(base: &str, db: &str) -> String {
    let (head, _) = base.rsplit_once('/').expect("a database URL");
    format!("{head}/{db}")
}

pub(crate) async fn migrate(url: &str, keep: impl Fn(i64) -> bool) {
    let subset: Vec<Migration> = db::MIGRATOR
        .iter()
        .filter(|m| keep(m.version))
        .cloned()
        .collect();
    let migrator = Migrator {
        migrations: Cow::Owned(subset),
        ignore_missing: true,
        locking: true,
        no_tx: false,
    };
    let mut conn = PgConnection::connect(url).await.unwrap();
    migrator.run(&mut conn).await.unwrap();
}

/// A studio with the seeded statuses (as the owner).
pub(crate) async fn seeded_studio(conn: &mut PgConnection, name: &str) -> Uuid {
    let id: Uuid = sqlx::query_scalar("insert into app.studios (name) values ($1) returning id")
        .bind(name)
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    sqlx::query("select app.sales_seed_studio($1)")
        .bind(id)
        .execute(&mut *conn)
        .await
        .unwrap();
    id
}

pub(crate) async fn label(conn: &mut PgConnection, studio: Uuid, code: &str) -> String {
    sqlx::query_scalar("select label from app.sales_statuses where studio_id = $1 and code = $2")
        .bind(studio)
        .bind(code)
        .fetch_one(conn)
        .await
        .unwrap()
}

/// Four studios at 0090 (one renamed its first status, one still at "Unknown", one already
/// calls another status "New lead", one renamed another status only); then 0091; then a
/// studio made after it.
#[tokio::test]
async fn the_first_status_is_called_new_lead_only_where_it_was_never_renamed() {
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("MIGRATOR_DATABASE_URL");
    let name = format!("xp_new_lead_{}", Uuid::now_v7().simple());
    let mut server = PgConnection::connect(&base).await.unwrap();
    sqlx::query(&format!("create database \"{name}\" template template0"))
        .execute(&mut server)
        .await
        .unwrap();
    let url = url_with_db(&base, &name);
    // A failure leaves the database behind (named for this run), as in upgrade_order.
    upgrade_statuses(&url).await;
    let _ = sqlx::query(&format!("drop database \"{name}\" with (force)"))
        .execute(&mut server)
        .await;
}

async fn upgrade_statuses(url: &str) {
    migrate(url, |v| v <= 90).await;
    let mut c = PgConnection::connect(url).await.unwrap();
    let renamed = seeded_studio(&mut c, "Renamed").await;
    sqlx::query(
        "update app.sales_statuses set label = 'Fresh lead' where studio_id = $1 and code = 'UNKNOWN'",
    )
    .bind(renamed)
    .execute(&mut c)
    .await
    .unwrap();
    let untouched = seeded_studio(&mut c, "Untouched").await;
    let has_new_lead = seeded_studio(&mut c, "Has a New lead").await;
    sqlx::query(
        "insert into app.sales_statuses (studio_id, code, label, lane, position) \
         values ($1, 'NEWLEAD', 'New lead', 'working', 30)",
    )
    .bind(has_new_lead)
    .execute(&mut c)
    .await
    .unwrap();
    let other_renamed = seeded_studio(&mut c, "Other renamed").await;
    sqlx::query(
        "update app.sales_statuses set label = 'Ring back' where studio_id = $1 and code = 'CB'",
    )
    .bind(other_renamed)
    .execute(&mut c)
    .await
    .unwrap();
    assert_eq!(label(&mut c, untouched, "UNKNOWN").await, "Unknown");
    c.close().await.unwrap();

    migrate(url, |v| v == 91).await;

    let mut c = PgConnection::connect(url).await.unwrap();
    assert_eq!(
        label(&mut c, renamed, "UNKNOWN").await,
        "Fresh lead",
        "a renamed one keeps its name"
    );
    assert_eq!(label(&mut c, untouched, "UNKNOWN").await, "New lead");
    assert_eq!(
        label(&mut c, has_new_lead, "UNKNOWN").await,
        "Unknown",
        "never two statuses called New lead"
    );
    assert_eq!(label(&mut c, has_new_lead, "NEWLEAD").await, "New lead");
    assert_eq!(label(&mut c, other_renamed, "UNKNOWN").await, "New lead");
    assert_eq!(label(&mut c, other_renamed, "CB").await, "Ring back");
    // Nothing else moved: the key, the shown code, the other names.
    let (code, short): (String, String) = sqlx::query_as(
        "select code, short_code from app.sales_statuses where studio_id = $1 and position = 0",
    )
    .bind(untouched)
    .fetch_one(&mut c)
    .await
    .unwrap();
    assert_eq!((code.as_str(), short.as_str()), ("UNKNOWN", "UNKNOWN"));
    assert_eq!(label(&mut c, untouched, "CB").await, "Call back");

    // A studio made after the release.
    let fresh = seeded_studio(&mut c, "Fresh").await;
    assert_eq!(label(&mut c, fresh, "UNKNOWN").await, "New lead");
    let n: i64 = sqlx::query_scalar("select count(*) from app.sales_statuses where studio_id = $1")
        .bind(fresh)
        .fetch_one(&mut c)
        .await
        .unwrap();
    assert_eq!(n, 21);
    c.close().await.ok();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_studio_is_seeded_with_new_lead(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    assert_eq!(
        label(&mut c, w.studio.as_uuid(), "UNKNOWN").await,
        "New lead"
    );
}

// ---------------------------------------------------------------- Find's reads

async fn world(pool: PgPool) -> (TestDb, SalesWorld) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    (db, w)
}

async fn people_of(db: &TestDb, who: UserId, q: &str) -> Vec<String> {
    let pat = Pattern::new(q);
    with_user_read_only(&db.app, who, async |c| find::people(c, &pat, 5).await)
        .await
        .unwrap()
        .into_iter()
        .map(|p| p.name)
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_are_found_by_the_sales_row_rules(pool: PgPool) {
    let (db, w) = world(pool).await;
    let mut c = db.admin.acquire().await.unwrap();
    let mine = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    fx::person(&mut c, mine, "Anita Rao", "UNKNOWN", Some("+919876501234"))
        .await
        .unwrap();
    let theirs = fx::company(&mut c, w.studio, Some(w.rep_b), "Northwind")
        .await
        .unwrap();
    fx::person(&mut c, theirs, "Anita Shah", "CB", Some("+919811100000"))
        .await
        .unwrap();
    drop(c);

    assert_eq!(people_of(&db, w.rep_a, "anita").await, ["Anita Rao"]);
    assert_eq!(people_of(&db, w.rep_b, "anita").await, ["Anita Shah"]);
    assert_eq!(
        people_of(&db, w.lead, "anita").await,
        ["Anita Rao", "Anita Shah"]
    );
    assert!(people_of(&db, w.artist, "anita").await.is_empty());
    // By company name and by a number's digits, still by the row rules.
    assert_eq!(people_of(&db, w.rep_a, "brightleaf").await, ["Anita Rao"]);
    assert!(people_of(&db, w.rep_b, "brightleaf").await.is_empty());
    assert_eq!(people_of(&db, w.lead, "98765").await, ["Anita Rao"]);
    assert!(people_of(&db, w.rep_b, "98765").await.is_empty());
    // A LIKE wildcard is a plain character.
    assert!(people_of(&db, w.lead, "a%a").await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn projects_are_the_ones_the_list_shows(pool: PgPool) {
    let (db, w) = world(pool).await;
    let s = db::testing::StudioFixture {
        admin: db.admin.clone(),
        id: w.studio,
    };
    let co = s.client_company("Kestrel Films").await.unwrap();
    let on = s.project(co, "KES-1", "Kestrel Alpha").await.unwrap();
    s.project(co, "KES-2", "Kestrel Beta").await.unwrap();
    let old = s.project(co, "KES-3", "Kestrel Old").await.unwrap();
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(old.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    let freelancer = s
        .freelancer(
            "Fay Freelancer",
            "fay@xperie.nz",
            w.roles.freelancer,
            chrono::NaiveDate::from_ymd_opt(2099, 1, 1).unwrap(),
        )
        .await
        .unwrap();
    s.assign(on, freelancer).await.unwrap();

    let pat = Pattern::new("kestrel");
    let names = |who: UserId| {
        let db = &db;
        let pat = &pat;
        async move {
            with_user_read_only(&db.app, who, async |c| find::projects(c, pat, 5).await)
                .await
                .unwrap()
                .into_iter()
                .map(|p| (p.name, p.company))
                .collect::<Vec<_>>()
        }
    };
    // Archived projects are left out, as on the Projects list.
    assert_eq!(
        names(w.admin).await,
        [
            ("Kestrel Alpha".to_string(), "Kestrel Films".to_string()),
            ("Kestrel Beta".to_string(), "Kestrel Films".to_string())
        ]
    );
    assert_eq!(
        names(freelancer).await,
        [("Kestrel Alpha".to_string(), "Kestrel Films".to_string())]
    );
    assert!(names(w.rep_a).await.is_empty());
    // By code too.
    let pat = Pattern::new("KES-2");
    let by_code = with_user_read_only(&db.app, w.admin, async |c| find::projects(c, &pat, 5).await)
        .await
        .unwrap();
    assert_eq!(by_code.len(), 1);
    assert_eq!(by_code[0].code, "KES-2");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_name_that_starts_with_the_text_comes_first(pool: PgPool) {
    let (db, w) = world(pool).await;
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Acme")
        .await
        .unwrap();
    for n in ["Varun Mehta", "Arun Das", "Tarun Iyer", "Arun Bose"] {
        fx::person(&mut c, co, n, "NR", None).await.unwrap();
    }
    drop(c);
    assert_eq!(
        people_of(&db, w.rep_a, "arun").await,
        ["Arun Bose", "Arun Das", "Tarun Iyer", "Varun Mehta"]
    );
    let pat = Pattern::new("arun");
    let three = with_user_read_only(&db.app, w.rep_a, async |c| find::people(c, &pat, 3).await)
        .await
        .unwrap();
    assert_eq!(three.len(), 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn staff_are_studio_people_with_their_role(pool: PgPool) {
    let (db, w) = world(pool).await;
    let s = db::testing::StudioFixture {
        admin: db.admin.clone(),
        id: w.studio,
    };
    let co = s.client_company("Ravindra Films").await.unwrap();
    s.client(co, "Ravindra Client", "ravindra@client.com")
        .await
        .unwrap();
    let pat = Pattern::new("ravi");
    let hits = with_user_read_only(&db.app, w.admin, async |c| find::staff(c, &pat, 5).await)
        .await
        .unwrap();
    let got: Vec<(String, Option<String>)> = hits.into_iter().map(|h| (h.name, h.role)).collect();
    // A client is not studio staff.
    assert_eq!(
        got,
        [("Ravi Rep".to_string(), Some("Sales rep".to_string()))]
    );
    // By email.
    let pat = Pattern::new("asha@");
    let hits = with_user_read_only(&db.app, w.admin, async |c| find::staff(c, &pat, 5).await)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].role.as_deref(), Some("Admin"));
}

// R39: an email is matched on its local part (before the @), or from its start; never inside the
// studio's domain, which every colleague shares.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn staff_emails_match_on_their_local_part_only(pool: PgPool) {
    let (db, w) = world(pool).await;
    let s = db::testing::StudioFixture {
        admin: db.admin.clone(),
        id: w.studio,
    };
    s.staff("Mia Artist", "mx.artist@xperie.nz", w.roles.artist)
        .await
        .unwrap();
    let staff = |q: &'static str| {
        let db = &db;
        async move {
            let pat = Pattern::new(q);
            with_user_read_only(&db.app, w.admin, async |c| find::staff(c, &pat, 10).await)
                .await
                .unwrap()
                .into_iter()
                .map(|h| h.name)
                .collect::<Vec<_>>()
        }
    };
    // Inside the domain: no one (it would be everyone).
    assert!(staff("pe").await.is_empty());
    assert!(staff("xperie").await.is_empty());
    assert!(staff("nz").await.is_empty());
    // The start of the local part, and inside it, still find the colleague.
    assert_eq!(staff("mx").await, ["Mia Artist"]);
    assert_eq!(staff("artis").await, ["Arun Artist", "Mia Artist"]);
    // A whole address typed from its start.
    assert_eq!(staff("mx.artist@xp").await, ["Mia Artist"]);
}
