//! Plan 5 S4: My work's reads, under the real `xp_app` login.

use chrono::NaiveDate;
use db::my_work::{is_assignee, mine};
use db::testing::{MemberStatus, StudioFixture, TestDb};
use db::tx::with_user_read_only;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::{MilestoneKind, WorkStatus};
use domain::principal::{ProjectScope, Side};
use domain::schedule::ItemRef;
use sqlx::PgPool;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    me: UserId,
    other: UserId,
    client: UserId,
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
            &[
                Cap::ProjectView,
                Cap::MilestoneViewInternalWork,
                Cap::WorkStatusOwn,
            ],
        )
        .await
        .unwrap();
    let client_role = s
        .role(Side::Client, "Client lead", None, &[Cap::ProjectView])
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", lead_role).await.unwrap();
    let me = s
        .staff("Meera", "meera@xperie.nz", artist_role)
        .await
        .unwrap();
    let other = s
        .staff("Ravi", "ravi@xperie.nz", artist_role)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let client = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let alpha = s.project(company, "KES-1", "Alpha").await.unwrap();
    let beta = s.project(company, "KES-2", "Beta").await.unwrap();
    s.member(alpha, client, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    s.assign(alpha, me).await.unwrap();
    s.assign(alpha, other).await.unwrap();
    s.assign(beta, me).await.unwrap();
    World {
        db,
        s,
        lead,
        me,
        other,
        client,
        alpha,
        beta,
    }
}

async fn assign_whole(s: &StudioFixture, project: ProjectId, m: MilestoneId, user: UserId) {
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(m.as_uuid())
    .bind(user.as_uuid())
    .bind(s.id.as_uuid())
    .bind(project.as_uuid())
    .execute(&s.admin)
    .await
    .unwrap();
}

async fn run_mine(w: &World, user: UserId, limit: i64) -> (Vec<db::my_work::WorkRow>, bool) {
    with_user_read_only(&w.db.app, user, async |c| {
        mine(c, user, limit, chrono::Utc::now()).await
    })
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn mine_lists_tasks_and_whole_milestones_not_split_ones(pool: PgPool) {
    let w = world(pool).await;
    let whole =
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
    assign_whole(&w.s, w.alpha, whole, w.me).await;
    let split =
        w.s.milestone(
            w.alpha,
            1,
            "Lighting pass",
            MilestoneKind::Internal,
            d(12, 6),
            d(12, 12),
        )
        .await
        .unwrap();
    // The split milestone is assigned to me whole as well (legacy), but it has tasks: only the
    // tasks are work.
    assign_whole(&w.s, w.alpha, split, w.me).await;
    let mine_task =
        w.s.task(split, 0, "Key light", d(12, 6), d(12, 8), Some(w.me))
            .await
            .unwrap();
    w.s.task(split, 1, "Fill light", d(12, 9), d(12, 12), Some(w.other))
        .await
        .unwrap();
    w.s.task(split, 2, "Unassigned", d(12, 9), d(12, 12), None)
        .await
        .unwrap();
    let theirs =
        w.s.milestone(
            w.alpha,
            2,
            "Rigging",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    assign_whole(&w.s, w.alpha, theirs, w.other).await;

    let (rows, truncated) = run_mine(&w, w.me, 500).await;
    assert!(!truncated);
    let items: Vec<ItemRef> = rows.iter().map(|r| r.item).collect();
    assert_eq!(
        items,
        vec![ItemRef::Milestone(whole), ItemRef::Task(mine_task)]
    );
    let t = &rows[1];
    assert_eq!(t.name, "Key light");
    assert_eq!(t.milestone_name, "Lighting pass");
    assert_eq!(t.milestone_id, split);
    assert_eq!(t.project_code, "KES-1");
    assert_eq!(t.milestone_kind, MilestoneKind::Internal);
    assert_eq!(rows[0].name, "Modelling");
    assert_eq!(rows[0].milestone_id, whole);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn done_and_archived_left_out(pool: PgPool) {
    let w = world(pool).await;
    let done =
        w.s.milestone(
            w.alpha,
            0,
            "Done one",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    assign_whole(&w.s, w.alpha, done, w.me).await;
    sqlx::query("update app.milestones set status = 'done', completed_at = now() where id = $1")
        .bind(done.as_uuid())
        .execute(&w.s.admin)
        .await
        .unwrap();
    let open =
        w.s.milestone(
            w.alpha,
            1,
            "Open",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    assign_whole(&w.s, w.alpha, open, w.me).await;
    let in_progress =
        w.s.milestone(
            w.alpha,
            2,
            "Going",
            MilestoneKind::Internal,
            d(12, 2),
            d(12, 6),
        )
        .await
        .unwrap();
    assign_whole(&w.s, w.alpha, in_progress, w.me).await;
    sqlx::query("update app.milestones set status = 'in_progress' where id = $1")
        .bind(in_progress.as_uuid())
        .execute(&w.s.admin)
        .await
        .unwrap();
    let parent =
        w.s.milestone(
            w.alpha,
            3,
            "Parent",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 9),
        )
        .await
        .unwrap();
    let done_task =
        w.s.task(parent, 0, "Finished", d(12, 1), d(12, 2), Some(w.me))
            .await
            .unwrap();
    sqlx::query("update app.tasks set status = 'done' where id = $1")
        .bind(done_task.as_uuid())
        .execute(&w.s.admin)
        .await
        .unwrap();
    let in_beta =
        w.s.milestone(
            w.beta,
            0,
            "In archived",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    assign_whole(&w.s, w.beta, in_beta, w.me).await;
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.beta.as_uuid())
        .execute(&w.s.admin)
        .await
        .unwrap();

    let (rows, _) = run_mine(&w, w.me, 500).await;
    let names: Vec<_> = rows.iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["Open", "Going"],
        "sorted by end: Open ends first"
    );
    assert_eq!(rows[1].status, WorkStatus::InProgress);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn limit_truncates_later(pool: PgPool) {
    let w = world(pool).await;
    for i in 0..5u32 {
        let m =
            w.s.milestone(
                w.alpha,
                i as i32,
                &format!("M{i}"),
                MilestoneKind::Internal,
                d(12, 1 + i),
                d(12, 3 + i),
            )
            .await
            .unwrap();
        assign_whole(&w.s, w.alpha, m, w.me).await;
    }
    let (rows, truncated) = run_mine(&w, w.me, 3).await;
    assert!(truncated);
    assert_eq!(
        rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(),
        vec!["M0", "M1", "M2"],
        "the earliest are kept: Later is what is cut"
    );
    let (rows, truncated) = run_mine(&w, w.me, 5).await;
    assert!(!truncated);
    assert_eq!(rows.len(), 5);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn is_assignee_only_for_mine(pool: PgPool) {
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
    assign_whole(&w.s, w.alpha, m, w.me).await;
    let split =
        w.s.milestone(
            w.alpha,
            1,
            "Lighting",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let t =
        w.s.task(split, 0, "Key", d(12, 1), d(12, 2), Some(w.me))
            .await
            .unwrap();
    let ask = |item: ItemRef, user: UserId| {
        let pool = w.db.app.clone();
        async move {
            with_user_read_only(&pool, user, async |c| is_assignee(c, item, user).await)
                .await
                .unwrap()
        }
    };
    assert_eq!(ask(ItemRef::Milestone(m), w.me).await, Some(w.alpha));
    assert_eq!(ask(ItemRef::Task(t), w.me).await, Some(w.alpha));
    assert_eq!(ask(ItemRef::Milestone(m), w.other).await, None);
    assert_eq!(ask(ItemRef::Task(t), w.other).await, None);
    // Not even a lead who can see the project.
    assert_eq!(ask(ItemRef::Task(t), w.lead).await, None);
    // A client never has one.
    assert_eq!(ask(ItemRef::Milestone(m), w.client).await, None);
}
