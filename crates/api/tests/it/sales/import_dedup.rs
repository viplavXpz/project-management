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
    // Rows with no mobile are left out (the owner, 23 Dec)...
    let first = l.import("nonumber.csv", file, "One", false).await;
    assert_eq!(
        (
            first["created"].as_i64(),
            first["skipped_no_number"].as_i64()
        ),
        (Some(0), Some(2)),
        "{first}"
    );
    // ...but an import before that brought them in as "No number found".
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let acme = fx::company(&mut c, l.w.studio, None, "Acme Pvt Ltd")
        .await
        .unwrap();
    fx::person(&mut c, acme, "Nisha Rao", "NNF", None)
        .await
        .unwrap();
    fx::person(&mut c, acme, "Kiran Das", "NNF", Some("+912040005555"))
        .await
        .unwrap();
    drop(c);
    // The same people, their names written a little differently.
    let again = csv(&[
        "Nisha  Rao,,,Acme Pvt. Ltd.,,,Buyer,,",
        "Kiran Das.,,,ACME,,,Owner,+91 20 4000 5555,",
    ]);
    let second = l.import("nonumber.csv", again, "Two", false).await;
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
        // An email that is no email: the lead leaves it out.
        "Bademail Person,98765 00778,not-an-email,,,,,,",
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

// ------------------------------------------------------------------------------------------
// The owner's answers of 18 Dec: a moved person, the list stamp, client contacts, client
// companies
// ------------------------------------------------------------------------------------------

async fn company_of(l: &Lane, name: &str) -> Vec<String> {
    sqlx::query_scalar(
        "select coalesce(c.name, '-') from app.sales_people p \
         left join app.companies c on c.id = p.company_id where p.name = $1 order by p.created_at, p.id",
    )
    .bind(name)
    .fetch_all(&l.h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_person_at_another_company_in_the_file_waits_for_a_decision(pool: PgPool) {
    let l = setup(pool).await;
    l.import(
        "before.csv",
        csv(&[
            "Anita Rao,98765 00601,anita@moved.example,Acme Pvt Ltd,,,,,",
            "Ravi Iyer,98765 00602,ravi@moved.example,Acme Pvt Ltd,https://www.linkedin.com/in/ravi-iyer,,Buyer,,",
            "Meera Nair,98765 00603,meera@moved.example,Acme Pvt Ltd,,,,,",
            "Nisha Das,98765 00604,nisha@moved.example,Acme Pvt Ltd,,,,,",
        ]),
        "Before",
        false,
    )
    .await;
    let ravi = person_id(&l, "ravi@moved.example").await;
    sqlx::query("update app.sales_people set owner_id = $2 where id = $1")
        .bind(ravi)
        .bind(l.w.rep_a.as_uuid())
        .execute(&l.h.db.admin)
        .await
        .unwrap();
    let file = csv(&[
        "Anita Rao,,anita@moved.example,Beta Works,,,CEO,,",
        // Only LinkedIn knows him; the status differs too.
        "Ravi Iyer,,ravi@beta.example,Beta Works,in.linkedin.com/in/ravi-iyer/,,CEO,,Not interested",
        // A new number of her own: "a new lead" can make her one (a lead needs a mobile).
        "Meera Nair,98765 00699,meera@moved.example,Beta Works,,,,,",
        // The same company written another way is no move.
        "Nisha Das,,nisha@moved.example,ACME Private Limited,,,Head of Sales,,",
    ]);
    let (_, p) = l.upload(&l.lead, "after.csv", file.clone()).await;
    assert_eq!(p["counts"]["review"], 3, "{p}");
    assert!(lines(&p).contains("3 moved to another company"), "{p}");
    let v = l.import_staged(&p, "After").await;
    assert_eq!(
        (
            v["review"].as_i64(),
            v["merged"].as_i64(),
            v["created"].as_i64()
        ),
        (Some(3), Some(1), Some(0)),
        "{v}"
    );
    let token = v["id"].as_str().unwrap();
    let page = review_page(&l, token).await;
    assert_eq!(page["safe_count"], 0, "a move is never closed in bulk");
    let items = page["items"].as_array().unwrap();
    for i in items {
        assert_eq!(i["reason"], "moved_company", "{i}");
        assert_eq!(
            i["choices"],
            json!(["merge", "move_company", "create", "skip"])
        );
        assert!(
            i["reason_words"]
                .as_str()
                .unwrap()
                .starts_with("Moved company: Acme Pvt Ltd → Beta Works."),
            "{i}"
        );
    }
    assert!(
        items[1]["reason_words"]
            .as_str()
            .unwrap()
            .contains("different status"),
        "{}",
        items[1]
    );
    // Nothing changed while they wait.
    assert_eq!(
        l.count(
            "select count(*) from app.sales_people p join app.companies c on c.id = p.company_id \
             where c.name = 'Acme Pvt Ltd'"
        )
        .await,
        4
    );
    assert_eq!(l.count("select count(*) from app.companies").await, 1);
    assert_eq!(
        person_text(&l, "anita@moved.example", "job_title").await,
        None
    );

    // Keep the old company: only blanks are filled.
    let (st, d) = decide(&l, token, 2, "merge").await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(company_of(&l, "Anita Rao").await, ["Acme Pvt Ltd"]);
    assert_eq!(
        person_text(&l, "anita@moved.example", "job_title")
            .await
            .as_deref(),
        Some("CEO")
    );
    // Move: the company changes, the rep, the status and the filled title do not.
    let (st, d) = decide(&l, token, 3, "move_company").await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(
        (d["outcome"].as_str(), d["person_id"].as_str()),
        (Some("merged"), Some(ravi.to_string().as_str()))
    );
    assert_eq!(company_of(&l, "Ravi Iyer").await, ["Beta Works"]);
    let r = "ravi@moved.example";
    assert_eq!(
        person_text(&l, r, "owner_id").await,
        Some(l.w.rep_a.to_string())
    );
    assert_eq!(person_text(&l, r, "status").await.as_deref(), Some("FU"));
    assert_eq!(
        person_text(&l, r, "job_title").await.as_deref(),
        Some("Buyer")
    );
    assert_eq!(
        l.count(
            "select count(*) from app.sales_timeline where kind = 'change' \
             and summary = 'Company changed from Acme Pvt Ltd to Beta Works'"
        )
        .await,
        1
    );
    // A new lead: both stay.
    let (st, d) = decide(&l, token, 4, "create").await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(
        company_of(&l, "Meera Nair").await,
        ["Acme Pvt Ltd", "Beta Works"]
    );

    // The same file again asks nothing and changes no company.
    let again = l.import("after.csv", file, "Again", false).await;
    assert_eq!(
        (
            again["review"].as_i64(),
            again["created"].as_i64(),
            again["merged"].as_i64()
        ),
        (Some(0), Some(0), Some(4)),
        "{again}"
    );
    assert_eq!(company_of(&l, "Anita Rao").await, ["Acme Pvt Ltd"]);
    assert_eq!(company_of(&l, "Ravi Iyer").await, ["Beta Works"]);

    // Moved back by hand since: the remembered move is not repeated silently.
    sqlx::query(
        "update app.sales_people set company_id = (select id from app.companies where name = 'Acme Pvt Ltd') \
         where id = $1",
    )
    .bind(ravi)
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let third = l
        .import(
            "ravi.csv",
            csv(&["Ravi Iyer,,ravi@beta.example,Beta Works,in.linkedin.com/in/ravi-iyer/,,CEO,,Not interested"]),
            "Third",
            false,
        )
        .await;
    assert_eq!(third["review"], 1, "{third}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn move_company_is_only_for_a_moved_person(pool: PgPool) {
    let l = setup(pool).await;
    existing(&l, "Dev Mehta", "UNKNOWN", None, Some("+919876500777")).await;
    let v = l
        .import(
            "other.csv",
            csv(&["Zed Quartz,98765 00777,,Beta Works,,,,,"]),
            "Other",
            false,
        )
        .await;
    let (st, d) = decide(&l, v["id"].as_str().unwrap(), 2, "move_company").await;
    assert_eq!(
        (st, d["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("not_allowed"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_a_lead_with_no_rep_still_worked_takes_the_new_list(pool: PgPool) {
    let l = setup(pool).await;
    let free = existing(&l, "Free Lead", "UNKNOWN", Some("free@list.example"), None).await;
    let owned = existing(
        &l,
        "Owned Lead",
        "UNKNOWN",
        Some("owned@list.example"),
        None,
    )
    .await;
    let no_list = existing(
        &l,
        "Owned Nolist",
        "UNKNOWN",
        Some("nolist@list.example"),
        None,
    )
    .await;
    let closed = existing(&l, "Closed Lead", "NI", Some("closed@list.example"), None).await;
    let parked = existing(
        &l,
        "Parked Lead",
        "UNKNOWN",
        Some("parked@list.example"),
        None,
    )
    .await;
    for sql in [
        format!("update app.sales_people set list_id = '{}'", l.w.list_cold),
        format!(
            "update app.sales_people set owner_id = '{}' where id in ('{owned}', '{no_list}')",
            l.w.rep_a
        ),
        format!("update app.sales_people set list_id = null where id = '{no_list}'"),
        format!("update app.sales_people set lane = 'closed' where id = '{closed}'"),
        format!("update app.sales_people set parked_at = now() where id = '{parked}'"),
    ] {
        sqlx::query(&sql).execute(&l.h.db.admin).await.unwrap();
    }
    let v = l
        .import(
            "stamp.csv",
            csv(&[
                "Free Lead,98765 00621,free@list.example,,,,,,",
                "Owned Lead,98765 00622,owned@list.example,,,,,,",
                "Owned Nolist,98765 00623,nolist@list.example,,,,,,",
                "Closed Lead,98765 00624,closed@list.example,,,,,,",
                "Parked Lead,98765 00625,parked@list.example,,,,,,",
            ]),
            "Stamp",
            false,
        )
        .await;
    assert_eq!(v["merged"], 5, "{v}");
    let list = async |id: Uuid| -> Option<String> {
        sqlx::query_scalar(
            "select l.name from app.sales_people p left join app.sales_lists l on l.id = p.list_id \
             where p.id = $1",
        )
        .bind(id)
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap()
    };
    let cold = list(closed).await;
    assert!(
        cold.is_some() && cold.as_deref() != Some("Stamp"),
        "{cold:?}"
    );
    assert_eq!(list(free).await.as_deref(), Some("Stamp"));
    assert_eq!(list(owned).await, cold, "a rep's lead keeps its list");
    assert_eq!(list(no_list).await, None, "a rep's lead is put in no list");
    assert_eq!(list(parked).await, cold);
    // The reps keep their leads.
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_people where owner_id = '{}'",
            l.w.rep_a
        ))
        .await,
        2
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_clients_contact_waits_and_says_no_more_than_that(pool: PgPool) {
    let l = setup(pool).await;
    let client = l.h.studio.client_company("Secret Client Co").await.unwrap();
    l.h.studio
        .client(client, "Kavya Client", "kavya.s@gmail.com")
        .await
        .unwrap();
    let gone =
        l.h.studio
            .client(client, "Gone Client", "gone@client.example")
            .await
            .unwrap();
    l.h.studio
        .set_user_status(gone, db::testing::UserStatus::Deactivated)
        .await
        .unwrap();
    // The lead she was before: only LinkedIn ties the file's row to her.
    let lead = existing(&l, "Kavya S", "UNKNOWN", Some("kavyas@gmail.com"), None).await;
    sqlx::query("update app.sales_people set linkedin_url = 'https://www.linkedin.com/in/kavya-s' where id = $1")
        .bind(lead)
        .execute(&l.h.db.admin)
        .await
        .unwrap();
    let file = csv(&[
        "Kavya Client,98765 00631,Kavya.S+work@googlemail.com,Elsewhere,,,,,",
        "Kavya S,98765 00632,kavya@elsewhere.example,Elsewhere,linkedin.com/in/kavya-s,,,,",
        "Gone Client,98765 00633,gone@client.example,Elsewhere,,,,,",
        "Other Person,98765 00634,other@client.example,Elsewhere,,,,,",
    ]);
    let (_, p) = l.upload(&l.lead, "contacts.csv", file.clone()).await;
    assert_eq!(
        (p["counts"]["review"].as_i64(), p["counts"]["new"].as_i64()),
        (Some(2), Some(2)),
        "{p}"
    );
    assert!(lines(&p).contains("2 a client's contact"), "{p}");
    let v = l.import_staged(&p, "Contacts").await;
    assert_eq!(
        (v["review"].as_i64(), v["created"].as_i64()),
        (Some(2), Some(2)),
        "{v}"
    );
    let token = v["id"].as_str().unwrap();
    let page = review_page(&l, token).await;
    for i in page["items"].as_array().unwrap() {
        assert_eq!(i["reason"], "client_contact", "{i}");
        assert_eq!(i["reason_words"], "This person is a client's contact.");
    }
    assert!(!page.to_string().contains("Secret Client"), "{page}");
    for n in [2, 3] {
        let (st, d) = decide(&l, token, n, "skip").await;
        assert_eq!(st, StatusCode::OK, "{d}");
    }
    let again = l.import("contacts.csv", file, "Again", false).await;
    assert_eq!(
        (
            again["review"].as_i64(),
            again["created"].as_i64(),
            again["merged"].as_i64()
        ),
        (Some(0), Some(0), Some(2)),
        "{again}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_clients_company_is_joined_by_name_and_site_together(pool: PgPool) {
    let l = setup(pool).await;
    let mut ids = Vec::new();
    for (name, site) in [
        (
            "Brightleaf Appliances",
            Some("https://www.brightleaf.example"),
        ),
        ("Northwind Traders", Some("northwind.example")),
        ("Harbor Lane", None),
    ] {
        let id = l.h.studio.client_company(name).await.unwrap();
        sqlx::query("update app.companies set website = $2 where id = $1")
            .bind(id.as_uuid())
            .bind(site)
            .execute(&l.h.db.admin)
            .await
            .unwrap();
        ids.push(id.as_uuid());
    }
    // A prospect of the same name and site is already there: the client is still the one joined.
    sqlx::query(
        "insert into app.companies (studio_id, name, website) values ($1, 'Brightleaf Appliances', 'brightleaf.example')",
    )
    .bind(l.w.studio.as_uuid())
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let v = l
        .import(
            "clients.csv",
            csv(&[
                "Asha One,98765 00641,asha@one.example,Brightleaf Appliances Pvt. Ltd.,,brightleaf.example/in,,,",
                // The same name on another site, or on no site: a prospect, as before.
                "Bela Two,98765 00642,bela@two.example,Northwind Traders,,northwind-other.example,,,",
                "Chitra Three,98765 00643,chitra@three.example,Northwind Traders,,,,,",
                // The client has no site to agree with.
                "Dina Four,98765 00644,dina@four.example,Harbor Lane,,harborlane.example,,,",
                // The same site under another name: a prospect.
                "Esha Five,98765 00645,esha@five.example,Northwind Logistics,,northwind.example,,,",
            ]),
            "Clients",
            false,
        )
        .await;
    assert_eq!(v["created"], 5, "{v}");
    let at = async |name: &str| -> Uuid {
        sqlx::query_scalar("select company_id from app.sales_people where name = $1")
            .bind(name)
            .fetch_one(&l.h.db.admin)
            .await
            .unwrap()
    };
    assert_eq!(at("Asha One").await, ids[0]);
    for name in ["Bela Two", "Chitra Three", "Dina Four", "Esha Five"] {
        assert!(!ids.contains(&at(name).await), "{name}");
    }
    // The client's own record is not touched by the file.
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.companies where id = '{}' and website = 'https://www.brightleaf.example' \
             and location is null and country is null",
            ids[0]
        ))
        .await,
        1
    );
    // Undo leaves the client where it is.
    let token = v["id"].as_str().unwrap();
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
        l.count("select count(*) from app.companies where client_since is not null")
            .await,
        3
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_company_is_not_filled_by_an_apollo_list_imported_twice(pool: PgPool) {
    let contact = json!({
        "id": "c-1", "first_name": "Asha", "last_name": "One", "email": "asha@one.example",
        "mobile_phone": "+91 98765 00651",
        "organization": { "name": "Brightleaf Appliances", "website_url": "https://brightleaf.example",
            "city": "Pune", "country": "India", "founded_year": 2004, "naics_codes": ["33522"] }
    });
    let fake = FakeApollo::new().with_list("l1", "Clients", vec![contact]);
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake)));
    let client =
        l.h.studio
            .client_company("Brightleaf Appliances")
            .await
            .unwrap();
    sqlx::query("update app.companies set website = 'brightleaf.example' where id = $1")
        .bind(client.as_uuid())
        .execute(&l.h.db.admin)
        .await
        .unwrap();
    for (name, created) in [("One", 1), ("Two", 0)] {
        let (_, p) = l.preview_apollo(&l.lead, "l1").await;
        let v = l.import_staged(&p, name).await;
        assert_eq!(
            (v["created"].as_i64(), v["review"].as_i64()),
            (Some(created), Some(0)),
            "{v}"
        );
    }
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.companies c join app.sales_people p on p.company_id = c.id \
             where c.id = '{}' and c.location is null and c.country is null and c.founded_year is null \
               and c.naics_code is null",
            client.as_uuid()
        ))
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_person_at_two_companies_in_one_file_waits_and_undo_takes_them_back(pool: PgPool) {
    let l = setup(pool).await;
    let (_, p) = l
        .upload(
            &l.lead,
            "two.csv",
            csv(&[
                "Anita Rao,98765 00661,anita@two.example,Acme,,,,,",
                "Anita Rao,98765 00661,anita@two.example,Beta Works,,,,,",
            ]),
        )
        .await;
    assert_eq!(
        (
            p["counts"]["new"].as_i64(),
            p["counts"]["review"].as_i64(),
            p["counts"]["in_file"].as_i64()
        ),
        (Some(1), Some(1), Some(0)),
        "{p}"
    );
    let v = l.import_staged(&p, "Two").await;
    assert_eq!(
        (v["created"].as_i64(), v["review"].as_i64()),
        (Some(1), Some(1)),
        "{v}"
    );
    let token = v["id"].as_str().unwrap();
    let (st, d) = decide(&l, token, 3, "move_company").await;
    assert_eq!(st, StatusCode::OK, "{d}");
    assert_eq!(company_of(&l, "Anita Rao").await, ["Beta Works"]);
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
        (Some(1), Some(0)),
        "{r}"
    );
    assert_eq!(l.count("select count(*) from app.companies").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn close_safe_looks_again_at_rows_that_have_waited(pool: PgPool) {
    let l = setup(pool).await;
    let moved = existing(&l, "Moved Since", "CB", Some("moved@wait.example"), None).await;
    existing(&l, "Client Since", "CB", Some("client@wait.example"), None).await;
    existing(&l, "Still Safe", "CB", Some("safe@wait.example"), None).await;
    let v = l
        .import(
            "wait.csv",
            csv(&[
                "Moved Since,,moved@wait.example,Acme,,,,,Not interested",
                "Client Since,,client@wait.example,Acme,,,,,Not interested",
                "Still Safe,,safe@wait.example,Acme,,,,,Not interested",
            ]),
            "Wait",
            false,
        )
        .await;
    let token = v["id"].as_str().unwrap();
    assert_eq!(review_page(&l, token).await["safe_count"], 3);
    // While they wait, one gets another company and one becomes a client's contact.
    sqlx::query(
        "with c as (insert into app.companies (studio_id, name) values ($1, 'Beta Works') returning id) \
         update app.sales_people set company_id = (select id from c) where id = $2",
    )
    .bind(l.w.studio.as_uuid())
    .bind(moved)
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let client = l.h.studio.client_company("Some Client").await.unwrap();
    l.h.studio
        .client(client, "Client Since", "client@wait.example")
        .await
        .unwrap();
    assert_eq!(review_page(&l, token).await["safe_count"], 1);
    let (_, r) = l
        .call(
            Method::POST,
            &format!("/api/sales/imports/{token}/review/close-safe"),
            &l.lead,
            None,
        )
        .await;
    assert_eq!(r["closed"], 1, "{r}");
    assert_eq!(
        review_page(&l, token).await["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
