//! Plan 6 S1: the facts behind "Needs you" (`db::client_progress`), read under the real
//! `xp_app` login in the client's context, on the small client-home world.

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::client_progress::{needs_facts, needs_facts_all};
use db::testing::{MemberStatus, TestDb};
use db::testing_client_home::{SmallWorld, small, step};
use db::tx::with_user_read_only;
use domain::ids::{ProjectId, UserId};
use domain::needs_you::{NeedKind, NeedPowers, NeedsFacts, needs};
use domain::planning::ChangeKind;
use domain::review::SendMode;
use sqlx::PgPool;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap()
}

async fn world(pool: PgPool) -> (TestDb, SmallWorld) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let w = small(&s, &db.app, now()).await.unwrap();
    (db, w)
}

async fn facts(db: &TestDb, user: UserId, project: ProjectId) -> Option<NeedsFacts> {
    with_user_read_only(&db.app, user, async |c| needs_facts(c, project).await)
        .await
        .unwrap()
}

/// The keys of what waits on `project` for someone who can do everything.
async fn keys(db: &TestDb, user: UserId, project: ProjectId) -> Vec<String> {
    let all = NeedPowers {
        confirm_plan: true,
        decide_change: true,
        comment: true,
        send: true,
        approve: true,
    };
    facts(db, user, project)
        .await
        .map(|f| needs(&f, all).into_iter().map(|n| n.key).collect())
        .unwrap_or_default()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn needs_facts_reads_all_four_sources(pool: PgPool) {
    let (db, w) = world(pool).await;
    let f = facts(&db, w.riya, w.alpha).await.expect("Riya sees Alpha");
    assert_eq!(f.project_name, "Alpha");
    assert!(!f.archived);
    assert_eq!(f.send_mode, SendMode::AnyMember);
    // The plan: v2, an update of a plan confirmed before, sent yesterday (IST).
    let plan = f.plan.as_ref().expect("the plan waits");
    assert_eq!(plan.version, w.alpha_plan_version);
    assert_eq!(plan.version, 2);
    assert!(plan.update);
    assert_eq!(plan.sent_on, w.today - Duration::days(1));
    // The pending move request.
    assert_eq!(f.changes.len(), 1);
    let c = &f.changes[0];
    assert_eq!(c.request, w.alpha_change);
    assert_eq!(c.kind, ChangeKind::Move);
    assert_eq!(c.milestone_name, "Final delivery");
    assert_eq!(c.to, Some(c.from + Duration::days(7)));
    assert_eq!(c.requested_on, w.today - Duration::days(2));
    // The review waiting, with Riya's two drafts.
    assert_eq!(f.reviews.len(), 1);
    let r = &f.reviews[0];
    assert_eq!(r.version, w.alpha_version);
    assert_eq!(r.milestone_name, "Hero film");
    assert_eq!(r.client_number, Some(1));
    assert_eq!(r.due_on, Some(w.today + Duration::days(2)));
    assert_eq!(r.since_on, w.today - Duration::days(1));
    assert_eq!(r.drafts, 2);
    assert_eq!(
        keys(&db, w.riya, w.alpha).await,
        vec![
            format!("confirm_plan:{}:2", w.alpha),
            format!("decide_date_change:{}", w.alpha_change),
            format!("review:{}", w.alpha_version),
        ]
    );
    // Beta waits on nobody: the plan is confirmed, one review is with the studio, one approved.
    let beta = facts(&db, w.riya, w.beta).await.unwrap();
    assert!(beta.plan.is_none() && beta.changes.is_empty() && beta.reviews.is_empty());
    // Epsilon: client lead only, the review waits.
    let eps = facts(&db, w.riya, w.epsilon).await.unwrap();
    assert_eq!(eps.send_mode, SendMode::ClientLeadOnly);
    assert_eq!(eps.reviews.len(), 1);
    assert!(eps.plan.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_decisions_remove_items(pool: PgPool) {
    let (db, w) = world(pool).await;
    let plan = format!("confirm_plan:{}:2", w.alpha);
    let change = format!("decide_date_change:{}", w.alpha_change);
    let review = format!("review:{}", w.alpha_version);

    step(&db.app, &w, "record_plan", now()).await.unwrap();
    assert_eq!(
        keys(&db, w.riya, w.alpha).await,
        vec![change.clone(), review.clone()]
    );
    let f = facts(&db, w.riya, w.alpha).await.unwrap();
    let all = NeedPowers {
        decide_change: true,
        ..NeedPowers::default()
    };
    assert!(
        !needs(&f, all)[0].blocked_by_plan,
        "the plan no longer blocks the change"
    );

    step(&db.app, &w, "record_change", now()).await.unwrap();
    assert_eq!(keys(&db, w.riya, w.alpha).await, vec![review.clone()]);

    step(&db.app, &w, "record_approval", now()).await.unwrap();
    assert!(keys(&db, w.riya, w.alpha).await.is_empty());
    assert!(!keys(&db, w.dev, w.alpha).await.contains(&plan));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_feedback_removes_the_review(pool: PgPool) {
    let (db, w) = world(pool).await;
    step(&db.app, &w, "log_and_record_feedback", now())
        .await
        .unwrap();
    let f = facts(&db, w.riya, w.alpha).await.unwrap();
    assert!(f.reviews.is_empty(), "the review is with the studio now");
    assert!(
        f.plan.is_some() && f.changes.len() == 1,
        "the rest still waits"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdrawn_and_unshared_remove_items(pool: PgPool) {
    let (db, w) = world(pool).await;
    step(&db.app, &w, "withdraw_change", now()).await.unwrap();
    let f = facts(&db, w.riya, w.alpha).await.unwrap();
    assert!(f.changes.is_empty());
    assert!(f.plan.is_some());

    assert_eq!(
        facts(&db, w.riya, w.epsilon).await.unwrap().reviews.len(),
        1
    );
    step(&db.app, &w, "unshare", now()).await.unwrap();
    assert!(
        facts(&db, w.riya, w.epsilon)
            .await
            .unwrap()
            .reviews
            .is_empty()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_context_sees_only_own_projects(pool: PgPool) {
    let (db, w) = world(pool).await;
    for p in [w.alpha, w.beta, w.delta, w.epsilon] {
        assert!(facts(&db, w.riya, p).await.is_some(), "Riya sees {p}");
    }
    assert!(
        facts(&db, w.riya, w.gamma).await.is_none(),
        "Gamma has no client login"
    );
    assert!(facts(&db, w.dev, w.alpha).await.is_some());
    for p in [w.beta, w.gamma, w.delta, w.epsilon] {
        assert!(facts(&db, w.dev, p).await.is_none(), "Dev is on Alpha only");
    }
    // Another company's client sees nothing of Kestrel's, even when added nowhere.
    let s = db.studio("Other studio").await.unwrap();
    let company = s.client_company("Elsewhere").await.unwrap();
    let stranger = s
        .client(company, "Sam", "sam@elsewhere.test")
        .await
        .unwrap();
    for p in [w.alpha, w.beta, w.gamma, w.delta, w.epsilon] {
        assert!(facts(&db, stranger, p).await.is_none());
    }
    // A removed member no longer sees the project.
    let studio = db::testing::StudioFixture {
        admin: db.admin.clone(),
        id: sqlx::query_scalar::<_, uuid::Uuid>("select studio_id from app.projects where id = $1")
            .bind(w.alpha.as_uuid())
            .fetch_one(&db.admin)
            .await
            .map(domain::ids::StudioId)
            .unwrap(),
    };
    studio
        .set_member_status(w.alpha, w.dev, MemberStatus::Removed)
        .await
        .unwrap();
    assert!(facts(&db, w.dev, w.alpha).await.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn needs_facts_all_skips_archived(pool: PgPool) {
    let (db, w) = world(pool).await;
    let all = with_user_read_only(&db.app, w.riya, async |c| needs_facts_all(c).await)
        .await
        .unwrap();
    let names: Vec<&str> = all.iter().map(|f| f.project_name.as_str()).collect();
    assert_eq!(names, vec!["Alpha", "Beta", "Epsilon"]);
    // Delta is archived: its facts say so and it has no items.
    let delta = facts(&db, w.riya, w.delta).await.unwrap();
    assert!(delta.archived);
    assert!(
        delta.plan.is_some(),
        "the plan was sent before it was archived"
    );
    assert!(keys(&db, w.riya, w.delta).await.is_empty());
    let kinds: Vec<NeedKind> = needs(
        &all[0],
        NeedPowers {
            confirm_plan: true,
            ..NeedPowers::default()
        },
    )
    .iter()
    .map(|n| n.kind)
    .collect();
    assert_eq!(
        kinds,
        vec![
            NeedKind::ConfirmPlan,
            NeedKind::DecideDateChange,
            NeedKind::Review
        ]
    );
}
