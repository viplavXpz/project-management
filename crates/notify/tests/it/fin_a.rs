//! FIN-A: the open ends of the E2E fix round on the notification side.

use crate::common::*;
use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::testing::MemberStatus;
use domain::planning::{ProjectFacts, Turn, turn, turn_due_with};
use notify::digest;
use sqlx::PgPool;

/// `day` Dec 2026 at `h:m` IST.
fn ist(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, h, m, 0).unwrap() - Duration::minutes(330)
}

// ---- SPEC-3 / SPEC-4: one due day everywhere --------------------------------------------------

async fn open_review(w: &World, at: DateTime<Utc>, due: Option<NaiveDate>) {
    sqlx::query(
        "update app.versions set shared_at = $2, review_opened_at = $2, feedback_due_on = $3 \
         where id = $1",
    )
    .bind(w.version)
    .bind(at)
    .bind(due)
    .execute(&w.db.admin)
    .await
    .unwrap();
}

fn turn_of(f: &db::projects::PlanFacts) -> (Turn, Option<NaiveDate>) {
    let p = ProjectFacts {
        plan: f.plan,
        milestones: &f.milestones,
        pending_date_change: f.pending_date_change,
        client_reviews: &f.client_reviews,
        ever_sent: f.ever_sent,
        ever_confirmed: f.ever_confirmed,
        on_hold: f.on_hold.is_some(),
    };
    (turn(&p), turn_due_with(&p, &f.waiting_due))
}

/// The earliest due day of what waits on the client, as each reader says it on `today`:
/// Needs-you (the client's page and home), the project's `turn_due_on` for the studio
/// (Projects home) and for the client, the review panel, the reminders and the digest.
struct Said {
    needs_you: Option<NaiveDate>,
    projects_home: (Turn, Option<NaiveDate>),
    client_page: Option<(Turn, Option<NaiveDate>)>,
    review_panel: Option<NaiveDate>,
    reminders: Option<NaiveDate>,
    digest: Vec<String>,
    digest_at_risk: Vec<String>,
}

async fn said(w: &World, today: NaiveDate) -> Said {
    let pid = w.project.as_uuid();
    let client = db::tx::with_user(&w.db.app, w.riya, async |c| {
        let p = db::principal_loader::load_principal(c, w.riya, &domain::clock::SystemClock)
            .await?
            .unwrap();
        let mut due = Vec::new();
        for f in db::client_progress::needs_facts_all(c, &p).await? {
            let powers = domain::needs_you::powers_of(&p, f.project, f.send_mode);
            due.extend(
                domain::needs_you::needs(&f, powers)
                    .iter()
                    .map(|n| n.due_on),
            );
        }
        let facts = db::projects::facts_all(c).await?;
        Ok::<_, sqlx::Error>((due, facts.get(&pid).map(turn_of)))
    })
    .await
    .unwrap();
    let (home, panel) = db::tx::with_user(&w.db.app, w.lead, async |c| {
        let facts = db::projects::facts_all(c).await?;
        let panel =
            db::review_state::for_project(c, w.project, domain::principal::Side::Studio).await?;
        Ok::<_, sqlx::Error>((turn_of(&facts[&pid]), panel))
    })
    .await
    .unwrap();
    let mut conn = w.notifier.acquire().await.unwrap();
    let cal = notify::waiting::studio_calendar(&mut conn, w.s.id)
        .await
        .unwrap();
    let reminders = notify::waiting::client_waiting(&mut conn, w.s.id, &cal.cal(), ist(1, 9, 0))
        .await
        .unwrap();
    let people = db::notify_side::studio_principals(&mut conn, w.s.id, ist(8, 9, 0))
        .await
        .unwrap();
    let lead = people.into_iter().find(|p| p.user_id == w.lead).unwrap();
    let sections = digest::sections_for(&mut conn, &lead, today).await.unwrap();
    let text = |l: Vec<digest::DigestLine>| l.into_iter().map(|l| l.text).collect::<Vec<_>>();
    Said {
        needs_you: {
            assert!(
                client.0.iter().all(Option::is_some),
                "every item has a due day"
            );
            client.0.iter().flatten().copied().min()
        },
        projects_home: home,
        client_page: client.1,
        review_panel: panel
            .iter()
            .filter(|r| r.state == domain::review::ReviewState::WithClient)
            .filter_map(|r| r.feedback_due_on)
            .min(),
        reminders: reminders
            .iter()
            .filter(|r| !r.to.is_empty())
            .map(|r| r.due)
            .min(),
        digest: text(sections.waiting),
        digest_at_risk: text(sections.at_risk),
    }
}

fn says(lines: &[String], due: NaiveDate) -> bool {
    lines
        .iter()
        .any(|l| l.contains(&format!("due {}", domain::notify::wording::day(due))))
}

/// Everyone names `due`.
fn all_say(s: &Said, due: NaiveDate) {
    assert_eq!(s.needs_you, Some(due), "needs you");
    assert_eq!(s.projects_home, (Turn::Client, Some(due)), "projects home");
    assert_eq!(
        s.client_page,
        Some((Turn::Client, Some(due))),
        "client page"
    );
    assert_eq!(s.reminders, Some(due), "reminders");
    assert!(says(&s.digest, due), "digest: {:?}", s.digest);
}

async fn send_plan(w: &World, at: DateTime<Utc>) {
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
    .bind(at)
    .execute(&w.db.admin)
    .await
    .unwrap();
}

/// A review due on its feedback day; a feedback day that is not a working day is the next one
/// for everybody; a review shared before feedback days were stamped is due two working days
/// after it was shared; a sent plan two working days after sending.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_due_day_on_every_screen_and_message(pool: PgPool) {
    let w = world(pool).await;
    open_review(&w, ist(1, 9, 0), Some(d(12, 4))).await;
    let s = said(&w, d(12, 2)).await;
    all_say(&s, d(12, 4));
    assert_eq!(s.review_panel, Some(d(12, 4)));

    // Sunday 6 Dec (the studio works Monday to Saturday).
    open_review(&w, ist(1, 9, 0), Some(d(12, 6))).await;
    let s = said(&w, d(12, 2)).await;
    all_say(&s, d(12, 7));
    assert_eq!(s.review_panel, Some(d(12, 7)));

    open_review(&w, ist(1, 9, 0), None).await;
    let s = said(&w, d(12, 2)).await;
    all_say(&s, d(12, 3));
    assert_eq!(s.review_panel, Some(d(12, 3)));

    // The plan (sent Tue 1 Dec, due Thu 3) comes before the review (Wed 9).
    open_review(&w, ist(1, 9, 0), Some(d(12, 9))).await;
    send_plan(&w, ist(1, 10, 0)).await;
    all_say(&said(&w, d(12, 2)).await, d(12, 3));
}

/// A review a Lead reopened after the client had sent feedback: the client holds it again, from
/// the reopen day, and the old feedback day is gone, for everybody.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_reopened_review_is_due_the_same_day_everywhere(pool: PgPool) {
    let w = world(pool).await;
    open_review(&w, ist(1, 9, 0), Some(d(12, 4))).await;
    w.s.round(w.version, 1, w.riya, false, None).await.unwrap();
    sqlx::query("update app.rounds set sent_at = $1")
        .bind(ist(3, 9, 0))
        .execute(&w.db.admin)
        .await
        .unwrap();
    let s = said(&w, d(12, 5)).await;
    assert_eq!(s.needs_you, None, "with the studio");
    assert_eq!(s.projects_home, (Turn::Studio, None));
    assert!(s.digest.is_empty());

    sqlx::query("update app.milestones set review_reopened_at = $2 where id = $1")
        .bind(w.milestone.as_uuid())
        .bind(ist(7, 10, 0))
        .execute(&w.db.admin)
        .await
        .unwrap();
    let s = said(&w, d(12, 8)).await;
    all_say(&s, d(12, 9));
    assert_eq!(s.review_panel, Some(d(12, 9)));
    assert!(s.digest[0].contains("since Mon 7 Dec"), "{:?}", s.digest);
}

/// SPEC-4: nobody at the client can sign in. It is still the client's turn (the studio records
/// it); the digest says the same as Projects home and does not call the project late. Nobody is
/// reminded, as nobody is there.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_project_without_a_client_login_agrees_too(pool: PgPool) {
    let w = world(pool).await;
    open_review(&w, ist(1, 9, 0), Some(d(12, 4))).await;
    sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    for u in [w.riya, w.lou, w.viewer] {
        w.s.set_member_status(w.project, u, MemberStatus::Invited)
            .await
            .unwrap();
    }
    // Tue 15 Dec: past the milestone's own dates (10 Dec) and the feedback day.
    let s = said(&w, d(12, 15)).await;
    assert_eq!(s.projects_home, (Turn::Client, Some(d(12, 4))));
    assert_eq!(s.reminders, None);
    assert!(says(&s.digest, d(12, 4)), "{:?}", s.digest);
    assert!(s.digest[0].contains("late by 11 days"), "{:?}", s.digest);
    assert!(s.digest_at_risk.is_empty(), "{:?}", s.digest_at_risk);
}

/// The first messages (PlanSent, ReviewReady) name the same day as the screens.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn first_messages_name_the_same_due_day(pool: PgPool) {
    let w = world(pool).await;
    // No feedback day stamped: the message used to say only "Please send your feedback."
    open_review(&w, ist(1, 9, 0), None).await;
    share(&w, ist(1, 9, 0)).await;
    fanout(&w, ist(1, 9, 1)).await;
    deliver(&w, ist(1, 9, 30)).await;
    let mail = w.email.sent();
    let m = mail
        .iter()
        // UX review 11.6: "… is ready for you".
        .find(|m| m.subject.contains("is ready for you"))
        .unwrap();
    assert!(m.text.contains("Thu 3 Dec"), "{}", m.text);
    assert_eq!(said(&w, d(12, 2)).await.needs_you, Some(d(12, 3)));
}

// ---- NOTIFY-8, the rest -------------------------------------------------------------------------

/// A WhatsApp message about several things opens a page that shows them all, never the first
/// item's page: the home for a day's reminders, My work for assigned work.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_whatsapp_button_of_a_list_opens_the_list(pool: PgPool) {
    let w = world(pool).await;
    open_review(&w, ist(1, 9, 0), Some(d(12, 4))).await;
    send_plan(&w, ist(1, 10, 0)).await;
    let now = ist(3, 9, 31);
    notify::reminders::scan(&w.notifier, now).await.unwrap();
    fanout(&w, now).await;
    for _ in 0..3 {
        deliver(&w, now + Duration::minutes(6)).await;
    }
    let riya: Vec<_> =
        w.wa.messages()
            .into_iter()
            .filter(|m| m.to_e164 == "+919800000010")
            .collect();
    assert_eq!(riya.len(), 1, "one message for the day");
    assert!(riya[0].body[2].contains("2 things"), "{:?}", riya[0].body);
    assert_eq!(riya[0].url_suffix.as_deref(), Some("home"));
}

/// Two tasks given to one person in one message: the buttons open My work, which lists both.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_buttons_of_several_assignments_open_my_work(pool: PgPool) {
    let w = world(pool).await;
    for n in 0..2 {
        let task: uuid::Uuid = sqlx::query_scalar(
            "insert into app.tasks (studio_id, milestone_id, project_id, position, name,              planned_start, planned_end, assignee_user_id)              values ($1, $2, $3, $4, $5, $6, $6, $7) returning id",
        )
        .bind(w.s.id.as_uuid())
        .bind(w.milestone.as_uuid())
        .bind(w.project.as_uuid())
        .bind(n)
        .bind(format!("Task {n}"))
        .bind(d(12, 2))
        .bind(w.artist.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
        audit(
            &w,
            w.lead,
            "task.created",
            "task",
            task,
            serde_json::json!({
                "project": w.project,
                "after": {"start": "2026-12-02", "end": "2026-12-02", "assignee": w.artist},
            }),
            mins(n.into()),
        )
        .await;
    }
    fanout(&w, mins(2)).await;
    deliver(&w, mins(20)).await;
    let sent: Vec<_> =
        w.wa.messages()
            .into_iter()
            .filter(|m| m.to_e164 == "+919800000003")
            .collect();
    assert_eq!(sent.len(), 1, "one message for both");
    assert_eq!(sent[0].url_suffix.as_deref(), Some("my-work"));
    let mail = w.email.sent();
    let m = mail.iter().find(|m| m.to == "arjun@xperie.nz").unwrap();
    assert!(
        m.text.contains(&format!(
            "Open it in the portal: {ORIGIN}/my-work
"
        )),
        "{}",
        m.text
    );
}

/// The digest's button opens what it is about: the projects of its most pressing section, not the
/// bare home page.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_digest_button_opens_what_it_is_about(pool: PgPool) {
    let w = world(pool).await;
    open_review(&w, ist(1, 9, 0), Some(d(12, 4))).await;
    // Nothing needs the studio: the plan was sent and confirmed.
    sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let now = ist(2, 9, 5);
    assert_eq!(digest::scan(&w.notifier, ORIGIN, now).await.unwrap(), 2);
    fanout(&w, now).await;
    deliver(&w, now).await;
    let mail = w.email.sent();
    let m = mail
        .iter()
        .find(|m| m.subject.starts_with("Studio summary"))
        .unwrap();
    assert!(
        m.text.contains(&format!(
            "Open it in the portal: {ORIGIN}/?filter=waiting
"
        )),
        "{}",
        m.text
    );
    use digest::{DigestLine, DigestSections, landing};
    let line = |text: &str| {
        vec![DigestLine {
            project: w.project,
            text: text.into(),
        }]
    };
    let base = DigestSections::default;
    for (s, want) in [
        // What needs the person comes first: the home leads with it.
        (
            DigestSections {
                needs_you: line("assign"),
                late: true,
                waiting: line("x"),
                ..base()
            },
            "/".to_string(),
        ),
        (
            DigestSections {
                late: true,
                at_risk: line("KES: late"),
                waiting: line("x"),
                ..base()
            },
            "/?filter=late".to_string(),
        ),
        (
            DigestSections {
                at_risk: line("KES: at risk"),
                waiting: line("x"),
                ..base()
            },
            "/?filter=at_risk".to_string(),
        ),
        (
            DigestSections {
                due_this_week: line("x"),
                ..base()
            },
            "/?filter=due_week".to_string(),
        ),
        (
            DigestSections {
                clashes: vec!["x".into()],
                ..base()
            },
            "/schedule".to_string(),
        ),
        (
            DigestSections {
                recorded_yesterday: line("x"),
                ..base()
            },
            format!("/projects/{}", w.project),
        ),
    ] {
        assert_eq!(landing(&s), want);
    }
}
