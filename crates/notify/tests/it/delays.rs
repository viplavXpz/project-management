//! Delays and pauses in the notifier (0126-0128; owner decision, 18 Dec 2026): a paused project
//! reminds nobody, the client is told of the pause and of its end, and the daily scan warns the
//! studio once about each late thing.

use crate::common::*;
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::date_changes::DecideOutcome;
use db::delays::{GroupOutcome, PauseOutcome, ResumeOutcome, decide_group};
use domain::ids::{DateChangeId, MilestoneId, UserId};
use domain::on_behalf::{Agreement, Channel};
use domain::planning::MilestoneKind;
use notify::{late, reminders};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

/// `day` Dec 2026 at `h:m` IST.
fn ist(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h, m, 0).unwrap() - Duration::minutes(330)
}

async fn titles(w: &World, user: domain::ids::UserId, event: &str) -> Vec<String> {
    notices_of(&notices(w).await, user)
        .into_iter()
        .filter(|n| n.2 == event)
        .map(|n| n.3)
        .collect()
}

/// The review (due Fri 4 Dec) waits with the client; paused on Wed 2, resumed on Tue 8.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_paused_project_reminds_nobody_and_tells_the_client_twice(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.versions set review_opened_at = $2 where id = $1")
        .bind(w.version)
        .bind(ist(1, 9, 0))
        .execute(&w.db.admin)
        .await
        .unwrap();
    db::tx::with_user(&w.db.app, w.lead, async |c| {
        db::delays::pause(
            c,
            w.project,
            Some("Waiting for artwork."),
            w.lead,
            ist(2, 8, 0),
        )
        .await
    })
    .await
    .unwrap();
    for day in 2..=7 {
        reminders::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        late::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        fanout(&w, ist(day, 9, 31)).await;
    }
    assert!(titles(&w, w.riya, "reminder").await.is_empty());
    assert!(titles(&w, w.lead, "late_warning").await.is_empty());
    assert_eq!(
        titles(&w, w.riya, "project_paused").await,
        vec!["Kestrel film is on hold"]
    );

    // The default week has six working days: Wed, Thu, Fri, Sat and Mon were on hold.
    let o = db::tx::with_user(&w.db.app, w.lead, async |c| {
        db::delays::resume(c, w.project, false, 5, w.lead, ist(8, 8, 0)).await
    })
    .await
    .unwrap();
    assert!(
        matches!(o, db::delays::ResumeOutcome::Resumed { .. }),
        "{o:?}"
    );
    // Feedback was due Fri 4 Dec; the clock stood still for five working days: Thu 10 Dec.
    for day in 8..=10 {
        reminders::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        fanout(&w, ist(day, 9, 31)).await;
    }
    assert_eq!(
        titles(&w, w.riya, "project_resumed").await,
        vec!["Kestrel film is back on"]
    );
    let reminded = titles(&w, w.riya, "reminder").await;
    assert!(!reminded.is_empty(), "reminders start again");
    assert!(
        reminded.iter().all(|t| !t.contains("late")),
        "the paused days are not counted: {reminded:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_late_answer_is_warned_about_once(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.versions set review_opened_at = $2 where id = $1")
        .bind(w.version)
        .bind(ist(1, 9, 0))
        .execute(&w.db.admin)
        .await
        .unwrap();
    for day in 4..=8 {
        late::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        fanout(&w, ist(day, 9, 31)).await;
    }
    assert_eq!(
        titles(&w, w.lead, "late_warning").await,
        vec!["Kestrel film: the client's feedback on Lighting is late"]
    );
    // Nothing of it reaches the client.
    assert!(titles(&w, w.riya, "late_warning").await.is_empty());
}

// ---- One press, one message (0127) -------------------------------------------------------

async fn step(
    w: &World,
    position: i32,
    name: &str,
    kind: MilestoneKind,
    from: NaiveDate,
    to: NaiveDate,
) -> MilestoneId {
    w.s.milestone(w.project, position, name, kind, from, to)
        .await
        .unwrap()
}

/// Lighting, Hero film and Delivery are agreed, and one ask of the studio's moves all three. The
/// group, and each step's request in plan order.
async fn asked_for_three(w: &World) -> (Uuid, Vec<Uuid>) {
    let hero = step(
        w,
        1,
        "Hero film",
        MilestoneKind::Review,
        d(12, 11),
        d(12, 15),
    )
    .await;
    let delivery = step(
        w,
        2,
        "Delivery",
        MilestoneKind::Delivery,
        d(12, 16),
        d(12, 22),
    )
    .await;
    let mut tx = w.db.admin.begin().await.unwrap();
    sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("update app.milestones set agreed_date = planned_end where project_id = $1")
        .bind(w.project.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let group = Uuid::now_v7();
    let mut requests = vec![];
    for (milestone, name, from, to) in [
        (w.milestone, "Lighting", d(12, 10), d(12, 14)),
        (hero, "Hero film", d(12, 15), d(12, 18)),
        (delivery, "Delivery", d(12, 22), d(12, 28)),
    ] {
        requests.push(
            sqlx::query_scalar(
                "insert into app.date_change_requests (studio_id, project_id, milestone_id, \
                     milestone_name, kind, from_date, to_date, reason, requested_by, requested_at, \
                     group_id) \
                 values ($1, $2, $3, $4, 'move', $5, $6, 'A little more time', $7, $8, $9) \
                 returning id",
            )
            .bind(w.s.id.as_uuid())
            .bind(w.project.as_uuid())
            .bind(milestone.as_uuid())
            .bind(name)
            .bind(from)
            .bind(to)
            .bind(w.lead.as_uuid())
            .bind(t0())
            .bind(group)
            .fetch_one(&w.db.admin)
            .await
            .unwrap(),
        );
    }
    (group, requests)
}

/// `(title, body)` of the notices of `event` a person has.
async fn said(w: &World, user: UserId, event: &str) -> Vec<(String, String)> {
    notices_of(&notices(w).await, user)
        .into_iter()
        .filter(|n| n.2 == event)
        .map(|n| (n.3, n.4))
        .collect()
}

/// How many messages of `event` a person gets on `channel`.
async fn count(w: &World, user: UserId, event: &str, channel: &str) -> usize {
    of(&sends(w).await, user, channel)
        .iter()
        .filter(|s| s.event == event && s.status != "skipped")
        .count()
}

/// "They agreed already" for three dates: one email and one WhatsApp message to each client, one
/// word to each colleague, naming all three.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_recorded_answer_to_three_dates_is_one_message(pool: PgPool) {
    let w = world(pool).await;
    let (group, _) = asked_for_three(&w).await;
    let agreed = Agreement {
        via: Channel::Call,
        agreed_on: d(12, 1),
        note: "Riya is fine with all three".into(),
    };
    let at = ist(2, 11, 0);
    let o = db::tx::with_user(&w.db.app, w.lead, async |c| {
        decide_group(c, w.project, group, true, None, w.lead, Some(&agreed), at).await
    })
    .await
    .unwrap();
    assert_eq!(o, GroupOutcome::Decided { requests: 3 });
    fanout(&w, ist(2, 11, 1)).await;
    let all = "approval of moving Lighting to Mon 14 Dec, Hero film to Fri 18 Dec and Delivery to Mon 28 Dec in Kestrel film";
    for client in [w.riya, w.lou] {
        assert_eq!(
            said(&w, client, "recorded_for_you").await,
            vec![(
                "Kestrel film: date change approval added by the studio".to_string(),
                format!(
                    "Added by the studio: {all}, agreed on a call, Tue 1 Dec. Note from the studio: \"Riya is fine with all three\". If this isn't right, reply to the studio."
                )
            )]
        );
        for channel in ["email", "whatsapp"] {
            assert_eq!(
                count(&w, client, "recorded_for_you", channel).await,
                1,
                "{channel}"
            );
        }
    }
    let admin = said(&w, w.admin, "recorded_by_colleague").await;
    assert_eq!(admin.len(), 1, "{admin:?}");
    assert_eq!(
        admin[0].0,
        format!("Kestrel film: Lena Lead recorded {all}")
    );
    assert_eq!(
        count(&w, w.admin, "recorded_by_colleague", "email").await,
        1
    );
}

/// The client approves the ask with one press: each Lead hears it once, with every date.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_client_answer_to_three_dates_is_one_message_to_the_studio(pool: PgPool) {
    let w = world(pool).await;
    let (group, _) = asked_for_three(&w).await;
    let at = ist(2, 11, 0);
    let note = Some("Fine by us");
    let o = db::tx::with_user(&w.db.app, w.riya, async |c| {
        decide_group(c, w.project, group, true, note, w.riya, None, at).await
    })
    .await
    .unwrap();
    assert_eq!(o, GroupOutcome::Decided { requests: 3 });
    fanout(&w, ist(2, 11, 1)).await;
    for person in [w.lead, w.admin] {
        assert_eq!(
            said(&w, person, "date_change_answered").await,
            vec![(
                "Kestrel film: the client approved the new dates".to_string(),
                "Lighting: Mon 14 Dec (was Thu 10 Dec)\nHero film: Fri 18 Dec (was Tue 15 Dec)\nDelivery: Mon 28 Dec (was Tue 22 Dec)\nNote: \"Fine by us\"".to_string()
            )]
        );
        for channel in ["email", "whatsapp"] {
            assert_eq!(
                count(&w, person, "date_change_answered", channel).await,
                1,
                "{channel}"
            );
        }
    }
}

/// Two dates of one ask answered one at a time are two answers: neither goes unsaid.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn answers_given_one_by_one_are_each_said(pool: PgPool) {
    let w = world(pool).await;
    let (_, requests) = asked_for_three(&w).await;
    for (request, minute) in [(requests[2], 0), (requests[1], 1)] {
        let o = db::tx::with_user(&w.db.app, w.riya, async |c| {
            let id = DateChangeId(request);
            db::date_changes::decide(c, id, true, None, w.riya, ist(2, 11, minute)).await
        })
        .await
        .unwrap();
        assert!(matches!(o, DecideOutcome::Approved), "{o:?}");
    }
    fanout(&w, ist(2, 11, 2)).await;
    let mut titles = titles(&w, w.lead, "date_change_answered").await;
    titles.sort();
    assert_eq!(
        titles,
        vec![
            "Kestrel film: the client approved moving Delivery to Mon 28 Dec",
            "Kestrel film: the client approved moving Hero film to Fri 18 Dec",
        ]
    );
}

// ---- On hold, and back on ------------------------------------------------------------------

async fn pause(w: &World, at: DateTime<Utc>) {
    let o = db::tx::with_user(&w.db.app, w.lead, async |c| {
        db::delays::pause(c, w.project, None, w.lead, at).await
    })
    .await
    .unwrap();
    assert!(matches!(o, PauseOutcome::Paused(_)), "{o:?}");
    fanout(w, at).await;
}

/// Picked up again with the dates kept.
async fn resume(w: &World, days: u32, at: DateTime<Utc>) {
    let o = db::tx::with_user(&w.db.app, w.lead, async |c| {
        db::delays::resume(c, w.project, false, days, w.lead, at).await
    })
    .await
    .unwrap();
    assert!(matches!(o, ResumeOutcome::Resumed { .. }), "{o:?}");
    fanout(w, at).await;
}

async fn deliver_due(w: &World, at: DateTime<Utc>) {
    for _ in 0..4 {
        deliver(w, at).await;
    }
}

/// The subjects of the emails Riya got about the pause.
fn mailed(w: &World) -> Vec<String> {
    w.email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com" && m.subject.starts_with("Kestrel film is"))
        .map(|m| m.subject)
        .collect()
}

async fn cancelled(w: &World, event: &str) -> Vec<String> {
    of(&sends(w).await, w.riya, "email")
        .into_iter()
        .filter(|s| s.event == event)
        .filter_map(|s| s.cancel_reason)
        .collect()
}

/// Paused at 21:30 and undone at 21:35, both held for the night: the client hears nothing.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_pause_undone_overnight_is_not_told(pool: PgPool) {
    let w = world(pool).await;
    pause(&w, ist(1, 21, 30)).await;
    resume(&w, 0, ist(1, 21, 35)).await;
    deliver_due(&w, ist(2, 9, 1)).await;
    assert!(mailed(&w).is_empty(), "{:?}", mailed(&w));
    assert_eq!(cancelled(&w, "project_paused").await, vec!["pause_ended"]);
    assert_eq!(
        cancelled(&w, "project_resumed").await,
        vec!["pause_not_told"]
    );
}

/// Paused in the evening, picked up the next morning before the email went: only "back on", and it
/// says by itself that it was on hold and which day moved.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_pause_that_cost_a_day_is_told_by_its_end_alone(pool: PgPool) {
    let w = world(pool).await;
    plan(&w, "confirmed", t0()).await;
    pause(&w, ist(1, 21, 30)).await;
    resume(&w, 1, ist(2, 8, 30)).await;
    deliver_due(&w, ist(2, 9, 1)).await;
    assert_eq!(mailed(&w), vec!["Kestrel film is back on"]);
    // Feedback was due Fri 4 Dec: the day moves although the plan's dates are kept.
    assert_eq!(
        said(&w, w.riya, "project_resumed").await[0].1,
        "We've picked Kestrel film up again. It was on hold for 1 working day. The dates in your plan stay as they were.\nYour feedback on Lighting is now due Sat 5 Dec."
    );
}

/// Told of the pause in the afternoon: the end of it is told too. On hold again before that went:
/// only the new pause is.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_pause_that_was_told_is_followed_by_its_end(pool: PgPool) {
    let w = world(pool).await;
    pause(&w, ist(1, 14, 0)).await;
    deliver_due(&w, ist(1, 14, 1)).await;
    resume(&w, 0, ist(1, 21, 35)).await;
    deliver_due(&w, ist(2, 9, 1)).await;
    let told = ["Kestrel film is on hold", "Kestrel film is back on"];
    assert_eq!(mailed(&w), told);
    pause(&w, ist(2, 14, 0)).await;
    deliver_due(&w, ist(2, 14, 1)).await;
    resume(&w, 0, ist(2, 21, 35)).await;
    pause(&w, ist(2, 21, 40)).await;
    deliver_due(&w, ist(3, 9, 1)).await;
    assert_eq!(mailed(&w)[2..], [told[0], told[0]]);
    assert_eq!(
        cancelled(&w, "project_resumed").await,
        vec!["on_hold_again"]
    );
}

// ---- Rounds counted on each step -----------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_round_not_counted_on_a_step_is_numbered_on_that_step(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.projects set round_mode = 'milestone', round_limit = 2 where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let hero = step(
        &w,
        1,
        "Hero film",
        MilestoneKind::Review,
        d(12, 11),
        d(12, 15),
    )
    .await;
    let other =
        w.s.version(db::testing::NewVersion {
            shared_as: Some(1),
            ..db::testing::NewVersion::internal(hero, 1, w.lead)
        })
        .await
        .unwrap();
    for n in 1..=3 {
        w.s.round(other, n, w.riya, false, None).await.unwrap();
    }
    w.s.round(w.version, 4, w.riya, false, None).await.unwrap();
    let fifth = w.s.round(w.version, 5, w.riya, false, None).await.unwrap();
    audit(
        &w,
        w.lead,
        "round.not_counted",
        "round",
        fifth,
        json!({"project": w.project, "number": 5}),
        t0(),
    )
    .await;
    fanout(&w, t0()).await;
    assert_eq!(
        titles(&w, w.riya, "round_not_counted").await,
        vec!["Kestrel film: round 2 on Lighting won't count toward your 2 rounds"]
    );
}

// ---- Reminders after a pause, and the plan that waits ----------------------------------------

/// The review opened to the client on Tue 1 Dec, feedback due Fri 4.
async fn opened(w: &World) {
    sqlx::query("update app.versions set review_opened_at = $2 where id = $1")
        .bind(w.version)
        .bind(ist(1, 9, 0))
        .execute(&w.db.admin)
        .await
        .unwrap();
}

async fn plan(w: &World, status: &str, at: DateTime<Utc>) {
    sqlx::query(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, \
             sent_at, confirmed_by, confirmed_at) \
         values ($1, $2, 1, $3, '{}', $4, $5, case when $3 = 'confirmed' then $6::uuid end, \
                 case when $3 = 'confirmed' then $5 end)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(status)
    .bind(w.lead.as_uuid())
    .bind(at)
    .bind(w.riya.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query("update app.projects set plan_status = $2 where id = $1")
        .bind(w.project.as_uuid())
        .bind(status)
        .execute(&w.db.admin)
        .await
        .unwrap();
}

/// Scan twice (two notifiers, or the next tick) at a time of Dec.
async fn scan(w: &World, day: u32, h: u32, m: u32) {
    for _ in 0..2 {
        reminders::scan(&w.notifier, ist(day, h, m)).await.unwrap();
    }
}

/// `step due_on` of every reminder written, in order.
async fn written(w: &World) -> Vec<String> {
    sqlx::query_scalar(
        "select (data ->> 'step') || ' ' || (data ->> 'due_on') from app.notify_outbox \
         where action = 'reminder' and data ->> 'early' is null order by at, created_at",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap()
}

/// The feedback day moves from Fri 4 to Mon 7 Dec with a pause of two working days: the step already
/// said for Friday is said again for Monday, each once, and never two in one day.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reminders_count_again_for_the_new_day_and_never_twice(pool: PgPool) {
    let w = world(pool).await;
    opened(&w).await;
    scan(&w, 2, 9, 31).await;
    scan(&w, 3, 9, 31).await;
    let mut want = vec!["day_before 2026-12-04"];
    assert_eq!(written(&w).await, want);
    pause(&w, ist(3, 10, 0)).await;
    scan(&w, 4, 9, 31).await;
    assert_eq!(written(&w).await, want, "on hold");
    resume(&w, 2, ist(5, 8, 0)).await;
    scan(&w, 5, 9, 31).await;
    want.push("day_before 2026-12-07");
    assert_eq!(written(&w).await, want);
    scan(&w, 7, 9, 31).await;
    want.push("due_day 2026-12-07");
    assert_eq!(written(&w).await, want);
    // On hold again and picked up again the same day: nothing is said a second time.
    pause(&w, ist(7, 10, 0)).await;
    resume(&w, 0, ist(7, 10, 5)).await;
    scan(&w, 7, 10, 10).await;
    assert_eq!(written(&w).await, want);
    scan(&w, 8, 9, 31).await;
    scan(&w, 9, 9, 31).await;
    want.push("overdue_1 2026-12-07");
    assert_eq!(written(&w).await, want);
}

/// A reminder an older release sent this morning under the plain key, on a project picked up since:
/// no second one that day, and the next step as usual.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reminder_under_the_plain_key_is_not_repeated(pool: PgPool) {
    let w = world(pool).await;
    opened(&w).await;
    // No working day lost, so the due day is the same.
    pause(&w, ist(2, 10, 0)).await;
    resume(&w, 0, ist(2, 10, 5)).await;
    sqlx::query(
        "insert into app.notify_outbox (studio_id, source, action, project_id, subject_type, \
             subject_id, data, at, dedupe_key) \
         values ($1, 'scan', 'reminder', $2, 'review', $3, $4, $5, $6)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.version)
    .bind(
        json!({"event": "reminder", "key": format!("review:{}", w.version), "kind": "review",
                 "step": "day_before", "due_on": "2026-12-04"}),
    )
    .bind(ist(3, 9, 30))
    .bind(format!("reminder:review:{}:day_before", w.version))
    .execute(&w.db.admin)
    .await
    .unwrap();
    scan(&w, 3, 9, 40).await;
    assert_eq!(written(&w).await, vec!["day_before 2026-12-04"]);
    scan(&w, 4, 9, 31).await;
    assert_eq!(
        written(&w).await,
        vec!["day_before 2026-12-04", "due_day 2026-12-04"]
    );
}

/// A sent plan counts again from the day the project was picked up, as on every screen.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_plan_is_late_by_the_day_the_screens_show(pool: PgPool) {
    let w = world(pool).await;
    plan(&w, "sent", ist(1, 9, 0)).await;
    // Sent Tue 1 Dec, due Thu 3; picked up on Thu 3: due Sat 5 (a working day here).
    pause(&w, ist(2, 10, 0)).await;
    resume(&w, 1, ist(3, 10, 0)).await;
    for day in 4..=7 {
        late::scan(&w.notifier, ist(day, 9, 31)).await.unwrap();
        fanout(&w, ist(day, 9, 31)).await;
        let late: Vec<(String, String)> = said(&w, w.lead, "late_warning")
            .await
            .into_iter()
            .filter(|(title, _)| title.contains("confirmed the plan"))
            .collect();
        assert_eq!(late.len(), usize::from(day == 7), "{day} Dec: {late:?}");
        if let Some((_, body)) = late.first() {
            assert!(body.starts_with("It was due Sat 5 Dec."), "{body}");
        }
    }
}
