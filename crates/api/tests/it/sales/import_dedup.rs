//! Apollo de-duplication (18 Dec 2026): normalised keys, shared mailboxes, people without a
//! number, companies, bad emails, failed rows, remembered decisions, "Close safe conflicts",
//! hand edits, Undo, and two imports at once.

use std::sync::Arc;
use std::time::Duration;

use api::sales_deps::apollo::ApolloDeps;
use api::sales_jobs::imports::run_batches;
use axum::http::{Method, StatusCode};
use db::sales::testing as fx;
use providers::apollo::FakeApollo;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::imports::{Lane, person_id, person_text, setup};

const HEAD: &str = "KDM Name,Contact No,Email Id,Company name,KDM LinkedIn Profile,Co Website,Designation,Corporate Ph no,Status\n";

fn csv(rows: &[&str]) -> Vec<u8> {
    let mut s = HEAD.to_string();
    for r in rows {
        s.push_str(r);
        s.push('\n');
    }
    s.into_bytes()
}

fn lines(v: &Value) -> String {
    v["summary"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .unwrap_or_default()
}

async fn review_page(l: &Lane, token: &str) -> Value {
    let (st, page) = l
        .get(&format!("/api/sales/imports/{token}/review"), &l.lead)
        .await;
    assert_eq!(st, StatusCode::OK, "{page}");
    page
}

async fn decide(l: &Lane, token: &str, n: i64, decision: &str) -> (StatusCode, Value) {
    l.call(
        Method::POST,
        &format!("/api/sales/imports/{token}/review/{n}"),
        &l.lead,
        Some(json!({ "decision": decision })),
    )
    .await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn gmail_plus_tags_and_linkedin_addresses_find_the_same_people(pool: PgPool) {
    let l = setup(pool).await;
    let first = l
        .import(
            "first.csv",
            csv(&[
                "Anita Rao,98765 00401,anita.rao@gmail.com,Brightleaf,https://www.linkedin.com/in/anita-rao,brightleaf.example,,,",
                "Ravi Iyer,98765 00402,ravi@northwind.example,Northwind,,,,,",
            ]),
            "First",
            false,
        )
        .await;
    assert_eq!(first["created"], 2, "{first}");
    let (st, p) = l
        .upload(
            &l.lead,
            "second.csv",
            csv(&[
                // The same Gmail written another way.
                "Anita Rao,,AnitaRao@googlemail.com,Brightleaf,,,,,",
                // A work email and a new number; only LinkedIn (another spelling of it) knows her.
                "Anita Rao,98765 00499,anita@brightleaf.example,Brightleaf,in.linkedin.com/in/Anita-Rao/?trk=x,,Head of Sales,,",
                // A +tag on the same mailbox.
                "Ravi Iyer,,ravi+list@northwind.example,Northwind,,,,,",
            ]),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["counts"]["new"], 0, "{p}");
    assert_eq!(p["counts"]["repeats"], 3, "{p}");
    let preview = lines(&p);
    assert!(preview.contains("by email"), "{preview}");
    assert!(preview.contains("by LinkedIn"), "{preview}");
    let v = l.import_staged(&p, "Second").await;
    assert_eq!(
        (v["created"].as_i64(), v["merged"].as_i64()),
        (Some(0), Some(3)),
        "{v}"
    );
    assert_eq!(l.count("select count(*) from app.sales_people").await, 2);
    let done = lines(&v);
    assert!(
        done.contains("3 rows matched leads you already have"),
        "{done}"
    );
    // The new number and the empty title were filled; the Gmail stays as it was.
    assert_eq!(
        person_text(&l, "anita.rao@gmail.com", "job_title")
            .await
            .as_deref(),
        Some("Head of Sales")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_people_on_one_shared_mailbox_stay_two_people(pool: PgPool) {
    let l = setup(pool).await;
    let v = l
        .import(
            "shared.csv",
            csv(&[
                "Ravi Iyer,98765 00411,info@acme.example,Acme,,,,,",
                "Meera Nair,98765 00412,info@acme.example,Acme,,,,,",
            ]),
            "Shared",
            false,
        )
        .await;
    assert_eq!(
        (v["created"].as_i64(), v["merged"].as_i64()),
        (Some(2), Some(0)),
        "{v}"
    );
    assert_eq!(
        l.count("select count(*) from app.sales_people where name = 'Meera Nair'")
            .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_without_a_number_are_not_doubled_by_a_second_import(pool: PgPool) {
    let l = setup(pool).await;
    let file = csv(&[
        "Nisha Rao,,,Acme Pvt Ltd,,,Buyer,,",
        // A switchboard only: it does not say who she is either.
        "Kiran Das,,,Acme Pvt Ltd,,,Owner,+91 20 4000 5555,",
    ]);
    let first = l.import("nonumber.csv", file, "One", true).await;
    assert_eq!(first["created"], 2, "{first}");
    // The same people, their names written a little differently.
    let again = csv(&[
        "Nisha  Rao,,,Acme Pvt. Ltd.,,,Buyer,,",
        "Kiran Das.,,,ACME,,,Owner,+91 20 4000 5555,",
    ]);
    let second = l.import("nonumber.csv", again, "Two", true).await;
    assert_eq!(
        (second["created"].as_i64(), second["merged"].as_i64()),
        (Some(0), Some(2)),
        "{second}"
    );
    assert_eq!(l.count("select count(*) from app.sales_people").await, 2);
    assert!(
        lines(&second).contains("by name at the same company"),
        "{second}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn punctuated_names_and_the_same_site_are_the_same_company(pool: PgPool) {
    let l = setup(pool).await;
    l.import(
        "one.csv",
        csv(&[
            "Xavier Roy,98765 00431,x@abc.example,A.B.C. Industries,,,,,",
            "Yusuf Ali,98765 00432,y@brightleaf.example,Brightleaf Appliances,,https://brightleaf.example,,,",
            "Tara Das,98765 00435,t@acmetech.example,Acme-Tech Solutions,,,,,",
        ]),
        "One",
        false,
    )
    .await;
    assert_eq!(l.count("select count(*) from app.companies").await, 3);
    l.import(
        "two.csv",
        csv(&[
            "Zoya Khan,98765 00433,z@abc.example,A.B.C. Industries,,,,,",
            "Walter Dsouza,98765 00434,w@brightleaf.example,Brightleaf Appliances India Pvt Ltd,,https://www.brightleaf.example/in,,,",
            "Uma Sen,98765 00436,u@acmetech.example,Acme Tech Solutions Pvt. Ltd.,,,,,",
        ]),
        "Two",
        false,
    )
    .await;
    assert_eq!(
        l.count("select count(*) from app.companies").await,
        3,
        "no company was made twice"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bad_email_waits_with_its_value_and_a_plain_reason(pool: PgPool) {
    let l = setup(pool).await;
    let (_, p) = l
        .upload(
            &l.lead,
            "bad.csv",
            csv(&["Zed Quartz,98765 00421,zed@nowhere,Acme,,,,,"]),
        )
        .await;
    assert_eq!(p["counts"]["review"], 1, "{p}");
    assert!(lines(&p).contains("an email that is not an email"), "{p}");
    let problems = p["problems"].to_string();
    assert!(problems.contains("waits for your decision"), "{problems}");
    let v = l.import_staged(&p, "Bad").await;
    assert_eq!(
        (v["created"].as_i64(), v["review"].as_i64()),
        (Some(0), Some(1)),
        "{v}"
    );
    let token = v["id"].as_str().unwrap();
    let page = review_page(&l, token).await;
    let item = &page["items"][0];
    assert_eq!(item["reason"], "bad_email");
    assert_eq!(item["incoming"]["raw_email"], "zed@nowhere");
    assert!(
        item["reason_words"]
            .as_str()
            .unwrap()
            .contains("cannot be read as an email")
    );
    let (st, d) = decide(&l, token, item["n"].as_i64().unwrap(), "create").await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(
        l.count(
            "select count(*) from app.sales_people where name = 'Zed Quartz' and email is null"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_row_the_database_refuses_waits_and_the_import_goes_on(pool: PgPool) {
    // Apollo's person id is at most 200 characters (0107): this contact cannot be saved.
    let mut bad = json!({
        "id": "c-bad", "first_name": "Too", "last_name": "Long", "email": "too.long@x.example",
        "mobile_phone": "+91 98765 00441", "person_id": "p".repeat(300)
    });
    bad["organization"] = json!({ "name": "Long Co" });
    let good = json!({
        "id": "c-good", "first_name": "Fine", "last_name": "Person", "email": "fine@x.example",
        "mobile_phone": "+91 98765 00442", "organization": { "name": "Fine Co" }
    });
    let fake = FakeApollo::new().with_list("l1", "Mixed", vec![bad, good]);
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake)));
    let (st, p) = l.preview_apollo(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::OK, "{p}");
    let v = l.import_staged(&p, "Mixed").await;
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(
        (v["created"].as_i64(), v["review"].as_i64()),
        (Some(1), Some(1)),
        "{v}"
    );
    assert_eq!(
        l.count("select count(*) from app.companies where name = 'Long Co'")
            .await,
        0,
        "nothing of the refused row was written"
    );
    let token = v["id"].as_str().unwrap();
    let page = review_page(&l, token).await;
    assert_eq!(page["items"][0]["reason"], "create_failed");
    assert_eq!(page["items"][0]["choices"], json!(["skip"]));
    let (st, d) = decide(&l, token, page["items"][0]["n"].as_i64().unwrap(), "create").await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{d}");
}

async fn existing(
    l: &Lane,
    name: &str,
    status: &str,
    email: Option<&str>,
    phone: Option<&str>,
) -> Uuid {
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let id = fx::person_alone(&mut c, l.w.studio, None, name, status, phone)
        .await
        .unwrap();
    if let Some(e) = email {
        sqlx::query("update app.sales_people set email = $2::citext where id = $1")
            .bind(id.as_uuid())
            .bind(e)
            .execute(&mut *c)
            .await
            .unwrap();
    }
    id.as_uuid()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn decisions_are_remembered_by_the_next_import_of_the_same_rows(pool: PgPool) {
    let l = setup(pool).await;
    let dev = existing(&l, "Dev Mehta", "UNKNOWN", None, Some("+919876500777")).await;
    let file = csv(&[
        // The number is Dev's, the name is not: the lead says they are two people.
        "Zed Quartz,98765 00777,,,,,,,",
        // Not a number: the lead leaves it out.
        "Badnumber Person,12345,bad@remember.example,,,,,,",
    ]);
    let v = l.import("remember.csv", file.clone(), "Once", false).await;
    assert_eq!(v["review"], 2, "{v}");
    let token = v["id"].as_str().unwrap();
    let (st, d) = decide(&l, token, 2, "create").await;
    assert_eq!(st, StatusCode::OK, "{d}");
    let zed = d["person_id"].as_str().unwrap().to_string();
    let (st, _) = decide(&l, token, 3, "skip").await;
    assert_eq!(st, StatusCode::OK);

    let (_, p) = l.upload(&l.lead, "remember.csv", file).await;
    assert_eq!(p["counts"]["review"], 0, "{p}");
    assert_eq!(p["counts"]["remembered"], 2, "{p}");
    let again = l.import_staged(&p, "Twice").await;
    assert_eq!(
        (
            again["review"].as_i64(),
            again["merged"].as_i64(),
            again["created"].as_i64()
        ),
        (Some(0), Some(1), Some(0)),
        "{again}"
    );
    let said = lines(&again);
    assert!(said.contains("as you decided before"), "{said}");
    assert!(said.contains("left out again"), "{said}");
    // Zed went to Zed, not to Dev.
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_people_imports pi join app.sales_import_jobs j on j.id = pi.job_id \
             where j.list_name = 'Twice' and pi.person_id = '{zed}'"
        ))
        .await,
        1
    );
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_people_imports where person_id = '{dev}'"
        ))
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn close_safe_conflicts_closes_only_status_doubts_and_keeps_the_status(pool: PgPool) {
    let l = setup(pool).await;
    let anita = existing(&l, "Anita Rao", "CB", Some("anita@safe.example"), None).await;
    existing(&l, "Ravi Iyer", "UNKNOWN", Some("ravi@safe.example"), None).await;
    existing(
        &l,
        "Meera Nair",
        "UNKNOWN",
        Some("meera@safe.example"),
        None,
    )
    .await;
    existing(&l, "Meera Nair", "UNKNOWN", None, Some("+919876500888")).await;
    let v = l
        .import(
            "safe.csv",
            csv(&[
                "Anita Rao,,anita@safe.example,,,,Head of Sales,,Not interested",
                "Ravi Iyer,,ravi@safe.example,,,,,,Call back",
                "Meera Nair,98765 00888,meera@safe.example,,,,,,",
            ]),
            "Safe",
            false,
        )
        .await;
    assert_eq!(v["review"], 3, "{v}");
    let token = v["id"].as_str().unwrap();
    let page = review_page(&l, token).await;
    assert_eq!(page["safe_count"], 2, "{page}");
    let (st, r) = l
        .call(
            Method::POST,
            &format!("/api/sales/imports/{token}/review/close-safe"),
            &l.lead,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["closed"], 2);
    // Merged, own status kept, blanks filled.
    let (status, title): (String, Option<String>) =
        sqlx::query_as("select status, job_title from app.sales_people where id = $1")
            .bind(anita)
            .fetch_one(&l.h.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (status.as_str(), title.as_deref()),
        ("CB", Some("Head of Sales"))
    );
    let page = review_page(&l, token).await;
    assert_eq!(page["safe_count"], 0);
    let reasons: Vec<&str> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["reason"].as_str().unwrap())
        .collect();
    assert_eq!(reasons, ["matches_two_people"], "the other doubt waits");
    let (_, r) = l
        .call(
            Method::POST,
            &format!("/api/sales/imports/{token}/review/close-safe"),
            &l.lead,
            None,
        )
        .await;
    assert_eq!(r["closed"], 0);
}

async fn patch(l: &Lane, id: Uuid, body: Value) {
    let at: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("select updated_at from app.sales_people where id = $1")
            .bind(id)
            .fetch_one(&l.h.db.admin)
            .await
            .unwrap();
    let mut body = body;
    body["updated_at"] = json!(at);
    let (st, v) = l
        .call(
            Method::PATCH,
            &format!("/api/sales/people/{id}"),
            &l.lead,
            Some(body),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_hand_edit_is_never_filled_back_and_keeps_the_lead_on_undo(pool: PgPool) {
    let l = setup(pool).await;
    let file = csv(&[
        "Anita Rao,98765 00451,anita@edit.example,Acme,,,Head of Sales,,",
        "Ravi Iyer,98765 00452,ravi@edit.example,Acme,,,Buyer,,",
    ]);
    let v = l.import("edit.csv", file.clone(), "Edited", false).await;
    let token = v["id"].as_str().unwrap().to_string();
    let anita = person_id(&l, "anita@edit.example").await;
    // The rep clears a wrong title and sends the rest of the form unchanged.
    patch(
        &l,
        anita,
        json!({ "job_title": "", "name": "Anita Rao", "location": "" }),
    )
    .await;
    assert_eq!(
        person_text(&l, "anita@edit.example", "hand_edited")
            .await
            .as_deref(),
        Some("{job_title}"),
        "only what changed counts as a hand edit"
    );
    // Undo keeps the lead a rep worked on.
    let (_, v) = l.get(&format!("/api/sales/imports/{token}"), &l.lead).await;
    assert_eq!(v["undo"], json!({ "removable": 1, "kept": 1 }), "{v}");
    let (st, r) = l
        .call(
            Method::POST,
            &format!("/api/sales/imports/{token}/undo"),
            &l.lead,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        (r["removed"].as_i64(), r["kept"].as_i64()),
        (Some(1), Some(1))
    );
    assert_eq!(l.count("select count(*) from app.sales_people").await, 1);
    // The same file again does not put the cleared title back (Ravi is new again).
    let again = l.import("edit.csv", file, "Again", false).await;
    assert_eq!(
        (again["created"].as_i64(), again["merged"].as_i64()),
        (Some(1), Some(1)),
        "{again}"
    );
    assert_eq!(
        person_text(&l, "anita@edit.example", "job_title").await,
        None
    );
    assert_eq!(
        person_text(&l, "ravi@edit.example", "job_title")
            .await
            .as_deref(),
        Some("Buyer")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_failed_import_can_be_undone(pool: PgPool) {
    let l = setup(pool).await;
    let v = l
        .import(
            "failed.csv",
            csv(&["Anita Rao,98765 00461,anita@failed.example,Acme,,,,,"]),
            "Failed",
            false,
        )
        .await;
    let token = v["id"].as_str().unwrap();
    sqlx::query("update app.sales_import_jobs set state = 'failed' where id = $1::uuid")
        .bind(token)
        .execute(&l.h.db.admin)
        .await
        .unwrap();
    let (_, v) = l.get(&format!("/api/sales/imports/{token}"), &l.lead).await;
    assert_eq!(v["undo"], json!({ "removable": 1, "kept": 0 }), "{v}");
    let (st, r) = l
        .call(
            Method::POST,
            &format!("/api/sales/imports/{token}/undo"),
            &l.lead,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(r["removed"], 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn two_imports_of_one_file_at_once_make_each_person_once(pool: PgPool) {
    let l = setup(pool).await;
    let file = super::imports::big_csv(450);
    let (_, a) = l.upload(&l.lead, "same.csv", file.clone()).await;
    let (_, b) = l.upload(&l.lead, "same.csv", file).await;
    let ta: Uuid = a["token"].as_str().unwrap().parse().unwrap();
    let tb: Uuid = b["token"].as_str().unwrap().parse().unwrap();
    let (st, _) = l.start(&ta.to_string(), "Rep one", false).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    let (st, _) = l.start(&tb.to_string(), "Rep two", false).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    let state = &l.h.state;
    let budget = Duration::from_secs(120);
    let (ra, rb) = tokio::join!(
        run_batches(state, l.w.studio, ta, None, budget),
        run_batches(state, l.w.studio, tb, None, budget)
    );
    ra.unwrap();
    rb.unwrap();
    assert_eq!(l.count("select count(*) from app.sales_people").await, 450);
    let created: i64 = l
        .count("select sum(created)::bigint from app.sales_import_jobs")
        .await;
    assert_eq!(created, 450);
}
