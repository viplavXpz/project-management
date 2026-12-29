//! "Find numbers and emails" (Apollo, 15 Dec 2026): the cost, the press, the job in batches of
//! 10, the webhook with the numbers, and the lead's Details line. Apollo is always the fake.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use api::sales_deps::{SalesDeps, apollo::ApolloDeps};
use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use domain::clock::Clock;
use providers::apollo::{
    Apollo, ApolloError, ApolloList, ApolloPage, FakeApollo, MatchDetail, MatchedPerson,
};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::imports::{Lane, setup};

/// Lead `i` of the test list: the first 13 have no email, the odd ones a mobile; Lead23 is
/// do-not-contact. As in Apollo's contact search, the contact's own id (`c{i}`) is not the
/// person's (`ap{i}`, what `bulk_match` and the webhook know them by).
fn contact(i: usize) -> Value {
    let mut c = json!({
        "id": format!("c{i}"),
        "person_id": format!("ap{i}"),
        "first_name": format!("Lead{i:02}"),
        "last_name": "Fetch",
        "title": "Buyer",
        "country": "India",
        "organization": {"name": format!("Fetch Co {i}"), "website_url": format!("https://fetchco{i}.example")}
    });
    if i >= 13 {
        c["email"] = json!(format!("lead{i}@fetchco.example"));
    }
    if i % 2 == 1 {
        c["mobile_phone"] = json!(format!("+91 98761 {:05}", 10_000 + i));
    }
    if i == 23 {
        c["do_not_contact"] = json!(true);
    }
    c
}

/// Apollo knows everyone but ap5; it has an email for each, and a number for the even ones
/// but ap4.
fn fake() -> FakeApollo {
    let contacts = (0..24).map(contact).collect();
    let mut f = FakeApollo::new().with_list("l1", "Fetch list", contacts);
    for i in (0..24).filter(|i| *i != 5) {
        let email = format!("found{i}@fetchco.example");
        let phone = format!("+91 98762 {:05}", 20_000 + i);
        let phones: Vec<&str> = if i % 2 == 0 && i != 4 {
            vec![phone.as_str()]
        } else {
            vec![]
        };
        f = f.with_person(&format!("ap{i}"), Some(&email), &phones);
    }
    f
}

/// A lane whose Apollo is `fake`, with the test list imported, on a public https address (Apollo
/// can reach its webhook there). The import brings in the twelve with a mobile; the twelve
/// without one are left out (the owner, 23 Dec), so they are added as an import kept them
/// before: "No number found", closed, the import's.
async fn imported(pool: PgPool, fake: &FakeApollo) -> (Lane, Uuid) {
    imported_on(pool, fake, "https://portal.example.com").await
}

/// [`imported`] with the app at `origin`.
async fn imported_on(pool: PgPool, fake: &FakeApollo, origin: &str) -> (Lane, Uuid) {
    let mut l = setup(pool).await;
    let mut config = (*l.h.state.config).clone();
    config.app_origin = origin.into();
    l.h.state.config = Arc::new(config);
    let mut l = l.with_apollo(ApolloDeps::with_client(Arc::new(fake.clone())));
    // The jobs run on the harness's state: the same Apollo there.
    l.h.state.sales = Arc::new(SalesDeps {
        apollo: ApolloDeps::with_client(Arc::new(fake.clone())),
        ..SalesDeps::fake()
    });
    let (st, p) = l.preview_apollo(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::OK, "{p}");
    let token = p["token"].as_str().unwrap().to_string();
    let (st, s) = l.start(&token, "Fetch list", false).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{s}");
    l.run_jobs().await;
    let (_, v) = l.get(&format!("/api/sales/imports/{token}"), &l.lead).await;
    assert_eq!(
        (v["created"].as_i64(), v["skipped_no_number"].as_i64()),
        (Some(12), Some(12)),
        "{v}"
    );
    let job = Uuid::parse_str(&token).unwrap();
    for i in (0..24).filter(|i| i % 2 == 0) {
        let email = (i >= 13).then(|| format!("lead{i}@fetchco.example"));
        sqlx::query(
            "with p as ( \
               insert into app.sales_people (studio_id, name, email, status, lane, apollo_id, \
                 apollo_person_id, data_source, list_id) \
               select j.studio_id, $2, $3::text::public.citext, 'NNF', 'closed', $4, $5, 'Apollo', \
                 (select list_id from app.sales_people where apollo_person_id = 'ap1') \
               from app.sales_import_jobs j where j.id = $1 \
               returning id, studio_id) \
             insert into app.sales_people_imports (person_id, job_id, studio_id, created) \
             select id, $1, studio_id, true from p",
        )
        .bind(job)
        .bind(format!("Lead{i:02} Fetch"))
        .bind(email)
        .bind(format!("c{i}"))
        .bind(format!("ap{i}"))
        .execute(&l.h.db.admin)
        .await
        .unwrap();
    }
    (l, job)
}

async fn pid(l: &Lane, apollo_id: &str) -> Uuid {
    sqlx::query_scalar("select id from app.sales_people where apollo_person_id = $1")
        .bind(apollo_id)
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap()
}

async fn email_of(l: &Lane, apollo_id: &str) -> Option<String> {
    sqlx::query_scalar("select email::text from app.sales_people where apollo_person_id = $1")
        .bind(apollo_id)
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap()
}

/// (e164, is_main, valid) of a lead's numbers, oldest first.
async fn phones_of(l: &Lane, apollo_id: &str) -> Vec<(String, bool, bool)> {
    sqlx::query_as(
        "select ph.e164, ph.is_main, ph.valid from app.sales_phones ph \
         join app.sales_people p on p.id = ph.person_id where p.apollo_person_id = $1 \
         order by ph.created_at, ph.id",
    )
    .bind(apollo_id)
    .fetch_all(&l.h.db.admin)
    .await
    .unwrap()
}

async fn number_line(l: &Lane, session: &str, apollo_id: &str) -> Value {
    let (st, v) = l
        .get(
            &format!("/api/sales/people/{}", pid(l, apollo_id).await),
            session,
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    v["apollo_number"].clone()
}

async fn preview(l: &Lane, body: Value) -> (StatusCode, Value) {
    l.call(
        Method::POST,
        "/api/sales/apollo/fetch/preview",
        &l.lead,
        Some(body),
    )
    .await
}

async fn press(l: &Lane, body: Value) -> (StatusCode, Value) {
    l.call(Method::POST, "/api/sales/apollo/fetch", &l.lead, Some(body))
        .await
}

/// Play Apollo's part: post a webhook body to the address it was given.
async fn deliver(l: &Lane, url: &str, body: &Value) -> StatusCode {
    let path = &url[url
        .find("/api/sales/apollo/numbers/")
        .expect("our webhook path")..];
    let req = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    l.send(req).await.status()
}

fn bulk_calls(f: &FakeApollo) -> Vec<String> {
    f.calls()
        .into_iter()
        .filter(|c| c.starts_with("bulk_match"))
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_button_needs_the_key_and_sales_import(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    let body = json!({ "import_id": import });
    let rep = l.h.session_for(l.w.rep_a).await;
    for (method, uri) in [
        (Method::POST, "/api/sales/apollo/fetch/preview".to_string()),
        (Method::POST, "/api/sales/apollo/fetch".to_string()),
        (Method::GET, format!("/api/sales/imports/{import}/apollo")),
    ] {
        let b = (method == Method::POST).then(|| json!({ "import_id": import, "phones": true }));
        let b = if uri.ends_with("preview") {
            Some(body.clone())
        } else {
            b
        };
        let (st, _) = l.call(method, &uri, &rep, b).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{uri} is not for a rep");
    }
    let l = l.with_apollo(ApolloDeps::not_set_up());
    let (st, e) = preview(&l, body.clone()).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("apollo_not_set_up"))
    );
    let (st, e) = press(&l, json!({ "import_id": import, "phones": true })).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("apollo_not_set_up"))
    );
    assert!(bulk_calls(&f).is_empty());
}

/// On a copy Apollo cannot reach (a local or plain-http `APP_ORIGIN`), numbers would be paid
/// for and never arrive: a phones press is refused before anything is spent, the preview says
/// so, and emails only still works (review I-3).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn numbers_need_a_public_address(pool: PgPool) {
    let f = fake();
    let (l, import) = imported_on(pool, &f, "http://localhost:5173").await;
    let (st, p) = preview(&l, json!({ "import_id": import })).await;
    assert_eq!(
        (st, p["phones_reachable"].as_bool()),
        (StatusCode::OK, Some(false)),
        "{p}"
    );
    let (st, e) = press(&l, json!({ "import_id": import, "phones": true })).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::CONFLICT, Some("apollo_webhook_unreachable")),
        "{e}"
    );
    l.run_jobs().await;
    assert!(bulk_calls(&f).is_empty(), "nothing spent");
    let (st, v) = press(&l, json!({ "import_id": import, "phones": false })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    l.run_jobs().await;
    assert!(
        bulk_calls(&f).iter().all(|c| !c.ends_with(":phones")),
        "{:?}",
        bulk_calls(&f)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_preview_counts_and_prices(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    let (st, p) = preview(&l, json!({ "import_id": import })).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(
        (
            p["leads"].as_i64(),
            p["skipped"].as_i64(),
            p["taken"].as_i64()
        ),
        (Some(24), Some(1), Some(18))
    );
    assert_eq!(
        (p["need_email"].as_i64(), p["need_phone"].as_i64()),
        (Some(13), Some(12))
    );
    assert_eq!(
        (p["email_credits"].as_i64(), p["phone_credits"].as_i64()),
        (Some(13), Some(96))
    );
    assert_eq!(
        p["sentence"],
        "13 leads have no email, 12 have no number. Up to 13 email credits and 96 phone credits \
         (Apollo charges only for what it finds)."
    );
    assert_eq!(
        (p["cap"].as_i64(), p["too_many"].as_bool()),
        (Some(500), Some(false))
    );
    assert_eq!(p["phones_reachable"], true, "a public https address");
    // A selection over 500 is refused.
    let many: Vec<Uuid> = (0..501).map(|_| Uuid::now_v7()).collect();
    let (st, p) = preview(&l, json!({ "person_ids": many })).await;
    assert_eq!((st, p["too_many"].as_bool()), (StatusCode::OK, Some(true)));
    let (st, e) = press(&l, json!({ "person_ids": many, "phones": true })).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("too_many"))
    );
    // Nothing was spent.
    assert!(bulk_calls(&f).is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn emails_fill_only_empty_fields(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    // Someone types ap12's email after the press: it is never replaced.
    let (st, v) = press(&l, json!({ "import_id": import, "phones": true })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    assert_eq!(
        (v["state"].as_str(), v["total"].as_i64()),
        (Some("running"), Some(18))
    );
    sqlx::query(
        "update app.sales_people set email = 'typed@fetchco.example' where apollo_person_id = 'ap12'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    l.run_jobs().await;
    // The twelve that want a number first (ten, then two), then the six that only want an
    // email, without asking Apollo for numbers.
    assert_eq!(
        bulk_calls(&f),
        vec![
            "bulk_match:10:phones",
            "bulk_match:2:phones",
            "bulk_match:6"
        ]
    );
    assert_eq!(
        email_of(&l, "ap0").await.as_deref(),
        Some("found0@fetchco.example")
    );
    assert_eq!(email_of(&l, "ap5").await, None, "Apollo did not find ap5");
    assert_eq!(
        email_of(&l, "ap12").await.as_deref(),
        Some("typed@fetchco.example")
    );
    assert_eq!(
        email_of(&l, "ap14").await.as_deref(),
        Some("lead14@fetchco.example")
    );
    assert_eq!(
        l.count(
            "select count(*) from app.sales_timeline where summary = 'Found through Apollo: email'"
        )
        .await,
        11
    );
    let (_, v) = l
        .get(&format!("/api/sales/imports/{import}/apollo"), &l.lead)
        .await;
    let v = &v["fetch"];
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(
        (
            v["done"].as_i64(),
            v["emails_found"].as_i64(),
            v["numbers_waiting"].as_i64()
        ),
        (Some(18), Some(11), Some(12))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn numbers_arrive_through_the_webhook(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    // ap2's only number is one nobody could read (kept, not valid, and the main one).
    sqlx::query(
        "insert into app.sales_phones (studio_id, person_id, e164, is_main, raw, valid) \
         select studio_id, id, '12345', true, '12345', false from app.sales_people where apollo_person_id = 'ap2'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let (st, v) = press(&l, json!({ "import_id": import, "phones": true })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    l.run_jobs().await;
    assert_eq!(number_line(&l, &l.lead, "ap0").await, "waiting");
    assert_eq!(
        number_line(&l, &l.lead, "ap1").await,
        Value::Null,
        "ap1 has a number"
    );
    let hooks = f.take_webhooks();
    assert_eq!(hooks.len(), 2);
    for (url, body) in &hooks {
        assert!(url.contains("/api/sales/apollo/numbers/"), "{url}");
        assert_eq!(deliver(&l, url, body).await, StatusCode::OK);
    }
    // A lead with no number: Apollo's becomes the main one.
    assert_eq!(
        phones_of(&l, "ap0").await,
        vec![("+919876220000".into(), true, true)]
    );
    // A lead whose only number is unreadable: Apollo's is added and becomes the main one.
    let ap2 = phones_of(&l, "ap2").await;
    assert_eq!(ap2.len(), 2, "{ap2:?}");
    assert!(ap2.contains(&("12345".into(), false, false)), "{ap2:?}");
    assert!(
        ap2.contains(&("+919876220002".into(), true, true)),
        "{ap2:?}"
    );
    assert_eq!(number_line(&l, &l.lead, "ap0").await, Value::Null);
    // Named with no number: it waits out the day (Apollo may still send one), then has none.
    assert_eq!(number_line(&l, &l.lead, "ap4").await, "waiting");
    assert_eq!(
        l.count(
            "select count(*) from app.sales_timeline where summary = 'Found through Apollo: number'"
        )
        .await,
        11
    );
    let (_, v) = l
        .get(&format!("/api/sales/imports/{import}/apollo"), &l.lead)
        .await;
    let v = &v["fetch"];
    assert_eq!(
        (
            v["numbers_found"].as_i64(),
            v["numbers_none"].as_i64(),
            v["numbers_waiting"].as_i64()
        ),
        (Some(11), Some(0), Some(1)),
        "{v}"
    );
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::hours(24) + chrono::Duration::minutes(1));
    assert_eq!(number_line(&l, &l.lead, "ap4").await, "none");
    let (_, v) = l
        .get(&format!("/api/sales/imports/{import}/apollo"), &l.lead)
        .await;
    let v = &v["fetch"];
    assert_eq!(
        (v["numbers_none"].as_i64(), v["numbers_waiting"].as_i64()),
        (Some(1), Some(0)),
        "{v}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_token_works_only_for_its_leads_until_it_expires(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    press(&l, json!({ "import_id": import, "phones": true })).await;
    l.run_jobs().await;
    let hooks = f.take_webhooks();
    let (url, body) = &hooks[0];
    // The first request's body also names ap22, a lead of the second request.
    let mut sneaky = body.clone();
    sneaky["people"].as_array_mut().unwrap().push(
        json!({"id": "person-ap22", "phone_numbers": [{"sanitized_number": "+919999999999"}]}),
    );
    assert_eq!(deliver(&l, url, &sneaky).await, StatusCode::OK);
    assert!(
        phones_of(&l, "ap22").await.is_empty(),
        "not a lead of that request"
    );
    assert_eq!(number_line(&l, &l.lead, "ap22").await, "waiting");
    // Used, but not expired: a later call still adds what it names (review I-1).
    let again = json!({"people": [{"id": "person-ap4", "phone_numbers": [{"sanitized_number": "+919888888888"}]}]});
    assert_eq!(deliver(&l, url, &again).await, StatusCode::OK);
    assert_eq!(
        phones_of(&l, "ap4").await,
        vec![("+919888888888".into(), true, true)]
    );
    // Unknown tokens, of the right shape or not.
    let base = &url[..url.rfind('/').unwrap() + 1];
    let fake_token = "A".repeat(43);
    assert_eq!(
        deliver(&l, &format!("{base}{fake_token}"), &again).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        deliver(&l, &format!("{base}short"), &again).await,
        StatusCode::NOT_FOUND
    );
    // Expired: a day has passed.
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::hours(24) + chrono::Duration::minutes(1));
    let (url2, body2) = &hooks[1];
    assert_eq!(deliver(&l, url2, body2).await, StatusCode::NOT_FOUND);
    assert!(phones_of(&l, "ap22").await.is_empty());
    // Only the hash is kept.
    let token = &url2[url2.rfind('/').unwrap() + 1..];
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_apollo_requests where token_hash = convert_to('{token}', 'UTF8')"
        ))
        .await,
        0
    );
}

/// Apollo may send a batch's numbers as several callbacks (one a person, or a retry): each one
/// adds what it names, and a lead it does not name keeps waiting (review I-1).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_callback_until_the_link_expires_adds_what_it_names(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    press(&l, json!({ "import_id": import, "phones": true })).await;
    l.run_jobs().await;
    let hooks = f.take_webhooks();
    let (url, body) = &hooks[0];
    let people = body["people"].as_array().unwrap().clone();
    let one = |id: &str| -> Value {
        let p = people
            .iter()
            .find(|p| p["id"] == format!("person-{id}"))
            .unwrap_or_else(|| panic!("{id} in the batch"));
        json!({ "person": p })
    };
    // ap0's number alone first: nobody else of the batch is told "no number".
    assert_eq!(deliver(&l, url, &one("ap0")).await, StatusCode::OK);
    assert_eq!(
        phones_of(&l, "ap0").await,
        vec![("+919876220000".into(), true, true)]
    );
    assert_eq!(number_line(&l, &l.lead, "ap6").await, "waiting");
    // ap6's comes in a second call to the same address.
    assert_eq!(deliver(&l, url, &one("ap6")).await, StatusCode::OK);
    assert_eq!(
        phones_of(&l, "ap6").await,
        vec![("+919876220006".into(), true, true)]
    );
    // The same call again (Apollo retries) adds nothing twice.
    assert_eq!(deliver(&l, url, &one("ap6")).await, StatusCode::OK);
    assert_eq!(phones_of(&l, "ap6").await.len(), 1);
    // A lead named with no number keeps waiting: "no number" is the 24-hour wait's to say.
    assert_eq!(deliver(&l, url, &one("ap4")).await, StatusCode::OK);
    assert_eq!(number_line(&l, &l.lead, "ap4").await, "waiting");
    // The whole body, late: the others' numbers still land.
    assert_eq!(deliver(&l, url, body).await, StatusCode::OK);
    assert_eq!(
        phones_of(&l, "ap8").await,
        vec![("+919876220008".into(), true, true)]
    );
    assert_eq!(
        l.count(
            "select count(*) from app.sales_timeline where summary = 'Found through Apollo: number'"
        )
        .await,
        9,
        "ap0..ap18 but ap4, each once"
    );
}

/// A body nobody can read (Apollo changed its shape) uses nothing up: the leads keep waiting and
/// the real numbers still land (review I-1).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unreadable_callback_changes_nothing(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    press(&l, json!({ "import_id": import, "phones": true })).await;
    l.run_jobs().await;
    let hooks = f.take_webhooks();
    let (url, body) = &hooks[0];
    let path = &url[url.find("/api/sales/apollo/numbers/").unwrap()..];
    let req = Request::builder()
        .method(Method::POST)
        .uri(path)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{\"contacts_v2\": [{\"pid\": 1}"))
        .unwrap();
    assert_eq!(l.send(req).await.status(), StatusCode::OK);
    let weird = json!({ "data": { "persons": [{ "pid": "person-ap0" }] } });
    assert_eq!(deliver(&l, url, &weird).await, StatusCode::OK);
    assert_eq!(number_line(&l, &l.lead, "ap0").await, "waiting");
    assert_eq!(number_line(&l, &l.lead, "ap2").await, "waiting");
    assert_eq!(deliver(&l, url, body).await, StatusCode::OK);
    assert_eq!(
        phones_of(&l, "ap0").await,
        vec![("+919876220000".into(), true, true)]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_wait_ends_after_24_hours(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    press(&l, json!({ "import_id": import, "phones": true })).await;
    l.run_jobs().await;
    assert_eq!(number_line(&l, &l.lead, "ap0").await, "waiting");
    let ap0 = pid(&l, "ap0").await;
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::hours(24) + chrono::Duration::minutes(1));
    assert_eq!(number_line(&l, &l.lead, "ap0").await, "none");
    // The wait is over, so a new press may ask again.
    let (_, p) = preview(&l, json!({ "person_ids": [ap0] })).await;
    assert_eq!(p["need_phone"], 1, "{p}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn nothing_is_fetched_twice(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    press(&l, json!({ "import_id": import, "phones": true })).await;
    // Pressed again before the job ran: the leads are queued, nothing is left to find.
    let (st, e) = press(&l, json!({ "import_id": import, "phones": true })).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("nothing_to_find"))
    );
    l.run_jobs().await;
    // After: only ap5 (not found) lacks an email; everyone else waits or has a number.
    let (_, p) = preview(&l, json!({ "import_id": import })).await;
    assert_eq!(
        (p["need_email"].as_i64(), p["need_phone"].as_i64()),
        (Some(1), Some(0)),
        "{p}"
    );
    assert_eq!(bulk_calls(&f).len(), 3);
}

/// Round 4, 9.7: "missing" is no email or one that bounced (0138). A found email replaces a
/// bounced one no rep typed (never the same address again), and clears "won't share".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bounced_email_is_asked_for_and_replaced(pool: PgPool) {
    let f = fake();
    let (l, _) = imported(pool, &f).await;
    // ap15, ap17 and ap19 have an email and a mobile: nothing to find, until their email bounces.
    sqlx::query(
        "update app.sales_people set email_bounced = true, email_wont_share_at = now() \
         where apollo_person_id = 'ap15'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    // A rep typed ap17's address: it stays, bounced or not.
    sqlx::query(
        "update app.sales_people set email_bounced = true, hand_edited = '{email}' \
         where apollo_person_id = 'ap17'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    // ap19's bounced address is the one Apollo has: it is not written again, nor un-bounced.
    sqlx::query(
        "update app.sales_people set email = 'found19@fetchco.example', email_bounced = true \
         where apollo_person_id = 'ap19'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    // ap1 has no email, and the rep said the client won't share one.
    sqlx::query(
        "update app.sales_people set email_wont_share_at = now() where apollo_person_id = 'ap1'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let ids = vec![
        pid(&l, "ap1").await,
        pid(&l, "ap15").await,
        pid(&l, "ap17").await,
        pid(&l, "ap19").await,
    ];
    let (st, p) = preview(&l, json!({ "person_ids": ids })).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(
        (p["need_email"].as_i64(), p["need_phone"].as_i64()),
        (Some(3), Some(0)),
        "ap1, ap15 and ap19; never ap17: {p}"
    );
    let (st, v) = press(&l, json!({ "person_ids": ids, "phones": false })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    assert_eq!(v["total"], 3, "{v}");
    l.run_jobs().await;
    assert_eq!(bulk_calls(&f), vec!["bulk_match:3"]);
    let state = async |id: &str| -> (Option<String>, bool, bool) {
        sqlx::query_as(
            "select email::text, email_bounced, email_wont_share_at is not null \
             from app.sales_people where apollo_person_id = $1",
        )
        .bind(id)
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap()
    };
    assert_eq!(
        state("ap15").await,
        (Some("found15@fetchco.example".into()), false, false)
    );
    assert_eq!(
        state("ap1").await,
        (Some("found1@fetchco.example".into()), false, false)
    );
    assert_eq!(
        state("ap17").await,
        (Some("lead17@fetchco.example".into()), true, false)
    );
    assert_eq!(
        state("ap19").await,
        (Some("found19@fetchco.example".into()), true, false)
    );
    assert_eq!(
        l.count(
            "select count(*) from app.sales_timeline where summary = 'Found through Apollo: email'"
        )
        .await,
        2
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn emails_only_asks_for_no_numbers(pool: PgPool) {
    let f = fake();
    let (l, _) = imported(pool, &f).await;
    let ids = vec![
        pid(&l, "ap0").await,
        pid(&l, "ap1").await,
        pid(&l, "ap14").await,
    ];
    let (st, v) = press(&l, json!({ "person_ids": ids, "phones": false })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    // ap14 has an email and only lacks a number: emails only leaves it out.
    assert_eq!(v["total"], 2);
    l.run_jobs().await;
    assert_eq!(bulk_calls(&f), vec!["bulk_match:2"]);
    assert!(f.take_webhooks().is_empty());
    assert_eq!(
        email_of(&l, "ap1").await.as_deref(),
        Some("found1@fetchco.example")
    );
    assert_eq!(number_line(&l, &l.lead, "ap0").await, Value::Null);
    let (_, v) = l
        .get(
            &format!("/api/sales/apollo/fetches/{}", v["id"].as_str().unwrap()),
            &l.lead,
        )
        .await;
    assert_eq!(
        (v["state"].as_str(), v["import_id"].as_str()),
        (Some("done"), None)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn out_of_credits_and_a_refused_key_stop_the_fetch(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    f.fail_with(ApolloError::OutOfCredits);
    let (_, v) = press(&l, json!({ "import_id": import, "phones": true })).await;
    l.run_jobs().await;
    let id = v["id"].as_str().unwrap();
    let (_, v) = l
        .get(&format!("/api/sales/apollo/fetches/{id}"), &l.lead)
        .await;
    assert_eq!(
        (
            v["state"].as_str(),
            v["stop_reason"].as_str(),
            v["done"].as_i64()
        ),
        (Some("stopped"), Some("out_of_credits"), Some(0)),
        "{v}"
    );
    assert_eq!(bulk_calls(&f).len(), 1, "no retries burn the queue");
    assert_eq!(number_line(&l, &l.lead, "ap0").await, Value::Null);
    // The stopped press holds nothing: a new one may take the same leads.
    f.fail_with(ApolloError::KeyRefused);
    let (st, v) = press(&l, json!({ "import_id": import, "phones": false })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    l.run_jobs().await;
    let (_, v) = l
        .get(
            &format!("/api/sales/apollo/fetches/{}", v["id"].as_str().unwrap()),
            &l.lead,
        )
        .await;
    assert_eq!(v["stop_reason"], "key_refused", "{v}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_sees_the_wait_on_their_lead(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    press(&l, json!({ "import_id": import, "phones": true })).await;
    l.run_jobs().await;
    // ap0 goes to rep A (people are handed out one by one; a company has no owner).
    sqlx::query("update app.sales_people set owner_id = $1 where apollo_person_id = 'ap0'")
        .bind(l.w.rep_a.as_uuid())
        .execute(&l.h.db.admin)
        .await
        .unwrap();
    let rep = l.h.session_for(l.w.rep_a).await;
    assert_eq!(number_line(&l, &rep, "ap0").await, "waiting");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_with_a_number_is_never_in_a_phones_call(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    press(&l, json!({ "import_id": import, "phones": true })).await;
    l.run_jobs().await;
    let asked = f.match_requests();
    let mut seen: Vec<String> = Vec::new();
    for (phones, ids) in &asked {
        for id in ids {
            let i: usize = id.trim_start_matches("ap").parse().unwrap();
            if *phones {
                assert!(
                    i.is_multiple_of(2),
                    "{id} has a number but went out asking for numbers"
                );
            }
            assert!(!seen.contains(id), "{id} was sent twice");
            seen.push(id.clone());
        }
    }
    assert_eq!(seen.len(), 18);
}

/// The fake, with some `bulk_match` calls left unanswered: call `n` (from 0) times out after
/// sending when `unanswered[n]` is true, and later calls are answered. The fake still logs
/// every call (`match_requests`).
struct Patchy {
    fake: FakeApollo,
    unanswered: Vec<bool>,
    calls: AtomicUsize,
}

#[async_trait::async_trait]
impl Apollo for Patchy {
    async fn lists(&self) -> Result<Vec<ApolloList>, ApolloError> {
        self.fake.lists().await
    }

    async fn contacts(&self, list_id: &str, page: u32) -> Result<ApolloPage, ApolloError> {
        self.fake.contacts(list_id, page).await
    }

    async fn bulk_match(
        &self,
        people: &[MatchDetail],
        webhook_url: Option<&str>,
    ) -> Result<Vec<Option<MatchedPerson>>, ApolloError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        let answer = self.fake.bulk_match(people, webhook_url).await;
        if self.unanswered.get(n).copied().unwrap_or(false) {
            return Err(ApolloError::Unanswered("timed out".into()));
        }
        answer
    }
}

/// [`imported`] with ten more leads of the import that want a number and an email (`Zed00` to
/// `Zed09`, Apollo ids `ap100` to `ap109`, after the rest by name), so a press with numbers
/// takes four batches: three that ask for numbers (Lead00..Lead18; Lead20, Lead22 and
/// Zed00..Zed07; Zed08 and Zed09), then the six odd leads under 13 for an email only. The
/// jobs' Apollo is [`Patchy`] over `fake`.
async fn imported_patchy(pool: PgPool, fake: &FakeApollo, unanswered: &[bool]) -> (Lane, Uuid) {
    let (mut l, import) = imported(pool, fake).await;
    for k in 0..10 {
        sqlx::query(
            "with p as ( \
               insert into app.sales_people (studio_id, name, status, lane, apollo_id, \
                 apollo_person_id, data_source, list_id) \
               select j.studio_id, $2, 'NNF', 'closed', $3, $4, 'Apollo', \
                 (select list_id from app.sales_people where apollo_person_id = 'ap1') \
               from app.sales_import_jobs j where j.id = $1 \
               returning id, studio_id) \
             insert into app.sales_people_imports (person_id, job_id, studio_id, created) \
             select id, $1, studio_id, true from p",
        )
        .bind(import)
        .bind(format!("Zed{k:02} Fetch"))
        .bind(format!("c{}", 100 + k))
        .bind(format!("ap{}", 100 + k))
        .execute(&l.h.db.admin)
        .await
        .unwrap();
    }
    l.h.state.sales = Arc::new(SalesDeps {
        apollo: ApolloDeps::with_client(Arc::new(Patchy {
            fake: fake.clone(),
            unanswered: unanswered.to_vec(),
            calls: AtomicUsize::new(0),
        })),
        ..SalesDeps::fake()
    });
    (l, import)
}

async fn fetch_state(l: &Lane, press: &Value) -> (Option<String>, Option<String>) {
    let (_, v) = l
        .get(
            &format!(
                "/api/sales/apollo/fetches/{}",
                press["id"].as_str().unwrap()
            ),
            &l.lead,
        )
        .await;
    (
        v["state"].as_str().map(str::to_string),
        v["stop_reason"].as_str().map(str::to_string),
    )
}

/// Apollo may have done it (a timeout after sending): never sent again, never paid twice. Round
/// 2 (5.10): two batches in a row with no answer stop the press, so it does not claim (and
/// lose) every batch while Apollo is down; the leads not yet sent are free again, and a new
/// press sends them (round 3, 9.5).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unanswered_call_is_never_sent_again(pool: PgPool) {
    let f = fake();
    let (l, import) = imported_patchy(pool, &f, &[true, true]).await;
    let (st, v) = press(&l, json!({ "import_id": import, "phones": true })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    l.run_jobs().await;
    l.run_jobs().await;
    let requests = f.match_requests();
    assert_eq!(
        requests.len(),
        api::sales_jobs::apollo::UNANSWERED_STOP,
        "{requests:?}"
    );
    assert!(
        requests.iter().all(|(phones, _)| *phones),
        "the first two batches ask for numbers: {requests:?}"
    );
    let asked: Vec<String> = requests.into_iter().flat_map(|(_, ids)| ids).collect();
    let mut unique = asked.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(asked.len(), unique.len(), "{asked:?}");
    assert_eq!(asked.len(), 20, "the third batch never went: {asked:?}");
    assert_eq!(
        fetch_state(&l, &v).await,
        (Some("stopped".into()), Some("failed".into()))
    );
    // The numbers of what went may still come: those leads wait, in both batches.
    for sent in [&asked[0], &asked[19]] {
        assert_eq!(number_line(&l, &l.lead, sent).await, "waiting", "{sent}");
    }
    // The leads not yet sent are free: they wait for nothing.
    for unsent in ["ap108", "ap109"] {
        assert!(!asked.iter().any(|a| a == unsent), "{asked:?}");
        assert_eq!(
            number_line(&l, &l.lead, unsent).await,
            Value::Null,
            "{unsent}"
        );
    }

    // Apollo answers again: a new press sends the leads the stop left, and asks no number of a
    // lead that waits for one.
    let (st, again) = press(&l, json!({ "import_id": import, "phones": true })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{again}");
    l.run_jobs().await;
    let second: Vec<(bool, Vec<String>)> = f.match_requests().into_iter().skip(2).collect();
    let phones_asked: Vec<&String> = second
        .iter()
        .filter(|(phones, _)| *phones)
        .flat_map(|(_, ids)| ids)
        .collect();
    assert_eq!(phones_asked, vec!["ap108", "ap109"], "{second:?}");
    let sent_again: Vec<&String> = second.iter().flat_map(|(_, ids)| ids).collect();
    for odd in ["ap1", "ap3", "ap5", "ap7", "ap9", "ap11"] {
        assert!(sent_again.iter().any(|s| *s == odd), "{odd}: {second:?}");
    }
    assert_eq!(fetch_state(&l, &again).await.0.as_deref(), Some("done"));
}

/// The stop needs the unanswered batches *in a row*: an answered batch between two unanswered
/// ones starts the count again, and the press goes on to the end (round 3, 9.5).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_answered_batch_between_two_unanswered_ones_keeps_the_press_going(pool: PgPool) {
    let f = fake();
    let (l, import) = imported_patchy(pool, &f, &[true, false, true]).await;
    let (st, v) = press(&l, json!({ "import_id": import, "phones": true })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    l.run_jobs().await;
    l.run_jobs().await;
    let requests = f.match_requests();
    assert_eq!(requests.len(), 4, "{requests:?}");
    let mut sent: Vec<String> = requests.into_iter().flat_map(|(_, ids)| ids).collect();
    sent.sort();
    sent.dedup();
    assert_eq!(sent.len(), 28, "{sent:?}");
    assert_eq!(fetch_state(&l, &v).await, (Some("done".into()), None));
}

/// Apollo matches `details[].id` as a *person* id: the press sends the person id an import kept,
/// never the contact's own id (review I-4).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_press_names_people_by_their_apollo_person_id(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    press(&l, json!({ "import_id": import, "phones": true })).await;
    l.run_jobs().await;
    let sent: Vec<String> = f
        .match_requests()
        .into_iter()
        .flat_map(|(_, ids)| ids)
        .collect();
    assert_eq!(sent.len(), 18, "{sent:?}");
    assert!(sent.iter().all(|id| id.starts_with("ap")), "{sent:?}");
    assert_eq!(
        email_of(&l, "ap0").await.as_deref(),
        Some("found0@fetchco.example")
    );
}

/// A lead imported before the person id was kept has only the contact id. Apollo is then told
/// its LinkedIn address alone, so it can only match that very person (never a namesake at the
/// same company); without one the lead is left out (review I-4).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_without_a_person_id_goes_by_linkedin_alone(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    sqlx::query(
        "update app.sales_people set apollo_person_id = null, \
           linkedin_url = case when apollo_id = 'c0' then 'https://www.linkedin.com/in/lead00' end \
         where apollo_id in ('c0', 'c2')",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let (_, p) = preview(&l, json!({ "import_id": import })).await;
    assert_eq!(
        (p["skipped"].as_i64(), p["taken"].as_i64()),
        (Some(2), Some(17)),
        "c2 (no person id, no LinkedIn) is left out: {p}"
    );
    press(&l, json!({ "import_id": import, "phones": true })).await;
    l.run_jobs().await;
    let details: Vec<MatchDetail> = f.match_details().into_iter().flat_map(|(_, d)| d).collect();
    assert_eq!(details.len(), 17);
    let by_linkedin: Vec<&MatchDetail> =
        details.iter().filter(|d| d.apollo_id.is_empty()).collect();
    assert_eq!(
        by_linkedin,
        vec![&MatchDetail {
            linkedin_url: Some("https://www.linkedin.com/in/lead00".into()),
            ..MatchDetail::default()
        }],
        "no id, no name, no company: only the LinkedIn address"
    );
    assert!(
        details
            .iter()
            .all(|d| d.apollo_id != "c0" && d.apollo_id != "c2")
    );
}

/// Importing the list again gives a lead from before 16 Dec its person id (found by its contact
/// id); a person id already kept is never replaced (review I-4).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn importing_the_list_again_fills_the_person_id(pool: PgPool) {
    let f = fake();
    let (l, _) = imported(pool, &f).await;
    sqlx::query(
        "update app.sales_people set apollo_person_id = case apollo_id \
           when 'c0' then null when 'c1' then 'kept-1' else apollo_person_id end",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let (st, p) = l.preview_apollo(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::OK, "{p}");
    let (st, s) = l
        .start(p["token"].as_str().unwrap(), "Fetch list", true)
        .await;
    assert_eq!(st, StatusCode::ACCEPTED, "{s}");
    l.run_jobs().await;
    let ids: Vec<(String, Option<String>)> = sqlx::query_as(
        "select apollo_id, apollo_person_id from app.sales_people \
         where apollo_id in ('c0', 'c1') order by apollo_id",
    )
    .fetch_all(&l.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        ids,
        vec![
            ("c0".into(), Some("ap0".into())),
            ("c1".into(), Some("kept-1".into()))
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_press_whose_job_died_lets_go_of_its_leads(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    let (_, v) = press(&l, json!({ "import_id": import, "phones": true })).await;
    // The job never ran, and an hour has passed.
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::hours(1) + chrono::Duration::minutes(1));
    let (_, v) = l
        .get(
            &format!("/api/sales/apollo/fetches/{}", v["id"].as_str().unwrap()),
            &l.lead,
        )
        .await;
    assert_eq!(
        (v["state"].as_str(), v["stop_reason"].as_str()),
        (Some("stopped"), Some("failed")),
        "{v}"
    );
    let (st, v) = press(&l, json!({ "import_id": import, "phones": true })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    assert_eq!(v["total"], 18);
}

/// Review of the lead page (minor 2): a press that reads as stopped (its job showed no sign of
/// life for an hour) has let go of its leads, so its job, only delayed, must not go on sending
/// them: another press may hold them now, and both would be charged. It stops as failed instead.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_late_job_never_continues_a_stale_press(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    let (_, v) = press(&l, json!({ "import_id": import, "phones": true })).await;
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::hours(1) + chrono::Duration::minutes(1));
    l.run_jobs().await;
    assert!(bulk_calls(&f).is_empty(), "{:?}", bulk_calls(&f));
    let stored: (String, Option<String>) = sqlx::query_as(
        "select state, stop_reason from app.sales_apollo_fetches where id = $1::uuid",
    )
    .bind(v["id"].as_str().unwrap())
    .fetch_one(&l.h.db.admin)
    .await
    .unwrap();
    assert_eq!(stored, ("stopped".into(), Some("failed".into())));
}

/// Review of the lead page (minor 3): only failed calls (a malformed or unknown token) count
/// against the webhook's bucket. Junk tokens posted faster than it refills get `429`; Apollo's
/// own callback, a live token, still gets through and its numbers are kept.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn junk_tokens_never_crowd_out_apollos_callback(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    press(&l, json!({ "import_id": import, "phones": true })).await;
    l.run_jobs().await;
    let hooks = f.take_webhooks();
    assert!(!hooks.is_empty());
    let junk = format!(
        "https://portal.example.com/api/sales/apollo/numbers/{}",
        "x".repeat(43)
    );
    let mut last = StatusCode::OK;
    for _ in 0..40 {
        last = deliver(&l, &junk, &json!({})).await;
    }
    assert_eq!(last, StatusCode::TOO_MANY_REQUESTS, "junk is slowed down");
    for (url, body) in &hooks {
        assert_eq!(deliver(&l, url, body).await, StatusCode::OK);
    }
    assert_eq!(
        phones_of(&l, "ap0").await,
        vec![("+919876220000".into(), true, true)]
    );
}

/// Add lead (17 Dec): a lead added by hand has no Apollo id, so Apollo is told its LinkedIn
/// address alone (never its name and company); one with no LinkedIn is left out. The cost of
/// one lead is known before it is added (`/api/sales/apollo/rates`), for the sales lead only.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_added_by_hand_is_found_by_its_linkedin(pool: PgPool) {
    let f = FakeApollo::new();
    let mut l = setup(pool).await;
    let mut config = (*l.h.state.config).clone();
    config.app_origin = "https://portal.example.com".into();
    l.h.state.config = Arc::new(config);
    let mut l = l.with_apollo(ApolloDeps::with_client(Arc::new(f.clone())));
    l.h.state.sales = Arc::new(SalesDeps {
        apollo: ApolloDeps::with_client(Arc::new(f.clone())),
        ..SalesDeps::fake()
    });

    let rep = l.h.session_for(l.w.rep_a).await;
    let (st, _) = l
        .call(Method::GET, "/api/sales/apollo/rates", &rep, None)
        .await;
    assert_eq!(st, StatusCode::NOT_FOUND, "a rep spends no credits");
    let (st, r) = l
        .call(Method::GET, "/api/sales/apollo/rates", &l.lead, None)
        .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    assert_eq!(
        r,
        json!({ "set_up": true, "rates": { "email": 1, "phone": 8 }, "phones_reachable": true })
    );

    let add = |body: Value| {
        let l = &l;
        async move {
            let (st, b) = l
                .call(Method::POST, "/api/sales/people", &l.lead, Some(body))
                .await;
            assert_eq!(st, StatusCode::CREATED, "{b}");
            Uuid::parse_str(b["id"].as_str().unwrap()).unwrap()
        }
    };
    let with = add(
        json!({ "name": "Priya Shah", "company_name": "Nordwind Studio",
        "linkedin_url": "https://www.linkedin.com/in/priya-shah-nordwind" }),
    )
    .await;
    let without = add(json!({ "name": "Kavya Rao", "company_name": "Nordwind Studio" })).await;

    let (st, p) = preview(&l, json!({ "person_ids": [with, without] })).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(
        (
            p["skipped"].as_i64(),
            p["taken"].as_i64(),
            p["need_email"].as_i64(),
            p["need_phone"].as_i64()
        ),
        (Some(1), Some(1), Some(1), Some(1)),
        "{p}"
    );
    let (st, v) = press(&l, json!({ "person_ids": [with, without], "phones": true })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    l.run_jobs().await;
    let details: Vec<MatchDetail> = f.match_details().into_iter().flat_map(|(_, d)| d).collect();
    assert_eq!(
        details,
        vec![MatchDetail {
            linkedin_url: Some("https://www.linkedin.com/in/priya-shah-nordwind".into()),
            ..MatchDetail::default()
        }],
        "only the LinkedIn address, and only the lead that has one"
    );
}

/// (status, lane, why) of a lead.
async fn status_of(l: &Lane, person: Uuid) -> (String, String, Option<String>) {
    sqlx::query_as("select status, lane, lost_reason from app.sales_people where id = $1")
        .bind(person)
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap()
}

/// ap0 open at FU (as a lead added by hand with a LinkedIn address would be), pressed for
/// numbers; returns the webhook address of its request.
async fn ap0_waiting(l: &Lane, f: &FakeApollo, import: Uuid) -> String {
    sqlx::query(
        "update app.sales_people set status = 'FU', lane = 'working' where apollo_person_id = 'ap0'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    press(l, json!({ "import_id": import, "phones": true })).await;
    l.run_jobs().await;
    f.take_webhooks()[0].0.clone()
}

fn office_lines() -> Value {
    json!({"people": [{"id": "person-ap0", "phone_numbers": [
        {"sanitized_number": "+918041234567", "type_cd": "work_direct"},
        {"sanitized_number": "+919876229999", "type_cd": "work_hq"}
    ]}]})
}

fn a_mobile() -> Value {
    json!({"people": [{"id": "person-ap0", "phone_numbers": [
        {"sanitized_number": "+919876220000", "type_cd": "mobile"}
    ]}]})
}

/// Office lines from Apollo (the owner, 23 Dec): a landline, or a number Apollo calls the
/// company's (work_hq), is kept but never main; a lead waiting for its numbers is not closed
/// while it waits. A mobile that comes later is its main number, and the lead stays open.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn office_lines_from_apollo_are_kept_hidden_and_the_lead_waits_open(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    let url = ap0_waiting(&l, &f, import).await;
    assert_eq!(deliver(&l, &url, &office_lines()).await, StatusCode::OK);
    let kinds: Vec<(String, bool, bool, Option<String>)> = sqlx::query_as(
        "select ph.e164, ph.is_main, ph.usable, ph.kind from app.sales_phones ph \
         join app.sales_people p on p.id = ph.person_id where p.apollo_person_id = 'ap0' \
         order by ph.created_at, ph.id",
    )
    .fetch_all(&l.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        kinds,
        vec![
            // The landline is not stored at all (29 Dec).
            (
                "+919876229999".into(),
                false,
                false,
                Some("corporate".into())
            )
        ]
    );
    let ap0 = pid(&l, "ap0").await;
    assert_eq!(
        status_of(&l, ap0).await,
        ("FU".into(), "working".into(), None),
        "not closed while it waits"
    );
    assert_eq!(number_line(&l, &l.lead, "ap0").await, "waiting");
    let (_, p) = l.get(&format!("/api/sales/people/{ap0}"), &l.lead).await;
    assert_eq!(p["phones"], json!([]), "{p}");
    assert_eq!(p["hidden_phones"], 1);
    // Apollo's mobile, in a later call: it is the main number, and the lead stays open.
    assert_eq!(deliver(&l, &url, &a_mobile()).await, StatusCode::OK);
    assert!(
        phones_of(&l, "ap0")
            .await
            .contains(&("+919876220000".into(), true, true))
    );
    assert_eq!(
        status_of(&l, ap0).await,
        ("FU".into(), "working".into(), None)
    );
}

/// The wait ends with only office lines: the lead closes as NNF then (the 15-minute job). A
/// mobile from a later press puts it back as it was, with its history entry.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_wait_ending_with_only_office_lines_closes_and_a_mobile_reopens(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    let url = ap0_waiting(&l, &f, import).await;
    assert_eq!(deliver(&l, &url, &office_lines()).await, StatusCode::OK);
    let ap0 = pid(&l, "ap0").await;
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::hours(24) + chrono::Duration::minutes(1));
    api::sales_jobs::ensure_periodic(
        &l.h.state,
        &api::sales_jobs::apollo::periodic(),
        l.h.clock.now(),
    )
    .await
    .unwrap();
    l.run_jobs().await;
    assert_eq!(
        status_of(&l, ap0).await,
        (
            "NNF".into(),
            "closed".into(),
            Some("No mobile number to call".into())
        )
    );
    assert_eq!(number_line(&l, &l.lead, "ap0").await, "none");

    // Pressed again: Apollo's mobile comes, and the lead is back at FU.
    let (st, b) = press(&l, json!({ "person_ids": [ap0], "phones": true })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{b}");
    l.run_jobs().await;
    let hooks = f.take_webhooks();
    assert_eq!(deliver(&l, &hooks[0].0, &a_mobile()).await, StatusCode::OK);
    assert_eq!(
        status_of(&l, ap0).await,
        ("FU".into(), "working".into(), None)
    );
    assert!(
        phones_of(&l, "ap0")
            .await
            .contains(&("+919876220000".into(), true, true))
    );
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_timeline where person_id = '{ap0}' \
             and kind = 'status' and summary = 'A mobile number was added: back in play' \
             and data ->> 'to' = 'FU'"
        ))
        .await,
        1
    );
}

/// Apollo sends only a landline, which is not stored (29 Dec): the lead waits out the day and
/// then closes as NNF, as before. A lead Apollo sent nothing for stays open.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_wait_ending_with_only_a_landline_closes_though_nothing_is_stored(pool: PgPool) {
    let f = fake();
    let (l, import) = imported(pool, &f).await;
    let url = ap0_waiting(&l, &f, import).await;
    let landline = json!({"people": [{"id": "person-ap0", "phone_numbers": [
        {"sanitized_number": "+918041234567", "type_cd": "work_direct"}
    ]}]});
    assert_eq!(deliver(&l, &url, &landline).await, StatusCode::OK);
    let ap0 = pid(&l, "ap0").await;
    let open = ("FU".into(), "working".into(), None);
    assert_eq!(status_of(&l, ap0).await, open, "not closed while it waits");
    assert_eq!(phones_of(&l, "ap0").await, vec![]);
    // ap4 has no number either, and Apollo sends none for it.
    let ap4 = pid(&l, "ap4").await;
    let before = status_of(&l, ap4).await;
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::hours(24) + chrono::Duration::minutes(1));
    api::sales_jobs::ensure_periodic(
        &l.h.state,
        &api::sales_jobs::apollo::periodic(),
        l.h.clock.now(),
    )
    .await
    .unwrap();
    l.run_jobs().await;
    assert_eq!(
        status_of(&l, ap0).await,
        (
            "NNF".into(),
            "closed".into(),
            Some("No mobile number to call".into())
        )
    );
    assert_eq!(status_of(&l, ap4).await, before);
}

/// Round 5, 5.4: when Apollo's only address for a bounced lead is the one that bounced, the
/// lead remembers it ("Apollo only has the address that bounced" on its history), and later
/// presses (and the cost line) leave it out until its email changes.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn apollo_having_only_the_bounced_address_is_not_asked_again(pool: PgPool) {
    let f = fake();
    let (l, _) = imported(pool, &f).await;
    sqlx::query(
        "update app.sales_people set email = 'Found19@fetchco.example', email_bounced = true \
         where apollo_person_id = 'ap19'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let ids = vec![pid(&l, "ap19").await];
    let (_, p) = preview(&l, json!({ "person_ids": ids })).await;
    assert_eq!(p["need_email"], 1, "{p}");
    let (st, v) = press(&l, json!({ "person_ids": ids, "phones": false })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    l.run_jobs().await;
    assert_eq!(bulk_calls(&f), vec!["bulk_match:1"]);
    assert_eq!(
        l.count(&format!(
            "select count(*) from app.sales_timeline where person_id = '{}' \
             and summary = 'Apollo only has the address that bounced'",
            ids[0]
        ))
        .await,
        1
    );
    // Not again: nothing to find, nothing to pay for.
    let (_, p) = preview(&l, json!({ "person_ids": ids })).await;
    assert_eq!(p["need_email"], 0, "{p}");
    let (st, e) = press(&l, json!({ "person_ids": ids, "phones": false })).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("nothing_to_find"))
    );
    assert_eq!(bulk_calls(&f).len(), 1);
    // Its email changes (and bounces too): Apollo may be asked again.
    sqlx::query(
        "update app.sales_people set email = 'other19@fetchco.example', email_bounced = true \
         where apollo_person_id = 'ap19'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let (_, p) = preview(&l, json!({ "person_ids": ids })).await;
    assert_eq!(p["need_email"], 1, "{p}");
    let (st, _) = press(&l, json!({ "person_ids": ids, "phones": false })).await;
    assert_eq!(st, StatusCode::ACCEPTED);
    l.run_jobs().await;
    assert_eq!(
        email_of(&l, "ap19").await.as_deref(),
        Some("found19@fetchco.example"),
        "a new address from Apollo replaces the second bounced one"
    );
}

/// Round 5, 5.5: a lead marked do-not-contact after the press is never sent to Apollo.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_marked_do_not_contact_after_the_press_is_not_sent(pool: PgPool) {
    let f = fake();
    let (l, _) = imported(pool, &f).await;
    let ids = vec![pid(&l, "ap0").await, pid(&l, "ap1").await];
    let (st, v) = press(&l, json!({ "person_ids": ids, "phones": true })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    assert_eq!(v["total"], 2, "{v}");
    sqlx::query("update app.sales_people set do_not_contact = true where apollo_person_id = 'ap1'")
        .execute(&l.h.db.admin)
        .await
        .unwrap();
    l.run_jobs().await;
    let named: Vec<String> = f
        .match_requests()
        .into_iter()
        .flat_map(|(_, ids)| ids)
        .collect();
    assert_eq!(named, vec!["ap0"], "ap1 never reaches Apollo");
    assert_eq!(email_of(&l, "ap1").await, None);
    assert_eq!(
        email_of(&l, "ap0").await.as_deref(),
        Some("found0@fetchco.example")
    );
}

/// Round 6, 5.7: a respelling of the address that bounced (the same email key) is refused like
/// the address itself, and remembered ("Apollo only has the address that bounced"); an address
/// another lead already has is refused and remembered too ("already on another lead"). Neither
/// is asked (or paid) for again while the lead's email stays as it was.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_refused_answer_is_remembered_whatever_the_reason(pool: PgPool) {
    let f = fake();
    let (l, _) = imported(pool, &f).await;
    // ap19 bounced as `found19+old@...`: Apollo's `found19@...` is the same mailbox.
    sqlx::query(
        "update app.sales_people set email = 'Found19+old@fetchco.example', email_bounced = true \
         where apollo_person_id = 'ap19'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    // ap3 has no email; ap14 already has the address Apollo has for ap3.
    sqlx::query(
        "update app.sales_people set email = 'found3@fetchco.example' \
         where apollo_person_id = 'ap14'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let ids = vec![pid(&l, "ap3").await, pid(&l, "ap19").await];
    let (_, p) = preview(&l, json!({ "person_ids": ids })).await;
    assert_eq!(p["need_email"], 2, "{p}");
    let (st, v) = press(&l, json!({ "person_ids": ids, "phones": false })).await;
    assert_eq!(st, StatusCode::ACCEPTED, "{v}");
    l.run_jobs().await;
    assert_eq!(bulk_calls(&f), vec!["bulk_match:2"]);
    assert_eq!(
        email_of(&l, "ap19").await.as_deref(),
        Some("Found19+old@fetchco.example"),
        "the respelling is not taken"
    );
    assert_eq!(
        email_of(&l, "ap3").await,
        None,
        "another lead's address is not taken"
    );
    let line = async |id: Uuid, summary: &str| -> i64 {
        l.count(&format!(
            "select count(*) from app.sales_timeline where person_id = '{id}' \
             and summary = '{}'",
            summary.replace('\'', "''")
        ))
        .await
    };
    assert_eq!(
        line(ids[1], "Apollo only has the address that bounced").await,
        1
    );
    assert_eq!(
        line(
            ids[0],
            "Apollo's email for this lead is already on another lead"
        )
        .await,
        1
    );
    // Not again: nothing to find, nothing to pay for.
    let (_, p) = preview(&l, json!({ "person_ids": ids })).await;
    assert_eq!(p["need_email"], 0, "{p}");
    let (st, e) = press(&l, json!({ "person_ids": ids, "phones": false })).await;
    assert_eq!(
        (st, e["error"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("nothing_to_find"))
    );
    assert_eq!(bulk_calls(&f).len(), 1);
    // ap3's email changes (and bounces): Apollo may be asked again for it.
    sqlx::query(
        "update app.sales_people set email = 'old3@fetchco.example', email_bounced = true \
         where apollo_person_id = 'ap3'",
    )
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let (_, p) = preview(&l, json!({ "person_ids": ids })).await;
    assert_eq!(p["need_email"], 1, "{p}");
}
