//! E2E fix round FX1: the database refuses the people and role writes the API refuses (DATA-2),
//! clients and assigned-scope staff read less (DATA-5, DATA-6), and the privileged definer
//! functions check capabilities themselves (SEC-11). Every probe is a direct SQL statement as
//! `xp_app` in the person's RLS context, as a bug that skipped the API's check would run it.

use chrono::{Duration, TimeZone, Utc};
use db::testing::{MemberStatus, NewInvitation, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{ProjectId, RoleId, UserId};
use domain::principal::{ProjectScope, Side};
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

struct World {
    db: TestDb,
    s: StudioFixture,
    admin_role: RoleId,
    lead_role: RoleId,
    reviewer_role: RoleId,
    admin: UserId,
    artist: UserId,
    freelancer: UserId,
    lead: UserId,
    reviewer: UserId,
    omar: UserId,
    p1: ProjectId,
    p2: ProjectId,
}

async fn world(pool: PgPool) -> World {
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
    let artist_role = s
        .role(
            Side::Studio,
            "Artist",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView, Cap::VersionViewInternal],
        )
        .await
        .unwrap();
    let lead_role = s
        .role(
            Side::Client,
            "Client lead",
            None,
            &[Cap::ProjectView, Cap::ClientInvite, Cap::VersionApprove],
        )
        .await
        .unwrap();
    let reviewer_role = s
        .role(
            Side::Client,
            "Reviewer",
            None,
            &[Cap::ProjectView, Cap::CommentCreate],
        )
        .await
        .unwrap();
    let admin = s
        .staff("Ada Admin", "ada@xperie.nz", admin_role)
        .await
        .unwrap();
    let artist = s
        .staff("Arjun Artist", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let freelancer = s
        .freelancer(
            "Fern Freelancer",
            "fern@example.com",
            artist_role,
            chrono::NaiveDate::from_ymd_opt(2099, 1, 1).unwrap(),
        )
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let falcon = s.client_company("Falcon").await.unwrap();
    let lead = s
        .client(kestrel, "Lia Lead", "lia@kestrel.com")
        .await
        .unwrap();
    let reviewer = s
        .client(kestrel, "Rex Reviewer", "rex@kestrel.com")
        .await
        .unwrap();
    let omar = s.client(falcon, "Omar", "omar@falcon.com").await.unwrap();
    let p1 = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    let p2 = s.project(falcon, "FAL-1", "Beta").await.unwrap();
    s.assign(p1, artist).await.unwrap();
    s.assign(p1, freelancer).await.unwrap();
    s.member(p1, lead, Some(lead_role), MemberStatus::Active)
        .await
        .unwrap();
    s.member(p1, reviewer, Some(reviewer_role), MemberStatus::Active)
        .await
        .unwrap();
    s.member(p2, omar, Some(lead_role), MemberStatus::Active)
        .await
        .unwrap();
    World {
        db,
        s,
        admin_role,
        lead_role,
        reviewer_role,
        admin,
        artist,
        freelancer,
        lead,
        reviewer,
        omar,
        p1,
        p2,
    }
}

/// Rows a statement changed as `user`, or the SQLSTATE it failed with.
async fn exec_as(w: &World, user: UserId, sql: &str, binds: &[Uuid]) -> Result<u64, String> {
    let sql = sql.to_string();
    let binds = binds.to_vec();
    with_user(&w.db.app, user, async move |c: &mut PgConnection| {
        let mut q = sqlx::query(&sql);
        for b in &binds {
            q = q.bind(*b);
        }
        q.execute(&mut *c).await.map(|r| r.rows_affected())
    })
    .await
    .map_err(|e: sqlx::Error| {
        e.as_database_error()
            .and_then(|d| d.code())
            .map(|c| c.into_owned())
            .unwrap_or_else(|| e.to_string())
    })
}

async fn count_as(w: &World, user: UserId, sql: &str, binds: &[Uuid]) -> i64 {
    let sql = sql.to_string();
    let binds = binds.to_vec();
    with_user(&w.db.app, user, async move |c: &mut PgConnection| {
        let mut q = sqlx::query_scalar::<_, i64>(&sql);
        for b in &binds {
            q = q.bind(*b);
        }
        q.fetch_one(&mut *c).await
    })
    .await
    .unwrap()
}

/// Refused: no row changed (USING hid it) or the new row was rejected (WITH CHECK).
fn refused(r: Result<u64, String>) -> bool {
    match r {
        Ok(n) => n == 0,
        Err(code) => code == "42501",
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_reviewer_cannot_promote_themself_or_touch_the_lead(pool: PgPool) {
    let w = world(pool).await;
    let (p1, lead_role) = (w.p1.as_uuid(), w.lead_role.as_uuid());
    // Promote self to client lead.
    let r = exec_as(
        &w,
        w.reviewer,
        "update app.project_members set role_id = $3 where project_id = $1 and user_id = $2",
        &[p1, w.reviewer.as_uuid(), lead_role],
    )
    .await;
    assert!(refused(r.clone()), "{r:?}");
    // Remove the lead.
    let r = exec_as(
        &w,
        w.reviewer,
        "update app.project_members set status = 'removed' where project_id = $1 and user_id = $2",
        &[p1, w.lead.as_uuid()],
    )
    .await;
    assert!(refused(r.clone()), "{r:?}");
    // Change the lead's email (and so who gets their sign-in codes).
    let r = exec_as(
        &w,
        w.reviewer,
        "update app.users set email = 'rex+lead@kestrel.com' where id = $1",
        &[w.lead.as_uuid()],
    )
    .await;
    assert!(refused(r.clone()), "{r:?}");
    // Add a membership for themself on another project's terms.
    let r = exec_as(
        &w,
        w.reviewer,
        "insert into app.project_members (project_id, user_id, studio_id, role_id, status) \
         values ($1, $2, app.current_studio_id(), $3, 'active') \
         on conflict (project_id, user_id) do update set role_id = excluded.role_id",
        &[p1, w.reviewer.as_uuid(), lead_role],
    )
    .await;
    assert!(refused(r.clone()), "{r:?}");
    let role: Uuid = sqlx::query_scalar(
        "select role_id from app.project_members where project_id = $1 and user_id = $2",
    )
    .bind(p1)
    .bind(w.reviewer.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(role, w.reviewer_role.as_uuid());

    // The client lead (client.invite) may change the reviewer's role and remove them.
    assert_eq!(
        exec_as(
            &w,
            w.lead,
            "update app.project_members set role_id = $3 where project_id = $1 and user_id = $2",
            &[p1, w.reviewer.as_uuid(), lead_role],
        )
        .await,
        Ok(1)
    );
    assert_eq!(
        exec_as(
            &w,
            w.lead,
            "update app.project_members set status = 'removed' \
             where project_id = $1 and user_id = $2",
            &[p1, w.reviewer.as_uuid()],
        )
        .await,
        Ok(1)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_users_without_the_capability_cannot_grant_themselves_more(pool: PgPool) {
    let w = world(pool).await;
    let admin_role = w.admin_role.as_uuid();
    // A freelancer cannot become Admin, an artist neither.
    for who in [w.freelancer, w.artist] {
        let r = exec_as(
            &w,
            who,
            "update app.studio_memberships set role_id = $2 where user_id = $1",
            &[who.as_uuid(), admin_role],
        )
        .await;
        assert!(refused(r.clone()), "{r:?}");
        // Nor end the access-end date or reactivate someone.
        let r = exec_as(
            &w,
            who,
            "update app.users set display_name = 'Me' where id = $1",
            &[w.admin.as_uuid()],
        )
        .await;
        assert!(refused(r.clone()), "{r:?}");
    }
    // Nobody without roles.manage edits role capabilities or roles.
    let artist_role: Uuid =
        sqlx::query_scalar("select role_id from app.studio_memberships where user_id = $1")
            .bind(w.artist.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    let r = exec_as(
        &w,
        w.artist,
        "insert into app.role_capabilities (role_id, studio_id, cap_key) \
         values ($1, app.current_studio_id(), 'users.manage')",
        &[artist_role],
    )
    .await;
    assert!(refused(r.clone()), "{r:?}");
    let r = exec_as(
        &w,
        w.artist,
        "delete from app.role_capabilities where role_id = $1",
        &[artist_role],
    )
    .await;
    assert!(refused(r.clone()), "{r:?}");
    let r = exec_as(
        &w,
        w.artist,
        "update app.roles set project_scope = 'all' where id = $1",
        &[artist_role],
    )
    .await;
    assert!(refused(r.clone()), "{r:?}");
    let r = exec_as(
        &w,
        w.lead,
        "insert into app.role_capabilities (role_id, studio_id, cap_key) \
         values ($1, app.current_studio_id(), 'version.approve')",
        &[w.reviewer_role.as_uuid()],
    )
    .await;
    assert!(refused(r.clone()), "{r:?}");
    // An artist cannot put a colleague on a project.
    let r = exec_as(
        &w,
        w.artist,
        "insert into app.project_members (project_id, user_id, studio_id, role_id, status) \
         values ($1, $2, app.current_studio_id(), null, 'active')",
        &[w.p1.as_uuid(), w.admin.as_uuid()],
    )
    .await;
    assert!(refused(r.clone()), "{r:?}");

    // The Admin (users.manage, roles.manage) still can.
    assert_eq!(
        exec_as(
            &w,
            w.admin,
            "update app.users set display_name = 'Arjun A.' where id = $1",
            &[w.artist.as_uuid()],
        )
        .await,
        Ok(1)
    );
    assert_eq!(
        exec_as(
            &w,
            w.admin,
            "insert into app.role_capabilities (role_id, studio_id, cap_key) \
             values ($1, app.current_studio_id(), 'comment.create')",
            &[artist_role],
        )
        .await,
        Ok(1)
    );
    assert_eq!(
        exec_as(
            &w,
            w.admin,
            "update app.studio_memberships set access_ends_on = '2099-02-01' where user_id = $1",
            &[w.freelancer.as_uuid()],
        )
        .await,
        Ok(1)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn clients_read_only_their_company_links_and_client_roles(pool: PgPool) {
    let w = world(pool).await;
    // DATA-5: Kestrel's lead sees Kestrel's links, not Falcon's.
    assert_eq!(
        count_as(&w, w.lead, "select count(*) from app.client_users", &[]).await,
        2
    );
    assert_eq!(
        count_as(
            &w,
            w.lead,
            "select count(*) from app.client_users where user_id = $1",
            &[w.omar.as_uuid()],
        )
        .await,
        0
    );
    // Only client roles and their capabilities.
    assert_eq!(
        count_as(
            &w,
            w.lead,
            "select count(*) from app.roles where side <> 'client'",
            &[]
        )
        .await,
        0
    );
    assert_eq!(
        count_as(
            &w,
            w.lead,
            "select count(*) from app.role_capabilities where role_id = $1",
            &[w.admin_role.as_uuid()],
        )
        .await,
        0
    );
    assert!(
        count_as(
            &w,
            w.lead,
            "select count(*) from app.role_capabilities where role_id = $1",
            &[w.lead_role.as_uuid()],
        )
        .await
            > 0
    );
    // The studio still sees everything.
    assert_eq!(
        count_as(&w, w.artist, "select count(*) from app.client_users", &[]).await,
        3
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assigned_staff_read_only_their_projects_audit_and_invitations(pool: PgPool) {
    let w = world(pool).await;
    let at = Utc.with_ymd_and_hms(2026, 12, 2, 6, 0, 0).unwrap();
    for project in [w.p1, w.p2] {
        sqlx::query(
            "insert into app.audit_events (studio_id, actor_user_id, action, target_type, \
             target_id, data, at) values ($1, $2, 'project.updated', 'project', $3, '{}', $4)",
        )
        .bind(w.s.id.as_uuid())
        .bind(w.admin.as_uuid())
        .bind(project.as_uuid())
        .bind(at)
        .execute(&w.db.admin)
        .await
        .unwrap();
        w.s.invitation(NewInvitation {
            side: Side::Client,
            identifier: "new@example.com",
            user_id: w.omar,
            role_id: w.lead_role,
            project_id: Some(project),
            invited_by: w.admin,
            expires_at: at + Duration::days(7),
        })
        .await
        .unwrap();
    }
    // A studio-level entry (no project): the Admin's business.
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, \
         data, at) values ($1, $2, 'role.updated', 'role', $3, '{}', $4)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.admin.as_uuid())
    .bind(w.admin_role.as_uuid())
    .bind(at)
    .execute(&w.db.admin)
    .await
    .unwrap();

    let q = "select count(*) from app.audit_events where project_id = $1";
    assert_eq!(count_as(&w, w.artist, q, &[w.p1.as_uuid()]).await, 1);
    assert_eq!(count_as(&w, w.artist, q, &[w.p2.as_uuid()]).await, 0);
    assert_eq!(
        count_as(
            &w,
            w.artist,
            "select count(*) from app.audit_events where project_id is null",
            &[]
        )
        .await,
        0
    );
    let q = "select count(*) from app.invitations where project_id = $1";
    assert_eq!(count_as(&w, w.artist, q, &[w.p1.as_uuid()]).await, 1);
    assert_eq!(count_as(&w, w.artist, q, &[w.p2.as_uuid()]).await, 0);
    // The Admin (audit.view, users.manage) reads all of it.
    assert_eq!(
        count_as(&w, w.admin, "select count(*) from app.audit_events", &[]).await,
        3
    );
    assert_eq!(
        count_as(&w, w.admin, "select count(*) from app.invitations", &[]).await,
        2
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn privileged_definer_functions_check_capabilities(pool: PgPool) {
    let w = world(pool).await;
    // Ending someone else's sessions needs users.manage; one's own is fine.
    assert_eq!(
        exec_as(
            &w,
            w.artist,
            "select app.revoke_user_sessions($1)",
            &[w.admin.as_uuid()]
        )
        .await,
        Err("42501".to_string())
    );
    assert!(
        exec_as(
            &w,
            w.artist,
            "select app.revoke_user_sessions($1)",
            &[w.artist.as_uuid()]
        )
        .await
        .is_ok()
    );
    assert!(
        exec_as(
            &w,
            w.admin,
            "select app.revoke_user_sessions($1)",
            &[w.artist.as_uuid()]
        )
        .await
        .is_ok()
    );
    // Deleting an invitee needs users.manage.
    assert_eq!(
        exec_as(
            &w,
            w.artist,
            "select app.admin_delete_invitee($1)",
            &[w.omar.as_uuid()]
        )
        .await,
        Err("42501".to_string())
    );
    // A pending invitation's role: client.invite on the project.
    let changed: i32 = with_user(&w.db.app, w.artist, async |c: &mut PgConnection| {
        sqlx::query_scalar("select app.set_pending_invitation_role($1, $2, $3)")
            .bind(w.p1.as_uuid())
            .bind(w.reviewer.as_uuid())
            .bind(w.lead_role.as_uuid())
            .fetch_one(&mut *c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(changed, 0);
    // The capability checks in SQL agree with domain::can().
    let has = async |user: UserId, project: ProjectId, cap: &str| -> bool {
        let cap = cap.to_string();
        with_user(&w.db.app, user, async move |c: &mut PgConnection| {
            sqlx::query_scalar("select app.current_user_has_project_cap($1, $2)")
                .bind(project.as_uuid())
                .bind(&cap)
                .fetch_one(&mut *c)
                .await
        })
        .await
        .unwrap()
    };
    assert!(has(w.lead, w.p1, "client.invite").await);
    assert!(!has(w.lead, w.p2, "client.invite").await);
    assert!(!has(w.reviewer, w.p1, "client.invite").await);
    assert!(has(w.admin, w.p2, "client.invite").await);
    assert!(has(w.artist, w.p1, "project.view").await);
    assert!(!has(w.artist, w.p2, "project.view").await);
    assert!(!has(w.artist, w.p1, "client.invite").await);
}
