//! Gate review of the review fixes: a client context cannot retarget an invitation (S3-4), and
//! the definer functions behind releasing access when a milestone goes stay in their lane.

use chrono::{Duration, Utc};
use db::testing::{MemberStatus, NewInvitation, NewUser, TestDb, UserStatus};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;
use uuid::Uuid;

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_the_studio_changes_the_role_of_a_pending_client_invitation(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let admin_role = s
        .role(
            Side::Studio,
            "Admin",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    let lead = s
        .role(
            Side::Client,
            "Client lead",
            None,
            &[Cap::ProjectView, Cap::PlanConfirm, Cap::ClientInvite],
        )
        .await
        .unwrap();
    let reviewer = s
        .role(Side::Client, "Client reviewer", None, &[Cap::ProjectView])
        .await
        .unwrap();
    let admin = s.staff("Asha", "asha@xperie.nz", admin_role).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let project = s.project(company, "P1", "Launch").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    s.member(project, riya, Some(lead), MemberStatus::Active)
        .await
        .unwrap();
    let nia = s
        .user(NewUser {
            side: Side::Client,
            display_name: "Nia",
            email: Some("nia@kestrel.com"),
            phone: None,
            google_sub: None,
            status: UserStatus::Invited,
        })
        .await
        .unwrap();
    s.link_client(nia, company).await.unwrap();
    s.member(project, nia, Some(reviewer), MemberStatus::Invited)
        .await
        .unwrap();
    s.invitation(NewInvitation {
        side: Side::Client,
        identifier: "nia@kestrel.com",
        user_id: nia,
        role_id: reviewer,
        project_id: Some(project),
        invited_by: riya,
        expires_at: Utc::now() + Duration::days(7),
    })
    .await
    .unwrap();
    let role_of = async || -> Uuid {
        sqlx::query_scalar("select role_id from app.invitations where user_id = $1")
            .bind(nia.as_uuid())
            .fetch_one(&db.admin)
            .await
            .unwrap()
    };

    // The client lead can see the invitation, but not retarget it: neither directly...
    let direct = with_user(&db.app, riya, async |c| {
        sqlx::query("update app.invitations set role_id = $1 where user_id = $2")
            .bind(lead.as_uuid())
            .bind(nia.as_uuid())
            .execute(c)
            .await
    })
    .await;
    assert!(direct.is_err(), "no column privilege any more");
    // ...nor through the function.
    let changed: i32 = with_user(&db.app, riya, async |c| {
        sqlx::query_scalar("select app.set_pending_invitation_role($1, $2, $3)")
            .bind(project.as_uuid())
            .bind(nia.as_uuid())
            .bind(lead.as_uuid())
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!((changed, role_of().await), (0, reviewer.as_uuid()));
    // A studio role is never handed out this way, not even by the studio.
    let changed: i32 = with_user(&db.app, admin, async |c| {
        sqlx::query_scalar("select app.set_pending_invitation_role($1, $2, $3)")
            .bind(project.as_uuid())
            .bind(nia.as_uuid())
            .bind(admin_role.as_uuid())
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(changed, 0);
    // The studio changes it to another client role.
    let changed: i32 = with_user(&db.app, admin, async |c| {
        sqlx::query_scalar("select app.set_pending_invitation_role($1, $2, $3)")
            .bind(project.as_uuid())
            .bind(nia.as_uuid())
            .bind(lead.as_uuid())
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!((changed, role_of().await), (1, lead.as_uuid()));

    // Outside the change window a client context learns nothing about assignments and
    // releases nobody.
    let m = s
        .milestone(
            project,
            0,
            "Review",
            domain::planning::MilestoneKind::Review,
            chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            chrono::NaiveDate::from_ymd_opt(2026, 12, 5).unwrap(),
        )
        .await
        .unwrap();
    let arun = s.staff("Arun", "arun@xperie.nz", admin_role).await.unwrap();
    s.assign(project, arun).await.unwrap();
    sqlx::query("insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) values ($1, $2, $3, $4)")
        .bind(m.as_uuid())
        .bind(arun.as_uuid())
        .bind(s.id.as_uuid())
        .bind(project.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    let people: Vec<Uuid> = with_user(&db.app, riya, async |c| {
        sqlx::query_scalar("select app.milestone_people($1)")
            .bind(m.as_uuid())
            .fetch_all(c)
            .await
    })
    .await
    .unwrap();
    // With the assignment gone, Arun would be released, but not by a client outside the window.
    sqlx::query("delete from app.milestone_assignees")
        .execute(&db.admin)
        .await
        .unwrap();
    let released: Vec<Uuid> = with_user(&db.app, riya, async |c| {
        let released: Vec<Uuid> = sqlx::query_scalar("select app.release_unassigned($1, $2)")
            .bind(project.as_uuid())
            .bind(vec![arun.as_uuid()])
            .fetch_all(c)
            .await?;
        Ok::<_, sqlx::Error>(released)
    })
    .await
    .unwrap();
    assert!(people.is_empty() && released.is_empty());
    let status: String =
        sqlx::query_scalar("select status from app.project_members where user_id = $1")
            .bind(arun.as_uuid())
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!(status, "active");
}

/// XSEC-8: someone who only records client decisions ends the access that went with the work.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_recorder_releases_people_without_work(pool: PgPool) {
    use domain::capability::Cap;
    use domain::principal::{ProjectScope, Side};
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let role = async |name: &str, scope, caps: &[Cap]| {
        s.role(Side::Studio, name, Some(scope), caps).await.unwrap()
    };
    let artist = role("Artist", ProjectScope::Assigned, &[Cap::ProjectView]).await;
    let viewer = role("Viewer", ProjectScope::All, &[Cap::ProjectView]).await;
    let recorder = role(
        "Recorder",
        ProjectScope::All,
        &[Cap::ProjectView, Cap::ClientDecisionRecord],
    )
    .await;
    let company = s.client_company("Kestrel").await.unwrap();
    let project = s.project(company, "KES-1", "Alpha").await.unwrap();
    let arun = s.staff("Arun", "arun@xperie.nz", artist).await.unwrap();
    s.assign(project, arun).await.unwrap();
    let vic = s.staff("Vic", "vic@xperie.nz", viewer).await.unwrap();
    let rae = s.staff("Rae", "rae@xperie.nz", recorder).await.unwrap();
    for (user, n) in [(vic, 0), (rae, 1)] {
        let released: Vec<Uuid> = with_user(&db.app, user, async |c| {
            sqlx::query_scalar("select app.release_unassigned($1, $2)")
                .bind(project.as_uuid())
                .bind(vec![arun.as_uuid()])
                .fetch_all(c)
                .await
        })
        .await
        .unwrap();
        assert_eq!(released.len(), n, "{user}");
    }
}
