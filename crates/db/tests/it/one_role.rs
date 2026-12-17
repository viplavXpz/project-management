//! One role per person (owner decision, 10 Dec 2026; migration 0089): a studio membership or a
//! sales grant, never both; "Takes leads" for Admins; Lead is called Lead Artist.

use std::borrow::Cow;
use std::collections::BTreeMap;

use chrono::NaiveDate;
use db::roles::seed_builtin_roles;
use db::sales::testing as fx;
use db::sales::with_system;
use db::testing::{NewComment, NewFile, NewVersion, TestDb, UserStatus};
use db::tx::with_user;
use domain::capability::Cap;
use domain::clock::SystemClock;
use domain::ids::UserId;
use domain::principal::Side;
use sqlx::migrate::{Migration, Migrator};
use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection, PgPool};
use uuid::Uuid;

fn sqlstate(e: &sqlx::Error) -> Option<String> {
    e.as_database_error()
        .and_then(|d| d.code())
        .map(|c| c.to_string())
}

async fn grant(db: &TestDb, user: UserId, role: domain::ids::RoleId) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.sales_grants (user_id, studio_id, role_id) \
         select $1, studio_id, $2 from app.users where id = $1",
    )
    .bind(user.as_uuid())
    .bind(role.as_uuid())
    .execute(&db.admin)
    .await
    .map(|_| ())
}

async fn membership(
    db: &TestDb,
    user: UserId,
    role: domain::ids::RoleId,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.studio_memberships (user_id, studio_id, role_id) \
         select $1, studio_id, $2 from app.users where id = $1",
    )
    .bind(user.as_uuid())
    .bind(role.as_uuid())
    .execute(&db.admin)
    .await
    .map(|_| ())
}

async fn takes_leads(db: &TestDb, user: UserId) -> Result<(), sqlx::Error> {
    sqlx::query(
        "insert into app.sales_takes_leads (user_id, studio_id) \
         select $1, studio_id from app.users where id = $1",
    )
    .bind(user.as_uuid())
    .execute(&db.admin)
    .await
    .map(|_| ())
}

async fn has_takes_leads(db: &TestDb, user: UserId) -> bool {
    sqlx::query_scalar("select exists (select 1 from app.sales_takes_leads where user_id = $1)")
        .bind(user.as_uuid())
        .fetch_one(&db.admin)
        .await
        .unwrap()
}

async fn rep_ids(db: &TestDb, w: &fx::SalesWorld) -> Vec<(UserId, bool)> {
    with_system(&db.app, w.studio, async |c| {
        db::sales::access::sales_reps(c, w.studio).await
    })
    .await
    .unwrap()
    .into_iter()
    .map(|r| (r.user_id, r.is_lead))
    .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_database_refuses_a_studio_role_and_a_sales_role_together(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    // Even the schema owner: a grant beside a studio role, a studio role beside a grant.
    let e = grant(&db, w.artist, w.roles.sales_rep).await.unwrap_err();
    assert_eq!(sqlstate(&e).as_deref(), Some("23514"), "{e}");
    let e = membership(&db, w.rep_a, w.roles.artist).await.unwrap_err();
    assert_eq!(sqlstate(&e).as_deref(), Some("23514"), "{e}");
    let e = grant(&db, w.admin, w.roles.sales_lead).await.unwrap_err();
    assert_eq!(sqlstate(&e).as_deref(), Some("23514"), "{e}");
    // The Admin's sales access comes from the Admin role alone.
    with_user(&db.app, w.admin, async |c| {
        let n: i64 = sqlx::query_scalar("select count(*) from app.sales_grants")
            .fetch_one(c)
            .await?;
        assert_eq!(n, 3, "the sales lead and the two reps");
        Ok::<_, sqlx::Error>(())
    })
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_an_active_admin_takes_leads(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    for who in [w.artist, w.rep_a, w.lead] {
        let e = takes_leads(&db, who).await.unwrap_err();
        assert_eq!(sqlstate(&e).as_deref(), Some("23514"), "{who}: {e}");
    }
    let fxs = db::testing::StudioFixture {
        admin: db.admin.clone(),
        id: w.studio,
    };
    let gone = fxs
        .staff("Gita Gone", "gita@xperie.nz", w.roles.admin)
        .await
        .unwrap();
    fxs.set_user_status(gone, UserStatus::Deactivated)
        .await
        .unwrap();
    let e = takes_leads(&db, gone).await.unwrap_err();
    assert_eq!(sqlstate(&e).as_deref(), Some("23514"), "{e}");
    takes_leads(&db, w.admin).await.unwrap();
    assert!(has_takes_leads(&db, w.admin).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn takes_leads_goes_when_the_admin_stops_being_admin(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    takes_leads(&db, w.admin).await.unwrap();
    // Another Admin role row change that keeps Admin: nothing happens.
    sqlx::query("update app.studio_memberships set access_ends_on = null where user_id = $1")
        .bind(w.admin.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    assert!(has_takes_leads(&db, w.admin).await);
    sqlx::query("update app.studio_memberships set role_id = $2 where user_id = $1")
        .bind(w.admin.as_uuid())
        .bind(w.roles.lead.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    assert!(
        !has_takes_leads(&db, w.admin).await,
        "demoted to Lead Artist"
    );

    // And with the studio role itself.
    sqlx::query("update app.studio_memberships set role_id = $2 where user_id = $1")
        .bind(w.admin.as_uuid())
        .bind(w.roles.admin.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    takes_leads(&db, w.admin).await.unwrap();
    sqlx::query("delete from app.studio_memberships where user_id = $1")
        .bind(w.admin.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    assert!(!has_takes_leads(&db, w.admin).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_admin_who_takes_leads_is_a_rep(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let reps = rep_ids(&db, &w).await;
    assert!(!reps.iter().any(|(u, _)| *u == w.admin), "{reps:?}");
    takes_leads(&db, w.admin).await.unwrap();
    let reps = rep_ids(&db, &w).await;
    assert!(reps.contains(&(w.admin, true)), "{reps:?}");
    assert!(reps.contains(&(w.rep_a, false)) && reps.contains(&(w.lead, true)));
    // A rep sees the Admin among the reps too (the hand-over and cover pickers).
    let seen = with_user(&db.app, w.rep_a, async |c| {
        db::sales::access::sales_reps(c, w.studio).await
    })
    .await
    .unwrap();
    assert!(seen.iter().any(|r| r.user_id == w.admin));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn takes_leads_is_written_by_whoever_holds_sales_settings(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let write = async |who: UserId, on: bool| {
        with_user(&db.app, who, async |c| {
            let sql = if on {
                "insert into app.sales_takes_leads (user_id, studio_id) \
                 values ($1, app.current_studio_id())"
            } else {
                "delete from app.sales_takes_leads where user_id = $1"
            };
            sqlx::query(sql).bind(w.admin.as_uuid()).execute(c).await
        })
        .await
    };
    assert!(write(w.rep_a, true).await.is_err(), "a rep may not");
    write(w.lead, true).await.unwrap();
    assert!(has_takes_leads(&db, w.admin).await);
    let gone = write(w.rep_a, false).await.unwrap();
    assert_eq!(gone.rows_affected(), 0, "a rep may not take it away");
    write(w.admin, false).await.unwrap();
    assert!(!has_takes_leads(&db, w.admin).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn stranded_leads_are_told(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.admin), "Nord Home")
        .await
        .unwrap();
    fx::person(&mut c, co, "Sana Iqbal", "UNKNOWN", None)
        .await
        .unwrap();
    drop(c);
    let strands = async |who: UserId| -> bool {
        with_user(&db.app, w.admin, async |c| {
            sqlx::query_scalar("select app.sales_strands_leads($1)")
                .bind(who.as_uuid())
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    };
    assert!(
        strands(w.admin).await,
        "an Admin who owns leads and does not take leads"
    );
    assert!(!strands(w.rep_a).await, "nothing to strand");
    takes_leads(&db, w.admin).await.unwrap();
    assert!(!strands(w.admin).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_built_in_lead_is_called_lead_artist(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let name: String = sqlx::query_scalar("select name from app.roles where id = $1")
        .bind(w.roles.lead.as_uuid())
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(name, "Lead Artist");
}

// ---------------------------------------------------------------- the 0089 data step

fn url_with_db(base: &str, db: &str) -> String {
    let (head, _) = base.rsplit_once('/').expect("a database URL");
    format!("{head}/{db}")
}

async fn migrate(url: &str, keep: impl Fn(i64) -> bool) {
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

/// A sales company owned by `owner`, and its people (owned by `owner` too), as the schema before
/// 0097 held them (`app.sales_companies`); the fixtures write today's `app.companies`.
async fn old_company_with(
    c: &mut PgConnection,
    studio: domain::ids::StudioId,
    owner: UserId,
    name: &str,
    people: &[&str],
) {
    let co: Uuid = sqlx::query_scalar(
        "insert into app.sales_companies (studio_id, name, owner_id, country) \
         values ($1, $2, $3, 'IN') returning id",
    )
    .bind(studio.as_uuid())
    .bind(name)
    .bind(owner.as_uuid())
    .fetch_one(&mut *c)
    .await
    .unwrap();
    for person in people {
        let id = fx::person_alone(c, studio, Some(owner), person, "UNKNOWN", None)
            .await
            .unwrap();
        sqlx::query("update app.sales_people set company_id = $2 where id = $1")
            .bind(id.as_uuid())
            .bind(co)
            .execute(&mut *c)
            .await
            .unwrap();
    }
}

/// Who owns each sales person, by name.
async fn owners(admin: &PgPool) -> BTreeMap<String, Option<Uuid>> {
    sqlx::query_as::<_, (String, Option<Uuid>)>("select name, owner_id from app.sales_people")
        .fetch_all(admin)
        .await
        .unwrap()
        .into_iter()
        .collect()
}

/// A studio at 0088 where an Admin is also Sales lead and owns leads, an Artist is also a Sales
/// rep (owns leads, works on a project), one lead has no owner; then 0089.
#[tokio::test]
async fn upgrading_gives_everyone_one_role_and_moves_no_lead() {
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("MIGRATOR_DATABASE_URL");
    let name = format!("xp_one_role_{}", Uuid::now_v7().simple());
    let mut server = PgConnection::connect(&base).await.unwrap();
    sqlx::query(&format!("create database \"{name}\" template template0"))
        .execute(&mut server)
        .await
        .unwrap();
    let url = url_with_db(&base, &name);
    // A failure leaves the database behind (named for this run), as in upgrade_order.
    upgrade_world(&url).await;
    let _ = sqlx::query(&format!("drop database \"{name}\" with (force)"))
        .execute(&mut server)
        .await;
}

async fn upgrade_world(url: &str) {
    migrate(url, |v| v <= 88).await;
    let admin_pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(url)
        .await
        .unwrap();
    let db = TestDb::new(admin_pool.clone()).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut c = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut c, s.id).await.unwrap()
    };
    // A studio made before the rename still calls the role Lead.
    sqlx::query("update app.roles set name = 'Lead' where id = $1")
        .bind(roles.lead.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    let asha = s
        .staff("Asha Admin", "asha@xperie.nz", roles.admin)
        .await
        .unwrap();
    s.sales_grant(asha, roles.sales_lead).await.unwrap();
    let anil = s
        .staff("Anil Admin", "anil@xperie.nz", roles.admin)
        .await
        .unwrap();
    let arun = s
        .staff("Arun Artist", "arun@xperie.nz", roles.artist)
        .await
        .unwrap();
    s.sales_grant(arun, roles.sales_rep).await.unwrap();
    let lata = s
        .sales_staff("Lata Lead", "lata@xperie.nz", roles.sales_lead)
        .await
        .unwrap();
    // A custom role that runs the studio, held by someone who also sells: not the built-in
    // Admin, so they keep the sales role (the owner's rule).
    let runs = s
        .role(
            Side::Studio,
            "Studio manager",
            Some(domain::principal::ProjectScope::All),
            &[Cap::ProjectView, Cap::UsersManage, Cap::RolesManage],
        )
        .await
        .unwrap();
    let sunil = s
        .staff("Sunil Manager", "sunil@xperie.nz", runs)
        .await
        .unwrap();
    s.sales_grant(sunil, roles.sales_rep).await.unwrap();
    // Arun works on a project: a place on it, a milestone, a task, a comment to fix and a
    // version to check (QC); and he is signed in.
    // Before 0097 the table is still `app.client_companies` (the fixture writes `app.companies`).
    let company: Uuid = sqlx::query_scalar(
        "insert into app.client_companies (studio_id, name) values ($1, 'Acme') returning id",
    )
    .bind(s.id.as_uuid())
    .fetch_one(&db.admin)
    .await
    .unwrap();
    let company = domain::ids::ClientCompanyId(company);
    let project = s.project(company, "AC-1", "Acme film").await.unwrap();
    s.assign(project, arun).await.unwrap();
    s.assign(project, asha).await.unwrap();
    let day = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    let milestone = s
        .milestone(
            project,
            1,
            "Modelling",
            domain::planning::MilestoneKind::Review,
            day,
            day,
        )
        .await
        .unwrap();
    let slot = s.slot(milestone, 0, "Hero 16:9", asha).await.unwrap();
    let file = s
        .file(NewFile {
            media_kind: "image",
            source_format: "png",
            content_type: "image/png",
            ..NewFile::ready(project, "review", "a1.png", asha)
        })
        .await
        .unwrap();
    let version = s
        .version(NewVersion {
            items: &[(slot, file)],
            ..NewVersion::internal(milestone, 1, asha)
        })
        .await
        .unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(version)
        .fetch_one(&db.admin)
        .await
        .unwrap();
    let comment = s.comment(NewComment::studio(item, asha)).await.unwrap();
    sqlx::query(
        "insert into app.comment_assignments \
         (comment_id, studio_id, project_id, assignee_id, assigned_by, assigned_at) \
         select id, studio_id, project_id, $2, $3, now() from app.comments where id = $1",
    )
    .bind(comment)
    .bind(arun.as_uuid())
    .bind(asha.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.qc_requests (studio_id, project_id, version_id, asked_by, checker_id, asked_at) \
         select studio_id, project_id, id, $2, $3, now() from app.versions where id = $1",
    )
    .bind(version)
    .bind(asha.as_uuid())
    .bind(arun.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.sessions (studio_id, user_id, token_hash, expires_at, last_seen_at) \
         select studio_id, id, sha256(id::text::bytea), now() + interval '1 day', now() \
         from app.users where id = $1",
    )
    .bind(arun.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, project_id, studio_id, user_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(milestone.as_uuid())
    .bind(project.as_uuid())
    .bind(s.id.as_uuid())
    .bind(arun.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    s.task(milestone, 1, "Model the bottle", day, day, Some(arun))
        .await
        .unwrap();
    {
        let mut c = db.admin.acquire().await.unwrap();
        old_company_with(
            &mut c,
            s.id,
            asha,
            "Nord Home",
            &["Sana Iqbal", "Vikram Bose"],
        )
        .await;
        old_company_with(&mut c, s.id, arun, "Lumen Audio", &["Meena Iyer"]).await;
        fx::person_alone(&mut c, s.id, None, "Tara Joshi", "UNKNOWN", None)
            .await
            .unwrap();
        fx::person_alone(&mut c, s.id, Some(sunil), "Kiran Rao", "UNKNOWN", None)
            .await
            .unwrap();
    }
    let before = owners(&db.admin).await;
    let leads_of = |who: UserId| {
        before
            .values()
            .filter(|o| **o == Some(who.as_uuid()))
            .count()
    };
    assert_eq!((leads_of(asha), leads_of(arun), leads_of(sunil)), (2, 1, 1));

    migrate(url, |v| v == 89).await;

    // Nobody's lead changed owner; the ownerless one has none.
    assert_eq!(owners(&db.admin).await, before);
    assert_eq!(before["Tara Joshi"], None);

    let studio_role = async |u: UserId| -> Option<String> {
        sqlx::query_scalar(
            "select r.builtin_key from app.studio_memberships m join app.roles r on r.id = m.role_id \
             where m.user_id = $1",
        )
        .bind(u.as_uuid())
        .fetch_optional(&db.admin)
        .await
        .unwrap()
    };
    let sales_role = async |u: UserId| -> Option<String> {
        sqlx::query_scalar(
            "select r.builtin_key from app.sales_grants g join app.roles r on r.id = g.role_id \
             where g.user_id = $1",
        )
        .bind(u.as_uuid())
        .fetch_optional(&db.admin)
        .await
        .unwrap()
    };
    // Asha stays Admin, takes leads, holds no grant.
    assert_eq!(studio_role(asha).await.as_deref(), Some("admin"));
    assert_eq!(sales_role(asha).await, None);
    assert!(has_takes_leads(&db, asha).await);
    // Anil sold nothing: Admin, no Takes leads.
    assert_eq!(studio_role(anil).await.as_deref(), Some("admin"));
    assert!(!has_takes_leads(&db, anil).await);
    // Arun is a Sales rep only; his places and assignments on the project are gone.
    assert_eq!(studio_role(arun).await, None);
    assert_eq!(sales_role(arun).await.as_deref(), Some("sales_rep"));
    let left: (i64, i64, i64) = sqlx::query_as(
        "select (select count(*) from app.project_members where user_id = $1 and status = 'active'), \
                (select count(*) from app.milestone_assignees where user_id = $1), \
                (select count(*) from app.tasks where assignee_user_id = $1)",
    )
    .bind(arun.as_uuid())
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(left, (0, 0, 0));
    // His comment to fix is unassigned, the QC request goes back to Asha, he is signed out.
    let after: (i64, String, i64) = sqlx::query_as(
        "select (select count(*) from app.comment_assignments where assignee_id = $1), \
                (select state from app.qc_requests where checker_id = $1), \
                (select count(*) from app.sessions where user_id = $1)",
    )
    .bind(arun.as_uuid())
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(after, (0, "withdrawn".to_string(), 0));
    // Sunil runs no studio any more: a Sales rep who still owns and sees his lead.
    assert_eq!(studio_role(sunil).await, None);
    assert_eq!(sales_role(sunil).await.as_deref(), Some("sales_rep"));
    assert!(!has_takes_leads(&db, sunil).await);
    // Lata is untouched.
    assert_eq!(sales_role(lata).await.as_deref(), Some("sales_lead"));
    assert_eq!(studio_role(lata).await, None);

    // Each still sees and owns their leads, and is a rep.
    let own = async |who: UserId| -> i64 {
        with_user(&db.app, who, async |c| {
            sqlx::query_scalar("select count(*) from app.sales_people where owner_id = $1")
                .bind(who.as_uuid())
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    };
    assert_eq!(
        (own(asha).await, own(arun).await, own(sunil).await),
        (2, 1, 1)
    );
    let reps: Vec<(UserId, bool)> = with_system(&db.app, s.id, async |c| {
        db::sales::access::sales_reps(c, s.id).await
    })
    .await
    .unwrap()
    .into_iter()
    .map(|r| (r.user_id, r.is_lead))
    .collect();
    assert_eq!(
        reps,
        vec![(arun, false), (asha, true), (lata, true), (sunil, false)]
    );
    // Arun signs in as a sales person.
    let p = with_user(&db.app, arun, async |c| {
        db::principal_loader::load_principal(c, arun, &SystemClock).await
    })
    .await
    .unwrap()
    .expect("Arun still signs in");
    assert!(p.studio_role.is_none() && p.sales_role.is_some());
    assert_eq!(p.side, Side::Studio);
    // Audited, and Lead is Lead Artist.
    let audits: Vec<String> = sqlx::query_scalar(
        "select action from app.audit_events where data ->> 'reason' = 'one_role' order by action",
    )
    .fetch_all(&db.admin)
    .await
    .unwrap();
    assert_eq!(
        audits,
        [
            "comment.unassigned",
            "sales.role_changed",
            "sales.takes_leads_changed",
            "user.role_changed",
            "user.role_changed"
        ]
    );
    let lead: String = sqlx::query_scalar("select name from app.roles where id = $1")
        .bind(roles.lead.as_uuid())
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(lead, "Lead Artist");
    db.app.close().await;
    admin_pool.close().await;
}

/// A studio at 0088 run only by a custom role (users.manage + roles.manage, not the built-in
/// Admin) whose holder also sells: 0089 would move them to the sales role and leave nobody to
/// manage people and roles, so it fails loudly, naming the studio (review ruling 12).
#[tokio::test]
async fn upgrading_refuses_to_leave_a_studio_without_anyone_to_manage_it() {
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("MIGRATOR_DATABASE_URL");
    let name = format!("xp_one_role_{}", Uuid::now_v7().simple());
    let mut server = PgConnection::connect(&base).await.unwrap();
    sqlx::query(&format!("create database \"{name}\" template template0"))
        .execute(&mut server)
        .await
        .unwrap();
    let url = url_with_db(&base, &name);
    migrate(&url, |v| v <= 88).await;
    let admin_pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&url)
        .await
        .unwrap();
    let db = TestDb::new(admin_pool.clone()).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut c = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut c, s.id).await.unwrap()
    };
    let runs = s
        .role(
            Side::Studio,
            "Studio manager",
            Some(domain::principal::ProjectScope::All),
            &[Cap::ProjectView, Cap::UsersManage, Cap::RolesManage],
        )
        .await
        .unwrap();
    let sunil = s
        .staff("Sunil Manager", "sunil@xperie.nz", runs)
        .await
        .unwrap();
    s.sales_grant(sunil, roles.sales_rep).await.unwrap();
    admin_pool.close().await;

    let subset: Vec<Migration> = db::MIGRATOR
        .iter()
        .filter(|m| m.version == 89)
        .cloned()
        .collect();
    let migrator = Migrator {
        migrations: Cow::Owned(subset),
        ignore_missing: true,
        locking: true,
        no_tx: false,
    };
    let mut conn = PgConnection::connect(&url).await.unwrap();
    let e = migrator.run(&mut conn).await.unwrap_err().to_string();
    assert!(
        e.contains(&format!(
            "one role per person would leave studio {} with nobody who manages people and roles",
            s.id
        )),
        "{e}"
    );
    // Nothing of 0089 stayed: Sunil still holds both roles.
    let both: (i64, i64) = sqlx::query_as(
        "select (select count(*) from app.studio_memberships where user_id = $1), \
                (select count(*) from app.sales_grants where user_id = $1)",
    )
    .bind(sunil.as_uuid())
    .fetch_one(&mut conn)
    .await
    .unwrap();
    assert_eq!(both, (1, 1));
    conn.close().await.ok();
    let _ = sqlx::query(&format!("drop database \"{name}\" with (force)"))
        .execute(&mut server)
        .await;
}
