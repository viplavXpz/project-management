//! Plan 6 S2: the project's client contact (`app.project_contact`, the creator default, the
//! backfill) and the studio note's `send_to_client` flag. Under the real `xp_app` login.
//! Owner override (1 Dec 2026): no WhatsApp, so the function returns a name and an email only.

use chrono::{DateTime, TimeZone, Utc};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, StudioFixture, TestDb, UserStatus};
use db::tx::with_user;
use domain::ids::{ClientCompanyId, ProjectId, UserId};
use sqlx::PgPool;
use uuid::Uuid;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).single().unwrap()
}

struct World {
    db: TestDb,
    s: StudioFixture,
    roles: BuiltinRoles,
    lena: UserId,
    riya: UserId,
    other_client: UserId,
    kestrel: ClientCompanyId,
    project: ProjectId,
}

/// Lead Lena; client lead Riya on Alpha; a client of another company on another project.
async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut c = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut c, s.id).await.unwrap()
    };
    let lena = s
        .staff("Lena Lead", "lena@xperie.nz", roles.lead)
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(kestrel, "Riya", "riya@kestrel.com").await.unwrap();
    let project = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    s.member(project, riya, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let falcon = s.client_company("Falcon").await.unwrap();
    let other_client = s.client(falcon, "Omar", "omar@falcon.com").await.unwrap();
    let p2 = s.project(falcon, "FAL-1", "Beta").await.unwrap();
    s.member(
        p2,
        other_client,
        Some(roles.client_lead),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    World {
        db,
        s,
        roles,
        lena,
        riya,
        other_client,
        kestrel,
        project,
    }
}

async fn set_contact(w: &World, user: Option<UserId>) {
    sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
        .bind(w.project.as_uuid())
        .bind(user.map(|u| u.as_uuid()))
        .execute(&w.db.admin)
        .await
        .unwrap();
}

async fn contact_of(w: &World, project: ProjectId) -> Option<Uuid> {
    sqlx::query_scalar("select contact_user_id from app.projects where id = $1")
        .bind(project.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn read_as(w: &World, who: UserId) -> Option<db::contact::ContactRow> {
    with_user(&w.db.app, who, async |c| {
        db::contact::for_client(c, w.project).await
    })
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn contact_function_is_scoped(pool: PgPool) {
    let w = world(pool).await;
    set_contact(&w, Some(w.lena)).await;
    let got = read_as(&w, w.riya)
        .await
        .expect("the project's client reads it");
    assert_eq!(got.name, "Lena Lead");
    assert_eq!(got.email.as_deref(), Some("lena@xperie.nz"));
    // A client of another company reads nothing.
    assert_eq!(read_as(&w, w.other_client).await, None);
    // An unknown project is empty.
    let none = with_user(&w.db.app, w.riya, async |c| {
        db::contact::for_client(c, ProjectId(Uuid::now_v7())).await
    })
    .await
    .unwrap();
    assert_eq!(none, None);
    // The function returns exactly two columns: no id, no phone, no number.
    let cols: Vec<String> = sqlx::query_scalar(
        "select a.attname::text from pg_proc p \
         cross join lateral unnest(p.proargnames, p.proargmodes) as a(attname, mode) \
         where p.proname = 'project_contact' and a.mode = 't' order by 1",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(cols, vec!["display_name".to_string(), "email".to_string()]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deactivated_contact_disappears(pool: PgPool) {
    let w = world(pool).await;
    set_contact(&w, Some(w.lena)).await;
    assert!(read_as(&w, w.riya).await.is_some());
    w.s.set_user_status(w.lena, UserStatus::Deactivated)
        .await
        .unwrap();
    assert_eq!(read_as(&w, w.riya).await, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn freelancer_never_returned(pool: PgPool) {
    let w = world(pool).await;
    // A freelancer in a role that even holds studio_note.post.
    let fl =
        w.s.freelancer(
            "Fay Freelance",
            "fay@example.com",
            w.roles.lead,
            chrono::NaiveDate::from_ymd_opt(2027, 1, 31).unwrap(),
        )
        .await
        .unwrap();
    set_contact(&w, Some(fl)).await;
    assert_eq!(read_as(&w, w.riya).await, None);
    let ok: bool = sqlx::query_scalar("select app.contact_eligible_raw($1, $2)")
        .bind(fl.as_uuid())
        .bind(w.s.id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert!(!ok);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn default_contact_is_the_creator(pool: PgPool) {
    let w = world(pool).await;
    // An artist (no studio_note.post) creating a project gives no default; a Lead does.
    let artist =
        w.s.staff("Ari Artist", "ari@xperie.nz", w.roles.artist)
            .await
            .unwrap();
    let mut made = Vec::new();
    for (who, code) in [(w.lena, "KES-2"), (artist, "KES-3")] {
        let id = Uuid::now_v7();
        // Creating needs a role that reaches every project; the Artist's insert is refused by
        // the insert policy, so this part of the test uses the owner connection with the
        // context user set, which is what the trigger reads.
        let mut tx = w.db.admin.begin().await.unwrap();
        sqlx::query("select set_config('app.user_id', $1, true)")
            .bind(who.as_uuid().to_string())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query(
            "insert into app.projects (id, studio_id, client_company_id, code, name) \
             values ($1, $2, $3, $4, $4)",
        )
        .bind(id)
        .bind(w.s.id.as_uuid())
        .bind(w.kestrel.as_uuid())
        .bind(code)
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
        made.push(contact_of(&w, ProjectId(id)).await);
    }
    assert_eq!(made, vec![Some(w.lena.as_uuid()), None]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn backfill_from_audit(pool: PgPool) {
    let w = world(pool).await;
    let artist =
        w.s.staff("Ari Artist", "ari@xperie.nz", w.roles.artist)
            .await
            .unwrap();
    // Projects created "before the migration": by the Lead, by the artist, and one whose earliest
    // `project.created` entry is the artist's (the earliest entry wins).
    let mut ids = Vec::new();
    for (code, actors) in [
        ("OLD-1", vec![(w.lena, 1)]),
        ("OLD-2", vec![(artist, 1)]),
        ("OLD-3", vec![(w.lena, 5), (artist, 2)]),
    ] {
        let id = w.s.project(w.kestrel, code, code).await.unwrap();
        for (actor, hour) in actors {
            sqlx::query(
                "insert into app.audit_events \
                 (studio_id, actor_user_id, action, target_type, target_id, at) \
                 values ($1, $2, 'project.created', 'project', $3, $4)",
            )
            .bind(w.s.id.as_uuid())
            .bind(actor.as_uuid())
            .bind(id.as_uuid())
            .bind(t0() + chrono::Duration::hours(hour))
            .execute(&w.db.admin)
            .await
            .unwrap();
        }
        ids.push(id);
    }
    // Run the migration's own backfill statement (text taken from the file).
    let sql = include_str!("../../migrations/0026_client_home.sql");
    let start = sql.find("update app.projects p").unwrap();
    let end = start + sql[start..].find(";\n").unwrap() + 1;
    sqlx::query(&sql[start..end])
        .execute(&w.db.admin)
        .await
        .unwrap();
    let mut got = Vec::new();
    for id in &ids {
        got.push(contact_of(&w, *id).await);
    }
    assert_eq!(got, vec![Some(w.lena.as_uuid()), None, None]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_flag_needs_a_body_in_sql(pool: PgPool) {
    let w = world(pool).await;
    let empty = with_user(&w.db.app, w.lena, async |c| {
        db::notes::post(c, w.project, "", w.lena, t0(), true).await
    })
    .await;
    let e = empty.expect_err("an empty note cannot be flagged");
    assert_eq!(
        e.as_database_error().and_then(|d| d.constraint()),
        Some("studio_notes_send_needs_body")
    );
    let id = with_user(&w.db.app, w.lena, async |c| {
        db::notes::post(c, w.project, "Cut 2 is up", w.lena, t0(), true).await
    })
    .await
    .unwrap();
    let flag: bool =
        sqlx::query_scalar("select send_to_client from app.studio_notes where id = $1")
            .bind(id)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert!(flag);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_logins_counts_active_members_only(pool: PgPool) {
    let w = world(pool).await;
    let count = |w: &World| {
        let (db, project, lena) = (w.db.app.clone(), w.project, w.lena);
        async move {
            with_user(&db, lena, async |c| {
                db::contact::client_logins(c, project).await
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(count(&w).await, 1);
    for (name, email, status, deactivate) in [
        ("Removed", "r@kestrel.com", MemberStatus::Removed, false),
        ("Invited", "i@kestrel.com", MemberStatus::Invited, false),
        ("Gone", "g@kestrel.com", MemberStatus::Active, true),
    ] {
        let u = w.s.client(w.kestrel, name, email).await.unwrap();
        w.s.member(w.project, u, Some(w.roles.client_reviewer), status)
            .await
            .unwrap();
        if deactivate {
            w.s.set_user_status(u, UserStatus::Deactivated)
                .await
                .unwrap();
        }
    }
    assert_eq!(count(&w).await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_cannot_change_the_contact(pool: PgPool) {
    let w = world(pool).await;
    let r = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
            .bind(w.project.as_uuid())
            .bind(w.lena.as_uuid())
            .execute(&mut *c)
            .await
    })
    .await;
    // Either no row is updatable for a client outside a change window, or the guard refuses;
    // in no case does the contact change.
    let _ = r;
    assert_eq!(contact_of(&w, w.project).await, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn eligibility_question_is_studio_only(pool: PgPool) {
    let w = world(pool).await;
    let ask = |who: UserId| {
        let (db, lena, studio) = (w.db.app.clone(), w.lena, w.s.id);
        async move {
            with_user(&db, who, async |c| {
                sqlx::query_scalar::<_, bool>("select app.contact_eligible($1, $2)")
                    .bind(lena.as_uuid())
                    .bind(studio.as_uuid())
                    .fetch_one(&mut *c)
                    .await
            })
            .await
            .unwrap()
        }
    };
    assert!(ask(w.lena).await, "a studio person may ask");
    assert!(!ask(w.riya).await, "a client always gets false");
    // The client cannot reach the internal form at all.
    let r = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query_scalar::<_, bool>("select app.contact_eligible_raw($1, $2)")
            .bind(w.lena.as_uuid())
            .bind(w.s.id.as_uuid())
            .fetch_one(&mut *c)
            .await
    })
    .await;
    assert!(r.is_err(), "contact_eligible_raw is not granted");
}
