//! Client-aware row-level security on the Plan 1 tables: a client context never reaches staff
//! rows, other projects' people or the audit log, even by querying the tables directly as `xp_app`.

use chrono::{Duration, TimeZone, Utc};
use db::testing::{MemberStatus, NewInvitation, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{ProjectId, RoleId, UserId};
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;
use uuid::Uuid;

struct World {
    db: TestDb,
    s: StudioFixture,
    client_role: RoleId,
    lead: UserId,
    artist: UserId,
    riya: UserId,
    dev: UserId,
    omar: UserId,
    p1: ProjectId,
    p2: ProjectId,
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
            &[Cap::ProjectView, Cap::ClientInvite],
        )
        .await
        .unwrap();
    let lead = s
        .staff("Lena Lead", "lena@xperie.nz", lead_role)
        .await
        .unwrap();
    let artist = s
        .staff("Arjun Artist", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let dev = s.client(company, "Dev", "dev@kestrel.com").await.unwrap();
    let falcon = s.client_company("Falcon").await.unwrap();
    let omar = s.client(falcon, "Omar", "omar@falcon.com").await.unwrap();
    let p1 = s.project(company, "KES-1", "Alpha").await.unwrap();
    let p2 = s.project(falcon, "FAL-1", "Beta").await.unwrap();
    s.assign(p1, artist).await.unwrap();
    s.assign(p2, artist).await.unwrap();
    for (project, user) in [(p1, riya), (p1, dev), (p2, omar)] {
        s.member(project, user, Some(client_role), MemberStatus::Active)
            .await
            .unwrap();
    }
    World {
        db,
        s,
        client_role,
        lead,
        artist,
        riya,
        dev,
        omar,
        p1,
        p2,
    }
}

async fn names(w: &World, user: UserId, sql: &str) -> Vec<String> {
    with_user(&w.db.app, user, async |c| {
        sqlx::query_scalar::<_, String>(sql).fetch_all(c).await
    })
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_sees_no_tasks_assignees_flags_or_studio_members(pool: PgPool) {
    let w = world(pool).await;
    // Project members: Riya sees only client-side rows of her project, never the artist.
    let members = names(
        &w,
        w.riya,
        "select u.display_name from app.project_members pm \
         join app.users u on u.id = pm.user_id order by 1",
    )
    .await;
    assert_eq!(members, vec!["Dev".to_string(), "Riya".to_string()]);
    let all_members: Vec<i64> = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query_scalar("select count(*) from app.project_members")
            .fetch_all(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(all_members, vec![2]);
    // Users: herself and her colleague, no staff and nobody from another company.
    let people = names(&w, w.riya, "select display_name from app.users order by 1").await;
    assert_eq!(people, vec!["Dev".to_string(), "Riya".to_string()]);
    // The studio side still sees everyone in the studio.
    let everyone = names(&w, w.lead, "select display_name from app.users order by 1").await;
    assert_eq!(everyone.len(), 5);
    // The artist's own project membership is still visible to staff.
    let staff_members = names(
        &w,
        w.lead,
        "select u.display_name from app.project_members pm \
         join app.users u on u.id = pm.user_id where u.side = 'studio'",
    )
    .await;
    assert_eq!(
        staff_members,
        vec!["Arjun Artist".to_string(), "Arjun Artist".to_string()]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_read_the_audit_log_but_can_append_to_it(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, at) \
         values ($1, $2, 'role.created', 'role', now())",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let seen: i64 = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query_scalar("select count(*) from app.audit_events")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(seen, 0);
    let appended = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query(
            "insert into app.audit_events (studio_id, actor_user_id, action, target_type, at) \
             values (app.current_studio_id(), $1, 'plan.confirmed', 'project', now())",
        )
        .bind(w.riya.as_uuid())
        .execute(c)
        .await
        .map(|r| r.rows_affected())
    })
    .await
    .unwrap();
    assert_eq!(appended, 1);
    let lead_sees: i64 = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query_scalar("select count(*) from app.audit_events")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(lead_sees, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_invitations_limited_to_their_projects(pool: PgPool) {
    let w = world(pool).await;
    let expires = Utc.with_ymd_and_hms(2026, 12, 8, 9, 0, 0).unwrap();
    let invitee =
        w.s.client(
            w.s.client_company("Third").await.unwrap(),
            "Neha",
            "neha@third.com",
        )
        .await
        .unwrap();
    for (project, user, side, identifier, role) in [
        (
            Some(w.p1),
            invitee,
            Side::Client,
            "neha@third.com",
            w.client_role,
        ),
        (
            Some(w.p2),
            w.omar,
            Side::Client,
            "omar@falcon.com",
            w.client_role,
        ),
    ] {
        w.s.invitation(NewInvitation {
            side,
            identifier,
            user_id: user,
            role_id: role,
            project_id: project,
            invited_by: w.lead,
            expires_at: expires,
        })
        .await
        .unwrap();
    }
    let riya_sees: Vec<String> = names(
        &w,
        w.riya,
        "select identifier from app.invitations order by 1",
    )
    .await;
    assert_eq!(riya_sees, vec!["neha@third.com".to_string()]);
    let lead_sees = names(
        &w,
        w.lead,
        "select identifier from app.invitations order by 1",
    )
    .await;
    assert_eq!(lead_sees.len(), 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_sees_people_they_invited_before_the_membership_exists(pool: PgPool) {
    let w = world(pool).await;
    let invitee =
        w.s.client(
            w.s.client_company("Third").await.unwrap(),
            "Neha",
            "neha@third.com",
        )
        .await
        .unwrap();
    w.s.invitation(NewInvitation {
        side: Side::Client,
        identifier: "neha@third.com",
        user_id: invitee,
        role_id: w.client_role,
        project_id: Some(w.p1),
        invited_by: w.riya,
        expires_at: Utc::now() + Duration::days(7),
    })
    .await
    .unwrap();
    let people = names(&w, w.riya, "select display_name from app.users order by 1").await;
    assert_eq!(
        people,
        vec!["Dev".to_string(), "Neha".to_string(), "Riya".to_string()]
    );
    // The other company's client cannot see them.
    let omar_sees = names(&w, w.omar, "select display_name from app.users order by 1").await;
    assert_eq!(omar_sees, vec!["Omar".to_string()]);
}

/// Count rows touched by a statement run as `user` through the real `xp_app` login.
async fn touched(w: &World, user: UserId, sql: &str) -> Result<u64, sqlx::Error> {
    with_user(&w.db.app, user, async |c| {
        sqlx::query(sql).execute(c).await.map(|r| r.rows_affected())
    })
    .await
}

fn denied(res: Result<u64, sqlx::Error>) -> bool {
    matches!(&res, Err(e) if e.as_database_error().and_then(|d| d.code()).as_deref() == Some("42501"))
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_context_cannot_write_planning_tables_directly(pool: PgPool) {
    use domain::planning::MilestoneKind;
    let w = world(pool).await;
    let d = |day| chrono::NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
    let review =
        w.s.milestone(w.p1, 0, "Review", MilestoneKind::Review, d(1), d(5))
            .await
            .unwrap();
    sqlx::query(
        "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
         values ($1, $2, 1, 'sent', '[]'::jsonb, $3, now())",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();

    // Updates and deletes are filtered away: nothing is touched.
    for sql in [
        "update app.projects set plan_status = 'confirmed', archived_at = now()",
        "update app.milestones set name = 'pwned', status = 'done', completed_at = now()",
        "delete from app.milestones",
        "update app.plan_snapshots set status = 'confirmed'",
    ] {
        assert_eq!(touched(&w, w.riya, sql).await.unwrap(), 0, "{sql}");
    }
    // Inserts are refused outright.
    for sql in [
        "insert into app.client_companies (id, studio_id, name, created_at) \
         values (gen_random_uuid(), app.current_studio_id(), 'Mole Ltd', now())",
        "insert into app.milestones (studio_id, project_id, position, name, kind, planned_start, planned_end) \
         select app.current_studio_id(), id, 9, 'x', 'internal', '2026-12-01', '2026-12-02' from app.projects",
    ] {
        assert!(denied(touched(&w, w.riya, sql).await), "{sql}");
    }
    let stored: String = sqlx::query_scalar("select name from app.milestones where id = $1")
        .bind(review.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(stored, "Review");

    // The studio can do all of that; and a client can write while, and only while, the change
    // window is open (confirming a plan and deciding a date change declare it).
    assert_eq!(
        touched(
            &w,
            w.lead,
            "update app.milestones set name = 'Layout review'"
        )
        .await
        .unwrap(),
        1
    );
    let in_window = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
            .execute(&mut *c)
            .await?;
        sqlx::query("update app.milestones set name = 'Opened'")
            .execute(c)
            .await
            .map(|r| r.rows_affected())
    })
    .await
    .unwrap();
    assert_eq!(in_window, 1);
    let after: u64 = touched(
        &w,
        w.riya,
        "update app.milestones set name = 'Closed again'",
    )
    .await
    .unwrap();
    assert_eq!(after, 0, "the window is transaction-local");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_sees_only_their_own_company_and_no_memberships(pool: PgPool) {
    let w = world(pool).await;
    let companies = names(
        &w,
        w.riya,
        "select name from app.client_companies order by 1",
    )
    .await;
    assert_eq!(companies, vec!["Kestrel".to_string()]);
    let omar = names(
        &w,
        w.omar,
        "select name from app.client_companies order by 1",
    )
    .await;
    assert_eq!(omar, vec!["Falcon".to_string()]);
    let lead = names(
        &w,
        w.lead,
        "select name from app.client_companies order by 1",
    )
    .await;
    assert_eq!(lead, vec!["Falcon".to_string(), "Kestrel".to_string()]);
    let memberships: Vec<i64> = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query_scalar("select count(*) from app.studio_memberships")
            .fetch_all(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(memberships, vec![0]);
    let staff: Vec<i64> = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query_scalar("select count(*) from app.studio_memberships")
            .fetch_all(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(staff, vec![2]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_client_cannot_create_a_studio_side_user(pool: PgPool) {
    let w = world(pool).await;
    let res = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query(
            "insert into app.users (id, studio_id, side, display_name, email, status) \
             values ($1, $2, 'studio', 'Mole', 'mole@xperie.nz', 'invited')",
        )
        .bind(Uuid::now_v7())
        .bind(w.s.id.as_uuid())
        .execute(c)
        .await
    })
    .await;
    let err = res.unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("42501")
    );
    let _ = (w.artist, w.dev);
}
