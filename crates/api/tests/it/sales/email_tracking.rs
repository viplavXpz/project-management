//! Email tracking (29 Dec): the Leads columns and filter, the counts per rep, and the sales
//! lead's "Sent emails" list. Meeting reminders count nowhere.
//!
//! The harness clock is 2026-12-01 09:00 UTC (1 December in India).

use axum::http::{Method, StatusCode};
use db::sales::testing::SalesWorld;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

use super::people::{send, setup};
use super::today::person_with;
use crate::common::*;

async fn get(h: &Harness, who: UserId, uri: &str) -> (StatusCode, Value) {
    send(h, who, Method::GET, uri, None).await
}

async fn ok(h: &Harness, who: UserId, uri: &str) -> Value {
    let (st, b) = get(h, who, uri).await;
    assert_eq!(st, StatusCode::OK, "{uri}: {b}");
    b
}

/// A thread of `rep` with `person`.
async fn thread(
    h: &Harness,
    w: &SalesWorld,
    person: SalesPersonId,
    rep: UserId,
    subject: &str,
) -> Uuid {
    sqlx::query_scalar(
        "insert into app.sales_email_threads (studio_id, person_id, rep_id, gmail_thread_id, subject, last_at) \
         values ($1, $2, $3, $4, $4, '2026-12-01 08:00+00') returning id",
    )
    .bind(w.studio.as_uuid())
    .bind(person.as_uuid())
    .bind(rep.as_uuid())
    .bind(subject)
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

async fn message(h: &Harness, thread: Uuid, direction: &str, at: &str, id: &str, extra: &str) {
    sqlx::query(&format!(
        "insert into app.sales_email_messages (studio_id, thread_id, direction, gmail_message_id, \
           from_addr, to_addrs, at, has_attachments, reminder) \
         select studio_id, id, $2, $3, 'rep@example.com', array['lead@example.com'], $4::timestamptz, {extra} \
         from app.sales_email_threads where id = $1"
    ))
    .bind(thread)
    .bind(direction)
    .bind(id)
    .bind(at)
    .execute(&h.db.admin)
    .await
    .unwrap();
}

/// Rep A: two emails to Anita (the second answered) and one reminder; nothing to Ben. Rep B: one
/// with a file to Chitra, the day before.
async fn world_with_mail(pool: PgPool) -> (Harness, SalesWorld, SalesPersonId) {
    let (h, w) = setup(pool).await;
    let anita = person_with(&h, &w, Some(w.rep_a), "Anita Rao", "CB", "").await;
    person_with(&h, &w, Some(w.rep_a), "Ben Cole", "CB", "").await;
    let chitra = person_with(&h, &w, Some(w.rep_b), "Chitra Nair", "CB", "").await;
    let first = thread(&h, &w, anita, w.rep_a, "Our reel").await;
    message(
        &h,
        first,
        "out",
        "2026-12-01 05:00+00",
        "m1",
        "false, false",
    )
    .await;
    let second = thread(&h, &w, anita, w.rep_a, "Brochure").await;
    message(
        &h,
        second,
        "out",
        "2026-12-01 06:00+00",
        "m2",
        "false, false",
    )
    .await;
    message(
        &h,
        second,
        "in",
        "2026-12-01 07:00+00",
        "m3",
        "false, false",
    )
    .await;
    message(
        &h,
        second,
        "out",
        "2026-12-01 08:00+00",
        "r1",
        "false, true",
    )
    .await;
    let other = thread(&h, &w, chitra, w.rep_b, "Hello").await;
    message(&h, other, "out", "2026-11-30 06:00+00", "m4", "true, false").await;
    (h, w, anita)
}

fn names(b: &Value) -> Vec<&str> {
    b["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_lead_columns_sort_and_filter(pool: PgPool) {
    let (h, w, _) = world_with_mail(pool).await;
    let all = ok(&h, w.lead, "/api/sales/people?sort=emails_sent:desc").await;
    assert_eq!(names(&all), ["Anita Rao", "Chitra Nair", "Ben Cole"]);
    let anita = &all["items"][0];
    assert_eq!(anita["emails_sent"], 2, "the reminder does not count");
    assert_eq!(anita["last_email_subject"], "Brochure");
    assert_eq!(anita["last_email_at"], "2026-12-01T06:00:00Z");
    assert!(anita["last_email_from"].is_string());
    assert_eq!(all["items"][2]["emails_sent"], 0);
    assert!(all["items"][2]["last_email_at"].is_null());

    let last = ok(&h, w.lead, "/api/sales/people?sort=last_email:asc").await;
    assert_eq!(names(&last), ["Chitra Nair", "Anita Rao", "Ben Cole"]);
    let never = ok(&h, w.lead, "/api/sales/people?f=never_emailed:yes").await;
    assert_eq!(names(&never), ["Ben Cole"]);
    let some = ok(&h, w.lead, "/api/sales/people?f=emails_sent:gte:2").await;
    assert_eq!(names(&some), ["Anita Rao"]);
    // A rep sees their own leads only.
    let mine = ok(&h, w.rep_b, "/api/sales/people?sort=emails_sent:desc").await;
    assert_eq!(names(&mine), ["Chitra Nair"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn each_rep_is_counted_by_the_ist_day(pool: PgPool) {
    let (h, w, _) = world_with_mail(pool).await;
    let uri = "/api/sales/numbers?from=2026-12-01&to=2026-12-01&by=rep";
    let team = ok(&h, w.lead, uri).await;
    let of = |b: &Value, who: UserId| {
        b["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["key"] == who.as_uuid().to_string())
            .map_or(0, |r| r["emails_sent"].as_i64().unwrap())
    };
    assert_eq!(of(&team, w.rep_a), 2);
    assert_eq!(of(&team, w.rep_b), 0, "sent the day before");
    assert_eq!(team["totals"]["emails_sent"], 2);
    let weeks = ok(
        &h,
        w.lead,
        "/api/sales/numbers?from=2026-11-30&to=2026-12-01&by=week",
    )
    .await;
    assert_eq!(weeks["totals"]["emails_sent"], 3);

    let mine = ok(&h, w.rep_a, "/api/sales/numbers/rep?day=2026-12-01").await;
    assert_eq!(mine["report"]["emails_sent"], 2);
    assert_eq!(mine["period"]["emails_sent"], 2);
    // A rep asking for the team gets their own.
    let own = ok(&h, w.rep_b, uri).await;
    assert_eq!(own["totals"]["emails_sent"], 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_sent_list_is_for_the_sales_lead(pool: PgPool) {
    let (h, w, anita) = world_with_mail(pool).await;
    let all = ok(&h, w.lead, "/api/sales/emails/sent").await;
    assert_eq!(all["total"], 3);
    let items = all["items"].as_array().unwrap();
    let subjects: Vec<&str> = items
        .iter()
        .map(|r| r["subject"].as_str().unwrap())
        .collect();
    assert_eq!(subjects, ["Brochure", "Our reel", "Hello"]);
    assert_eq!(items[0]["replied"], true);
    assert_eq!(items[1]["replied"], false);
    assert_eq!(items[0]["person_id"], anita.as_uuid().to_string());
    assert_eq!(items[0]["company_name"], "Anita Rao Co");
    assert_eq!(items[2]["has_attachments"], true);
    assert_eq!(items[2]["from_gmail"], false);

    for (query, want) in [
        (format!("rep_id={}", w.rep_b.as_uuid()), 1),
        ("replied=true".to_string(), 1),
        ("replied=false".to_string(), 2),
        ("from=2026-12-01&to=2026-12-01".to_string(), 2),
        ("market=international".to_string(), 0),
        ("page=2".to_string(), 0),
    ] {
        let b = ok(&h, w.lead, &format!("/api/sales/emails/sent?{query}")).await;
        assert_eq!(b["items"].as_array().unwrap().len(), want, "{query}: {b}");
    }

    for who in [w.rep_a, w.artist] {
        let (st, _) = get(&h, who, "/api/sales/emails/sent").await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }
}
