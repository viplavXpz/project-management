//! Planning writes under concurrency and the integrity rules around tasks: every write path
//! takes the project lock first (two connections, real transactions), milestone date edits
//! cannot strand tasks, splitting into tasks keeps the milestone's progress, and the first
//! completion time is kept.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::milestones::{AssignOutcome, EditOutcome, MilestonePatch, StatusOutcome};
use db::tasks::{TaskOutcome, TaskPatch};
use db::templates::{ApplyOutcome, CreateOutcome, TemplateItem};
use db::testing::{StudioFixture, TestDb};
use db::tx::{set_local_user, with_user};
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{MilestoneId, ProjectId, TaskId, UserId};
use domain::planning::{MilestoneKind, PlanStatus, WorkStatus};
use domain::principal::{ProjectScope, Side};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0)
        .single()
        .expect("valid")
}

fn t1() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 9, 0, 0)
        .single()
        .expect("valid")
}

/// How long the second transaction is given to reach (and wait on) the project lock.
const WAIT: Duration = Duration::from_millis(400);

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    artist: UserId,
    arun: UserId,
    project: ProjectId,
    internal: MilestoneId,
    review: MilestoneId,
    delivery: MilestoneId,
}

/// Internal (Dec 1 to 5), review (Dec 6 to 10) and delivery (Dec 11 to 15).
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
    let lead = s.staff("Lena", "lena@xperie.nz", lead_role).await.unwrap();
    let artist = s
        .staff("Arjun", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let arun = s
        .staff("Arun", "arun@xperie.nz", artist_role)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let project = s.project(company, "KES-1", "Alpha").await.unwrap();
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
            // Plan 4 D18: a review milestone's status follows the review, never its tasks or
            // a manual write; these roll-up and locking tests need one that does.
            MilestoneKind::Internal,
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
        arun,
        project,
        internal,
        review,
        delivery,
    }
}

/// A transaction as the Lead, the way `with_user` opens one, left open for the test to commit.
async fn begin(w: &World) -> Transaction<'static, Postgres> {
    let mut tx = w.db.app.begin().await.unwrap();
    set_local_user(&mut tx, w.lead).await.unwrap();
    tx
}

async fn milestone_status(w: &World, id: MilestoneId) -> String {
    sqlx::query_scalar("select status from app.milestones where id = $1")
        .bind(id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn completed_at(w: &World, id: MilestoneId) -> Option<DateTime<Utc>> {
    sqlx::query_scalar("select completed_at from app.milestones where id = $1")
        .bind(id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn assignees(w: &World, id: MilestoneId) -> Vec<Uuid> {
    sqlx::query_scalar(
        "select user_id from app.milestone_assignees where milestone_id = $1 order by user_id",
    )
    .bind(id.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap()
}

async fn task_row(w: &World, id: TaskId) -> (String, Option<Uuid>) {
    sqlx::query_as("select status, assignee_user_id from app.tasks where id = $1")
        .bind(id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

/// Run `second` against a first transaction `t1` that is still open, give it [`WAIT`] to get
/// stuck on a lock, then commit `t1`. Returns `second`'s result and whether it was still
/// waiting when `t1` committed.
async fn while_open<T>(
    t1: Transaction<'static, Postgres>,
    second: impl AsyncFnOnce() -> T,
) -> (T, bool) {
    let finished = AtomicBool::new(false);
    let run_second = async {
        let out = second().await;
        finished.store(true, Ordering::SeqCst);
        out
    };
    let release_first = async {
        tokio::time::sleep(WAIT).await;
        let waiting = !finished.load(Ordering::SeqCst);
        t1.commit().await.unwrap();
        waiting
    };
    tokio::join!(run_second, release_first)
}

// ---- Task 5: the project lock comes first -------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn finishing_the_last_two_tasks_at_once_finishes_the_milestone(pool: PgPool) {
    let w = world(pool).await;
    let a =
        w.s.task(w.review, 0, "Blocking", d(12, 6), d(12, 8), None)
            .await
            .unwrap();
    let b =
        w.s.task(w.review, 1, "Lighting", d(12, 8), d(12, 10), None)
            .await
            .unwrap();
    let mut first = begin(&w).await;
    db::tasks::set_status(&mut first, a, WorkStatus::Done, t0())
        .await
        .unwrap();
    let (out, _) = while_open(first, async || {
        let mut second = begin(&w).await;
        let out = db::tasks::set_status(&mut second, b, WorkStatus::Done, t0())
            .await
            .unwrap();
        second.commit().await.unwrap();
        out
    })
    .await;
    assert_eq!(out, TaskOutcome::Applied);
    assert_eq!(milestone_status(&w, w.review).await, "done");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn task_writes_wait_for_the_project_lock(pool: PgPool) {
    let w = world(pool).await;
    let a =
        w.s.task(w.review, 0, "Blocking", d(12, 6), d(12, 8), None)
            .await
            .unwrap();
    // Each task write, started while another transaction holds the project (here through an
    // edit of a different milestone), must wait for it: the project row is always locked first,
    // so no write path can lock a milestone or task and then wait for the project.
    for which in ["status", "update", "create", "delete"] {
        let mut first = begin(&w).await;
        let out = db::milestones::update(
            &mut first,
            w.internal,
            &MilestonePatch {
                name: Some(which),
                ..Default::default()
            },
            t0(),
        )
        .await
        .unwrap();
        assert!(matches!(out, EditOutcome::Applied { .. }));
        let (ok, waited) = while_open(first, async || {
            let mut second = begin(&w).await;
            let out = match which {
                "status" => {
                    db::tasks::set_status(&mut second, a, WorkStatus::InProgress, t0()).await
                }
                "update" => {
                    db::tasks::update(
                        &mut second,
                        a,
                        &TaskPatch {
                            name: Some("Blocking 2"),
                            ..Default::default()
                        },
                    )
                    .await
                }
                "create" => {
                    db::tasks::create(
                        &mut second,
                        w.review,
                        "Extra",
                        d(12, 9),
                        d(12, 10),
                        None,
                        t0(),
                    )
                    .await
                }
                _ => db::tasks::delete(&mut second, a, t0()).await,
            }
            .unwrap();
            second.commit().await.unwrap();
            !matches!(out, TaskOutcome::Refused(_) | TaskOutcome::NotFound)
        })
        .await;
        assert!(ok, "{which} applied");
        assert!(waited, "task {which} waited for the project lock");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_status_and_assignees_wait_for_the_project_lock(pool: PgPool) {
    let w = world(pool).await;
    for which in ["status", "assignees"] {
        let mut first = begin(&w).await;
        db::milestones::update(
            &mut first,
            w.internal,
            &MilestonePatch {
                name: Some(which),
                ..Default::default()
            },
            t0(),
        )
        .await
        .unwrap();
        let (ok, waited) = while_open(first, async || {
            let mut second = begin(&w).await;
            let ok = match which {
                "status" => {
                    db::milestones::set_status(&mut second, w.review, WorkStatus::InProgress, t0())
                        .await
                        .unwrap()
                        == StatusOutcome::Applied
                }
                _ => {
                    db::milestones::set_assignees(
                        &mut second,
                        w.review,
                        &[w.artist],
                        d(12, 1),
                        w.lead,
                        t0(),
                    )
                    .await
                    .unwrap()
                        == AssignOutcome::Applied
                }
            };
            second.commit().await.unwrap();
            ok
        })
        .await;
        assert!(ok, "{which} applied");
        assert!(waited, "milestone {which} waited for the project lock");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_assignee_lists_do_not_merge(pool: PgPool) {
    let w = world(pool).await;
    let mut first = begin(&w).await;
    db::milestones::set_assignees(&mut first, w.review, &[w.artist], d(12, 1), w.lead, t0())
        .await
        .unwrap();
    let (out, _) = while_open(first, async || {
        let mut second = begin(&w).await;
        let out =
            db::milestones::set_assignees(&mut second, w.review, &[w.arun], d(12, 1), w.lead, t0())
                .await
                .unwrap();
        second.commit().await.unwrap();
        out
    })
    .await;
    assert_eq!(out, AssignOutcome::Applied);
    assert_eq!(
        assignees(&w, w.review).await,
        vec![w.arun.as_uuid()],
        "the later list wins whole"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn double_add_task_never_fails(pool: PgPool) {
    let w = world(pool).await;
    let mut first = begin(&w).await;
    let a = db::tasks::create(
        &mut first,
        w.review,
        "Blocking",
        d(12, 6),
        d(12, 8),
        None,
        t0(),
    )
    .await
    .unwrap();
    assert!(matches!(a, TaskOutcome::Created(_)));
    // The double submit waits for the first, then adds after it (no duplicate position at
    // commit, which used to surface as a 500).
    let (b, _) = while_open(first, async || {
        let mut second = begin(&w).await;
        let out = db::tasks::create(
            &mut second,
            w.review,
            "Blocking",
            d(12, 6),
            d(12, 8),
            None,
            t0(),
        )
        .await;
        let committed = second.commit().await;
        (out, committed)
    })
    .await;
    let (out, committed) = b;
    assert!(matches!(out, Ok(TaskOutcome::Created(_))), "{out:?}");
    assert!(committed.is_ok(), "{committed:?}");
    let positions: Vec<i32> = sqlx::query_scalar(
        "select position from app.tasks where milestone_id = $1 order by position",
    )
    .bind(w.review.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(positions, vec![0, 1]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn double_apply_template_is_refused_not_a_failure(pool: PgPool) {
    let w = world(pool).await;
    let company = w.s.client_company("Falcon").await.unwrap();
    let empty = w.s.project(company, "FAL-1", "Empty").await.unwrap();
    let created = with_user(&w.db.app, w.lead, async |c| {
        db::templates::create(
            c,
            "Film",
            &[
                TemplateItem {
                    name: "Layout".into(),
                    kind: MilestoneKind::Review,
                    length_days: None,
                },
                TemplateItem {
                    name: "Final".into(),
                    kind: MilestoneKind::Delivery,
                    length_days: None,
                },
            ],
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    let CreateOutcome::Created(template) = created else {
        panic!("{created:?}")
    };
    let mut first = begin(&w).await;
    let a = db::templates::apply_to_project(&mut first, template, empty, d(12, 10))
        .await
        .unwrap();
    assert_eq!(a, ApplyOutcome::Applied(2));
    let ((out, committed), _) = while_open(first, async || {
        let mut second = begin(&w).await;
        let out = db::templates::apply_to_project(&mut second, template, empty, d(12, 10)).await;
        let committed = second.commit().await;
        (out, committed)
    })
    .await;
    assert!(matches!(out, Ok(ApplyOutcome::ProjectNotEmpty)), "{out:?}");
    assert!(committed.is_ok(), "{committed:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_project_lock_does_not_block_rows_that_only_reference_the_project(pool: PgPool) {
    let w = world(pool).await;
    let mut first = begin(&w).await;
    db::milestones::update(
        &mut first,
        w.internal,
        &MilestonePatch {
            name: Some("Held"),
            ..Default::default()
        },
        t0(),
    )
    .await
    .unwrap();
    // A foreign-key check (key share on the project row) is compatible with `for no key update`.
    let (_, waited) = while_open(first, async || {
        sqlx::query(
            "insert into app.studio_notes (studio_id, project_id, body, posted_by, posted_at) values ($1, $2, 'hi', $3, now())",
        )
        .bind(w.s.id.as_uuid())
        .bind(w.project.as_uuid())
        .bind(w.lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    })
    .await;
    assert!(
        !waited,
        "a note on the project is not held up by the plan lock"
    );
}

// ---- Task 6: tasks never end up outside their milestone ----------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn shrinking_a_milestone_around_its_tasks_is_refused(pool: PgPool) {
    let w = world(pool).await;
    w.s.task(w.review, 0, "Blocking", d(12, 7), d(12, 9), None)
        .await
        .unwrap();
    let edit = async |patch: MilestonePatch<'static>| {
        with_user(&w.db.app, w.lead, async |c| {
            db::milestones::update(c, w.review, &patch, t0()).await
        })
        .await
        .unwrap()
    };
    let refused = EditOutcome::Refused("tasks_outside_milestone");
    assert_eq!(
        edit(MilestonePatch {
            planned_start: Some(d(12, 8)),
            ..Default::default()
        })
        .await,
        refused
    );
    assert_eq!(
        edit(MilestonePatch {
            planned_end: Some(d(12, 8)),
            ..Default::default()
        })
        .await,
        refused
    );
    // Still covering the task is fine.
    assert_eq!(
        edit(MilestonePatch {
            planned_start: Some(d(12, 7)),
            planned_end: Some(d(12, 9)),
            ..Default::default()
        })
        .await,
        EditOutcome::Applied {
            plan_status: PlanStatus::Draft
        }
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_task_outside_its_milestone_can_still_be_renamed(pool: PgPool) {
    let w = world(pool).await;
    // A task left outside by an older version of the rules.
    let a =
        w.s.task(w.review, 0, "Blocking", d(12, 6), d(12, 10), None)
            .await
            .unwrap();
    sqlx::query("update app.milestones set planned_start = '2026-12-08' where id = $1")
        .bind(w.review.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let run = async |patch: TaskPatch<'static>| {
        with_user(&w.db.app, w.lead, async |c| {
            db::tasks::update(c, a, &patch).await
        })
        .await
        .unwrap()
    };
    assert_eq!(
        run(TaskPatch {
            name: Some("Renamed"),
            ..Default::default()
        })
        .await,
        TaskOutcome::Applied
    );
    assert_eq!(
        run(TaskPatch {
            planned_start: Some(d(12, 6)),
            ..Default::default()
        })
        .await,
        TaskOutcome::Applied,
        "sending the dates it already has is no change"
    );
    assert_eq!(
        run(TaskPatch {
            planned_end: Some(d(12, 9)),
            ..Default::default()
        })
        .await,
        TaskOutcome::Refused("task_outside_milestone"),
        "changed dates must fit"
    );
}

// ---- Task 13: splitting a milestone into tasks -------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn first_split_keeps_an_in_progress_milestone_in_progress(pool: PgPool) {
    let w = world(pool).await;
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::set_status(c, w.review, WorkStatus::InProgress, t0()).await
    })
    .await
    .unwrap();
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::tasks::create(c, w.review, "Blocking", d(12, 6), d(12, 8), None, t0()).await
    })
    .await
    .unwrap();
    let TaskOutcome::Created(a) = out else {
        panic!("{out:?}")
    };
    assert_eq!(milestone_status(&w, w.review).await, "in_progress");
    assert_eq!(
        task_row(&w, a).await.0,
        "in_progress",
        "the first task carries the work already started"
    );
    // A second task starts fresh; the milestone stays in progress.
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::tasks::create(c, w.review, "Lighting", d(12, 8), d(12, 10), None, t0()).await
    })
    .await
    .unwrap();
    let TaskOutcome::Created(b) = out else {
        panic!("{out:?}")
    };
    assert_eq!(task_row(&w, b).await.0, "not_started");
    assert_eq!(milestone_status(&w, w.review).await, "in_progress");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn splitting_a_done_milestone_is_refused(pool: PgPool) {
    let w = world(pool).await;
    // Delivery can be done only on a plan confirmed at least once.
    sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    // Finished as a release leaves it (SPEC-1: never by hand).
    sqlx::query(
        "with p as (update app.projects set delivered_at = $2 where id = $3) \
         update app.milestones set status = 'done', completed_at = $2 where id = $1",
    )
    .bind(w.delivery.as_uuid())
    .bind(t0())
    .bind(w.project.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::tasks::create(c, w.delivery, "Grade", d(12, 11), d(12, 12), None, t1()).await
    })
    .await
    .unwrap();
    assert_eq!(out, TaskOutcome::Refused("milestone_done"));
    assert_eq!(milestone_status(&w, w.delivery).await, "done");
    let delivered: Option<DateTime<Utc>> =
        sqlx::query_scalar("select delivered_at from app.projects where id = $1")
            .bind(w.project.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(delivered, Some(t0()), "the project stays delivered");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn splitting_moves_a_sole_assignee_onto_the_first_task(pool: PgPool) {
    let w = world(pool).await;
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::set_assignees(c, w.review, &[w.artist], d(12, 1), w.lead, t0()).await
    })
    .await
    .unwrap();
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::tasks::create(c, w.review, "Blocking", d(12, 6), d(12, 8), None, t0()).await
    })
    .await
    .unwrap();
    let TaskOutcome::Created(a) = out else {
        panic!("{out:?}")
    };
    assert_eq!(task_row(&w, a).await.1, Some(w.artist.as_uuid()));
    assert!(
        assignees(&w, w.review).await.is_empty(),
        "work is now assigned per task"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn splitting_clears_several_whole_milestone_assignees(pool: PgPool) {
    let w = world(pool).await;
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::set_assignees(c, w.review, &[w.artist, w.arun], d(12, 1), w.lead, t0())
            .await
    })
    .await
    .unwrap();
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::tasks::create(
            c,
            w.review,
            "Blocking",
            d(12, 6),
            d(12, 8),
            Some(w.arun),
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    let TaskOutcome::Created(a) = out else {
        panic!("{out:?}")
    };
    assert_eq!(
        task_row(&w, a).await.1,
        Some(w.arun.as_uuid()),
        "the chosen person stays"
    );
    assert!(assignees(&w, w.review).await.is_empty());
}

// ---- B2-5: the first completion time is kept ---------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn completed_at_keeps_the_first_completion(pool: PgPool) {
    let w = world(pool).await;
    let a =
        w.s.task(w.review, 0, "Blocking", d(12, 6), d(12, 8), None)
            .await
            .unwrap();
    let b =
        w.s.task(w.review, 1, "Lighting", d(12, 8), d(12, 10), None)
            .await
            .unwrap();
    with_user(&w.db.app, w.lead, async |c| {
        db::tasks::set_status(c, a, WorkStatus::Done, t0()).await?;
        db::tasks::set_status(c, b, WorkStatus::Done, t0()).await
    })
    .await
    .unwrap();
    assert_eq!(completed_at(&w, w.review).await, Some(t0()));
    // A later recompute that leaves it done (deleting a done task) keeps the time.
    with_user(&w.db.app, w.lead, async |c| {
        db::tasks::delete(c, b, t1()).await
    })
    .await
    .unwrap();
    assert_eq!(milestone_status(&w, w.review).await, "done");
    assert_eq!(completed_at(&w, w.review).await, Some(t0()));
    // Setting Done again on a milestone without tasks keeps it too.
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::set_status(c, w.internal, WorkStatus::Done, t0()).await?;
        db::milestones::set_status(c, w.internal, WorkStatus::Done, t1()).await
    })
    .await
    .unwrap();
    assert_eq!(completed_at(&w, w.internal).await, Some(t0()));
    // Reopening clears it; finishing again records the new time.
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::set_status(c, w.internal, WorkStatus::InProgress, t1()).await?;
        db::milestones::set_status(c, w.internal, WorkStatus::Done, t1()).await
    })
    .await
    .unwrap();
    assert_eq!(completed_at(&w, w.internal).await, Some(t1()));
}

// ---- B-6: indexes for the per-project and per-milestone lookups --------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lookup_columns_are_indexed(pool: PgPool) {
    let w = world(pool).await;
    for (table, column) in [
        ("tasks", "project_id"),
        ("milestone_assignees", "project_id"),
        ("date_change_requests", "milestone_id"),
        ("client_delay_flags", "milestone_id"),
    ] {
        // An index whose first column is the one looked up.
        let found: bool = sqlx::query_scalar(
            "select exists (select 1 from pg_index i \
                 join pg_class t on t.oid = i.indrelid \
                 join pg_namespace n on n.oid = t.relnamespace \
                 join pg_attribute a on a.attrelid = t.oid and a.attnum = i.indkey[0] \
             where n.nspname = 'app' and t.relname = $1 and a.attname = $2 and i.indpred is null)",
        )
        .bind(table)
        .bind(column)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
        assert!(found, "{table}.{column} has an index");
    }
}

/// RACE-1 leftover: a task write that waited for the project lock finishes its milestone at a
/// time not earlier than what it waited for (the project's latest entry), like a milestone write.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn task_writes_complete_the_milestone_after_the_lock(pool: PgPool) {
    let w = world(pool).await;
    let later = Utc
        .with_ymd_and_hms(2026, 12, 20, 9, 0, 0)
        .single()
        .unwrap();
    for which in ["status", "delete"] {
        let a =
            w.s.task(w.review, 0, "Blocking", d(12, 6), d(12, 8), None)
                .await
                .unwrap();
        let b =
            w.s.task(w.review, 1, "Lighting", d(12, 8), d(12, 10), None)
                .await
                .unwrap();
        sqlx::query(
            "update app.milestones set status = 'not_started', completed_at = null where id = $1",
        )
        .bind(w.review.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
        sqlx::query("update app.tasks set status = 'done' where id = $1")
            .bind(a.as_uuid())
            .execute(&w.db.admin)
            .await
            .unwrap();
        // The entry the write queued behind: the project's latest, later than the caller's clock.
        sqlx::query(
            "insert into app.audit_events (studio_id, action, target_type, target_id, data, at) \
             select studio_id, 'project.updated', 'project', id, '{}'::jsonb, $2 \
             from app.projects where id = $1",
        )
        .bind(w.project.as_uuid())
        .bind(later)
        .execute(&w.db.admin)
        .await
        .unwrap();
        let mut tx = begin(&w).await;
        let out = if which == "status" {
            db::tasks::set_status(&mut tx, b, WorkStatus::Done, t0()).await
        } else {
            db::tasks::delete(&mut tx, b, t0()).await
        }
        .unwrap();
        tx.commit().await.unwrap();
        assert_eq!(out, TaskOutcome::Applied, "{which}");
        assert_eq!(milestone_status(&w, w.review).await, "done", "{which}");
        let at = completed_at(&w, w.review).await.expect("completed_at");
        assert!(at >= later, "{which}: {at} is before {later}");
        for t in [a, b] {
            sqlx::query("delete from app.tasks where id = $1")
                .bind(t.as_uuid())
                .execute(&w.db.admin)
                .await
                .unwrap();
        }
    }
}
