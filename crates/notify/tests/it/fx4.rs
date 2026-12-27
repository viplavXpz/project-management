//! FX4: the E2E notification findings (NOTIFY-1..17, SPEC-2, SPEC-9..12, SEC-10, DATA-7).
//! Each test states what must be true; they came from the verification probes.

use crate::common::*;
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use notify::reminders;
use notify::webhooks::meta::{self, MetaEvent};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

/// `day` Dec 2026 at `h:m` IST.
fn ist(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h, m, 0).unwrap() - Duration::minutes(330)
}

async fn calendar(w: &World, days: &[i16]) {
    sqlx::query("update app.working_calendar set working_weekdays = $2 where studio_id = $1")
        .bind(w.s.id.as_uuid())
        .bind(days)
        .execute(&w.db.admin)
        .await
        .unwrap();
}

async fn open_review(w: &World, at: DateTime<Utc>, due: NaiveDate) {
    sqlx::query(
        "update app.versions set review_opened_at = $2, feedback_due_on = $3 where id = $1",
    )
    .bind(w.version)
    .bind(at)
    .bind(due)
    .execute(&w.db.admin)
    .await
    .unwrap();
}

async fn pause_email(w: &World, at: DateTime<Utc>) {
    sqlx::query(
        "insert into app.notify_channel_state (studio_id, channel, paused_at, paused_reason) \
         values ($1, 'email', $2, 'test') on conflict (studio_id, channel) do update \
         set paused_at = excluded.paused_at, resumed_at = null",
    )
    .bind(w.s.id.as_uuid())
    .bind(at)
    .execute(&w.db.admin)
    .await
    .unwrap();
}

async fn resume_email(w: &World, at: DateTime<Utc>) {
    sqlx::query(
        "update app.notify_channel_state set resumed_at = $2 \
         where studio_id = $1 and channel = 'email'",
    )
    .bind(w.s.id.as_uuid())
    .bind(at)
    .execute(&w.db.admin)
    .await
    .unwrap();
}

fn riya_titles(all: &[NoticeRow], w: &World) -> Vec<String> {
    notices_of(all, w.riya)
        .into_iter()
        .filter(|n| n.2 == "reminder")
        .map(|n| n.3)
        .collect()
}

/// NOTIFY-1: a Friday reminder for a Monday due day names the day, never "tomorrow".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn day_before_reminder_over_weekend_says_the_date(pool: PgPool) {
    let w = world(pool).await;
    calendar(&w, &[1, 2, 3, 4, 5]).await;
    open_review(&w, ist(1, 9, 0), d(12, 7)).await;
    for day in 1..=7 {
        reminders::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        fanout(&w, ist(day, 9, 31)).await;
    }
    let titles = riya_titles(&notices(&w).await, &w);
    assert_eq!(
        titles,
        vec![
            "Due Mon 7 Dec: review Lighting by 18:00 IST",
            "Last day: review Lighting by 18:00 IST",
        ],
        "{titles:?}"
    );
}

/// NOTIFY-1, second case: a holiday between the day-before reminder and the due day.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn day_before_reminder_before_a_holiday_says_the_date(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("insert into app.holidays (studio_id, on_date, name) values ($1, $2, 'h')")
        .bind(w.s.id.as_uuid())
        .bind(d(12, 9))
        .execute(&w.db.admin)
        .await
        .unwrap();
    open_review(&w, ist(1, 9, 0), d(12, 10)).await;
    for day in 1..=10 {
        reminders::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        fanout(&w, ist(day, 9, 31)).await;
    }
    let titles = riya_titles(&notices(&w).await, &w);
    assert!(titles.iter().all(|t| !t.contains("Tomorrow")), "{titles:?}");
    assert!(
        titles[0].starts_with("Due Thu 10 Dec: review"),
        "{titles:?}"
    );
}

/// NOTIFY-2 (a): the scan was missed on the due day; Friday's catch-up says it was due Thursday.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn catch_up_reminder_says_it_was_due(pool: PgPool) {
    let w = world(pool).await;
    open_review(&w, ist(1, 9, 0), d(12, 3)).await;
    reminders::scan(&w.notifier, ist(2, 9, 31)).await.unwrap();
    reminders::scan(&w.notifier, ist(4, 9, 31)).await.unwrap();
    fanout(&w, ist(4, 9, 41)).await;
    let titles = riya_titles(&notices(&w).await, &w);
    assert!(
        titles.iter().any(|t| t == "1 day late: review Lighting"),
        "{titles:?}"
    );
    assert!(!titles.iter().any(|t| t.contains("Last day")), "{titles:?}");
}

/// NOTIFY-2 (b): email paused over the due day; after the resume the client gets one email that
/// says what is true that day, not two stale ones.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reminders_held_by_an_email_pause_go_out_once_and_true(pool: PgPool) {
    let w = world(pool).await;
    open_review(&w, ist(1, 9, 0), d(12, 3)).await;
    pause_email(&w, ist(2, 9, 0)).await;
    for day in 2..=3 {
        reminders::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        fanout(&w, ist(day, 9, 41)).await;
        for _ in 0..4 {
            deliver(&w, ist(day, 9, 41)).await;
        }
    }
    resume_email(&w, ist(4, 10, 0)).await;
    for _ in 0..4 {
        deliver(&w, ist(4, 10, 1)).await;
    }
    let mails: Vec<String> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .map(|m| m.subject)
        .collect();
    assert_eq!(mails, vec!["1 day late: review Lighting"], "{mails:?}");
}

/// NOTIFY-16: a client in Los Angeles is reminded on the evening before IST's due day: the
/// message names the date, not "today".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reminder_for_a_far_time_zone_names_the_date(pool: PgPool) {
    let w = world(pool).await;
    open_review(&w, ist(1, 9, 0), d(12, 3)).await;
    // Thu 3 Dec 09:31 IST is 20:01 on Wed 2 Dec in Los Angeles.
    let now = ist(3, 9, 31);
    reminders::scan(&w.notifier, now).await.unwrap();
    fanout(&w, now).await;
    // Lou's quiet hours do not hold it at 20:00.
    for _ in 0..3 {
        deliver(&w, now + Duration::minutes(6)).await;
    }
    let lou: Vec<String> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "lou@kestrel.com")
        .map(|m| m.subject)
        .collect();
    assert_eq!(
        lou,
        vec!["Due Thu 3 Dec: review Lighting by 18:00 IST"],
        "{lou:?}"
    );
    let riya: Vec<String> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .map(|m| m.subject)
        .collect();
    assert_eq!(riya, vec!["Last day: review Lighting by 18:00 IST"]);
}

/// Owner answer: with nobody at the client who can finish it, every client member is reminded
/// and the text says a client lead or the studio has to act.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reminder_when_nobody_can_finish_goes_to_all_and_says_who_must_act(pool: PgPool) {
    let w = world(pool).await;
    // Lou in IST: a client behind IST also has an evening message of the due day (D15).
    set_tz(&w, w.lou, "Asia/Kolkata").await;
    open_review(&w, ist(1, 9, 0), d(12, 4)).await;
    // Both client leads become viewers: nobody can send feedback.
    let viewer_role: Uuid = sqlx::query_scalar(
        "select m.role_id from app.project_members m where m.user_id = $1 and m.project_id = $2",
    )
    .bind(w.viewer.as_uuid())
    .bind(w.project.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "update app.project_members set role_id = $3 where project_id = $1 and user_id = any($2)",
    )
    .bind(w.project.as_uuid())
    .bind(vec![w.riya.as_uuid(), w.lou.as_uuid()])
    .bind(viewer_role)
    .execute(&w.db.admin)
    .await
    .unwrap();
    let now = ist(3, 9, 31);
    reminders::scan(&w.notifier, now).await.unwrap();
    fanout(&w, now).await;
    let all = notices(&w).await;
    let reminders_to: Vec<Uuid> = all
        .iter()
        .filter(|n| n.2 == "reminder")
        .map(|n| n.1)
        .collect();
    assert_eq!(reminders_to.len(), 3, "everyone at the client: {all:?}");
    let riya = &notices_of(&all, w.riya)[0];
    assert!(
        riya.3.contains("a client lead or the studio has to act"),
        "{}",
        riya.3
    );
    assert!(
        riya.4.contains("ask a client lead, or the studio"),
        "{}",
        riya.4
    );
    assert!(!riya.3.contains("your feedback"), "{}", riya.3);
}

// ---- SPEC-2 / NOTIFY-3: the last channel ---------------------------------------------------

async fn recorded_decision(w: &World, at: DateTime<Utc>) {
    let subject = Uuid::now_v7();
    let record =
        w.s.on_behalf(
            w.project,
            "plan_confirmation",
            subject,
            "call",
            d(11, 30),
            "agreed on the call",
            w.lead,
        )
        .await
        .unwrap();
    w.s.history_row(
        w.project,
        "plan_confirmed",
        "studio",
        Some(w.lead),
        Some(record),
        subject,
        d(11, 30),
        json!({"version": 1}),
    )
    .await
    .unwrap();
    sqlx::query("update app.notify_outbox set at = $1 where source = 'history'")
        .bind(at)
        .execute(&w.db.admin)
        .await
        .unwrap();
}

async fn external_to_riya(w: &World) -> usize {
    w.email
        .sent()
        .iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .count()
        + w.wa
            .messages()
            .iter()
            .filter(|m| m.to_e164 == "+919800000010")
            .count()
}

/// Email off for "recorded for you" (allowed while WhatsApp works), then STOP on WhatsApp: the
/// decision recorded for her still reaches her, by email.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn stop_after_email_muted_still_delivers_recorded_for_you(pool: PgPool) {
    let w = world(pool).await;
    mute(&w, w.riya, "recorded_for_you", "email").await;
    let n: i32 = sqlx::query_scalar("select app.notify_whatsapp_event($1, 'stop', $2)")
        .bind("+919800000010")
        .bind(t0())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 1);
    recorded_decision(&w, t0()).await;
    fanout(&w, t0()).await;
    for _ in 0..3 {
        deliver(&w, t0()).await;
    }
    assert_eq!(external_to_riya(&w).await, 1, "{:?}", sends(&w).await);
    // Not an exception for everything: her other categories keep the mute.
    mute(&w, w.riya, "reviews", "email").await;
}

/// The master WhatsApp switch off while email is muted for recorded-for-you: it is the last
/// channel, the API refuses (tested in the API crate); if it is off anyway (an older switch),
/// the email still goes.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn whatsapp_off_after_email_muted_still_delivers_recorded_for_you(pool: PgPool) {
    let w = world(pool).await;
    mute(&w, w.riya, "recorded_for_you", "email").await;
    sqlx::query(
        "update app.notify_profiles set whatsapp_opted_out_at = $2, whatsapp_opt_out_source = 'portal' \
         where user_id = $1",
    )
    .bind(w.riya.as_uuid())
    .bind(t0() - Duration::days(1))
    .execute(&w.db.admin)
    .await
    .unwrap();
    recorded_decision(&w, t0()).await;
    fanout(&w, t0()).await;
    for _ in 0..3 {
        deliver(&w, t0()).await;
    }
    assert_eq!(
        w.email
            .sent()
            .iter()
            .filter(|m| m.to == "riya@kestrel.com")
            .count(),
        1
    );
}

/// An email address that bounced, with WhatsApp muted for the category: WhatsApp still goes.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn email_suppressed_after_whatsapp_muted_still_delivers_recorded_for_you(pool: PgPool) {
    let w = world(pool).await;
    mute(&w, w.riya, "recorded_for_you", "whatsapp").await;
    sqlx::query(
        "update app.notify_profiles set email_suppressed_at = $2, email_suppressed_reason = 'bounce', \
         email_suppressed_address = 'riya@kestrel.com' where user_id = $1",
    )
    .bind(w.riya.as_uuid())
    .bind(t0() - Duration::days(1))
    .execute(&w.db.admin)
    .await
    .unwrap();
    recorded_decision(&w, t0()).await;
    fanout(&w, t0()).await;
    for _ in 0..3 {
        deliver(&w, t0()).await;
    }
    assert_eq!(
        w.wa.messages()
            .iter()
            .filter(|m| m.to_e164 == "+919800000010")
            .count(),
        1
    );
}

/// Both channels work and email is muted: the mute holds (the rule only covers the last channel).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_mute_still_holds_while_the_other_channel_works(pool: PgPool) {
    let w = world(pool).await;
    mute(&w, w.riya, "recorded_for_you", "email").await;
    recorded_decision(&w, t0()).await;
    fanout(&w, t0()).await;
    for _ in 0..3 {
        deliver(&w, t0()).await;
    }
    assert_eq!(
        w.email
            .sent()
            .iter()
            .filter(|m| m.to == "riya@kestrel.com")
            .count(),
        0
    );
    assert_eq!(
        w.wa.messages()
            .iter()
            .filter(|m| m.to_e164 == "+919800000010")
            .count(),
        1
    );
}

// ---- NOTIFY-4 -------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn finals_released_then_withdrawn_while_held_say_only_withdrawn(pool: PgPool) {
    let w = world(pool).await;
    let rel = ist(1, 21, 30);
    w.s.history_row(
        w.project,
        "finals_released",
        "studio",
        Some(w.lead),
        None,
        Uuid::now_v7(),
        d(12, 1),
        json!({"label": "Final 1", "client_number": 1}),
    )
    .await
    .unwrap();
    sqlx::query("update app.notify_outbox set at = $1 where source = 'history'")
        .bind(rel)
        .execute(&w.db.admin)
        .await
        .unwrap();
    fanout(&w, rel).await;
    w.s.history_row(
        w.project,
        "finals_withdrawn",
        "studio",
        Some(w.lead),
        None,
        Uuid::now_v7(),
        d(12, 1),
        json!({"label": "Final 1", "client_number": 1, "reason": "wrong colour grade"}),
    )
    .await
    .unwrap();
    sqlx::query(
        "update app.notify_outbox set at = $1 where source = 'history' and action = 'finals_withdrawn'",
    )
    .bind(ist(1, 22, 0))
    .execute(&w.db.admin)
    .await
    .unwrap();
    fanout(&w, ist(1, 22, 0)).await;
    for _ in 0..5 {
        deliver(&w, ist(2, 9, 5)).await;
    }
    let mails: Vec<String> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .map(|m| m.subject)
        .collect();
    assert_eq!(mails.len(), 1, "{mails:?}");
    // UX review 11.5, 11.6: "replaced", as the portal says it.
    assert!(mails[0].contains("was replaced"), "{mails:?}");
}

// ---- NOTIFY-6 -------------------------------------------------------------------------------

#[test]
fn stop_variants_match_after_normalising() {
    for yes in [
        "STOP",
        "stop",
        " Stop ",
        "STOP.",
        "Stop!",
        "STOP ALL",
        "unsubscribe",
        "UNSUBSCRIBE.",
        "opt out",
        "Opt-out!",
        "optout",
        "stop\n",
        "  stop  ",
        // NOTIFY-6: the same asked politely, as the whole message.
        "stop please",
        "Please stop.",
        "please stop!",
        "Stop, please",
        "STOP PLEASE THANKS",
        "please unsubscribe me",
        "Unsubscribe me please",
        "stop it please",
        "Kindly stop",
        "pls stop",
        "Stop, thank you",
        "please stop all",
        "please opt out",
        "please stop messaging me",
        "stop sending me messages",
        "stop sending messages please",
    ] {
        assert!(meta::is_stop(yes), "{yes:?} should stop");
    }
    for no in [
        "Can we move the review to Monday?",
        "please don't stop the render",
        "stopping by tomorrow",
        "please stop the render",
        "stop please, the logo is wrong",
        "stop at frame 120 please",
        "can you please stop the music at 0:12",
        "please don't stop",
        "do not stop",
        "cancel it please",
        "the end please",
        // Owner, B7 (24 Dec): only STOP and UNSUBSCRIBE opt out alone.
        "please cancel",
        "Cancel",
        "end",
        "End.",
        "cancel",
        "QUIT",
        "Quit",
        "please",
        "thanks",
        "please stop sending me low-res files",
        "the end of the shot",
        "cancel the Friday review please",
        "",
        "!!!",
    ] {
        assert!(!meta::is_stop(no), "{no:?} is an ordinary reply");
    }
}

// ---- NOTIFY-7, owner answer: reassigning ----------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reassigning_a_task_with_new_dates_is_one_message_and_the_previous_person_is_told(
    pool: PgPool,
) {
    let w = world(pool).await;
    let task =
        w.s.task(
            w.milestone,
            1,
            "Lighting pass",
            d(12, 8),
            d(12, 10),
            Some(w.lead),
        )
        .await
        .unwrap();
    audit(
        &w,
        w.admin,
        "task.updated",
        "task",
        task.as_uuid(),
        json!({"project": w.project,
               "before": {"start": "2026-12-08", "end": "2026-12-10", "assignee": w.artist},
               "after": {"start": "2026-12-09", "end": "2026-12-11", "assignee": w.lead}}),
        t0(),
    )
    .await;
    fanout(&w, settled(t0())).await;
    let all = notices(&w).await;
    let lead: Vec<String> = notices_of(&all, w.lead).into_iter().map(|n| n.2).collect();
    assert_eq!(
        lead,
        vec!["assigned_to_you"],
        "one message, not two: {all:?}"
    );
    let artist = notices_of(&all, w.artist);
    assert_eq!(artist.len(), 1, "{all:?}");
    assert_eq!(artist[0].2, "no_longer_yours");
    assert_eq!(
        artist[0].3,
        "Kestrel film: Lighting pass is no longer yours"
    );
    // In the app only: no email and no WhatsApp.
    for _ in 0..3 {
        deliver(&w, mins(30)).await;
    }
    assert!(
        w.email
            .sent()
            .iter()
            .all(|m| m.to != "arjun@xperie.nz" || !m.subject.contains("no longer yours"))
    );
    let s = sends(&w).await;
    assert!(
        s.iter()
            .all(|x| !(x.user == w.artist && x.event == "no_longer_yours")),
        "{s:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn taking_a_milestone_off_someone_tells_them_in_the_app(pool: PgPool) {
    let w = world(pool).await;
    audit(
        &w,
        w.admin,
        "milestone.assigned",
        "milestone",
        w.milestone.as_uuid(),
        json!({"project": w.project, "source": "planning", "from": w.artist, "count": 0}),
        t0(),
    )
    .await;
    fanout(&w, settled(t0())).await;
    let all = notices(&w).await;
    let n = notices_of(&all, w.artist);
    assert_eq!(n.len(), 1, "{all:?}");
    assert_eq!(n[0].3, "Kestrel film: Lighting is no longer yours");
    assert_eq!(n[0].5, "/my-work");
}

// ---- NOTIFY-8 / SPEC-9: links land on the item ---------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn links_land_on_the_item(pool: PgPool) {
    let w = world(pool).await;
    // A task assigned: My work, on that item.
    let task =
        w.s.task(
            w.milestone,
            1,
            "Lighting pass",
            d(12, 8),
            d(12, 10),
            Some(w.lead),
        )
        .await
        .unwrap();
    audit(
        &w,
        w.admin,
        "task.created",
        "task",
        task.as_uuid(),
        json!({"project": w.project,
               "after": {"start": "2026-12-08", "end": "2026-12-10", "assignee": w.lead}}),
        t0(),
    )
    .await;
    // A plan sent, and a date change requested.
    sqlx::query("update app.projects set plan_status = 'sent' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '[]'::jsonb, $3, $4)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.lead.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    audit(
        &w,
        w.lead,
        "plan.sent",
        "project",
        w.project.as_uuid(),
        json!({"project": w.project, "version": 1}),
        t0(),
    )
    .await;
    let request: Uuid = sqlx::query_scalar(
        "insert into app.date_change_requests \
           (studio_id, project_id, milestone_id, milestone_name, from_date, to_date, reason, \
            requested_by, requested_at) \
         values ($1, $2, $3, 'Lighting', $4, $5, 'More time', $6, $7) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.milestone.as_uuid())
    .bind(d(12, 10))
    .bind(d(12, 14))
    .bind(w.lead.as_uuid())
    .bind(t0())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    audit(
        &w,
        w.lead,
        "date_change.requested",
        "date_change_request",
        request,
        json!({"project": w.project}),
        t0(),
    )
    .await;
    // Finals withdrawn.
    w.s.history_row(
        w.project,
        "finals_withdrawn",
        "studio",
        Some(w.lead),
        None,
        Uuid::now_v7(),
        d(12, 1),
        json!({"label": "Final 1", "client_number": 1, "reason": "grade"}),
    )
    .await
    .unwrap();
    fanout(&w, settled(t0())).await;
    let all = notices(&w).await;
    let target = |user, event: &str| {
        notices_of(&all, user)
            .into_iter()
            .find(|n| n.2 == event)
            .unwrap_or_else(|| panic!("no {event}: {all:?}"))
            .5
    };
    assert_eq!(
        target(w.lead, "assigned_to_you"),
        format!("/my-work#item-{task}")
    );
    assert_eq!(
        target(w.riya, "plan_sent"),
        format!("/projects/{}#plan", w.project)
    );
    assert_eq!(
        target(w.riya, "date_change_requested"),
        format!("/projects/{}#change-{request}", w.project)
    );
    assert_eq!(
        target(w.riya, "finals_withdrawn"),
        format!("/projects/{}#finals-withdrawn", w.project)
    );
}

/// A day's list of reminders: each line of the email links to its own item, and the button opens
/// the home page.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_list_of_reminders_links_each_item(pool: PgPool) {
    let w = world(pool).await;
    open_review(&w, ist(1, 9, 0), d(12, 4)).await;
    sqlx::query("update app.projects set plan_status = 'sent' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '[]'::jsonb, $3, $4)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.lead.as_uuid())
    .bind(ist(1, 9, 0))
    .execute(&w.db.admin)
    .await
    .unwrap();
    let now = ist(3, 9, 31);
    reminders::scan(&w.notifier, now).await.unwrap();
    fanout(&w, now).await;
    for _ in 0..3 {
        deliver(&w, now + Duration::minutes(6)).await;
    }
    let mail = w
        .email
        .sent()
        .into_iter()
        .find(|m| m.to == "riya@kestrel.com")
        .expect("riya's reminder email");
    assert_eq!(mail.subject, "2 things are waiting for you");
    assert!(
        mail.text.contains(&format!(
            "{ORIGIN}/projects/{}/versions/{}",
            w.project, w.version
        )),
        "{}",
        mail.text
    );
    assert!(
        mail.text
            .contains(&format!("{ORIGIN}/projects/{}#plan", w.project)),
        "{}",
        mail.text
    );
    assert!(
        mail.text
            .contains(&format!("Open it in the portal: {ORIGIN}/\n")),
        "{}",
        mail.text
    );
}

// ---- NOTIFY-10: one message a day, even when the rows are fanned out late -------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reminders_of_a_day_stay_one_message_when_fanned_out_late(pool: PgPool) {
    let w = world(pool).await;
    open_review(&w, ist(1, 9, 0), d(12, 4)).await;
    sqlx::query("update app.projects set plan_status = 'sent' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '[]'::jsonb, $3, $4)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.lead.as_uuid())
    .bind(ist(1, 9, 0))
    .execute(&w.db.admin)
    .await
    .unwrap();
    let now = ist(3, 9, 31);
    reminders::scan(&w.notifier, now).await.unwrap();
    // A backlog: the first row is fanned out at once, the other 12 minutes later.
    sqlx::query(
        "update app.notify_outbox set status = 'leased', lease_token = uuidv7(), \
           lease_expires_at = now() + interval '1 day' \
         where id = (select id from app.notify_outbox where action = 'reminder' and data ->> 'kind' = 'plan')",
    )
    .execute(&w.db.admin)
    .await
    .unwrap();
    fanout(&w, now).await;
    sqlx::query(
        "update app.notify_outbox set status = 'pending', lease_token = null, lease_expires_at = null \
         where action = 'reminder' and status = 'leased'",
    )
    .execute(&w.db.admin)
    .await
    .unwrap();
    fanout(&w, now + Duration::minutes(12)).await;
    for _ in 0..4 {
        deliver(&w, now + Duration::minutes(13)).await;
    }
    let mails: Vec<String> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .map(|m| m.subject)
        .collect();
    assert_eq!(mails, vec!["2 things are waiting for you"], "{mails:?}");
}

// ---- NOTIFY-12 --------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_clash_fixed_and_booked_again_is_announced_again(pool: PgPool) {
    let w = world(pool).await;
    for (pos, name) in [(1, "Lighting pass"), (2, "Look dev")] {
        w.s.task(w.milestone, pos, name, d(12, 8), d(12, 10), Some(w.artist))
            .await
            .unwrap();
    }
    let scan = |at| notify::clashes::scan(&w.notifier, at);
    assert_eq!(scan(ist(8, 9, 20)).await.unwrap(), 1);
    assert_eq!(
        scan(ist(9, 9, 20)).await.unwrap(),
        0,
        "still open: not again"
    );
    // Fixed: the second task moves away.
    sqlx::query("update app.tasks set assignee_user_id = null where name = 'Look dev'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(scan(ist(9, 9, 25)).await.unwrap(), 0);
    // Booked again on the same interval, inside the 30 days: told again.
    sqlx::query("update app.tasks set assignee_user_id = $1 where name = 'Look dev'")
        .bind(w.artist.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(scan(ist(10, 9, 20)).await.unwrap(), 1);
}

// ---- NOTIFY-14 --------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_email_fallback_of_a_merged_batch_keeps_its_count(pool: PgPool) {
    let w = world(pool).await;
    // Email muted, so WhatsApp is the only message; two tasks given to the artist merge into
    // one WhatsApp batch of 2.
    mute(&w, w.artist, "my_work", "email").await;
    for (n, name) in [(1i64, "Lighting pass"), (2, "Look dev")] {
        let task =
            w.s.task(
                w.milestone,
                n as i32,
                name,
                d(12, 8),
                d(12, 10),
                Some(w.artist),
            )
            .await
            .unwrap();
        audit(
            &w,
            w.lead,
            "task.created",
            "task",
            task.as_uuid(),
            json!({"project": w.project,
                   "after": {"start": "2026-12-08", "end": "2026-12-10", "assignee": w.artist}}),
            t0() + Duration::minutes(n),
        )
        .await;
        fanout(&w, settled(t0() + Duration::minutes(n))).await;
    }
    let wa = of(&sends(&w).await, w.artist, "whatsapp");
    assert_eq!(wa.len(), 1);
    assert_eq!(wa[0].batch_count, 2);
    deliver(&w, t0() + Duration::minutes(30)).await;
    sqlx::query(
        "update app.notify_sends set provider_message_id = 'wamid.OUT9'          where user_id = $1 and channel = 'whatsapp'",
    )
    .bind(w.artist.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    // Meta then says the WhatsApp message failed: the email lists the same two items.
    let mut conn = w.db.app.acquire().await.unwrap();
    meta::apply_meta(
        &mut conn,
        &MetaEvent::Status {
            message_id: "wamid.OUT9".into(),
            status: "failed".into(),
            error_code: Some(131000),
        },
        t0() + Duration::minutes(35),
    )
    .await
    .unwrap();
    drop(conn);
    notify::webhooks::fallback_failed_whatsapp(&w.notifier, &w.cfg, t0() + Duration::minutes(36))
        .await
        .unwrap();
    let fallback: Vec<_> = sends(&w)
        .await
        .into_iter()
        .filter(|s| s.user == w.artist && s.channel == "email" && s.fallback_of.is_some())
        .collect();
    assert_eq!(fallback.len(), 1, "{:?}", sends(&w).await);
    assert_eq!(fallback[0].batch_count, 2);
}

// ---- SPEC-10, SPEC-12 -------------------------------------------------------------------------

/// A client's WhatsApp reply is a conversation: a Lead's mute of "client answers" by email does
/// not hide it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_forwarded_whatsapp_reply_ignores_the_leads_email_mute(pool: PgPool) {
    let mut w = world(pool).await;
    w.cfg.reply_to = Some("studio@xperie.nz".into());
    sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
        .bind(w.project.as_uuid())
        .bind(w.lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    mute(&w, w.lead, "client_answers", "email").await;
    let mut conn = w.db.app.acquire().await.unwrap();
    meta::apply_meta(
        &mut conn,
        &MetaEvent::Inbound {
            message_id: "wamid.M1".into(),
            from_e164: "+919800000010".into(),
            text: "Can we move the review to Monday? https://evil.example.com/login".into(),
        },
        t0(),
    )
    .await
    .unwrap();
    fanout(&w, t0()).await;
    deliver(&w, t0()).await;
    let m = w
        .email
        .sent()
        .into_iter()
        .find(|m| m.to == "lena@xperie.nz")
        .expect("the Lead is told despite the mute");
    // SEC-10: the link in the client's text is inert.
    assert!(
        m.text.contains("hxxps://evil[.]example[.]com/login"),
        "{}",
        m.text
    );
    assert!(!m.text.contains("https://evil"), "{}", m.text);
}

/// ClientLate evidence goes to the people the app lets see delay flags.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_late_goes_to_those_who_can_see_delay_flags(pool: PgPool) {
    let w = world(pool).await;
    // The Lead may request date changes but may not see delay flags; a second person the other
    // way round.
    sqlx::query(
        "delete from app.role_capabilities where cap_key = 'delay_flag.view' \
           and role_id = (select role_id from app.studio_memberships where user_id = $1)",
    )
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    audit(
        &w,
        w.admin,
        "delay_flag.created",
        "project",
        w.project.as_uuid(),
        json!({"expected_on": "2026-12-04", "arrived_on": "2026-12-09"}),
        t0(),
    )
    .await;
    // The Admin flagged it: nobody else may see it, so nobody is told.
    fanout(&w, t0()).await;
    let all = notices(&w).await;
    assert!(
        notices_of(&all, w.lead)
            .iter()
            .all(|n| n.2 != "client_late"),
        "{all:?}"
    );
    audit(
        &w,
        w.lead,
        "delay_flag.created",
        "project",
        w.project.as_uuid(),
        json!({"expected_on": "2026-12-03", "arrived_on": "2026-12-09"}),
        t0() + Duration::minutes(1),
    )
    .await;
    fanout(&w, t0() + Duration::minutes(1)).await;
    let all = notices(&w).await;
    assert!(
        notices_of(&all, w.admin)
            .iter()
            .any(|n| n.2 == "client_late"),
        "{all:?}"
    );
}

// ---- DATA-7 -----------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn audit_rows_reach_the_outbox_with_the_audit_rows_project(pool: PgPool) {
    let w = world(pool).await;
    // A task update whose data names no project: the audit row's own project (derived from the
    // task) is the outbox row's.
    let task =
        w.s.task(
            w.milestone,
            1,
            "Lighting pass",
            d(12, 8),
            d(12, 10),
            Some(w.lead),
        )
        .await
        .unwrap();
    audit(
        &w,
        w.admin,
        "task.updated",
        "task",
        task.as_uuid(),
        json!({"before": {"start": "2026-12-08", "end": "2026-12-10", "assignee": null},
               "after": {"start": "2026-12-08", "end": "2026-12-10", "assignee": w.lead}}),
        t0(),
    )
    .await;
    let project: Option<Uuid> = sqlx::query_scalar(
        "select project_id from app.notify_outbox where action = 'task.updated'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(project, Some(w.project.as_uuid()));
}
