//! Opt-outs, templates and the count check (plan task G4).

mod common;

use common::*;
use sqlx::PgPool;

async fn flags(w: &World, name: &str) -> (bool, bool, bool, bool) {
    sqlx::query_as("select do_not_contact, whatsapp_opt_out, email_opt_out, email_bounced from app.sales_people where studio_id = $1 and name = $2")
        .bind(w.studio)
        .bind(name)
        .fetch_one(&w.pool)
        .await
        .unwrap()
}

async fn seeded(w: &World) {
    let co = company(&w.pool, "Brightleaf").await;
    for (first, email, m) in [
        ("Anita", "anita@example.test", w.m_ravi),
        ("Bela", "bela@example.test", w.m_ravi),
        ("Chitra", "chitra@example.test", w.m_rina),
        ("Dev", "dev@example.test", w.m_rina),
    ] {
        person(
            &w.pool,
            P {
                first,
                last: "X",
                email: Some(email),
                number: Some("9876501234"),
                company: if first == "Anita" { Some(co) } else { None },
                assignee: Some(m),
                status: Some("CB"),
                list: Some("L1"),
                follow_up: Some("2026-12-15"),
                remarks: Some("a remark"),
                ..Default::default()
            },
        )
        .await;
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn suppressions_become_the_right_flags(pool: PgPool) {
    let w = setup(pool).await;
    person(
        &w.pool,
        P {
            first: "Anita",
            last: "X",
            email: Some("anita@example.test"),
            ..Default::default()
        },
    )
    .await;
    person(
        &w.pool,
        P {
            first: "Bela",
            last: "X",
            email: Some("Bela@Example.test"),
            ..Default::default()
        },
    )
    .await;
    person(
        &w.pool,
        P {
            first: "Chitra",
            last: "X",
            email: Some("chitra@example.test"),
            ..Default::default()
        },
    )
    .await;
    person(
        &w.pool,
        P {
            first: "Dev",
            last: "X",
            opt_out_wa: true,
            ..Default::default()
        },
    )
    .await;
    for (email, reason) in [
        ("anita@example.test", "UNSUBSCRIBE"),
        ("bela@example.test", "BOUNCE"),
        ("chitra@example.test", "MANUAL"),
        ("nobody@example.test", "MANUAL"),
    ] {
        sqlx::query("insert into tw._suppression (email, reason) values ($1, $2)")
            .bind(email)
            .bind(reason)
            .execute(&w.pool)
            .await
            .unwrap();
    }
    let report = copy(&w, |_| {}).await;
    assert_eq!(flags(&w, "Anita X").await, (false, false, true, false));
    assert_eq!(flags(&w, "Bela X").await, (false, false, false, true));
    assert_eq!(flags(&w, "Chitra X").await, (false, false, true, false));
    assert_eq!(flags(&w, "Dev X").await, (false, true, false, false));
    let f = report.step("flags").unwrap();
    assert_eq!(f.skipped.get("no person with this email"), Some(&1));
    // A flag a rep set here is never switched off by a re-run.
    sqlx::query("update app.sales_people set do_not_contact = true where name = 'Dev X'")
        .execute(&w.pool)
        .await
        .unwrap();
    copy(&w, |_| {}).await;
    assert_eq!(flags(&w, "Dev X").await, (true, true, false, false));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn templates_are_exported_in_the_agreed_shape(pool: PgPool) {
    let w = setup(pool).await;
    sqlx::query("insert into tw.\"_emailTemplate\" (name, subject, body) values ('Intro', 'Hello {{name}}', 'Hi there')").execute(&w.pool).await.unwrap();
    sqlx::query("insert into tw.\"_emailTemplate\" (name, subject, body, \"deletedAt\") values ('Old', 's', 'b', '2026-10-01T00:00:00Z')").execute(&w.pool).await.unwrap();
    let dir = std::env::temp_dir().join(format!("twenty-copy-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("templates.json");
    let report = copy(&w, |o| o.templates_out = Some(out.clone())).await;
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&out).unwrap()).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "templates": [{ "kind": "email", "name": "Intro", "subject": "Hello {{name}}", "body": "Hi there", "active": true }] })
    );
    let t = report.step("templates").unwrap();
    assert_eq!((t.read, t.created), (2, 1));
    assert_eq!(t.skipped.get("deleted in Twenty"), Some(&1));
    std::fs::remove_dir_all(&dir).ok();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn verify_passes_after_a_clean_copy(pool: PgPool) {
    let w = setup(pool).await;
    seeded(&w).await;
    person(
        &w.pool,
        P {
            first: "Gone",
            last: "X",
            deleted: true,
            ..Default::default()
        },
    )
    .await;
    copy(&w, |_| {}).await;
    let out = twenty_copy::verify::verify_pools(&options(&w), &w.src, w.pool.clone())
        .await
        .unwrap();
    assert!(out.ok(), "{}", out.render());
    let people = out.checks.iter().find(|c| c.step == "people").unwrap();
    assert_eq!((people.expected, people.found), (4, 4));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn verify_fails_and_names_the_step_when_a_row_is_missing(pool: PgPool) {
    let w = setup(pool).await;
    seeded(&w).await;
    copy(&w, |_| {}).await;
    sqlx::query("delete from app.sales_people where name = 'Dev X'")
        .execute(&w.pool)
        .await
        .unwrap();
    let out = twenty_copy::verify::verify_pools(&options(&w), &w.src, w.pool.clone())
        .await
        .unwrap();
    assert!(!out.ok());
    assert!(out.failed_steps().contains(&"people"), "{}", out.render());
    assert!(out.render().contains("MISMATCH"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn verify_names_a_field_that_differs(pool: PgPool) {
    let w = setup(pool).await;
    seeded(&w).await;
    copy(&w, |_| {}).await;
    sqlx::query("update app.sales_people set status = 'NI' where name = 'Bela X'")
        .execute(&w.pool)
        .await
        .unwrap();
    let out = twenty_copy::verify::verify_pools(&options(&w), &w.src, w.pool.clone())
        .await
        .unwrap();
    assert!(!out.ok());
    assert_eq!(
        out.mismatches
            .iter()
            .map(|m| m.1.as_str())
            .collect::<Vec<_>>(),
        vec!["status"]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn verify_reports_numbers_shared_between_reps(pool: PgPool) {
    let w = setup(pool).await;
    // Four people with one number: two of Ravi's, two of Rina's.
    seeded(&w).await;
    copy(&w, |_| {}).await;
    let out = twenty_copy::verify::verify_pools(&options(&w), &w.src, w.pool.clone())
        .await
        .unwrap();
    let text = out.render();
    // A warning for the sales lead, not a failed copy; ids only, never the number.
    assert!(out.ok(), "{text}");
    assert_eq!(text.matches("number shared").count(), 4, "{text}");
    assert!(!text.contains("9876501234"), "{text}");
    // Once the number is on one rep's people only, nothing is reported.
    sqlx::query(
        "delete from app.sales_phones ph using app.sales_people p \
         where p.id = ph.person_id and p.name in ('Chitra X', 'Dev X')",
    )
    .execute(&w.pool)
    .await
    .unwrap();
    let out = twenty_copy::verify::verify_pools(&options(&w), &w.src, w.pool.clone())
        .await
        .unwrap();
    assert_eq!(out.render().matches("number shared").count(), 0);
}
