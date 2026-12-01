//! Plan 5 S3: a schedule change that crosses a client date. "Ask the client" raises a move
//! request and leaves the bar; "They already agreed: record it" records the client's agreement
//! (Plan 3B's primitive) and moves the bar in the same transaction. Owner answer 3: when the
//! client approves a move, the bar extends to the new client date by itself.
//!
//! `cargo test -p db --test it schedule_crossing::`

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::date_changes::DecideOutcome;
use db::schedule_change::{
    AssigneeChange, ChangeInput, ChangeOutcome, CrossingChoice, Expected, Item, change,
    extend_after_approval,
};
use db::testing::{MemberStatus, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{DateChangeId, MilestoneId, ProjectId, TaskId, UserId};
use domain::on_behalf::{Agreement, Channel};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use domain::schedule::{Consent, Span};
use sqlx::PgPool;
use uuid::Uuid;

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

fn agreement() -> Agreement {
    Agreement {
        via: Channel::Call,
        agreed_on: d(11, 19),
        note: "Agreed on the Thursday call".into(),
    }
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    arjun: UserId,
    riya: UserId,
    project: ProjectId,
    /// A review milestone, 1-8 Dec, its client date 10 Dec.
    review: MilestoneId,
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
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let client_role = s
        .role(
            Side::Client,
            "Client lead",
            None,
            &[Cap::ProjectView, Cap::DateChangeDecide],
        )
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", lead_role).await.unwrap();
    let arjun = s
        .staff("Arjun", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let project = s.project(company, "KES-1", "Alpha").await.unwrap();
    s.member(project, riya, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    let review = s
        .milestone(
            project,
            0,
            "Layout review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 8),
        )
        .await
        .unwrap();
    s.agree(review, d(12, 10)).await.unwrap();
    set_plan(&s, project, "confirmed").await;
    World {
        db,
        s,
        lead,
        arjun,
        riya,
        project,
        review,
    }
}

async fn set_plan(s: &StudioFixture, project: ProjectId, status: &str) {
    sqlx::query("update app.projects set plan_status = $2 where id = $1")
        .bind(project.as_uuid())
        .bind(status)
        .execute(&s.admin)
        .await
        .unwrap();
}

fn move_milestone(
    m: MilestoneId,
    seen: Span,
    to: Span,
    crossing: Option<CrossingChoice>,
) -> ChangeInput {
    ChangeInput {
        item: Item::Milestone(m),
        dates: Some(to),
        assignee: None,
        expected: Expected {
            span: seen,
            assignees: vec![],
        },
        accept: vec![],
        may_extend_milestone: true,
        crossing,
    }
}

fn ask() -> Option<CrossingChoice> {
    Some(CrossingChoice::Ask {
        reason: "The lighting needs two more days".into(),
    })
}

fn record() -> Option<CrossingChoice> {
    Some(CrossingChoice::Record {
        agreement: agreement(),
        reason: None,
    })
}

async fn run(w: &World, input: &ChangeInput) -> ChangeOutcome {
    with_user(&w.db.app, w.lead, async |c| {
        change(c, w.project, input, w.lead, today(), t0()).await
    })
    .await
    .unwrap()
}

/// (planned_start, planned_end, agreed_date)
async fn milestone(w: &World, m: MilestoneId) -> (NaiveDate, NaiveDate, Option<NaiveDate>) {
    sqlx::query_as(
        "select planned_start, planned_end, agreed_date from app.milestones where id = $1",
    )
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

async fn count(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&w.s.admin).await.unwrap()
}

/// Nothing of a crossing was written: no request, no record, no history.
async fn nothing_written(w: &World) {
    assert_eq!(
        count(w, "select count(*) from app.date_change_requests").await,
        0
    );
    assert_eq!(
        count(w, "select count(*) from app.on_behalf_records").await,
        0
    );
    assert_eq!(
        count(w, "select count(*) from app.project_history").await,
        0
    );
    assert_eq!(
        count(
            w,
            "select count(*) from app.audit_events where action like 'date_change.%' \
             or action like 'milestone.%'"
        )
        .await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ask_raises_a_move_request_and_keeps_dates(pool: PgPool) {
    let w = world(pool).await;
    let out = run(
        &w,
        &move_milestone(
            w.review,
            span(d(12, 1), d(12, 8)),
            span(d(12, 5), d(12, 12)),
            ask(),
        ),
    )
    .await;
    let ChangeOutcome::Applied {
        requested: Some(id),
        recorded: None,
        shifted_tasks: 0,
        ..
    } = out
    else {
        panic!("expected a request, got {out:?}");
    };
    // The bar did not move; the client date waits for the client.
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 1), d(12, 8), Some(d(12, 10)))
    );
    let row: (String, String, NaiveDate, Option<NaiveDate>, String, Uuid) = sqlx::query_as(
        "select kind, status, from_date, to_date, reason, milestone_id from app.date_change_requests \
         where id = $1",
    )
    .bind(id.as_uuid())
    .fetch_one(&w.s.admin)
    .await
    .unwrap();
    assert_eq!(
        row,
        (
            "move".into(),
            "pending".into(),
            d(12, 10),
            Some(d(12, 12)),
            "The lighting needs two more days".into(),
            w.review.as_uuid()
        )
    );
    assert_eq!(
        count(
            &w,
            "select count(*) from app.audit_events where action = 'milestone.updated'"
        )
        .await,
        0,
        "no dates were written"
    );

    // Asking again while that one waits is refused, and writes nothing more.
    let again = run(
        &w,
        &move_milestone(
            w.review,
            span(d(12, 1), d(12, 8)),
            span(d(12, 5), d(12, 13)),
            ask(),
        ),
    )
    .await;
    assert_eq!(again, ChangeOutcome::Refused("request_pending"));
    assert_eq!(
        count(&w, "select count(*) from app.date_change_requests").await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ask_applies_the_assignee_part(pool: PgPool) {
    let w = world(pool).await;
    let mut input = move_milestone(
        w.review,
        span(d(12, 1), d(12, 8)),
        span(d(12, 1), d(12, 12)),
        ask(),
    );
    input.assignee = Some(AssigneeChange {
        from: None,
        to: Some(w.arjun),
    });
    let out = run(&w, &input).await;
    assert!(
        matches!(
            out,
            ChangeOutcome::Applied {
                requested: Some(_),
                ..
            }
        ),
        "{out:?}"
    );
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 1), d(12, 8), Some(d(12, 10)))
    );
    let who: Vec<Uuid> =
        sqlx::query_scalar("select user_id from app.milestone_assignees where milestone_id = $1")
            .bind(w.review.as_uuid())
            .fetch_all(&w.s.admin)
            .await
            .unwrap();
    assert_eq!(who, vec![w.arjun.as_uuid()], "reassigning is always free");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_moves_agreed_then_dates_atomically(pool: PgPool) {
    let w = world(pool).await;
    let t =
        w.s.task(w.review, 0, "Blocking", d(12, 2), d(12, 4), Some(w.arjun))
            .await
            .unwrap();
    // A shift of four days past the client date, recorded as agreed.
    let out = run(
        &w,
        &move_milestone(
            w.review,
            span(d(12, 1), d(12, 8)),
            span(d(12, 5), d(12, 12)),
            record(),
        ),
    )
    .await;
    let ChangeOutcome::Applied {
        recorded: Some(id),
        requested: None,
        shifted_tasks: 1,
        ..
    } = out
    else {
        panic!("expected a recorded move, got {out:?}");
    };
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 5), d(12, 12), Some(d(12, 12)))
    );
    assert_eq!(
        task_span(&w, t).await,
        (d(12, 6), d(12, 8)),
        "its tasks moved with it"
    );
    // One request, approved and recorded for the client, one record, one history row.
    let (status, record): (String, Option<Uuid>) =
        sqlx::query_as("select status, on_behalf_id from app.date_change_requests where id = $1")
            .bind(id.as_uuid())
            .fetch_one(&w.s.admin)
            .await
            .unwrap();
    assert_eq!(status, "approved");
    assert!(record.is_some());
    assert_eq!(
        count(&w, "select count(*) from app.on_behalf_records").await,
        1
    );
    let history: Vec<(String, bool)> = sqlx::query_as(
        "select kind, on_behalf_id is not null from app.project_history where project_id = $1",
    )
    .bind(w.project.as_uuid())
    .fetch_all(&w.s.admin)
    .await
    .unwrap();
    assert_eq!(history, vec![("date_change_approved".to_string(), true)]);
    let audits: Vec<(String, serde_json::Value)> = sqlx::query_as(
        "select action, data from app.audit_events \
         where action like 'date_change.%' or action like 'milestone.%' order by id",
    )
    .fetch_all(&w.s.admin)
    .await
    .unwrap();
    let actions: Vec<&str> = audits.iter().map(|(a, _)| a.as_str()).collect();
    assert_eq!(
        actions,
        [
            "date_change.requested",
            "date_change.approved",
            "milestone.updated"
        ]
    );
    assert!(audits[1].1["on_behalf"]["id"].is_string());
    let moved = &audits[2].1;
    assert_eq!(moved["source"], "schedule");
    assert_eq!(moved["before"]["agreed_date"], "2026-12-10");
    assert_eq!(moved["after"]["agreed_date"], "2026-12-12");
    assert_eq!(moved["after"]["planned_end"], "2026-12-12");
    assert_eq!(moved["recorded"], serde_json::json!(id));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_refusal_writes_nothing(pool: PgPool) {
    let w = world(pool).await;
    // Out of order: a delivery due 11 Dec comes after the review; moving the review to 12 Dec
    // would put it after the delivery.
    let delivery =
        w.s.milestone(
            w.project,
            1,
            "Final delivery",
            MilestoneKind::Delivery,
            d(12, 9),
            d(12, 11),
        )
        .await
        .unwrap();
    w.s.agree(delivery, d(12, 11)).await.unwrap();
    let out = run(
        &w,
        &move_milestone(
            w.review,
            span(d(12, 1), d(12, 8)),
            span(d(12, 5), d(12, 12)),
            record(),
        ),
    )
    .await;
    assert_eq!(out, ChangeOutcome::Refused("dates_out_of_order"));
    nothing_written(&w).await;
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 1), d(12, 8), Some(d(12, 10)))
    );

    // A resize that strands a task fails the full re-check, before anything is recorded.
    w.s.task(w.review, 0, "Blocking", d(12, 1), d(12, 2), None)
        .await
        .unwrap();
    let out = run(
        &w,
        &move_milestone(
            w.review,
            span(d(12, 1), d(12, 8)),
            span(d(12, 3), d(12, 12)),
            record(),
        ),
    )
    .await;
    assert_eq!(out, ChangeOutcome::Refused("tasks_outside_milestone"));
    nothing_written(&w).await;

    // What the person saw is stale: nothing is recorded either.
    let out = run(
        &w,
        &move_milestone(
            w.review,
            span(d(12, 1), d(12, 7)),
            span(d(12, 1), d(12, 9)),
            record(),
        ),
    )
    .await;
    assert_eq!(out, ChangeOutcome::Changed);
    nothing_written(&w).await;

    // A constraint failing after the record (the move is applied last) rolls the record back too.
    sqlx::query("delete from app.milestones where id = $1")
        .bind(delivery.as_uuid())
        .execute(&w.s.admin)
        .await
        .unwrap();
    sqlx::query("alter table app.tasks add constraint test_cap check (planned_end < '2026-12-03')")
        .execute(&w.s.admin)
        .await
        .unwrap();
    let input = move_milestone(
        w.review,
        span(d(12, 1), d(12, 8)),
        span(d(12, 5), d(12, 12)),
        record(),
    );
    let res = with_user(&w.db.app, w.lead, async |c| {
        change(c, w.project, &input, w.lead, today(), t0()).await
    })
    .await;
    assert!(res.is_err(), "the task write must fail: {res:?}");
    nothing_written(&w).await;
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 1), d(12, 8), Some(d(12, 10)))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn blocked_when_plan_sent_or_request_pending(pool: PgPool) {
    let w = world(pool).await;
    let input = |c| {
        move_milestone(
            w.review,
            span(d(12, 1), d(12, 8)),
            span(d(12, 5), d(12, 12)),
            c,
        )
    };
    set_plan(&w.s, w.project, "sent").await;
    // Without a choice the question says why; with one, the same code refuses it.
    let ChangeOutcome::NeedsConsent {
        crossing: Some(c), ..
    } = run(&w, &input(None)).await
    else {
        panic!("expected a crossing");
    };
    assert_eq!(c.blocked, Some("plan_sent"));
    assert_eq!(
        run(&w, &input(ask())).await,
        ChangeOutcome::Refused("plan_sent")
    );
    assert_eq!(
        run(&w, &input(record())).await,
        ChangeOutcome::Refused("plan_sent")
    );
    nothing_written(&w).await;

    set_plan(&w.s, w.project, "confirmed").await;
    assert!(matches!(
        run(&w, &input(ask())).await,
        ChangeOutcome::Applied { .. }
    ));
    let ChangeOutcome::NeedsConsent {
        crossing: Some(c), ..
    } = run(&w, &input(None)).await
    else {
        panic!("expected a crossing");
    };
    assert_eq!(c.blocked, Some("request_pending"));
    assert_eq!(
        run(&w, &input(record())).await,
        ChangeOutcome::Refused("request_pending")
    );
    assert_eq!(
        count(&w, "select count(*) from app.on_behalf_records").await,
        0
    );
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 1), d(12, 8), Some(d(12, 10)))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn task_crossing_through_its_milestone(pool: PgPool) {
    let w = world(pool).await;
    let t =
        w.s.task(w.review, 0, "Blocking", d(12, 2), d(12, 4), None)
            .await
            .unwrap();
    let mut input = ChangeInput {
        item: Item::Task(t),
        dates: Some(span(d(12, 6), d(12, 13))),
        assignee: None,
        expected: Expected {
            span: span(d(12, 2), d(12, 4)),
            assignees: vec![],
        },
        accept: vec![],
        may_extend_milestone: true,
        crossing: None,
    };
    // The question carries what recording would also need: the milestone stretches.
    let ChangeOutcome::NeedsConsent {
        crossing: Some(c),
        needs,
        ..
    } = run(&w, &input).await
    else {
        panic!("expected a crossing");
    };
    assert_eq!(
        (c.milestone, c.agreed, c.wanted),
        (w.review, d(12, 10), d(12, 13))
    );
    assert_eq!(needs, vec![Consent::ExtendsMilestone]);
    // Recording without that consent asks again and writes nothing.
    input.crossing = record();
    let out = run(&w, &input).await;
    assert!(
        matches!(&out, ChangeOutcome::NeedsConsent { needs, .. } if needs == &vec![Consent::ExtendsMilestone]),
        "{out:?}"
    );
    nothing_written(&w).await;
    // Without the right to edit the milestone it is refused with its own code (gate C-2),
    // whether recorded or asked.
    input.accept = vec![Consent::ExtendsMilestone];
    input.may_extend_milestone = false;
    assert_eq!(
        run(&w, &input).await,
        ChangeOutcome::Refused("needs_milestone_edit")
    );
    nothing_written(&w).await;
    let asked = ChangeInput {
        crossing: ask(),
        ..input.clone()
    };
    assert_eq!(
        run(&w, &asked).await,
        ChangeOutcome::Refused("needs_milestone_edit")
    );
    let question = ChangeInput {
        crossing: None,
        ..input.clone()
    };
    assert_eq!(
        run(&w, &question).await,
        ChangeOutcome::Refused("needs_milestone_edit")
    );
    nothing_written(&w).await;
    // With both: the client date moves to 13 Dec, the milestone grows, the task moves.
    input.may_extend_milestone = true;
    let out = run(&w, &input).await;
    let ChangeOutcome::Applied {
        recorded: Some(_),
        grown_milestone: Some(grown),
        ..
    } = out
    else {
        panic!("expected a recorded grow, got {out:?}");
    };
    assert_eq!(grown, span(d(12, 1), d(12, 13)));
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 1), d(12, 13), Some(d(12, 13)))
    );
    assert_eq!(task_span(&w, t).await, (d(12, 6), d(12, 13)));

    // Asking for a task: the milestone's request, the task stays.
    let t2 =
        w.s.task(w.review, 1, "Polish", d(12, 10), d(12, 11), None)
            .await
            .unwrap();
    let out = run(
        &w,
        &ChangeInput {
            item: Item::Task(t2),
            dates: Some(span(d(12, 14), d(12, 15))),
            assignee: None,
            expected: Expected {
                span: span(d(12, 10), d(12, 11)),
                assignees: vec![],
            },
            accept: vec![],
            may_extend_milestone: true,
            crossing: ask(),
        },
    )
    .await;
    assert!(
        matches!(
            out,
            ChangeOutcome::Applied {
                requested: Some(_),
                ..
            }
        ),
        "{out:?}"
    );
    assert_eq!(task_span(&w, t2).await, (d(12, 10), d(12, 11)));
    let to: NaiveDate = sqlx::query_scalar(
        "select to_date from app.date_change_requests where status = 'pending' and milestone_id = $1",
    )
    .bind(w.review.as_uuid())
    .fetch_one(&w.s.admin)
    .await
    .unwrap();
    assert_eq!(to, d(12, 15));
}

async fn ask_now(w: &World, to: NaiveDate) -> DateChangeId {
    let out = run(
        w,
        &move_milestone(
            w.review,
            span(d(12, 1), d(12, 8)),
            span(d(12, 1), to),
            ask(),
        ),
    )
    .await;
    let ChangeOutcome::Applied {
        requested: Some(id),
        ..
    } = out
    else {
        panic!("expected a request, got {out:?}");
    };
    id
}

/// The client approves in the portal, and the route extends the bar in the same transaction.
async fn client_approves(w: &World, id: DateChangeId) -> (DecideOutcome, Option<Span>) {
    with_user(&w.db.app, w.riya, async |c| {
        let out = db::date_changes::decide(c, id, true, None, w.riya, t0()).await?;
        let grown = if out == DecideOutcome::Approved {
            extend_after_approval(c, id, w.riya, t0()).await?
        } else {
            None
        };
        Ok::<_, sqlx::Error>((out, grown))
    })
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn approval_extends_the_bar(pool: PgPool) {
    let w = world(pool).await;
    let id = ask_now(&w, d(12, 14)).await;
    let (out, grown) = client_approves(&w, id).await;
    assert_eq!(out, DecideOutcome::Approved);
    assert_eq!(grown, Some(span(d(12, 1), d(12, 14))));
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 1), d(12, 14), Some(d(12, 14)))
    );
    let data: serde_json::Value =
        sqlx::query_scalar("select data from app.audit_events where action = 'milestone.updated'")
            .fetch_one(&w.s.admin)
            .await
            .unwrap();
    assert_eq!(data["source"], "client_approval", "gates P-9, S-2");
    assert_eq!(data["extended_by_approval"], serde_json::json!(id));
    assert_eq!(data["before"]["planned_end"], "2026-12-08");
    assert_eq!(data["after"]["planned_end"], "2026-12-14");
    // Running it again on the same (already applied) request changes nothing.
    let again = with_user(&w.db.app, w.lead, async |c| {
        extend_after_approval(c, id, w.lead, t0()).await
    })
    .await
    .unwrap();
    assert_eq!(again, None);
    assert_eq!(
        count(
            &w,
            "select count(*) from app.audit_events where action = 'milestone.updated'"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_decide_and_schedule_record_race_one_wins(pool: PgPool) {
    let w = world(pool).await;
    let id = ask_now(&w, d(12, 14)).await;
    // While the request waits, the lead records a different agreement from the schedule.
    let input = move_milestone(
        w.review,
        span(d(12, 1), d(12, 8)),
        span(d(12, 1), d(12, 12)),
        record(),
    );
    let (lead, client) = tokio::join!(
        with_user(&w.db.app, w.lead, async |c| {
            change(c, w.project, &input, w.lead, today(), t0()).await
        }),
        with_user(&w.db.app, w.riya, async |c| {
            let out = db::date_changes::decide(c, id, true, None, w.riya, t0()).await?;
            if out == DecideOutcome::Approved {
                extend_after_approval(c, id, w.riya, t0()).await?;
            }
            Ok::<_, sqlx::Error>(out)
        }),
    );
    let (lead, client) = (lead.unwrap(), client.unwrap());
    assert_eq!(client, DecideOutcome::Approved);
    // The lead either found the request waiting, or the bar already moved under them.
    assert!(
        matches!(
            lead,
            ChangeOutcome::Refused("request_pending") | ChangeOutcome::Changed
        ),
        "{lead:?}"
    );
    assert_eq!(
        count(&w, "select count(*) from app.on_behalf_records").await,
        0
    );
    assert_eq!(
        count(
            &w,
            "select count(*) from app.date_change_requests where status = 'approved'"
        )
        .await,
        1
    );
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 1), d(12, 14), Some(d(12, 14)))
    );
}

/// The request a schedule ask raised: (wanted_start, wanted_end, task_id).
async fn wanted(
    w: &World,
    id: DateChangeId,
) -> (Option<NaiveDate>, Option<NaiveDate>, Option<Uuid>) {
    sqlx::query_as(
        "select wanted_start, wanted_end, task_id from app.date_change_requests where id = $1",
    )
    .bind(id.as_uuid())
    .fetch_one(&w.s.admin)
    .await
    .unwrap()
}

/// Gate C-1: a shift asked from the schedule lands exactly where it was dropped once the client
/// agrees: start and end move, and its tasks with it (not only the end).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn schedule_shift_lands_where_dropped_on_approval(pool: PgPool) {
    let w = world(pool).await;
    let t =
        w.s.task(w.review, 0, "Blocking", d(12, 2), d(12, 4), Some(w.arjun))
            .await
            .unwrap();
    w.s.assign(w.project, w.arjun).await.unwrap();
    let out = run(
        &w,
        &move_milestone(
            w.review,
            span(d(12, 1), d(12, 8)),
            span(d(12, 5), d(12, 12)),
            ask(),
        ),
    )
    .await;
    let ChangeOutcome::Applied {
        requested: Some(id),
        ..
    } = out
    else {
        panic!("expected a request, got {out:?}");
    };
    assert_eq!(
        wanted(&w, id).await,
        (Some(d(12, 5)), Some(d(12, 12)), None)
    );
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 1), d(12, 8), Some(d(12, 10))),
        "nothing moved yet"
    );
    let (out, grown) = client_approves(&w, id).await;
    assert_eq!(out, DecideOutcome::Approved);
    assert_eq!(grown, Some(span(d(12, 5), d(12, 12))));
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 5), d(12, 12), Some(d(12, 12)))
    );
    assert_eq!(
        task_span(&w, t).await,
        (d(12, 6), d(12, 8)),
        "its task moved with it"
    );
    // Outside the change window the client still sees no task at all (0025's policies).
    let seen: i64 = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query_scalar("select count(*) from app.tasks")
            .fetch_one(&mut *c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(seen, 0);
    let data: serde_json::Value =
        sqlx::query_scalar("select data from app.audit_events where action = 'milestone.updated'")
            .fetch_one(&w.s.admin)
            .await
            .unwrap();
    assert_eq!(data["source"], "client_approval");
    assert_eq!(data["after"]["planned_start"], "2026-12-05");
    assert_eq!(data["tasks_shifted"][0]["after"]["start"], "2026-12-06");
}

/// Gate C-1: a task asked from the schedule moves to its dragged dates on approval, and its
/// milestone stretches to cover it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn schedule_task_ask_moves_the_task_on_approval(pool: PgPool) {
    let w = world(pool).await;
    let t =
        w.s.task(w.review, 0, "Blocking", d(12, 2), d(12, 4), None)
            .await
            .unwrap();
    let input = ChangeInput {
        item: Item::Task(t),
        dates: Some(span(d(12, 9), d(12, 13))),
        assignee: None,
        expected: Expected {
            span: span(d(12, 2), d(12, 4)),
            assignees: vec![],
        },
        accept: vec![Consent::ExtendsMilestone],
        may_extend_milestone: true,
        crossing: ask(),
    };
    let ChangeOutcome::Applied {
        requested: Some(id),
        ..
    } = run(&w, &input).await
    else {
        panic!("expected a request");
    };
    assert_eq!(
        wanted(&w, id).await,
        (Some(d(12, 9)), Some(d(12, 13)), Some(t.as_uuid()))
    );
    assert_eq!(
        task_span(&w, t).await,
        (d(12, 2), d(12, 4)),
        "the task waits"
    );
    let (_, grown) = client_approves(&w, id).await;
    assert_eq!(grown, Some(span(d(12, 1), d(12, 13))));
    assert_eq!(task_span(&w, t).await, (d(12, 9), d(12, 13)));
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 1), d(12, 13), Some(d(12, 13)))
    );
    let sources: Vec<(String, String)> = sqlx::query_as(
        "select action, data->>'source' from app.audit_events where action in ('milestone.updated', 'task.updated') order by id",
    )
    .fetch_all(&w.s.admin)
    .await
    .unwrap();
    assert_eq!(
        sources,
        vec![
            (
                "milestone.updated".to_string(),
                "client_approval".to_string()
            ),
            ("task.updated".to_string(), "client_approval".to_string()),
        ]
    );
}

/// A request from the project page keeps the owner's literal answer: on approval the
/// milestone's end moves to the new date; its start and tasks stay.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn project_page_request_extends_the_end_only(pool: PgPool) {
    let w = world(pool).await;
    let t =
        w.s.task(w.review, 0, "Blocking", d(12, 2), d(12, 4), None)
            .await
            .unwrap();
    let id = with_user(&w.db.app, w.lead, async |c| {
        db::date_changes::request(
            c,
            w.project,
            &db::date_changes::RequestInput {
                milestone: w.review,
                asked: db::date_changes::Asked::Move(d(12, 14)),
                reason: "More lighting passes".into(),
            },
            w.lead,
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    let db::date_changes::RequestOutcome::Created(id) = id else {
        panic!("{id:?}");
    };
    assert_eq!(wanted(&w, id).await, (None, None, None));
    let (_, grown) = client_approves(&w, id).await;
    assert_eq!(grown, Some(span(d(12, 1), d(12, 14))));
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 1), d(12, 14), Some(d(12, 14)))
    );
    assert_eq!(task_span(&w, t).await, (d(12, 2), d(12, 4)));
}

/// A schedule ask that no longer fits when approved (the milestone was resized meanwhile and a
/// task now sits where the dragged span would not cover it) falls back to extending the end,
/// as a project-page request does.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn schedule_ask_that_no_longer_fits_extends_the_end(pool: PgPool) {
    let w = world(pool).await;
    let out = run(
        &w,
        &move_milestone(
            w.review,
            span(d(12, 1), d(12, 8)),
            span(d(12, 5), d(12, 12)),
            ask(),
        ),
    )
    .await;
    let ChangeOutcome::Applied {
        requested: Some(id),
        ..
    } = out
    else {
        panic!("expected a request, got {out:?}");
    };
    // Meanwhile: the start moves to 3 Dec and a task is added on 3-4 Dec. 5-12 Dec is now a
    // resize that would leave that task outside.
    sqlx::query("update app.milestones set planned_start = '2026-12-03' where id = $1")
        .bind(w.review.as_uuid())
        .execute(&w.s.admin)
        .await
        .unwrap();
    let t =
        w.s.task(w.review, 0, "Late start", d(12, 3), d(12, 4), None)
            .await
            .unwrap();
    let (_, grown) = client_approves(&w, id).await;
    assert_eq!(grown, Some(span(d(12, 3), d(12, 12))));
    assert_eq!(
        milestone(&w, w.review).await,
        (d(12, 3), d(12, 12), Some(d(12, 12)))
    );
    assert_eq!(task_span(&w, t).await, (d(12, 3), d(12, 4)));
}
