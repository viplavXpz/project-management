//! Apollo de-duplication (18 Dec 2026): the SQL keys of migration 0123 say what the importer's
//! Rust keys say, for every awkward input both may meet. The importer computes a row's keys in
//! Rust and finds people and companies through indexes on the SQL ones: a disagreement is a
//! missed match.

use domain::sales::imports::{email_key, linkedin_key, name_key, person_name_key, site_domain};
use sqlx::PgPool;

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn import_keys_agree_with_sql(pool: PgPool) {
    let emails = [
        " Anita.Rao@Brightleaf.EXAMPLE ",
        "anita.rao+apollo@gmail.com",
        "AnitaRao@googlemail.com",
        "ravi+list@x.example",
        "a.b@x.example",
        "+tag@x.example",
        "@x.example",
        "a@",
        "nobody",
        "a@b@c.example",
        "\tinfo@acme.example\n",
        "Ünal.Öz@Gmail.com",
        "",
    ];
    for e in emails {
        let sql: Option<String> = sqlx::query_scalar("select app.sales_email_key($1)")
            .bind(e)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(sql, email_key(e), "email {e:?}");
    }
    let links = [
        "https://www.linkedin.com/in/anita-rao",
        "http://linkedin.com/in/anita-rao/",
        "linkedin.com/in/Anita-Rao",
        "https://in.linkedin.com/in/anita-rao?trk=public_profile",
        "www.linkedin.com/in/anita-rao/#about",
        "https://www.linkedin.com/in/anita-rao/en",
        "https://www.linkedin.com/pub/anita-rao/12/345/678",
        "https://www.linkedin.com/company/brightleaf",
        "https://linkedin.example/in/anita",
        "https://notlinkedin.com/in/anita",
        "https://www.linkedin.com/in/",
        "https://www.linkedin.com",
        " ",
        "",
    ];
    for u in links {
        let sql: Option<String> = sqlx::query_scalar("select app.sales_linkedin_key($1)")
            .bind(u)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(sql, linkedin_key(u), "linkedin {u:?}");
    }
    let names = [
        "Brightleaf Appliances Pvt Ltd",
        "Acme Private Limited",
        "Acme Pvt. Ltd.",
        "ACME LLP",
        "Acme Inc",
        "Acme Limited Ltd",
        "Pvt Ltd",
        "A.B.C. Industries",
        "Acme-Tech Solutions",
        "Quill & Oak Stationers Pvt Ltd",
        "  Spaced   Out  Co ",
        "Café Délice Pvt Ltd",
        "ÉCOLE Supérieure",
        "Ltd",
        "",
    ];
    for n in names {
        let sql: Option<String> = sqlx::query_scalar("select app.sales_company_name_key($1)")
            .bind(n)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(sql.as_deref(), Some(name_key(n).as_str()), "name {n:?}");
    }
    let people = [
        "Anita K. Rao",
        "  anita   k rao ",
        "Kiran Das.",
        "D'Souza, Walter",
        "José Álvarez",
        "--",
        "",
    ];
    for n in people {
        let sql: Option<String> = sqlx::query_scalar("select app.sales_person_name_key($1)")
            .bind(n)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(
            sql.as_deref(),
            Some(person_name_key(n).as_str()),
            "person {n:?}"
        );
    }
    let sites = [
        "HTTPS://www.Brightleaf.example:8080/in?x=1",
        "brightleaf.example",
        "https://user@brightleaf.example/",
        "www.brightleaf.example#top",
        "not a site",
        "localhost",
        "",
    ];
    for w in sites {
        let sql: Option<String> = sqlx::query_scalar("select app.sales_site_domain($1)")
            .bind(w)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(sql, site_domain(w), "site {w:?}");
    }
}
