//! Test harness (cargo feature `testing`; never compiled into release builds).
//!
//! ```text
//! #[sqlx::test(migrator = "db::MIGRATOR")]
//! async fn my_test(pool: PgPool) {
//!     let db = TestDb::new(pool).await.unwrap();
//!     let s = db.studio("Xperienz").await.unwrap();
//!     let admin_role = s.role(Side::Studio, "Admin", Some(ProjectScope::All), &studio_offerable_caps()).await.unwrap();
//!     let admin = s.staff("Asha", "asha@xperie.nz", admin_role).await.unwrap();
//!     // db.app is a real xp_app login: everything run through it is under forced RLS.
//!     let n: i64 = with_user(&db.app, admin, async |c| {
//!         sqlx::query_scalar("select count(*) from app.projects").fetch_one(c).await
//!     }).await.unwrap();
//! }
//! ```
//!
//! Fixtures are written through `admin` (the schema owner, `xp_migrator`, which has an explicit
//! permissive RLS policy), so they never depend on the code under test.

use std::str::FromStr;
use std::time::Duration;

use chrono::{DateTime, NaiveDate, Utc};
use domain::capability::Cap;
use domain::ids::{
    ClientCompanyId, InvitationId, MilestoneId, ProjectId, RoleId, StudioId, TaskId, UserId,
};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use uuid::Uuid;

/// The two pools of a `#[sqlx::test]` database.
#[derive(Clone)]
pub struct TestDb {
    /// `xp_migrator` (schema owner): use for fixtures and for inspecting what really is stored.
    pub admin: PgPool,
    /// A real login as `xp_app` on the same database: the runtime role, under forced RLS.
    pub app: PgPool,
}

impl TestDb {
    /// Wrap the pool `#[sqlx::test]` hands the test (connected as `xp_migrator` to a fresh,
    /// migrated database) and open an `xp_app` pool on that same database.
    ///
    /// The `xp_app` credentials come from `APP_DATABASE_URL` (its database name is replaced by
    /// the test database); without it, the admin connection options are reused with user `xp_app`.
    pub async fn new(admin: PgPool) -> sqlx::Result<Self> {
        let app = app_pool(&admin, 5).await?;
        Ok(Self { admin, app })
    }

    /// Another `xp_app` pool on the test database with its own connection limit
    /// (e.g. `1` to force connection reuse in leak tests).
    pub async fn app_pool(&self, max_connections: u32) -> sqlx::Result<PgPool> {
        app_pool(&self.admin, max_connections).await
    }

    /// A pool on the test database acting as the media worker role `xp_worker`: each connection
    /// logs in as `xp_migrator` (a member of `xp_worker`) and runs `set role xp_worker`, so
    /// everything on it is under `xp_worker`'s grants and forced RLS.
    pub async fn worker_pool(&self) -> sqlx::Result<PgPool> {
        let opts = (*self.admin.connect_options()).clone();
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .idle_timeout(Some(Duration::from_secs(1)))
            .after_connect(|conn, _meta| {
                Box::pin(async move {
                    sqlx::query("set role xp_worker").execute(conn).await?;
                    Ok(())
                })
            })
            .connect_with(opts)
            .await?;
        let who: String = sqlx::query_scalar("select current_user::text")
            .fetch_one(&pool)
            .await?;
        assert_eq!(who, "xp_worker", "worker pool must act as xp_worker");
        Ok(pool)
    }

    /// Create a studio and return a fixture handle scoped to it.
    pub async fn studio(&self, name: &str) -> sqlx::Result<StudioFixture> {
        let id: Uuid =
            sqlx::query_scalar("insert into app.studios (name) values ($1) returning id")
                .bind(name)
                .fetch_one(&self.admin)
                .await?;
        Ok(StudioFixture {
            admin: self.admin.clone(),
            id: StudioId(id),
        })
    }
}

async fn app_pool(admin: &PgPool, max_connections: u32) -> sqlx::Result<PgPool> {
    let db_name: String = sqlx::query_scalar("select current_database()::text")
        .fetch_one(admin)
        .await?;
    let _ = dotenvy::dotenv();
    let base = match std::env::var("APP_DATABASE_URL") {
        Ok(url) => PgConnectOptions::from_str(&url)?,
        Err(_) => (*admin.connect_options()).clone().username("xp_app"),
    };
    let pool = PgPoolOptions::new()
        .max_connections(max_connections)
        // Short idle timeout so the test database can be dropped promptly after the test.
        .idle_timeout(Some(Duration::from_secs(1)))
        .connect_with(base.database(&db_name))
        .await?;
    let who: String = sqlx::query_scalar("select current_user::text")
        .fetch_one(&pool)
        .await?;
    assert_eq!(who, "xp_app", "APP_DATABASE_URL must log in as xp_app");
    Ok(pool)
}

/// User account status (`app.users.status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserStatus {
    Invited,
    Active,
    Deactivated,
}

impl UserStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            UserStatus::Invited => "invited",
            UserStatus::Active => "active",
            UserStatus::Deactivated => "deactivated",
        }
    }
}

/// Project membership status (`app.project_members.status`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberStatus {
    Invited,
    Active,
    Removed,
}

impl MemberStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            MemberStatus::Invited => "invited",
            MemberStatus::Active => "active",
            MemberStatus::Removed => "removed",
        }
    }
}

pub fn side_str(side: Side) -> &'static str {
    match side {
        Side::Studio => "studio",
        Side::Client => "client",
    }
}

pub fn scope_str(scope: ProjectScope) -> &'static str {
    match scope {
        ProjectScope::All => "all",
        ProjectScope::Assigned => "assigned",
    }
}

/// A bare `app.users` row (no membership / company link). Prefer the convenience helpers.
#[derive(Debug, Clone)]
pub struct NewUser<'a> {
    pub side: Side,
    pub display_name: &'a str,
    pub email: Option<&'a str>,
    pub phone: Option<&'a str>,
    pub google_sub: Option<&'a str>,
    pub status: UserStatus,
}

/// An `app.invitations` row.
#[derive(Debug, Clone)]
pub struct NewInvitation<'a> {
    pub side: Side,
    /// Normalised identifier (lower-case email or E.164 phone).
    pub identifier: &'a str,
    /// The invitee's `users` row (created at invite time, ruling R5).
    pub user_id: UserId,
    pub role_id: RoleId,
    /// Required for client invitations, absent for studio invitations.
    pub project_id: Option<ProjectId>,
    pub invited_by: UserId,
    pub expires_at: DateTime<Utc>,
}

/// Fixture handle for one studio. All writes go through the owner pool.
#[derive(Clone)]
pub struct StudioFixture {
    pub admin: PgPool,
    pub id: StudioId,
}

impl StudioFixture {
    /// A role with exactly `caps`. `scope` must be `Some` for studio roles and `None` for client roles.
    pub async fn role(
        &self,
        side: Side,
        name: &str,
        scope: Option<ProjectScope>,
        caps: &[Cap],
    ) -> sqlx::Result<RoleId> {
        let id: Uuid = sqlx::query_scalar(
            "insert into app.roles (studio_id, side, name, project_scope) \
             values ($1, $2, $3, $4) returning id",
        )
        .bind(self.id.as_uuid())
        .bind(side_str(side))
        .bind(name)
        .bind(scope.map(scope_str))
        .fetch_one(&self.admin)
        .await?;
        self.set_role_caps(RoleId(id), caps).await?;
        Ok(RoleId(id))
    }

    /// A built-in role (`is_builtin`, `builtin_key` e.g. `"admin"`, `"artist"`, `"client_lead"`)
    /// with exactly `caps`. Production seeding is `db::roles::seed_builtin_roles` (Task 5).
    pub async fn builtin_role(
        &self,
        builtin_key: &str,
        side: Side,
        name: &str,
        scope: Option<ProjectScope>,
        caps: &[Cap],
    ) -> sqlx::Result<RoleId> {
        let id: Uuid = sqlx::query_scalar(
            "insert into app.roles (studio_id, side, name, project_scope, is_builtin, builtin_key) \
             values ($1, $2, $3, $4, true, $5) returning id",
        )
        .bind(self.id.as_uuid())
        .bind(side_str(side))
        .bind(name)
        .bind(scope.map(scope_str))
        .bind(builtin_key)
        .fetch_one(&self.admin)
        .await?;
        self.set_role_caps(RoleId(id), caps).await?;
        Ok(RoleId(id))
    }

    /// Replace a role's capabilities with `caps`.
    pub async fn set_role_caps(&self, role: RoleId, caps: &[Cap]) -> sqlx::Result<()> {
        let keys: Vec<&str> = caps.iter().map(|c| c.key()).collect();
        let mut tx = self.admin.begin().await?;
        sqlx::query("delete from app.role_capabilities where role_id = $1")
            .bind(role.as_uuid())
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "insert into app.role_capabilities (role_id, studio_id, cap_key) \
             select $1, $2, k from unnest($3::text[]) as k",
        )
        .bind(role.as_uuid())
        .bind(self.id.as_uuid())
        .bind(&keys)
        .execute(&mut *tx)
        .await?;
        tx.commit().await
    }

    /// A bare `app.users` row.
    pub async fn user(&self, u: NewUser<'_>) -> sqlx::Result<UserId> {
        let id: Uuid = sqlx::query_scalar(
            "insert into app.users (studio_id, side, display_name, email, phone, google_sub, status, deactivated_at) \
             values ($1, $2, $3, $4, $5, $6, $7, case when $7 = 'deactivated' then now() end) returning id",
        )
        .bind(self.id.as_uuid())
        .bind(side_str(u.side))
        .bind(u.display_name)
        .bind(u.email)
        .bind(u.phone)
        .bind(u.google_sub)
        .bind(u.status.as_str())
        .fetch_one(&self.admin)
        .await?;
        Ok(UserId(id))
    }

    /// `app.studio_memberships` row for a studio-side user.
    pub async fn membership(
        &self,
        user: UserId,
        role: RoleId,
        is_freelancer: bool,
        access_ends_on: Option<NaiveDate>,
    ) -> sqlx::Result<()> {
        sqlx::query(
            "insert into app.studio_memberships (user_id, studio_id, role_id, is_freelancer, access_ends_on) \
             values ($1, $2, $3, $4, $5)",
        )
        .bind(user.as_uuid())
        .bind(self.id.as_uuid())
        .bind(role.as_uuid())
        .bind(is_freelancer)
        .bind(access_ends_on)
        .execute(&self.admin)
        .await?;
        Ok(())
    }

    /// Active staff member (Google-bound, not a freelancer) holding `role`.
    pub async fn staff(&self, name: &str, email: &str, role: RoleId) -> sqlx::Result<UserId> {
        let sub = format!("google-sub-{}", Uuid::now_v7());
        let user = self
            .user(NewUser {
                side: Side::Studio,
                display_name: name,
                email: Some(email),
                phone: None,
                google_sub: Some(&sub),
                status: UserStatus::Active,
            })
            .await?;
        self.membership(user, role, false, None).await?;
        Ok(user)
    }

    /// Active freelancer (code sign-in, no Google) holding `role` until `access_ends_on`.
    pub async fn freelancer(
        &self,
        name: &str,
        email: &str,
        role: RoleId,
        access_ends_on: NaiveDate,
    ) -> sqlx::Result<UserId> {
        let user = self
            .user(NewUser {
                side: Side::Studio,
                display_name: name,
                email: Some(email),
                phone: None,
                google_sub: None,
                status: UserStatus::Active,
            })
            .await?;
        self.membership(user, role, true, Some(access_ends_on))
            .await?;
        Ok(user)
    }

    pub async fn client_company(&self, name: &str) -> sqlx::Result<ClientCompanyId> {
        let id: Uuid = sqlx::query_scalar(
            "insert into app.client_companies (studio_id, name) values ($1, $2) returning id",
        )
        .bind(self.id.as_uuid())
        .bind(name)
        .fetch_one(&self.admin)
        .await?;
        Ok(ClientCompanyId(id))
    }

    /// Link an existing client-side user to a company (`app.client_users`).
    pub async fn link_client(&self, user: UserId, company: ClientCompanyId) -> sqlx::Result<()> {
        sqlx::query(
            "insert into app.client_users (user_id, studio_id, client_company_id) values ($1, $2, $3)",
        )
        .bind(user.as_uuid())
        .bind(self.id.as_uuid())
        .bind(company.as_uuid())
        .execute(&self.admin)
        .await?;
        Ok(())
    }

    /// Active client user with an email, linked to `company` (no project memberships yet).
    pub async fn client(
        &self,
        company: ClientCompanyId,
        name: &str,
        email: &str,
    ) -> sqlx::Result<UserId> {
        let user = self
            .user(NewUser {
                side: Side::Client,
                display_name: name,
                email: Some(email),
                phone: None,
                google_sub: None,
                status: UserStatus::Active,
            })
            .await?;
        self.link_client(user, company).await?;
        Ok(user)
    }

    pub async fn project(
        &self,
        company: ClientCompanyId,
        code: &str,
        name: &str,
    ) -> sqlx::Result<ProjectId> {
        let id: Uuid = sqlx::query_scalar(
            "insert into app.projects (studio_id, client_company_id, code, name) \
             values ($1, $2, $3, $4) returning id",
        )
        .bind(self.id.as_uuid())
        .bind(company.as_uuid())
        .bind(code)
        .bind(name)
        .fetch_one(&self.admin)
        .await?;
        Ok(ProjectId(id))
    }

    /// Add a project member. Client members carry their client role; studio assignees pass `None`.
    pub async fn member(
        &self,
        project: ProjectId,
        user: UserId,
        role: Option<RoleId>,
        status: MemberStatus,
    ) -> sqlx::Result<()> {
        sqlx::query(
            "insert into app.project_members (project_id, user_id, studio_id, role_id, status) \
             values ($1, $2, $3, $4, $5)",
        )
        .bind(project.as_uuid())
        .bind(user.as_uuid())
        .bind(self.id.as_uuid())
        .bind(role.map(|r| r.as_uuid()))
        .bind(status.as_str())
        .execute(&self.admin)
        .await?;
        Ok(())
    }

    /// Assign a studio user to a project (active, no project role).
    pub async fn assign(&self, project: ProjectId, user: UserId) -> sqlx::Result<()> {
        self.member(project, user, None, MemberStatus::Active).await
    }

    /// A milestone with no agreed date. Written by the schema owner.
    pub async fn milestone(
        &self,
        project: ProjectId,
        position: i32,
        name: &str,
        kind: MilestoneKind,
        start: NaiveDate,
        end: NaiveDate,
    ) -> sqlx::Result<MilestoneId> {
        let id: Uuid = sqlx::query_scalar(
            "insert into app.milestones \
             (studio_id, project_id, position, name, kind, planned_start, planned_end) \
             values ($1, $2, $3, $4, $5, $6, $7) returning id",
        )
        .bind(self.id.as_uuid())
        .bind(project.as_uuid())
        .bind(position)
        .bind(name)
        .bind(kind.as_str())
        .bind(start)
        .bind(end)
        .fetch_one(&self.admin)
        .await?;
        Ok(MilestoneId(id))
    }

    /// Lock a milestone's agreed date, the way a plan confirmation does.
    pub async fn agree(&self, milestone: MilestoneId, date: NaiveDate) -> sqlx::Result<()> {
        let mut tx = self.admin.begin().await?;
        sqlx::query("select set_config('app.allow_agreed_change', 'on', true)")
            .execute(&mut *tx)
            .await?;
        sqlx::query("update app.milestones set agreed_date = $2 where id = $1")
            .bind(milestone.as_uuid())
            .bind(date)
            .execute(&mut *tx)
            .await?;
        tx.commit().await
    }

    /// A task inside a milestone, optionally assigned.
    pub async fn task(
        &self,
        milestone: MilestoneId,
        position: i32,
        name: &str,
        start: NaiveDate,
        end: NaiveDate,
        assignee: Option<UserId>,
    ) -> sqlx::Result<TaskId> {
        let id: Uuid = sqlx::query_scalar(
            "insert into app.tasks \
             (studio_id, milestone_id, project_id, position, name, planned_start, planned_end, assignee_user_id) \
             select $1, m.id, m.project_id, $3, $4, $5, $6, $7 from app.milestones m where m.id = $2 \
             returning id",
        )
        .bind(self.id.as_uuid())
        .bind(milestone.as_uuid())
        .bind(position)
        .bind(name)
        .bind(start)
        .bind(end)
        .bind(assignee.map(|u| u.as_uuid()))
        .fetch_one(&self.admin)
        .await?;
        Ok(TaskId(id))
    }

    pub async fn set_member_status(
        &self,
        project: ProjectId,
        user: UserId,
        status: MemberStatus,
    ) -> sqlx::Result<()> {
        sqlx::query(
            "update app.project_members set status = $3 where project_id = $1 and user_id = $2",
        )
        .bind(project.as_uuid())
        .bind(user.as_uuid())
        .bind(status.as_str())
        .execute(&self.admin)
        .await?;
        Ok(())
    }

    pub async fn set_user_status(&self, user: UserId, status: UserStatus) -> sqlx::Result<()> {
        sqlx::query(
            "update app.users set status = $2, \
             deactivated_at = case when $2 = 'deactivated' then coalesce(deactivated_at, now()) end \
             where id = $1",
        )
        .bind(user.as_uuid())
        .bind(status.as_str())
        .execute(&self.admin)
        .await?;
        Ok(())
    }

    pub async fn invitation(&self, inv: NewInvitation<'_>) -> sqlx::Result<InvitationId> {
        let id: Uuid = sqlx::query_scalar(
            "insert into app.invitations \
             (studio_id, side, identifier, user_id, role_id, project_id, invited_by, expires_at) \
             values ($1, $2, $3, $4, $5, $6, $7, $8) returning id",
        )
        .bind(self.id.as_uuid())
        .bind(side_str(inv.side))
        .bind(inv.identifier)
        .bind(inv.user_id.as_uuid())
        .bind(inv.role_id.as_uuid())
        .bind(inv.project_id.map(|p| p.as_uuid()))
        .bind(inv.invited_by.as_uuid())
        .bind(inv.expires_at)
        .fetch_one(&self.admin)
        .await?;
        Ok(InvitationId(id))
    }
}
