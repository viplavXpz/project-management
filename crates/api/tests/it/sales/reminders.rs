//! Automatic meeting reminders to the lead, on WhatsApp and by email (owner, 22 Dec 2026).

use axum::http::{Method, StatusCode};
use chrono::{DateTime, Duration, TimeZone, Utc};
use domain::sales::ids::SalesPersonId;
use providers::whatsapp::FakeRefusal;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::google_connect::{G, g_harness};
use crate::common::*;

const ANITA: &str = "anita@brightleaf.example";
const PHONE: &str = "+919876501234";

fn utc(d: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap()
}

/// Booked on Tue 22 Dec at 10:00 IST.
fn booked_on() -> DateTime<Utc> {
    utc(22, 4, 30)
}

/// Tue 29 Dec, 3:00 pm IST.
fn meeting_at() -> DateTime<Utc> {
    utc(29, 9, 30)
}

/// The default schedule's three times for that meeting.
fn three_days_before() -> DateTime<Utc> {
    utc(26, 4, 30)
}
fn on_the_day() -> DateTime<Utc> {
    utc(29, 3, 30)
}
fn an_hour_before() -> DateTime<Utc> {
    utc(29, 8, 30)
}

struct R {
    g: G,
    anita: SalesPersonId,
    rep: String,
    meeting: String,
}

/// Ravi (connected) books Anita for [`meeting_at`].
async fn booked(pool: PgPool) -> R {
    let g = g_harness(pool).await;
    g.h.clock.set(booked_on());
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let rep = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    let meeting = book(&g, &rep, anita, meeting_at()).await;
    R {
        g,
        anita,
        rep,
        meeting,
    }
}

async fn book(g: &G, session: &str, person: SalesPersonId, at: DateTime<Utc>) -> String {
    let res = g
        .req(
            Method::POST,
            "/api/sales/meetings",
            session,
            None,
            Some(json!({ "person_id": person, "at": at, "minutes": 30 })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::CREATED);
    body_json(res).await["id"].as_str().unwrap().to_string()
}

/// Meta approved the two templates and the sales manager switched them on.
async fn approve(g: &G) {
    sqlx::query(
        "update app.sales_wa_templates set active = true where name like 'meeting_reminder%'",
    )
    .execute(&g.h.db.admin)
    .await
    .unwrap();
}

/// The clock at `t`, and every due job run.
async fn run_at(g: &G, t: DateTime<Utc>) {
    g.h.clock.set(t);
    let handlers = api::sales_jobs::handlers();
    while api::sales_jobs::run_once(&g.h.state, &handlers, 4).await > 0 {}
}

/// (key, channel, due, state) of every reminder, soonest first.
async fn rows(g: &G) -> Vec<(String, String, DateTime<Utc>, String)> {
    sqlx::query_as(
        "select reminder_key, channel, due_at, state from app.sales_meeting_reminders \
         order by due_at, channel",
    )
    .fetch_all(&g.h.db.admin)
    .await
    .unwrap()
}

async fn reasons(g: &G, state: &str) -> Vec<String> {
    sqlx::query_scalar(
        "select coalesce(reason, '') from app.sales_meeting_reminders where state = $1 \
         order by due_at, channel",
    )
    .bind(state)
    .fetch_all(&g.h.db.admin)
    .await
    .unwrap()
}

async fn activity(g: &G, person: SalesPersonId) -> Vec<String> {
    sqlx::query_scalar(
        "select summary from app.sales_timeline where person_id = $1 and summary like 'Meeting reminder%' \
         order by at, created_at",
    )
    .bind(person.as_uuid())
    .fetch_all(&g.h.db.admin)
    .await
    .unwrap()
}

/// The reminder emails (not the calendar's invitation, which Google sends itself).
fn mails(g: &G) -> Vec<providers::gmail::OutMail> {
    g.mail.sent().into_iter().map(|(_, m)| m).collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn booking_sets_up_each_reminder_once_with_its_job(pool: PgPool) {
    let r = booked(pool).await;
    let all = rows(&r.g).await;
    let got: Vec<(&str, &str, DateTime<Utc>, &str)> = all
        .iter()
        .map(|(k, c, d, s)| (k.as_str(), c.as_str(), *d, s.as_str()))
        .collect();
    assert_eq!(
        got,
        [
            ("days-before", "email", three_days_before(), "pending"),
            ("days-before", "whatsapp", three_days_before(), "pending"),
            ("on-the-day", "email", on_the_day(), "pending"),
            ("on-the-day", "whatsapp", on_the_day(), "pending"),
            ("shortly-before", "email", an_hour_before(), "pending"),
            ("shortly-before", "whatsapp", an_hour_before(), "pending"),
        ]
    );
    let keys: Vec<String> = sqlx::query_scalar(
        "select idempotency_key from app.sales_jobs where kind = 'meeting.send_reminder' order by 1",
    )
    .fetch_all(&r.g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(keys.len(), 6);
    let prefix = format!(
        "meeting:{}:days-before:email:{}",
        r.meeting,
        three_days_before().timestamp()
    );
    assert!(keys.iter().any(|k| k.starts_with(&prefix)), "{keys:?}");
    // The meeting card lists them.
    let res =
        r.g.req(
            Method::GET,
            &format!("/api/sales/meetings?person_id={}", r.anita),
            &r.rep,
            None,
            None,
        )
        .await;
    let list = body_json(res).await;
    let shown = list["meetings"][0]["reminders"].as_array().unwrap();
    assert_eq!(shown.len(), 6);
    assert_eq!(shown[0]["label"], "3 days before, at 10:00");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_time_already_passed_is_skipped(pool: PgPool) {
    let g = g_harness(pool).await;
    g.h.clock.set(booked_on());
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let rep = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    // Tomorrow at 3 pm: three days before has passed.
    book(&g, &rep, anita, utc(23, 9, 30)).await;
    let keys: Vec<String> = rows(&g).await.into_iter().map(|r| r.0).collect();
    assert_eq!(
        keys,
        [
            "on-the-day",
            "on-the-day",
            "shortly-before",
            "shortly-before"
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn each_reminder_goes_once_on_both_channels_in_the_leads_time(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    run_at(&r.g, three_days_before()).await;
    let wa = r.g.h.wa.named_templates();
    assert_eq!(wa.len(), 1);
    let (to, template, language, params) = &wa[0];
    assert_eq!(to, PHONE);
    assert_eq!(template, "meeting_reminder");
    assert_eq!(language, "en");
    let values: Vec<&str> = params.iter().map(|p| p.value.as_str()).collect();
    let link = r.g.cal.events()[0].meet_url.clone();
    assert_eq!(
        values[..4],
        [
            "Anita",
            "Tuesday, 29 December at 3:00 pm IST",
            ANITA,
            link.as_str()
        ]
    );
    assert!(values[4].starts_with("Ravi"), "{values:?}");
    let sent = mails(&r.g);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, [ANITA]);
    assert_eq!(sent[0].from_addr, "ravi@xperie.nz");
    assert_eq!(sent[0].subject, "Our meeting on Tuesday, 29 December");
    assert!(
        sent[0]
            .body_text
            .contains("our meeting is on Tuesday, 29 December at 3:00 pm IST."),
        "{}",
        sent[0].body_text
    );
    assert!(sent[0].body_text.contains(&link));

    // Running the same job again sends nothing more.
    sqlx::query(
        "update app.sales_jobs set status = 'queued', finished_at = null \
         where kind = 'meeting.send_reminder' and run_after <= $1",
    )
    .bind(three_days_before())
    .execute(&r.g.h.db.admin)
    .await
    .unwrap();
    run_at(&r.g, three_days_before()).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    assert_eq!(mails(&r.g).len(), 1);

    // The day and time in full, on the day too.
    run_at(&r.g, on_the_day()).await;
    assert_eq!(
        r.g.h.wa.named_templates()[1].3[1].value,
        "Tuesday, 29 December at 3:00 pm IST"
    );
    assert!(
        mails(&r.g)[1]
            .body_text
            .contains("our meeting is today at 3:00 pm IST."),
    );
    run_at(&r.g, an_hour_before()).await;
    assert_eq!(mails(&r.g).len(), 3);
    assert!(rows(&r.g).await.iter().all(|x| x.3 == "sent"));
    let lines = activity(&r.g, r.anita).await;
    assert_eq!(lines.len(), 6, "{lines:?}");
    assert!(lines.contains(&"Meeting reminder sent on WhatsApp (1 hour before)".to_string()));
    assert!(lines.contains(&"Meeting reminder sent by email (On the day, at 09:00)".to_string()));
    // A reminder counts nowhere (29 Dec): each one is marked as such.
    let kept: (i64, i64) = sqlx::query_as(
        "select count(*) filter (where reminder), count(*) filter (where not reminder) \
         from app.sales_email_messages where direction = 'out'",
    )
    .fetch_one(&r.g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(kept, (3, 0));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_with_no_link_uses_the_other_template(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    sqlx::query("update app.sales_meetings set meet_url = null")
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    run_at(&r.g, three_days_before()).await;
    let wa = r.g.h.wa.named_templates();
    assert_eq!(wa[0].1, "meeting_reminder_no_link");
    assert_eq!(wa[0].3.len(), 4);
    assert!(
        mails(&r.g)[0]
            .body_text
            .contains("3:00 pm IST.\n\nIf you need")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unapproved_template_is_skipped_quietly_until_switched_on(pool: PgPool) {
    let r = booked(pool).await;
    // WhatsApp alone, so nothing else writes on the lead.
    sqlx::query("delete from app.sales_meeting_reminders where channel = 'email'")
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    let last_activity = async || -> Option<DateTime<Utc>> {
        sqlx::query_scalar("select last_activity_at from app.sales_people where id = $1")
            .bind(r.anita.as_uuid())
            .fetch_one(&r.g.h.db.admin)
            .await
            .unwrap()
    };
    let before = last_activity().await;
    run_at(&r.g, three_days_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty());
    assert_eq!(
        reasons(&r.g, "skipped").await,
        ["the WhatsApp template meeting_reminder is not approved yet"]
    );
    assert!(activity(&r.g, r.anita).await.is_empty());
    assert_eq!(last_activity().await, before);
    // Approved since: the meeting already booked gets the ones still to come.
    approve(&r.g).await;
    run_at(&r.g, on_the_day()).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_with_no_email_gets_no_whatsapp_reminder(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    sqlx::query("update app.sales_people set email = null where id = $1")
        .bind(r.anita.as_uuid())
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    sqlx::query("delete from app.sales_meeting_reminders where channel = 'email'")
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    run_at(&r.g, three_days_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty());
    assert_eq!(
        reasons(&r.g, "skipped").await,
        ["the lead has no email address"]
    );
    assert!(activity(&r.g, r.anita).await.is_empty());
}

/// A meeting lead with only office lines (a lead moved on stays open with them: the owner, 23
/// Dec) gets no WhatsApp reminder, and nothing is wrong: skipped quietly with the reason, not
/// failed (review round 2).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_with_only_office_lines_gets_no_whatsapp_reminder_quietly(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    sqlx::query(
        "update app.sales_phones set usable = false, kind = 'landline', is_main = false \
         where person_id = $1",
    )
    .bind(r.anita.as_uuid())
    .execute(&r.g.h.db.admin)
    .await
    .unwrap();
    sqlx::query("delete from app.sales_meeting_reminders where channel = 'email'")
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    run_at(&r.g, three_days_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty());
    assert_eq!(
        reasons(&r.g, "skipped").await,
        [api::sales_jobs::reminders::NO_MOBILE_FOR_WHATSAPP]
    );
    assert!(reasons(&r.g, "failed").await.is_empty());
    assert!(activity(&r.g, r.anita).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_who_opted_out_gets_nothing_on_that_channel(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    sqlx::query("update app.sales_people set email_opt_out = true where id = $1")
        .bind(r.anita.as_uuid())
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    run_at(&r.g, three_days_before()).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    assert!(mails(&r.g).is_empty());
    sqlx::query("update app.sales_people set do_not_contact = true where id = $1")
        .bind(r.anita.as_uuid())
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    run_at(&r.g, on_the_day()).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    assert!(mails(&r.g).is_empty());
    assert_eq!(
        reasons(&r.g, "skipped").await,
        [
            "the lead has opted out of email",
            "the lead is marked do not contact",
            "the lead is marked do not contact"
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn moving_the_meeting_moves_its_reminders(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    // A day later.
    let later = meeting_at() + Duration::days(1);
    let res =
        r.g.req(
            Method::PATCH,
            &format!("/api/sales/meetings/{}", r.meeting),
            &r.rep,
            None,
            Some(json!({ "at": later })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let dues: Vec<DateTime<Utc>> = rows(&r.g).await.into_iter().map(|x| x.2).collect();
    let day = Duration::days(1);
    assert_eq!(dues.len(), 6);
    assert_eq!(dues[0], three_days_before() + day);
    assert_eq!(dues[5], an_hour_before() + day);
    // The old times send nothing.
    run_at(&r.g, three_days_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty() && mails(&r.g).is_empty());
    run_at(&r.g, three_days_before() + day).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    assert_eq!(mails(&r.g).len(), 1);
    assert_eq!(
        r.g.h.wa.named_templates()[0].3[1].value,
        "Wednesday, 30 December at 3:00 pm IST"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cancelling_the_meeting_cancels_its_reminders(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    let res =
        r.g.req(
            Method::DELETE,
            &format!("/api/sales/meetings/{}", r.meeting),
            &r.rep,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(rows(&r.g).await.iter().all(|x| x.3 == "cancelled"));
    run_at(&r.g, an_hour_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty() && mails(&r.g).is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_disconnected_google_fails_onto_the_activity(pool: PgPool) {
    let r = booked(pool).await;
    sqlx::query("update app.sales_google_connections set state = 'needs_reconnect'")
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    run_at(&r.g, three_days_before()).await;
    assert!(mails(&r.g).is_empty());
    let why = reasons(&r.g, "failed").await;
    assert_eq!(why.len(), 1);
    assert!(
        why[0].ends_with("Google account is not connected"),
        "{why:?}"
    );
    assert!(activity(&r.g, r.anita).await[0].starts_with("Meeting reminder not sent by email"));
    assert_eq!(replied_flags(&r.g).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn whatsapp_not_answering_is_tried_again_and_a_refusal_is_not(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    // Meta could not be reached at all: surely nothing went, so it is tried again.
    r.g.h.wa.refuse_next(FakeRefusal::Unavailable(format!(
        "{}: connection refused",
        providers::whatsapp::CONNECT_FAILED
    )));
    run_at(&r.g, three_days_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty());
    run_at(&r.g, three_days_before() + Duration::minutes(1)).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    let messages =
        r.g.count("select count(*) from app.sales_wa_messages")
            .await;
    assert_eq!(messages, 1, "the retry reuses the message");

    r.g.h
        .wa
        .refuse_next(FakeRefusal::Rejected("meta 131026".into()));
    run_at(&r.g, on_the_day()).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    assert_eq!(reasons(&r.g, "failed").await.len(), 1);
    assert_eq!(replied_flags(&r.g).await, 0);
}

/// Round 2 (5.8): Meta took the reminder but its answer never came (a timeout). It may have gone,
/// so it is never sent again: the client got it once at most, not up to four times.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn whatsapp_silence_after_sending_is_never_sent_again(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    sql(
        &r.g,
        "delete from app.sales_meeting_reminders where channel = 'email'",
    )
    .await;
    r.g.h.wa.refuse_next(FakeRefusal::Unavailable(
        "whatsapp request failed: operation timed out".into(),
    ));
    let mut t = three_days_before();
    for wait in [0, 1, 3, 10] {
        t += Duration::minutes(wait);
        run_at(&r.g, t).await;
    }
    assert!(r.g.h.wa.named_templates().is_empty());
    assert_eq!(
        reasons(&r.g, "failed").await,
        [api::sales_jobs::reminders::MAY_HAVE_GONE]
    );
    assert_eq!(activity(&r.g, r.anita).await.len(), 1);
    let (status, error): (String, Option<String>) =
        sqlx::query_as("select status, error from app.sales_wa_messages")
            .fetch_one(&r.g.h.db.admin)
            .await
            .unwrap();
    assert_eq!(status, "failed");
    // Round 6 (3.7): the thread says what any WhatsApp send says then, not the job's sentence.
    assert_eq!(
        error.as_deref(),
        Some(domain::sales::chat::refusal::MAY_HAVE_GONE)
    );
    assert_eq!(replied_flags(&r.g).await, 0);
}

/// Round 2 (5.8): Gmail sent the reminder but its answer was lost: marked "may have gone", and
/// the client gets it once.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn gmail_silence_after_sending_is_never_sent_again(pool: PgPool) {
    let r = booked(pool).await;
    sql(
        &r.g,
        "delete from app.sales_meeting_reminders where channel = 'whatsapp'",
    )
    .await;
    r.g.mail.lose_send_answers(true);
    let mut t = three_days_before();
    for wait in [0, 1, 3, 10] {
        t += Duration::minutes(wait);
        run_at(&r.g, t).await;
    }
    assert_eq!(mails(&r.g).len(), 1, "sent once, never again");
    assert_eq!(
        reasons(&r.g, "failed").await,
        [api::sales_jobs::reminders::MAY_HAVE_GONE]
    );
    assert_eq!(activity(&r.g, r.anita).await.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_booked_before_gets_its_reminders_from_the_sweep(pool: PgPool) {
    let r = booked(pool).await;
    sqlx::query("delete from app.sales_meeting_reminders")
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    api::sales_jobs::ensure_periodic(&r.g.h.state, &api::sales_jobs::periodic(), booked_on())
        .await
        .unwrap();
    run_at(&r.g, booked_on()).await;
    assert_eq!(rows(&r.g).await.len(), 6);
}

async fn put_schedule(g: &G, session: &str, reminders: Value) -> (StatusCode, Value) {
    let res = g
        .req(
            Method::PUT,
            "/api/sales/settings/meeting-reminders",
            session,
            None,
            Some(json!({ "reminders": reminders })),
        )
        .await;
    (res.status(), body_json(res).await)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_sales_manager_sets_the_schedule_and_booked_meetings_follow(pool: PgPool) {
    let r = booked(pool).await;
    let lead = r.g.h.session_for(r.g.w.lead).await;
    let res =
        r.g.req(
            Method::GET,
            "/api/sales/settings/meeting-reminders",
            &lead,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let set = body_json(res).await;
    assert_eq!(set["reminders"].as_array().unwrap().len(), 3);
    assert!(set["reminders"][0]["email_template_id"].is_string());
    assert_eq!(set["whatsapp"], "waiting");

    let one = json!([{ "id": "two-days", "when": { "unit": "days", "days": 2, "time": "11:00" },
                       "whatsapp": false, "email": true, "on": true }]);
    let (status, _) = put_schedule(&r.g, &r.rep, one.clone()).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "not the rep's to set");
    let bad = json!([{ "id": "x", "when": { "unit": "minutes", "minutes": 1 },
                       "whatsapp": true, "email": true, "on": true }]);
    let (status, body) = put_schedule(&r.g, &lead, bad).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "bad_minutes", "{body}");
    let (status, body) = put_schedule(&r.g, &lead, one).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let got = rows(&r.g).await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0].0.as_str(), got[0].2), ("two-days", utc(27, 5, 30)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_cancelled_reminder_stays_cancelled_and_only_the_manager_cancels(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    let lead = r.g.h.session_for(r.g.w.lead).await;
    let id: uuid::Uuid = sqlx::query_scalar(
        "select id from app.sales_meeting_reminders \
         where reminder_key = 'shortly-before' and channel = 'whatsapp'",
    )
    .fetch_one(&r.g.h.db.admin)
    .await
    .unwrap();
    let uri = format!("/api/sales/meetings/{}/reminders/{id}", r.meeting);
    let res = r.g.req(Method::DELETE, &uri, &r.rep, None, None).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    let res = r.g.req(Method::DELETE, &uri, &lead, None, None).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let res = r.g.req(Method::DELETE, &uri, &lead, None, None).await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    // Moving the meeting does not bring it back.
    let res =
        r.g.req(
            Method::PATCH,
            &format!("/api/sales/meetings/{}", r.meeting),
            &r.rep,
            None,
            Some(json!({ "at": meeting_at() + Duration::days(1) })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    run_at(&r.g, an_hour_before() + Duration::days(1)).await;
    let cancelled = rows(&r.g)
        .await
        .into_iter()
        .filter(|x| x.3 == "cancelled")
        .count();
    assert_eq!(cancelled, 1);
    assert_eq!(
        r.g.h.wa.named_templates().len(),
        2,
        "the other two reminders"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reps_cannot_send_the_reminder_templates_by_hand(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    let res =
        r.g.req(
            Method::POST,
            &format!("/api/sales/whatsapp/{}/send", r.anita),
            &r.rep,
            None,
            Some(json!({ "template": "meeting_reminder" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert!(r.g.h.wa.named_templates().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_delivery_meta_reports_failed_later_is_on_the_activity(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    run_at(&r.g, three_days_before()).await;
    let (studio, wa_id): (uuid::Uuid, String) = sqlx::query_as(
        "select studio_id, wa_message_id from app.sales_wa_messages where wa_message_id is not null",
    )
    .fetch_one(&r.g.h.db.admin)
    .await
    .unwrap();
    let studio = domain::ids::StudioId(studio);
    for _ in 0..2 {
        db::sales::with_system(&r.g.h.state.db, studio, async |c| {
            db::sales::chat::inbound::sales_status(
                c,
                studio,
                &wa_id,
                "failed",
                Some(131026),
                three_days_before(),
            )
            .await
        })
        .await
        .unwrap();
    }
    assert_eq!(reasons(&r.g, "failed").await.len(), 1);
    let noted = activity(&r.g, r.anita)
        .await
        .into_iter()
        .filter(|l| l.starts_with("Meeting reminder not delivered on WhatsApp"))
        .count();
    assert_eq!(noted, 1);
    assert_eq!(replied_flags(&r.g).await, 0);
}

// ---------------------------------------------------------------------------------------------
// The lead's stage
// ---------------------------------------------------------------------------------------------

async fn set_status(r: &R, code: &str) {
    let res =
        r.g.req(
            Method::POST,
            &format!("/api/sales/people/{}/status", r.anita),
            &r.rep,
            None,
            Some(json!({ "code": code, "follow_up_on": "2027-01-15" })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
}

fn states(rows: &[(String, String, DateTime<Utc>, String)]) -> Vec<&str> {
    rows.iter().map(|x| x.3.as_str()).collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_who_left_the_meeting_stage_gets_no_reminder(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    // However the status changed (here behind the portal's back), the job checks it.
    sqlx::query("update app.sales_people set status = 'NI', lane = 'closed' where id = $1")
        .bind(r.anita.as_uuid())
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    run_at(&r.g, three_days_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty() && mails(&r.g).is_empty());
    assert_eq!(
        reasons(&r.g, "skipped").await,
        [
            "the lead is no longer at meeting stage",
            "the lead is no longer at meeting stage"
        ]
    );
    // Silently: nothing on the Activity.
    assert!(activity(&r.g, r.anita).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_status_that_leaves_the_meeting_stage_cancels_the_reminders(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    set_status(&r, "CB").await;
    assert_eq!(states(&rows(&r.g).await), ["cancelled"; 6]);
    // Nor does the sweep, or a change of the schedule, bring them back.
    sweep(&r.g, booked_on()).await;
    assert_eq!(states(&rows(&r.g).await), ["cancelled"; 6]);
    run_at(&r.g, three_days_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty() && mails(&r.g).is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn putting_the_outcome_back_brings_the_reminders_back(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    set_status(&r, "NI").await;
    let entry: uuid::Uuid = sqlx::query_scalar(
        "select id from app.sales_timeline where person_id = $1 and data->>'to' = 'NI'",
    )
    .bind(r.anita.as_uuid())
    .fetch_one(&r.g.h.db.admin)
    .await
    .unwrap();
    let res =
        r.g.req(
            Method::DELETE,
            &format!("/api/sales/timeline/{entry}"),
            &r.rep,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(states(&rows(&r.g).await), ["pending"; 6]);
    run_at(&r.g, three_days_before()).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    assert_eq!(mails(&r.g).len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_sweep_adds_none_for_a_lead_past_the_meeting_stage(pool: PgPool) {
    let r = booked(pool).await;
    sqlx::query("delete from app.sales_meeting_reminders")
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.sales_people set status = 'DC', lane = 'working' where id = $1")
        .bind(r.anita.as_uuid())
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    sweep(&r.g, booked_on()).await;
    assert!(rows(&r.g).await.is_empty());
}

// ---------------------------------------------------------------------------------------------
// Failures are not replies; system entries do not block Undo
// ---------------------------------------------------------------------------------------------

async fn replied_flags(g: &G) -> i64 {
    g.count(
        "select count(*) from app.sales_people \
         where needs_email_at is not null or needs_whatsapp_at is not null",
    )
    .await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_failed_reminder_never_reads_as_a_reply(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    r.g.mail.revoke_access("ravi@xperie.nz");
    r.g.h
        .wa
        .refuse_next(FakeRefusal::Rejected("meta 131026".into()));
    run_at(&r.g, three_days_before()).await;
    assert_eq!(reasons(&r.g, "failed").await.len(), 2);
    assert_eq!(activity(&r.g, r.anita).await.len(), 2);
    assert_eq!(replied_flags(&r.g).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_system_reminder_entry_does_not_stop_the_rep_undoing_their_outcome(pool: PgPool) {
    let r = booked(pool).await;
    // The lead stays at meeting stage. The rep wraps up a call, then a reminder is skipped (by
    // the system) and one cancelled (by the manager).
    let res =
        r.g.req(
            Method::POST,
            &format!("/api/sales/people/{}/wrap-up", r.anita),
            &r.rep,
            None,
            Some(json!({ "source": "phone", "connected": true,
                         "status": { "code": "MS", "email": "client@example.test", "meeting_at": meeting_at() } })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let entry: uuid::Uuid = sqlx::query_scalar(
        "select id from app.sales_timeline where person_id = $1 and kind in ('call', 'status') \
         order by at desc, id desc limit 1",
    )
    .bind(r.anita.as_uuid())
    .fetch_one(&r.g.h.db.admin)
    .await
    .unwrap();
    sqlx::query("update app.sales_people set email_opt_out = true where id = $1")
        .bind(r.anita.as_uuid())
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    run_at(&r.g, three_days_before()).await;
    let lead = r.g.h.session_for(r.g.w.lead).await;
    let id: uuid::Uuid = sqlx::query_scalar(
        "select id from app.sales_meeting_reminders \
         where reminder_key = 'shortly-before' and channel = 'email'",
    )
    .fetch_one(&r.g.h.db.admin)
    .await
    .unwrap();
    let uri = format!("/api/sales/meetings/{}/reminders/{id}", r.meeting);
    let res = r.g.req(Method::DELETE, &uri, &lead, None, None).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(activity(&r.g, r.anita).await.len(), 2);
    let res =
        r.g.req(
            Method::DELETE,
            &format!("/api/sales/timeline/{entry}"),
            &r.rep,
            None,
            None,
        )
        .await;
    let status = res.status();
    assert_eq!(status, StatusCode::NO_CONTENT, "{}", body_json(res).await);
}

// ---------------------------------------------------------------------------------------------
// Switched off and on, moved, booked again, swept
// ---------------------------------------------------------------------------------------------

/// Run the 15-minute sweep at `t` (and whatever else is due then).
async fn sweep(g: &G, t: DateTime<Utc>) {
    api::sales_jobs::ensure_periodic(&g.h.state, &api::sales_jobs::periodic(), t)
        .await
        .unwrap();
    run_at(g, t).await;
}

async fn move_to(r: &R, at: DateTime<Utc>) {
    let res =
        r.g.req(
            Method::PATCH,
            &format!("/api/sales/meetings/{}", r.meeting),
            &r.rep,
            None,
            Some(json!({ "at": at })),
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
}

async fn the_schedule(g: &G, session: &str) -> Value {
    let res = g
        .req(
            Method::GET,
            "/api/sales/settings/meeting-reminders",
            session,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    body_json(res).await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reminder_switched_off_and_on_again_still_goes(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    let lead = r.g.h.session_for(r.g.w.lead).await;
    let on = the_schedule(&r.g, &lead).await["reminders"].clone();
    let mut off = on.clone();
    off[0]["on"] = json!(false);
    assert_eq!(put_schedule(&r.g, &lead, off).await.0, StatusCode::OK);
    assert_eq!(rows(&r.g).await.len(), 4);
    assert_eq!(put_schedule(&r.g, &lead, on).await.0, StatusCode::OK);
    assert_eq!(rows(&r.g).await.len(), 6);
    run_at(&r.g, three_days_before()).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    assert_eq!(mails(&r.g).len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_moved_close_and_back_again_keeps_all_its_reminders(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    // Tomorrow: three days before has passed, so that reminder is dropped.
    move_to(&r, utc(23, 9, 30)).await;
    assert_eq!(rows(&r.g).await.len(), 4);
    move_to(&r, meeting_at()).await;
    assert_eq!(rows(&r.g).await.len(), 6);
    run_at(&r.g, three_days_before()).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    assert_eq!(mails(&r.g).len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_moved_to_before_a_sent_reminder_does_not_send_it_again(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    run_at(&r.g, three_days_before()).await;
    // Now on the 27th: its "3 days before" would have been on the 24th.
    move_to(&r, utc(27, 9, 30)).await;
    for t in [utc(27, 3, 30), utc(27, 8, 30), an_hour_before()] {
        run_at(&r.g, t).await;
    }
    assert_eq!(r.g.h.wa.named_templates().len(), 3);
    assert_eq!(mails(&r.g).len(), 3);
    assert!(mails(&r.g)[1].body_text.contains("today at 3:00 pm IST"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_meeting_moved_later_reminds_again_for_the_new_day(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    run_at(&r.g, three_days_before()).await;
    move_to(&r, Utc.with_ymd_and_hms(2027, 1, 5, 9, 30, 0).unwrap()).await;
    run_at(&r.g, Utc.with_ymd_and_hms(2027, 1, 2, 4, 30, 0).unwrap()).await;
    let wa = r.g.h.wa.named_templates();
    assert_eq!(wa.len(), 2);
    assert_eq!(wa[1].3[1].value, "Tuesday, 5 January at 3:00 pm IST");
    assert_eq!(mails(&r.g).len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_time_changed_after_booking_is_the_one_used(pool: PgPool) {
    let r = booked(pool).await;
    let lead = r.g.h.session_for(r.g.w.lead).await;
    let mut list = the_schedule(&r.g, &lead).await["reminders"].clone();
    list[0]["when"]["time"] = json!("16:00");
    assert_eq!(
        put_schedule(&r.g, &lead, list.clone()).await.0,
        StatusCode::OK
    );
    run_at(&r.g, three_days_before()).await;
    assert!(mails(&r.g).is_empty(), "not at the old time");
    run_at(&r.g, utc(26, 10, 30)).await;
    assert_eq!(mails(&r.g).len(), 1);
    // Changed again after it went: the same meeting is not reminded of twice.
    list[0]["when"]["time"] = json!("20:00");
    assert_eq!(put_schedule(&r.g, &lead, list).await.0, StatusCode::OK);
    run_at(&r.g, utc(26, 14, 30)).await;
    assert_eq!(mails(&r.g).len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_booking_follows_the_managers_schedule(pool: PgPool) {
    let g = g_harness(pool).await;
    g.h.clock.set(booked_on());
    let lead = g.h.session_for(g.w.lead).await;
    let one = json!([{ "id": "two-days", "when": { "unit": "days", "days": 2, "time": "11:00" },
                       "whatsapp": false, "email": true, "on": true }]);
    assert_eq!(put_schedule(&g, &lead, one).await.0, StatusCode::OK);
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    let rep = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    book(&g, &rep, anita, meeting_at()).await;
    let got = rows(&g).await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0].0.as_str(), got[0].2), ("two-days", utc(27, 5, 30)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_cancelled_meeting_booked_again_reminds_once(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    let res =
        r.g.req(
            Method::DELETE,
            &format!("/api/sales/meetings/{}", r.meeting),
            &r.rep,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    book(&r.g, &r.rep, r.anita, meeting_at()).await;
    let all = rows(&r.g).await;
    let count = |s: &str| all.iter().filter(|x| x.3 == s).count();
    assert_eq!((count("pending"), count("cancelled")), (6, 6));
    run_at(&r.g, three_days_before()).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    assert_eq!(mails(&r.g).len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_sweep_run_again_and_again_adds_and_revives_nothing(pool: PgPool) {
    let r = booked(pool).await;
    let lead = r.g.h.session_for(r.g.w.lead).await;
    let id: uuid::Uuid = sqlx::query_scalar(
        "select id from app.sales_meeting_reminders \
         where reminder_key = 'shortly-before' and channel = 'whatsapp'",
    )
    .fetch_one(&r.g.h.db.admin)
    .await
    .unwrap();
    let uri = format!("/api/sales/meetings/{}/reminders/{id}", r.meeting);
    let res = r.g.req(Method::DELETE, &uri, &lead, None, None).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    for quarter in 1..=3 {
        sweep(&r.g, booked_on() + Duration::minutes(15 * quarter)).await;
    }
    let all = rows(&r.g).await;
    assert_eq!(all.len(), 6);
    assert_eq!(
        states(&all).iter().filter(|s| **s == "cancelled").count(),
        1
    );
    let jobs =
        r.g.count("select count(*) from app.sales_jobs where kind = 'meeting.send_reminder'")
            .await;
    assert_eq!(jobs, 6);
}

// ---------------------------------------------------------------------------------------------
// What cannot be sent, and why
// ---------------------------------------------------------------------------------------------

async fn sql(g: &G, statement: &str) {
    sqlx::query(statement).execute(&g.h.db.admin).await.unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_with_no_phone_still_gets_the_email(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    sql(&r.g, "delete from app.sales_phones").await;
    run_at(&r.g, three_days_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty());
    assert_eq!(mails(&r.g).len(), 1);
    assert_eq!(
        reasons(&r.g, "skipped").await,
        ["the lead has no phone number"]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_missing_or_bounced_address_is_said_on_the_activity(pool: PgPool) {
    let r = booked(pool).await;
    sql(&r.g, "update app.sales_people set email = null").await;
    run_at(&r.g, three_days_before()).await;
    sqlx::query("update app.sales_people set email = $1, email_bounced = true")
        .bind(ANITA)
        .execute(&r.g.h.db.admin)
        .await
        .unwrap();
    run_at(&r.g, on_the_day()).await;
    assert!(mails(&r.g).is_empty());
    let said = activity(&r.g, r.anita).await;
    assert_eq!(
        said,
        [
            "Meeting reminder not sent by email (the lead has no email address)",
            "Meeting reminder not sent by email (their email address bounced)"
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_bad_email_template_sends_nothing(pool: PgPool) {
    let r = booked(pool).await;
    let template = "update app.sales_email_templates set body = ";
    sql(
        &r.g,
        &format!("{template}'Hi {{{{designation}}}}' where name = 'Meeting reminder'"),
    )
    .await;
    run_at(&r.g, three_days_before()).await;
    sql(
        &r.g,
        &format!("{template}'[join](meet.example)' where name = 'Meeting reminder'"),
    )
    .await;
    run_at(&r.g, on_the_day()).await;
    sql(
        &r.g,
        "update app.sales_email_templates set active = false where name = 'Meeting reminder'",
    )
    .await;
    run_at(&r.g, an_hour_before()).await;
    assert!(mails(&r.g).is_empty());
    assert_eq!(
        reasons(&r.g, "failed").await,
        [
            "its email template has {{designation}} with nothing to fill it",
            "its email template has a broken link"
        ]
    );
    assert_eq!(
        reasons(&r.g, "skipped").await,
        [
            // The three WhatsApp ones wait for Meta.
            "the WhatsApp template meeting_reminder is not approved yet",
            "the WhatsApp template meeting_reminder is not approved yet",
            "the email template Meeting reminder is switched off",
            "the WhatsApp template meeting_reminder is not approved yet",
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn gmail_not_answering_is_tried_four_times_then_fails_once(pool: PgPool) {
    let r = booked(pool).await;
    sql(
        &r.g,
        "delete from app.sales_meeting_reminders where channel = 'whatsapp'",
    )
    .await;
    r.g.mail.fail_sends(true);
    let mut t = three_days_before();
    for wait in [0, 1, 3, 10] {
        t += Duration::minutes(wait);
        run_at(&r.g, t).await;
    }
    assert_eq!(reasons(&r.g, "failed").await, ["Gmail did not answer"]);
    assert_eq!(activity(&r.g, r.anita).await.len(), 1);
    // Gmail back: the failed one is not sent late.
    r.g.mail.fail_sends(false);
    run_at(&r.g, t + Duration::hours(1)).await;
    assert!(mails(&r.g).is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_run_that_died_while_sending_is_never_repeated(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    sql(
        &r.g,
        "update app.sales_meeting_reminders set state = 'sending' where reminder_key = 'days-before'",
    )
    .await;
    run_at(&r.g, three_days_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty() && mails(&r.g).is_empty());
    assert_eq!(
        reasons(&r.g, "failed").await,
        ["it may or may not have gone out, so it was not sent again"; 2]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reminder_run_after_the_meeting_started_is_not_sent(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    // The server was down until after the meeting.
    run_at(&r.g, meeting_at()).await;
    assert!(r.g.h.wa.named_templates().is_empty() && mails(&r.g).is_empty());
    assert_eq!(
        reasons(&r.g, "skipped").await,
        ["the meeting had already started"; 6]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_template_switched_off_again_stops_the_ones_still_to_come(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    run_at(&r.g, three_days_before()).await;
    sql(
        &r.g,
        "update app.sales_wa_templates set active = false where name like 'meeting_reminder%'",
    )
    .await;
    run_at(&r.g, on_the_day()).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    // Switched on again: the skipped one is not sent late, the next one goes.
    approve(&r.g).await;
    run_at(&r.g, on_the_day() + Duration::minutes(20)).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 1);
    run_at(&r.g, an_hour_before()).await;
    assert_eq!(r.g.h.wa.named_templates().len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_settings_say_the_whatsapp_state_and_refuse_bad_schedules(pool: PgPool) {
    let r = booked(pool).await;
    let lead = r.g.h.session_for(r.g.w.lead).await;
    approve(&r.g).await;
    assert_eq!(the_schedule(&r.g, &lead).await["whatsapp"], "ready");
    sql(
        &r.g,
        "delete from app.sales_wa_templates where name = 'meeting_reminder_no_link'",
    )
    .await;
    assert_eq!(the_schedule(&r.g, &lead).await["whatsapp"], "missing");

    let one = |id: &str| {
        json!({ "id": id, "when": { "unit": "minutes", "minutes": 30 },
                "whatsapp": true, "email": true, "on": true })
    };
    let many: Vec<Value> = (0..11).map(|n| one(&format!("r{n}"))).collect();
    let mut unknown = one("a");
    unknown["email_template_id"] = json!(uuid::Uuid::now_v7());
    for (list, error) in [
        (json!(many), "too_many_reminders"),
        (json!([one("a"), one("a")]), "bad_reminder_id"),
        (json!([unknown]), "unknown_template"),
    ] {
        let (status, body) = put_schedule(&r.g, &lead, list).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"], error, "{body}");
    }
    assert_eq!(rows(&r.g).await.len(), 6, "a refusal changes nothing");
    // No reminders at all is allowed, and takes the ones still to go with it.
    let (status, body) = put_schedule(&r.g, &lead, json!([])).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(rows(&r.g).await.is_empty());
    let res =
        r.g.req(
            Method::GET,
            "/api/sales/settings/meeting-reminders",
            &r.rep,
            None,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

// ---------------------------------------------------------------------------------------------
// Markets (22 Dec 2026): a reminder's template is for both markets
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reminder_template_of_the_other_market_is_not_sent_and_says_why(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    // Anita is an International lead; the reminder templates were made India's only.
    sql(&r.g, "update app.sales_people set market = 'international'").await;
    sql(
        &r.g,
        "update app.sales_wa_templates set market = 'india' where name like 'meeting_reminder%'",
    )
    .await;
    sql(
        &r.g,
        "update app.sales_email_templates set market = 'india' where name = 'Meeting reminder'",
    )
    .await;
    run_at(&r.g, three_days_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty());
    assert!(mails(&r.g).is_empty());
    let mut said = activity(&r.g, r.anita).await;
    said.sort();
    assert_eq!(
        said,
        [
            "Meeting reminder not sent by email (the email template Meeting reminder is for India leads only)",
            "Meeting reminder not sent on WhatsApp (the WhatsApp template meeting_reminder is for India leads only)",
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reminder_and_follow_up_templates_must_be_for_both_markets(pool: PgPool) {
    let r = booked(pool).await;
    let lead = r.g.h.session_for(r.g.w.lead).await;
    // A newly chosen email template for India only: refused.
    sql(
        &r.g,
        "update app.sales_email_templates set market = 'india' where name = 'Brochure'",
    )
    .await;
    let id_of = |name: &'static str| {
        let db = r.g.h.db.admin.clone();
        async move {
            sqlx::query_scalar::<_, uuid::Uuid>(
                "select id from app.sales_email_templates where name = $1",
            )
            .bind(name)
            .fetch_one(&db)
            .await
            .unwrap()
        }
    };
    let with = |id: uuid::Uuid| {
        json!([{ "id": "two-days", "when": { "unit": "days", "days": 2, "time": "11:00" },
                 "whatsapp": false, "email": true, "on": true, "email_template_id": id }])
    };
    let brochure = id_of("Brochure").await;
    let (status, body) = put_schedule(&r.g, &lead, with(brochure)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "template_must_be_both", "{body}");
    sql(
        &r.g,
        "update app.sales_email_templates set market = 'both' where name = 'Brochure'",
    )
    .await;
    let (status, body) = put_schedule(&r.g, &lead, with(brochure)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // The template a reminder already uses is not checked again (it was narrowed before the
    // rule): saving the schedule never fails on it.
    sql(
        &r.g,
        "update app.sales_email_templates set market = 'india' where name = 'Brochure'",
    )
    .await;
    let (status, body) = put_schedule(&r.g, &lead, with(brochure)).await;
    assert_eq!(status, StatusCode::OK, "{body}");

    // The WhatsApp after an email with files goes to any lead: a new choice must be Both.
    sql(
        &r.g,
        "update app.sales_wa_templates set market = 'international' where name = 'intro'",
    )
    .await;
    let follow_ups = |template: &str| json!({ "later_today_hours": 3, "whatsapp_template": template, "closer_id": null });
    let res =
        r.g.req(
            Method::PUT,
            "/api/sales/settings/follow-ups",
            &lead,
            None,
            Some(follow_ups("intro")),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "template_must_be_both");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reminder_template_counts_as_in_use_only_while_its_channel_is_on(pool: PgPool) {
    let r = booked(pool).await;
    let lead = r.g.h.session_for(r.g.w.lead).await;
    let id: uuid::Uuid = sqlx::query_scalar(
        "select id from app.sales_email_templates where name = 'Meeting reminder'",
    )
    .fetch_one(&r.g.h.db.admin)
    .await
    .unwrap();
    let narrow = |market: &str| {
        json!({ "templates": [{ "id": id, "name": "Meeting reminder", "subject": "Our meeting",
                                "body": "Hi", "market": market }] })
    };
    // Every reminder goes by email: the template stays for both markets.
    let res =
        r.g.req(
            Method::PUT,
            "/api/sales/email/templates",
            &lead,
            None,
            Some(narrow("india")),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "template_in_use");
    // Email switched off on the one reminder: it may be narrowed.
    let off = json!([{ "id": "two-days", "when": { "unit": "days", "days": 2, "time": "11:00" },
                       "whatsapp": true, "email": false, "on": true }]);
    let (status, body) = put_schedule(&r.g, &lead, off).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let res =
        r.g.req(
            Method::PUT,
            "/api/sales/email/templates",
            &lead,
            None,
            Some(narrow("india")),
        )
        .await;
    let st = res.status();
    assert_eq!(st, StatusCode::OK, "{}", body_json(res).await);
    // A reminder by email with no template chosen falls back to it: refused.
    let usual = json!([{ "id": "two-days", "when": { "unit": "days", "days": 2, "time": "11:00" },
                         "whatsapp": false, "email": true, "on": true, "email_template_id": null }]);
    let (status, body) = put_schedule(&r.g, &lead, usual).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"], "template_must_be_both", "{body}");
}

// ---------------------------------------------------------------------------------------------
// Round 6, area 3: 131050 at once opts the lead out (B18); Gmail's daily sending limit.
// ---------------------------------------------------------------------------------------------

/// Round 6 (3.7, B18): Meta refusing a WhatsApp reminder at once with 131050 ("this person
/// stopped marketing messages from you") opts the lead out of WhatsApp, with one history line;
/// the next WhatsApp reminder is not sent.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reminder_refused_with_131050_opts_the_lead_out(pool: PgPool) {
    use domain::sales::chat::refusal::{STOPPED_MARKETING, refusal_message};
    let r = booked(pool).await;
    approve(&r.g).await;
    sql(
        &r.g,
        "delete from app.sales_meeting_reminders where channel = 'email'",
    )
    .await;
    r.g.h.wa.refuse_next(FakeRefusal::Rejected(
        "whatsapp http 400, meta error 131050/0".into(),
    ));
    run_at(&r.g, three_days_before()).await;
    assert!(r.g.h.wa.named_templates().is_empty());
    assert_eq!(
        reasons(&r.g, "failed").await,
        [refusal_message(Some(131050))]
    );
    let opted: bool =
        sqlx::query_scalar("select whatsapp_opt_out from app.sales_people where id = $1")
            .bind(r.anita.as_uuid())
            .fetch_one(&r.g.h.db.admin)
            .await
            .unwrap();
    assert!(opted, "opted out of WhatsApp");
    let lines: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_timeline where person_id = $1 and summary = $2",
    )
    .bind(r.anita.as_uuid())
    .bind(STOPPED_MARKETING)
    .fetch_one(&r.g.h.db.admin)
    .await
    .unwrap();
    assert_eq!(lines, 1);
    // The next one is not sent: the lead opted out.
    run_at(&r.g, on_the_day()).await;
    assert!(r.g.h.wa.named_templates().is_empty());
    assert!(
        reasons(&r.g, "skipped")
            .await
            .contains(&"the lead has opted out of WhatsApp".to_string())
    );
    assert_eq!(replied_flags(&r.g).await, 0);
}

/// Round 7 (4.10, tc #12): Meta's 131050 "failed" status for a WhatsApp reminder that reaches us
/// before the reminder job has saved the send's id is parked; saving it fails the reminder and
/// opts out everyone with the number (another rep's lead too), one history line each.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_131050_that_arrives_before_the_reminder_is_saved_opts_out(pool: PgPool) {
    use axum::body::Body;
    use axum::http::{Request, header};
    use domain::sales::chat::refusal::STOPPED_MARKETING;
    use hmac::{Hmac, Mac};
    const SECRET: &str = "meta-app-secret";
    let g = super::google_connect::g_harness_with(pool, |c| {
        c.whatsapp_app_secret = SECRET.into();
    })
    .await;
    g.h.clock.set(booked_on());
    let anita = g.person(g.w.rep_a, "Anita Rao", Some(ANITA)).await;
    // Another rep's lead with the same number.
    let other = g.person(g.w.rep_b, "Anita R", None).await;
    let rep = g.connected(g.w.rep_a, "ravi@xperie.nz").await;
    book(&g, &rep, anita, meeting_at()).await;
    approve(&g).await;
    sql(
        &g,
        "delete from app.sales_meeting_reminders where channel = 'email'",
    )
    .await;
    // Meta is quicker than we are: the reminder's send will be "fake-wa-1".
    let failed = json!({"entry": [{"changes": [{"value": {"statuses": [
        {"id": "fake-wa-1", "status": "failed", "errors": [{"code": 131050}]}]}}]}]});
    let bytes = failed.to_string().into_bytes();
    let mut mac = Hmac::<sha2::Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(&bytes);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let req = Request::post("/api/hooks/whatsapp")
        .header(header::CONTENT_TYPE, "application/json")
        .header("x-hub-signature-256", format!("sha256={hex}"))
        .body(Body::from(bytes))
        .unwrap();
    assert_eq!(g.h.send(req).await.status(), StatusCode::OK);
    run_at(&g, three_days_before()).await;
    assert_eq!(g.h.wa.named_templates().len(), 1, "sent once");
    assert_eq!(rows(&g).await.iter().filter(|r| r.3 == "failed").count(), 1);
    for p in [anita, other] {
        let opted: bool =
            sqlx::query_scalar("select whatsapp_opt_out from app.sales_people where id = $1")
                .bind(p.as_uuid())
                .fetch_one(&g.h.db.admin)
                .await
                .unwrap();
        assert!(opted, "{p} opted out of WhatsApp");
        let lines: i64 = sqlx::query_scalar(
            "select count(*) from app.sales_timeline where person_id = $1 and summary = $2",
        )
        .bind(p.as_uuid())
        .bind(STOPPED_MARKETING)
        .fetch_one(&g.h.db.admin)
        .await
        .unwrap();
        assert_eq!(lines, 1, "{p}");
    }
    // The next WhatsApp reminder is not sent.
    run_at(&g, on_the_day()).await;
    assert_eq!(g.h.wa.named_templates().len(), 1);
}

/// Round 6 (3.7): another refusal at once opts nobody out.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reminder_refused_otherwise_opts_nobody_out(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    r.g.h.wa.refuse_next(FakeRefusal::Rejected(
        "whatsapp http 400, meta error 131026/0".into(),
    ));
    run_at(&r.g, three_days_before()).await;
    let opted: bool =
        sqlx::query_scalar("select whatsapp_opt_out from app.sales_people where id = $1")
            .bind(r.anita.as_uuid())
            .fetch_one(&r.g.h.db.admin)
            .await
            .unwrap();
    assert!(!opted);
}

/// Round 6 (3.5): Gmail's daily sending limit for the rep's account fails the email reminder in
/// those words at once: no retries, which could not help within the hour.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn gmails_sending_limit_fails_the_reminder_at_once_and_says_so(pool: PgPool) {
    let r = booked(pool).await;
    sql(
        &r.g,
        "delete from app.sales_meeting_reminders where channel = 'whatsapp'",
    )
    .await;
    r.g.mail
        .refuse_next_send(providers::gmail::MailError::Unavailable(
            providers::gmail::MAIL_LIMIT.into(),
        ));
    run_at(&r.g, three_days_before()).await;
    assert!(mails(&r.g).is_empty());
    assert_eq!(
        reasons(&r.g, "failed").await,
        [api::sales_jobs::reminders::mail_limit_reason("Ravi Rep")]
    );
    let lines = activity(&r.g, r.anita).await;
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains("daily sending limit"), "{lines:?}");
}
