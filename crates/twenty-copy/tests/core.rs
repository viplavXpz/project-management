//! Reps, lists, companies, people and phones (plan task G2).

mod common;

use common::*;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(sqlx::FromRow, Debug)]
struct Row {
    id: Uuid,
    name: String,
    email: Option<String>,
    status: String,
    lane: String,
    owner_id: Option<Uuid>,
    company_id: Option<Uuid>,
    job_title: Option<String>,
    location: Option<String>,
    country: Option<String>,
    time_zone: Option<String>,
    follow_up_on: Option<chrono::NaiveDate>,
    list_id: Option<Uuid>,
    tries: i32,
}

async fn people(w: &World) -> Vec<Row> {
    sqlx::query_as(
        "select id, name, email::text, status, lane, owner_id, company_id, job_title, location, country::text, time_zone, \
         follow_up_on, list_id, tries from app.sales_people where studio_id = $1 order by name",
    )
    .bind(w.studio)
    .fetch_all(&w.pool)
    .await
    .unwrap()
}

async fn by_name(w: &World, name: &str) -> Row {
    people(w)
        .await
        .into_iter()
        .find(|r| r.name == name)
        .unwrap_or_else(|| panic!("no {name}"))
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_companies_and_phones_arrive_with_their_fields(pool: PgPool) {
    let w = setup(pool).await;
    let co = company(&w.pool, "Brightleaf").await;
    let p = person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            email: Some("Anita.Rao@Example.test"),
            number: Some("9876501234"),
            additional: Some(r#"[{"number":"9123456780","countryCode":"IN","callingCode":"+91"}]"#),
            company: Some(co),
            status: Some("FP"),
            assignee: Some(w.m_ravi),
            list: Some("Hot 1"),
            follow_up: Some("2026-12-15"),
            attempts: Some(3.0),
            job_title: Some("Head of Marketing"),
            ..Default::default()
        },
    )
    .await;
    let _ = p;
    let report = copy(&w, |_| {}).await;

    let a = by_name(&w, "Anita Rao").await;
    assert_eq!(a.email.as_deref(), Some("anita.rao@example.test"));
    assert_eq!((a.status.as_str(), a.lane.as_str()), ("FP", "working"));
    assert_eq!(a.owner_id, Some(w.ravi));
    assert!(a.company_id.is_some());
    assert_eq!(a.job_title.as_deref(), Some("Head of Marketing"));
    assert_eq!(a.country.as_deref(), Some("IN"));
    assert_eq!(a.time_zone.as_deref(), Some("Asia/Kolkata"));
    assert_eq!(a.follow_up_on, Some("2026-12-15".parse().unwrap()));
    assert_eq!(a.tries, 3);
    let list: String = sqlx::query_scalar("select name from app.sales_lists where id = $1")
        .bind(a.list_id.unwrap())
        .fetch_one(&w.pool)
        .await
        .unwrap();
    assert_eq!(list, "Hot 1");
    let phones: Vec<(String, bool, bool)> =
        sqlx::query_as("select e164, is_main, valid from app.sales_phones where person_id = $1 order by is_main desc, e164")
            .bind(a.id)
            .fetch_all(&w.pool)
            .await
            .unwrap();
    assert_eq!(
        phones,
        vec![
            ("+919876501234".to_owned(), true, true),
            ("+919123456780".to_owned(), false, true)
        ]
    );
    let c: (String, Option<String>, Option<String>) = sqlx::query_as(
        "select c.name, c.country::text, s.twenty_id from app.companies c \
         join app.company_sales s on s.company_id = c.id where c.id = $1",
    )
    .bind(a.company_id.unwrap())
    .fetch_one(&w.pool)
    .await
    .unwrap();
    assert_eq!((c.0.as_str(), c.1.as_deref()), ("Brightleaf", Some("IN")));
    assert!(c.2.is_some(), "the Twenty id is kept on the sales part");
    assert_eq!(report.step("people").unwrap().created, 1);
    assert_eq!(report.step("companies").unwrap().created, 1);
    assert_eq!(report.step("lists").unwrap().created, 1);
    assert_eq!(report.step("phones").unwrap().created, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_run_creates_nothing(pool: PgPool) {
    let w = setup(pool).await;
    let co = company(&w.pool, "Brightleaf").await;
    person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            number: Some("9876501234"),
            company: Some(co),
            assignee: Some(w.m_ravi),
            list: Some("L"),
            remarks: Some("called twice"),
            ..Default::default()
        },
    )
    .await;
    person(
        &w.pool,
        P {
            first: "Bela",
            last: "Shah",
            email: Some("bela@example.test"),
            ..Default::default()
        },
    )
    .await;
    copy(&w, |_| {}).await;
    let again = copy(&w, |_| {}).await;
    for s in &again.steps {
        assert_eq!(s.created, 0, "step {} created on the second run", s.name);
        assert_eq!(s.updated, 0, "step {} updated on the second run", s.name);
    }
    assert_eq!(again.step("people").unwrap().unchanged, 2);
    assert_eq!(people(&w).await.len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_edit_in_twenty_is_picked_up_on_the_next_run(pool: PgPool) {
    let w = setup(pool).await;
    let p = person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            status: Some("NR"),
            job_title: Some("Manager"),
            ..Default::default()
        },
    )
    .await;
    copy(&w, |_| {}).await;
    sqlx::query(r#"update tw.person set "jobTitle" = 'Director', status = 'CB', "followUpDate" = '2026-12-20' where id = $1"#)
        .bind(p)
        .execute(&w.pool)
        .await
        .unwrap();
    let again = copy(&w, |_| {}).await;
    assert_eq!(again.step("people").unwrap().updated, 1);
    let a = by_name(&w, "Anita Rao").await;
    assert_eq!(a.job_title.as_deref(), Some("Director"));
    assert_eq!(a.status, "CB");
    assert_eq!(a.follow_up_on, Some("2026-12-20".parse().unwrap()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_field_changed_in_the_portal_survives_a_rerun_and_twenty_wins_overrides_it(pool: PgPool) {
    let w = setup(pool).await;
    let p = person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            job_title: Some("Manager"),
            ..Default::default()
        },
    )
    .await;
    copy(&w, |_| {}).await;
    // A rep edits the title here; Twenty changes the title and the location.
    sqlx::query("update app.sales_people set job_title = 'Mine', updated_at = '2026-12-01T00:00:00Z' where studio_id = $1")
        .bind(w.studio)
        .execute(&w.pool)
        .await
        .unwrap();
    sqlx::query(r#"update tw.person set "jobTitle" = 'Theirs', location = 'Pune' where id = $1"#)
        .bind(p)
        .execute(&w.pool)
        .await
        .unwrap();
    copy(&w, |_| {}).await;
    let a = by_name(&w, "Anita Rao").await;
    assert_eq!(
        a.job_title.as_deref(),
        Some("Mine"),
        "the portal's edit must survive"
    );
    assert_eq!(
        a.location.as_deref(),
        Some("Pune"),
        "an untouched field still follows Twenty"
    );

    copy(&w, |o| o.twenty_wins = true).await;
    let a = by_name(&w, "Anita Rao").await;
    assert_eq!(a.job_title.as_deref(), Some("Theirs"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_primary_assignee_becomes_the_owner(pool: PgPool) {
    let w = setup(pool).await;
    let a = person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            assignee: Some(w.m_rina),
            ..Default::default()
        },
    )
    .await;
    link(&w.pool, a, w.m_ravi, "2026-09-01T00:00:00Z").await;
    link(&w.pool, a, w.m_rina, "2026-09-02T00:00:00Z").await;
    // No primary assignee: the oldest link leads.
    let b = person(
        &w.pool,
        P {
            first: "Bela",
            last: "Shah",
            ..Default::default()
        },
    )
    .await;
    link(&w.pool, b, w.m_rina, "2026-09-05T00:00:00Z").await;
    link(&w.pool, b, w.m_ravi, "2026-09-03T00:00:00Z").await;
    person(
        &w.pool,
        P {
            first: "Chitra",
            last: "Nair",
            ..Default::default()
        },
    )
    .await;
    copy(&w, |_| {}).await;
    assert_eq!(by_name(&w, "Anita Rao").await.owner_id, Some(w.rina));
    assert_eq!(by_name(&w, "Bela Shah").await.owner_id, Some(w.ravi));
    assert_eq!(
        by_name(&w, "Chitra Nair").await.owner_id,
        None,
        "no assignee stays unassigned"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_company_split_between_reps_keeps_each_persons_rep_and_is_listed(pool: PgPool) {
    let w = setup(pool).await;
    let co = company(&w.pool, "Split Co").await;
    for (first, m) in [("A", w.m_ravi), ("B", w.m_ravi), ("C", w.m_rina)] {
        person(
            &w.pool,
            P {
                first,
                last: "X",
                company: Some(co),
                assignee: Some(m),
                ..Default::default()
            },
        )
        .await;
    }
    let report = copy(&w, |_| {}).await;
    assert_eq!(report.split_companies.len(), 1);
    let s = &report.split_companies[0];
    assert_eq!(s.company_twenty_id, co.to_string());
    assert_eq!(s.owners, vec![(RAVI.to_owned(), 2), (RINA.to_owned(), 1)]);
    assert_eq!(s.chosen.as_deref(), Some(RAVI));
    // 15 Dec: no company owner; each person keeps their own rep.
    assert_eq!(by_name(&w, "A X").await.owner_id, Some(w.ravi));
    assert_eq!(by_name(&w, "C X").await.owner_id, Some(w.rina));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_tie_goes_to_the_most_recent_activity(pool: PgPool) {
    let w = setup(pool).await;
    let co = company(&w.pool, "Tie Co").await;
    person(
        &w.pool,
        P {
            first: "A",
            last: "X",
            company: Some(co),
            assignee: Some(w.m_ravi),
            updated_at: Some("2026-11-01T00:00:00Z"),
            ..Default::default()
        },
    )
    .await;
    person(
        &w.pool,
        P {
            first: "B",
            last: "X",
            company: Some(co),
            assignee: Some(w.m_rina),
            updated_at: Some("2026-11-20T00:00:00Z"),
            ..Default::default()
        },
    )
    .await;
    let report = copy(&w, |_| {}).await;
    assert_eq!(report.split_companies[0].chosen.as_deref(), Some(RINA));
    // Each person keeps their own rep.
    assert_eq!(by_name(&w, "A X").await.owner_id, Some(w.ravi));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unknown_rep_email_leaves_people_unassigned_and_is_reported(pool: PgPool) {
    let w = setup(pool).await;
    let pooja = member(&w.pool, "Pooja", "Pooja@old.test").await;
    for first in ["A", "B"] {
        person(
            &w.pool,
            P {
                first,
                last: "X",
                assignee: Some(pooja),
                ..Default::default()
            },
        )
        .await;
    }
    person(
        &w.pool,
        P {
            first: "C",
            last: "X",
            assignee: Some(w.m_ravi),
            ..Default::default()
        },
    )
    .await;
    let report = copy(&w, |_| {}).await;
    assert_eq!(
        report.unmatched_reps,
        vec![("pooja@old.test".to_owned(), 2)]
    );
    assert_eq!(by_name(&w, "A X").await.owner_id, None);
    assert_eq!(by_name(&w, "C X").await.owner_id, Some(w.ravi));
    let reps = report.step("reps").unwrap();
    assert_eq!(reps.read, 3);
    assert_eq!(reps.skipped.get("no sales account here"), Some(&1));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn soft_deleted_rows_are_counted_not_copied(pool: PgPool) {
    let w = setup(pool).await;
    let gone = company(&w.pool, "Gone Co").await;
    sqlx::query(r#"update tw.company set "deletedAt" = '2026-11-02T00:00:00Z' where id = $1"#)
        .bind(gone)
        .execute(&w.pool)
        .await
        .unwrap();
    company(&w.pool, "Kept Co").await;
    person(
        &w.pool,
        P {
            first: "Gone",
            last: "Person",
            deleted: true,
            ..Default::default()
        },
    )
    .await;
    person(
        &w.pool,
        P {
            first: "Kept",
            last: "Person",
            ..Default::default()
        },
    )
    .await;
    let report = copy(&w, |_| {}).await;
    let p = report.step("people").unwrap();
    assert_eq!((p.read, p.created), (2, 1));
    assert_eq!(p.skipped.get("deleted in Twenty"), Some(&1));
    let c = report.step("companies").unwrap();
    assert_eq!((c.read, c.created), (2, 1));
    assert_eq!(c.skipped.get("deleted in Twenty"), Some(&1));
    assert_eq!(people(&w).await.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bad_number_is_kept_as_text(pool: PgPool) {
    let w = setup(pool).await;
    person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            number: Some("98-ABC-12"),
            ..Default::default()
        },
    )
    .await;
    let report = copy(&w, |_| {}).await;
    let a = by_name(&w, "Anita Rao").await;
    let phones: Vec<(String, Option<String>, bool, bool)> = sqlx::query_as(
        "select e164, raw, valid, is_main from app.sales_phones where person_id = $1",
    )
    .bind(a.id)
    .fetch_all(&w.pool)
    .await
    .unwrap();
    assert_eq!(phones.len(), 1);
    let (e164, raw, valid, main) = &phones[0];
    assert!(!valid && *main);
    assert!(e164.contains("98-ABC-12") && raw.as_deref() == Some(e164.as_str()));
    assert_eq!(
        report
            .step("phones")
            .unwrap()
            .notes
            .get("kept as text, not a valid number"),
        Some(&1)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dry_run_writes_nothing(pool: PgPool) {
    let w = setup(pool).await;
    let co = company(&w.pool, "Brightleaf").await;
    person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            number: Some("9876501234"),
            company: Some(co),
            assignee: Some(w.m_ravi),
            list: Some("L"),
            remarks: Some("x"),
            ..Default::default()
        },
    )
    .await;
    let report = copy(&w, |o| o.dry_run = true).await;
    assert!(report.dry_run);
    assert_eq!(report.step("people").unwrap().created, 1);
    assert_eq!(report.step("companies").unwrap().created, 1);
    for sql in [
        "select count(*) from app.sales_people where studio_id = $1",
        "select count(*) from app.companies where studio_id = $1",
        "select count(*) from app.sales_phones where studio_id = $1",
        "select count(*) from app.sales_timeline where studio_id = $1",
        "select count(*) from app.sales_lists where studio_id = $1 and source = 'twenty'",
    ] {
        assert_eq!(count(&w.pool, sql, w.studio).await, 0, "{sql}");
    }
    let state: Option<String> =
        sqlx::query_scalar("select to_regclass('twenty_copy.row_state')::text")
            .fetch_one(&w.pool)
            .await
            .unwrap();
    assert!(state.is_none(), "a dry run leaves no copy state behind");
}

/// One role per person (migration 0089): an Admin owns people from Twenty only when they take
/// leads; otherwise, like anyone without a sales role, they are not a sales account here.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_admin_owns_people_only_when_taking_leads(pool: PgPool) {
    let w = setup(pool).await;
    let asha = member(&w.pool, "Asha", "asha@xperie.nz").await;
    let arun = member(&w.pool, "Arun", "arun@xperie.nz").await;
    for (first, who) in [("A", asha), ("B", arun)] {
        person(
            &w.pool,
            P {
                first,
                last: "X",
                assignee: Some(who),
                ..Default::default()
            },
        )
        .await;
    }
    sqlx::query("insert into app.sales_takes_leads (user_id, studio_id) values ($1, $2)")
        .bind(w.sales.admin.as_uuid())
        .bind(w.studio)
        .execute(&w.pool)
        .await
        .unwrap();
    let report = copy(&w, |_| {}).await;
    assert_eq!(
        by_name(&w, "A X").await.owner_id,
        Some(w.sales.admin.as_uuid())
    );
    assert_eq!(
        by_name(&w, "B X").await.owner_id,
        None,
        "an artist owns no leads"
    );
    assert_eq!(
        report.unmatched_reps,
        vec![("arun@xperie.nz".to_owned(), 1)]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_company_is_found_again_by_its_twenty_id(pool: PgPool) {
    let w = setup(pool).await;
    let co = company(&w.pool, "Brightleaf").await;
    person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            company: Some(co),
            assignee: Some(w.m_ravi),
            ..Default::default()
        },
    )
    .await;
    copy(&w, |_| {}).await;
    let n1 = count(
        &w.pool,
        "select count(*) from app.companies where studio_id = $1",
        w.studio,
    )
    .await;
    copy(&w, |_| {}).await;
    let n2 = count(
        &w.pool,
        "select count(*) from app.companies where studio_id = $1",
        w.studio,
    )
    .await;
    assert_eq!(n1, n2);
    let ids: i64 = sqlx::query_scalar(
        "select count(*) from app.company_sales where studio_id = $1 and twenty_id = $2",
    )
    .bind(w.studio)
    .bind(co.to_string())
    .fetch_one(&w.pool)
    .await
    .unwrap();
    assert_eq!(ids, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_twenty_company_named_like_a_client_becomes_a_prospect(pool: PgPool) {
    let w = setup(pool).await;
    sqlx::query("insert into app.companies (studio_id, name, client_since) values ($1, 'Kestrel Films', now())")
        .bind(w.studio)
        .execute(&w.pool)
        .await
        .unwrap();
    let co = company(&w.pool, "Kestrel Films").await;
    person(
        &w.pool,
        P {
            first: "Kiran",
            last: "K",
            company: Some(co),
            assignee: Some(w.m_ravi),
            ..Default::default()
        },
    )
    .await;
    copy(&w, |_| {}).await;
    let (all, prospects): (i64, i64) = sqlx::query_as(
        "select count(*), count(*) filter (where client_since is null) from app.companies \
         where studio_id = $1 and name = 'Kestrel Films'",
    )
    .bind(w.studio)
    .fetch_one(&w.pool)
    .await
    .unwrap();
    assert_eq!((all, prospects), (2, 1));
}
