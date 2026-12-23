//! Add lead, refreshed (17 Dec 2026): everything the form takes saves with the lead, in one
//! transaction: the rep (the sales lead's and Admins' choice), the list, the source, the first
//! note, the next action with its time, the numbers, LinkedIn, location, and for a new company its
//! website, location and country. The duplicate and "already with the sales team" answers stay.

use axum::http::{Method, StatusCode};
use db::sales::testing as fx;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::people::{send, setup};
use crate::common::*;

async fn count(h: &Harness, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

/// (owner_id, list_id, data_source, linkedin_url, location, follow_up_on, follow_up_time,
/// follow_up_action, waiting_for)
type Saved = (
    Option<Uuid>,
    Option<Uuid>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
);

async fn saved(h: &Harness, id: &str) -> Saved {
    sqlx::query_as(
        "select owner_id, list_id, data_source, linkedin_url, location, follow_up_on::text, \
           follow_up_time::text, follow_up_action, waiting_for \
         from app.sales_people where id = $1::uuid",
    )
    .bind(id)
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

/// The lead's history: (kind, summary), oldest first.
async fn history(h: &Harness, id: &str) -> Vec<(String, String)> {
    sqlx::query_as(
        "select kind, summary from app.sales_timeline where person_id = $1::uuid order by at, id",
    )
    .bind(id)
    .fetch_all(&h.db.admin)
    .await
    .unwrap()
}

fn id_of(b: &Value) -> String {
    b["id"].as_str().expect("an id").to_string()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_sales_lead_adds_a_whole_lead_for_a_rep_in_one_go(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let body = json!({
        "name": "Priya Shah",
        "company_name": "Nordwind Studio",
        "company": { "website": "nordwind.de", "location": "Hamburg, Germany" },
        "job_title": "Head of Marketing",
        "phones": [{ "raw": "+49 151 2345 6789", "is_main": true }, { "raw": "98765 01234" }],
        "email": "priya@nordwind.example",
        "linkedin_url": "https://www.linkedin.com/in/priya-shah-nordwind",
        "location": "Hamburg, Germany",
        "owner_id": w.rep_a,
        "list_id": w.list_hot,
        "data_source": "Referral",
        "note": "Met at the Hamburg design fair. Wants a product film.",
        "next_action": { "on": "2027-01-04", "time": "10:30:00", "action": "email",
                         "waiting_for": "Brochure feedback" },
        "check_phones": true,
        "check_company": true,
    });
    let (st, b) = send(&h, w.lead, Method::POST, "/api/sales/people", Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let id = id_of(&b);
    assert_eq!(
        saved(&h, &id).await,
        (
            Some(w.rep_a.as_uuid()),
            Some(w.list_hot.0),
            Some("Referral".into()),
            Some("https://www.linkedin.com/in/priya-shah-nordwind".into()),
            Some("Hamburg, Germany".into()),
            Some("2027-01-04".into()),
            Some("10:30:00".into()),
            Some("email".into()),
            Some("Brochure feedback".into()),
        )
    );
    // Both numbers, the first the main one.
    assert_eq!(
        count(
            &h,
            &format!("select count(*) from app.sales_phones where person_id = '{id}'")
        )
        .await,
        2
    );
    // The new company has its facts; the country is read from its location.
    let company: (Option<String>, Option<String>, Option<String>) = sqlx::query_as(
        "select website, location, country::text from app.companies where name = 'Nordwind Studio'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        company,
        (
            Some("nordwind.de".into()),
            Some("Hamburg, Germany".into()),
            Some("DE".into())
        )
    );
    // The history: the next action, the first note, and who gave it to the rep.
    let kinds: Vec<String> = history(&h, &id).await.into_iter().map(|(k, _)| k).collect();
    for k in ["next_action", "note", "owner"] {
        assert!(kinds.iter().any(|x| x == k), "{k} in {kinds:?}");
    }
    assert!(
        history(&h, &id)
            .await
            .iter()
            .any(|(k, s)| k == "note" && s.starts_with("Met at the Hamburg design fair"))
    );
    // The rep sees it as theirs; the other rep does not see it at all.
    let (st, p) = send(
        &h,
        w.rep_a,
        Method::GET,
        &format!("/api/sales/people/{id}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["data_source"], "Referral");
    let (st, _) = send(
        &h,
        w.rep_b,
        Method::GET,
        &format!("/api/sales/people/{id}"),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_added_by_hand_says_so_and_the_sales_leads_own_goes_to_the_pool(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Anita Rao", "data_source": "  " })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let s = saved(&h, &id_of(&b)).await;
    assert_eq!(
        (s.0, s.1, s.2.as_deref()),
        (Some(w.rep_a.as_uuid()), None, Some("Added by hand"))
    );
    // The sales lead's own add with no rep chosen: the pool, as before.
    let (st, b) = send(
        &h,
        w.lead,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Pool Lead", "owner_id": null })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let s = saved(&h, &id_of(&b)).await;
    assert_eq!((s.0, s.2.as_deref()), (None, Some("Added by hand")));
    // A new lead starts at FU, never UNKNOWN (owner, 22 Dec).
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_people where name in ('Anita Rao', 'Pool Lead') \
             and status = 'FU' and follow_up_on is null"
        )
        .await,
        2
    );
    assert!(
        history(&h, &id_of(&b))
            .await
            .iter()
            .all(|(k, _)| k != "owner"),
        "no move for a lead left in the pool"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_cannot_give_a_lead_away_or_pick_its_list(pool: PgPool) {
    let (h, w) = setup(pool).await;
    for extra in [
        json!({ "owner_id": w.rep_b }),
        json!({ "list_id": w.list_hot }),
    ] {
        let mut body = json!({ "name": "Not Allowed", "phones": [{ "raw": "98765 01777" }] });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let (st, b) = send(&h, w.rep_a, Method::POST, "/api/sales/people", Some(body)).await;
        assert_eq!(st, StatusCode::NOT_FOUND, "{b}");
    }
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_people where name = 'Not Allowed'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_a_rep_receives_a_lead_and_a_refusal_saves_nothing(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let body = json!({
        "name": "Wrong Hands", "company_name": "Wrong Hands Ltd",
        "owner_id": w.admin, "note": "Should not be saved.",
    });
    let (st, b) = send(&h, w.lead, Method::POST, "/api/sales/people", Some(body)).await;
    assert_eq!(
        (st, b["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("not_a_rep"))
    );
    // A list that does not exist: 404, and no company left behind either.
    let body = json!({
        "name": "Wrong List", "company_name": "Wrong List Ltd", "list_id": Uuid::now_v7(),
    });
    let (st, _) = send(&h, w.lead, Method::POST, "/api/sales/people", Some(body)).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_people where name in ('Wrong Hands', 'Wrong List')"
        )
        .await,
        0
    );
    assert_eq!(
        count(
            &h,
            "select count(*) from app.companies where name in ('Wrong Hands Ltd', 'Wrong List Ltd')"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_near_company_name_is_asked_about_and_an_existing_company_keeps_its_facts(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let nord = fx::company(&mut c, w.studio, Some(w.rep_a), "Nord Home")
        .await
        .unwrap();
    fx::person(
        &mut c,
        nord,
        "Arjun Mehta",
        "UNKNOWN",
        Some("+919876500001"),
    )
    .await
    .unwrap();
    drop(c);
    // "Nord Home Pvt Ltd" is near "Nord Home": named, nothing saved.
    let body = json!({
        "name": "Kavya Rao", "company_name": "Nord Home Pvt Ltd", "check_company": true,
        "company": { "website": "nordhome.example" },
    });
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(body.clone()),
    )
    .await;
    assert_eq!(st, StatusCode::CONFLICT, "{b}");
    assert_eq!(
        (b["code"].as_str(), b["name"].as_str(), b["id"].as_str()),
        (
            Some("similar"),
            Some("Nord Home"),
            Some(nord.0.to_string().as_str())
        )
    );
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_people where name = 'Kavya Rao'"
        )
        .await,
        0
    );
    // "Keep as a new company": sent again without the check.
    let mut again = body.clone();
    again["check_company"] = json!(false);
    let (st, b) = send(&h, w.rep_a, Method::POST, "/api/sales/people", Some(again)).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let website: Option<String> =
        sqlx::query_scalar("select website from app.companies where name = 'Nord Home Pvt Ltd'")
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(website.as_deref(), Some("nordhome.example"));
    // The same name as a company that exists joins it, with no question and its facts kept.
    let body = json!({
        "name": "Meera Iyer", "company_name": "nord home", "check_company": true,
        "company": { "website": "other.example", "country": "DE" },
    });
    let (st, b) = send(&h, w.rep_a, Method::POST, "/api/sales/people", Some(body)).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let facts: (Option<String>, Option<String>) =
        sqlx::query_as("select website, country::text from app.companies where id = $1")
            .bind(nord.0)
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(facts, (None, Some("IN".into())));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_duplicate_answers_are_unchanged(pool: PgPool) {
    let (h, w) = setup(pool).await;
    let (st, mine) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(json!({ "name": "Anita Rao", "phones": [{ "raw": "98765 01234" }] })),
    )
    .await;
    assert_eq!(st, StatusCode::CREATED);
    // My own: named, even with everything else given.
    let body = json!({
        "name": "Anita R", "phones": [{ "raw": "+91 98765 01234" }], "note": "again",
        "data_source": "Event",
    });
    let (st, b) = send(
        &h,
        w.rep_a,
        Method::POST,
        "/api/sales/people",
        Some(body.clone()),
    )
    .await;
    assert_eq!(
        (st, b["code"].as_str(), b["id"].as_str()),
        (StatusCode::CONFLICT, Some("duplicate"), mine["id"].as_str())
    );
    // Another rep's: names nothing.
    let (st, b) = send(&h, w.rep_b, Method::POST, "/api/sales/people", Some(body)).await;
    assert_eq!(st, StatusCode::CONFLICT);
    assert_eq!(
        b,
        json!({ "error": "with_sales_team", "code": "with_sales_team" })
    );
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_timeline where kind = 'note' and summary = 'again'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bad_values_are_refused_by_field(pool: PgPool) {
    let (h, w) = setup(pool).await;
    for (extra, code) in [
        (
            json!({ "data_source": "x".repeat(501) }),
            "invalid_data_source",
        ),
        (json!({ "note": "x".repeat(4001) }), "invalid_note"),
        (
            json!({ "company_name": "New Co", "company": { "country": "Germany" } }),
            "invalid_country",
        ),
    ] {
        let mut body = json!({ "name": "Field Check" });
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let (st, b) = send(&h, w.lead, Method::POST, "/api/sales/people", Some(body)).await;
        assert_eq!(
            (st, b["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{b}"
        );
    }
}
