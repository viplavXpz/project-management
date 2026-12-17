#![allow(clippy::type_complexity)]
//! Notes, remarks, calls, meeting times (plan task G3).

mod common;

use chrono::{DateTime, Utc};
use common::*;
use sqlx::PgPool;
use uuid::Uuid;

type Entry = (DateTime<Utc>, String, Option<Uuid>, String);

async fn timeline(w: &World, person: &str, kind: &str) -> Vec<Entry> {
    sqlx::query_as(
        "select t.at, t.summary, t.actor_id, t.kind from app.sales_timeline t \
         join app.sales_people p on p.id = t.person_id \
         where p.studio_id = $1 and p.name = $2 and t.kind = $3 order by t.at, t.summary",
    )
    .bind(w.studio)
    .bind(person)
    .bind(kind)
    .fetch_all(&w.pool)
    .await
    .unwrap()
}

fn at(s: &str) -> DateTime<Utc> {
    s.parse().unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn notes_keep_their_dates_and_authors(pool: PgPool) {
    let w = setup(pool).await;
    let p = person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            ..Default::default()
        },
    )
    .await;
    note(
        &w.pool,
        "Intro call",
        "Spoke to the MD, wants a deck",
        "2026-10-05T06:00:00Z",
        Some(w.m_ravi),
        &[p],
        &[],
    )
    .await;
    let report = copy(&w, |_| {}).await;
    let e = timeline(&w, "Anita Rao", "note").await;
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].0, at("2026-10-05T06:00:00Z"));
    assert_eq!(e[0].2, Some(w.ravi));
    assert!(e[0].1.contains("Intro call") && e[0].1.contains("wants a deck"));
    assert_eq!(report.step("notes").unwrap().created, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_dated_call_note_title_sets_the_date(pool: PgPool) {
    let w = setup(pool).await;
    let p = person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            ..Default::default()
        },
    )
    .await;
    // Written on 20 Oct at 15:00 IST, about the call of 12 Oct.
    note(
        &w.pool,
        "12 Oct 2026 - Invalid no",
        "Invalid no",
        "2026-10-20T09:30:00Z",
        None,
        &[p],
        &[],
    )
    .await;
    copy(&w, |_| {}).await;
    let e = timeline(&w, "Anita Rao", "note").await;
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].1, "Invalid no");
    assert_eq!(
        e[0].0,
        at("2026-10-12T09:30:00Z"),
        "the title's day, at the time of day it was written"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn remarks_are_carried_over_once_and_not_again_on_a_rerun(pool: PgPool) {
    let w = setup(pool).await;
    person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            remarks: Some("5 Oct - no answer\n6 Oct - call back Friday"),
            ..Default::default()
        },
    )
    .await;
    copy(&w, |_| {}).await;
    let again = copy(&w, |_| {}).await;
    let e = timeline(&w, "Anita Rao", "note").await;
    assert_eq!(e.len(), 1);
    assert!(e[0].1.starts_with("Remarks carried over from Twenty"));
    assert!(e[0].1.contains("call back Friday"));
    assert_eq!(
        e[0].0,
        at("2026-10-01T05:00:00Z"),
        "dated at the person's creation"
    );
    let r = again.step("remarks").unwrap();
    assert_eq!((r.created, r.updated, r.unchanged), (0, 0, 1));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_note_on_two_people_lands_on_both(pool: PgPool) {
    let w = setup(pool).await;
    let a = person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            ..Default::default()
        },
    )
    .await;
    let b = person(
        &w.pool,
        P {
            first: "Bela",
            last: "Shah",
            ..Default::default()
        },
    )
    .await;
    let co = company(&w.pool, "Brightleaf").await;
    note(
        &w.pool,
        "Joint meeting",
        "Both attended",
        "2026-10-06T06:00:00Z",
        None,
        &[a, b],
        &[],
    )
    .await;
    // A note on the company alone goes into the company's notes, once.
    note(
        &w.pool,
        "Office visit",
        "Bring samples",
        "2026-10-07T06:00:00Z",
        None,
        &[],
        &[co],
    )
    .await;
    let first = copy(&w, |_| {}).await;
    assert_eq!(timeline(&w, "Anita Rao", "note").await.len(), 1);
    assert_eq!(timeline(&w, "Bela Shah", "note").await.len(), 1);
    assert_eq!(first.step("notes").unwrap().created, 2);
    let notes: Option<String> =
        sqlx::query_scalar("select s.notes from app.company_sales s join app.companies c on c.id = s.company_id where c.name = 'Brightleaf'")
            .fetch_one(&w.pool)
            .await
            .unwrap();
    let notes = notes.unwrap();
    assert!(
        notes.contains("7 Oct 2026") && notes.contains("Bring samples"),
        "{notes}"
    );
    let again = copy(&w, |_| {}).await;
    assert_eq!(again.step("notes").unwrap().created, 0);
    let cn = again.step("company_notes").unwrap();
    assert_eq!((cn.updated, cn.unchanged), (0, 1));
    let notes2: Option<String> =
        sqlx::query_scalar("select s.notes from app.company_sales s join app.companies c on c.id = s.company_id where c.name = 'Brightleaf'")
            .fetch_one(&w.pool)
            .await
            .unwrap();
    assert_eq!(notes2.unwrap(), notes, "no second copy of the company note");
}

async fn call(
    w: &World,
    person: Option<Uuid>,
    sid: &str,
    status: &str,
    direction: &str,
    rep: Option<Uuid>,
) {
    sqlx::query(
        r#"insert into tw."_voipCall" ("exotelCallSid", direction, status, "repMemberId", "fromNumber", "toNumber", "startedAt",
             "answeredAt", "endedAt", "durationSec", "talkSec", "personId")
           values ($1, $2, $3, $4::text, '+919000000001', '9876501234', '2026-11-10T05:00:00Z', '2026-11-10T05:00:08Z',
             '2026-11-10T05:03:08Z', 188, 180, $5)"#,
    )
    .bind(sid)
    .bind(direction)
    .bind(status)
    .bind(rep)
    .bind(person)
    .execute(&w.pool)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn calls_arrive_with_results_and_a_timeline_entry(pool: PgPool) {
    let w = setup(pool).await;
    let p = person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            number: Some("9876501234"),
            ..Default::default()
        },
    )
    .await;
    call(&w, Some(p), "CA-1", "COMPLETED", "OUT", Some(w.m_ravi)).await;
    call(&w, Some(p), "CA-2", "NO_ANSWER", "OUT", Some(w.m_ravi)).await;
    // An outgoing call by someone with no account here cannot be kept (a call needs its rep).
    let ghost = member(&w.pool, "Ghost", "ghost@old.test").await;
    call(&w, Some(p), "CA-3", "COMPLETED", "OUT", Some(ghost)).await;
    let report = copy(&w, |_| {}).await;
    let c = report.step("calls").unwrap();
    assert_eq!((c.read, c.created), (3, 2));
    assert_eq!(
        c.skipped
            .get("outgoing call by someone with no account here"),
        Some(&1)
    );
    let rows: Vec<(String, String, Option<String>, Option<i32>, Option<Uuid>, String)> = sqlx::query_as(
        "select provider_call_id, number_e164, result, talk_s, rep_id, direction from app.sales_calls where studio_id = $1 order by provider_call_id",
    )
    .bind(w.studio)
    .fetch_all(&w.pool)
    .await
    .unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0],
        (
            "CA-1".into(),
            "+919876501234".into(),
            Some("answered".into()),
            Some(180),
            Some(w.ravi),
            "out".into()
        )
    );
    assert_eq!(rows[1].2.as_deref(), Some("no_answer"));
    let e = timeline(&w, "Anita Rao", "call").await;
    assert_eq!(e.len(), 2);
    assert!(e.iter().any(|x| x.1 == "Call: answered, 3 min"), "{e:?}");
    let linked: i64 = count(&w.pool, "select count(*) from app.sales_timeline t join app.sales_calls c on c.id = t.ref_id where t.studio_id = $1 and t.kind = 'call'", w.studio).await;
    assert_eq!(linked, 2);
    let again = copy(&w, |_| {}).await;
    assert_eq!(again.step("calls").unwrap().created, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn attempt_counts_become_tries(pool: PgPool) {
    let w = setup(pool).await;
    person(
        &w.pool,
        P {
            first: "Anita",
            last: "Rao",
            attempts: Some(4.0),
            ..Default::default()
        },
    )
    .await;
    sqlx::query(r#"update tw.person set "lastCallAt" = '2026-11-28T06:00:00Z'"#)
        .execute(&w.pool)
        .await
        .unwrap();
    person(
        &w.pool,
        P {
            first: "Bela",
            last: "Shah",
            ..Default::default()
        },
    )
    .await;
    copy(&w, |_| {}).await;
    let rows: Vec<(String, i32, Option<DateTime<Utc>>, Option<DateTime<Utc>>)> = sqlx::query_as(
        "select name, tries, last_try_at, last_call_at from app.sales_people where studio_id = $1 order by name",
    )
    .bind(w.studio)
    .fetch_all(&w.pool)
    .await
    .unwrap();
    assert_eq!(rows[0].1, 4);
    assert_eq!(rows[0].2, Some(at("2026-11-28T06:00:00Z")));
    assert_eq!(rows[0].3, Some(at("2026-11-28T06:00:00Z")));
    assert_eq!(rows[1].1, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn meeting_date_and_hh_mm_become_one_instant_in_ist(pool: PgPool) {
    let w = setup(pool).await;
    person(
        &w.pool,
        P {
            first: "A",
            last: "One",
            status: Some("MS"),
            meeting_date: Some("2026-12-10"),
            meeting_time: Some("15:00"),
            follow_up: Some("2026-12-10"),
            ..Default::default()
        },
    )
    .await;
    person(
        &w.pool,
        P {
            first: "B",
            last: "Two",
            status: Some("MS"),
            meeting_date: Some("2026-12-10"),
            meeting_time: Some("3:00pm"),
            ..Default::default()
        },
    )
    .await;
    // Early morning in IST falls on the previous day in UTC.
    person(
        &w.pool,
        P {
            first: "C",
            last: "Three",
            status: Some("MS"),
            meeting_date: Some("2026-12-10"),
            meeting_time: Some("09:00"),
            ..Default::default()
        },
    )
    .await;
    person(
        &w.pool,
        P {
            first: "D",
            last: "Four",
            status: Some("MS"),
            meeting_date: Some("2026-12-10"),
            ..Default::default()
        },
    )
    .await;
    let report = copy(&w, |_| {}).await;
    let rows: Vec<(String, Option<DateTime<Utc>>, Option<chrono::NaiveDate>)> =
        sqlx::query_as("select name, meeting_at, follow_up_on from app.sales_people where studio_id = $1 order by name")
            .bind(w.studio)
            .fetch_all(&w.pool)
            .await
            .unwrap();
    assert_eq!(rows[0].1, Some(at("2026-12-10T09:30:00Z")), "15:00 IST");
    assert_eq!(
        rows[0].2,
        Some("2026-12-10".parse().unwrap()),
        "the follow-up day is kept as the same calendar day"
    );
    assert_eq!(
        rows[1].1,
        Some(at("2026-12-10T09:30:00Z")),
        "3:00pm reads as 15:00"
    );
    assert_eq!(rows[2].1, Some(at("2026-12-10T03:30:00Z")), "09:00 IST");
    assert_eq!(
        rows[3].1,
        Some(at("2026-12-10T06:30:00Z")),
        "no time: noon IST"
    );
    assert_eq!(
        report
            .step("people")
            .unwrap()
            .notes
            .get("meeting had no readable time, noon used"),
        Some(&1)
    );
}
