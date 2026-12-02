//! Milestone, task and assignee edits under the planning rules, driven as a Lead through the
//! real `xp_app` login.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::milestones::{
    AssignOutcome, EditOutcome, MilestoneInput, MilestonePatch, StatusOutcome, list_assignees,
    list_client, list_studio,
};
use db::tasks::{TaskOutcome, TaskPatch};
use db::testing::{MemberStatus, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::{MilestoneKind, PlanStatus, WorkStatus};
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0)
        .single()
        .expect("valid")
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    artist: UserId,
    riya: UserId,
    project: ProjectId,
    review: MilestoneId,
    internal: MilestoneId,
    delivery: MilestoneId,
}

/// Project with an internal milestone, a review (Dec 6 to 10) and the delivery (Dec 11 to 15).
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
        .role(Side::Client, "Client lead", None, &[Cap::ProjectView])
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", lead_role).await.unwrap();
    let artist = s
        .staff("Arjun", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let project = s.project(company, "KES-1", "Alpha").await.unwrap();
    s.member(project, riya, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    let internal = s
        .milestone(
            project,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let review = s
        .milestone(
            project,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(12, 6),
            d(12, 10),
        )
        .await
        .unwrap();
    let delivery = s
        .milestone(
            project,
            2,
            "Final delivery",
            MilestoneKind::Delivery,
            d(12, 11),
            d(12, 15),
        )
        .await
        .unwrap();
    World {
        db,
        s,
        lead,
        artist,
        riya,
        project,
        review,
        internal,
        delivery,
    }
}

async fn set_plan(w: &World, status: &str) {
    sqlx::query("update app.projects set plan_status = $2 where id = $1")
        .bind(w.project.as_uuid())
        .bind(status)
        .execute(&w.db.admin)
        .await
        .unwrap();
    if status == "sent" {
        sqlx::query(
            "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
             values ($1, $2, 1, 'sent', '{}'::jsonb, $3, now())",
        )
        .bind(w.s.id.as_uuid())
        .bind(w.project.as_uuid())
        .bind(w.lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
}

async fn plan_status(w: &World) -> String {
    sqlx::query_scalar("select plan_status from app.projects where id = $1")
        .bind(w.project.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn snapshot_status(w: &World) -> String {
    sqlx::query_scalar("select status from app.plan_snapshots where project_id = $1")
        .bind(w.project.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn agreed(w: &World, id: MilestoneId) -> Option<NaiveDate> {
    sqlx::query_scalar("select agreed_date from app.milestones where id = $1")
        .bind(id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn update(w: &World, id: MilestoneId, patch: MilestonePatch<'static>) -> EditOutcome {
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::update(c, id, &patch, t0()).await
    })
    .await
    .unwrap()
}

fn applied(plan: PlanStatus) -> EditOutcome {
    EditOutcome::Applied { plan_status: plan }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn draft_plan_edits_are_free(pool: PgPool) {
    let w = world(pool).await;
    let out = update(
        &w,
        w.review,
        MilestonePatch {
            name: Some("Lighting review"),
            planned_start: Some(d(12, 7)),
            planned_end: Some(d(12, 12)),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(out, applied(PlanStatus::Draft));
    let rows = with_user(&w.db.app, w.lead, async |c| list_studio(c, w.project).await)
        .await
        .unwrap();
    let r = rows.iter().find(|m| m.id == w.review).unwrap();
    assert_eq!(
        (r.name.as_str(), r.planned_start, r.planned_end),
        ("Lighting review", d(12, 7), d(12, 12))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn locked_dates_cannot_be_edited_directly(pool: PgPool) {
    let w = world(pool).await;
    w.s.agree(w.review, d(12, 12)).await.unwrap();
    set_plan(&w, "confirmed").await;
    for target in [d(12, 8), d(12, 20)] {
        let out = update(
            &w,
            w.review,
            MilestonePatch {
                agreed_date: Some(Some(target)),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(out, EditOutcome::Refused("date_locked"));
    }
    let out = update(
        &w,
        w.review,
        MilestonePatch {
            agreed_date: Some(None),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(out, EditOutcome::Refused("date_locked"));
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 12)), "unchanged");
    assert_eq!(plan_status(&w).await, "confirmed");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn planned_end_beyond_agreed_is_refused(pool: PgPool) {
    let w = world(pool).await;
    w.s.agree(w.review, d(12, 12)).await.unwrap();
    set_plan(&w, "confirmed").await;
    let beyond = update(
        &w,
        w.review,
        MilestonePatch {
            planned_end: Some(d(12, 13)),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(beyond, EditOutcome::Refused("beyond_agreed_date"));
    // Up to the agreed date, and earlier, is fine.
    for end in [d(12, 12), d(12, 8)] {
        let ok = update(
            &w,
            w.review,
            MilestonePatch {
                planned_end: Some(end),
                ..Default::default()
            },
        )
        .await;
        assert_eq!(ok, applied(PlanStatus::Confirmed), "end {end}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn finishing_early_is_allowed(pool: PgPool) {
    let w = world(pool).await;
    w.s.agree(w.delivery, d(12, 15)).await.unwrap();
    set_plan(&w, "confirmed").await;
    // SPEC-1: a release finishes the delivery; the status write then passes the database guard.
    w.s.released_final(w.delivery, 1, 1, w.lead).await.unwrap();
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::set_status(c, w.delivery, WorkStatus::Done, t0()).await
    })
    .await
    .unwrap();
    assert_eq!(out, StatusOutcome::Refused("delivery_by_release"));
    with_user(&w.db.app, w.lead, async |c| {
        sqlx::query("update app.milestones set status = 'done', completed_at = $2 where id = $1")
            .bind(w.delivery.as_uuid())
            .bind(t0())
            .execute(&mut *c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(
        agreed(&w, w.delivery).await,
        Some(d(12, 15)),
        "the agreed date stands"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn editing_while_sent_withdraws_to_draft(pool: PgPool) {
    let w = world(pool).await;
    set_plan(&w, "sent").await;
    let out = update(
        &w,
        w.review,
        MilestonePatch {
            planned_end: Some(d(12, 11)),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(out, applied(PlanStatus::Draft));
    assert_eq!(plan_status(&w).await, "draft");
    assert_eq!(snapshot_status(&w).await, "withdrawn");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn renaming_a_client_facing_milestone_withdraws_a_sent_plan(pool: PgPool) {
    let w = world(pool).await;
    set_plan(&w, "sent").await;
    let out = update(
        &w,
        w.review,
        MilestonePatch {
            name: Some("Layout v2 review"),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(out, applied(PlanStatus::Draft));
    assert_eq!(snapshot_status(&w).await, "withdrawn");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn internal_edit_while_sent_does_not_withdraw(pool: PgPool) {
    let w = world(pool).await;
    set_plan(&w, "sent").await;
    let out = update(
        &w,
        w.internal,
        MilestonePatch {
            name: Some("Modelling and rigging"),
            planned_end: Some(d(12, 9)),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(out, applied(PlanStatus::Sent));
    assert_eq!(plan_status(&w).await, "sent");
    assert_eq!(snapshot_status(&w).await, "sent");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn adding_a_review_milestone_to_a_confirmed_plan_reopens_it_and_keeps_other_agreed_dates(
    pool: PgPool,
) {
    let w = world(pool).await;
    w.s.agree(w.review, d(12, 10)).await.unwrap();
    w.s.agree(w.delivery, d(12, 15)).await.unwrap();
    set_plan(&w, "confirmed").await;
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::create(
            c,
            w.project,
            MilestoneId::new(),
            &MilestoneInput {
                name: "Extra review",
                kind: MilestoneKind::Review,
                planned_start: d(12, 12),
                planned_end: d(12, 14),
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(out, applied(PlanStatus::Draft));
    assert_eq!(plan_status(&w).await, "draft");
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
    assert_eq!(agreed(&w, w.delivery).await, Some(d(12, 15)));
    // An internal milestone changes nothing about the plan state.
    set_plan(&w, "confirmed").await;
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::create(
            c,
            w.project,
            MilestoneId::new(),
            &MilestoneInput {
                name: "Cleanup",
                kind: MilestoneKind::Internal,
                planned_start: d(12, 2),
                planned_end: d(12, 3),
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(out, applied(PlanStatus::Confirmed));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn removing_the_delivery_milestone_is_refused(pool: PgPool) {
    let w = world(pool).await;
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::delete(c, w.delivery, t0()).await
    })
    .await
    .unwrap();
    assert_eq!(out, EditOutcome::Refused("delivery_required"));
    // A second delivery milestone is refused too.
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::create(
            c,
            w.project,
            MilestoneId::new(),
            &MilestoneInput {
                name: "Another",
                kind: MilestoneKind::Delivery,
                planned_start: d(12, 1),
                planned_end: d(12, 2),
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(out, EditOutcome::Refused("delivery_exists"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn removing_a_review_milestone_reopens_a_confirmed_plan(pool: PgPool) {
    // A review milestone without an agreed date (added after the last confirmation) is removed
    // directly, and that reopens the confirmed plan.
    let w = world(pool).await;
    set_plan(&w, "confirmed").await;
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::delete(c, w.review, t0()).await
    })
    .await
    .unwrap();
    assert_eq!(out, applied(PlanStatus::Draft));
    // Turning one into an internal milestone reopens it too.
    let w2_review =
        w.s.milestone(
            w.project,
            5,
            "Second review",
            MilestoneKind::Review,
            d(12, 7),
            d(12, 9),
        )
        .await
        .unwrap();
    set_plan(&w, "confirmed").await;
    let out = update(
        &w,
        w2_review,
        MilestonePatch {
            kind: Some(MilestoneKind::Internal),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(out, applied(PlanStatus::Draft));
    // With an agreed date neither is a direct edit any more (review C-2): it takes a
    // client-approved change request.
    let w3_review =
        w.s.milestone(
            w.project,
            6,
            "Third review",
            MilestoneKind::Review,
            d(12, 7),
            d(12, 9),
        )
        .await
        .unwrap();
    w.s.agree(w3_review, d(12, 9)).await.unwrap();
    set_plan(&w, "confirmed").await;
    let out = update(
        &w,
        w3_review,
        MilestonePatch {
            kind: Some(MilestoneKind::Internal),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(out, db::milestones::EditOutcome::Refused("date_locked"));
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::delete(c, w3_review, t0()).await
    })
    .await
    .unwrap();
    assert_eq!(out, db::milestones::EditOutcome::Refused("date_locked"));
    assert_eq!(agreed(&w, w3_review).await, Some(d(12, 9)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reorder_rewrites_positions_and_checks_the_set(pool: PgPool) {
    let w = world(pool).await;
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::reorder(c, w.project, &[w.review, w.internal, w.delivery], t0()).await
    })
    .await
    .unwrap();
    assert_eq!(out, applied(PlanStatus::Draft));
    let names: Vec<String> =
        with_user(&w.db.app, w.lead, async |c| list_studio(c, w.project).await)
            .await
            .unwrap()
            .into_iter()
            .map(|m| m.name)
            .collect();
    assert_eq!(names, vec!["Layout review", "Modelling", "Final delivery"]);
    let bad = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::reorder(c, w.project, &[w.review, w.internal], t0()).await
    })
    .await
    .unwrap();
    assert_eq!(bad, EditOutcome::Refused("bad_order"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn task_outside_milestone_is_refused(pool: PgPool) {
    let w = world(pool).await;
    let (inside, before, after, backwards) = with_user(&w.db.app, w.lead, async |c| {
        let inside =
            db::tasks::create(c, w.review, "Blocking", d(12, 6), d(12, 8), None, t0()).await?;
        let before =
            db::tasks::create(c, w.review, "Early", d(12, 5), d(12, 8), None, t0()).await?;
        let after = db::tasks::create(c, w.review, "Late", d(12, 8), d(12, 11), None, t0()).await?;
        let backwards =
            db::tasks::create(c, w.review, "Odd", d(12, 9), d(12, 8), None, t0()).await?;
        Ok::<_, sqlx::Error>((inside, before, after, backwards))
    })
    .await
    .unwrap();
    assert!(matches!(inside, TaskOutcome::Created(_)));
    assert_eq!(before, TaskOutcome::Refused("task_outside_milestone"));
    assert_eq!(after, TaskOutcome::Refused("task_outside_milestone"));
    assert_eq!(backwards, TaskOutcome::Refused("bad_dates"));
    // Updating a task is held to the same window.
    let TaskOutcome::Created(id) = inside else {
        unreachable!()
    };
    let moved = with_user(&w.db.app, w.lead, async |c| {
        db::tasks::update(
            c,
            id,
            &TaskPatch {
                planned_end: Some(d(12, 12)),
                ..Default::default()
            },
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(moved, TaskOutcome::Refused("task_outside_milestone"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_with_tasks_cannot_be_set_done_directly(pool: PgPool) {
    // An internal milestone: a review milestone's status is automatic (Plan 4 D18).
    let w = world(pool).await;
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::tasks::create(c, w.internal, "Blocking", d(12, 2), d(12, 4), None, t0()).await?;
        db::milestones::set_status(c, w.internal, WorkStatus::Done, t0()).await
    })
    .await
    .unwrap();
    assert_eq!(out, StatusOutcome::Refused("has_tasks"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_done_when_all_tasks_done(pool: PgPool) {
    // Plan 4 D18: a review milestone no longer follows its tasks; an internal one does.
    let w = world(pool).await;
    let (a, b) = with_user(&w.db.app, w.lead, async |c| {
        let a =
            db::tasks::create(c, w.internal, "Blocking", d(12, 1), d(12, 3), None, t0()).await?;
        let b =
            db::tasks::create(c, w.internal, "Lighting", d(12, 3), d(12, 5), None, t0()).await?;
        Ok::<_, sqlx::Error>((a, b))
    })
    .await
    .unwrap();
    let (TaskOutcome::Created(a), TaskOutcome::Created(b)) = (a, b) else {
        panic!("tasks not created")
    };
    let status = async |expect: &str| {
        let got: String = sqlx::query_scalar("select status from app.milestones where id = $1")
            .bind(w.internal.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
        assert_eq!(got, expect);
    };
    status("not_started").await;
    with_user(&w.db.app, w.lead, async |c| {
        db::tasks::set_status(c, a, WorkStatus::InProgress, t0()).await
    })
    .await
    .unwrap();
    status("in_progress").await;
    with_user(&w.db.app, w.lead, async |c| {
        db::tasks::set_status(c, a, WorkStatus::Done, t0()).await?;
        db::tasks::set_status(c, b, WorkStatus::Done, t0()).await
    })
    .await
    .unwrap();
    status("done").await;
    let completed: Option<DateTime<Utc>> =
        sqlx::query_scalar("select completed_at from app.milestones where id = $1")
            .bind(w.internal.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(completed, Some(t0()));
    // A finished milestone takes no new task: it would un-finish it (review B3-2).
    let extra = with_user(&w.db.app, w.lead, async |c| {
        db::tasks::create(c, w.internal, "Extra", d(12, 4), d(12, 5), None, t0()).await
    })
    .await
    .unwrap();
    assert_eq!(extra, TaskOutcome::Refused("milestone_done"));
    status("done").await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assigning_an_artist_makes_them_a_project_member(pool: PgPool) {
    let w = world(pool).await;
    // Before: the Assigned-scope artist cannot see the project.
    let seen = with_user(&w.db.app, w.artist, async |c| {
        db::projects::list_studio(c).await
    })
    .await
    .unwrap();
    assert!(seen.is_empty());
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::set_assignees(
            c,
            w.review,
            &[w.artist],
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            w.lead,
            Utc::now(),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(out, AssignOutcome::Applied);
    let seen = with_user(&w.db.app, w.artist, async |c| {
        db::projects::list_studio(c).await
    })
    .await
    .unwrap();
    assert_eq!(seen.len(), 1);
    let names = with_user(&w.db.app, w.lead, async |c| {
        list_assignees(c, w.project).await
    })
    .await
    .unwrap();
    assert_eq!(names, vec![(w.review, w.artist, "Arjun".to_string())]);
    // Replacing the list empties it; with their last assignment gone, the artist's access to
    // the project goes too (review P-4).
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::set_assignees(
            c,
            w.review,
            &[],
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            w.lead,
            Utc::now(),
        )
        .await
    })
    .await
    .unwrap();
    let names = with_user(&w.db.app, w.lead, async |c| {
        list_assignees(c, w.project).await
    })
    .await
    .unwrap();
    assert!(names.is_empty());
    let still = with_user(&w.db.app, w.artist, async |c| {
        db::projects::list_studio(c).await
    })
    .await
    .unwrap();
    assert!(
        still.is_empty(),
        "membership released with the last assignment"
    );
    // Clients and unknown people are not valid assignees.
    let bad = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::set_assignees(
            c,
            w.review,
            &[w.riya],
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            w.lead,
            Utc::now(),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(bad, AssignOutcome::Refused("invalid_assignee"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_milestone_rows_carry_no_internal_dates(pool: PgPool) {
    let w = world(pool).await;
    // A plan that was never sent is invisible to the client.
    let hidden = with_user(&w.db.app, w.riya, async |c| list_client(c, w.project).await)
        .await
        .unwrap();
    assert!(hidden.is_empty());
    set_plan(&w, "sent").await;
    w.s.agree(w.review, d(12, 12)).await.unwrap();
    let rows = with_user(&w.db.app, w.riya, async |c| list_client(c, w.project).await)
        .await
        .unwrap();
    assert_eq!(rows.len(), 3);
    let internal = rows.iter().find(|r| r.id == w.internal).unwrap();
    assert_eq!(
        (internal.planned_start, internal.due_date, internal.agreed),
        (None, None, false)
    );
    let review = rows.iter().find(|r| r.id == w.review).unwrap();
    assert_eq!(
        (review.planned_start, review.due_date, review.agreed),
        (Some(d(12, 6)), Some(d(12, 12)), true)
    );
    let delivery = rows.iter().find(|r| r.id == w.delivery).unwrap();
    assert_eq!(
        (delivery.due_date, delivery.agreed),
        (Some(d(12, 15)), false)
    );
}
