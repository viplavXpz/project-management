//! Send brochure becomes an email template (migrations 0118 and 0119, owner 17 Dec 2026): each
//! template's file becomes its first file, a brochure's link goes under its message, every studio
//! has an email template named "Brochure" carrying the PDF that was uploaded, and there is one
//! kind of template. Nothing uploaded is lost.
//!
//! Review of 17 Dec (5): the old columns (`kind`, `attachment_id`, `link`) are left as they were,
//! so the release before can still run on the database; a switched-on brochure template is
//! renamed before a switched-off one; a template named "brochure" in any case or spacing is the
//! target; and the PDF goes onto the target whichever template carried it.

use std::borrow::Cow;

use sqlx::migrate::{Migration, Migrator};
use sqlx::postgres::PgPoolOptions;
use sqlx::{Connection, PgConnection, PgPool};
use uuid::Uuid;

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

async fn studio(pool: &PgPool, name: &str) -> Uuid {
    sqlx::query_scalar("insert into app.studios (name) values ($1) returning id")
        .bind(name)
        .fetch_one(pool)
        .await
        .unwrap()
}

/// The brochure PDF as the old upload stored it (kind `brochure`, no person), on `template`.
async fn old_pdf(pool: &PgPool, studio: Uuid, template: Uuid) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "insert into app.sales_attachments \
           (id, studio_id, kind, object_key, file_name, content_type, bytes, ref_id) \
         values ($1, $2, 'brochure', 'sales/' || $2 || '/brochure/' || $1, 'Reel.pdf', \
                 'application/pdf', 9, $3)",
    )
    .bind(id)
    .bind(studio)
    .bind(template)
    .execute(pool)
    .await
    .unwrap();
    sqlx::query("update app.sales_email_templates set attachment_id = $2 where id = $1")
        .bind(template)
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
    id
}

async fn template(pool: &PgPool, studio: Uuid, name: &str) -> Option<Uuid> {
    sqlx::query_scalar(
        "select id from app.sales_email_templates where studio_id = $1 and name = $2",
    )
    .bind(studio)
    .bind(name)
    .fetch_optional(pool)
    .await
    .unwrap()
}

async fn files(pool: &PgPool, template: Uuid) -> Vec<Uuid> {
    sqlx::query_scalar(
        "select attachment_id from app.sales_email_template_files where template_id = $1 \
         order by created_at, attachment_id",
    )
    .bind(template)
    .fetch_all(pool)
    .await
    .unwrap()
}

#[tokio::test]
async fn the_upgrade_puts_the_brochure_pdf_on_the_brochure_template() {
    let _ = dotenvy::dotenv();
    let base = std::env::var("MIGRATOR_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("MIGRATOR_DATABASE_URL");
    let name = format!("xp_brochure_{}", Uuid::now_v7().simple());
    let mut server = PgConnection::connect(&base).await.unwrap();
    sqlx::query(&format!("create database \"{name}\" template template0"))
        .execute(&mut server)
        .await
        .unwrap();
    let url = url_with_db(&base, &name);
    migrate(&url, |v| v < 119).await;
    let pool = PgPoolOptions::new()
        .max_connections(3)
        .connect(&url)
        .await
        .unwrap();

    // Studio A: the launch brochure template has the PDF and a link; an older brochure template
    // is switched off.
    let a = studio(&pool, "With a PDF").await;
    let a_launch = template(&pool, a, "Xperienz brochure").await.unwrap();
    let a_pdf = old_pdf(&pool, a, a_launch).await;
    sqlx::query(
        "update app.sales_email_templates set link = 'https://xperie.nz/reel' where id = $1",
    )
    .bind(a_launch)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.sales_email_templates (studio_id, kind, name, subject, body, active) \
         values ($1, 'brochure', 'Old brochure', 'Old', 'Old one', false)",
    )
    .bind(a)
    .execute(&pool)
    .await
    .unwrap();
    // Studio B: nothing uploaded.
    let b = studio(&pool, "No PDF").await;
    let b_launch = template(&pool, b, "Xperienz brochure").await.unwrap();
    // Studio C: an email template is already named "brochure " (other case, a space), and the
    // PDF is on the launch template.
    let c = studio(&pool, "Name taken").await;
    sqlx::query(
        "insert into app.sales_email_templates (studio_id, kind, name) values ($1, 'email', 'brochure ')",
    )
    .bind(c)
    .execute(&pool)
    .await
    .unwrap();
    let c_named = template(&pool, c, "brochure ").await.unwrap();
    let c_launch = template(&pool, c, "Xperienz brochure").await.unwrap();
    let c_pdf = old_pdf(&pool, c, c_launch).await;
    // Studio D: the launch template carries the PDF but is switched off; a newer brochure
    // template is switched on (with no file).
    let d = studio(&pool, "Switched off").await;
    let d_launch = template(&pool, d, "Xperienz brochure").await.unwrap();
    let d_pdf = old_pdf(&pool, d, d_launch).await;
    sqlx::query("update app.sales_email_templates set active = false where id = $1")
        .bind(d_launch)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.sales_email_templates (studio_id, kind, name, subject, body)          values ($1, 'brochure', 'Fresh brochure', 'Fresh', 'Fresh one')",
    )
    .bind(d)
    .execute(&pool)
    .await
    .unwrap();
    let d_fresh = template(&pool, d, "Fresh brochure").await.unwrap();

    migrate(&url, |_| true).await;

    // A: the launch template is now "Brochure", with the PDF and the link under its message.
    assert_eq!(template(&pool, a, "Brochure").await, Some(a_launch));
    assert_eq!(template(&pool, a, "Xperienz brochure").await, None);
    assert_eq!(files(&pool, a_launch).await, [a_pdf]);
    let (kind, body, attachment, link): (String, String, Option<Uuid>, Option<String>) =
        sqlx::query_as(
            "select kind, body, attachment_id, link from app.sales_email_templates where id = $1",
        )
        .bind(a_launch)
        .fetch_one(&pool)
        .await
        .unwrap();
    // The old columns are as they were: the release before still reads its brochure.
    assert_eq!(kind, "brochure");
    assert_eq!(attachment, Some(a_pdf));
    assert_eq!(link.as_deref(), Some("https://xperie.nz/reel"));
    assert!(body.starts_with("Hi {{first_name|there}},"), "{body}");
    assert!(body.ends_with("\n\nhttps://xperie.nz/reel"), "{body}");
    // B: the launch template is "Brochure" with no file yet.
    assert_eq!(template(&pool, b, "Brochure").await, Some(b_launch));
    assert!(files(&pool, b_launch).await.is_empty());
    // C: the template already named "brochure " carries the PDF and gets the default words; the
    // launch template keeps its name and its file.
    assert_eq!(template(&pool, c, "Brochure").await, None);
    assert_eq!(files(&pool, c_named).await, [c_pdf]);
    assert_eq!(files(&pool, c_launch).await, [c_pdf]);
    let (subject, body): (String, String) =
        sqlx::query_as("select subject, body from app.sales_email_templates where id = $1")
            .bind(c_named)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(subject, "Xperienz brochure for {{company}}");
    assert!(body.contains("here is our brochure"));
    // D: the switched-on template is "Brochure", and the PDF goes onto it too.
    assert_eq!(template(&pool, d, "Brochure").await, Some(d_fresh));
    assert_eq!(files(&pool, d_fresh).await, [d_pdf]);
    assert_eq!(files(&pool, d_launch).await, [d_pdf]);
    let active: bool =
        sqlx::query_scalar("select active from app.sales_email_templates where id = $1")
            .bind(d_fresh)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(active);
    // A new studio starts with "Brochure", an email template.
    let d = studio(&pool, "New").await;
    let kind: String = sqlx::query_scalar(
        "select kind from app.sales_email_templates where studio_id = $1 and name = 'Brochure'",
    )
    .bind(d)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(kind, "email");

    pool.close().await;
    let _ = sqlx::query(&format!("drop database \"{name}\" with (force)"))
        .execute(&mut server)
        .await;
}
