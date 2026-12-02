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
        open_review: true,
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

/// The person's loaded principal (what the API holds for the caller).
async fn principal(db: &TestDb, user: UserId) -> domain::principal::Principal {
    let clock = domain::clock::FixedClock::new(now());
    let mut c = db.admin.acquire().await.unwrap();
    db::principal_loader::load_principal(&mut c, user, &clock)
        .await
        .unwrap()
        .unwrap()
}

async fn all_facts(db: &TestDb, user: UserId) -> Vec<NeedsFacts> {
    let p = principal(db, user).await;
    with_user_read_only(&db.app, user, async |c| needs_facts_all(c, &p).await)
        .await
        .unwrap()
}

fn fixture(db: &TestDb, studio: uuid::Uuid) -> db::testing::StudioFixture {
    db::testing::StudioFixture {
        admin: db.admin.clone(),
        id: domain::ids::StudioId(studio),
    }
}

async fn studio_of(db: &TestDb, project: ProjectId) -> uuid::Uuid {
    sqlx::query_scalar("select studio_id from app.projects where id = $1")
        .bind(project.as_uuid())
        .fetch_one(&db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn needs_facts_all_skips_archived(pool: PgPool) {
    let (db, w) = world(pool).await;
    let all = all_facts(&db, w.riya).await;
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

/// Riya's role on `project` becomes a client role without `project.view`: RLS still lets her
/// membership read the project, but `can(ProjectView)` refuses it (gate S-1).
async fn strip_project_view(db: &TestDb, w: &SmallWorld, project: ProjectId) {
    use domain::capability::Cap;
    let s = fixture(db, studio_of(db, project).await);
    let role = s
        .role(
            domain::principal::Side::Client,
            "No view",
            None,
            &[Cap::VersionViewShared, Cap::CommentCreate, Cap::PlanConfirm],
        )
        .await
        .unwrap();
    sqlx::query(
        "update app.project_members set role_id = $3 where project_id = $1 and user_id = $2",
    )
    .bind(project.as_uuid())
    .bind(w.riya.as_uuid())
    .bind(role.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn needs_facts_all_and_home_need_project_view(pool: PgPool) {
    let (db, w) = world(pool).await;
    strip_project_view(&db, &w, w.alpha).await;
    // RLS alone still shows it: the filter is the capability.
    assert!(facts(&db, w.riya, w.alpha).await.is_some());
    let names: Vec<String> = all_facts(&db, w.riya)
        .await
        .into_iter()
        .map(|f| f.project_name)
        .collect();
    assert_eq!(names, vec!["Beta", "Epsilon"]);
    let p = principal(&db, w.riya).await;
    let home = with_user_read_only(&db.app, w.riya, async |c| {
        db::client_progress::home_projects(c, 30, &p).await
    })
    .await
    .unwrap();
    let ids: Vec<ProjectId> = home.detailed.iter().map(|h| h.id).collect();
    assert!(!ids.contains(&w.alpha), "{ids:?}");
    assert_eq!(ids.len(), 2);
    // Below the limit too: the hidden project takes no detailed slot and is not a plain entry.
    let home = with_user_read_only(&db.app, w.riya, async |c| {
        db::client_progress::home_projects(c, 1, &p).await
    })
    .await
    .unwrap();
    assert_eq!(home.detailed.len(), 1);
    assert_eq!(home.plain.len(), 1);
    assert!(home.detailed.iter().all(|h| h.id != w.alpha));
    assert!(home.plain.iter().all(|(id, _)| *id != w.alpha));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn member_caps_count_active_members_only(pool: PgPool) {
    use domain::capability::Cap;
    let (db, w) = world(pool).await;
    let alpha = facts(&db, w.riya, w.alpha).await.unwrap();
    assert!(
        alpha.member_caps.contains(&Cap::PlanConfirm),
        "Riya leads Alpha"
    );
    assert!(alpha.member_caps.contains(&Cap::CommentCreate));
    // Epsilon: Riya is only a reviewer; nobody there sends or approves.
    let eps = facts(&db, w.riya, w.epsilon).await.unwrap();
    assert!(eps.member_caps.contains(&Cap::CommentCreate));
    assert!(!eps.member_caps.contains(&Cap::FeedbackSend));
    assert!(!eps.member_caps.contains(&Cap::VersionApprove));
    // An invited, a removed and a deactivated client lead do not count.
    let s = fixture(&db, studio_of(&db, w.epsilon).await);
    let company: uuid::Uuid =
        sqlx::query_scalar("select client_company_id from app.projects where id = $1")
            .bind(w.epsilon.as_uuid())
            .fetch_one(&db.admin)
            .await
            .unwrap();
    let company = domain::ids::ClientCompanyId(company);
    for (n, (status, deactivate)) in [
        (MemberStatus::Invited, false),
        (MemberStatus::Removed, false),
        (MemberStatus::Active, true),
    ]
    .into_iter()
    .enumerate()
    {
        let u = s
            .client(
                company,
                &format!("Lead {n}"),
                &format!("lead{n}@kestrel.com"),
            )
            .await
            .unwrap();
        s.member(w.epsilon, u, Some(w.roles.client_lead), status)
            .await
            .unwrap();
        if deactivate {
            s.set_user_status(u, db::testing::UserStatus::Deactivated)
                .await
                .unwrap();
        }
    }
    let eps = facts(&db, w.riya, w.epsilon).await.unwrap();
    assert!(
        !eps.member_caps.contains(&Cap::FeedbackSend),
        "{:?}",
        eps.member_caps
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reopened_review_carries_the_reopen(pool: PgPool) {
    let (db, w) = world(pool).await;
    step(&db.app, &w, "record_approval", now()).await.unwrap();
    assert!(
        facts(&db, w.riya, w.alpha)
            .await
            .unwrap()
            .reviews
            .is_empty()
    );
    // A Lead reopens it three days later: the same version waits again, as a new item.
    let at = now() + Duration::days(3);
    let o = db::tx::with_user(&db.app, w.lena, async |c| {
        db::milestones::reopen_review(
            c,
            w.alpha_review,
            "The client asked to look again.",
            w.lena,
            at,
        )
        .await
    })
    .await
    .unwrap();
    assert!(matches!(o, db::versions::Outcome::Done(_)), "{o:?}");
    let f = facts(&db, w.riya, w.alpha).await.unwrap();
    assert_eq!(f.reviews.len(), 1);
    let r = &f.reviews[0];
    assert_eq!(r.version, w.alpha_version);
    assert_eq!(r.reopened_at.map(|t| t.timestamp()), Some(at.timestamp()));
    let review_key = format!("review:{}:{}", w.alpha_version, at.timestamp());
    assert!(keys(&db, w.riya, w.alpha).await.contains(&review_key));
    let item = needs(&f, NeedPowers::default())
        .into_iter()
        .find(|n| n.kind == NeedKind::Review)
        .unwrap();
    assert_eq!(item.since_on, w.today + Duration::days(3));
    // The stamped day (in two days) is older than the reopen day: due two working days after
    // the reopen instead, as the reminders count it (SPEC-3).
    let cal = domain::schedule::Calendar {
        weekdays: &[
            chrono::Weekday::Mon,
            chrono::Weekday::Tue,
            chrono::Weekday::Wed,
            chrono::Weekday::Thu,
            chrono::Weekday::Fri,
            chrono::Weekday::Sat,
        ],
        holidays: &[],
    };
    assert_eq!(
        item.due_on,
        Some(domain::notify::remind::default_due(item.since_on, &cal))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_never_reopened_review_has_no_reopen(pool: PgPool) {
    let (db, w) = world(pool).await;
    let f = facts(&db, w.riya, w.alpha).await.unwrap();
    assert_eq!(f.reviews[0].reopened_at, None);
}

// ---------------------------------------------------------------------------------------------
// Plan 6 S3: where things stand (`db::client_progress::standing`)
// ---------------------------------------------------------------------------------------------

use db::client_progress::standing;
use domain::planning::{MilestoneKind, WorkStatus};
use domain::review::ReviewState;

async fn stand(
    db: &TestDb,
    user: UserId,
    project: ProjectId,
) -> Option<db::client_progress::Standing> {
    with_user_read_only(&db.app, user, async |c| standing(c, project).await)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn standing_reads_the_existing_loaders(pool: PgPool) {
    let (db, w) = world(pool).await;
    let s = stand(&db, w.riya, w.beta).await.expect("Riya sees Beta");
    // The milestones, in plan order, with the review that is with the client marked.
    let names: Vec<&str> = s.lines.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, vec!["Look review", "Hero review", "Final delivery"]);
    assert!(s.lines.iter().all(|l| !l.with_client));
    assert_eq!(s.lines[0].kind, MilestoneKind::Review);
    assert_eq!(s.lines[2].kind, MilestoneKind::Delivery);
    // Both shared reviews are candidates; the approved one was recorded on a call.
    assert_eq!(s.seen.len(), 2);
    let look = s
        .seen
        .iter()
        .find(|c| c.milestone_name == "Look review")
        .unwrap();
    assert_eq!(look.state, ReviewState::WithStudio);
    assert_eq!(look.version, w.beta_with_studio);
    assert_eq!(look.shared_on, w.today - Duration::days(8));
    let hero = s
        .seen
        .iter()
        .find(|c| c.milestone_name == "Hero review")
        .unwrap();
    assert_eq!(hero.state, ReviewState::Approved);
    assert_eq!(hero.version, w.beta_approved);
    assert_eq!(hero.approved_on, Some(w.today - Duration::days(2)));
    let (via, agreed_on) = hero.recorded.expect("recorded for the client");
    assert_eq!(via, domain::on_behalf::Channel::Call);
    assert_eq!(agreed_on, w.today - Duration::days(2));
    // The taken-back final, with the studio's reason.
    assert_eq!(s.withdrawn.len(), 1);
    assert_eq!(s.withdrawn[0].client_number, 1);
    assert!(
        s.withdrawn[0]
            .reason
            .starts_with("The colour grade was wrong")
    );
    // History: the newest first, at most 6.
    assert!(s.recent.len() <= 6);
    assert!(!s.recent.is_empty(), "the withdrawal is in the history");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn standing_marks_the_review_with_the_client(pool: PgPool) {
    let (db, w) = world(pool).await;
    let s = stand(&db, w.riya, w.alpha).await.unwrap();
    let hero = s.lines.iter().find(|l| l.name == "Hero film").unwrap();
    assert!(hero.with_client);
    assert_eq!(hero.status, WorkStatus::NotStarted);
    let seen = &s.seen[0];
    assert_eq!(seen.state, ReviewState::WithClient);
    assert_eq!(seen.client_number, Some(1));
    assert_eq!(seen.shared_on, w.today - Duration::days(1));
    assert!(seen.recorded.is_none() && seen.approved_on.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn standing_respects_draft_privacy(pool: PgPool) {
    let (db, w) = world(pool).await;
    // The studio re-plans: the plan goes back to draft, a milestone is renamed and a new one
    // added. The client keeps reading the plan they were last sent.
    sqlx::query("update app.projects set plan_status = 'draft' where id = $1")
        .bind(w.alpha.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    sqlx::query("update app.milestones set name = 'Secret rename' where project_id = $1 and name = 'Final delivery'")
        .bind(w.alpha.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    let s = stand(&db, w.riya, w.alpha).await.unwrap();
    let names: Vec<&str> = s.lines.iter().map(|l| l.name.as_str()).collect();
    assert!(names.contains(&"Final delivery"), "{names:?}");
    assert!(!names.contains(&"Secret rename"), "{names:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn standing_is_scoped_to_the_callers_projects(pool: PgPool) {
    let (db, w) = world(pool).await;
    assert!(stand(&db, w.dev, w.beta).await.is_none());
    assert!(stand(&db, w.riya, w.gamma).await.is_none());
}
