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
    assert!(keys.contains(&prefix), "{keys:?}");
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
async fn a_disconnected_google_fails_into_the_inbox(pool: PgPool) {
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
    let preview: Option<String> = sqlx::query_scalar(
        "select needs_preview from app.sales_people where id = $1 and needs_email_at is not null",
    )
    .bind(r.anita.as_uuid())
    .fetch_one(&r.g.h.db.admin)
    .await
    .unwrap();
    assert!(
        preview
            .unwrap()
            .starts_with("Meeting reminder not sent by email"),
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn whatsapp_not_answering_is_tried_again_and_a_refusal_is_not(pool: PgPool) {
    let r = booked(pool).await;
    approve(&r.g).await;
    r.g.h
        .wa
        .refuse_next(FakeRefusal::Unavailable("timeout".into()));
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
    let waiting: i64 =
        r.g.count("select count(*) from app.sales_people where needs_whatsapp_at is not null")
            .await;
    assert_eq!(waiting, 1);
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
async fn a_delivery_meta_reports_failed_later_waits_in_the_inbox(pool: PgPool) {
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
    let waiting =
        r.g.count("select count(*) from app.sales_people where needs_whatsapp_at is not null")
            .await;
    assert_eq!(waiting, 1);
}
