//! S4: the daily studio digest and the double-booking scan.

use crate::common::*;
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::notify_side::studio_principals;
use domain::planning::MilestoneKind;
use notify::digest::{self, is_empty};
use notify::{clashes, runner::Scans};
use sqlx::PgPool;
use uuid::Uuid;

/// `day` December 2026 at `h:m` IST.
fn ist(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h, m, 0).unwrap() - Duration::minutes(330)
}

async fn digest_scan(w: &World, now: DateTime<Utc>) -> u32 {
    digest::scan(&w.notifier, ORIGIN, now).await.unwrap()
}

/// (user, text) of every digest row.
async fn rows(w: &World) -> Vec<(Uuid, String)> {
    let r: Vec<(String, String)> = sqlx::query_as(
        "select data ->> 'user', data ->> 'text' from app.notify_outbox \
         where source = 'scan' and action = 'digest' order by created_at, id",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    r.into_iter()
        .map(|(u, t)| (Uuid::parse_str(&u).unwrap(), t))
        .collect()
}

/// Make the world interesting on Tue 8 Dec: the review has waited since Tue 1 Dec (due Fri 4),
/// the Delivery milestone is a day late on a confirmed plan, a Grade milestone is agreed for
/// Thu 10 Dec, and Lena recorded a plan confirmation on Mon 7 Dec.
async fn busy(w: &World) {
    sqlx::query("update app.versions set review_opened_at = $2 where id = $1")
        .bind(w.version)
        .bind(ist(1, 9, 0))
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let delivery =
        w.s.milestone(
            w.project,
            1,
            "Delivery",
            MilestoneKind::Delivery,
            d(12, 4),
            d(12, 7),
        )
        .await
        .unwrap();
    w.s.agree(delivery, d(12, 7)).await.unwrap();
    let grade =
        w.s.milestone(
            w.project,
            2,
            "Grade",
            MilestoneKind::Review,
            d(12, 8),
            d(12, 10),
        )
        .await
        .unwrap();
    w.s.agree(grade, d(12, 10)).await.unwrap();
    record(w, ist(7, 10, 0), "plan_confirmed", "plan_confirmation").await;
}

/// A decision recorded for the client at `at`.
async fn record(w: &World, at: DateTime<Utc>, kind: &str, subject_kind: &str) {
    let subject = Uuid::now_v7();
    let rec =
        w.s.on_behalf(
            w.project,
            subject_kind,
            subject,
            "call",
            at.date_naive(),
            "Agreed on a call",
            w.lead,
        )
        .await
        .unwrap();
    w.s.history_row(
        w.project,
        kind,
        "studio",
        Some(w.lead),
        Some(rec),
        subject,
        at.date_naive(),
        serde_json::json!({}),
    )
    .await
    .unwrap();
    sqlx::query("update app.on_behalf_records set recorded_at = $2 where id = $1")
        .bind(rec)
        .bind(at)
        .execute(&w.db.admin)
        .await
        .unwrap();
}

/// Take everything away: nothing waits, nothing is late, nothing was recorded, the plan is out.
async fn quiet_world(w: &World) {
    sqlx::query("update app.projects set plan_status = 'confirmed'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.milestones set status = 'done', completed_at = now()")
        .execute(&w.db.admin)
        .await
        .unwrap();
    // A review milestone's status follows its review (Plan 4 D18), so "done" alone does not
    // end a shared review for Needs-you (Plan 6, the source since the final merge): take the
    // version back from the client too.
    sqlx::query("update app.versions set visibility = 'internal'")
        .execute(&w.db.admin)
        .await
        .unwrap();
}

async fn sections(
    w: &World,
    user: domain::ids::UserId,
    today: NaiveDate,
) -> digest::DigestSections {
    let mut conn = w.notifier.acquire().await.unwrap();
    let people = studio_principals(&mut conn, w.s.id, ist(8, 9, 0))
        .await
        .unwrap();
    let p = people.into_iter().find(|p| p.user_id == user).unwrap();
    digest::sections_for(&mut conn, &p, today).await.unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn digest_sections_on_fixture(pool: PgPool) {
    let w = world(pool).await;
    busy(&w).await;
    let s = sections(&w, w.lead, d(12, 8)).await;
    let texts = |lines: &[digest::DigestLine]| -> Vec<String> {
        lines.iter().map(|l| l.text.clone()).collect()
    };
    // Round 3 (4.2, audit D15): late on the client's own day. Lou, a client lead in Los Angeles,
    // is still on Mon 7 Dec at the start of Tue 8 Dec in IST.
    assert_eq!(
        texts(&s.waiting),
        vec![
            "Kestrel film: feedback on Lighting V3, with the client 7 days (since Tue 1 Dec), due Fri 4 Dec, late by 3 days"
        ]
    );
    assert_eq!(
        texts(&s.overdue),
        vec!["Kestrel film: Delivery was due Mon 7 Dec (1 day ago)"]
    );
    assert_eq!(
        texts(&s.at_risk),
        vec!["Kestrel film: late, Delivery was due Mon 7 Dec"]
    );
    // The Projects home's definition (SPEC-11): the project whose delivery falls in the week.
    assert_eq!(
        texts(&s.due_this_week),
        vec!["Kestrel film: delivery due Mon 7 Dec"]
    );
    assert_eq!(
        texts(&s.recorded_yesterday),
        vec!["Kestrel film: confirmation of the plan for Kestrel film, recorded by Lena Lead"]
    );
    assert!(!is_empty(&s));

    // One email text, one heading per section, a link on every row.
    let text = digest::render(&s, ORIGIN);
    assert!(
        text.starts_with(
            "Needs you\n- Kestrel film: Delivery is late by 1 day, agreed Mon 7 Dec, \
             the client has not been told why"
        ),
        "{text}"
    );
    assert!(text.contains("\nWaiting on the client\n- Kestrel film: feedback on Lighting V3"));
    for heading in [
        "Late",
        "At risk",
        "Due this week",
        "Decisions recorded since the last summary",
    ] {
        assert!(text.contains(&format!("\n{heading}\n")), "{text}");
    }
    assert!(text.contains(&format!("({ORIGIN}/projects/{})", w.project)));

    // The HTML part: a heading and a list per section, each project a link.
    let html = domain::notify::wording::email_html("Studio summary", &text, "", ORIGIN, "");
    assert_eq!(html.matches("<h2").count(), 6, "{html}");
    assert_eq!(html.matches("<ul").count(), 6, "{html}");
    assert!(html.contains(&format!("<a href=\"{ORIGIN}/projects/{}\"", w.project)));
    assert!(!html.contains("(http"), "{html}");

    // 0126: on hold, what waits is still listed and nothing is late or due.
    db::tx::with_user(&w.db.app, w.lead, async |c| {
        db::delays::pause(c, w.project, None, w.lead, ist(8, 9, 0)).await
    })
    .await
    .unwrap();
    let s = sections(&w, w.lead, d(12, 8)).await;
    assert!(s.overdue.is_empty() && s.at_risk.is_empty() && s.due_this_week.is_empty());
    assert_eq!(s.waiting.len(), 1);
    let text = digest::render(&s, ORIGIN);
    assert!(!text.to_lowercase().contains("late by"), "{text}");
    assert!(!text.contains(", due "), "{text}");
}

/// UX redesign S2: the email and the studio home are one list. The notifier reads, for a person,
/// exactly the rows the portal shows that person, though its database role sees everything.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn digest_is_the_studio_home_by_email(pool: PgPool) {
    use db::testing::{MemberStatus, NewComment, NewInvitation, NewVersion};
    let w = world(pool).await;
    let now = ist(8, 9, 0);
    // A second review with feedback nobody has, while the first is with the client.
    let grade =
        w.s.milestone(
            w.project,
            1,
            "Grade",
            MilestoneKind::Review,
            d(12, 2),
            d(12, 9),
        )
        .await
        .unwrap();
    let file: Uuid = sqlx::query_scalar("select file_id from app.version_items where id = $1")
        .bind(w.item)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let slot = w.s.slot(grade, 1, "Grade", w.lead).await.unwrap();
    let v =
        w.s.version(NewVersion {
            shared_as: Some(1),
            items: &[(slot, file)],
            ..NewVersion::internal(grade, 2, w.lead)
        })
        .await
        .unwrap();
    let round = w.s.round(v, 1, w.riya, false, None).await.unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(v)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    w.s.comment(NewComment::sent(item, w.riya, round, 1))
        .await
        .unwrap();
    // Drafts and logged feedback are in neither.
    w.s.comment(NewComment::draft(w.item, w.riya))
        .await
        .unwrap();
    w.s.logged_comment(w.item, w.lead, "Not recorded yet")
        .await
        .unwrap();
    // Only Lou could answer, and has not signed in.
    w.s.set_member_status(w.project, w.riya, MemberStatus::Removed)
        .await
        .unwrap();
    w.s.set_member_status(w.project, w.lou, MemberStatus::Invited)
        .await
        .unwrap();
    w.s.invitation(NewInvitation {
        side: domain::principal::Side::Client,
        identifier: "lou@kestrel.com",
        user_id: w.lou,
        role_id: w.client_lead_role,
        project_id: Some(w.project),
        invited_by: w.lead,
        expires_at: now + Duration::days(3),
    })
    .await
    .unwrap();
    for (n, name) in ["Lighting pass", "Look dev"].into_iter().enumerate() {
        w.s.task(
            w.milestone,
            i32::try_from(n).unwrap() + 1,
            name,
            d(12, 8),
            d(12, 10),
            Some(w.artist),
        )
        .await
        .unwrap();
    }

    for who in [w.lead, w.admin, w.artist] {
        let mut conn = w.notifier.acquire().await.unwrap();
        let p = studio_principals(&mut conn, w.s.id, now)
            .await
            .unwrap()
            .into_iter()
            .find(|p| p.user_id == who)
            .unwrap();
        let mail = db::studio_home::load(&mut conn, &p, None, now)
            .await
            .unwrap();
        let portal = db::tx::with_user(&w.db.app, who, async |c| {
            db::studio_home::load(c, &p, None, now).await
        })
        .await
        .unwrap();
        assert_eq!(mail.needs_you, portal.needs_you);
        assert_eq!(mail.waiting, portal.waiting);
        assert_eq!(mail.running, portal.running);
        if who == w.artist {
            assert!(mail.needs_you.is_empty(), "{:?}", mail.needs_you);
        }
    }

    let s = sections(&w, w.lead, d(12, 8)).await;
    let texts: Vec<&str> = s.needs_you.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts.len(), 4, "{texts:?}");
    // What costs most first: the review nobody can answer is overdue, Grade is due tomorrow.
    // UX 10.5: a client review that starts with nobody on it comes first, by its start.
    for (text, start) in texts.iter().zip([
        "Kestrel film: nobody is on Grade yet",
        "Kestrel film: not signed in yet: Lou Lane",
        "Kestrel film: assign 1 comment on Grade V2",
        "Kestrel film: the plan is not sent",
    ]) {
        assert!(text.starts_with(start), "{texts:?}");
    }
    assert_eq!(
        s.clashes,
        [
            "Arjun Artist is double-booked 8–10 Dec: Kestrel film: Lighting pass, Kestrel film: Look dev"
        ]
    );
    let text = digest::render(&s, ORIGIN);
    assert!(
        text.starts_with(
            "Needs you
- Kestrel film: nobody is on Grade yet"
        ),
        "{text}"
    );
    assert_eq!(digest::landing(&s), "/");
}

#[test]
fn digest_is_short_with_more_rows() {
    let line = |n: usize| digest::DigestLine {
        project: domain::ids::ProjectId(Uuid::nil()),
        text: format!("row {n}"),
    };
    let s = digest::DigestSections {
        at_risk: (1..=14).map(line).collect(),
        ..Default::default()
    };
    let text = digest::render(&s, ORIGIN);
    assert_eq!(text.matches("\n- row").count(), 10);
    assert!(text.ends_with("- and 4 more"), "{text}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn digest_skipped_when_empty(pool: PgPool) {
    let w = world(pool).await;
    quiet_world(&w).await;
    assert!(is_empty(&sections(&w, w.admin, d(12, 8)).await));
    assert_eq!(digest_scan(&w, ist(8, 9, 5)).await, 0);
    assert!(rows(&w).await.is_empty());
    assert!(sends(&w).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn digest_only_to_capability_holders(pool: PgPool) {
    let w = world(pool).await;
    busy(&w).await;
    assert_eq!(digest_scan(&w, ist(8, 9, 5)).await, 2);
    let got: Vec<Uuid> = rows(&w).await.into_iter().map(|r| r.0).collect();
    assert!(got.contains(&w.admin.as_uuid()) && got.contains(&w.lead.as_uuid()));
    // Not the artist (no `notify.digest`), not any client.
    assert_eq!(got.len(), 2);
    // Twice is the same: one per person per day.
    assert_eq!(digest_scan(&w, ist(8, 9, 6)).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn digest_email_only(pool: PgPool) {
    let w = world(pool).await;
    busy(&w).await;
    let now = ist(8, 9, 5);
    digest_scan(&w, now).await;
    fanout(&w, now).await;
    // No in-app notice, no WhatsApp, one email each to the Admin and the Lead.
    assert!(notices(&w).await.iter().all(|n| n.2 != "digest"));
    let all: Vec<SendView> = sends(&w)
        .await
        .into_iter()
        .filter(|s| s.event == "digest")
        .collect();
    assert_eq!(all.len(), 2, "{all:?}");
    assert!(all.iter().all(|s| s.channel == "email"));
    deliver(&w, now).await;
    let mail: Vec<_> = w
        .email
        .sent()
        .into_iter()
        .filter(|m| m.subject.starts_with("Studio summary"))
        .collect();
    assert_eq!(mail.len(), 2);
    assert_eq!(mail[0].subject, "Studio summary, Tue 8 Dec");
    assert!(w.wa.messages().iter().all(|m| m.template != "xp_digest"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn digest_working_days_only(pool: PgPool) {
    let w = world(pool).await;
    busy(&w).await;
    // Sunday 6 Dec (day off), a holiday, and the studio's 09:00 not yet reached.
    assert_eq!(digest_scan(&w, ist(6, 9, 5)).await, 0);
    sqlx::query("insert into app.holidays (studio_id, on_date, name) values ($1, $2, 'Holiday')")
        .bind(w.s.id.as_uuid())
        .bind(d(12, 8))
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(digest_scan(&w, ist(8, 9, 5)).await, 0);
    assert_eq!(digest_scan(&w, ist(9, 8, 59)).await, 0);
    assert_eq!(digest_scan(&w, ist(9, 9, 0)).await, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_yesterday_uses_ist_day(pool: PgPool) {
    let w = world(pool).await;
    quiet_world(&w).await;
    // 19:00 UTC on Sun 6 Dec is 00:30 IST on Mon 7 Dec: yesterday for Tue 8 Dec.
    let early = Utc.with_ymd_and_hms(2026, 12, 6, 19, 0, 0).unwrap();
    // 18:00 UTC on Sun 6 Dec is 23:30 IST on Sun 6 Dec: before Monday (the previous working
    // day, where a first summary starts), so not reported.
    let late = Utc.with_ymd_and_hms(2026, 12, 6, 18, 0, 0).unwrap();
    record(&w, early, "plan_confirmed", "plan_confirmation").await;
    record(&w, late, "date_change_approved", "date_change_decision").await;
    let s = sections(&w, w.lead, d(12, 8)).await;
    assert_eq!(s.recorded_yesterday.len(), 1, "{s:?}");
    assert!(
        s.recorded_yesterday[0]
            .text
            .contains("confirmation of the plan")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn double_booked_once_per_interval(pool: PgPool) {
    let w = world(pool).await;
    // The artist has two tasks over Tue 8 to Thu 10 Dec.
    w.s.task(
        w.milestone,
        1,
        "Lighting pass",
        d(12, 8),
        d(12, 10),
        Some(w.artist),
    )
    .await
    .unwrap();
    w.s.task(
        w.milestone,
        2,
        "Look dev",
        d(12, 8),
        d(12, 10),
        Some(w.artist),
    )
    .await
    .unwrap();
    let now = ist(8, 9, 20);
    assert_eq!(
        clashes::scan(&w.notifier, ist(8, 9, 14)).await.unwrap(),
        0,
        "before 09:15"
    );
    assert_eq!(clashes::scan(&w.notifier, now).await.unwrap(), 1);
    assert_eq!(clashes::scan(&w.notifier, now).await.unwrap(), 0);
    // Not again tomorrow: once per interval (gate ruling P-4).
    assert_eq!(clashes::scan(&w.notifier, ist(9, 9, 20)).await.unwrap(), 0);

    fanout(&w, now).await;
    let all = notices(&w).await;
    let to: Vec<Uuid> = all.iter().map(|n| n.1).collect();
    // The people who edit the schedule, never the artist.
    assert!(to.contains(&w.admin.as_uuid()) && to.contains(&w.lead.as_uuid()));
    assert!(!to.contains(&w.artist.as_uuid()));
    assert_eq!(all[0].3, "Arjun Artist is double-booked 8–10 Dec");
    assert!(all[0].4.contains("KES: Lighting pass") && all[0].4.contains("KES: Look dev"));
    assert_eq!(all[0].5, "/schedule");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn runner_scans_each_day_once(pool: PgPool) {
    let w = world(pool).await;
    busy(&w).await;
    let mut scans = Scans::default();
    scans.run(&w.notifier, ORIGIN, ist(8, 9, 40)).await;
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.notify_outbox where source = 'scan' and action in ('digest', 'reminder')",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        n, 3,
        "the Admin's and the Lead's digests, and Monday's overdue reminder the scan missed (C-11)"
    );
    // Marked done: a second pass the same day touches nothing (even if the data changed).
    sqlx::query("delete from app.notify_outbox where source = 'scan'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    scans.run(&w.notifier, ORIGIN, ist(8, 10, 0)).await;
    let n: i64 = sqlx::query_scalar("select count(*) from app.notify_outbox where source = 'scan'")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0);
}
