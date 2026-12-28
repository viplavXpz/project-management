//! The sales lead's follow-ups (Dec 2026): retry and reshuffle, "Later today", the WhatsApp
//! follow-up after the brochure, and a closer after the meeting.

use axum::http::{Method, StatusCode};
use chrono::{DateTime, Utc};
use db::sales::testing::{self as fx, SalesWorld};
use domain::clock::Clock;
use domain::ids::UserId;
use domain::sales::ids::SalesPersonId;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::google_connect::g_harness;
use super::retry::{at_in, ist, send, set_retries, world};
use super::today::{item, names};
use crate::common::*;

const PHONE: &str = "+919876501234";

/// Run every due sales job until none is left.
async fn run_jobs(h: &Harness) {
    while api::sales_jobs::run_once(&h.state, &api::sales_jobs::handlers(), 2).await > 0 {}
}

/// A rep with a sales grant only.
async fn rep(h: &Harness, name: &str, email: &str) -> UserId {
    fx::sales_user(&h.studio, name, email, h.roles.sales_rep)
        .await
        .unwrap()
}

/// Store a rep setting directly.
async fn rep_setting(h: &Harness, w: &SalesWorld, rep: UserId, key: &str, value: Value) {
    sqlx::query(
        "insert into app.sales_rep_settings (studio_id, user_id, key, value, updated_at) \
         values ($1, $2, $3, $4, $5) \
         on conflict (user_id, key) do update set value = excluded.value",
    )
    .bind(w.studio.as_uuid())
    .bind(rep.as_uuid())
    .bind(key)
    .bind(value)
    .bind(h.clock.now())
    .execute(&h.db.admin)
    .await
    .unwrap();
}

/// A person alone at a company of `owner`, with a main number.
async fn person_at(
    h: &Harness,
    w: &SalesWorld,
    owner: UserId,
    company: &str,
    name: &str,
    status: &str,
) -> SalesPersonId {
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(owner), company)
        .await
        .unwrap();
    fx::person(&mut c, co, name, status, Some(PHONE))
        .await
        .unwrap()
}

/// Save an unanswered phone call for `p` as `who` at `at`.
async fn no_answer(h: &Harness, who: UserId, p: SalesPersonId, at: DateTime<Utc>) -> Value {
    h.clock.set(at);
    let (st, r) = send(
        h,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        who,
        Some(json!({ "source": "phone", "connected": false })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    r
}

/// (owner, tries, parked, reshuffled, next try)
type Row = (Option<uuid::Uuid>, i32, bool, bool, Option<DateTime<Utc>>);

async fn row(h: &Harness, p: SalesPersonId) -> Row {
    sqlx::query_as(
        "select owner_id, tries, parked_at is not null, reshuffled_at is not null, next_try_at \
         from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

async fn timeline(h: &Harness, p: SalesPersonId) -> Vec<(String, String)> {
    sqlx::query_as(
        "select kind, summary from app.sales_timeline where person_id = $1 order by at, created_at",
    )
    .bind(p.as_uuid())
    .fetch_all(&h.db.admin)
    .await
    .unwrap()
}

async fn count(h: &Harness, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&h.db.admin)
        .await
        .unwrap()
}

/// The five days of tries in December, ten in the morning in India.
const DAYS: [(i32, u32, u32); 5] = [
    (2026, 12, 7),
    (2026, 12, 9),
    (2026, 12, 11),
    (2026, 12, 15),
    (2026, 12, 17),
];

async fn five_misses(
    h: &Harness,
    who: UserId,
    p: SalesPersonId,
    days: [(i32, u32, u32); 5],
) -> Value {
    let mut last = Value::Null;
    for (n, d) in days.into_iter().enumerate() {
        last = no_answer(h, who, p, ist(d, 10, 0)).await;
        assert_eq!(last["tries"], n + 1, "{last}");
    }
    last
}

// ---------------------------------------------------------------------------------------------
// Retry and reshuffle
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_default_is_five_tries_and_a_stored_rule_stays(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (st, b) = send(&h, Method::GET, "/api/sales/settings/day", w.lead, None).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    assert_eq!(b["retry"]["max_tries"], 5);
    sqlx::query(
        "insert into app.sales_settings (studio_id, key, value, updated_at) \
         values ($1, 'day.retry', '{\"max_tries\": 4, \"gap_working_days\": 2, \"alternate_half_day\": true}', $2)",
    )
    .bind(w.studio.as_uuid())
    .bind(h.clock.now())
    .execute(&h.db.admin)
    .await
    .unwrap();
    let (_, b) = send(&h, Method::GET, "/api/sales/settings/day", w.lead, None).await;
    assert_eq!(b["retry"]["max_tries"], 4);
}

/// Hotfix 28 Dec: with retries off, five unanswered calls park nothing and move nothing: the
/// lead stays with its rep, tries on record, no next try, no reshuffle job.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn with_retries_off_no_answers_never_park_or_move_the_lead(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let sana = person_at(&h, &w, w.rep_a, "Nord Home", "Sana Iqbal", "UNKNOWN").await;
    set_retries(&h, &w, false).await;
    let r = five_misses(&h, w.rep_a, sana, DAYS).await;
    assert_eq!(r["parked"], false, "{r}");
    assert_eq!(r["moving_on"], false, "{r}");
    assert_eq!(r["next_try_at"], Value::Null, "{r}");
    run_jobs(&h).await;
    assert_eq!(
        row(&h, sana).await,
        (Some(w.rep_a.as_uuid()), 5, false, false, None)
    );
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_jobs where kind = 'day.reshuffle'"
        )
        .await,
        0
    );
}

/// A move the rule asked for just before retries went off does not happen: the lead stays
/// parked with its rep, nobody else gets it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_move_asked_for_before_retries_went_off_does_not_happen(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let sana = person_at(&h, &w, w.rep_a, "Nord Home", "Sana Iqbal", "UNKNOWN").await;
    let r = five_misses(&h, w.rep_a, sana, DAYS).await;
    assert_eq!(r["moving_on"], true, "{r}");
    set_retries(&h, &w, false).await;
    run_jobs(&h).await;
    let (owner, tries, parked, reshuffled, _) = row(&h, sana).await;
    assert_eq!(
        (owner, tries, parked, reshuffled),
        (Some(w.rep_a.as_uuid()), 5, true, false)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_fifth_no_answer_moves_the_person_to_the_free_rep_with_the_fewest_open_leads(
    pool: PgPool,
) {
    let h = harness(pool).await;
    let w = world(&h).await;
    // Rina (rep B) has two open leads; Kiran has none but is away on the day; Dev has none but
    // takes leads from the UAE only. The sales lead has none and is never given leads.
    person_at(&h, &w, w.rep_b, "B1", "Busy One", "CB").await;
    person_at(&h, &w, w.rep_b, "B2", "Busy Two", "UNKNOWN").await;
    let kiran = rep(&h, "Kiran Rep", "kiran@xperie.nz").await;
    rep_setting(
        &h,
        &w,
        kiran,
        "day.away",
        json!([{ "from": "2026-12-16", "to": "2026-12-18" }]),
    )
    .await;
    let dev = rep(&h, "Dev Rep", "dev@xperie.nz").await;
    rep_setting(&h, &w, dev, "day.takes", json!({ "countries": ["AE"] })).await;
    let sana = person_at(&h, &w, w.rep_a, "Nord Home", "Sana Iqbal", "UNKNOWN").await;

    let r = five_misses(&h, w.rep_a, sana, DAYS).await;
    assert_eq!(r["parked"], true, "{r}");
    assert_eq!(r["moving_on"], true, "{r}");
    // Parked until the job runs.
    assert_eq!(row(&h, sana).await.0, Some(w.rep_a.as_uuid()));
    run_jobs(&h).await;

    let (owner, tries, parked, reshuffled, next) = row(&h, sana).await;
    assert_eq!(
        owner,
        Some(w.rep_b.as_uuid()),
        "Rina: fewest open among the free"
    );
    assert_eq!((tries, parked, reshuffled), (0, false, true));
    assert_eq!(
        next,
        Some(ist((2026, 12, 18), 0, 0)),
        "from Rina's next day"
    );
    // She moved alone (15 Dec: people, not companies).
    // The timeline says what happened; the system did it.
    let tl = timeline(&h, sana).await;
    assert_eq!(
        tl.last().unwrap(),
        &(
            "owner".to_string(),
            "No answer 5 times; moved from Ravi Rep to Rina Rep".to_string()
        )
    );
    let (actor, data): (Option<uuid::Uuid>, Value) = sqlx::query_as(
        "select actor_user_id, data from app.audit_events where action = 'sales.owner_changed'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(actor, None);
    assert_eq!(data["reason"], "no_answer");
    assert_eq!(data["from"], json!(w.rep_a));
    assert_eq!(data["to"], json!(w.rep_b));

    // Ravi no longer sees her; Rina finds her in "Try again" the next morning.
    let (st, _) = send(
        &h,
        Method::GET,
        &format!("/api/sales/people/{sana}"),
        w.rep_a,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::NOT_FOUND);
    h.clock.set(ist((2026, 12, 18), 10, 0));
    let (st, today) = send(&h, Method::GET, "/api/sales/today", w.rep_b, None).await;
    assert_eq!(st, StatusCode::OK, "{today}");
    assert!(
        names(&today, "retry").contains(&"Sana Iqbal".to_string()),
        "{today}"
    );
    assert_eq!(item(&today, "Sana Iqbal")["reason"], "attempt 1 of 5");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_second_reps_fifth_no_answer_parks_and_the_move_happens_once(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let sana = person_at(&h, &w, w.rep_a, "Nord Home", "Sana Iqbal", "UNKNOWN").await;
    five_misses(&h, w.rep_a, sana, DAYS).await;
    run_jobs(&h).await;
    assert_eq!(row(&h, sana).await.0, Some(w.rep_b.as_uuid()));

    let r = five_misses(
        &h,
        w.rep_b,
        sana,
        [
            (2026, 12, 18),
            (2026, 12, 22),
            (2026, 12, 24),
            (2026, 12, 28),
            (2026, 12, 30),
        ],
    )
    .await;
    assert_eq!(r["parked"], true, "{r}");
    assert_eq!(r["moving_on"], false, "{r}");
    run_jobs(&h).await;
    let (owner, tries, parked, _, _) = row(&h, sana).await;
    assert_eq!((owner, tries, parked), (Some(w.rep_b.as_uuid()), 5, true));
    // Parked for the sales lead's review, not closed.
    let (st, b) = send(&h, Method::GET, "/api/sales/parked", w.lead, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(b["items"][0]["person_id"], json!(sana));
    let status: String = sqlx::query_scalar("select status from app.sales_people where id = $1")
        .bind(sana.as_uuid())
        .fetch_one(&h.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "NR");
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_jobs where kind = 'day.reshuffle'"
        )
        .await,
        1,
        "asked once"
    );

    // Brought back to Rina, her own rep, by the lead, her tries run out again: parked, never moved
    // again. (Brought back to another rep it would be free to move on, as after Assign: round 6,
    // 1.4, `retry::bring_back_to_another_rep_frees_the_rules_move`.)
    let (st, _) = send(
        &h,
        Method::POST,
        "/api/sales/parked/bring-back",
        w.lead,
        Some(json!({ "person_ids": [sana] })),
    )
    .await;
    assert_eq!(st, StatusCode::OK);
    let r = five_misses(
        &h,
        w.rep_b,
        sana,
        [
            (2027, 1, 4),
            (2027, 1, 6),
            (2027, 1, 8),
            (2027, 1, 12),
            (2027, 1, 14),
        ],
    )
    .await;
    assert_eq!(r["moving_on"], false, "{r}");
    run_jobs(&h).await;
    assert_eq!(row(&h, sana).await.0, Some(w.rep_b.as_uuid()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_other_rep_who_fits_parks_as_before(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    rep_setting(
        &h,
        &w,
        w.rep_b,
        "day.away",
        json!([{ "from": "2026-12-17", "to": "2026-12-17" }]),
    )
    .await;
    let sana = person_at(&h, &w, w.rep_a, "Nord Home", "Sana Iqbal", "UNKNOWN").await;
    let r = five_misses(&h, w.rep_a, sana, DAYS).await;
    assert_eq!(r["moving_on"], true);
    run_jobs(&h).await;
    let (owner, tries, parked, reshuffled, _) = row(&h, sana).await;
    assert_eq!(
        (owner, tries, parked, reshuffled),
        (Some(w.rep_a.as_uuid()), 5, true, false)
    );
    assert_eq!(
        count(
            &h,
            "select count(*) from app.audit_events where action = 'sales.owner_changed'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_person_moves_alone_even_with_open_colleagues(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let sana = fx::person(&mut c, co, "Sana Iqbal", "UNKNOWN", Some(PHONE))
        .await
        .unwrap();
    let anita = fx::person(&mut c, co, "Anita Rao", "MS", Some("+919876501235"))
        .await
        .unwrap();
    drop(c);
    five_misses(&h, w.rep_a, sana, DAYS).await;
    run_jobs(&h).await;
    // 15 Dec: people, not companies. Sana moves; her open colleague stays with rep A.
    let (owner, _, parked, reshuffled, _) = row(&h, sana).await;
    assert_eq!(
        (owner, parked, reshuffled),
        (Some(w.rep_b.as_uuid()), false, true)
    );
    assert_eq!(row(&h, anita).await.0, Some(w.rep_a.as_uuid()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_closed_colleague_stays_where_they_are(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let mut c = h.db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let sana = fx::person(&mut c, co, "Sana Iqbal", "UNKNOWN", Some(PHONE))
        .await
        .unwrap();
    let left = fx::person(&mut c, co, "Left Org", "LO", None)
        .await
        .unwrap();
    drop(c);
    five_misses(&h, w.rep_a, sana, DAYS).await;
    run_jobs(&h).await;
    assert_eq!(row(&h, sana).await.0, Some(w.rep_b.as_uuid()));
    assert_eq!(row(&h, left).await.0, Some(w.rep_a.as_uuid()));
}

// ---------------------------------------------------------------------------------------------
// "Later today"
// ---------------------------------------------------------------------------------------------

async fn later_today(h: &Harness, who: UserId, p: SalesPersonId, at: DateTime<Utc>) -> Value {
    h.clock.set(at);
    let (st, r) = send(
        h,
        Method::POST,
        &format!("/api/sales/people/{p}/wrap-up"),
        who,
        Some(json!({
            "source": "phone",
            "connected": true,
            "later_today": true,
            "remark": "In a meeting, call later"
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    r
}

async fn follow_up(h: &Harness, p: SalesPersonId) -> (String, Option<String>, Option<String>) {
    sqlx::query_as(
        "select status, follow_up_on::text, follow_up_time::text from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn later_today_inside_working_hours_comes_back_three_hours_on(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "UNKNOWN").await;
    // Wednesday 11:07 in India.
    let r = later_today(&h, w.rep_a, anita, ist((2026, 12, 9), 11, 7)).await;
    assert_eq!(r["follow_up_on"], "2026-12-09", "{r}");
    assert_eq!(r["follow_up_time"], "14:07:00", "{r}");
    assert_eq!(
        follow_up(&h, anita).await,
        (
            "CB".into(),
            Some("2026-12-09".into()),
            Some("14:07:00".into())
        )
    );
    // Today shows her as a call-back at a set time, with its reminder time.
    let (_, today) = send(&h, Method::GET, "/api/sales/today", w.rep_a, None).await;
    assert_eq!(names(&today, "timed"), ["Anita Rao"], "{today}");
    let i = item(&today, "Anita Rao");
    // The app's one 24-hour clock (UX review 2.2); held until 10 minutes before (round 2).
    assert_eq!(i["reason"], "14:07 · calls from 13:57 your time");
    assert_eq!(i["due_at"], json!(ist((2026, 12, 9), 14, 7)));
    // The remark is on the timeline with the call.
    assert_eq!(
        timeline(&h, anita).await.last().unwrap().1,
        "Call back. In a meeting, call later"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn later_today_past_working_hours_is_the_next_working_morning(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "UNKNOWN").await;
    // Friday 16:00 in India + 3 h is past 18:00: Monday 09:00.
    let r = later_today(&h, w.rep_a, anita, ist((2026, 12, 11), 16, 0)).await;
    assert_eq!(
        (r["follow_up_on"].clone(), r["follow_up_time"].clone()),
        (json!("2026-12-14"), json!("09:00:00"))
    );
    // Not for a call that did not connect, nor with another status.
    let (st, b) = send(
        &h,
        Method::POST,
        &format!("/api/sales/people/{anita}/wrap-up"),
        w.rep_a,
        Some(json!({ "source": "phone", "connected": false, "later_today": true })),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(b["code"], "later_today_needs_a_connected_call");
    let (st, b) = send(
        &h,
        Method::POST,
        &format!("/api/sales/people/{anita}/wrap-up"),
        w.rep_a,
        Some(json!({
            "source": "phone", "connected": true, "later_today": true,
            "status": { "code": "DC" }
        })),
    )
    .await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(b["code"], "later_today_is_a_call_back");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn later_today_for_a_rep_in_london_uses_london_hours(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    rep_setting(
        &h,
        &w,
        w.rep_a,
        "day.rep",
        json!({ "target": 50, "working_days": [1, 2, 3, 4, 5], "time_zone": "Europe/London" }),
    )
    .await;
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "UNKNOWN").await;
    // 14:00 in London (19:30 in India, past an Indian day): 17:00 London the same day.
    let r = later_today(
        &h,
        w.rep_a,
        anita,
        at_in("Europe/London", (2026, 12, 9), 14, 0),
    )
    .await;
    assert_eq!(
        (r["follow_up_on"].clone(), r["follow_up_time"].clone()),
        (json!("2026-12-09"), json!("17:00:00"))
    );
    // 16:00 in London + 3 h is past 18:00 London: Thursday 09:00 London.
    let r = later_today(
        &h,
        w.rep_a,
        anita,
        at_in("Europe/London", (2026, 12, 9), 16, 0),
    )
    .await;
    assert_eq!(
        (r["follow_up_on"].clone(), r["follow_up_time"].clone()),
        (json!("2026-12-10"), json!("09:00:00"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn later_today_follows_the_setting(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (st, b) = send(
        &h,
        Method::PUT,
        "/api/sales/settings/follow-ups",
        w.lead,
        Some(json!({
            "later_today_hours": 1,
            "whatsapp_template": "cgi_call_followup",
            "closer_id": null
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "UNKNOWN").await;
    let r = later_today(&h, w.rep_a, anita, ist((2026, 12, 9), 16, 30)).await;
    assert_eq!(
        (r["follow_up_on"].clone(), r["follow_up_time"].clone()),
        (json!("2026-12-09"), json!("17:30:00"))
    );
}

// ---------------------------------------------------------------------------------------------
// WhatsApp after the brochure
// ---------------------------------------------------------------------------------------------

async fn wa_follow_up(h: &Harness, who: UserId, p: SalesPersonId) -> (StatusCode, Value) {
    send(
        h,
        Method::POST,
        &format!("/api/sales/whatsapp/{p}/follow-up"),
        who,
        None,
    )
    .await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn after_the_brochure_one_click_sends_the_follow_up_template(pool: PgPool) {
    let g = g_harness(pool).await;
    let anita = g
        .person(g.w.rep_a, "Anita Rao", Some("anita@brightleaf.example"))
        .await;
    let s = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    // The brochure is the "Brochure" email template with its PDF (17 Dec).
    let (template, _) = super::email::brochure_with_pdf(&g).await;
    let res = g
        .req(
            Method::POST,
            &format!("/api/sales/email/{anita}/send"),
            &s,
            None,
            Some(json!({ "subject": "Our brochure", "body": "Here it is.", "template_id": template })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);

    // Nobody has written on WhatsApp: outside the window, a template still goes.
    let (st, b) = wa_follow_up(&g.h, g.w.rep_a, anita).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["message"]["template"], "cgi_call_followup");
    let sent = g.h.wa.named_templates();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (sent[0].0.as_str(), sent[0].1.as_str()),
        (PHONE, "cgi_call_followup")
    );
    // On the timeline like any WhatsApp send, after the brochure.
    let tl = timeline(&g.h, anita).await;
    let last: Vec<&str> = tl.iter().rev().take(2).map(|(_, s)| s.as_str()).collect();
    assert_eq!(
        last,
        [
            "Sent the cgi_call_followup WhatsApp template.",
            "Email sent: Our brochure"
        ]
    );
    // Another rep's person is not there.
    let (st, _) = wa_follow_up(&g.h, g.w.rep_b, anita).await;
    assert_eq!(st, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_follow_up_respects_opt_out_and_do_not_contact(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "UNKNOWN").await;
    for (set, code) in [
        ("whatsapp_opt_out = true", "opted_out"),
        (
            "whatsapp_opt_out = false, do_not_contact = true",
            "do_not_contact",
        ),
    ] {
        sqlx::query(&format!("update app.sales_people set {set} where id = $1"))
            .bind(anita.as_uuid())
            .execute(&h.db.admin)
            .await
            .unwrap();
        let (st, b) = wa_follow_up(&h, w.rep_a, anita).await;
        assert_eq!(st, StatusCode::CONFLICT, "{b}");
        assert_eq!(b["code"], code);
    }
    assert!(h.wa.named_templates().is_empty() && h.wa.texts().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_follow_up_sends_the_template_chosen_in_settings(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let (st, b) = send(
        &h,
        Method::PUT,
        "/api/sales/settings/follow-ups",
        w.lead,
        Some(json!({
            "later_today_hours": 3,
            "whatsapp_template": "intro",
            "closer_id": null
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "UNKNOWN").await;
    let (st, b) = wa_follow_up(&h, w.rep_a, anita).await;
    assert_eq!(st, StatusCode::CREATED, "{b}");
    assert_eq!(b["message"]["template"], "intro");
    // A template switched off since is refused in plain terms, and nothing goes.
    sqlx::query("update app.sales_wa_templates set active = false where name = 'intro'")
        .execute(&h.db.admin)
        .await
        .unwrap();
    let (st, b) = wa_follow_up(&h, w.rep_a, anita).await;
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    assert_eq!(h.wa.named_templates().len() + h.wa.texts().len(), 1);
}

// ---------------------------------------------------------------------------------------------
// The closer
// ---------------------------------------------------------------------------------------------

async fn set_closer(h: &Harness, w: &SalesWorld, closer: Option<UserId>) {
    let (st, b) = send(
        h,
        Method::PUT,
        "/api/sales/settings/follow-ups",
        w.lead,
        Some(json!({
            "later_today_hours": 3,
            "whatsapp_template": "cgi_call_followup",
            "closer_id": closer
        })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
}

async fn status(h: &Harness, who: UserId, p: SalesPersonId, body: Value) {
    let (st, b) = send(
        h,
        Method::POST,
        &format!("/api/sales/people/{p}/status"),
        who,
        Some(body),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{b}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dc_goes_to_the_closer_who_sees_it_and_the_sdr_keeps_the_credit(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let meera = rep(&h, "Meera Closer", "closer@xperienz.example").await;
    set_closer(&h, &w, Some(meera)).await;
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "CB").await;
    h.clock.set(ist((2026, 12, 9), 10, 0));
    status(
        &h,
        w.rep_a,
        anita,
        json!({ "code": "MS", "email": "client@example.test", "meeting_at": ist((2026, 12, 10), 15, 0) }),
    )
    .await;
    // The meeting happened; Ravi marks the discovery call done.
    h.clock.set(ist((2026, 12, 10), 16, 0));
    status(&h, w.rep_a, anita, json!({ "code": "DC" })).await;
    run_jobs(&h).await;

    assert_eq!(row(&h, anita).await.0, Some(meera.as_uuid()));
    // The closer sees her, with who booked the meeting, and has her on Today.
    let (st, p) = send(
        &h,
        Method::GET,
        &format!("/api/sales/people/{anita}"),
        meera,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{p}");
    assert_eq!(p["sdr_name"], "Ravi Rep");
    assert_eq!(p["sdr_id"], json!(w.rep_a));
    let (_, today) = send(&h, Method::GET, "/api/sales/today", meera, None).await;
    assert_eq!(names(&today, "due"), ["Anita Rao"], "{today}");
    // She is in neither Ravi's list nor a third rep's. Ravi booked her, so he may still open
    // her, read only (0133); the third rep may not.
    for other in [w.rep_a, w.rep_b] {
        let (st, p) = send(
            &h,
            Method::GET,
            &format!("/api/sales/people/{anita}"),
            other,
            None,
        )
        .await;
        if other == w.rep_a {
            assert_eq!((st, &p["read_only"]), (StatusCode::OK, &json!(true)), "{p}");
        } else {
            assert_eq!(st, StatusCode::NOT_FOUND);
        }
        let (_, list) = send(&h, Method::GET, "/api/sales/people", other, None).await;
        assert_eq!(list["items"], json!([]), "{list}");
    }
    // The lead's People list shows both the closer and the SDR.
    let (_, list) = send(&h, Method::GET, "/api/sales/people?q=Anita", w.lead, None).await;
    assert_eq!(list["items"][0]["owner_name"], "Meera Closer", "{list}");
    assert_eq!(list["items"][0]["sdr_name"], "Ravi Rep");
    // The timeline names the move; the system made it.
    assert_eq!(
        timeline(&h, anita).await.last().unwrap().1,
        "Moved to Meera Closer for closure after the meeting"
    );
    let actor: Option<uuid::Uuid> = sqlx::query_scalar(
        "select actor_user_id from app.audit_events \
         where action = 'sales.owner_changed' and data ->> 'reason' = 'closer'",
    )
    .fetch_one(&h.db.admin)
    .await
    .unwrap();
    assert_eq!(actor, None);
    // Numbers still credit the meeting and the discovery call to Ravi.
    let (st, n) = send(
        &h,
        Method::GET,
        "/api/sales/numbers?by=rep&from=2026-11-01&to=2026-12-31",
        w.lead,
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{n}");
    let ravi = n["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["label"] == "Ravi Rep")
        .unwrap_or_else(|| panic!("{n}"));
    assert_eq!(
        (ravi["meetings"].as_i64(), ravi["discovery_done"].as_i64()),
        (Some(1), Some(1))
    );
    assert!(
        n["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["label"] != "Meera Closer" || r["meetings"] == 0),
        "{n}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dc_on_the_wrap_up_card_goes_to_the_closer_too(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let meera = rep(&h, "Meera Closer", "closer@xperienz.example").await;
    set_closer(&h, &w, Some(meera)).await;
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "MS").await;
    h.clock.set(ist((2026, 12, 10), 16, 0));
    let (st, r) = send(
        &h,
        Method::POST,
        &format!("/api/sales/people/{anita}/wrap-up"),
        w.rep_a,
        Some(json!({ "source": "phone", "connected": true, "status": { "code": "DC" } })),
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{r}");
    run_jobs(&h).await;
    assert_eq!(row(&h, anita).await.0, Some(meera.as_uuid()));
    // The SDR is the rep who had her (no MS on record here).
    let (_, p) = send(
        &h,
        Method::GET,
        &format!("/api/sales/people/{anita}"),
        meera,
        None,
    )
    .await;
    assert_eq!(p["sdr_name"], "Ravi Rep");
}

/// The lead's next action: (day, time, action, waiting for).
async fn next_action(
    h: &Harness,
    p: SalesPersonId,
) -> (
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    sqlx::query_as(
        "select follow_up_on::text, follow_up_time::text, follow_up_action, waiting_for \
         from app.sales_people where id = $1",
    )
    .bind(p.as_uuid())
    .fetch_one(&h.db.admin)
    .await
    .unwrap()
}

/// Round 4 (sdr #3): the SDR's own next action (an email, waiting for the brochure reply, on a
/// later day) is not the closer's: the hand-over makes the lead due today on her Today, as a call.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dc_hands_over_due_today_as_a_call_whatever_next_action_the_sdr_had(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let meera = rep(&h, "Meera Closer", "closer@xperienz.example").await;
    set_closer(&h, &w, Some(meera)).await;
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "MB").await;
    sqlx::query(
        "update app.sales_people set follow_up_on = '2026-12-14', follow_up_time = '11:00', \
           follow_up_action = 'email', waiting_for = 'A reply to my email' where id = $1",
    )
    .bind(anita.as_uuid())
    .execute(&h.db.admin)
    .await
    .unwrap();
    h.clock.set(ist((2026, 12, 10), 16, 0));
    status(&h, w.rep_a, anita, json!({ "code": "DC" })).await;
    run_jobs(&h).await;

    assert_eq!(row(&h, anita).await.0, Some(meera.as_uuid()));
    assert_eq!(
        next_action(&h, anita).await,
        (Some("2026-12-10".into()), None, Some("call".into()), None)
    );
    let (_, today) = send(&h, Method::GET, "/api/sales/today", meera, None).await;
    assert_eq!(names(&today, "due"), ["Anita Rao"], "{today}");
    let it = item(&today, "Anita Rao");
    assert_eq!(
        (&it["follow_up_action"], &it["waiting_for"]),
        (&json!("call"), &Value::Null),
        "{it}"
    );
    // No meeting on record: the move says so.
    assert_eq!(
        timeline(&h, anita).await.last().unwrap().1,
        "Moved to Meera Closer for closure after the discovery call"
    );
}

/// Round 4 (sdr #8, int #9, tc #15): a booking Google never confirmed is no meeting, so the
/// hand-over's line says "after the discovery call".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unconfirmed_reservation_is_no_meeting_for_the_hand_over(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let meera = rep(&h, "Meera Closer", "closer@xperienz.example").await;
    set_closer(&h, &w, Some(meera)).await;
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "CB").await;
    h.clock.set(ist((2026, 12, 10), 16, 0));
    sqlx::query(
        "insert into app.sales_meetings (studio_id, person_id, rep_id, at, minutes, state, \
           created_at, calendar_event_id) \
         values ($1, $2, $3, $4, 30, 'booked', $5, 'reserved-event')",
    )
    .bind(w.studio.as_uuid())
    .bind(anita.as_uuid())
    .bind(w.rep_a.as_uuid())
    .bind(ist((2026, 12, 11), 15, 0))
    .bind(ist((2026, 12, 9), 10, 0))
    .execute(&h.db.admin)
    .await
    .unwrap();
    status(&h, w.rep_a, anita, json!({ "code": "DC" })).await;
    run_jobs(&h).await;
    assert_eq!(row(&h, anita).await.0, Some(meera.as_uuid()));
    assert_eq!(
        timeline(&h, anita).await.last().unwrap().1,
        "Moved to Meera Closer for closure after the discovery call"
    );
}

/// Round 5 (9.10, tc #15): the other half. A CB lead with no meeting time on it, but a booking
/// Google confirmed, had its meeting: the hand-over's line says "after the meeting".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_confirmed_booking_is_after_the_meeting(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let meera = rep(&h, "Meera Closer", "closer@xperienz.example").await;
    set_closer(&h, &w, Some(meera)).await;
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "CB").await;
    h.clock.set(ist((2026, 12, 10), 16, 0));
    sqlx::query(
        "insert into app.sales_meetings (studio_id, person_id, rep_id, at, minutes, state, \
           created_at, confirmed_at, calendar_event_id) \
         values ($1, $2, $3, $4, 30, 'booked', $5, $5, 'confirmed-event')",
    )
    .bind(w.studio.as_uuid())
    .bind(anita.as_uuid())
    .bind(w.rep_a.as_uuid())
    .bind(ist((2026, 12, 10), 11, 0))
    .bind(ist((2026, 12, 9), 10, 0))
    .execute(&h.db.admin)
    .await
    .unwrap();
    let meeting_at: Option<DateTime<Utc>> =
        sqlx::query_scalar("select meeting_at from app.sales_people where id = $1")
            .bind(anita.as_uuid())
            .fetch_one(&h.db.admin)
            .await
            .unwrap();
    assert_eq!(meeting_at, None, "no meeting time on the lead itself");
    status(&h, w.rep_a, anita, json!({ "code": "DC" })).await;
    run_jobs(&h).await;
    assert_eq!(row(&h, anita).await.0, Some(meera.as_uuid()));
    assert_eq!(
        timeline(&h, anita).await.last().unwrap().1,
        "Moved to Meera Closer for closure after the meeting"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn with_no_closer_set_dc_changes_nothing(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let anita = person_at(&h, &w, w.rep_a, "Brightleaf", "Anita Rao", "MS").await;
    status(&h, w.rep_a, anita, json!({ "code": "DC" })).await;
    run_jobs(&h).await;
    assert_eq!(row(&h, anita).await.0, Some(w.rep_a.as_uuid()));
    assert_eq!(
        count(
            &h,
            "select count(*) from app.sales_jobs where kind = 'lead.to_closer'"
        )
        .await,
        0
    );
    let (_, p) = send(
        &h,
        Method::GET,
        &format!("/api/sales/people/{anita}"),
        w.rep_a,
        None,
    )
    .await;
    assert_eq!(p["sdr_name"], Value::Null);
}

// ---------------------------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn follow_up_settings_are_validated_and_only_for_sales_settings(pool: PgPool) {
    let h = harness(pool).await;
    let w = world(&h).await;
    let uri = "/api/sales/settings/follow-ups";
    let (st, b) = send(&h, Method::GET, uri, w.lead, None).await;
    assert_eq!(st, StatusCode::OK);
    assert_eq!(
        b,
        json!({ "later_today_hours": 3, "whatsapp_template": "cgi_call_followup", "closer_id": null,
                "international_closer_id": null })
    );
    let good =
        json!({ "later_today_hours": 4, "whatsapp_template": "intro", "closer_id": w.rep_b });
    // A rep may neither read nor write them.
    for (m, body) in [(Method::GET, None), (Method::PUT, Some(good.clone()))] {
        let (st, _) = send(&h, m, uri, w.rep_a, body).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
    }
    for (body, code) in [
        (
            json!({ "later_today_hours": 0, "whatsapp_template": "intro", "closer_id": null }),
            "later_today_out_of_range",
        ),
        (
            json!({ "later_today_hours": 9, "whatsapp_template": "intro", "closer_id": null }),
            "later_today_out_of_range",
        ),
        (
            json!({ "later_today_hours": 3, "whatsapp_template": "nope", "closer_id": null }),
            "unknown_template",
        ),
        (
            json!({ "later_today_hours": 3, "whatsapp_template": "intro", "closer_id": w.artist }),
            "closer_not_in_sales",
        ),
        (
            json!({ "later_today_hours": 3, "whatsapp_template": "intro", "closer_id": w.admin }),
            "closer_not_in_sales",
        ),
    ] {
        let (st, b) = send(&h, Method::PUT, uri, w.lead, Some(body)).await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
        assert_eq!(b["code"], code);
    }
    assert_eq!(
        count(&h, "select count(*) from app.sales_settings where key like 'day.later%' or key like 'chat.follow%' or key like 'lead.closer'").await,
        0,
        "nothing written by a refusal"
    );
    let (st, b) = send(&h, Method::PUT, uri, w.admin, Some(good.clone())).await;
    assert_eq!(st, StatusCode::OK, "{b}");
    // One closer per market (22 Dec 2026): International's is left as it was (none).
    let mut good_out = good.clone();
    good_out["international_closer_id"] = Value::Null;
    assert_eq!(b, good_out);
    let (_, b) = send(&h, Method::GET, uri, w.lead, None).await;
    assert_eq!(b, good_out);
    assert_eq!(
        count(
            &h,
            "select count(*) from app.audit_events where action = 'sales.settings_changed'"
        )
        .await,
        3
    );
    // Empty means off.
    let off = json!({ "later_today_hours": 4, "whatsapp_template": "intro", "closer_id": null,
                      "international_closer_id": null });
    let (st, b) = send(&h, Method::PUT, uri, w.lead, Some(off.clone())).await;
    assert_eq!((st, b), (StatusCode::OK, off));
}
