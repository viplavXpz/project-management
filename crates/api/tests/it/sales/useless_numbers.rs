//! Useless numbers (the owner, 23 Dec 2026; migration 0137): landlines, toll-free numbers and
//! company numbers are kept but hidden, never main or called; imports leave out rows with no
//! mobile; a lead left with none closes as NNF; the one-off tidy of the numbers stored before.

use std::sync::Arc;

use api::sales_deps::apollo::ApolloDeps;
use axum::http::{Method, StatusCode};
use db::sales::testing as fx;
use domain::clock::Clock;
use domain::sales::ids::SalesPersonId;
use providers::apollo::FakeApollo;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use super::imports::{Lane, apollo_contact, person_id, setup};

const HEAD: &str = "KDM Name,Contact No,Corporate Ph no,Email Id\n";

fn csv(rows: &[&str]) -> Vec<u8> {
    let mut s = HEAD.to_string();
    for r in rows {
        s.push_str(r);
        s.push('\n');
    }
    s.into_bytes()
}

/// (e164, is_main, usable, kind) of a person's numbers, oldest first.
async fn numbers(l: &Lane, person: Uuid) -> Vec<(String, bool, bool, Option<String>)> {
    sqlx::query_as(
        "select e164, is_main, usable, kind from app.sales_phones where person_id = $1 \
         order by created_at, id",
    )
    .bind(person)
    .fetch_all(&l.h.db.admin)
    .await
    .unwrap()
}

async fn status_of(l: &Lane, person: Uuid) -> (String, String, Option<String>) {
    sqlx::query_as("select status, lane, lost_reason from app.sales_people where id = $1")
        .bind(person)
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap()
}

async fn status_entries(l: &Lane, person: Uuid) -> i64 {
    sqlx::query_scalar(
        "select count(*) from app.sales_timeline where person_id = $1 and kind = 'status'",
    )
    .bind(person)
    .fetch_one(&l.h.db.admin)
    .await
    .unwrap()
}

fn text_has(lines: &[String], want: &str) -> bool {
    lines.iter().any(|l| l.contains(want))
}

/// A history entry of the lead with this summary.
async fn entries_saying(l: &Lane, person: Uuid, summary: &str) -> i64 {
    sqlx::query_scalar(
        "select count(*) from app.sales_timeline where person_id = $1 and summary = $2",
    )
    .bind(person)
    .bind(summary)
    .fetch_one(&l.h.db.admin)
    .await
    .unwrap()
}

/// rep_a's lead at `status` whose only number is a Bangalore landline, hidden.
async fn office_only_lead(l: &Lane, name: &str, status: &str) -> Uuid {
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let id = fx::person_alone(
        &mut c,
        l.w.studio,
        Some(l.w.rep_a),
        name,
        status,
        Some("+918041234567"),
    )
    .await
    .unwrap();
    sqlx::query(
        "update app.sales_phones set usable = false, kind = 'landline', is_main = false \
         where person_id = $1",
    )
    .bind(id.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    id.as_uuid()
}

fn mobile(e164: &str, main: bool) -> (String, bool, bool, Option<String>) {
    (e164.into(), main, true, Some("mobile".into()))
}

fn hidden(e164: &str, kind: &str) -> (String, bool, bool, Option<String>) {
    (e164.into(), false, false, Some(kind.into()))
}

/// An unassigned lead at `status` with an email and no number.
async fn lead_with_email(l: &Lane, name: &str, status: &str, email: &str) -> Uuid {
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let id = fx::person_alone(&mut c, l.w.studio, None, name, status, None)
        .await
        .unwrap();
    sqlx::query("update app.sales_people set email = $2::citext where id = $1")
        .bind(id.as_uuid())
        .bind(email)
        .execute(&mut *c)
        .await
        .unwrap();
    id.as_uuid()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_file_import_leaves_out_rows_with_no_mobile(pool: PgPool) {
    let l = setup(pool).await;
    let v = l
        .import(
            "useless.csv",
            csv(&[
                // A Bangalore landline: its STD code starts with 8, like a mobile.
                "Land Line,080 4123 4567,,land@un.example",
                "Toll Free,1800 123 4567,,toll@un.example",
                "Shared Cost,1860 123 4567,,shared@un.example",
                // A mobile, but in the company's column.
                "Corp Mobile,,98765 00301,corp@un.example",
                "Good Person,98765 00302,+91 20 4000 1234,good@un.example",
                // The US plan cannot tell a mobile from a landline: it may be called.
                "Us Person,+1 212 555 0100,,us@un.example",
            ]),
            "Useless",
            false,
        )
        .await;
    assert_eq!(
        (v["created"].as_i64(), v["skipped_no_number"].as_i64()),
        (Some(2), Some(4)),
        "{v}"
    );
    assert!(
        v["summary"].as_array().unwrap().iter().any(|x| x
            .as_str()
            .unwrap()
            .starts_with("Skipped, no mobile: 4 rows")),
        "{v}"
    );
    assert_eq!(
        l.count("select count(*) from app.sales_people where status = 'NNF'")
            .await,
        0,
        "never brought in as No number found"
    );
    // The three rows' numbers and Good Person's company landline are never stored.
    assert!(
        v["summary"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x == "4 landline or customer-care numbers left out."),
        "{v}"
    );
    let good = person_id(&l, "good@un.example").await;
    assert_eq!(numbers(&l, good).await, vec![mobile("+919876500302", true)]);
    // The lead page shows only the mobile, and says one more is hidden.
    let (st, p) = l.get(&format!("/api/sales/people/{good}"), &l.lead).await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["phones"].as_array().unwrap().len(), 1, "{p}");
    assert_eq!(p["phones"][0]["e164"], "+919876500302");
    assert_eq!(p["hidden_phones"], 0);
    let us = person_id(&l, "us@un.example").await;
    assert_eq!(numbers(&l, us).await, vec![mobile("+12125550100", true)]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_merge_keeps_office_lines_hidden_and_closes_a_lead_left_with_none(pool: PgPool) {
    let l = setup(pool).await;
    l.import(
        "one.csv",
        csv(&["Good Person,98765 00302,,good@un.example"]),
        "One",
        false,
    )
    .await;
    let good = person_id(&l, "good@un.example").await;
    let open = lead_with_email(&l, "Nisha Open", "FU", "nisha@un.example").await;
    let v = l
        .import(
            "two.csv",
            csv(&[
                "Good Person,080 4123 4567,98765 00303,good@un.example",
                "Nisha Open,,98765 00309,nisha@un.example",
            ]),
            "Two",
            false,
        )
        .await;
    assert_eq!(
        (v["created"].as_i64(), v["merged"].as_i64()),
        (Some(0), Some(2)),
        "{v}"
    );
    // The mobile stays main; the company's mobile is kept, hidden; the landline is not stored.
    assert_eq!(
        numbers(&l, good).await,
        vec![
            mobile("+919876500302", true),
            hidden("+919876500303", "corporate")
        ]
    );
    assert_eq!(status_of(&l, good).await.1, "working");
    // A lead the file gave only the company's number is closed as NNF, with its history entry.
    assert_eq!(
        numbers(&l, open).await,
        vec![hidden("+919876500309", "corporate")]
    );
    assert_eq!(
        status_of(&l, open).await,
        (
            "NNF".into(),
            "closed".into(),
            Some("No mobile number to call".into())
        )
    );
    assert_eq!(status_entries(&l, open).await, 1);

    // The hidden number still says who the lead is: a row with it alone is a repeat.
    let people = l.count("select count(*) from app.sales_people").await;
    let v = l
        .import(
            "three.csv",
            csv(&["Good Person,98765 00303,,"]),
            "Three",
            false,
        )
        .await;
    assert_eq!(
        (v["created"].as_i64(), v["merged"].as_i64()),
        (Some(0), Some(1)),
        "{v}"
    );
    assert_eq!(
        l.count("select count(*) from app.sales_people").await,
        people
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_apollo_list_leaves_out_company_numbers(pool: PgPool) {
    // Apollo's work_hq number is the company's, even a mobile; so is the organisation's phone.
    let mut hq = apollo_contact(1, "hq@apolloco.example", None);
    hq["organization"]["phone"] = Value::Null;
    hq["phone_numbers"] = json!([{ "type": "work_hq", "sanitized_number": "+919876500401" }]);
    let switchboard = apollo_contact(2, "board@apolloco.example", None);
    let good = apollo_contact(3, "good@apolloco.example", Some("+91 98765 00403".into()));
    let fake = FakeApollo::new().with_list("l1", "Useless", vec![hq, switchboard, good]);
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake)));
    let (st, p) = l.preview_apollo(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(
        (
            p["counts"]["new"].as_i64(),
            p["counts"]["no_number"].as_i64()
        ),
        (Some(1), Some(2)),
        "{p}"
    );
    let v = l.import_staged(&p, "Useless").await;
    assert_eq!(
        (v["created"].as_i64(), v["skipped_no_number"].as_i64()),
        (Some(1), Some(2)),
        "{v}"
    );
    let id = person_id(&l, "good@apolloco.example").await;
    assert_eq!(numbers(&l, id).await, vec![mobile("+919876500403", true)]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reps_cannot_add_an_office_line_and_removing_the_last_mobile_closes_the_lead(pool: PgPool) {
    let l = setup(pool).await;
    let rep = l.h.session_for(l.w.rep_a).await;
    // Add lead: a landline or toll-free number is refused, even with "Add anyway".
    for raw in ["080 4123 4567", "1800 123 4567"] {
        let (st, e) = l
            .call(
                Method::POST,
                "/api/sales/people",
                &rep,
                Some(json!({ "name": "Hand Added", "phones": [{ "raw": raw }], "check_phones": false })),
            )
            .await;
        assert_eq!(
            (st, e["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some("unreachable_number")),
            "{raw}: {e}"
        );
    }
    let (st, b) = l
        .call(
            Method::POST,
            "/api/sales/people",
            &rep,
            Some(json!({ "name": "Hand Added", "phones": [{ "raw": "98765 00501" }] })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let id = Uuid::parse_str(b["id"].as_str().unwrap()).unwrap();
    let phones = format!("/api/sales/people/{id}/phones");
    // Adding one, or correcting a number into one, is refused too.
    let (st, e) = l
        .call(
            Method::POST,
            &phones,
            &rep,
            Some(json!({ "raw": "+91 20 2553 1234", "is_main": true })),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("unreachable_number")),
        "{e}"
    );
    let (_, p) = l.get(&format!("/api/sales/people/{id}"), &rep).await;
    let phone_id = p["phones"][0]["id"].as_str().unwrap().to_string();
    let (st, e) = l
        .call(
            Method::PATCH,
            &format!("{phones}/{phone_id}"),
            &rep,
            Some(json!({ "raw": "1860 123 4567" })),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("unreachable_number")),
        "{e}"
    );
    // Another country's landline is refused as before; a service code too.
    for (raw, code) in [
        ("+44 20 7946 0958", "not_a_mobile"),
        ("139", "unreachable_number"),
    ] {
        let (st, e) = l
            .call(Method::POST, &phones, &rep, Some(json!({ "raw": raw })))
            .await;
        assert_eq!(
            (st, e["code"].as_str()),
            (StatusCode::UNPROCESSABLE_ENTITY, Some(code)),
            "{raw}: {e}"
        );
    }
    // A hidden number (an import's) cannot be made main, and is not on the lead page.
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let land = fx::phone_for(
        &mut c,
        l.w.studio,
        SalesPersonId(id),
        "+918041234567",
        false,
    )
    .await
    .unwrap();
    sqlx::query("update app.sales_phones set usable = false, kind = 'landline' where id = $1")
        .bind(land)
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let (st, e) = l
        .call(
            Method::PATCH,
            &format!("{phones}/{land}"),
            &rep,
            Some(json!({ "is_main": true })),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::UNPROCESSABLE_ENTITY, Some("not_a_mobile")),
        "{e}"
    );
    let (_, p) = l.get(&format!("/api/sales/people/{id}"), &rep).await;
    assert_eq!(p["phones"].as_array().unwrap().len(), 1, "{p}");
    assert_eq!(p["hidden_phones"], 1);
    assert_eq!(status_of(&l, id).await.0, "FU");
    // Removing the last mobile leaves only the landline: the lead closes as NNF.
    let (st, _) = l
        .call(Method::DELETE, &format!("{phones}/{phone_id}"), &rep, None)
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    assert_eq!(
        status_of(&l, id).await,
        (
            "NNF".into(),
            "closed".into(),
            Some("No mobile number to call".into())
        )
    );
    assert_eq!(status_entries(&l, id).await, 1);
    assert_eq!(
        numbers(&l, id).await,
        vec![hidden("+918041234567", "landline")],
        "the landline is never made main"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_hand_out_skips_a_lead_whose_main_is_an_office_line(pool: PgPool) {
    let l = setup(pool).await;
    super::topup::set_day(&l.h, &l.w, l.w.rep_a, json!({ "target": 3 })).await;
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let office = fx::person_alone(
        &mut c,
        l.w.studio,
        None,
        "Office Main",
        "FU",
        Some("+918041234567"),
    )
    .await
    .unwrap();
    // As the tidy leaves a main number it has not reached yet: stored before, now hidden.
    sqlx::query(
        "update app.sales_phones set usable = false, kind = 'landline' where person_id = $1",
    )
    .bind(office.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    let good = fx::person_alone(
        &mut c,
        l.w.studio,
        None,
        "Mobile Main",
        "FU",
        Some("+919876500701"),
    )
    .await
    .unwrap();
    drop(c);
    let studio = l.w.studio;
    let now = super::retry::ist((2026, 12, 8), 9, 0);
    let pool_before = db::sales::with_system(&l.h.db.app, studio, async |c| {
        db::sales::lead::board::fresh_pool(c, studio).await
    })
    .await
    .unwrap();
    assert_eq!(pool_before, 1, "only the mobile counts as a fresh lead");
    db::sales::with_system(&l.h.db.app, studio, async |c| {
        db::sales::day::topup::top_up(c, studio, &[l.w.rep_a], now, false).await
    })
    .await
    .unwrap();
    let owner = |id: SalesPersonId| {
        let l = &l;
        async move {
            sqlx::query_scalar::<_, Option<Uuid>>(
                "select owner_id from app.sales_people where id = $1",
            )
            .bind(id.as_uuid())
            .fetch_one(&l.h.db.admin)
            .await
            .unwrap()
        }
    };
    assert_eq!(owner(good).await, Some(l.w.rep_a.as_uuid()));
    assert_eq!(owner(office).await, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_office_line_still_finds_its_lead(pool: PgPool) {
    let l = setup(pool).await;
    l.import(
        "one.csv",
        csv(&["Good Person,98765 00302,+91 20 4000 1234,good@un.example"]),
        "One",
        false,
    )
    .await;
    let good = person_id(&l, "good@un.example").await;
    let studio = l.w.studio;
    let now = l.h.clock.now();
    // The company's number rings us: it is Good Person's lead, not a new unknown caller.
    let found = db::sales::with_system(&l.h.db.app, studio, async |c| {
        db::sales::calling::inbound::unknown_caller(
            c,
            studio,
            "+912040001234",
            Some("IN"),
            Some("Asia/Kolkata"),
            now,
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(found.as_uuid(), good);
    // A new landline that rings us is kept, never main: nobody can call it back.
    let caller = db::sales::with_system(&l.h.db.app, studio, async |c| {
        db::sales::calling::inbound::unknown_caller(
            c,
            studio,
            "+918041234567",
            Some("IN"),
            Some("Asia/Kolkata"),
            now,
        )
        .await
    })
    .await
    .unwrap();
    assert_ne!(caller.as_uuid(), good);
    assert_eq!(
        numbers(&l, caller.as_uuid()).await,
        vec![hidden("+918041234567", "landline")]
    );
    // It rings again: the same lead, not another.
    let again = db::sales::with_system(&l.h.db.app, studio, async |c| {
        db::sales::calling::inbound::unknown_caller(
            c,
            studio,
            "+918041234567",
            Some("IN"),
            Some("Asia/Kolkata"),
            now,
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(again, caller);
}

/// The one-off tidy of the numbers stored before 0137 (`phones-tidy`): a dry run counts and
/// writes nothing; the real run classifies, moves main numbers, closes the open leads left with
/// only office lines; a second run changes nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_tidy_counts_on_a_dry_run_then_tidies_once(pool: PgPool) {
    let l = setup(pool).await;
    // G: an import's lead with its company's mobile; then every number as the release before
    // stored it (usable, never classified).
    l.import(
        "g.csv",
        csv(&["Gee Person,98765 00603,98765 00604,gee@un.example"]),
        "Old",
        false,
    )
    .await;
    let g = person_id(&l, "gee@un.example").await;
    sqlx::query("update app.sales_phones set usable = true, kind = null")
        .execute(&l.h.db.admin)
        .await
        .unwrap();
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let studio = l.w.studio;
    let mut ids = Vec::new();
    for (name, status, phone) in [
        // A: a Bangalore landline main, and a mobile beside it.
        ("A Lead", "FU", "+918041234567"),
        // B: only a Pune landline.
        ("B Lead", "NR", "+912025531234"),
        // C: closed already, only toll-free.
        ("C Lead", "NI", "+9118001234567"),
        // E: a meeting, only a landline: left for a person to see.
        ("E Lead", "MS", "+912025539999"),
        // F: a landline and a number that is no number (a rep may correct it).
        ("F Lead", "FU", "+912025538888"),
    ] {
        ids.push(
            fx::person_alone(&mut c, studio, None, name, status, Some(phone))
                .await
                .unwrap(),
        );
    }
    let (a, b, cl, e, f) = (ids[0], ids[1], ids[2], ids[3], ids[4]);
    fx::phone_for(&mut c, studio, a, "+919876500601", false)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.sales_phones (studio_id, person_id, e164, is_main, raw, valid) \
         values ($1, $2, '12345', false, '12345', false)",
    )
    .bind(studio.as_uuid())
    .bind(f.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    // D: its only number is its company's own (companies.phone), a mobile.
    let co = fx::company(&mut c, studio, None, "Dee Co").await.unwrap();
    sqlx::query("update app.companies set phone = '+91 98765 00602' where id = $1")
        .bind(co.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    let d = fx::person(&mut c, co, "D Lead", "FU", Some("+919876500602"))
        .await
        .unwrap();
    drop(c);

    let lr = &l;
    let snapshot = || async move {
        let l = lr;
        let phones: Vec<(Uuid, bool, bool, Option<String>)> =
            sqlx::query_as("select id, is_main, usable, kind from app.sales_phones order by id")
                .fetch_all(&l.h.db.admin)
                .await
                .unwrap();
        let people: Vec<(Uuid, String)> =
            sqlx::query_as("select id, status from app.sales_people order by id")
                .fetch_all(&l.h.db.admin)
                .await
                .unwrap();
        (phones, people)
    };
    let tidy = |dry_run: bool| async move {
        let now = lr.h.clock.now();
        db::sales::with_system(&lr.h.db.app, studio, async |c| {
            db::sales::crm::numbers::tidy(c, studio, dry_run, now).await
        })
        .await
        .unwrap()
    };

    let before = snapshot().await;
    let dry = tidy(true).await;
    assert_eq!(snapshot().await, before, "a dry run writes nothing");
    assert_eq!(dry.numbers, 10);
    assert_eq!(dry.newly_classified, 10);
    // G's company mobile and D's (company number), A's, B's, C's, E's and F's landlines.
    assert_eq!(dry.made_unusable, 7, "{dry:?}");
    assert_eq!(dry.corporate_found, 2, "{dry:?}");
    // D's: only because it equals its company's phone, and a mobile: counted apart.
    assert_eq!(
        (dry.company_phone_hidden, dry.company_phone_mobiles),
        (1, 1),
        "{dry:?}"
    );
    assert!(text_has(
        &dry.lines(),
        "numbers hidden because they equal the company's phone: 1"
    ));
    assert_eq!(dry.closed(), 2, "{dry:?}");
    assert_eq!(dry.closed_by_status.get("NR"), Some(&1));
    assert_eq!(dry.closed_by_status.get("FU"), Some(&1));
    assert_eq!((dry.left_closed, dry.left_meeting), (1, 1));
    // A's main moves to the mobile; B, C, D and E lose theirs; F's goes to the unreadable one.
    assert_eq!((dry.mains_removed, dry.mains_set), (6, 2), "{dry:?}");
    let text = dry.lines().join("\n");
    assert!(!text.contains("+91") && !text.contains("Lead"), "{text}");

    let done = tidy(false).await;
    assert_eq!(done, dry, "the real run does what the dry run said");
    let ph = |id: SalesPersonId| numbers(&l, id.as_uuid());
    assert_eq!(
        ph(a).await,
        vec![
            hidden("+918041234567", "landline"),
            mobile("+919876500601", true)
        ]
    );
    assert_eq!(
        numbers(&l, g).await,
        vec![
            mobile("+919876500603", true),
            hidden("+919876500604", "corporate")
        ]
    );
    assert_eq!(
        status_of(&l, b.as_uuid()).await,
        (
            "NNF".into(),
            "closed".into(),
            Some("No mobile number to call".into())
        )
    );
    assert_eq!(status_entries(&l, b.as_uuid()).await, 1);
    assert_eq!(status_of(&l, d.as_uuid()).await.0, "NNF");
    assert_eq!(ph(d).await, vec![hidden("+919876500602", "corporate")]);
    assert_eq!(
        status_of(&l, cl.as_uuid()).await.0,
        "NI",
        "a closed lead keeps its status"
    );
    assert_eq!(status_of(&l, e.as_uuid()).await.0, "MS");
    assert_eq!(status_of(&l, f.as_uuid()).await.0, "FU");
    assert_eq!(
        status_of(&l, a.as_uuid()).await.0,
        "FU",
        "a lead with a mobile stays open"
    );

    // Once is enough: a second run changes nothing.
    let after = snapshot().await;
    let again = tidy(false).await;
    assert_eq!(snapshot().await, after);
    assert_eq!(
        (
            again.newly_classified,
            again.made_unusable,
            again.mains_removed,
            again.mains_set,
            again.closed()
        ),
        (0, 0, 0, 0, 0),
        "{again:?}"
    );
}

/// The rule's close is undone by a mobile (review, 23 Dec): removing the last mobile closes the
/// lead at once; adding one puts it back at the status it had, with its history entry. NNF set
/// by a person stays, whatever mobile is added.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn adding_a_mobile_puts_back_a_lead_the_rule_closed(pool: PgPool) {
    let l = setup(pool).await;
    let rep = l.h.session_for(l.w.rep_a).await;
    let (st, b) = l
        .call(
            Method::POST,
            "/api/sales/people",
            &rep,
            Some(json!({ "name": "Back Again", "phones": [{ "raw": "98765 00511" }] })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    let id = Uuid::parse_str(b["id"].as_str().unwrap()).unwrap();
    let phones = format!("/api/sales/people/{id}/phones");
    let (_, p) = l.get(&format!("/api/sales/people/{id}"), &rep).await;
    let only = p["phones"][0]["id"].as_str().unwrap().to_string();
    let (st, _) = l
        .call(Method::DELETE, &format!("{phones}/{only}"), &rep, None)
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    assert_eq!(status_of(&l, id).await.0, "NNF", "closed at once");
    let (st, row) = l
        .call(
            Method::POST,
            &phones,
            &rep,
            Some(json!({ "raw": "98765 00512" })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    assert_eq!(row["is_main"], true, "{row}");
    assert_eq!(
        status_of(&l, id).await,
        ("FU".into(), "working".into(), None)
    );
    assert_eq!(
        entries_saying(&l, id, "A mobile number was added: back in play").await,
        1
    );
    // Its last mobile removed again, then corrected back in: the same.
    let mobile_id = row["id"].as_str().unwrap().to_string();
    let (st, _) = l
        .call(Method::DELETE, &format!("{phones}/{mobile_id}"), &rep, None)
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT);
    assert_eq!(status_of(&l, id).await.0, "NNF");
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let bad: Uuid = sqlx::query_scalar(
        "insert into app.sales_phones (studio_id, person_id, e164, is_main, raw, valid, usable) \
         values ($1, $2, '12345', false, '12345', false, false) returning id",
    )
    .bind(l.w.studio.as_uuid())
    .bind(id)
    .fetch_one(&mut *c)
    .await
    .unwrap();
    drop(c);
    let (st, row) = l
        .call(
            Method::PATCH,
            &format!("{phones}/{bad}"),
            &rep,
            Some(json!({ "raw": "98765 00513" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{row}");
    assert_eq!(status_of(&l, id).await.0, "FU");

    // NNF set by a person (or an import), even with the same why: never put back.
    let by_hand = lead_with_email(&l, "Closed By Hand", "FU", "hand@un.example").await;
    sqlx::query(
        "update app.sales_people set status = 'NNF', lane = 'closed', \
           lost_reason = 'No mobile number to call', owner_id = $2 where id = $1",
    )
    .bind(by_hand)
    .bind(l.w.rep_a.as_uuid())
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    let (st, row) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{by_hand}/phones"),
            &rep,
            Some(json!({ "raw": "98765 00514" })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    assert_eq!(status_of(&l, by_hand).await.0, "NNF");
}

/// A rep saving an outcome on a lead whose only numbers are office lines is not stopped (they
/// reach it through the office: the call is put on the office line, from the call card or a
/// status set by hand alike). Only an untouched lead (New, Fresh, No response) then closes as
/// NNF, and the answer says so; a lead the rep moved on stays open, followed up by email (the
/// owner, 23 Dec). A meeting stays.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_outcome_on_an_office_only_lead_closes_it_only_while_untouched(pool: PgPool) {
    let l = setup(pool).await;
    let rep = l.h.session_for(l.w.rep_a).await;
    // No answer from the call card: Fresh to No response, still untouched, so it closes.
    let missed = office_only_lead(&l, "Missed Call", "FU").await;
    let (st, b) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{missed}/wrap-up"),
            &rep,
            Some(json!({ "source": "phone", "connected": false })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["closed_no_mobile"], true, "{b}");
    assert_eq!(
        status_of(&l, missed).await,
        (
            "NNF".into(),
            "closed".into(),
            Some("No mobile number to call".into())
        )
    );
    // A call back from the call card: moved on, so it stays open.
    let wrapped = office_only_lead(&l, "Wrapped Up", "FU").await;
    let (st, b) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{wrapped}/wrap-up"),
            &rep,
            Some(json!({
                "source": "phone",
                "connected": true,
                "status": { "code": "CB", "follow_up_on": "2027-01-05" }
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["closed_no_mobile"], false, "{b}");
    assert_eq!(
        status_of(&l, wrapped).await,
        ("CB".into(), "working".into(), None)
    );
    // A status set by hand: the call goes on the office line, as from the call card.
    let by_hand = office_only_lead(&l, "Set By Hand", "FU").await;
    let (st, b) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{by_hand}/status"),
            &rep,
            Some(json!({ "code": "CB", "follow_up_on": "2027-01-05" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["closed_no_mobile"], false, "{b}");
    assert_eq!(status_of(&l, by_hand).await.0, "CB");
    let called: Vec<String> =
        sqlx::query_scalar("select number_e164 from app.sales_calls where person_id = $1")
            .bind(by_hand)
            .fetch_all(&l.h.db.admin)
            .await
            .unwrap();
    assert_eq!(called, vec!["+918041234567".to_string()]);
    // No response set by hand on a fresh lead: untouched, so it closes, and the answer says so.
    let no_answer = office_only_lead(&l, "Never Picks Up", "FU").await;
    let (st, b) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{no_answer}/status"),
            &rep,
            Some(json!({ "code": "NR" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["closed_no_mobile"], true, "{b}");
    assert_eq!(status_of(&l, no_answer).await.0, "NNF");
    // A meeting is never closed by its numbers.
    let meeting = office_only_lead(&l, "In A Meeting", "FU").await;
    let (st, b) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{meeting}/status"),
            &rep,
            Some(json!({ "code": "MS", "meeting_at": "2027-01-05T06:30:00Z",
                         "email": "meeting@un.example" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(status_of(&l, meeting).await.1, "meeting");
}

/// Mail brochure with the client's email on a lead with only office lines (review round 2): the
/// lead stays open at MB with its follow-up, and the email is saved.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_brochure_with_an_email_on_an_office_only_lead_stays_open(pool: PgPool) {
    let l = setup(pool).await;
    let rep = l.h.session_for(l.w.rep_a).await;
    let id = office_only_lead(&l, "Brochure Please", "FU").await;
    let (st, b) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{id}/wrap-up"),
            &rep,
            Some(json!({
                "source": "phone",
                "connected": true,
                "status": { "code": "MB", "follow_up_on": "2027-01-05",
                            "email": "brochure@un.example" }
            })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["closed_no_mobile"], false, "{b}");
    let (status, lane, follow_up, email): (
        String,
        String,
        Option<chrono::NaiveDate>,
        Option<String>,
    ) = sqlx::query_as(
        "select status, lane, follow_up_on, email::text from app.sales_people where id = $1",
    )
    .bind(id)
    .fetch_one(&l.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (status.as_str(), lane.as_str(), email.as_deref()),
        ("MB", "working", Some("brochure@un.example"))
    );
    assert_eq!(follow_up, "2027-01-05".parse().ok());
}

/// The rule's close, by id (the history entry marked `rule`).
async fn rule_close(l: &Lane, person: Uuid) -> Uuid {
    sqlx::query_scalar(
        "select id from app.sales_timeline where person_id = $1 and data ? 'rule' \
         order by at desc, id desc limit 1",
    )
    .bind(person)
    .fetch_one(&l.h.db.admin)
    .await
    .unwrap()
}

/// The rule's close is the tool's, not the rep's (review round 2): it is never offered for undo,
/// and deleting or changing it is refused with words that say how the lead comes back.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn undoing_the_rules_close_is_refused(pool: PgPool) {
    let l = setup(pool).await;
    let rep = l.h.session_for(l.w.rep_a).await;
    let id = office_only_lead(&l, "Closed By Rule", "FU").await;
    let (st, b) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{id}/status"),
            &rep,
            Some(json!({ "code": "NR" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(status_of(&l, id).await.0, "NNF");
    let close = rule_close(&l, id).await;
    let (st, page) = l
        .get(&format!("/api/sales/people/{id}/timeline"), &rep)
        .await;
    assert_eq!(st, StatusCode::OK, "{page}");
    assert!(
        page["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|i| i["can_undo"] == false),
        "{page}"
    );
    let (st, e) = l
        .call(
            Method::DELETE,
            &format!("/api/sales/timeline/{close}"),
            &rep,
            None,
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::CONFLICT, Some("closed_by_rule")),
        "{e}"
    );
    assert!(
        e["message"].as_str().unwrap().contains("no mobile number"),
        "{e}"
    );
    let (st, e) = l
        .call(
            Method::PATCH,
            &format!("/api/sales/timeline/{close}"),
            &rep,
            Some(json!({ "status": { "code": "CB", "follow_up_on": "2027-01-05" } })),
        )
        .await;
    assert_eq!(
        (st, e["code"].as_str()),
        (StatusCode::CONFLICT, Some("closed_by_rule")),
        "{e}"
    );
    assert_eq!(status_of(&l, id).await.0, "NNF", "still closed");
}

/// Changing or deleting an outcome is a status change like any other (review round 2): a lead
/// put back at an untouched status with only office lines closes as NNF again.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn changing_or_deleting_an_outcome_on_an_office_only_lead_settles_it(pool: PgPool) {
    let l = setup(pool).await;
    let rep = l.h.session_for(l.w.rep_a).await;
    let call_back = async |name: &str| -> (Uuid, Uuid) {
        let id = office_only_lead(&l, name, "UNKNOWN").await;
        let (st, b) = l
            .call(
                Method::POST,
                &format!("/api/sales/people/{id}/wrap-up"),
                &rep,
                Some(json!({
                    "source": "phone",
                    "connected": true,
                    "status": { "code": "CB", "follow_up_on": "2027-01-05" }
                })),
            )
            .await;
        assert_eq!(st, StatusCode::OK, "{b}");
        assert_eq!(status_of(&l, id).await.0, "CB", "moved on: open");
        let entry: Uuid = sqlx::query_scalar(
            "select id from app.sales_timeline where person_id = $1 and kind = 'call'",
        )
        .bind(id)
        .fetch_one(&l.h.db.admin)
        .await
        .unwrap();
        (id, entry)
    };
    // The outcome changed to Fresh: untouched again, so it closes.
    let (changed, entry) = call_back("Changed To Fresh").await;
    let (st, e) = l
        .call(
            Method::PATCH,
            &format!("/api/sales/timeline/{entry}"),
            &rep,
            Some(json!({ "status": { "code": "FU" } })),
        )
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{e}");
    assert_eq!(
        status_of(&l, changed).await,
        (
            "NNF".into(),
            "closed".into(),
            Some("No mobile number to call".into())
        )
    );
    // The outcome deleted: back at New, so it closes.
    let (deleted, entry) = call_back("Deleted Outcome").await;
    let (st, e) = l
        .call(
            Method::DELETE,
            &format!("/api/sales/timeline/{entry}"),
            &rep,
            None,
        )
        .await;
    assert_eq!(st, StatusCode::NO_CONTENT, "{e}");
    assert_eq!(status_of(&l, deleted).await.0, "NNF");
}

/// A change of many at once goes through the rule too (review round 2): No response on a lead
/// with only office lines closes it; Call back on another leaves it open.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bulk_change_to_no_response_closes_an_office_only_lead(pool: PgPool) {
    let l = setup(pool).await;
    let rep = l.h.session_for(l.w.rep_a).await;
    let id = office_only_lead(&l, "Bulk Changed", "CB").await;
    let (st, b) = l
        .call(
            Method::POST,
            "/api/sales/people/bulk",
            &rep,
            Some(json!({ "ids": [id], "change": { "kind": "status", "code": "NR" } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["changed"], 1, "{b}");
    assert_eq!(
        status_of(&l, id).await,
        (
            "NNF".into(),
            "closed".into(),
            Some("No mobile number to call".into())
        )
    );
    let open = office_only_lead(&l, "Bulk Call Back", "FU").await;
    let (st, b) = l
        .call(
            Method::POST,
            "/api/sales/people/bulk",
            &rep,
            Some(json!({ "ids": [open],
                         "change": { "kind": "status", "code": "CB", "follow_up_on": "2027-01-05" } })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(status_of(&l, open).await.0, "CB");
}

/// A call logged on a lead the rule closed (it stays NNF) does not hide the rule's close: a
/// mobile added after it still puts the lead back (review round 2).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_call_logged_on_a_closed_lead_then_a_mobile_reopens_it(pool: PgPool) {
    let l = setup(pool).await;
    let rep = l.h.session_for(l.w.rep_a).await;
    let id = office_only_lead(&l, "Called While Closed", "FU").await;
    let (st, b) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{id}/status"),
            &rep,
            Some(json!({ "code": "NR" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(status_of(&l, id).await.0, "NNF");
    l.h.clock.set(l.h.clock.now() + chrono::Duration::hours(2));
    let (st, b) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{id}/wrap-up"),
            &rep,
            Some(json!({ "source": "phone", "connected": false })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(
        status_of(&l, id).await.0,
        "NNF",
        "the call leaves it closed"
    );
    l.h.clock
        .set(l.h.clock.now() + chrono::Duration::minutes(5));
    let (st, row) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{id}/phones"),
            &rep,
            Some(json!({ "raw": "98765 00521" })),
        )
        .await;
    assert_eq!(st, StatusCode::CREATED, "{row}");
    assert_eq!(status_of(&l, id).await.1, "working", "back in play");
    assert_eq!(
        entries_saying(&l, id, "A mobile number was added: back in play").await,
        1
    );
}

/// Numbers do not count the rule's close as a lead not going ahead (review round 2,
/// migration 0139).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rule_close_is_not_counted_as_not_going_ahead(pool: PgPool) {
    let l = setup(pool).await;
    let rep = l.h.session_for(l.w.rep_a).await;
    let id = office_only_lead(&l, "Not A No", "FU").await;
    let (st, b) = l
        .call(
            Method::POST,
            &format!("/api/sales/people/{id}/status"),
            &rep,
            Some(json!({ "code": "NR" })),
        )
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(status_of(&l, id).await.0, "NNF");
    let today = l.h.clock.now().date_naive();
    let range = format!(
        "from={}&to={}",
        today - chrono::Duration::days(3),
        today + chrono::Duration::days(3)
    );
    let (st, b) = l
        .get(&format!("/api/sales/numbers?by=rep&{range}"), &l.lead)
        .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["totals"]["not_going_ahead"], 0, "{b}");
    assert_eq!(b["reasons"], json!([]), "{b}");
}

/// An Apollo list imported before 23 Dec could take the organisation's phone, written another
/// way, for the person's own: the tidy compares numbers, not text, hides it as the company's,
/// and counts it apart (a guess) for the operator to check before --apply.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_tidy_finds_the_companys_number_an_old_apollo_import_took(pool: PgPool) {
    let mut good = apollo_contact(3, "good@apolloco.example", Some("+91 98765 00403".into()));
    good["organization"]["phone"] = json!("+91 98765 00499");
    let fake = FakeApollo::new().with_list("l1", "Old", vec![good]);
    let l = setup(pool)
        .await
        .with_apollo(ApolloDeps::with_client(Arc::new(fake)));
    let (st, p) = l.preview_apollo(&l.lead, "l1").await;
    assert_eq!(st, StatusCode::OK, "{p}");
    let v = l.import_staged(&p, "Old").await;
    assert_eq!(v["created"], 1, "{v}");
    let id = person_id(&l, "good@apolloco.example").await;
    // As the release before kept it: the row says the company's number, as written, is the
    // person's, and every number is stored usable and never classified.
    sqlx::query(
        "update app.sales_import_rows \
         set data = jsonb_set(data, '{mapped,phone}', '\"+91 98765 00499\"') \
         where person_id = $1",
    )
    .bind(id)
    .execute(&l.h.db.admin)
    .await
    .unwrap();
    sqlx::query("update app.sales_phones set usable = true, kind = null where person_id = $1")
        .bind(id)
        .execute(&l.h.db.admin)
        .await
        .unwrap();
    let studio = l.w.studio;
    let now = l.h.clock.now();
    let dry = db::sales::with_system(&l.h.db.app, studio, async |c| {
        db::sales::crm::numbers::tidy(c, studio, true, now).await
    })
    .await
    .unwrap();
    assert_eq!(
        (
            dry.corporate_found,
            dry.company_phone_hidden,
            dry.company_phone_mobiles
        ),
        (1, 1, 1),
        "{dry:?}"
    );
    assert!(text_has(
        &dry.lines(),
        "of them mobiles (check before --apply): 1"
    ));
    db::sales::with_system(&l.h.db.app, studio, async |c| {
        db::sales::crm::numbers::tidy(c, studio, false, now).await
    })
    .await
    .unwrap();
    assert_eq!(
        numbers(&l, id).await,
        vec![
            mobile("+919876500403", true),
            hidden("+919876500499", "corporate")
        ]
    );
}

/// The clean-up of 29 Dec (`unreachable-tidy`): a dry run reports and writes nothing; the real
/// run removes the landlines, picks a new main number, deletes the leads left with no number
/// and no history, and keeps and lists those with history.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_unreachable_tidy_removes_landlines_and_the_dead_leads(pool: PgPool) {
    let l = setup(pool).await;
    let studio = l.w.studio;
    let mut c = l.h.db.admin.acquire().await.unwrap();
    let mut ids = Vec::new();
    for (name, status, phone) in [
        ("A Lead", "FU", "+918041234567"),
        ("B Lead", "NC", "+912025531234"),
        ("C Lead", "NR", "+9118001234567"),
        ("D Lead", "FU", "+919876500801"),
        ("E Lead", "FU", "+442079460958"),
    ] {
        ids.push(
            fx::person_alone(&mut c, studio, None, name, status, Some(phone))
                .await
                .unwrap()
                .as_uuid(),
        );
    }
    let (a, b, cl, d, e) = (ids[0], ids[1], ids[2], ids[3], ids[4]);
    fx::phone_for(&mut c, studio, SalesPersonId(a), "+919876500802", false)
        .await
        .unwrap();
    // C was called: it keeps its place, with no number.
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, kind, summary) \
         values ($1, $2, now(), 'call', 'Called')",
    )
    .bind(studio.as_uuid())
    .bind(cl)
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);

    let run = |dry_run: bool| {
        let pool = l.h.db.app.clone();
        async move {
            db::sales::crm::numbers::run_remove_unreachable(&pool, studio, dry_run)
                .await
                .unwrap()
        }
    };
    let dry = run(true).await;
    assert_eq!(l.count("select count(*) from app.sales_phones").await, 6);
    assert_eq!(l.count("select count(*) from app.sales_people").await, 5);
    assert_eq!(dry.matched.len(), 3, "{dry:?}");
    assert_eq!(dry.numbers, (6, 3));
    assert_eq!(dry.leads, (5, 4));
    assert_eq!(dry.mains_set, 1);
    assert_eq!((&dry.deleted, &dry.kept), (&vec![b], &vec![cl]));

    assert_eq!(run(false).await, dry);
    assert_eq!(numbers(&l, a).await.len(), 1);
    assert!(numbers(&l, a).await[0].1, "the mobile is main now");
    assert!(numbers(&l, cl).await.is_empty());
    assert_eq!(numbers(&l, d).await.len(), 1);
    assert_eq!(numbers(&l, e).await.len(), 1);
    assert_eq!(l.count("select count(*) from app.sales_people").await, 4);
    assert!(run(false).await.matched.is_empty());
}
