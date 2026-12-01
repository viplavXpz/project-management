//! Plan 5 S2: the schedule's one write path, `db::schedule_change::change`, under the real
//! `xp_app` login. `cargo test -p db --test it schedule_change::`.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::schedule_change::{
    AssigneeChange, ChangeInput, ChangeOutcome, Expected, Item, Warning, change,
};
use db::testing::{StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::studio_offerable_caps;
use domain::ids::{MilestoneId, ProjectId, TaskId, UserId};
use domain::planning::{MilestoneKind, PlanStatus};
use domain::principal::{ProjectScope, Side};
use domain::schedule::{Consent, ItemRef, Span};
use sqlx::PgPool;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 20, 9, 0, 0)
        .single()
        .expect("valid")
}

fn today() -> NaiveDate {
    d(11, 20)
}

fn span(a: NaiveDate, b: NaiveDate) -> Span {
    Span::new(a, b).expect("ordered")
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    arjun: UserId,
    meera: UserId,
    alpha: ProjectId,
    beta: ProjectId,
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let lead_role = s
        .role(
            Side::Studio,
            "Lead",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    let artist_role = s
        .role(
            Side::Studio,
            "Artist",
            Some(ProjectScope::Assigned),
            &[domain::capability::Cap::ProjectView],
        )
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", lead_role).await.unwrap();
    let arjun = s
        .staff("Arjun", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let meera = s
        .staff("Meera", "meera@xperie.nz", artist_role)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let alpha = s.project(company, "KES-1", "Alpha").await.unwrap();
    let beta = s.project(company, "KES-2", "Beta").await.unwrap();
    World {
        db,
        s,
        lead,
        arjun,
        meera,
        alpha,
        beta,
    }
}

async fn assign_whole(w: &World, project: ProjectId, m: MilestoneId, user: UserId) {
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(m.as_uuid())
    .bind(user.as_uuid())
    .bind(w.s.id.as_uuid())
    .bind(project.as_uuid())
    .execute(&w.s.admin)
    .await
    .unwrap();
    w.s.assign(project, user).await.unwrap();
}

fn dates(m: MilestoneId, expected: Span, to: Span) -> ChangeInput {
    ChangeInput {
        item: Item::Milestone(m),
        dates: Some(to),
        assignee: None,
        expected: Expected {
            span: expected,
            assignees: vec![],
        },
        accept: vec![],
        may_extend_milestone: true,
        crossing: None,
    }
}

fn task_dates(t: TaskId, expected: Span, assignee: Option<UserId>, to: Span) -> ChangeInput {
    ChangeInput {
        item: Item::Task(t),
        dates: Some(to),
        assignee: None,
        expected: Expected {
            span: expected,
            assignees: assignee.into_iter().collect(),
        },
        accept: vec![],
        may_extend_milestone: true,
        crossing: None,
    }
}

async fn run(w: &World, project: ProjectId, input: &ChangeInput) -> ChangeOutcome {
    with_user(&w.db.app, w.lead, async |c| {
        change(c, project, input, w.lead, today(), t0()).await
    })
    .await
    .unwrap()
}

async fn milestone_span(w: &World, m: MilestoneId) -> (NaiveDate, NaiveDate) {
    sqlx::query_as("select planned_start, planned_end from app.milestones where id = $1")
        .bind(m.as_uuid())
        .fetch_one(&w.s.admin)
        .await
        .unwrap()
}

async fn task_span(w: &World, t: TaskId) -> (NaiveDate, NaiveDate) {
    sqlx::query_as("select planned_start, planned_end from app.tasks where id = $1")
        .bind(t.as_uuid())
        .fetch_one(&w.s.admin)
        .await
        .unwrap()
}

async fn set_plan(w: &World, project: ProjectId, status: &str) {
    sqlx::query("update app.projects set plan_status = $2 where id = $1")
        .bind(project.as_uuid())
        .bind(status)
        .execute(&w.s.admin)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn shift_with_tasks_is_all_or_nothing(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let t1 =
        w.s.task(m, 0, "Rig", d(12, 1), d(12, 2), None)
            .await
            .unwrap();
    let t2 =
        w.s.task(m, 1, "Bake", d(12, 4), d(12, 5), None)
            .await
            .unwrap();

    // A shift moves the milestone and both tasks, one entry of audit.
    let moved = run(
        &w,
        w.alpha,
        &dates(m, span(d(12, 1), d(12, 5)), span(d(12, 8), d(12, 12))),
    )
    .await;
    let ChangeOutcome::Applied { shifted_tasks, .. } = moved else {
        panic!("expected applied, got {moved:?}");
    };
    assert_eq!(shifted_tasks, 2);
    assert_eq!(milestone_span(&w, m).await, (d(12, 8), d(12, 12)));
    assert_eq!(task_span(&w, t1).await, (d(12, 8), d(12, 9)));
    assert_eq!(task_span(&w, t2).await, (d(12, 11), d(12, 12)));

    // A constraint that fails on the task after the milestone was written rolls it all back.
    sqlx::query("alter table app.tasks add constraint test_cap check (planned_end < '2026-12-20')")
        .execute(&w.s.admin)
        .await
        .unwrap();
    let input = dates(m, span(d(12, 8), d(12, 12)), span(d(12, 18), d(12, 22)));
    let res = with_user(&w.db.app, w.lead, async |c| {
        change(c, w.alpha, &input, w.lead, today(), t0()).await
    })
    .await;
    assert!(res.is_err(), "the task write must fail: {res:?}");
    assert_eq!(
        milestone_span(&w, m).await,
        (d(12, 8), d(12, 12)),
        "the milestone is back"
    );
    assert_eq!(task_span(&w, t1).await, (d(12, 8), d(12, 9)));
    assert_eq!(task_span(&w, t2).await, (d(12, 11), d(12, 12)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn expected_mismatch_is_changed(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    // The dates moved since the person looked.
    let stale = dates(m, span(d(12, 1), d(12, 4)), span(d(12, 8), d(12, 12)));
    assert_eq!(run(&w, w.alpha, &stale).await, ChangeOutcome::Changed);
    // So did the assignees.
    let mut stale = dates(m, span(d(12, 1), d(12, 5)), span(d(12, 8), d(12, 12)));
    stale.expected.assignees = vec![w.arjun];
    assert_eq!(run(&w, w.alpha, &stale).await, ChangeOutcome::Changed);
    assert_eq!(milestone_span(&w, m).await, (d(12, 1), d(12, 5)));
    // The task's assignee too.
    let t =
        w.s.task(m, 0, "Rig", d(12, 1), d(12, 2), Some(w.arjun))
            .await
            .unwrap();
    let stale = task_dates(t, span(d(12, 1), d(12, 2)), None, span(d(12, 2), d(12, 3)));
    assert_eq!(run(&w, w.alpha, &stale).await, ChangeOutcome::Changed);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_changes_one_wins(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let a = dates(m, span(d(12, 1), d(12, 5)), span(d(12, 8), d(12, 12)));
    let b = dates(m, span(d(12, 1), d(12, 5)), span(d(12, 15), d(12, 19)));
    let first = with_user(&w.db.app, w.lead, async |c| {
        change(c, w.alpha, &a, w.lead, today(), t0()).await
    });
    let second = with_user(&w.db.app, w.lead, async |c| {
        change(c, w.alpha, &b, w.lead, today(), t0()).await
    });
    let (x, y) = tokio::join!(first, second);
    let (x, y) = (x.unwrap(), y.unwrap());
    let applied = [&x, &y]
        .iter()
        .filter(|o| matches!(o, ChangeOutcome::Applied { .. }))
        .count();
    let changed = [&x, &y]
        .iter()
        .filter(|o| matches!(o, ChangeOutcome::Changed))
        .count();
    assert_eq!((applied, changed), (1, 1), "{x:?} / {y:?}");
    let now = milestone_span(&w, m).await;
    assert!(
        now == (d(12, 8), d(12, 12)) || now == (d(12, 15), d(12, 19)),
        "exactly one move landed: {now:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn needs_consent_writes_nothing(pool: PgPool) {
    let w = world(pool).await;
    let review =
        w.s.milestone(
            w.alpha,
            0,
            "Layout review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    set_plan(&w, w.alpha, "sent").await;
    let input = dates(review, span(d(12, 1), d(12, 5)), span(d(12, 2), d(12, 6)));
    let out = run(&w, w.alpha, &input).await;
    let ChangeOutcome::NeedsConsent {
        needs, crossing, ..
    } = out
    else {
        panic!("expected needs_consent, got {out:?}");
    };
    assert_eq!(needs, vec![Consent::WithdrawsSentPlan]);
    assert!(crossing.is_none());
    assert_eq!(
        milestone_span(&w, review).await,
        (d(12, 1), d(12, 5)),
        "nothing written"
    );
    let plan: String = sqlx::query_scalar("select plan_status from app.projects where id = $1")
        .bind(w.alpha.as_uuid())
        .fetch_one(&w.s.admin)
        .await
        .unwrap();
    assert_eq!(plan, "sent");
    let audits: i64 =
        sqlx::query_scalar("select count(*) from app.audit_events where action like 'milestone.%'")
            .fetch_one(&w.s.admin)
            .await
            .unwrap();
    assert_eq!(audits, 0);

    // A forged accept for a consent that is not needed changes nothing; the right one applies.
    let mut accepted = input.clone();
    accepted.accept = vec![Consent::WithdrawsSentPlan];
    let out = run(&w, w.alpha, &accepted).await;
    let ChangeOutcome::Applied { plan_status, .. } = out else {
        panic!("expected applied, got {out:?}");
    };
    assert_eq!(plan_status, PlanStatus::Draft);
    assert_eq!(milestone_span(&w, review).await, (d(12, 2), d(12, 6)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn crossing_is_needs_consent_and_writes_nothing(pool: PgPool) {
    let w = world(pool).await;
    let review =
        w.s.milestone(
            w.alpha,
            0,
            "Layout review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 8),
        )
        .await
        .unwrap();
    w.s.agree(review, d(12, 10)).await.unwrap();
    set_plan(&w, w.alpha, "confirmed").await;
    // Even with every consent offered, the agreed date holds.
    let mut input = dates(review, span(d(12, 1), d(12, 8)), span(d(12, 4), d(12, 12)));
    input.accept = vec![Consent::WithdrawsSentPlan, Consent::ExtendsMilestone];
    let out = run(&w, w.alpha, &input).await;
    let ChangeOutcome::NeedsConsent {
        crossing: Some(c), ..
    } = out
    else {
        panic!("expected a crossing, got {out:?}");
    };
    assert_eq!(
        (c.milestone, c.agreed, c.wanted, c.blocked),
        (review, d(12, 10), d(12, 12), None)
    );
    assert_eq!(c.milestone_name, "Layout review");
    assert_eq!(milestone_span(&w, review).await, (d(12, 1), d(12, 8)));
    // A sent plan or a waiting request is said to block it.
    set_plan(&w, w.alpha, "sent").await;
    let ChangeOutcome::NeedsConsent {
        crossing: Some(c), ..
    } = run(&w, w.alpha, &input).await
    else {
        panic!("expected a crossing");
    };
    assert_eq!(c.blocked, Some("plan_sent"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn task_outside_grows_the_milestone_after_consent(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 10),
        )
        .await
        .unwrap();
    let t =
        w.s.task(m, 0, "Rig", d(12, 1), d(12, 3), None)
            .await
            .unwrap();
    let input = task_dates(t, span(d(12, 1), d(12, 3)), None, span(d(12, 8), d(12, 14)));
    let out = run(&w, w.alpha, &input).await;
    assert!(
        matches!(&out, ChangeOutcome::NeedsConsent { needs, .. } if *needs == vec![Consent::ExtendsMilestone]),
        "{out:?}"
    );
    assert_eq!(task_span(&w, t).await, (d(12, 1), d(12, 3)));
    // Without the milestone right the growth is refused with its own code (gate C-2: not the
    // uniform 404, which the web reads as "someone changed it"), even with consent.
    let mut accepted = input.clone();
    accepted.accept = vec![Consent::ExtendsMilestone];
    accepted.may_extend_milestone = false;
    assert_eq!(
        run(&w, w.alpha, &accepted).await,
        ChangeOutcome::Refused("needs_milestone_edit")
    );
    assert_eq!(
        task_span(&w, t).await,
        (d(12, 1), d(12, 3)),
        "nothing written"
    );
    accepted.may_extend_milestone = true;
    let out = run(&w, w.alpha, &accepted).await;
    let ChangeOutcome::Applied {
        grown_milestone, ..
    } = out
    else {
        panic!("expected applied, got {out:?}");
    };
    assert_eq!(grown_milestone, Some(span(d(12, 1), d(12, 14))));
    assert_eq!(task_span(&w, t).await, (d(12, 8), d(12, 14)));
    assert_eq!(milestone_span(&w, m).await, (d(12, 1), d(12, 14)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resize_over_a_task_is_refused(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    w.s.task(m, 0, "Rig", d(12, 4), d(12, 5), None)
        .await
        .unwrap();
    let out = run(
        &w,
        w.alpha,
        &dates(m, span(d(12, 1), d(12, 5)), span(d(12, 1), d(12, 3))),
    )
    .await;
    assert_eq!(out, ChangeOutcome::Refused("tasks_outside_milestone"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn done_and_empty_changes_are_refused(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let same = dates(m, span(d(12, 1), d(12, 5)), span(d(12, 1), d(12, 5)));
    assert_eq!(
        run(&w, w.alpha, &same).await,
        ChangeOutcome::Refused("nothing_to_change")
    );
    sqlx::query("update app.milestones set status = 'done', completed_at = now() where id = $1")
        .bind(m.as_uuid())
        .execute(&w.s.admin)
        .await
        .unwrap();
    let moved = dates(m, span(d(12, 1), d(12, 5)), span(d(12, 2), d(12, 6)));
    assert_eq!(
        run(&w, w.alpha, &moved).await,
        ChangeOutcome::Refused("done_read_only")
    );
    let mut reassign = moved.clone();
    reassign.dates = None;
    reassign.assignee = Some(AssigneeChange {
        from: None,
        to: Some(w.arjun),
    });
    assert_eq!(
        run(&w, w.alpha, &reassign).await,
        ChangeOutcome::Refused("done_read_only")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn forged_ids_from_another_project_are_not_found(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.beta,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let input = dates(m, span(d(12, 1), d(12, 5)), span(d(12, 2), d(12, 6)));
    assert_eq!(run(&w, w.alpha, &input).await, ChangeOutcome::NotFound);
    let unknown = dates(
        MilestoneId::new(),
        span(d(12, 1), d(12, 5)),
        span(d(12, 2), d(12, 6)),
    );
    assert_eq!(run(&w, w.alpha, &unknown).await, ChangeOutcome::NotFound);
    assert_eq!(milestone_span(&w, m).await, (d(12, 1), d(12, 5)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reassign_one_of_several_assignees(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    assign_whole(&w, w.alpha, m, w.arjun).await;
    assign_whole(&w, w.alpha, m, w.lead).await;
    let mut both = vec![w.arjun, w.lead];
    both.sort();
    let input = ChangeInput {
        item: Item::Milestone(m),
        dates: None,
        assignee: Some(AssigneeChange {
            from: Some(w.arjun),
            to: Some(w.meera),
        }),
        expected: Expected {
            span: span(d(12, 1), d(12, 5)),
            assignees: both,
        },
        accept: vec![Consent::RemovesAccess],
        may_extend_milestone: true,
        crossing: None,
    };
    let out = run(&w, w.alpha, &input).await;
    let ChangeOutcome::Applied { released, .. } = out else {
        panic!("expected applied, got {out:?}");
    };
    assert_eq!(
        released,
        vec![w.arjun],
        "Arjun had nothing else on the project"
    );
    let mut now: Vec<UserId> =
        sqlx::query_scalar("select user_id from app.milestone_assignees where milestone_id = $1")
            .bind(m.as_uuid())
            .fetch_all(&w.s.admin)
            .await
            .unwrap()
            .into_iter()
            .map(UserId)
            .collect();
    now.sort();
    let mut want = vec![w.lead, w.meera];
    want.sort();
    assert_eq!(now, want, "only that one assignee was replaced");
    // Naming someone who is not an assignee is refused.
    let mut wrong = input.clone();
    wrong.expected.assignees = want.clone();
    wrong.assignee = Some(AssigneeChange {
        from: Some(w.arjun),
        to: Some(w.arjun),
    });
    assert_eq!(
        run(&w, w.alpha, &wrong).await,
        ChangeOutcome::Refused("nothing_to_change")
    );
    wrong.assignee = Some(AssigneeChange {
        from: Some(w.arjun),
        to: None,
    });
    assert_eq!(
        run(&w, w.alpha, &wrong).await,
        ChangeOutcome::Refused("not_an_assignee")
    );
    // Adding someone already on it has its own code (gate C-4).
    wrong.assignee = Some(AssigneeChange {
        from: None,
        to: Some(w.meera),
    });
    assert_eq!(
        run(&w, w.alpha, &wrong).await,
        ChangeOutcome::Refused("already_assigned")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_with_tasks_cannot_be_reassigned_whole(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    w.s.task(m, 0, "Rig", d(12, 1), d(12, 2), None)
        .await
        .unwrap();
    let input = ChangeInput {
        item: Item::Milestone(m),
        dates: None,
        assignee: Some(AssigneeChange {
            from: None,
            to: Some(w.arjun),
        }),
        expected: Expected {
            span: span(d(12, 1), d(12, 5)),
            assignees: vec![],
        },
        accept: vec![],
        may_extend_milestone: true,
        crossing: None,
    };
    // Gate C-4: the sentence says to give out its tasks, not that it is "done when its tasks are".
    assert_eq!(
        run(&w, w.alpha, &input).await,
        ChangeOutcome::Refused("assign_its_tasks")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reassign_releases_last_assignment(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let t =
        w.s.task(m, 0, "Rig", d(12, 1), d(12, 2), Some(w.arjun))
            .await
            .unwrap();
    w.s.assign(w.alpha, w.arjun).await.unwrap();
    let input = ChangeInput {
        item: Item::Task(t),
        dates: None,
        assignee: Some(AssigneeChange {
            from: Some(w.arjun),
            to: Some(w.meera),
        }),
        expected: Expected {
            span: span(d(12, 1), d(12, 2)),
            assignees: vec![w.arjun],
        },
        accept: vec![Consent::RemovesAccess],
        may_extend_milestone: true,
        crossing: None,
    };
    let out = run(&w, w.alpha, &input).await;
    let ChangeOutcome::Applied { released, .. } = out else {
        panic!("expected applied, got {out:?}");
    };
    assert_eq!(released, vec![w.arjun]);
    let status = |u: UserId| {
        let pool = w.s.admin.clone();
        let p = w.alpha;
        async move {
            sqlx::query_scalar::<_, String>(
                "select status from app.project_members where project_id = $1 and user_id = $2",
            )
            .bind(p.as_uuid())
            .bind(u.as_uuid())
            .fetch_one(&pool)
            .await
            .unwrap()
        }
    };
    assert_eq!(
        status(w.arjun).await,
        "removed",
        "access ends with the last assignment"
    );
    assert_eq!(
        status(w.meera).await,
        "active",
        "the new assignee is a member"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cannot_assign_ended_freelancer(pool: PgPool) {
    let w = world(pool).await;
    let role: domain::ids::RoleId = sqlx::query_scalar::<_, uuid::Uuid>(
        "select role_id from app.studio_memberships where user_id = $1",
    )
    .bind(w.arjun.as_uuid())
    .fetch_one(&w.s.admin)
    .await
    .map(domain::ids::RoleId)
    .unwrap();
    let gone =
        w.s.freelancer("Kavya", "kavya@xperie.nz", role, d(11, 10))
            .await
            .unwrap();
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let t =
        w.s.task(m, 0, "Rig", d(12, 1), d(12, 2), None)
            .await
            .unwrap();
    let input = ChangeInput {
        item: Item::Task(t),
        dates: None,
        assignee: Some(AssigneeChange {
            from: None,
            to: Some(gone),
        }),
        expected: Expected {
            span: span(d(12, 1), d(12, 2)),
            assignees: vec![],
        },
        accept: vec![],
        may_extend_milestone: true,
        crossing: None,
    };
    assert_eq!(
        run(&w, w.alpha, &input).await,
        ChangeOutcome::Refused("invalid_assignee")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assign_from_tray_and_unassign_to_tray(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let t =
        w.s.task(m, 0, "Rig", d(12, 1), d(12, 2), None)
            .await
            .unwrap();
    let assign = ChangeInput {
        item: Item::Task(t),
        dates: None,
        assignee: Some(AssigneeChange {
            from: None,
            to: Some(w.meera),
        }),
        expected: Expected {
            span: span(d(12, 1), d(12, 2)),
            assignees: vec![],
        },
        accept: vec![],
        may_extend_milestone: true,
        crossing: None,
    };
    assert!(matches!(
        run(&w, w.alpha, &assign).await,
        ChangeOutcome::Applied { .. }
    ));
    let who: Option<uuid::Uuid> =
        sqlx::query_scalar("select assignee_user_id from app.tasks where id = $1")
            .bind(t.as_uuid())
            .fetch_one(&w.s.admin)
            .await
            .unwrap();
    assert_eq!(who, Some(w.meera.as_uuid()));
    let unassign = ChangeInput {
        assignee: Some(AssigneeChange {
            from: Some(w.meera),
            to: None,
        }),
        expected: Expected {
            span: span(d(12, 1), d(12, 2)),
            assignees: vec![w.meera],
        },
        accept: vec![Consent::RemovesAccess],
        ..assign.clone()
    };
    let out = run(&w, w.alpha, &unassign).await;
    let ChangeOutcome::Applied { released, .. } = out else {
        panic!("expected applied, got {out:?}");
    };
    assert_eq!(released, vec![w.meera]);

    // A whole milestone, from the tray and back.
    let m2 =
        w.s.milestone(
            w.alpha,
            1,
            "Comp",
            MilestoneKind::Internal,
            d(12, 8),
            d(12, 9),
        )
        .await
        .unwrap();
    let take = ChangeInput {
        item: Item::Milestone(m2),
        dates: None,
        assignee: Some(AssigneeChange {
            from: None,
            to: Some(w.arjun),
        }),
        expected: Expected {
            span: span(d(12, 8), d(12, 9)),
            assignees: vec![],
        },
        accept: vec![],
        may_extend_milestone: true,
        crossing: None,
    };
    assert!(matches!(
        run(&w, w.alpha, &take).await,
        ChangeOutcome::Applied { .. }
    ));
    let leave = ChangeInput {
        assignee: Some(AssigneeChange {
            from: Some(w.arjun),
            to: None,
        }),
        expected: Expected {
            span: span(d(12, 8), d(12, 9)),
            assignees: vec![w.arjun],
        },
        accept: vec![Consent::RemovesAccess],
        ..take.clone()
    };
    assert!(matches!(
        run(&w, w.alpha, &leave).await,
        ChangeOutcome::Applied { .. }
    ));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn warnings_name_double_booking_and_holiday(pool: PgPool) {
    let w = world(pool).await;
    // Wed 2 Dec 2026 is a working day, Thu 3 Dec is a holiday, Sun 6 Dec is never one.
    sqlx::query(
        "insert into app.holidays (studio_id, on_date, name) values ($1, $2, 'Founders day')",
    )
    .bind(w.s.id.as_uuid())
    .bind(d(12, 3))
    .execute(&w.s.admin)
    .await
    .unwrap();
    let busy =
        w.s.milestone(
            w.alpha,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 2),
        )
        .await
        .unwrap();
    assign_whole(&w, w.alpha, busy, w.meera).await;
    let m =
        w.s.milestone(
            w.beta,
            0,
            "Animation",
            MilestoneKind::Internal,
            d(12, 8),
            d(12, 9),
        )
        .await
        .unwrap();
    let t =
        w.s.task(m, 0, "Walk", d(12, 8), d(12, 9), Some(w.meera))
            .await
            .unwrap();
    w.s.assign(w.beta, w.meera).await.unwrap();
    // Move the task (and its milestone, growing it) onto Meera's busy days.
    let mut input = task_dates(
        t,
        span(d(12, 8), d(12, 9)),
        Some(w.meera),
        span(d(12, 2), d(12, 3)),
    );
    input.accept = vec![Consent::ExtendsMilestone];
    let out = run(&w, w.beta, &input).await;
    let ChangeOutcome::Applied { warnings, .. } = out else {
        panic!("expected applied, got {out:?}");
    };
    assert!(
        warnings.contains(&Warning::DoubleBooked {
            person: w.meera,
            span: span(d(12, 2), d(12, 2)),
            with: vec![ItemRef::Milestone(busy)],
        }),
        "{warnings:?}"
    );
    assert!(
        warnings.contains(&Warning::NonWorkingDay {
            date: d(12, 3),
            holiday: Some("Founders day".to_string()),
        }),
        "{warnings:?}"
    );
    // A weekend end has no holiday name.
    let out = run(
        &w,
        w.beta,
        &task_dates(
            t,
            span(d(12, 2), d(12, 3)),
            Some(w.meera),
            span(d(12, 2), d(12, 6)),
        ),
    )
    .await;
    let ChangeOutcome::Applied { warnings, .. } = out else {
        panic!("expected applied, got {out:?}");
    };
    assert!(
        warnings.contains(&Warning::NonWorkingDay {
            date: d(12, 6),
            holiday: None
        }),
        "{warnings:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn audit_has_before_after_and_source(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let t =
        w.s.task(m, 0, "Rig", d(12, 1), d(12, 2), None)
            .await
            .unwrap();
    let out = run(
        &w,
        w.alpha,
        &dates(m, span(d(12, 1), d(12, 5)), span(d(12, 8), d(12, 12))),
    )
    .await;
    assert!(matches!(out, ChangeOutcome::Applied { .. }));
    let rows: Vec<(String, uuid::Uuid, serde_json::Value, Option<uuid::Uuid>)> = sqlx::query_as(
        "select action, target_id, data, actor_user_id from app.audit_events \
         where action like 'milestone.%' or action like 'task.%' order by at, id",
    )
    .fetch_all(&w.s.admin)
    .await
    .unwrap();
    assert_eq!(rows.len(), 1, "one entry for a shift: {rows:?}");
    let (action, target, data, actor) = &rows[0];
    assert_eq!(action, "milestone.updated");
    assert_eq!(*target, m.as_uuid());
    assert_eq!(*actor, Some(w.lead.as_uuid()));
    assert_eq!(data["source"], "schedule");
    assert_eq!(data["project"], serde_json::json!(w.alpha));
    assert_eq!(data["before"]["planned_start"], "2026-12-01");
    assert_eq!(data["after"]["planned_end"], "2026-12-12");
    assert_eq!(
        data["tasks_shifted"],
        serde_json::json!([{
            "task": t,
            "before": {"start": "2026-12-01", "end": "2026-12-02"},
            "after": {"start": "2026-12-08", "end": "2026-12-09"},
        }])
    );
}

/// Gate QA-2: taking someone's last work on a project ends their access to it. That is asked
/// first, naming the person, and nothing is written without the consent.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn taking_someones_last_work_asks_first(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let t =
        w.s.task(m, 0, "Rig", d(12, 1), d(12, 2), Some(w.arjun))
            .await
            .unwrap();
    w.s.assign(w.alpha, w.arjun).await.unwrap();
    let input = ChangeInput {
        item: Item::Task(t),
        dates: None,
        assignee: Some(AssigneeChange {
            from: Some(w.arjun),
            to: Some(w.meera),
        }),
        expected: Expected {
            span: span(d(12, 1), d(12, 2)),
            assignees: vec![w.arjun],
        },
        accept: vec![],
        may_extend_milestone: true,
        crossing: None,
    };
    let out = run(&w, w.alpha, &input).await;
    let ChangeOutcome::NeedsConsent {
        needs,
        crossing: None,
        ..
    } = &out
    else {
        panic!("expected the question, got {out:?}");
    };
    assert_eq!(needs, &vec![Consent::RemovesAccess]);
    assert!(
        matches!(&out, ChangeOutcome::NeedsConsent { removes_access: Some(who), .. } if *who == w.arjun),
        "names the person: {out:?}"
    );
    let who: Option<uuid::Uuid> =
        sqlx::query_scalar("select assignee_user_id from app.tasks where id = $1")
            .bind(t.as_uuid())
            .fetch_one(&w.s.admin)
            .await
            .unwrap();
    assert_eq!(who, Some(w.arjun.as_uuid()), "nothing written");
    let member: String = sqlx::query_scalar(
        "select status from app.project_members where project_id = $1 and user_id = $2",
    )
    .bind(w.alpha.as_uuid())
    .bind(w.arjun.as_uuid())
    .fetch_one(&w.s.admin)
    .await
    .unwrap();
    assert_eq!(member, "active");
    let audits: i64 = sqlx::query_scalar("select count(*) from app.audit_events where action like 'task.%' or action like 'project_member.%'")
        .fetch_one(&w.s.admin)
        .await
        .unwrap();
    assert_eq!(audits, 0);

    // Someone who keeps other work on the project is not asked about.
    let m2 =
        w.s.milestone(
            w.alpha,
            1,
            "Comp",
            MilestoneKind::Internal,
            d(12, 8),
            d(12, 9),
        )
        .await
        .unwrap();
    let t2 =
        w.s.task(m2, 0, "Key", d(12, 8), d(12, 9), Some(w.arjun))
            .await
            .unwrap();
    let out = run(&w, w.alpha, &input).await;
    let ChangeOutcome::Applied { released, .. } = out else {
        panic!("expected applied, got {out:?}");
    };
    assert_eq!(released, vec![], "Arjun still has Key");
    // Now Key is his last: with the consent it is written and his access ends.
    let last = ChangeInput {
        item: Item::Task(t2),
        expected: Expected {
            span: span(d(12, 8), d(12, 9)),
            assignees: vec![w.arjun],
        },
        accept: vec![Consent::RemovesAccess],
        ..input.clone()
    };
    let out = run(&w, w.alpha, &last).await;
    let ChangeOutcome::Applied { released, .. } = out else {
        panic!("expected applied, got {out:?}");
    };
    assert_eq!(released, vec![w.arjun]);
}

/// Gates S-4 / C-3: the warnings read runs in a savepoint: the caller's statement timeout is
/// back afterwards, and a failing read gives no warnings instead of undoing the change.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn warnings_read_never_fails_the_change(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 10),
        )
        .await
        .unwrap();
    let t =
        w.s.task(m, 0, "Rig", d(12, 1), d(12, 2), Some(w.meera))
            .await
            .unwrap();
    w.s.assign(w.alpha, w.meera).await.unwrap();
    let input = task_dates(
        t,
        span(d(12, 1), d(12, 2)),
        Some(w.meera),
        span(d(12, 3), d(12, 4)),
    );
    let (out, timeout) = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query("set local statement_timeout = '37s'")
            .execute(&mut *c)
            .await?;
        let out = change(c, w.alpha, &input, w.lead, today(), t0()).await?;
        let timeout: String = sqlx::query_scalar("show statement_timeout")
            .fetch_one(&mut *c)
            .await?;
        Ok::<_, sqlx::Error>((out, timeout))
    })
    .await
    .unwrap();
    assert!(matches!(out, ChangeOutcome::Applied { .. }), "{out:?}");
    assert_eq!(timeout, "37s", "the read's own 5 s timeout ended with it");

    // The read fails (its calendar table is gone): the change still stands, without warnings.
    sqlx::query("alter table app.holidays rename to holidays_gone")
        .execute(&w.s.admin)
        .await
        .unwrap();
    let again = task_dates(
        t,
        span(d(12, 3), d(12, 4)),
        Some(w.meera),
        span(d(12, 5), d(12, 6)),
    );
    let out = run(&w, w.alpha, &again).await;
    let ChangeOutcome::Applied { warnings, .. } = out else {
        panic!("expected applied, got {out:?}");
    };
    assert_eq!(warnings, vec![]);
    assert_eq!(task_span(&w, t).await, (d(12, 5), d(12, 6)));
}

/// Gate C-7: the double-booked warning is about the moved item's own days, naming only who is
/// on those days, not the whole merged interval.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn double_booked_warning_is_cut_to_the_moved_item(pool: PgPool) {
    let w = world(pool).await;
    let long =
        w.s.milestone(
            w.alpha,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 11),
        )
        .await
        .unwrap();
    assign_whole(&w, w.alpha, long, w.meera).await;
    let early =
        w.s.milestone(
            w.alpha,
            1,
            "Look dev",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 7),
        )
        .await
        .unwrap();
    // Meera is a member of Alpha already: her second whole milestone there.
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) values ($1, $2, $3, $4)",
    )
    .bind(early.as_uuid())
    .bind(w.meera.as_uuid())
    .bind(w.s.id.as_uuid())
    .bind(w.alpha.as_uuid())
    .execute(&w.s.admin)
    .await
    .unwrap();
    let m =
        w.s.milestone(
            w.beta,
            0,
            "Animation",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 20),
        )
        .await
        .unwrap();
    let t =
        w.s.task(m, 0, "Walk", d(12, 14), d(12, 15), Some(w.meera))
            .await
            .unwrap();
    w.s.assign(w.beta, w.meera).await.unwrap();
    // Meera is double-booked 1-7 Dec (Modelling, Look dev); Walk moves onto 8-9 Dec, which
    // runs straight on from it: one merged interval 1-9 Dec for the sweep.
    let out = run(
        &w,
        w.beta,
        &task_dates(
            t,
            span(d(12, 14), d(12, 15)),
            Some(w.meera),
            span(d(12, 8), d(12, 9)),
        ),
    )
    .await;
    let ChangeOutcome::Applied { warnings, .. } = out else {
        panic!("expected applied, got {out:?}");
    };
    let doubles: Vec<&Warning> = warnings
        .iter()
        .filter(|x| matches!(x, Warning::DoubleBooked { .. }))
        .collect();
    assert_eq!(
        doubles,
        vec![&Warning::DoubleBooked {
            person: w.meera,
            span: span(d(12, 8), d(12, 9)),
            with: vec![ItemRef::Milestone(long)],
        }]
    );
}

/// Gate C-8: the lead reassigns a task while its artist sets it Done from My work. Both lock
/// the project, so one goes first and the other sees what it did: never both.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reassign_races_my_work_status(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let t =
        w.s.task(m, 0, "Rig", d(12, 1), d(12, 2), Some(w.arjun))
            .await
            .unwrap();
    w.s.assign(w.alpha, w.arjun).await.unwrap();
    let input = ChangeInput {
        item: Item::Task(t),
        dates: None,
        assignee: Some(AssigneeChange {
            from: Some(w.arjun),
            to: Some(w.meera),
        }),
        expected: Expected {
            span: span(d(12, 1), d(12, 2)),
            assignees: vec![w.arjun],
        },
        accept: vec![Consent::RemovesAccess],
        may_extend_milestone: true,
        crossing: None,
    };
    let (lead, artist) = tokio::join!(
        with_user(&w.db.app, w.lead, async |c| {
            change(c, w.alpha, &input, w.lead, today(), t0()).await
        }),
        with_user(&w.db.app, w.arjun, async |c| {
            db::my_work::set_status(
                c,
                ItemRef::Task(t),
                w.arjun,
                domain::planning::WorkStatus::Done,
                t0(),
            )
            .await
        }),
    );
    let (lead, artist) = (lead.unwrap(), artist.unwrap());
    let (status, who): (String, Option<uuid::Uuid>) =
        sqlx::query_as("select status, assignee_user_id from app.tasks where id = $1")
            .bind(t.as_uuid())
            .fetch_one(&w.s.admin)
            .await
            .unwrap();
    match (&lead, &artist) {
        // The artist first: the task is done, and done work is not reassigned from here.
        (ChangeOutcome::Refused("done_read_only"), db::my_work::StatusOutcome::Applied) => {
            assert_eq!((status.as_str(), who), ("done", Some(w.arjun.as_uuid())));
        }
        // The lead first: it is Meera's now, and Arjun's status change finds nothing.
        (ChangeOutcome::Applied { .. }, db::my_work::StatusOutcome::NotFound) => {
            assert_eq!(
                (status.as_str(), who),
                ("not_started", Some(w.meera.as_uuid()))
            );
        }
        other => panic!("one must win: {other:?}"),
    }
}

/// Gate C-8: a drag on the schedule while someone edits the same milestone on the project page.
/// Both take the project lock: the drag either lands before the edit (which then applies on
/// top) or sees the edit and refuses as changed. Never an error, never half of either.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn drag_races_project_page_edit(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let t =
        w.s.task(m, 0, "Rig", d(12, 1), d(12, 2), None)
            .await
            .unwrap();
    let drag = dates(m, span(d(12, 1), d(12, 5)), span(d(12, 8), d(12, 12)));
    let patch = db::milestones::MilestonePatch {
        planned_start: Some(d(12, 1)),
        planned_end: Some(d(12, 7)),
        ..Default::default()
    };
    let (dragged, edited) = tokio::join!(
        with_user(&w.db.app, w.lead, async |c| {
            change(c, w.alpha, &drag, w.lead, today(), t0()).await
        }),
        with_user(&w.db.app, w.lead, async |c| {
            db::milestones::update(c, m, &patch, t0()).await
        }),
    );
    let (dragged, edited) = (dragged.unwrap(), edited.unwrap());
    let now = milestone_span(&w, m).await;
    match dragged {
        // The edit went first: the drag saw other dates and wrote nothing.
        ChangeOutcome::Changed => {
            assert!(
                matches!(edited, db::milestones::EditOutcome::Applied { .. }),
                "{edited:?}"
            );
            assert_eq!(now, (d(12, 1), d(12, 7)));
            assert_eq!(task_span(&w, t).await, (d(12, 1), d(12, 2)));
        }
        // The drag went first, with its task; the edit then applied to the moved milestone
        // (or refused, its new end stranding the moved task) — either way whole.
        ChangeOutcome::Applied {
            shifted_tasks: 1, ..
        } => {
            assert_eq!(task_span(&w, t).await, (d(12, 8), d(12, 9)));
            match edited {
                db::milestones::EditOutcome::Applied { .. } => {
                    assert_eq!(now, (d(12, 1), d(12, 7)))
                }
                db::milestones::EditOutcome::Refused(_) => assert_eq!(now, (d(12, 8), d(12, 12))),
                other => panic!("{other:?}"),
            }
        }
        other => panic!("{other:?}"),
    }
}
