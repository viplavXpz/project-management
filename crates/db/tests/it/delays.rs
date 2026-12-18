//! Delays and pauses (0126-0128; owner decision, 18 Dec 2026): what the portal suggests, moving
//! dates for the client's late answer (agreed dates too), asking the client when the studio is
//! late, pausing and resuming, and who reads what.
//!
//! The plan of every test (Lumen film, all agreed but Grade): Look review due Mon 4 Jan 2027,
//! Grade (internal) 5-12 Jan, Hero film review due Fri 15 Jan, Delivery due Fri 22 Jan. The studio
//! works Monday to Friday with no holiday.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::delays::{
    GroupOutcome, MoveInput, MoveOutcome, PauseOutcome, ResumeOutcome, ask_client, decide_group,
    keep_dates, move_dates, pause, resume, resume_plan, suggestions,
};
use db::roles::seed_builtin_roles;
use db::testing::{MemberStatus, NewVersion, StudioFixture, TestDb};
use db::tx::with_user;
use domain::delays::{Cause, Scope};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    let year = if month == 12 { 2026 } else { 2027 };
    NaiveDate::from_ymd_opt(year, month, day).unwrap()
}

/// 09:00 UTC (14:30 IST) on that day.
fn t(month: u32, day: u32) -> DateTime<Utc> {
    let year = if month == 12 { 2026 } else { 2027 };
    Utc.with_ymd_and_hms(year, month, day, 9, 0, 0).unwrap()
}

struct W {
    db: TestDb,
    #[allow(dead_code)]
    s: StudioFixture,
    lead: UserId,
    cl: UserId,
    p: ProjectId,
    look: MilestoneId,
    grade: MilestoneId,
    hero: MilestoneId,
    delivery: MilestoneId,
}

async fn w(pool: PgPool) -> W {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    // Monday to Friday (the default calendar works Saturdays too).
    sqlx::query(
        "update app.working_calendar set working_weekdays = '{1,2,3,4,5}' where studio_id = $1",
    )
    .bind(s.id.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
    let roles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lead = s
        .staff("Lena Lead", "lena@xperie.nz", roles.lead)
        .await
        .unwrap();
    let company = s.client_company("Brightleaf").await.unwrap();
    let cl = s
        .client(company, "Riya", "riya@brightleaf.com")
        .await
        .unwrap();
    let p = s.project(company, "BRI-1", "Lumen film").await.unwrap();
    sqlx::query("update app.projects set created_at = '2026-11-01T00:00:00Z' where id = $1")
        .bind(p.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    s.assign(p, lead).await.unwrap();
    s.member(p, cl, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let look = s
        .milestone(
            p,
            1,
            "Look review",
            MilestoneKind::Review,
            d(12, 28),
            d(1, 4),
        )
        .await
        .unwrap();
    let grade = s
        .milestone(p, 2, "Grade", MilestoneKind::Internal, d(1, 5), d(1, 12))
        .await
        .unwrap();
    let hero = s
        .milestone(
            p,
            3,
            "Hero film review",
            MilestoneKind::Review,
            d(1, 13),
            d(1, 15),
        )
        .await
        .unwrap();
    let delivery = s
        .milestone(
            p,
            4,
            "Delivery",
            MilestoneKind::Delivery,
            d(1, 18),
            d(1, 22),
        )
        .await
        .unwrap();
    // The client confirmed the plan: the client-facing dates are agreed.
    let mut tx = db.admin.begin().await.unwrap();
    sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "update app.milestones set agreed_date = planned_end \
         where project_id = $1 and kind <> 'internal'",
    )
    .bind(p.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
        .bind(p.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    W {
        db,
        s,
        lead,
        cl,
        p,
        look,
        grade,
        hero,
        delivery,
    }
}

impl W {
    /// The client's feedback on Look arrived on `arrived`, due Mon 4 Jan: the automatic flag.
    async fn late_answer(&self, arrived: NaiveDate) -> Uuid {
        let version = self
            .s
            .version(NewVersion::internal(self.look, 1, self.lead))
            .await
            .unwrap();
        sqlx::query(
            "insert into app.client_delay_flags (studio_id, project_id, milestone_id, expected_on, \
                 arrived_on, note, source, created_at, version_id) \
             values ($1, $2, $3, $4, $5, '', 'auto', now(), $6)",
        )
        .bind(self.s.id.as_uuid())
        .bind(self.p.as_uuid())
        .bind(self.look.as_uuid())
        .bind(d(1, 4))
        .bind(arrived)
        .bind(version)
        .execute(&self.db.admin)
        .await
        .unwrap();
        version
    }

    /// `(planned_end, agreed_date)` of a milestone.
    async fn dates(&self, m: MilestoneId) -> (NaiveDate, Option<NaiveDate>) {
        sqlx::query_as("select planned_end, agreed_date from app.milestones where id = $1")
            .bind(m.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    async fn n(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_late_answer_moves_the_open_dates_agreed_ones_too(pool: PgPool) {
    let w = w(pool).await;
    let version = w.late_answer(d(1, 7)).await;
    let all = with_user(&w.db.app, w.lead, async |c| {
        suggestions(c, w.p, d(1, 7)).await
    })
    .await
    .unwrap();
    let s = all
        .iter()
        .find(|s| s.cause == Cause::ClientLate)
        .expect("the late answer is suggested");
    assert_eq!(
        (s.subject, s.days, s.arrived_on),
        (version, 3, Some(d(1, 7)))
    );
    assert!(!s.asks_client, "the delay is the client's");
    assert_eq!(
        s.before_delivery.as_ref().err(),
        None,
        "3 days still fit before delivery"
    );
    let shown: Vec<(Uuid, NaiveDate)> = s
        .moves
        .iter()
        .map(|m| (m.milestone_id, m.due_to()))
        .collect();

    // What the dialog showed must be what moves.
    let stale = MoveInput {
        cause: Cause::ClientLate,
        subject: version,
        days: 3,
        scope: Scope::FromHere,
        expected_on: None,
        shown: vec![(w.look.as_uuid(), d(1, 6))],
        note: None,
    };
    let o = with_user(&w.db.app, w.lead, async |c| {
        move_dates(c, w.p, &stale, w.lead, t(1, 7)).await
    })
    .await
    .unwrap();
    assert_eq!(o, MoveOutcome::Changed);
    // More days than the client was late: refused.
    let greedy = MoveInput {
        days: 4,
        shown: shown.clone(),
        ..stale.clone()
    };
    let o = with_user(&w.db.app, w.lead, async |c| {
        move_dates(c, w.p, &greedy, w.lead, t(1, 7)).await
    })
    .await
    .unwrap();
    assert_eq!(o, MoveOutcome::Refused("not_late"));

    let input = MoveInput { shown, ..stale };
    let o = with_user(&w.db.app, w.lead, async |c| {
        move_dates(c, w.p, &input, w.lead, t(1, 7)).await
    })
    .await
    .unwrap();
    assert!(matches!(o, MoveOutcome::Moved { .. }), "{o:?}");
    assert_eq!(w.dates(w.look).await, (d(1, 7), Some(d(1, 7))));
    assert_eq!(w.dates(w.grade).await, (d(1, 15), None));
    assert_eq!(w.dates(w.hero).await, (d(1, 20), Some(d(1, 20))));
    assert_eq!(w.dates(w.delivery).await, (d(1, 27), Some(d(1, 27))));
    // The client reads it (and is emailed from it); the flag is settled; nothing is suggested.
    assert_eq!(
        w.n("select count(*) from app.project_history where kind = 'dates_shifted'")
            .await,
        1
    );
    assert_eq!(
        w.n("select count(*) from app.client_delay_flags where settled_at is not null")
            .await,
        1
    );
    let left = with_user(&w.db.app, w.lead, async |c| {
        suggestions(c, w.p, d(1, 7)).await
    })
    .await
    .unwrap();
    assert!(
        left.iter().all(|s| s.cause != Cause::ClientLate),
        "{left:?}"
    );
    // The client reads the history row; never the studio's decision rows.
    let (history, shifts): (i64, i64) = with_user(&w.db.app, w.cl, async |c| {
        sqlx::query_as(
            "select (select count(*) from app.project_history where kind = 'dates_shifted'), \
                    (select count(*) from app.date_shifts)",
        )
        .fetch_one(c)
        .await
    })
    .await
    .unwrap();
    assert_eq!((history, shifts), (1, 0));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn keeping_the_dates_settles_the_suggestion(pool: PgPool) {
    let w = w(pool).await;
    let version = w.late_answer(d(1, 6)).await;
    let input = MoveInput {
        cause: Cause::ClientLate,
        subject: version,
        days: 0,
        scope: Scope::FromHere,
        expected_on: None,
        shown: vec![],
        note: Some("We absorb it.".into()),
    };
    let o = with_user(&w.db.app, w.lead, async |c| {
        keep_dates(c, w.p, &input, w.lead, t(1, 6)).await
    })
    .await
    .unwrap();
    assert!(matches!(o, MoveOutcome::Kept { .. }), "{o:?}");
    assert_eq!(w.dates(w.delivery).await, (d(1, 22), Some(d(1, 22))));
    let left = with_user(&w.db.app, w.lead, async |c| {
        suggestions(c, w.p, d(1, 6)).await
    })
    .await
    .unwrap();
    assert!(left.iter().all(|s| s.cause != Cause::ClientLate));
    assert_eq!(
        w.n("select count(*) from app.project_history where kind = 'dates_shifted'")
            .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_studio_late_on_agreed_dates_asks_the_client_once(pool: PgPool) {
    let w = w(pool).await;
    // Mon 18 Jan: Hero film (due Fri 15) is not done; Look was approved.
    sqlx::query("update app.milestones set status = 'done', completed_at = now() where id = $1")
        .bind(w.look.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.milestones set status = 'done', completed_at = now() where id = $1")
        .bind(w.grade.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let all = with_user(&w.db.app, w.lead, async |c| {
        db::delays::suggestions_for(c, w.p, d(1, 18), Some(d(1, 19))).await
    })
    .await
    .unwrap();
    let s = all
        .iter()
        .find(|s| s.cause == Cause::StudioLate)
        .expect("the studio is late on Hero film");
    assert_eq!((s.milestone, s.due_on, s.days), (w.hero, d(1, 15), 2));
    assert!(s.asks_client);
    let shown: Vec<(Uuid, NaiveDate)> = s
        .moves
        .iter()
        .map(|m| (m.milestone_id, m.due_to()))
        .collect();
    let input = MoveInput {
        cause: Cause::StudioLate,
        subject: w.hero.as_uuid(),
        days: 0,
        scope: Scope::FromHere,
        expected_on: Some(d(1, 19)),
        shown,
        note: None,
    };
    // Agreed dates never move on the studio's word alone.
    let o = with_user(&w.db.app, w.lead, async |c| {
        move_dates(c, w.p, &input, w.lead, t(1, 18)).await
    })
    .await
    .unwrap();
    assert_eq!(o, MoveOutcome::Refused("needs_client"));
    let o = with_user(&w.db.app, w.lead, async |c| {
        ask_client(
            c,
            w.p,
            &input,
            "We need a little more time on Hero film to get it right.",
            None,
            w.lead,
            t(1, 18),
        )
        .await
    })
    .await
    .unwrap();
    let MoveOutcome::Asked {
        group, requests, ..
    } = o
    else {
        panic!("{o:?}");
    };
    assert_eq!(requests, 2, "Hero film and Delivery");
    assert_eq!(
        w.dates(w.delivery).await,
        (d(1, 22), Some(d(1, 22))),
        "nothing moved yet"
    );
    // The client approves the ask with one press.
    let o = with_user(&w.db.app, w.cl, async |c| {
        decide_group(c, w.p, group, true, None, w.cl, None, t(1, 18)).await
    })
    .await
    .unwrap();
    assert_eq!(o, GroupOutcome::Decided { requests: 2 });
    assert_eq!(w.dates(w.hero).await.1, Some(d(1, 19)));
    assert_eq!(w.dates(w.delivery).await, (d(1, 26), Some(d(1, 26))));
    // Answered: nothing is pending, nothing more is suggested for Hero film.
    assert_eq!(
        w.n("select count(*) from app.date_change_requests where status = 'pending'")
            .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_pause_stops_the_clock_and_moves_the_dates_on_resume(pool: PgPool) {
    let w = w(pool).await;
    w.late_answer(d(1, 7)).await;
    let o = with_user(&w.db.app, w.lead, async |c| {
        pause(
            c,
            w.p,
            Some("Waiting for the new packaging artwork."),
            w.lead,
            t(1, 11),
        )
        .await
    })
    .await
    .unwrap();
    assert!(matches!(o, PauseOutcome::Paused(_)), "{o:?}");
    let again = with_user(&w.db.app, w.lead, async |c| {
        pause(c, w.p, None, w.lead, t(1, 12)).await
    })
    .await
    .unwrap();
    assert_eq!(again, PauseOutcome::Refused("already_paused"));
    // On hold: nothing is suggested, the project is not late, the client reads the pause.
    let all = with_user(&w.db.app, w.lead, async |c| {
        suggestions(c, w.p, d(1, 20)).await
    })
    .await
    .unwrap();
    assert!(all.is_empty(), "{all:?}");
    let facts = with_user(&w.db.app, w.lead, async |c| {
        db::projects::facts(c, w.p).await
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        domain::planning::health(&facts.planning(), d(1, 20)),
        domain::planning::Health::OnTrack
    );
    let seen: i64 = with_user(&w.db.app, w.cl, async |c| {
        sqlx::query_scalar("select count(*) from app.project_pauses")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(seen, 1);

    // Mon 25 Jan: 10 working days paused.
    let plan = with_user(&w.db.app, w.lead, async |c| {
        resume_plan(c, w.p, d(1, 25)).await
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(plan.days, 10);
    let o = with_user(&w.db.app, w.lead, async |c| {
        resume(c, w.p, true, 9, w.lead, t(1, 25)).await
    })
    .await
    .unwrap();
    assert_eq!(o, ResumeOutcome::Changed { days: 10 });
    let o = with_user(&w.db.app, w.lead, async |c| {
        resume(c, w.p, true, 10, w.lead, t(1, 25)).await
    })
    .await
    .unwrap();
    assert!(
        matches!(
            o,
            ResumeOutcome::Resumed {
                days: 10,
                moved: true,
                ..
            }
        ),
        "{o:?}"
    );
    assert_eq!(w.dates(w.delivery).await, (d(2, 5), Some(d(2, 5))));
    assert_eq!(
        w.n("select count(*) from app.project_history \
             where kind in ('project_paused', 'project_resumed')")
            .await,
        2
    );
    // The paused days never count against the client: Thu 7 Jan arrived 3 days late, the
    // pause does not add to it.
    let all = with_user(&w.db.app, w.lead, async |c| {
        suggestions(c, w.p, d(1, 25)).await
    })
    .await
    .unwrap();
    let late = all.iter().find(|s| s.cause == Cause::ClientLate).unwrap();
    assert_eq!(late.days, 3);
}

/// The client says no to the ask: the dates stand, and the studio is still late, so the portal
/// suggests again (an ask by itself decides nothing).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_declined_ask_is_suggested_again(pool: PgPool) {
    let w = w(pool).await;
    sqlx::query(
        "update app.milestones set status = 'done', completed_at = now() where id = any($1)",
    )
    .bind(vec![w.look.as_uuid(), w.grade.as_uuid()])
    .execute(&w.db.admin)
    .await
    .unwrap();
    let read = async || {
        with_user(&w.db.app, w.lead, async |c| {
            suggestions(c, w.p, d(1, 18)).await
        })
        .await
        .unwrap()
    };
    let s = read().await.remove(0);
    assert_eq!(s.cause, Cause::StudioLate);
    let input = MoveInput {
        cause: Cause::StudioLate,
        subject: w.hero.as_uuid(),
        days: 0,
        scope: Scope::FromHere,
        expected_on: s.expected_on,
        shown: s
            .moves
            .iter()
            .map(|m| (m.milestone_id, m.due_to()))
            .collect(),
        note: None,
    };
    let o = with_user(&w.db.app, w.lead, async |c| {
        ask_client(
            c,
            w.p,
            &input,
            "A little more time, please.",
            None,
            w.lead,
            t(1, 18),
        )
        .await
    })
    .await
    .unwrap();
    let MoveOutcome::Asked { group, .. } = o else {
        panic!("{o:?}");
    };
    assert!(read().await.is_empty(), "nothing more while it waits");
    let o = with_user(&w.db.app, w.cl, async |c| {
        decide_group(c, w.p, group, false, None, w.cl, None, t(1, 18)).await
    })
    .await
    .unwrap();
    assert_eq!(o, GroupOutcome::Decided { requests: 2 });
    assert_eq!(w.dates(w.hero).await, (d(1, 15), Some(d(1, 15))));
    assert_eq!(read().await.len(), 1, "still late: suggested again");
}

/// Dates kept on resume: the client's own feedback day still moves by the paused days, since
/// their clock stood still.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_feedback_day_moves_with_the_pause_even_when_the_dates_are_kept(pool: PgPool) {
    let w = w(pool).await;
    let version =
        w.s.version(NewVersion::internal(w.look, 1, w.lead))
            .await
            .unwrap();
    let due = async |on: NaiveDate| {
        sqlx::query("update app.versions set feedback_due_on = $2 where id = $1")
            .bind(version)
            .bind(on)
            .execute(&w.db.admin)
            .await
            .unwrap();
    };
    let now_due = async || -> NaiveDate {
        sqlx::query_scalar("select feedback_due_on from app.versions where id = $1")
            .bind(version)
            .fetch_one(&w.db.admin)
            .await
            .unwrap()
    };
    let hold = async |from: u32, to: u32, days: u32| {
        with_user(&w.db.app, w.lead, async |c| {
            pause(c, w.p, None, w.lead, t(1, from)).await
        })
        .await
        .unwrap();
        let o = with_user(&w.db.app, w.lead, async |c| {
            resume(c, w.p, false, days, w.lead, t(1, to)).await
        })
        .await
        .unwrap();
        assert!(
            matches!(o, ResumeOutcome::Resumed { moved: false, .. }),
            "{o:?}"
        );
    };
    due(d(1, 13)).await;
    hold(11, 14, 3).await;
    assert_eq!(now_due().await, d(1, 18));
    assert_eq!(w.dates(w.delivery).await, (d(1, 22), Some(d(1, 22))));
    // Passed before the pause: it was late already, and stays so.
    due(d(1, 14)).await;
    hold(18, 20, 2).await;
    assert_eq!(now_due().await, d(1, 14));
}
