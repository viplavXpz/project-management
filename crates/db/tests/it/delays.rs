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
use db::testing::{MemberStatus, NewFile, NewVersion, StudioFixture, TestDb};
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
             values ($1, $2, $3, $4, $5, '', 'auto', $7, $6)",
        )
        .bind(self.s.id.as_uuid())
        .bind(self.p.as_uuid())
        .bind(self.look.as_uuid())
        .bind(d(1, 4))
        .bind(arrived)
        .bind(version)
        .bind(arrived.and_hms_opt(8, 0, 0).unwrap().and_utc())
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
        suggestions(c, w.p, t(1, 7)).await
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
        suggestions(c, w.p, t(1, 7)).await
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
        suggestions(c, w.p, t(1, 6)).await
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
        db::delays::suggestions_for(c, w.p, t(1, 18), Some(d(1, 19))).await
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
        suggestions(c, w.p, t(1, 20)).await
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
        suggestions(c, w.p, t(1, 25)).await
    })
    .await
    .unwrap();
    let late = all.iter().find(|s| s.cause == Cause::ClientLate).unwrap();
    assert_eq!(late.days, 3);
}

/// A11 (T6): a review step stays "not started" until its first share, but its task began. Moving
/// the dates on resume keeps the step's start at the task's, so the step's dates stay editable.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_resume_never_moves_a_step_past_its_begun_work(pool: PgPool) {
    let w = w(pool).await;
    let task =
        w.s.task(w.hero, 0, "Lighting", d(1, 13), d(1, 15), Some(w.lead))
            .await
            .unwrap();
    sqlx::query("update app.tasks set status = 'in_progress' where id = $1")
        .bind(task.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let o = with_user(&w.db.app, w.lead, async |c| {
        pause(c, w.p, None, w.lead, t(1, 14)).await
    })
    .await
    .unwrap();
    assert!(matches!(o, PauseOutcome::Paused(_)), "{o:?}");
    let plan = with_user(&w.db.app, w.lead, async |c| {
        resume_plan(c, w.p, d(1, 25)).await
    })
    .await
    .unwrap()
    .unwrap();
    assert!(plan.days > 0);
    let hero = plan
        .moves
        .iter()
        .find(|m| m.milestone_id == w.hero.as_uuid())
        .unwrap();
    assert_eq!(hero.start_to, d(1, 13), "the dialog shows the start kept");
    let o = with_user(&w.db.app, w.lead, async |c| {
        resume(c, w.p, true, plan.days, w.lead, t(1, 25)).await
    })
    .await
    .unwrap();
    assert!(
        matches!(o, ResumeOutcome::Resumed { moved: true, .. }),
        "{o:?}"
    );
    let (start, task_start): (NaiveDate, NaiveDate) = sqlx::query_as(
        "select m.planned_start, t.planned_start from app.milestones m \
         join app.tasks t on t.milestone_id = m.id where m.id = $1",
    )
    .bind(w.hero.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert!(start <= task_start, "T6: {start} after {task_start}");
    assert_eq!(start, d(1, 13));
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
            suggestions(c, w.p, t(1, 18)).await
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

impl W {
    /// The plan is sent to the client as it stands, and confirmed by them when `confirmed`.
    async fn send_plan(&self, confirmed: bool) {
        let mut tx = self.db.admin.begin().await.unwrap();
        sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("update app.milestones set agreed_date = null where project_id = $1")
            .bind(self.p.as_uuid())
            .execute(&mut *tx)
            .await
            .unwrap();
        sqlx::query("update app.projects set plan_status = 'draft' where id = $1")
            .bind(self.p.as_uuid())
            .execute(&mut *tx)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let sent = with_user(&self.db.app, self.lead, async |c| {
            db::plans::send(c, self.p, self.lead, t(12, 1)).await
        })
        .await
        .unwrap();
        assert!(
            matches!(sent, db::plans::SendOutcome::Sent { version: 1, .. }),
            "{sent:?}"
        );
        if confirmed {
            let o = with_user(&self.db.app, self.cl, async |c| {
                db::plans::confirm(c, self.p, 1, self.cl, t(12, 2)).await
            })
            .await
            .unwrap();
            assert!(
                matches!(o, db::plans::ConfirmOutcome::Confirmed { .. }),
                "{o:?}"
            );
        }
    }

    /// The Lead changes the plan and does not send it: "Hero film review" is renamed and the
    /// review "Extra cut" added (before Delivery, which stays last).
    async fn change_the_plan(&self) {
        with_user(&self.db.app, self.lead, async |c| {
            let o = db::milestones::update(
                c,
                self.hero,
                &db::milestones::MilestonePatch {
                    name: Some("Hero film, longer cut"),
                    ..Default::default()
                },
                t(12, 3),
            )
            .await?;
            assert!(
                matches!(o, db::milestones::EditOutcome::Applied { .. }),
                "{o:?}"
            );
            let o = db::milestones::create(
                c,
                self.p,
                MilestoneId(Uuid::now_v7()),
                &db::milestones::MilestoneInput {
                    name: "Extra cut",
                    kind: MilestoneKind::Review,
                    planned_start: d(1, 18),
                    planned_end: d(1, 19),
                },
                t(12, 3),
            )
            .await?;
            assert!(
                matches!(o, db::milestones::EditOutcome::Applied { .. }),
                "{o:?}"
            );
            Ok::<_, sqlx::Error>(())
        })
        .await
        .unwrap();
    }

    /// "Move dates" on the client's late answer; what the screen said of the client's email.
    async fn move_for_the_late_answer(&self) -> bool {
        let s = with_user(&self.db.app, self.lead, async |c| {
            suggestions(c, self.p, t(1, 7)).await
        })
        .await
        .unwrap()
        .into_iter()
        .find(|s| s.cause == Cause::ClientLate)
        .expect("the late answer is suggested");
        let input = MoveInput {
            cause: Cause::ClientLate,
            subject: s.subject,
            days: s.days,
            scope: Scope::FromHere,
            expected_on: None,
            shown: s
                .moves
                .iter()
                .map(|m| (m.milestone_id, m.due_to()))
                .collect(),
            note: None,
        };
        let o = with_user(&self.db.app, self.lead, async |c| {
            move_dates(c, self.p, &input, self.lead, t(1, 7)).await
        })
        .await
        .unwrap();
        assert!(matches!(o, MoveOutcome::Moved { .. }), "{o:?}");
        s.tells_client
    }

    /// Paused Mon 11 Jan, resumed Thu 14 Jan with the dates moved (3 working days).
    async fn hold(&self) {
        with_user(&self.db.app, self.lead, async |c| {
            pause(c, self.p, None, self.lead, t(1, 11)).await
        })
        .await
        .unwrap();
        let o = with_user(&self.db.app, self.lead, async |c| {
            resume(c, self.p, true, 3, self.lead, t(1, 14)).await
        })
        .await
        .unwrap();
        assert!(
            matches!(o, ResumeOutcome::Resumed { moved: true, .. }),
            "{o:?}"
        );
    }

    /// What the client reads of a move: `(step, from, to)` in the history row's facts, from which
    /// their email is written too.
    async fn told(&self, kind: &str) -> Vec<Vec<(String, NaiveDate, NaiveDate)>> {
        let rows: Vec<serde_json::Value> = with_user(&self.db.app, self.cl, async |c| {
            sqlx::query_scalar("select facts from app.project_history where kind = $1")
                .bind(kind)
                .fetch_all(c)
                .await
        })
        .await
        .unwrap();
        let day = |v: &serde_json::Value| v.as_str().unwrap().parse().unwrap();
        rows.iter()
            .map(|f| {
                assert!(!f.to_string().contains("Extra cut"), "{f}");
                assert!(!f.to_string().contains("longer cut"), "{f}");
                f["moves"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|m| {
                        let name = m["milestone_name"].as_str().unwrap().to_string();
                        (name, day(&m["from"]), day(&m["to"]))
                    })
                    .collect()
            })
            .collect()
    }

    /// The step's start and end.
    async fn span(&self, m: MilestoneId) -> (NaiveDate, NaiveDate) {
        sqlx::query_as("select planned_start, planned_end from app.milestones where id = $1")
            .bind(m.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    /// Wed 6 Jan: Look (agreed for Mon 4) comes on Thu 7, 3 working days on; the client is asked.
    async fn ask_for_look(&self) -> Uuid {
        let s = with_user(&self.db.app, self.lead, async |c| {
            db::delays::suggestions_for(c, self.p, t(1, 6), Some(d(1, 7))).await
        })
        .await
        .unwrap()
        .remove(0);
        assert_eq!(
            (s.cause, s.milestone, s.days),
            (Cause::StudioLate, self.look, 3)
        );
        let input = MoveInput {
            cause: Cause::StudioLate,
            subject: self.look.as_uuid(),
            days: 0,
            scope: Scope::FromHere,
            expected_on: Some(d(1, 7)),
            shown: s
                .moves
                .iter()
                .map(|m| (m.milestone_id, m.due_to()))
                .collect(),
            note: None,
        };
        let o = with_user(&self.db.app, self.lead, async |c| {
            ask_client(c, self.p, &input, "More time.", None, self.lead, t(1, 6)).await
        })
        .await
        .unwrap();
        let MoveOutcome::Asked {
            group, requests, ..
        } = o
        else {
            panic!("{o:?}");
        };
        assert_eq!(requests, 3, "Look, Hero film and Delivery");
        group
    }
}

/// The plan the client confirmed is being changed and was not sent again: they hear of the days
/// that moved under the names they know, never of the rename or the new review (review P-14).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_reads_only_the_moves_of_the_plan_they_were_sent(pool: PgPool) {
    let w = w(pool).await;
    w.send_plan(true).await;
    w.change_the_plan().await;
    w.late_answer(d(1, 7)).await;
    assert!(w.move_for_the_late_answer().await, "agreed dates move");
    let line = |n: &str, from, to| (n.to_string(), from, to);
    assert_eq!(
        w.told("dates_shifted").await,
        vec![vec![
            line("Look review", d(1, 4), d(1, 7)),
            line("Hero film review", d(1, 15), d(1, 20)),
            line("Delivery", d(1, 22), d(1, 27)),
        ]]
    );
    w.hold().await;
    assert_eq!(
        w.told("project_resumed").await,
        vec![vec![
            line("Look review", d(1, 7), d(1, 12)),
            line("Hero film review", d(1, 20), d(1, 25)),
            line("Delivery", d(1, 27), d(2, 1)),
        ]]
    );
}

/// Sent, taken back by an edit and never confirmed: the client still reads the plan as sent, so no
/// day of theirs moves and no email says one did.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_hears_nothing_of_moves_they_cannot_see(pool: PgPool) {
    let w = w(pool).await;
    w.send_plan(false).await;
    w.change_the_plan().await;
    w.late_answer(d(1, 7)).await;
    assert!(
        !w.move_for_the_late_answer().await,
        "the screen promises no email"
    );
    assert_eq!(w.dates(w.delivery).await, (d(1, 27), None), "it moved");
    assert!(w.told("dates_shifted").await.is_empty());
    w.hold().await;
    assert_eq!(
        w.told("project_resumed").await,
        vec![vec![]],
        "back on, without a date"
    );
}

/// Until the client says yes nothing moves, internal steps included; a "no" and a second ask do
/// not move them twice. Approved, each step and its tasks move by the working days asked for, over
/// a weekend too.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_ask_moves_every_step_once_when_it_is_approved(pool: PgPool) {
    let w = w(pool).await;
    let task =
        w.s.task(w.delivery, 1, "Masters", d(1, 18), d(1, 20), None)
            .await
            .unwrap();
    let grade = (d(1, 5), d(1, 12));
    let decide = async |group: Uuid, approve: bool| {
        let o = with_user(&w.db.app, w.cl, async |c| {
            decide_group(c, w.p, group, approve, None, w.cl, None, t(1, 6)).await
        })
        .await
        .unwrap();
        assert_eq!(o, GroupOutcome::Decided { requests: 3 });
    };
    let first = w.ask_for_look().await;
    assert_eq!(w.span(w.grade).await, grade, "asked, not moved");
    decide(first, false).await;
    assert_eq!(w.span(w.grade).await, grade);
    let second = w.ask_for_look().await;
    decide(second, true).await;
    assert_eq!(w.dates(w.look).await, (d(1, 7), Some(d(1, 7))));
    assert_eq!(w.span(w.grade).await, (d(1, 8), d(1, 15)), "moved once");
    // Mon 18 - Fri 22 Jan becomes Thu 21 - Wed 27: two calendar days longer.
    assert_eq!(w.span(w.delivery).await, (d(1, 21), d(1, 27)));
    let task: (NaiveDate, NaiveDate) =
        sqlx::query_as("select planned_start, planned_end from app.tasks where id = $1")
            .bind(task.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(task, (d(1, 21), d(1, 25)));
}

/// The requests of an ask answered one by one (the studio recording each): the steps nobody agreed
/// move with the last yes.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_ask_answered_one_by_one_moves_the_rest_with_the_last_yes(pool: PgPool) {
    let w = w(pool).await;
    let group = w.ask_for_look().await;
    let requests: Vec<Uuid> = sqlx::query_scalar(
        "select r.id from app.date_change_requests r join app.milestones m on m.id = r.milestone_id \
         where r.group_id = $1 order by m.position desc",
    )
    .bind(group)
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    for id in requests {
        assert_eq!(w.span(w.grade).await, (d(1, 5), d(1, 12)));
        let id = domain::ids::DateChangeId(id);
        with_user(&w.db.app, w.cl, async |c| {
            let o = db::date_changes::decide(c, id, true, None, w.cl, t(1, 6)).await?;
            assert_eq!(o, db::date_changes::DecideOutcome::Approved);
            db::schedule_change::extend_after_approval(c, id, w.cl, t(1, 6)).await
        })
        .await
        .unwrap();
    }
    assert_eq!(w.span(w.grade).await, (d(1, 8), d(1, 15)));
    assert_eq!(w.span(w.delivery).await, (d(1, 21), d(1, 27)));
}

/// Template dates nobody set move with the rest and stay template dates: the plan still cannot go
/// to the client on them.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_resume_does_not_set_template_dates(pool: PgPool) {
    let w = w(pool).await;
    let mut tx = w.db.admin.begin().await.unwrap();
    sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "update app.milestones set agreed_date = null, dates_placeholder = true \
         where project_id = $1",
    )
    .bind(w.p.as_uuid())
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("update app.projects set plan_status = 'draft' where id = $1")
        .bind(w.p.as_uuid())
        .execute(&mut *tx)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    w.hold().await;
    assert_eq!(w.dates(w.delivery).await.0, d(1, 27));
    let sent = with_user(&w.db.app, w.lead, async |c| {
        db::plans::send(c, w.p, w.lead, t(1, 14)).await
    })
    .await
    .unwrap();
    assert_eq!(sent, db::plans::SendOutcome::Refused("dates_not_set"));
}

impl W {
    /// Look's review with the client: Version 1 shared on Mon 28 Dec, feedback due Mon 4 Jan.
    async fn look_with_client(&self) -> (Uuid, Uuid, Uuid) {
        let slot = self
            .s
            .slot(self.look, 1, "Hero shot", self.lead)
            .await
            .unwrap();
        let file = self
            .s
            .file(NewFile::ready(self.p, "review", "look.mp4", self.lead))
            .await
            .unwrap();
        let version = self
            .s
            .version(NewVersion {
                shared_as: Some(1),
                items: &[(slot, file)],
                ..NewVersion::internal(self.look, 1, self.lead)
            })
            .await
            .unwrap();
        self.s.set_feedback_due(version, d(1, 4)).await.unwrap();
        sqlx::query("update app.versions set review_opened_at = $2 where id = $1")
            .bind(version)
            .bind(t(12, 28))
            .execute(&self.db.admin)
            .await
            .unwrap();
        (version, slot, file)
    }

    async fn zone(&self, user: UserId, tz: &str) {
        sqlx::query(
            "insert into app.notify_profiles (user_id, studio_id, time_zone, time_zone_source) \
             values ($1, $2, $3, 'browser') on conflict (user_id) do update \
             set time_zone = excluded.time_zone",
        )
        .bind(user.as_uuid())
        .bind(self.s.id.as_uuid())
        .bind(tz)
        .execute(&self.db.admin)
        .await
        .unwrap();
    }
}

/// `day` January 2027 at `h:m` IST.
fn ist(day: u32, h: u32, m: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2027, 1, day, h, m, 0).unwrap() - chrono::Duration::minutes(330)
}

/// D15, round 2 (4.1): a client behind IST is late only once their due day is over in their own
/// time. At 09:20 IST on Tue 5 Jan a New York client is still on Mon 4 Jan, their feedback day:
/// no "Client late" and no "Move dates". From their midnight (10:30 IST) the move is offered, by
/// one day. A client in IST is late from the IST midnight.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_behind_ist_is_late_only_after_their_own_due_day(pool: PgPool) {
    let w = w(pool).await;
    let (version, ..) = w.look_with_client().await;
    w.zone(w.cl, "America/New_York").await;
    let late = async |at: DateTime<Utc>| -> Vec<(Uuid, u32)> {
        with_user(&w.db.app, w.lead, async |c| suggestions(c, w.p, at).await)
            .await
            .unwrap()
            .into_iter()
            .filter(|s| s.cause == Cause::ClientLate)
            .map(|s| (s.subject, s.days))
            .collect()
    };
    assert_eq!(late(ist(5, 9, 20)).await, vec![], "still their due day");
    assert_eq!(late(ist(5, 10, 31)).await, vec![(version, 1)]);
    // Moving the dates at 09:20 IST is refused as the banner shows nothing to move.
    let input = MoveInput {
        cause: Cause::ClientLate,
        subject: version,
        days: 1,
        scope: Scope::FromHere,
        expected_on: None,
        shown: vec![],
        note: None,
    };
    let o = with_user(&w.db.app, w.lead, async |c| {
        move_dates(c, w.p, &input, w.lead, ist(5, 9, 20)).await
    })
    .await
    .unwrap();
    assert_eq!(o, MoveOutcome::Refused("not_suggested"));
    w.zone(w.cl, "Asia/Kolkata").await;
    assert_eq!(late(ist(5, 9, 20)).await, vec![(version, 1)]);
}

/// D15, round 2 (4.1, stu suspicion 2): a review a New York client approved in their afternoon of
/// Mon 4 Jan (already Tue 5 Jan in IST) reads "approved Mon 4 Jan", the day the approval counted
/// as arriving on.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_approval_is_dated_by_the_approvers_own_day(pool: PgPool) {
    let w = w(pool).await;
    let (version, slot, file) = w.look_with_client().await;
    w.zone(w.cl, "America/New_York").await;
    sqlx::query(
        "insert into app.approvals (studio_id, project_id, milestone_id, version_id, slot_id, \
         file_id, approved_by, approved_at) \
         select v.studio_id, v.project_id, v.milestone_id, v.id, $2, $3, $4, $5 \
         from app.versions v where v.id = $1",
    )
    .bind(version)
    .bind(slot)
    .bind(file)
    .bind(w.cl.as_uuid())
    .bind(ist(5, 3, 0))
    .execute(&w.db.admin)
    .await
    .unwrap();
    let approved_on = async || {
        with_user(&w.db.app, w.lead, async |c| {
            db::review_state::for_project(c, w.p, domain::principal::Side::Studio).await
        })
        .await
        .unwrap()
        .into_iter()
        .find(|r| r.milestone_id == w.look)
        .and_then(|r| r.approved_on)
    };
    assert_eq!(approved_on().await, Some(d(1, 4)));
    w.zone(w.cl, "Asia/Kolkata").await;
    assert_eq!(approved_on().await, Some(d(1, 5)));
}

/// tc #13: an approved date change lands on a step whose work began: a task done and a task in
/// progress. The step keeps its start (the first begun task's), the begun task keeps its own, and
/// the step can still be edited afterwards.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_approved_move_keeps_begun_work_and_the_step_stays_editable(pool: PgPool) {
    let w = w(pool).await;
    let done =
        w.s.task(w.grade, 0, "Base grade", d(1, 5), d(1, 6), None)
            .await
            .unwrap();
    let going =
        w.s.task(w.grade, 1, "Final grade", d(1, 7), d(1, 12), None)
            .await
            .unwrap();
    sqlx::query("update app.tasks set status = 'done' where id = $1")
        .bind(done.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query("update app.tasks set status = 'in_progress' where id = $1")
        .bind(going.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let group = w.ask_for_look().await;
    let o = with_user(&w.db.app, w.cl, async |c| {
        decide_group(c, w.p, group, true, None, w.cl, None, t(1, 6)).await
    })
    .await
    .unwrap();
    assert_eq!(o, GroupOutcome::Decided { requests: 3 });
    // Three working days on, but the step starts where its work did.
    assert_eq!(w.span(w.grade).await, (d(1, 5), d(1, 15)));
    let task = |id: domain::ids::TaskId| {
        let pool = w.db.admin.clone();
        async move {
            sqlx::query_as::<_, (NaiveDate, NaiveDate)>(
                "select planned_start, planned_end from app.tasks where id = $1",
            )
            .bind(id.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(task(done).await, (d(1, 5), d(1, 6)), "done work stays");
    assert_eq!(task(going).await, (d(1, 7), d(1, 15)), "its start is kept");
    // A later edit of the step is not refused.
    let o = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::update(
            c,
            w.grade,
            &db::milestones::MilestonePatch {
                planned_end: Some(d(1, 18)),
                ..Default::default()
            },
            t(1, 7),
        )
        .await
    })
    .await
    .unwrap();
    assert!(
        matches!(o, db::milestones::EditOutcome::Applied { .. }),
        "{o:?}"
    );
    assert_eq!(w.span(w.grade).await, (d(1, 5), d(1, 18)));
}
