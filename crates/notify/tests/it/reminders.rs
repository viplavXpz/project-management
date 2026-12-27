//! S4: reminders for the client's open decisions. A scan writes one outbox row per due step
//! (working days only, never the first day, never without a client login); the ordinary
//! fan-out and delivery do the rest, and a reminder stops the moment the thing is done.

use crate::common::*;
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::testing::MemberStatus;
use domain::ids::UserId;
use notify::reminders;
use sqlx::PgPool;
use uuid::Uuid;

/// The common world with Lou in IST: these tests follow the steps; the evening-before due-day
/// reminder of a client behind IST (D15) has its own test, at the end.
async fn world(pool: PgPool) -> World {
    let w = crate::common::world(pool).await;
    set_tz(&w, w.lou, "Asia/Kolkata").await;
    w
}

/// `day` December 2026 at `h:m` IST.
fn ist(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h, m, 0).unwrap() - Duration::minutes(330)
}

async fn scan(w: &World, now: DateTime<Utc>) -> u32 {
    reminders::scan(&w.notifier, now).await.unwrap()
}

/// (day, step) of every reminder row of `kind`, oldest first.
async fn steps(w: &World, kind: &str) -> Vec<(NaiveDate, String)> {
    let rows: Vec<(DateTime<Utc>, String)> = sqlx::query_as(
        "select at, data ->> 'step' from app.notify_outbox \
         where source = 'scan' and action = 'reminder' and data ->> 'kind' = $1 order by at, id",
    )
    .bind(kind)
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    rows.into_iter()
        .map(|(at, step)| (domain::planning::today_ist(at), step))
        .collect()
}

/// The review was opened Tue 1 Dec 09:00 IST (due Fri 4 Dec).
async fn open_review_at(w: &World, at: DateTime<Utc>, due: NaiveDate) {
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

/// A plan sent to the client at `at` (the snapshot and the project's plan status, as the
/// real send does: Plan 6's rule needs both).
async fn send_plan(w: &World, at: DateTime<Utc>) -> Uuid {
    sqlx::query("update app.projects set plan_status = 'sent' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query_scalar(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '[]'::jsonb, $3, $4) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(w.lead.as_uuid())
    .bind(at)
    .fetch_one(&w.db.admin)
    .await
    .unwrap()
}

/// A pending date-change request requested at `at`.
async fn request_change(w: &World, at: DateTime<Utc>) -> Uuid {
    sqlx::query_scalar(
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
    .bind(at)
    .fetch_one(&w.db.admin)
    .await
    .unwrap()
}

/// Take the world's review out of the client's hands, so one test sees one kind.
async fn no_review(w: &World) {
    sqlx::query("update app.milestones set status = 'done', completed_at = now() where id = $1")
        .bind(w.milestone.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    // Needs-you (Plan 6) follows the review, not the milestone's status: unshare it too.
    sqlx::query("update app.versions set visibility = 'internal' where id = $1")
        .bind(w.version)
        .execute(&w.db.admin)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn review_reminders_follow_the_steps(pool: PgPool) {
    let w = world(pool).await;
    open_review_at(&w, ist(1, 9, 0), d(12, 4)).await;
    // Wed 9 Dec is a holiday; Sundays are off (the studio works Monday to Saturday).
    sqlx::query(
        "insert into app.holidays (studio_id, on_date, name) values ($1, $2, 'Founders day')",
    )
    .bind(w.s.id.as_uuid())
    .bind(d(12, 9))
    .execute(&w.db.admin)
    .await
    .unwrap();
    for day in 1..=20 {
        scan(&w, ist(day, 9, 31)).await;
    }
    let got: Vec<(u32, String)> = steps(&w, "review")
        .await
        .into_iter()
        .map(|(date, step)| (chrono::Datelike::day(&date), step))
        .collect();
    assert_eq!(
        got,
        vec![
            (3, "day_before".to_string()), // Thu
            (4, "due_day".to_string()),    // Fri
            (7, "overdue_1".to_string()),  // Mon: two working days on (Sat, Mon)
            (10, "overdue_2".to_string()), // Thu: Tue 8, then Wed 9 is a holiday
            (12, "overdue_3".to_string()), // Sat: Fri 11, Sat 12
        ],
        "then silence"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn plan_and_date_change_due_two_working_days_after(pool: PgPool) {
    let w = world(pool).await;
    no_review(&w).await;
    // Sent Tue 1 Dec: due Thu 3 Dec (Q1). Requested Thu 3 Dec: due Sat 5 Dec (a working day).
    send_plan(&w, ist(1, 10, 0)).await;
    request_change(&w, ist(3, 10, 0)).await;
    for day in 1..=8 {
        scan(&w, ist(day, 9, 31)).await;
    }
    let plan = steps(&w, "plan").await;
    assert_eq!(
        plan,
        vec![
            (d(12, 2), "day_before".to_string()),
            (d(12, 3), "due_day".to_string()),
            (d(12, 5), "overdue_1".to_string()),
            (d(12, 8), "overdue_2".to_string()),
        ]
    );
    let change = steps(&w, "date_change").await;
    assert_eq!(
        change,
        vec![
            (d(12, 4), "day_before".to_string()),
            (d(12, 5), "due_day".to_string()),
            (d(12, 8), "overdue_1".to_string()),
        ]
    );
    // The due day rides along for the wording.
    let due: String = sqlx::query_scalar(
        "select data ->> 'due_on' from app.notify_outbox where data ->> 'kind' = 'plan' limit 1",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(due, "2026-12-03");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_reminder_on_the_first_day(pool: PgPool) {
    let w = world(pool).await;
    // Opened on the day before its due day: that day's DayBefore would be the first day.
    open_review_at(&w, ist(3, 9, 0), d(12, 4)).await;
    assert_eq!(scan(&w, ist(3, 9, 31)).await, 0);
    assert_eq!(scan(&w, ist(3, 18, 0)).await, 0);
    assert_eq!(scan(&w, ist(4, 9, 31)).await, 1);
    assert_eq!(
        steps(&w, "review").await,
        vec![(d(12, 4), "due_day".to_string())]
    );

    // Opened on the due day itself: nothing that day.
    sqlx::query("delete from app.notify_outbox")
        .execute(&w.db.admin)
        .await
        .unwrap();
    open_review_at(&w, ist(4, 9, 0), d(12, 4)).await;
    assert_eq!(scan(&w, ist(4, 9, 31)).await, 0);
    // A plan sent today is not reminded today either.
    no_review(&w).await;
    send_plan(&w, ist(5, 9, 0)).await;
    assert_eq!(scan(&w, ist(5, 9, 31)).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reminder_stops_when_done(pool: PgPool) {
    let w = world(pool).await;
    open_review_at(&w, ist(1, 9, 0), d(12, 4)).await;
    let now = ist(3, 9, 31);
    assert_eq!(scan(&w, now).await, 1);
    fanout(&w, now).await;
    let before = sends(&w).await;
    assert_eq!(before.len(), 4, "Riya and Lou, email and WhatsApp");
    assert_eq!(before[0].event, "reminder");

    // The client sends feedback between the scan and the send (the day's reminders gather
    // for 5 minutes, one message per person).
    w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    let r = deliver(&w, now + Duration::minutes(5)).await;
    assert!(r.cancelled >= 2, "{r:?}");
    // Lou's messages wait for 09:00 in Los Angeles; they are re-checked when they fall due.
    deliver(&w, now + Duration::days(1)).await;
    for s in sends(&w).await {
        assert_eq!(s.status, "cancelled", "{s:?}");
        assert_eq!(s.cancel_reason.as_deref(), Some("no_longer_waiting"));
    }
    assert!(w.email.sent().is_empty() && w.wa.sent().is_empty());
    // And the next day's scan finds nothing waiting.
    assert_eq!(scan(&w, ist(4, 9, 31)).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reminder_stops_when_recorded(pool: PgPool) {
    let w = world(pool).await;
    no_review(&w).await;
    let plan = send_plan(&w, ist(1, 10, 0)).await;
    let now = ist(2, 9, 31);
    assert_eq!(scan(&w, now).await, 1);
    fanout(&w, now).await;
    // At 08:59 the next morning the studio records the confirmation for the client.
    sqlx::query(
        "update app.plan_snapshots set status = 'confirmed', confirmed_by = $2, confirmed_at = $3 \
         where id = $1",
    )
    .bind(plan)
    .bind(w.lead.as_uuid())
    .bind(now)
    .execute(&w.db.admin)
    .await
    .unwrap();
    deliver(&w, now).await;
    deliver(&w, now + Duration::days(1)).await;
    let all = sends(&w).await;
    assert!(!all.is_empty());
    for s in all.iter().filter(|s| s.event == "reminder") {
        assert_eq!(s.status, "cancelled", "{s:?}");
        assert_eq!(s.cancel_reason.as_deref(), Some("no_longer_waiting"));
    }
    assert!(w.email.sent().is_empty() && w.wa.sent().is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn never_without_client_login(pool: PgPool) {
    let w = world(pool).await;
    open_review_at(&w, ist(1, 9, 0), d(12, 4)).await;
    send_plan(&w, ist(1, 10, 0)).await;
    // Nobody on the project can sign in: invited but not accepted, removed.
    w.s.set_member_status(w.project, w.riya, MemberStatus::Invited)
        .await
        .unwrap();
    w.s.set_member_status(w.project, w.lou, MemberStatus::Removed)
        .await
        .unwrap();
    w.s.set_user_status(w.viewer, db::testing::UserStatus::Deactivated)
        .await
        .unwrap();
    for day in 1..=8 {
        assert_eq!(scan(&w, ist(day, 9, 31)).await, 0, "day {day}");
    }
    assert!(steps(&w, "review").await.is_empty());
    assert!(sends(&w).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn scan_is_idempotent(pool: PgPool) {
    let w = world(pool).await;
    open_review_at(&w, ist(1, 9, 0), d(12, 4)).await;
    let now = ist(3, 9, 31);
    // Two scans, and two notifiers scanning at once.
    let (a, b) = tokio::join!(scan(&w, now), scan(&w, now));
    assert_eq!(a + b, 1);
    assert_eq!(scan(&w, ist(3, 12, 0)).await, 0);
    assert_eq!(steps(&w, "review").await.len(), 1);
    fanout(&w, now).await;
    fanout(&w, now).await;
    assert_eq!(sends(&w).await.len(), 4);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn catch_up_after_restart(pool: PgPool) {
    let w = world(pool).await;
    open_review_at(&w, ist(1, 9, 0), d(12, 4)).await;
    // Not before 09:30 IST.
    assert_eq!(scan(&w, ist(3, 9, 29)).await, 0);
    // The notifier was down at 09:30 and is up at 11:00: today's reminders appear, once.
    assert_eq!(scan(&w, ist(3, 11, 0)).await, 1);
    assert_eq!(scan(&w, ist(3, 11, 1)).await, 0);
    assert!(reminders::due_now(ist(3, 11, 0)) && !reminders::due_now(ist(3, 9, 29)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reminder_goes_to_people_who_can_act_else_all(pool: PgPool) {
    let w = world(pool).await;
    open_review_at(&w, ist(1, 9, 0), d(12, 4)).await;
    let now = ist(3, 9, 31);
    scan(&w, now).await;
    fanout(&w, now).await;
    // Reviews go to the people who can send feedback: Riya and Lou, not the viewer.
    let all = notices(&w).await;
    let to: Vec<Uuid> = all.iter().map(|n| n.1).collect();
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(to.contains(&w.riya.as_uuid()) && to.contains(&w.lou.as_uuid()));
    assert_eq!(all[0].2, "reminder");
    assert_eq!(
        notices_of(&all, w.riya)[0].3,
        "Tomorrow: review Lighting by 18:00 IST"
    );
    assert_eq!(
        notices_of(&all, w.riya)[0].5,
        format!("/projects/{}/versions/{}", w.project, w.version)
    );

    // A plan goes to the people who can confirm it.
    no_review(&w).await;
    send_plan(&w, ist(4, 9, 0)).await;
    sqlx::query("delete from app.notify_outbox where source = 'scan'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    let now = ist(5, 9, 31);
    scan(&w, now).await;
    fanout(&w, now).await;
    let all = notices(&w).await;
    let plan: Vec<&NoticeRow> = all
        .iter()
        .filter(|n| n.3.contains("confirm the plan"))
        .collect();
    let users: Vec<UserId> = plan.iter().map(|n| UserId(n.1)).collect();
    assert_eq!(users.len(), 2, "{all:?}");
    assert!(!users.contains(&w.viewer));

    // Nobody can confirm: every active client member hears it.
    w.s.set_role_caps(w.client_lead_role, &[domain::capability::Cap::ProjectView])
        .await
        .unwrap();
    sqlx::query("delete from app.notify_outbox where source = 'scan'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query("delete from app.notifications")
        .execute(&w.db.admin)
        .await
        .unwrap();
    let now = ist(5, 9, 32);
    scan(&w, now).await;
    fanout(&w, now).await;
    assert_eq!(notices(&w).await.len(), 3);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reopened_review_starts_a_fresh_cycle(pool: PgPool) {
    let w = world(pool).await;
    open_review_at(&w, ist(1, 9, 0), d(12, 4)).await;
    for day in 1..=5 {
        scan(&w, ist(day, 9, 31)).await;
    }
    let keys = |w: &World| {
        let db = w.db.admin.clone();
        async move {
            sqlx::query_scalar::<_, String>(
                "select data ->> 'key' from app.notify_outbox where action = 'reminder' \
                 order by at, id",
            )
            .fetch_all(&db)
            .await
            .unwrap()
        }
    };
    let before = keys(&w).await;
    assert_eq!(before.len(), 2, "day_before and due_day");
    assert!(before.iter().all(|k| k == &format!("review:{}", w.version)));

    // A Lead reopens the review on Mon 7 Dec at 10:00 IST: new key, waiting since that day,
    // the old feedback day (Fri 4 Dec) dropped, so the default due day (Wed 9 Dec) applies.
    let at = ist(7, 10, 0);
    sqlx::query("update app.milestones set review_reopened_at = $2 where id = $1")
        .bind(w.milestone.as_uuid())
        .bind(at)
        .execute(&w.db.admin)
        .await
        .unwrap();
    for day in 6..=10 {
        scan(&w, ist(day, 9, 31)).await;
    }
    let steps = steps(&w, "review").await;
    let new: Vec<_> = steps.iter().filter(|(day, _)| *day >= d(12, 6)).collect();
    assert_eq!(
        new,
        vec![
            &(d(12, 8), "day_before".to_string()),
            &(d(12, 9), "due_day".to_string()),
        ]
    );
    let after = keys(&w).await;
    let epoch = at.timestamp();
    assert_eq!(after[2], format!("review:{}:{epoch}", w.version));
    assert_eq!(after[3], after[2]);
}

/// Plan 6 x 7 contract: Needs-you (the API's view, in each person's RLS context) and the
/// reminders (the notifier's view) list the same items under the same keys, and a reminder
/// goes to exactly the people whose Needs-you item says they can finish it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn needs_you_and_reminders_agree(pool: PgPool) {
    use std::collections::{BTreeMap, BTreeSet};
    let w = world(pool).await;
    open_review_at(&w, ist(1, 9, 0), d(12, 4)).await;
    send_plan(&w, ist(1, 9, 0)).await;
    request_change(&w, ist(1, 10, 0)).await;

    // The API side: what each client person's Needs-you lists, and who can finish what.
    async fn api_side(w: &World) -> BTreeMap<String, BTreeSet<UserId>> {
        let mut out: BTreeMap<String, BTreeSet<UserId>> = BTreeMap::new();
        for user in [w.riya, w.lou, w.viewer] {
            let needs = db::tx::with_user(&w.db.app, user, async |c| {
                let p = db::principal_loader::load_principal(c, user, &domain::clock::SystemClock)
                    .await?
                    .unwrap();
                let mut items = vec![];
                for f in db::client_progress::needs_facts_all(c, &p).await? {
                    let powers = domain::needs_you::powers_of(&p, f.project, f.send_mode);
                    items.extend(domain::needs_you::needs(&f, powers));
                }
                Ok::<_, sqlx::Error>(items)
            })
            .await
            .unwrap();
            for n in needs {
                let finishers = out.entry(n.key.clone()).or_default();
                if n.can_finish {
                    finishers.insert(user);
                }
            }
        }
        out
    }
    async fn notifier_side(w: &World) -> BTreeMap<String, BTreeSet<UserId>> {
        let mut conn = w.notifier.acquire().await.unwrap();
        let cal = notify::waiting::studio_calendar(&mut conn, w.s.id)
            .await
            .unwrap();
        let waiting =
            notify::waiting::client_waiting(&mut conn, w.s.id, &cal.cal(), chrono::Utc::now())
                .await
                .unwrap();
        let mut out = BTreeMap::new();
        for x in waiting {
            let before = out.insert(x.key(), x.to.iter().copied().collect::<BTreeSet<_>>());
            assert!(before.is_none(), "one item per key: {}", x.key());
        }
        out
    }

    let api = api_side(&w).await;
    assert_eq!(api.len(), 3, "plan, date change, review: {api:?}");
    assert_eq!(notifier_side(&w).await, api);
    // Riya and Lou can finish all three; the viewer none.
    assert!(
        api.values()
            .all(|f| f.contains(&w.riya) && !f.contains(&w.viewer))
    );

    // A reopen after the version started waiting: a new key on both sides.
    sqlx::query("update app.milestones set review_reopened_at = $2 where id = $1")
        .bind(w.milestone.as_uuid())
        .bind(ist(2, 10, 0))
        .execute(&w.db.admin)
        .await
        .unwrap();
    let api = api_side(&w).await;
    let epoch = ist(2, 10, 0).timestamp();
    assert!(
        api.contains_key(&format!("review:{}:{epoch}", w.version)),
        "{api:?}"
    );
    assert_eq!(notifier_side(&w).await, api);

    // Nobody at the client can finish the plan: Needs-you says so (client_lead_present
    // false) and the reminder falls back to everyone who sees it (D18).
    w.s.set_role_caps(
        w.client_lead_role,
        &[
            domain::capability::Cap::ProjectView,
            domain::capability::Cap::VersionViewShared,
        ],
    )
    .await
    .unwrap();
    let api = api_side(&w).await;
    let notifier = notifier_side(&w).await;
    assert_eq!(
        api.keys().collect::<Vec<_>>(),
        notifier.keys().collect::<Vec<_>>()
    );
    let plan_key = api.keys().find(|k| k.starts_with("confirm_plan:")).unwrap();
    assert!(api[plan_key].is_empty());
    assert_eq!(
        notifier[plan_key],
        BTreeSet::from([w.riya, w.lou, w.viewer]),
        "everyone who sees it"
    );
}

/// The `xp_reminder` WhatsApp text as Meta would show it, for one item and for a day's list
/// (the owner submits this body; its four parameters stay four).
#[test]
fn reminder_template_reads_well_for_one_or_many() {
    use domain::notify::templates;
    use serde_json::json;
    let render = |c: &domain::notify::wording::Composed| {
        let wa = c.whatsapp.as_ref().unwrap();
        let t = templates::get(wa.template).unwrap();
        assert_eq!(wa.params.len(), t.params, "param count");
        let mut out = t.body.to_string();
        for (i, p) in wa.params.iter().enumerate() {
            out = out.replace(&format!("{{{{{}}}}}", i + 1), p);
        }
        out
    };
    let item = |title: &str, project: &str, what: &str, when: &str, due: &str| json!({"title": title, "project": project, "what": what, "when": when, "due_on": due});
    let one = [item(
        "Kestrel film: your feedback on Lighting V3 is due tomorrow",
        "Kestrel film",
        "your feedback on Lighting V3",
        "due tomorrow",
        "2026-12-04",
    )];
    assert_eq!(
        render(&reminders::compose_batch(
            &one,
            "Riya",
            ORIGIN,
            d(12, 3),
            d(12, 3),
            false,
            &mon_sat()
        )),
        "Hi Riya, a friendly reminder about Kestrel film: your feedback on Lighting V3, due \
         tomorrow. Tap the button to open the portal."
    );
    let many = [
        one[0].clone(),
        item(
            "Kestrel film: confirming the plan was due Tue 1 Dec",
            "Kestrel film",
            "confirming the plan",
            "was due Tue 1 Dec",
            "2026-12-01",
        ),
        item(
            "Lumen film: the date change for Hero is due today",
            "Lumen film",
            "the date change for Hero",
            "due today",
            "2026-12-03",
        ),
    ];
    let text = render(&reminders::compose_batch(
        &many,
        "Riya",
        ORIGIN,
        d(12, 3),
        d(12, 3),
        false,
        &mon_sat(),
    ));
    assert_eq!(
        text,
        "Hi Riya, a friendly reminder about Kestrel film and Lumen film: 3 things are waiting \
         for you, the earliest was due Tue 1 Dec. Tap the button to open the portal."
    );
}

/// The row carries the agreed delivery date, written when the reminder was scanned; the late days
/// and the contact's name are not stored.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_scanned_reminder_carries_what_the_words_need(pool: PgPool) {
    let w = world(pool).await;
    open_review_at(&w, ist(1, 9, 0), d(12, 4)).await;
    assert_eq!(scan(&w, ist(3, 9, 31)).await, 1);
    let (delivery, contact, snapshot): (serde_json::Value, bool, bool) = sqlx::query_as(
        "select data -> 'delivery_on', data ? 'contact', data ? 'working_after'            from app.notify_outbox where action = 'reminder'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    // Late days are counted when the message is made, on the calendar then: no snapshot.
    assert!(!snapshot);
    // Nor a name: the contact is read when the message goes.
    assert!(!contact);
    // Only a delivery date the client agreed to is named, else the key holds null.
    let agreed: Option<NaiveDate> = sqlx::query_scalar(
        "select agreed_date from app.milestones where project_id = $1 and kind = 'delivery'             and not dates_placeholder",
    )
    .bind(w.project.as_uuid())
    .fetch_optional(&w.db.admin)
    .await
    .unwrap()
    .flatten();
    assert_eq!(delivery, serde_json::to_value(agreed).unwrap());
}

/// The contact a late reminder names is the one the client may see on the day of sending, never a
/// freelancer. Nothing that is stored names them (a first name alone is one an erasure cannot
/// find), also while a message waits for another try.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_contact_is_the_one_of_the_day_of_sending(pool: PgPool) {
    struct Down;
    #[async_trait::async_trait]
    impl providers::EmailSender for Down {
        async fn send(
            &self,
            _: providers::EmailMessage,
        ) -> providers::Result<providers::ProviderMessageId> {
            Err(providers::ProviderError::Unavailable("down".into()))
        }
    }
    let w = world(pool).await;
    let contact = async |user: domain::ids::UserId| {
        sqlx::query("update app.projects set contact_user_id = $2 where id = $1")
            .bind(w.project.as_uuid())
            .bind(user.as_uuid())
            .execute(&w.db.admin)
            .await
            .unwrap();
    };
    let nothing_stored = async || {
        let kept: Vec<String> = sqlx::query_scalar(
            "select coalesce(payload::text, '') || batch_items::text from app.notify_sends \
             union all select title || body from app.notifications \
             union all select data::text from app.notify_outbox where action = 'reminder'",
        )
        .fetch_all(&w.db.admin)
        .await
        .unwrap();
        assert!(kept.len() > 2);
        for text in kept {
            assert!(!text.contains("Lena") && !text.contains("Ada"), "{text}");
        }
    };
    open_review_at(&w, ist(1, 9, 0), d(12, 2)).await;
    contact(w.lead).await;
    assert_eq!(scan(&w, ist(4, 9, 31)).await, 1);
    fanout(&w, ist(4, 9, 32)).await;
    nothing_stored().await;
    // The provider is down: the message waits again, as it was.
    let mut senders = w.senders.clone();
    senders.email = std::sync::Arc::new(Down);
    notify::deliver::deliver_once(&w.notifier, &senders, &w.cfg, ist(4, 12, 0), 20)
        .await
        .unwrap();
    nothing_stored().await;
    // Another contact before the message went.
    contact(w.admin).await;
    deliver(&w, ist(4, 12, 30)).await;
    let sent = w.email.sent();
    assert!(!sent.is_empty());
    for m in &sent {
        let html = m.html.as_deref().unwrap_or_default();
        assert!(html.contains("Ada can help"), "{html}");
        assert!(!html.contains("Lena"), "{html}");
    }

    // Never a freelancer.
    contact(w.lead).await;
    sqlx::query(
        "update app.studio_memberships set is_freelancer = true, \
         access_ends_on = date '2027-12-01' where user_id = $1",
    )
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    for table in ["notify_sends", "notifications", "notify_outbox"] {
        sqlx::query(&format!("delete from app.{table}"))
            .execute(&w.db.admin)
            .await
            .unwrap();
    }
    assert_eq!(scan(&w, ist(4, 13, 0)).await, 1);
    fanout(&w, ist(4, 13, 1)).await;
    deliver(&w, ist(4, 15, 0)).await;
    let all = w.email.sent();
    assert!(all.len() > sent.len());
    for m in &all[sent.len()..] {
        let html = m.html.as_deref().unwrap_or_default();
        // UX review 11.1: the person the client sees once Lena is not the contact (the Admin).
        assert!(html.contains("Ada can help"), "{html}");
        assert!(!html.contains("Lena"), "{html}");
    }
}

fn mon_sat() -> domain::schedule::Calendar<'static> {
    use chrono::Weekday::*;
    domain::schedule::Calendar {
        weekdays: &[Mon, Tue, Wed, Thu, Fri, Sat],
        holidays: &[],
    }
}

/// One message a day, also with several items: each line and the single message are worded for
/// the day of sending, on the calendar then.
#[test]
fn reminder_items_are_worded_on_the_day_of_sending() {
    use serde_json::json;
    let item = |action: &str,
                due: &str,
                delivery: serde_json::Value,
                contact: serde_json::Value| {
        json!({
            "project": "Kestrel film", "what": "x", "action": action, "ask": "Please send your feedback",
            "nobody": null, "due_on": due, "delivery_on": delivery, "contact": contact,
            "title": "old", "when": "old", "body": "old"
        })
    };
    let one = [item(
        "review Hero film",
        "2026-12-07",
        json!("2026-12-22"),
        json!("Lena"),
    )];
    let c = reminders::compose_batch(&one, "Riya", ORIGIN, d(12, 9), d(12, 9), false, &mon_sat());
    assert_eq!(c.title, "2 days late: review Hero film");
    assert!(c.body.contains("may move by 2 working days"), "{}", c.body);
    assert!(c.body.contains("Lena can help"), "{}", c.body);
    let wa = c.whatsapp.unwrap();
    assert_eq!(wa.params[3], "2 working days late, your delivery may move");
    // The same message read on its day: the last day.
    let c = reminders::compose_batch(&one, "Riya", ORIGIN, d(12, 7), d(12, 7), false, &mon_sat());
    assert_eq!(c.title, "Last day: review Hero film by 18:00 IST");
    // Several items: one email, one line each, with the project.
    let many = [
        one[0].clone(),
        item("confirm the plan", "2026-12-09", json!(null), json!(null)),
    ];
    let c = reminders::compose_batch(&many, "Riya", ORIGIN, d(12, 8), d(12, 8), false, &mon_sat());
    assert_eq!(c.title, "2 things are waiting for you");
    assert!(
        c.email_text
            .contains("1 day late: review Hero film (Kestrel film)"),
        "{}",
        c.email_text
    );
    assert!(
        c.email_text
            .contains("Tomorrow: confirm the plan by 18:00 IST (Kestrel film)"),
        "{}",
        c.email_text
    );
    // One WhatsApp message for several: the most urgent item, in plain words, with its own
    // delivery words only.
    assert_eq!(
        c.whatsapp.unwrap().params[3],
        "the most urgent is 1 working day late, your delivery may move"
    );
    let c = reminders::compose_batch(&many, "Riya", ORIGIN, d(12, 9), d(12, 9), false, &mon_sat());
    assert_eq!(
        c.whatsapp.unwrap().params[3],
        "the most urgent is 2 working days late, your delivery may move"
    );
    let other = [
        item("review Hero film", "2026-12-07", json!(null), json!(null)),
        item(
            "confirm the plan",
            "2026-12-09",
            json!("2026-12-22"),
            json!(null),
        ),
    ];
    let c = reminders::compose_batch(
        &other,
        "Riya",
        ORIGIN,
        d(12, 9),
        d(12, 9),
        false,
        &mon_sat(),
    );
    assert_eq!(
        c.whatsapp.unwrap().params[3],
        "the most urgent is 2 working days late"
    );
}

/// D15 (owner, 23 Dec 2026): a client behind IST would read the due-day reminder after the day's
/// 18:00 IST deadline, so theirs goes the evening before at 18:00 their time, as its own message;
/// on the due day only the others hear it. B5 (owner, 24 Dec 2026): that evening's is their only
/// reminder of the day, not the morning's "due tomorrow" as well: one message a day. Round 2
/// (4.2): it names their own last day, never "18:00 IST" (07:30 in New York).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_behind_ist_hears_of_the_due_day_the_evening_before(pool: PgPool) {
    let w = world(pool).await;
    set_tz(&w, w.riya, "America/New_York").await;
    open_review_at(&w, ist(1, 9, 0), d(12, 4)).await;
    let thu = ist(3, 9, 31);
    scan(&w, thu).await;
    fanout(&w, thu).await;
    let rows: Vec<(String, Option<bool>, serde_json::Value)> = sqlx::query_as(
        "select data ->> 'step', (data ->> 'early')::boolean, data -> 'to' from app.notify_outbox \
         where source = 'scan' and action = 'reminder' order by at, id",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    let early: Vec<_> = rows.iter().filter(|r| r.1 == Some(true)).collect();
    assert_eq!(early.len(), 1, "{rows:?}");
    assert_eq!(early[0].0, "due_day");
    assert_eq!(early[0].2, serde_json::json!([w.riya]));
    // The morning's "due tomorrow" is Lou's only.
    let morning: Vec<_> = rows.iter().filter(|r| r.0 == "day_before").collect();
    assert_eq!(morning.len(), 1, "{rows:?}");
    assert_eq!(morning[0].2, serde_json::json!([w.lou]));
    // Thu 3 Dec, 18:00 in New York: Riya's one message that day, one per channel.
    let evening = Utc.with_ymd_and_hms(2026, 12, 3, 23, 0, 0).unwrap();
    let riya: Vec<_> = sends(&w)
        .await
        .into_iter()
        .filter(|s| s.user == w.riya && s.event == "reminder")
        .collect();
    assert!(!riya.is_empty());
    assert!(riya.iter().all(|s| s.send_after == evening), "{riya:?}");
    assert_eq!(
        riya.iter().filter(|s| s.channel == "email").count(),
        1,
        "{riya:?}"
    );
    let words = "Last day tomorrow, Fri 4 Dec (your time): review Lighting";
    assert_eq!(titles(&w, w.riya).await, vec![words]);
    // Scanning again changes nothing.
    assert_eq!(scan(&w, ist(3, 10, 0)).await, 0);
    deliver(&w, evening).await;
    let mail: Vec<_> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .collect();
    assert_eq!(mail.len(), 1);
    assert_eq!(mail[0].subject, words);
    assert!(!mail[0].text.contains("18:00"), "{}", mail[0].text);

    // Fri 4 Dec, the due day: only Lou is told now.
    scan(&w, ist(4, 9, 31)).await;
    let due: Vec<serde_json::Value> = sqlx::query_scalar(
        "select data -> 'to' from app.notify_outbox where source = 'scan' and action = 'reminder' \
         and data ->> 'step' = 'due_day' and data ->> 'early' is null",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(due, vec![serde_json::json!([w.lou])]);
}

/// The titles of `user`'s reminder notices, oldest first.
async fn titles(w: &World, user: UserId) -> Vec<String> {
    notices_of(&notices(w).await, user)
        .into_iter()
        .filter(|n| n.2 == "reminder")
        .map(|n| n.3)
        .collect()
}

/// D15 and B5 when the eve is not a working day: due Mon 7 Dec (the studio works Saturdays, not
/// Sundays), the reminder is written on Sat 5 and reaches the New York client on Sunday at 18:00
/// their time, the evening before their last day; nothing on Saturday morning.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_evening_before_a_monday_is_sunday_evening(pool: PgPool) {
    let w = world(pool).await;
    set_tz(&w, w.riya, "America/New_York").await;
    open_review_at(&w, ist(1, 9, 0), d(12, 7)).await;
    for day in 3..=5 {
        scan(&w, ist(day, 9, 31)).await;
        fanout(&w, ist(day, 9, 31)).await;
    }
    let riya: Vec<_> = sends(&w)
        .await
        .into_iter()
        .filter(|s| s.user == w.riya && s.event == "reminder")
        .collect();
    // Sun 6 Dec, 18:00 in New York.
    let sunday = Utc.with_ymd_and_hms(2026, 12, 6, 23, 0, 0).unwrap();
    assert!(!riya.is_empty());
    assert!(riya.iter().all(|s| s.send_after == sunday), "{riya:?}");
    let lou: Vec<_> = sends(&w)
        .await
        .into_iter()
        .filter(|s| s.user == w.lou && s.event == "reminder")
        .collect();
    assert!(
        lou.iter().all(|s| s.send_after < ist(5, 12, 0)),
        "Lou hears on Saturday morning: {lou:?}"
    );
    deliver(&w, sunday).await;
    let mail: Vec<_> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .collect();
    assert_eq!(mail.len(), 1);
    assert_eq!(
        mail[0].subject,
        "Last day tomorrow, Mon 7 Dec (your time): review Lighting"
    );
}

/// IST at `h:m` on `day` of `month`, 2026.
fn ist_on(month: u32, day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, month, day, h, m, 0).unwrap() - Duration::minutes(330)
}

/// D15 and B5 far west (round 3, 9.8): in Honolulu the evening before is already the due day in
/// IST (18:00 HST on Thu 3 Dec is 09:30 IST on Fri 4 Dec). The client still gets that evening's
/// message, and only that one: not Thursday morning's "due tomorrow", and not the due day's
/// reminder written by Friday's scan at that same moment.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn far_west_the_evening_before_falls_on_the_ist_due_day(pool: PgPool) {
    let w = world(pool).await;
    set_tz(&w, w.riya, "Pacific/Honolulu").await;
    open_review_at(&w, ist(1, 9, 0), d(12, 4)).await;
    let thu = ist(3, 9, 31);
    scan(&w, thu).await;
    fanout(&w, thu).await;
    let morning: Vec<serde_json::Value> = sqlx::query_scalar(
        "select data -> 'to' from app.notify_outbox where source = 'scan' and action = 'reminder' \
         and data ->> 'step' = 'day_before'",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(morning, vec![serde_json::json!([w.lou])]);
    // Thu 3 Dec, 18:00 in Honolulu (UTC-10) = Fri 4 Dec, 04:00 UTC = 09:30 IST.
    let evening = Utc.with_ymd_and_hms(2026, 12, 4, 4, 0, 0).unwrap();
    assert_eq!(evening, ist(4, 9, 30));
    let riya: Vec<_> = sends(&w)
        .await
        .into_iter()
        .filter(|s| s.user == w.riya && s.event == "reminder")
        .collect();
    assert!(!riya.is_empty());
    assert!(riya.iter().all(|s| s.send_after == evening), "{riya:?}");

    // Friday's scan runs at that very moment: the due day's reminder is Lou's only.
    scan(&w, evening).await;
    fanout(&w, evening).await;
    let due: Vec<serde_json::Value> = sqlx::query_scalar(
        "select data -> 'to' from app.notify_outbox where source = 'scan' and action = 'reminder' \
         and data ->> 'step' = 'due_day' and data ->> 'early' is null",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(due, vec![serde_json::json!([w.lou])]);
    deliver(&w, evening).await;
    let mail: Vec<_> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .collect();
    assert_eq!(mail.len(), 1, "{mail:?}");
    assert_eq!(
        mail[0].subject,
        "Last day tomorrow, Fri 4 Dec (your time): review Lighting"
    );
}

/// D15 across a US clock change (round 3, 9.8): due Mon 2 Nov 2026, the evening before is Sun 1
/// Nov, the day New York goes back from EDT (UTC-4) to EST (UTC-5). The scan on Saturday is
/// still in EDT; the message goes at 18:00 EST, 23:00 UTC, not 22:00.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_evening_before_follows_the_clients_clock_change(pool: PgPool) {
    let w = world(pool).await;
    set_tz(&w, w.riya, "America/New_York").await;
    open_review_at(&w, ist_on(10, 27, 9, 0), d(11, 2)).await;
    for (month, day) in [(10, 29), (10, 30), (10, 31)] {
        scan(&w, ist_on(month, day, 9, 31)).await;
        fanout(&w, ist_on(month, day, 9, 31)).await;
    }
    let riya: Vec<_> = sends(&w)
        .await
        .into_iter()
        .filter(|s| s.user == w.riya && s.event == "reminder")
        .collect();
    let sunday = Utc.with_ymd_and_hms(2026, 11, 1, 23, 0, 0).unwrap();
    assert!(!riya.is_empty());
    assert!(riya.iter().all(|s| s.send_after == sunday), "{riya:?}");
    deliver(&w, sunday).await;
    let mail: Vec<_> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.to == "riya@kestrel.com")
        .collect();
    assert_eq!(mail.len(), 1, "{mail:?}");
    assert_eq!(
        mail[0].subject,
        "Last day tomorrow, Mon 2 Nov (your time): review Lighting"
    );
}
