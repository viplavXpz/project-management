//! One company record (migration 0097; design "One company record" with its 15 Dec section): who
//! reads a company and its sales part, the write functions' rules, merging, and the move of
//! today's two tables into one.

use std::borrow::Cow;

use chrono::NaiveDate;
use db::companies::{self as co, Fail, Filter, Stage};
use db::roles::seed_builtin_roles;
use db::sales::testing as fx;
use db::testing::{StudioFixture, TestDb};
use db::tx::with_user;
use domain::ids::{ClientCompanyId, StudioId, UserId};
use sqlx::migrate::{Migration, Migrator};
use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection, PgPool};
use uuid::Uuid;

fn sqlstate(e: &sqlx::Error) -> Option<String> {
    e.as_database_error()
        .and_then(|d| d.code())
        .map(|c| c.into_owned())
}

fn now() -> chrono::DateTime<chrono::Utc> {
    chrono::Utc::now()
}

/// A studio with sales and studio people; prospect P (a person of rep A, notes "budget 40k");
/// client C (a person of rep A and one of rep B, notes "paid late", a project, a sign-in
/// person); client D (no sales part, its own sign-in person).
struct World {
    db: TestDb,
    s: StudioFixture,
    w: fx::SalesWorld,
    lead_artist: UserId,
    freelancer: UserId,
    client_of_c: UserId,
    client_of_d: UserId,
    p: Uuid,
    c: Uuid,
    d: Uuid,
    p_person: Uuid,
    c_person_a: Uuid,
    c_person_b: Uuid,
    project: Uuid,
}

async fn person_at(
    db: &TestDb,
    studio: StudioId,
    company: Uuid,
    owner: Option<UserId>,
    name: &str,
) -> Uuid {
    sqlx::query_scalar(
        "insert into app.sales_people (studio_id, company_id, owner_id, name, follow_up_on, job_title) \
         values ($1, $2, $3, $4, current_date, 'Producer') returning id",
    )
    .bind(studio.as_uuid())
    .bind(company)
    .bind(owner.map(|u| u.as_uuid()))
    .bind(name)
    .fetch_one(&db.admin)
    .await
    .unwrap()
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    let w = fx::world_in(&s, &mut conn, roles).await.unwrap();
    let lead_artist = s
        .staff("Lila Lead", "lila@xperie.nz", roles.lead)
        .await
        .unwrap();
    let freelancer = s
        .freelancer(
            "Fara Free",
            "fara@example.com",
            roles.freelancer,
            NaiveDate::from_ymd_opt(2099, 1, 1).unwrap(),
        )
        .await
        .unwrap();
    let p = fx::company(&mut conn, w.studio, None, "Pine Labs")
        .await
        .unwrap()
        .as_uuid();
    sqlx::query(
        "update app.company_sales set notes = 'budget 40k', segment = 'Ads' where company_id = $1",
    )
    .bind(p)
    .execute(&db.admin)
    .await
    .unwrap();
    let c = s.client_company("Cedar Films").await.unwrap();
    sqlx::query(
        "insert into app.company_sales (company_id, studio_id, notes, segment) values ($1, $2, 'paid late', 'Film')",
    )
    .bind(c.as_uuid())
    .bind(w.studio.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    let d = s.client_company("Dune Studio").await.unwrap();
    let p_person = person_at(&db, w.studio, p, Some(w.rep_a), "Priya Pine").await;
    let c_person_a = person_at(&db, w.studio, c.as_uuid(), Some(w.rep_a), "Chandra Cedar").await;
    let c_person_b = person_at(&db, w.studio, c.as_uuid(), Some(w.rep_b), "Bina Cedar").await;
    let project = s.project(c, "CED-1", "Cedar launch").await.unwrap();
    let client_of_c = s.client(c, "Cora", "cora@cedar.example").await.unwrap();
    let client_of_d = s.client(d, "Dev", "dev@dune.example").await.unwrap();
    drop(conn);
    World {
        db,
        s,
        w,
        lead_artist,
        freelancer,
        client_of_c,
        client_of_d,
        p,
        c: c.as_uuid(),
        d: d.as_uuid(),
        p_person,
        c_person_a,
        c_person_b,
        project: project.as_uuid(),
    }
}

/// (company row, sales part) `user` reads for `id`.
async fn reads(db: &TestDb, user: UserId, id: Uuid) -> (bool, bool) {
    with_user(&db.app, user, async |c| {
        let company: i64 = sqlx::query_scalar("select count(*) from app.companies where id = $1")
            .bind(id)
            .fetch_one(&mut *c)
            .await?;
        let sales: i64 =
            sqlx::query_scalar("select count(*) from app.company_sales where company_id = $1")
                .bind(id)
                .fetch_one(&mut *c)
                .await?;
        Ok::<_, sqlx::Error>((company == 1, sales == 1))
    })
    .await
    .unwrap()
}

/// Who reads what. Rows: (who, prospect row, client row, prospect's sales part, client's sales
/// part). Rep B has no person at P and one at C (15 Dec: a rep reads a company and its sales
/// part when they have a person there).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn who_reads_a_company_and_its_sales_part(pool: PgPool) {
    let t = world(pool).await;
    let expect = [
        ("admin", t.w.admin, true, true, true, true),
        ("sales_lead", t.w.lead, true, true, true, true),
        ("rep_a", t.w.rep_a, true, true, true, true),
        ("rep_b", t.w.rep_b, false, true, false, true),
        ("lead_artist", t.lead_artist, false, true, false, false),
        ("artist", t.w.artist, false, true, false, false),
        // D14 (23 Dec 2026): a freelancer reads only the companies of projects they are on.
        ("freelancer", t.freelancer, false, false, false, false),
        ("client_of_c", t.client_of_c, false, true, false, false),
        ("client_of_d", t.client_of_d, false, false, false, false),
    ];
    for (who, user, p, c, ps, cs) in expect {
        let (got_p, got_ps) = reads(&t.db, user, t.p).await;
        let (got_c, got_cs) = reads(&t.db, user, t.c).await;
        assert_eq!(
            (got_p, got_c, got_ps, got_cs),
            (p, c, ps, cs),
            "{who}: (prospect, client, prospect's sales part, client's sales part)"
        );
    }
    // Client D has no sales part at all; its own person reads only it.
    assert_eq!(reads(&t.db, t.client_of_d, t.d).await, (true, false));
    assert_eq!(reads(&t.db, t.client_of_c, t.d).await, (false, false));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cover_for_leave_opens_a_prospect_and_its_end_closes_it(pool: PgPool) {
    let t = world(pool).await;
    assert_eq!(reads(&t.db, t.w.rep_b, t.p).await, (false, false));
    sqlx::query(
        "insert into app.sales_cover (studio_id, covered_rep, covering_rep, from_on, to_on, until_at, active, created_at) \
         values ($1, $2, $3, current_date - 1, current_date + 30, now() + interval '31 days', true, now())",
    )
    .bind(t.w.studio.as_uuid())
    .bind(t.w.rep_a.as_uuid())
    .bind(t.w.rep_b.as_uuid())
    .execute(&t.db.admin)
    .await
    .unwrap();
    assert_eq!(reads(&t.db, t.w.rep_b, t.p).await, (true, true));
    sqlx::query("update app.sales_cover set active = false")
        .execute(&t.db.admin)
        .await
        .unwrap();
    assert_eq!(reads(&t.db, t.w.rep_b, t.p).await, (false, false));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn nobody_writes_the_tables_directly(pool: PgPool) {
    let t = world(pool).await;
    for user in [t.w.rep_a, t.w.admin] {
        for sql in [
            "insert into app.companies (studio_id, name) values (app.current_studio_id(), 'X')",
            "update app.companies set name = 'X'",
            "delete from app.companies",
            "insert into app.company_sales (company_id, studio_id) select id, studio_id from app.companies limit 1",
            "update app.company_sales set notes = 'x'",
            "delete from app.company_sales",
        ] {
            let e = with_user(&t.db.app, user, async |c| {
                sqlx::query(sql).execute(&mut *c).await.map(|_| ())
            })
            .await
            .unwrap_err();
            assert_eq!(sqlstate(&e).as_deref(), Some("42501"), "{sql}");
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_write_functions_hold_their_rules(pool: PgPool) {
    let t = world(pool).await;
    let at = now();
    // Rep B reaches neither P's name nor its sales part.
    let r = with_user(&t.db.app, t.w.rep_b, async |c| {
        co::rename(c, t.p, "Pine", at).await
    })
    .await;
    assert!(matches!(r, Err(Fail::NotFound)), "{r:?}");
    let r = with_user(&t.db.app, t.w.rep_b, async |c| {
        co::set_sales(c, t.p, Some("x"), None, None, at).await
    })
    .await;
    assert!(matches!(r, Err(Fail::NotFound)), "{r:?}");
    // Rep B works C (a person there): the shared facts are theirs to edit, the client's name not.
    with_user(&t.db.app, t.w.rep_b, async |c| {
        co::set_sales(c, t.c, Some("Film"), None, Some("paid late; call Bina"), at).await
    })
    .await
    .unwrap();
    let r = with_user(&t.db.app, t.w.rep_b, async |c| {
        co::rename(c, t.c, "Cedar", at).await
    })
    .await;
    assert!(matches!(r, Err(Fail::NotFound)), "{r:?}");
    // An artist cannot touch the sales part.
    let r = with_user(&t.db.app, t.w.artist, async |c| {
        co::set_sales(c, t.c, Some("x"), None, None, at).await
    })
    .await;
    assert!(matches!(r, Err(Fail::NotFound)), "{r:?}");
    // A Lead Artist (project.create) makes a client.
    let made = with_user(&t.db.app, t.lead_artist, async |c| {
        co::create(
            c,
            &co::NewCompany {
                name: "Kestrel Films".into(),
                as_client: true,
                ..Default::default()
            },
            at,
        )
        .await
    })
    .await
    .unwrap();
    let since: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("select client_since from app.companies where id = $1")
            .bind(made)
            .fetch_one(&t.db.admin)
            .await
            .unwrap();
    assert!(since.is_some());
    // The same name again as a client: name_taken.
    let r = with_user(&t.db.app, t.lead_artist, async |c| {
        co::create(
            c,
            &co::NewCompany {
                name: "kestrel films".into(),
                as_client: true,
                ..Default::default()
            },
            at,
        )
        .await
    })
    .await;
    assert!(matches!(r, Err(Fail::NameTaken)), "{r:?}");
    // Rep A makes a prospect of that name: no error.
    let prospect = with_user(&t.db.app, t.w.rep_a, async |c| {
        co::create(
            c,
            &co::NewCompany {
                name: "Kestrel Films".into(),
                ..Default::default()
            },
            at,
        )
        .await
    })
    .await
    .unwrap();
    // It cannot become a client while the other has the name.
    let r = with_user(&t.db.app, t.w.rep_a, async |c| {
        co::mark_client(c, prospect, at).await
    })
    .await;
    assert!(matches!(r, Err(Fail::NameTaken)), "{r:?}");
    // A freelancer (no project.create, no sales) makes no company at all.
    let r = with_user(&t.db.app, t.freelancer, async |c| {
        co::create(
            c,
            &co::NewCompany {
                name: "Nope".into(),
                as_client: true,
                ..Default::default()
            },
            at,
        )
        .await
    })
    .await;
    assert!(matches!(r, Err(Fail::NotFound)), "{r:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_merge_moves_everything_and_leaves_one_record(pool: PgPool) {
    let t = world(pool).await;
    // Remove = prospect P with 3 people and one staged import row.
    for n in ["Pia", "Pam"] {
        person_at(&t.db, t.w.studio, t.p, Some(t.w.rep_a), n).await;
    }
    let job: Uuid = sqlx::query_scalar(
        "insert into app.sales_import_jobs (studio_id, file_name, list_id, state, created_by) \
         values ($1, 'x.csv', $2, 'done', $3) returning id",
    )
    .bind(t.w.studio.as_uuid())
    .bind(t.w.list_hot.as_uuid())
    .bind(t.w.lead.as_uuid())
    .fetch_one(&t.db.admin)
    .await
    .unwrap_or_else(|_| Uuid::nil());
    if !job.is_nil() {
        sqlx::query(
            "insert into app.sales_import_companies (company_id, job_id, studio_id) values ($1, $2, $3)",
        )
        .bind(t.p)
        .bind(job)
        .bind(t.w.studio.as_uuid())
        .execute(&t.db.admin)
        .await
        .unwrap();
    }
    // A rep may not merge two companies.
    let r = with_user(&t.db.app, t.w.rep_a, async |c| {
        co::merge(c, t.c, t.p, now()).await
    })
    .await;
    assert!(matches!(r, Err(Fail::NotFound)), "{r:?}");
    let moved = with_user(&t.db.app, t.w.lead, async |c| {
        co::merge(c, t.c, t.p, now()).await
    })
    .await
    .unwrap();
    assert_eq!(moved, 3);
    let count = async |sql: &str| -> i64 {
        sqlx::query_scalar(sql)
            .bind(t.c)
            .bind(t.p)
            .fetch_one(&t.db.admin)
            .await
            .unwrap()
    };
    assert_eq!(
        count(
            "select count(*) from app.sales_people where company_id = $1 and $2::uuid is not null"
        )
        .await,
        5
    );
    assert_eq!(
        count("select count(*) from app.companies where id = $2 and $1::uuid is not null").await,
        0
    );
    assert_eq!(
        count("select count(*) from app.audit_events where action = 'company.merged' and target_id = $1 and $2::uuid is not null").await,
        1
    );
    assert_eq!(
        count("select count(*) from app.projects where client_company_id = $1 and $2::uuid is not null").await,
        1
    );
    assert_eq!(
        count("select count(*) from app.client_users where client_company_id = $1 and $2::uuid is not null").await,
        1
    );
    // Keep's facts stay; its empty ones were filled ("Film" stays, notes stay).
    let notes: Option<String> =
        sqlx::query_scalar("select notes from app.company_sales where company_id = $1")
            .bind(t.c)
            .fetch_one(&t.db.admin)
            .await
            .unwrap();
    assert_eq!(notes.as_deref(), Some("paid late"));
    // A history line on each moved person.
    let lines: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_timeline where kind = 'change' and (data ->> 'merged')::boolean",
    )
    .fetch_one(&t.db.admin)
    .await
    .unwrap();
    assert_eq!(lines, 3);
    let _ = (t.p_person, t.c_person_a, t.c_person_b, t.project);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn get_hides_the_sales_part_from_a_lead_artist(pool: PgPool) {
    let t = world(pool).await;
    let (c, p) = with_user(&t.db.app, t.lead_artist, async |conn| {
        Ok::<_, sqlx::Error>((co::get(conn, t.c).await?, co::get(conn, t.p).await?))
    })
    .await
    .unwrap();
    let (company, sales) = c.expect("the client");
    assert_eq!(company.name, "Cedar Films");
    assert!(sales.is_none());
    assert!(p.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn list_filters_by_stage(pool: PgPool) {
    let t = world(pool).await;
    let n = async |stage: Option<Stage>| -> usize {
        with_user(&t.db.app, t.w.lead, async |c| {
            co::list(
                c,
                &Filter {
                    stage,
                    limit: 50,
                    ..Default::default()
                },
            )
            .await
        })
        .await
        .unwrap()
        .0
        .len()
    };
    assert_eq!(n(Some(Stage::Prospect)).await, 1);
    assert_eq!(n(Some(Stage::Client)).await, 2);
    assert_eq!(n(None).await, 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn colleagues_of_other_reps_show_as_names_only(pool: PgPool) {
    let t = world(pool).await;
    let others = with_user(&t.db.app, t.w.rep_b, async |c| co::colleagues(c, t.c).await)
        .await
        .unwrap();
    assert_eq!(
        others,
        [co::Colleague {
            name: "Chandra Cedar".into(),
            job_title: Some("Producer".into()),
            rep_name: Some("Ravi Rep".into()),
        }]
    );
    // Rep B still does not read rep A's person there.
    let seen: i64 = with_user(&t.db.app, t.w.rep_b, async |c| {
        sqlx::query_scalar("select count(*) from app.sales_people where id = $1")
            .bind(t.c_person_a)
            .fetch_one(&mut *c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(seen, 0);
    // Nobody reaches P's colleagues without a person there; an artist reaches nothing.
    for user in [t.w.rep_b, t.w.artist] {
        let none = with_user(&t.db.app, user, async |c| co::colleagues(c, t.p).await)
            .await
            .unwrap();
        assert!(none.is_empty());
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_prospect_named_like_a_client_is_listed_as_a_possible_duplicate(pool: PgPool) {
    let t = world(pool).await;
    with_user(&t.db.app, t.w.rep_a, async |c| {
        co::create(
            c,
            &co::NewCompany {
                name: "cedar  films".into(),
                ..Default::default()
            },
            now(),
        )
        .await
    })
    .await
    .unwrap();
    let groups = with_user(&t.db.app, t.w.lead, async |c| co::duplicates(c).await)
        .await
        .unwrap();
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].1.len(), 2);
    assert_eq!(groups[0].1[0], t.c, "the client first");
    // A rep sees no duplicates list.
    let none = with_user(&t.db.app, t.w.rep_a, async |c| co::duplicates(c).await)
        .await
        .unwrap();
    assert!(none.is_empty());
}

/// The clean-up release (0113): the two old tables kept for one release, and their triggers, are
/// gone; the foreign keys name the one record.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_old_company_tables_are_gone(pool: PgPool) {
    let (client, sales): (Option<String>, Option<String>) = sqlx::query_as(
        "select to_regclass('app.client_companies')::text, to_regclass('app.sales_companies')::text",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!((client, sales), (None, None));
    let functions: i64 = sqlx::query_scalar(
        "select count(*) from pg_proc where pronamespace = 'app'::regnamespace \
         and proname in ('client_companies_mirror', 'sales_companies_moved')",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(functions, 0);
    let targets: Vec<(String, String)> = sqlx::query_as(
        "select conrelid::regclass::text, confrelid::regclass::text from pg_constraint \
         where contype = 'f' and conname in ('projects_client_company_id_studio_id_fkey', \
           'client_users_client_company_id_studio_id_fkey', 'sales_people_company_id_studio_id_fkey', \
           'sales_import_companies_company_id_studio_id_fkey') order by 1",
    )
    .fetch_all(&pool)
    .await
    .unwrap();
    assert_eq!(
        targets,
        [
            "app.client_users",
            "app.projects",
            "app.sales_import_companies",
            "app.sales_people"
        ]
        .map(|t| (t.to_string(), "app.companies".to_string()))
    );
}

/// The one who added a company sees it while nobody is at it; once people of other reps are
/// there, only a person of their own keeps it in sight (review finding 2).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_adder_sees_a_company_only_while_nobody_is_at_it(pool: PgPool) {
    let t = world(pool).await;
    let mut c = t.db.admin.acquire().await.unwrap();
    let x = fx::company(&mut c, t.w.studio, Some(t.w.rep_b), "Xeno Ads")
        .await
        .unwrap()
        .as_uuid();
    drop(c);
    assert_eq!(reads(&t.db, t.w.rep_b, x).await, (true, true));
    person_at(&t.db, t.w.studio, x, Some(t.w.rep_a), "Ana Xeno").await;
    assert_eq!(reads(&t.db, t.w.rep_b, x).await, (false, false));
    assert_eq!(reads(&t.db, t.w.rep_a, x).await, (true, true));
}

/// The sales lead merges prospects only; a client's sign-in people move only by an Admin
/// (review finding 3).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_an_admin_merges_away_a_client(pool: PgPool) {
    let t = world(pool).await;
    let r = with_user(&t.db.app, t.w.lead, async |c| {
        co::merge(c, t.c, t.d, now()).await
    })
    .await;
    assert!(matches!(r, Err(Fail::NotFound)), "{r:?}");
    let moved = with_user(&t.db.app, t.w.admin, async |c| {
        co::merge(c, t.c, t.d, now()).await
    })
    .await
    .unwrap();
    assert_eq!(moved, 0);
    let signers: i64 =
        sqlx::query_scalar("select count(*) from app.client_users where client_company_id = $1")
            .bind(t.c)
            .fetch_one(&t.db.admin)
            .await
            .unwrap();
    assert_eq!(signers, 2);
}

/// Review of the lead page (minor 1): an Admin keeps a prospect and removes the client of the same
/// name. Keep becomes the client through remove; remove's own client name no longer stands in
/// the way (it was a misleading `name_taken`).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_admin_keeps_a_prospect_and_removes_the_client_of_its_name(pool: PgPool) {
    let t = world(pool).await;
    let mut c = t.db.admin.acquire().await.unwrap();
    let q = fx::company(&mut c, t.w.studio, None, "cedar films")
        .await
        .unwrap()
        .as_uuid();
    drop(c);
    let since: Option<chrono::DateTime<chrono::Utc>> =
        sqlx::query_scalar("select client_since from app.companies where id = $1")
            .bind(t.c)
            .fetch_one(&t.db.admin)
            .await
            .unwrap();
    let moved = with_user(&t.db.app, t.w.admin, async |c| {
        co::merge(c, q, t.c, now()).await
    })
    .await;
    assert_eq!(moved.map_err(|e| e.to_string()).ok(), Some(2));
    let kept: (Option<chrono::DateTime<chrono::Utc>>, i64, i64, i64) = sqlx::query_as(
        "select (select client_since from app.companies where id = $1), \
                (select count(*) from app.projects where client_company_id = $1), \
                (select count(*) from app.client_users where client_company_id = $1), \
                (select count(*) from app.companies where id = $2)",
    )
    .bind(q)
    .bind(t.c)
    .fetch_one(&t.db.admin)
    .await
    .unwrap();
    assert_eq!(kept, (since, 1, 1, 0));
    // A third company still may not be a client of that name: the pre-check stands.
    let mut c = t.db.admin.acquire().await.unwrap();
    let r = fx::company(&mut c, t.w.studio, None, "Dune Studio")
        .await
        .unwrap()
        .as_uuid();
    drop(c);
    let other = t.s.client_company("Elm Works").await.unwrap().as_uuid();
    let refused = with_user(&t.db.app, t.w.admin, async |c| {
        co::merge(c, r, other, now()).await
    })
    .await;
    assert!(matches!(refused, Err(Fail::NameTaken)), "{refused:?}");
}

/// A merge of two companies that both came from Twenty keeps both Twenty ids (review finding 1).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_merge_keeps_both_twenty_ids(pool: PgPool) {
    let t = world(pool).await;
    let mut c = t.db.admin.acquire().await.unwrap();
    let q = fx::company(&mut c, t.w.studio, None, "Pine Labs")
        .await
        .unwrap()
        .as_uuid();
    drop(c);
    for (id, tw) in [(t.p, "tw-keep"), (q, "tw-gone")] {
        sqlx::query("update app.company_sales set twenty_id = $2 where company_id = $1")
            .bind(id)
            .bind(tw)
            .execute(&t.db.admin)
            .await
            .unwrap();
    }
    with_user(&t.db.app, t.w.lead, async |c| {
        co::merge(c, t.p, q, now()).await
    })
    .await
    .unwrap();
    let (own, merged): (Option<String>, Vec<String>) = sqlx::query_as(
        "select twenty_id, merged_twenty_ids from app.company_sales where company_id = $1",
    )
    .bind(t.p)
    .fetch_one(&t.db.admin)
    .await
    .unwrap();
    assert_eq!(own.as_deref(), Some("tw-keep"));
    assert_eq!(merged, ["tw-gone"]);
    // The copy's lookup finds the kept company by the removed one's id.
    let found: Option<Uuid> = sqlx::query_scalar(
        "select id from app.company_rows where twenty_id = $1 or $1 = any (merged_twenty_ids)",
    )
    .bind("tw-gone")
    .fetch_optional(&t.db.admin)
    .await
    .unwrap();
    assert_eq!(found, Some(t.p));
}

/// A merge carries Apollo's facts (0105): the kept company's own value stays, an empty one is
/// filled from the merged one. A rep who reaches the company edits them (company_facts_set).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_merge_keeps_the_facts_and_fills_the_empty_ones(pool: PgPool) {
    let t = world(pool).await;
    let mut c = t.db.admin.acquire().await.unwrap();
    let q = fx::company(&mut c, t.w.studio, None, "Pine Labs")
        .await
        .unwrap()
        .as_uuid();
    drop(c);
    sqlx::query(
        "update app.companies set linkedin_url = 'https://li.example/keep', founded_year = 2004 \
         where id = $1",
    )
    .bind(t.p)
    .execute(&t.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "update app.companies set linkedin_url = 'https://li.example/gone', founded_year = 1999, \
         phone = '+912040001234', naics_code = '335220' where id = $1",
    )
    .bind(q)
    .execute(&t.db.admin)
    .await
    .unwrap();
    with_user(&t.db.app, t.w.lead, async |c| {
        co::merge(c, t.p, q, now()).await
    })
    .await
    .unwrap();
    let row: (Option<String>, Option<i16>, Option<String>, Option<String>) = sqlx::query_as(
        "select linkedin_url, founded_year, phone, naics_code from app.companies where id = $1",
    )
    .bind(t.p)
    .fetch_one(&t.db.admin)
    .await
    .unwrap();
    assert_eq!(
        row,
        (
            Some("https://li.example/keep".into()),
            Some(2004),
            Some("+912040001234".into()),
            Some("335220".into())
        )
    );
    // The sales lead edits them; an empty text clears.
    with_user(&t.db.app, t.w.lead, async |c| {
        co::set_facts(c, t.p, None, Some("+912040009999"), Some(2010), now()).await
    })
    .await
    .unwrap();
    let row: (Option<String>, Option<i16>, Option<String>) =
        sqlx::query_as("select linkedin_url, founded_year, phone from app.companies where id = $1")
            .bind(t.p)
            .fetch_one(&t.db.admin)
            .await
            .unwrap();
    assert_eq!(row, (None, Some(2010), Some("+912040009999".into())));
}

/// An import made prospect B (its one person has since moved to another company); the sales
/// lead merged B into prospect A, which was there before (typed notes, nobody at it yet).
/// Undoing the import takes its person away but never A: the merge does not hand B's "made by
/// this import" mark to A (review I-6, migration 0106).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undoing_an_import_spares_the_company_it_was_merged_into(pool: PgPool) {
    let t = world(pool).await;
    let mut c = t.db.admin.acquire().await.unwrap();
    let a = fx::company(&mut c, t.w.studio, None, "Acme")
        .await
        .unwrap()
        .as_uuid();
    let b = fx::company(&mut c, t.w.studio, None, "ACME Inc")
        .await
        .unwrap()
        .as_uuid();
    drop(c);
    sqlx::query("update app.company_sales set notes = 'met at the expo' where company_id = $1")
        .bind(a)
        .execute(&t.db.admin)
        .await
        .unwrap();
    let job: Uuid = sqlx::query_scalar(
        "insert into app.sales_import_jobs \
           (studio_id, source, list_id, list_name, file_name, state, started_by, created_at) \
         values ($1, 'sheet', $2, 'Hot', 'acme.csv', 'done', $3, now()) returning id",
    )
    .bind(t.w.studio.as_uuid())
    .bind(t.w.list_hot.as_uuid())
    .bind(t.w.lead.as_uuid())
    .fetch_one(&t.db.admin)
    .await
    .unwrap();
    let made = person_at(&t.db, t.w.studio, b, None, "Ira Import").await;
    for sql in [
        "insert into app.sales_people_imports (person_id, job_id, studio_id, created) \
         values ($1, $2, $3, true)",
        "insert into app.sales_import_companies (company_id, job_id, studio_id) \
         select company_id, $2, $3 from app.sales_people where id = $1",
    ] {
        sqlx::query(sql)
            .bind(made)
            .bind(job)
            .bind(t.w.studio.as_uuid())
            .execute(&t.db.admin)
            .await
            .unwrap();
    }
    sqlx::query("update app.sales_people set company_id = $2 where id = $1")
        .bind(made)
        .bind(t.p)
        .execute(&t.db.admin)
        .await
        .unwrap();
    with_user(&t.db.app, t.w.lead, async |c| {
        co::merge(c, a, b, now()).await
    })
    .await
    .unwrap();
    let marks: i64 =
        sqlx::query_scalar("select count(*) from app.sales_import_companies where company_id = $1")
            .bind(a)
            .fetch_one(&t.db.admin)
            .await
            .unwrap();
    assert_eq!(marks, 0, "A was not made by the import");
    let undone = with_user(&t.db.app, t.w.lead, async |c| {
        let job = db::sales::imports::jobs::get(c, job).await?.unwrap();
        db::sales::imports::undo::undo(c, &job, now()).await
    })
    .await
    .unwrap();
    assert_eq!((undone.removed, undone.companies_removed), (1, 0));
    let notes: Option<String> =
        sqlx::query_scalar("select notes from app.company_sales where company_id = $1")
            .bind(a)
            .fetch_one(&t.db.admin)
            .await
            .unwrap();
    assert_eq!(
        notes.as_deref(),
        Some("met at the expo"),
        "A and its notes stay"
    );
}

// ---------------------------------------------------------------- the 0097 move

fn url_with_db(base: &str, db: &str) -> String {
    let (head, _) = base.rsplit_once('/').expect("a database URL");
    format!("{head}/{db}")
}

async fn migrate(url: &str, keep: impl Fn(i64) -> bool) -> Result<(), sqlx::migrate::MigrateError> {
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
    migrator.run(&mut conn).await
}

/// A fresh database at 0096 (the release before): its admin pool and the throwaway name.
async fn before_0097() -> (PgConnection, String, String, PgPool) {
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("MIGRATOR_DATABASE_URL");
    let name = format!("xp_one_company_{}", Uuid::now_v7().simple());
    let mut server = PgConnection::connect(&base).await.unwrap();
    sqlx::query(&format!("create database \"{name}\" template template0"))
        .execute(&mut server)
        .await
        .unwrap();
    let url = url_with_db(&base, &name);
    migrate(&url, |v| v <= 96).await.unwrap();
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&url)
        .await
        .unwrap();
    (server, name, url, pool)
}

async fn drop_db(mut server: PgConnection, pool: PgPool, name: &str) {
    pool.close().await;
    let _ = sqlx::query(&format!("drop database \"{name}\" with (force)"))
        .execute(&mut server)
        .await;
}

async fn old_client(pool: &PgPool, studio: StudioId, name: &str) -> Uuid {
    sqlx::query_scalar(
        "insert into app.client_companies (studio_id, name) values ($1, $2) returning id",
    )
    .bind(studio.as_uuid())
    .bind(name)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn old_sales_company(
    pool: &PgPool,
    studio: StudioId,
    name: &str,
    owner: Option<UserId>,
    linked: Option<Uuid>,
    twenty: Option<&str>,
) -> Uuid {
    sqlx::query_scalar(
        "insert into app.sales_companies (studio_id, name, owner_id, client_company_id, notes, segment, twenty_id) \
         values ($1, $2, $3, $4, 'note of ' || $2, 'Ads', $5) returning id",
    )
    .bind(studio.as_uuid())
    .bind(name)
    .bind(owner.map(|u| u.as_uuid()))
    .bind(linked)
    .bind(twenty)
    .fetch_one(pool)
    .await
    .unwrap()
}

async fn old_person(
    pool: &PgPool,
    studio: StudioId,
    company: Uuid,
    owner: Option<UserId>,
    name: &str,
) -> Uuid {
    sqlx::query_scalar(
        "insert into app.sales_people (studio_id, company_id, owner_id, name) values ($1, $2, $3, $4) returning id",
    )
    .bind(studio.as_uuid())
    .bind(company)
    .bind(owner.map(|u| u.as_uuid()))
    .bind(name)
    .fetch_one(pool)
    .await
    .unwrap()
}

/// The previous release's schema with: a client with a project and a sign-in person; an
/// unlinked sales company with 2 people; a linked pair; two prospects both named "Orbit".
#[tokio::test]
async fn the_upgrade_moves_every_shape() {
    let (server, name, url, pool) = before_0097().await;
    let db = TestDb::new(pool.clone()).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut c = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut c, s.id).await.unwrap()
    };
    let rep = s
        .sales_staff("Ravi Rep", "ravi@xperie.nz", roles.sales_rep)
        .await
        .unwrap();
    let alone = old_client(&pool, s.id, "Alone Client").await;
    let project = s
        .project(ClientCompanyId(alone), "AL-1", "Alone film")
        .await
        .unwrap();
    let signer = s
        .client(ClientCompanyId(alone), "Sid", "sid@alone.example")
        .await
        .unwrap();
    let unlinked =
        old_sales_company(&pool, s.id, "Unlinked Co", Some(rep), None, Some("tw-1")).await;
    old_person(&pool, s.id, unlinked, Some(rep), "Una").await;
    old_person(&pool, s.id, unlinked, Some(rep), "Uma").await;
    let linked_client = old_client(&pool, s.id, "Linked Client").await;
    let linked_sales = old_sales_company(
        &pool,
        s.id,
        "Linked Sales",
        Some(rep),
        Some(linked_client),
        Some("tw-2"),
    )
    .await;
    let linked_person = old_person(&pool, s.id, linked_sales, Some(rep), "Lina").await;
    let orbit_a = old_sales_company(&pool, s.id, "Orbit", None, None, None).await;
    let orbit_b = old_sales_company(&pool, s.id, "Orbit", Some(rep), None, None).await;

    migrate(&url, |v| v <= 97).await.unwrap();

    let n = async |sql: &str| -> i64 { sqlx::query_scalar(sql).fetch_one(&pool).await.unwrap() };
    // 2 clients + 1 unlinked + 2 Orbit; the linked pair is one record.
    assert_eq!(n("select count(*) from app.companies").await, 5);
    assert_eq!(
        n("select count(*) from app.companies where client_since is not null").await,
        2
    );
    assert_eq!(
        n("select count(*) from app.companies where name = 'Orbit'").await,
        2
    );
    for id in [alone, unlinked, linked_client, orbit_a, orbit_b] {
        let there: bool =
            sqlx::query_scalar("select exists (select 1 from app.companies where id = $1)")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(there, "{id} keeps its id");
    }
    let company_of_project: Uuid =
        sqlx::query_scalar("select client_company_id from app.projects where id = $1")
            .bind(project.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(company_of_project, alone);
    let signer_company: Uuid =
        sqlx::query_scalar("select client_company_id from app.client_users where user_id = $1")
            .bind(signer.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(signer_company, alone);
    // The linked pair: the client's id, a client, the sales company's facts and person.
    let (notes, twenty, added_by): (Option<String>, Option<String>, Option<Uuid>) = sqlx::query_as(
        "select notes, twenty_id, added_by from app.company_sales where company_id = $1",
    )
    .bind(linked_client)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(notes.as_deref(), Some("note of Linked Sales"));
    assert_eq!(twenty.as_deref(), Some("tw-2"));
    assert_eq!(added_by, Some(rep.as_uuid()));
    let moved: Uuid = sqlx::query_scalar("select company_id from app.sales_people where id = $1")
        .bind(linked_person)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(moved, linked_client);
    // No Twenty id lost; people keep their own owners.
    assert_eq!(
        n("select count(*) from app.company_sales where twenty_id is not null").await,
        2
    );
    assert_eq!(
        n("select count(*) from app.sales_people where owner_id is not null").await,
        3
    );
    drop(db);
    drop_db(server, pool, &name).await;
}

#[tokio::test]
async fn the_upgrade_stops_on_a_client_linked_twice() {
    let (server, name, url, pool) = before_0097().await;
    let db = TestDb::new(pool.clone()).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let client = old_client(&pool, s.id, "Twice Client").await;
    let a = old_sales_company(&pool, s.id, "Twice A", None, Some(client), None).await;
    let b = old_sales_company(&pool, s.id, "Twice B", None, Some(client), None).await;
    let e = migrate(&url, |v| v <= 97).await.unwrap_err().to_string();
    assert!(e.contains(&client.to_string()), "{e}");
    assert!(
        e.contains(&a.to_string()) && e.contains(&b.to_string()),
        "{e}"
    );
    drop(db);
    drop_db(server, pool, &name).await;
}

// ---------------------------------------------------------------- the 0113 clean-up

/// The ids of the previous release's data, moved by 0097.
struct Moved {
    studio: StudioId,
    alone: Uuid,
    unlinked: Uuid,
    linked_client: Uuid,
    linked_sales: Uuid,
    linked_person: Uuid,
    orbit_a: Uuid,
    orbit_b: Uuid,
    mirrored: Uuid,
    /// The sales lead: may rename, edit, import into and merge any company.
    lead: UserId,
}

/// A database as the live server has it before the clean-up release: 0096's shapes (a client with
/// a project and a sign-in person, an unlinked sales company with 2 people, a linked pair, two
/// prospects named "Orbit"), moved by 0097, migrated to 0112, plus a client the previous
/// release's New project made during the deploy (mirrored into app.companies).
async fn at_0112() -> (PgConnection, String, String, PgPool, TestDb, Moved) {
    let (server, name, url, pool) = before_0097().await;
    let db = TestDb::new(pool.clone()).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut c = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut c, s.id).await.unwrap()
    };
    let rep = s
        .sales_staff("Ravi Rep", "ravi@xperie.nz", roles.sales_rep)
        .await
        .unwrap();
    let alone = old_client(&pool, s.id, "Alone Client").await;
    s.project(ClientCompanyId(alone), "AL-1", "Alone film")
        .await
        .unwrap();
    s.client(ClientCompanyId(alone), "Sid", "sid@alone.example")
        .await
        .unwrap();
    let unlinked =
        old_sales_company(&pool, s.id, "Unlinked Co", Some(rep), None, Some("tw-1")).await;
    old_person(&pool, s.id, unlinked, Some(rep), "Una").await;
    old_person(&pool, s.id, unlinked, Some(rep), "Uma").await;
    let linked_client = old_client(&pool, s.id, "Linked Client").await;
    let linked_sales = old_sales_company(
        &pool,
        s.id,
        "Linked Sales",
        Some(rep),
        Some(linked_client),
        Some("tw-2"),
    )
    .await;
    let linked_person = old_person(&pool, s.id, linked_sales, Some(rep), "Lina").await;
    let orbit_a = old_sales_company(&pool, s.id, "Orbit", None, None, None).await;
    let orbit_b = old_sales_company(&pool, s.id, "Orbit", Some(rep), None, None).await;
    migrate(&url, |v| v <= 112).await.unwrap();
    let lead = s
        .sales_staff("Lena Lead", "lena@xperie.nz", roles.sales_lead)
        .await
        .unwrap();
    let mirrored = old_client(&pool, s.id, "Made During The Deploy").await;
    let moved = Moved {
        studio: s.id,
        alone,
        unlinked,
        linked_client,
        linked_sales,
        linked_person,
        orbit_a,
        orbit_b,
        mirrored,
        lead,
    };
    (server, name, url, pool, db, moved)
}

async fn old_tables_there(pool: &PgPool) -> (bool, bool, i64) {
    let (a, b): (bool, bool) = sqlx::query_as(
        "select to_regclass('app.client_companies') is not null, \
                to_regclass('app.sales_companies') is not null",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let newest: i64 = sqlx::query_scalar("select max(version) from _sqlx_migrations")
        .fetch_one(pool)
        .await
        .unwrap();
    (a, b, newest)
}

async fn exec(pool: &PgPool, sql: &str) {
    sqlx::raw_sql(sql).execute(pool).await.unwrap();
}

/// The clean-up release drops the old tables only when every row of them is in the new ones.
#[tokio::test]
async fn the_cleanup_drops_the_old_tables_when_every_row_moved() {
    let (server, name, url, pool, db, m) = at_0112().await;
    let n = async |sql: &str| -> i64 { sqlx::query_scalar(sql).fetch_one(&pool).await.unwrap() };
    let companies = n("select count(*) from app.companies").await;
    let parts = n("select count(*) from app.company_sales").await;
    assert_eq!((companies, parts), (6, 4));

    migrate(&url, |_| true).await.unwrap();

    let (client, sales, newest) = old_tables_there(&pool).await;
    assert!(!client && !sales, "both old tables are dropped");
    assert!(newest >= 113);
    assert_eq!(
        n(
            "select count(*) from pg_proc where pronamespace = 'app'::regnamespace \
           and proname in ('client_companies_mirror', 'sales_companies_moved')"
        )
        .await,
        0,
        "their trigger functions go with them"
    );
    // Nothing in the new tables changed.
    assert_eq!(n("select count(*) from app.companies").await, companies);
    assert_eq!(n("select count(*) from app.company_sales").await, parts);
    for id in [m.alone, m.unlinked, m.linked_client, m.orbit_a, m.mirrored] {
        let there: bool =
            sqlx::query_scalar("select exists (select 1 from app.companies where id = $1)")
                .bind(id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(there, "{id} stays");
    }
    let person_at: Uuid =
        sqlx::query_scalar("select company_id from app.sales_people where id = $1")
            .bind(m.linked_person)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(person_at, m.linked_client);
    drop(db);
    drop_db(server, pool, &name).await;
}

/// Owner's condition for the clean-up (17 Dec): no data loss. A row of the old tables the new
/// ones lack, or hold differently, stops the migration with the row named, and nothing is
/// dropped. Each case is undone before the next; at the end the clean-up goes through.
#[tokio::test]
async fn the_cleanup_refuses_a_row_the_new_tables_lack_and_drops_nothing() {
    let (server, name, url, pool, db, m) = at_0112().await;
    let studio = m.studio.as_uuid();

    // 1. A client the mirror missed.
    exec(
        &pool,
        "alter table app.client_companies disable trigger client_companies_mirror",
    )
    .await;
    let lost_client: Uuid = sqlx::query_scalar(
        "insert into app.client_companies (studio_id, name) values ($1, 'Never Mirrored') returning id",
    )
    .bind(studio)
    .fetch_one(&pool)
    .await
    .unwrap();
    exec(
        &pool,
        "alter table app.client_companies enable trigger client_companies_mirror",
    )
    .await;
    // 2. A sales company that never moved.
    exec(
        &pool,
        "alter table app.sales_companies disable trigger sales_companies_moved",
    )
    .await;
    let lost_sales: Uuid = sqlx::query_scalar(
        "insert into app.sales_companies (studio_id, name) values ($1, 'Never Moved') returning id",
    )
    .bind(studio)
    .fetch_one(&pool)
    .await
    .unwrap();
    exec(
        &pool,
        "alter table app.sales_companies enable trigger sales_companies_moved",
    )
    .await;

    let cases: Vec<(String, String, Vec<String>)> = vec![
        (
            String::new(),
            format!("delete from app.client_companies where id = '{lost_client}'"),
            vec![
                "app.client_companies".into(),
                lost_client.to_string(),
                "not in app.companies".into(),
            ],
        ),
        (
            String::new(),
            format!(
                "alter table app.sales_companies disable trigger sales_companies_moved; \
                 delete from app.sales_companies where id = '{lost_sales}'; \
                 alter table app.sales_companies enable trigger sales_companies_moved"
            ),
            vec![
                "app.sales_companies".into(),
                lost_sales.to_string(),
                "not in app.companies".into(),
            ],
        ),
        // 3. A client whose name differs in the one record.
        (
            format!(
                "update app.companies set name = 'Renamed' where id = '{}'",
                m.alone
            ),
            format!(
                "update app.companies set name = 'Alone Client' where id = '{}'",
                m.alone
            ),
            vec![
                "app.client_companies".into(),
                m.alone.to_string(),
                "name".into(),
            ],
        ),
        // 4. A prospect whose website differs.
        (
            format!(
                "update app.companies set website = 'https://changed.example' where id = '{}'",
                m.unlinked
            ),
            format!(
                "update app.companies set website = null where id = '{}'",
                m.unlinked
            ),
            vec![
                "app.sales_companies".into(),
                m.unlinked.to_string(),
                "website".into(),
            ],
        ),
        // 5. A sales part whose notes differ (the linked pair: on the client's id).
        (
            format!(
                "update app.company_sales set notes = 'other' where company_id = '{}'",
                m.linked_client
            ),
            format!(
                "update app.company_sales set notes = 'note of Linked Sales' where company_id = '{}'",
                m.linked_client
            ),
            vec![
                "app.company_sales".into(),
                m.linked_sales.to_string(),
                "notes".into(),
            ],
        ),
        // 6. A sales part that is missing.
        (
            format!(
                "create table app.zz_saved_part as select * from app.company_sales where company_id = '{0}'; \
                 delete from app.company_sales where company_id = '{0}'",
                m.orbit_a
            ),
            "insert into app.company_sales select * from app.zz_saved_part; \
             drop table app.zz_saved_part"
                .into(),
            vec![
                "app.sales_companies".into(),
                m.orbit_a.to_string(),
                "no sales part".into(),
            ],
        ),
        // 7. A person still at the linked sales company's old id.
        (
            format!(
                "alter table app.sales_people drop constraint sales_people_company_id_studio_id_fkey; \
                 update app.sales_people set company_id = '{}' where id = '{}'",
                m.linked_sales, m.linked_person
            ),
            format!(
                "update app.sales_people set company_id = '{}' where id = '{}'; \
                 alter table app.sales_people add constraint sales_people_company_id_studio_id_fkey \
                 foreign key (company_id, studio_id) references app.companies (id, studio_id)",
                m.linked_client, m.linked_person
            ),
            vec![
                "app.sales_people".into(),
                m.linked_person.to_string(),
                m.linked_sales.to_string(),
            ],
        ),
        // 8. A prospect deleted by hand: no merge after the move removed it (one recorded
        // before the move does not count).
        (
            format!(
                "create table app.zz_saved_co as select * from app.companies where id = '{0}'; \
                 create table app.zz_saved_part as select * from app.company_sales where company_id = '{0}'; \
                 delete from app.companies where id = '{0}'; \
                 insert into app.audit_events (studio_id, action, target_type, target_id, data, at) \
                 values ('{1}', 'company.merged', 'company', '{2}', \
                         jsonb_build_object('removed', '{0}'::uuid), '2026-01-01T00:00:00Z')",
                m.orbit_b, studio, m.orbit_a
            ),
            "insert into app.companies select * from app.zz_saved_co; \
             insert into app.company_sales select * from app.zz_saved_part; \
             drop table app.zz_saved_co; drop table app.zz_saved_part; \
             delete from app.audit_events where action = 'company.merged'"
                .into(),
            vec![
                "app.sales_companies".into(),
                m.orbit_b.to_string(),
                "not in app.companies".into(),
            ],
        ),
        // 9. A foreign key that still points at an old table.
        (
            "alter table app.projects add constraint zz_old_company foreign key \
             (client_company_id, studio_id) references app.client_companies (id, studio_id)"
                .into(),
            "alter table app.projects drop constraint zz_old_company".into(),
            vec!["zz_old_company".into(), "app.client_companies".into()],
        ),
    ];

    for (break_it, mend_it, said) in cases {
        if !break_it.is_empty() {
            exec(&pool, &break_it).await;
        }
        let e = migrate(&url, |_| true).await.unwrap_err().to_string();
        assert!(e.contains("company_cleanup"), "{e}");
        assert!(e.contains("nothing was dropped"), "{e}");
        for word in &said {
            assert!(e.contains(word.as_str()), "{word} not in: {e}");
        }
        assert_eq!(
            old_tables_there(&pool).await,
            (true, true, 112),
            "a refused clean-up drops nothing ({e})"
        );
        exec(&pool, &mend_it).await;
    }

    // Mended, the same database goes through.
    migrate(&url, |_| true).await.unwrap();
    let (client, sales, _) = old_tables_there(&pool).await;
    assert!(!client && !sales);
    drop(db);
    drop_db(server, pool, &name).await;
}

/// A deliberate change made since the move is no data loss (17 Dec, with the sales team on the
/// live site): the record shows it (its updated_at is after the move), so the clean-up lets it
/// through. Each change goes through the function people (or Apollo) use.
#[tokio::test]
async fn the_cleanup_lets_through_changes_made_since_the_move() {
    let (server, name, url, pool, db, m) = at_0112().await;
    with_user(&db.app, m.lead, async |c| {
        // A client renamed.
        co::rename(c, m.alone, "Alone Client Ltd", now()).await?;
        // Notes edited on a sales part.
        co::set_sales(
            c,
            m.unlinked,
            Some("Ads"),
            None,
            Some("met at the expo"),
            now(),
        )
        .await?;
        Ok::<_, Fail>(())
    })
    .await
    .unwrap();
    // An Apollo fetch fills the prospect's empty website.
    with_user(&db.app, m.lead, async |c| {
        sqlx::query(
            "select app.company_import_fill($1, 'https://linked.example', null, null, null, $2)",
        )
        .bind(m.linked_client)
        .bind(now())
        .execute(c)
        .await
        .map(|_| ())
    })
    .await
    .unwrap();
    // A prospect merged away into the other of its name.
    with_user(&db.app, m.lead, async |c| {
        co::merge(c, m.orbit_b, m.orbit_a, now()).await
    })
    .await
    .unwrap();

    migrate(&url, |_| true).await.unwrap();

    let (client, sales, _) = old_tables_there(&pool).await;
    assert!(!client && !sales, "both old tables are dropped");
    let (name_now, website): (String, Option<String>) =
        sqlx::query_as("select name, website from app.companies where id = $1")
            .bind(m.alone)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((name_now.as_str(), website), ("Alone Client Ltd", None));
    let site: Option<String> =
        sqlx::query_scalar("select website from app.companies where id = $1")
            .bind(m.linked_client)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(site.as_deref(), Some("https://linked.example"));
    drop(db);
    drop_db(server, pool, &name).await;
}
