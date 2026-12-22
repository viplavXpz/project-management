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

    /// A pool on the test database acting as the notification role `xp_notifier` (Plan 7): the
    /// [`TestDb::worker_pool`] pattern with `set role xp_notifier`.
    pub async fn notifier_pool(&self) -> sqlx::Result<PgPool> {
        let opts = (*self.admin.connect_options()).clone();
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .idle_timeout(Some(Duration::from_secs(1)))
            .after_connect(|conn, _meta| {
                Box::pin(async move {
                    sqlx::query("set role xp_notifier").execute(conn).await?;
                    Ok(())
                })
            })
            .connect_with(opts)
            .await?;
        let who: String = sqlx::query_scalar("select current_user::text")
            .fetch_one(&pool)
            .await?;
        assert_eq!(who, "xp_notifier", "notifier pool must act as xp_notifier");
        Ok(pool)
    }

    /// A pool on the test database acting as the watchdog role `xp_ops` (Plan 8 H7): the
    /// [`TestDb::notifier_pool`] pattern with `set role xp_ops`.
    pub async fn ops_pool(&self) -> sqlx::Result<PgPool> {
        let opts = (*self.admin.connect_options()).clone();
        let pool = PgPoolOptions::new()
            .max_connections(10)
            .idle_timeout(Some(Duration::from_secs(1)))
            .after_connect(|conn, _meta| {
                Box::pin(async move {
                    sqlx::query("set role xp_ops").execute(conn).await?;
                    Ok(())
                })
            })
            .connect_with(opts)
            .await?;
        let who: String = sqlx::query_scalar("select current_user::text")
            .fetch_one(&pool)
            .await?;
        assert_eq!(who, "xp_ops", "ops pool must act as xp_ops");
        Ok(pool)
    }

    /// Opt-in teardown check (FX8, DATA-9): when `XP_INVARIANTS=1`, run `scripts/invariants.sql`
    /// on this test database as a superuser and panic on any violated invariant that is not a
    /// known open finding (`scripts/invariants.allow`). Call it at the end of a test whose
    /// states were built through the real writers. Does nothing without the variable.
    ///
    /// The superuser is `postgres` on the same server (`INVARIANTS_SUPERUSER_PASSWORD` when it
    /// has a password; the local test containers trust it).
    pub async fn assert_invariants(&self) {
        if std::env::var("XP_INVARIANTS").ok().as_deref() != Some("1") {
            return;
        }
        self.assert_invariants_always().await;
    }

    /// [`Self::assert_invariants`] without the opt-in: always runs the checker. For the tests
    /// whose point is the invariants (the fixture worlds, DATA-9).
    pub async fn assert_invariants_always(&self) {
        let v = self
            .invariant_violations()
            .await
            .expect("invariant check ran");
        assert!(
            v.is_empty(),
            "invariants violated (code|count|sample): {v:#?}"
        );
    }

    /// The violated invariants (see [`Self::assert_invariants`]), known findings left out.
    pub async fn invariant_violations(&self) -> sqlx::Result<Vec<String>> {
        use sqlx::{Connection, Row};
        let mut opts = (*self.admin.connect_options()).clone().username("postgres");
        if let Ok(pw) = std::env::var("INVARIANTS_SUPERUSER_PASSWORD") {
            opts = opts.password(&pw);
        }
        let mut conn = sqlx::PgConnection::connect_with(&opts).await?;
        // The script is run with psql too: its meta-commands (lines starting with a backslash)
        // are not SQL.
        let sql: String = include_str!("../../../scripts/invariants.sql")
            .lines()
            .filter(|l| !l.starts_with('\\'))
            .collect::<Vec<_>>()
            .join("\n");
        let rows = sqlx::raw_sql(&sql).fetch_all(&mut conn).await?;
        let allow: Vec<&str> = include_str!("../../../scripts/invariants.allow")
            .lines()
            .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .filter_map(|l| l.split('|').next())
            .collect();
        let mut out = Vec::new();
        for r in rows {
            let code: String = r.try_get(0)?;
            let n: i64 = r.try_get(1)?;
            let sample: String = r.try_get(2)?;
            if !allow.iter().any(|a| code.starts_with(a)) {
                out.push(format!("{code}|{n}|{sample}"));
            }
        }
        Ok(out)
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

/// An `app.files` row (Plan 3). Start from [`NewFile::ready`] and override fields.
#[derive(Debug, Clone)]
pub struct NewFile<'a> {
    pub project: ProjectId,
    /// `'review' | 'final' | 'brief'`.
    pub purpose: &'a str,
    /// `'video' | 'image' | 'model' | 'document'`.
    pub media_kind: &'a str,
    pub source_format: &'a str,
    pub original_name: &'a str,
    pub content_type: &'a str,
    pub size_bytes: i64,
    /// `'uploading' | 'uploaded' | 'processing' | 'ready' | 'failed' | 'corrupt' | 'rejected'`.
    pub status: &'a str,
    pub uploaded_by: UserId,
    /// Soft-deleted at this instant (by the uploader) when set.
    pub deleted_at: Option<DateTime<Utc>>,
}

impl<'a> NewFile<'a> {
    /// A 1 KiB file in status `ready`: an MP4 video for `review`/`final`, a PDF for `brief`.
    pub fn ready(
        project: ProjectId,
        purpose: &'a str,
        original_name: &'a str,
        uploaded_by: UserId,
    ) -> Self {
        let brief = purpose == "brief";
        NewFile {
            project,
            purpose,
            media_kind: if brief { "document" } else { "video" },
            source_format: if brief { "pdf" } else { "mp4" },
            original_name,
            content_type: if brief {
                "application/pdf"
            } else {
                "video/mp4"
            },
            size_bytes: 1024,
            status: "ready",
            uploaded_by,
            deleted_at: None,
        }
    }
}

/// An `app.versions` row with its items (Plan 3). Start from [`NewVersion::internal`].
#[derive(Debug, Clone)]
pub struct NewVersion<'a> {
    pub milestone: MilestoneId,
    /// `'review' | 'final'`.
    pub kind: &'a str,
    pub number: i32,
    /// `Some(n)`: shared with the client as client version `n` (visibility `shared`, ever shared).
    pub shared_as: Option<i32>,
    /// Released (finals only; the schema refuses it on a review version).
    pub released: bool,
    pub created_by: UserId,
    /// `(slot, file)` per item, in position order (positions 1, 2, ...).
    pub items: &'a [(Uuid, Uuid)],
}

impl NewVersion<'_> {
    /// An internal review version with no items.
    pub fn internal(milestone: MilestoneId, number: i32, created_by: UserId) -> Self {
        NewVersion {
            milestone,
            kind: "review",
            number,
            shared_as: None,
            released: false,
            created_by,
            items: &[],
        }
    }
}

/// A Plan 4 comment row (written by the owner; no guard applies). Start from
/// [`NewComment::draft`], [`NewComment::studio`] or [`NewComment::sent`] and override fields.
/// The milestone, version, slot and file are taken from the item; the anchor is `whole` (with
/// frame 0 and the file's fps on a video file).
#[derive(Debug, Clone)]
pub struct NewComment<'a> {
    /// The `version_items` row commented on.
    pub item: Uuid,
    /// `'client' | 'studio'`.
    pub side: &'a str,
    pub author: UserId,
    /// The stored status (`'pending'`, `'logged'`, `'open'`, ...).
    pub status: &'a str,
    pub body: &'a str,
    /// The round of a sent client comment (with its number).
    pub round: Option<Uuid>,
    pub number: Option<i32>,
    /// Set for logged comments (equal to the author).
    pub logged_by: Option<UserId>,
    pub reopens: Option<Uuid>,
    pub addressed_in: Option<Uuid>,
    pub not_changing_reason: Option<&'a str>,
    /// `pending_verdict = 'verified'` (an addressed comment the client checked as a draft).
    pub pending_verdict: bool,
    pub held_back_by: Option<UserId>,
}

impl NewComment<'_> {
    /// A client draft (`pending`).
    pub fn draft(item: Uuid, author: UserId) -> Self {
        NewComment {
            item,
            side: "client",
            author,
            status: "pending",
            body: "Make the cap darker",
            round: None,
            number: None,
            logged_by: None,
            reopens: None,
            addressed_in: None,
            not_changing_reason: None,
            pending_verdict: false,
            held_back_by: None,
        }
    }

    /// An open studio comment.
    pub fn studio(item: Uuid, author: UserId) -> Self {
        NewComment {
            side: "studio",
            status: "open",
            body: "Internal: check the cap mesh",
            ..NewComment::draft(item, author)
        }
    }

    /// A client comment sent in `round` as `#number`, status `open`.
    pub fn sent(item: Uuid, author: UserId, round: Uuid, number: i32) -> Self {
        NewComment {
            status: "open",
            round: Some(round),
            number: Some(number),
            ..NewComment::draft(item, author)
        }
    }
}

/// How and when the client agreed, for a fixture recorded on their behalf (Plan 3B record).
#[derive(Debug, Clone, Copy)]
pub struct Recorded<'a> {
    /// A channel key (`'call'`, `'email'`, ...).
    pub via: &'a str,
    pub agreed_on: NaiveDate,
    pub note: &'a str,
    pub by: UserId,
}

impl Recorded<'static> {
    /// Agreed on a call on `agreed_on`, recorded by `by`.
    pub fn call(agreed_on: NaiveDate, by: UserId) -> Self {
        Recorded {
            via: "call",
            agreed_on,
            note: "Agreed on the review call.",
            by,
        }
    }
}

/// Fixture handle for one studio. All writes go through the owner pool.
#[derive(Clone)]
pub struct StudioFixture {
    pub admin: PgPool,
    pub id: StudioId,
}

/// The name of [`StudioFixture::limited_artist`]'s role.
pub const LIMITED_ARTIST: &str = "Artist (limited)";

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

    /// "Artist (limited)": the test worlds' artist, a studio person on the projects they are put on
    /// without a Lead's rights. Since 9 Dec 2026 the built-in Artist runs their own projects (it
    /// creates, plans, shares and delivers: migration 0085), so the worlds written for an artist
    /// who does not give their artists this custom role, holding the built-in Artist's list from
    /// before that day. Made once per studio (found by name after that).
    pub async fn limited_artist(&self) -> sqlx::Result<RoleId> {
        let found: Option<Uuid> = sqlx::query_scalar(
            "select id from app.roles where studio_id = $1 and side = 'studio' and name = $2",
        )
        .bind(self.id.as_uuid())
        .bind(LIMITED_ARTIST)
        .fetch_optional(&self.admin)
        .await?;
        if let Some(id) = found {
            return Ok(RoleId(id));
        }
        let mut caps: Vec<Cap> = crate::roles::FREELANCER_CAPS.to_vec();
        caps.push(Cap::AssistantUse);
        self.role(
            Side::Studio,
            LIMITED_ARTIST,
            Some(ProjectScope::Assigned),
            &caps,
        )
        .await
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

    /// `app.sales_grants` row: `user` (studio side) holds the sales-area `role`.
    pub async fn sales_grant(&self, user: UserId, role: RoleId) -> sqlx::Result<()> {
        sqlx::query(
            "insert into app.sales_grants (user_id, studio_id, role_id) values ($1, $2, $3)              on conflict (user_id) do update set role_id = excluded.role_id",
        )
        .bind(user.as_uuid())
        .bind(self.id.as_uuid())
        .bind(role.as_uuid())
        .execute(&self.admin)
        .await?;
        Ok(())
    }

    /// Active, Google-bound studio-side user with a sales grant and no studio membership.
    pub async fn sales_staff(&self, name: &str, email: &str, role: RoleId) -> sqlx::Result<UserId> {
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
        self.sales_grant(user, role).await?;
        // An SDR is added with a market (22 Dec 2026): India, as every SDR was then. The sales
        // manager gets none (no hand-out). Older schemas (migration tests) have no markets.
        let markets: bool =
            sqlx::query_scalar("select to_regclass('app.sales_rep_markets') is not null")
                .fetch_one(&self.admin)
                .await?;
        if markets {
            sqlx::query(
                "insert into app.sales_rep_markets (user_id, studio_id, market) \
                 select $1, $2, 'india' \
                 where exists (select 1 from app.role_capabilities rc \
                               where rc.role_id = $3 and rc.cap_key = 'sales.use') \
                   and not exists (select 1 from app.role_capabilities rc \
                                   where rc.role_id = $3 and rc.cap_key = 'sales.see_all') \
                 on conflict (user_id) do nothing",
            )
            .bind(user.as_uuid())
            .bind(self.id.as_uuid())
            .bind(role.as_uuid())
            .execute(&self.admin)
            .await?;
        }
        Ok(user)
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
            "insert into app.companies (studio_id, name, client_since) values ($1, $2, now()) returning id",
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

    /// A slot (a stable named item of a milestone's versions). Returns its id.
    pub async fn slot(
        &self,
        milestone: MilestoneId,
        position: i32,
        name: &str,
        created_by: UserId,
    ) -> sqlx::Result<Uuid> {
        sqlx::query_scalar(
            "insert into app.slots (studio_id, project_id, milestone_id, name, position, created_by) \
             select $1, m.project_id, m.id, $3, $4, $5 from app.milestones m where m.id = $2 \
             returning id",
        )
        .bind(self.id.as_uuid())
        .bind(milestone.as_uuid())
        .bind(name)
        .bind(position)
        .bind(created_by.as_uuid())
        .fetch_one(&self.admin)
        .await
    }

    /// A version and its items, in one transaction. Returns the version id.
    pub async fn version(&self, v: NewVersion<'_>) -> sqlx::Result<Uuid> {
        let mut tx = self.admin.begin().await?;
        // Items go in first; the version is shared or released afterwards, the way the
        // application does it (items freeze once a version is shared or released).
        let id: Uuid = sqlx::query_scalar(
            "insert into app.versions (studio_id, project_id, milestone_id, kind, number, created_by) \
             select $1, m.project_id, m.id, $3, $4, $5 from app.milestones m where m.id = $2 \
             returning id",
        )
        .bind(self.id.as_uuid())
        .bind(v.milestone.as_uuid())
        .bind(v.kind)
        .bind(v.number)
        .bind(v.created_by.as_uuid())
        .fetch_one(&mut *tx)
        .await?;
        for (position, (slot, file)) in (1_i32..).zip(v.items.iter()) {
            sqlx::query(
                "insert into app.version_items (studio_id, project_id, version_id, slot_id, file_id, position) \
                 select v.studio_id, v.project_id, v.id, $2, $3, $4 from app.versions v where v.id = $1",
            )
            .bind(id)
            .bind(slot)
            .bind(file)
            .bind(position)
            .execute(&mut *tx)
            .await?;
        }
        if let Some(n) = v.shared_as {
            sqlx::query(
                "update app.versions set visibility = 'shared', ever_shared = true, client_number = $2, \
                 shared_at = now(), shared_by = created_by where id = $1",
            )
            .bind(id)
            .bind(n)
            .execute(&mut *tx)
            .await?;
        }
        if v.released {
            sqlx::query(
                "update app.versions set released_at = now(), released_by = created_by where id = $1",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    /// A final version on `milestone` (the Delivery milestone), released with client number
    /// `client_number`, no items. Written the way a release writes it (Plan 3B migration 0021
    /// marks it `ever_released`), so it also works on a schema before 0021. Returns its id.
    pub async fn released_final(
        &self,
        milestone: MilestoneId,
        number: i32,
        client_number: i32,
        created_by: UserId,
    ) -> sqlx::Result<Uuid> {
        let id = self
            .version(NewVersion {
                kind: "final",
                ..NewVersion::internal(milestone, number, created_by)
            })
            .await?;
        sqlx::query(
            "update app.versions set client_number = $2, released_at = now(), \
             released_by = created_by where id = $1",
        )
        .bind(id)
        .bind(client_number)
        .execute(&self.admin)
        .await?;
        Ok(id)
    }

    /// An on-behalf record (Plan 3B) of `project`: `kind` is `'plan_confirmation'` or
    /// `'date_change_decision'`, `via` a channel key. Written by the owner. Returns its id.
    #[allow(clippy::too_many_arguments)]
    pub async fn on_behalf(
        &self,
        project: ProjectId,
        kind: &str,
        subject: Uuid,
        via: &str,
        agreed_on: NaiveDate,
        note: &str,
        recorded_by: UserId,
    ) -> sqlx::Result<Uuid> {
        sqlx::query_scalar(
            "insert into app.on_behalf_records \
             (studio_id, project_id, subject_kind, subject_id, via, agreed_on, note, recorded_by, recorded_at) \
             values ($1, $2, $3, $4, $5, $6, $7, $8, now()) returning id",
        )
        .bind(self.id.as_uuid())
        .bind(project.as_uuid())
        .bind(kind)
        .bind(subject)
        .bind(via)
        .bind(agreed_on)
        .bind(note)
        .bind(recorded_by.as_uuid())
        .fetch_one(&self.admin)
        .await
    }

    /// A project history row (Plan 3B): `kind` e.g. `'plan_confirmed'`, `actor_side`
    /// `'client' | 'studio'`. Written by the owner. Returns its id.
    #[allow(clippy::too_many_arguments)]
    pub async fn history_row(
        &self,
        project: ProjectId,
        kind: &str,
        actor_side: &str,
        actor: Option<UserId>,
        on_behalf: Option<Uuid>,
        subject: Uuid,
        happened_on: NaiveDate,
        facts: serde_json::Value,
    ) -> sqlx::Result<Uuid> {
        self.history_row_at(
            project,
            kind,
            actor_side,
            actor,
            on_behalf,
            subject,
            happened_on,
            facts,
            // Never after the day it happened (the order CHECKs and RACE-1 compare them).
            Utc::now().min(
                happened_on.and_time(chrono::NaiveTime::MIN).and_utc() + chrono::Duration::hours(6),
            ),
        )
        .await
    }

    /// [`Self::history_row`] at a given instant, for tests on a fixed clock: the history never
    /// runs backwards, so a row stamped with the real clock would sit before every later
    /// fixed-time event.
    #[allow(clippy::too_many_arguments)]
    pub async fn history_row_at(
        &self,
        project: ProjectId,
        kind: &str,
        actor_side: &str,
        actor: Option<UserId>,
        on_behalf: Option<Uuid>,
        subject: Uuid,
        happened_on: NaiveDate,
        facts: serde_json::Value,
        at: DateTime<Utc>,
    ) -> sqlx::Result<Uuid> {
        sqlx::query_scalar(
            "insert into app.project_history              (studio_id, project_id, kind, at, happened_on, actor_side, actor_id, on_behalf_id, subject_id, facts)              values ($1, $2, $3, $10, $4, $5, $6, $7, $8, $9) returning id",
        )
        .bind(self.id.as_uuid())
        .bind(project.as_uuid())
        .bind(kind)
        .bind(happened_on)
        .bind(actor_side)
        .bind(actor.map(|u| u.as_uuid()))
        .bind(on_behalf)
        .bind(subject)
        .bind(facts)
        .bind(at)
        .fetch_one(&self.admin)
        .await
    }

    /// A file row with an object key in the D4 layout. Returns the file id.
    pub async fn file(&self, f: NewFile<'_>) -> sqlx::Result<Uuid> {
        let id = Uuid::now_v7();
        let key = format!(
            "s/{}/p/{}/f/{id}/original",
            self.id.as_uuid(),
            f.project.as_uuid()
        );
        sqlx::query(
            "insert into app.files (id, studio_id, project_id, purpose, media_kind, source_format, \
             original_name, content_type, size_bytes, object_key, status, uploaded_by, ready_at, \
             deleted_at, deleted_by) \
             values ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, \
             case when $11 = 'ready' then now() end, $13, case when $13 is not null then $12 end)",
        )
        .bind(id)
        .bind(self.id.as_uuid())
        .bind(f.project.as_uuid())
        .bind(f.purpose)
        .bind(f.media_kind)
        .bind(f.source_format)
        .bind(f.original_name)
        .bind(f.content_type)
        .bind(f.size_bytes)
        .bind(&key)
        .bind(f.status)
        .bind(f.uploaded_by.as_uuid())
        .bind(f.deleted_at)
        .execute(&self.admin)
        .await?;
        Ok(id)
    }

    /// A current (not superseded) rendition of `file` of `kind` (e.g. `"video_720"`).
    pub async fn rendition(&self, file: Uuid, kind: &str) -> sqlx::Result<Uuid> {
        let id = Uuid::now_v7();
        sqlx::query(
            "insert into app.renditions (id, studio_id, project_id, file_id, kind, object_key, \
             content_type, size_bytes, meta) \
             select $1::uuid, f.studio_id, f.project_id, f.id, $3::text, \
             's/' || f.studio_id || '/p/' || f.project_id || '/f/' || f.id || '/r/' || $1::uuid || '/' || $3::text, \
             'application/octet-stream', 512, '{}'::jsonb \
             from app.files f where f.id = $2",
        )
        .bind(id)
        .bind(file)
        .bind(kind)
        .execute(&self.admin)
        .await?;
        Ok(id)
    }

    // -----------------------------------------------------------------------------------------
    // Plan 4 review fixtures (F3). Written by the owner, so no guard or policy applies: they
    // set up states, they never test the code under test.
    // -----------------------------------------------------------------------------------------

    /// A comment (see [`NewComment`]). Returns its id.
    pub async fn comment(&self, c: NewComment<'_>) -> sqlx::Result<Uuid> {
        let id = Uuid::now_v7();
        let sent = c.round.is_some();
        sqlx::query(
            "insert into app.comments (id, studio_id, project_id, milestone_id, version_id, \
             version_item_id, slot_id, file_id, side, author_id, logged_by, body, anchor_kind, \
             frame_index, fps_num, fps_den, status, number, round_id, sent_at, held_back_by, \
             held_back_at, pending_verdict, reopens_comment_id, not_changing_reason, \
             addressed_in_version_id, created_at, updated_at) \
             select $1, vi.studio_id, vi.project_id, v.milestone_id, vi.version_id, vi.id, \
             vi.slot_id, vi.file_id, $3, $4, $5, $6, 'whole', \
             case when f.media_kind = 'video' then 0 end, \
             case when f.media_kind = 'video' then f.fps_num end, \
             case when f.media_kind = 'video' then f.fps_den end, \
             $7, $8, $9, case when $10 then now() end, $11, \
             case when $11::uuid is not null then now() end, \
             case when $12 then 'verified' end, $13, $14, $15, now(), now() \
             from app.version_items vi join app.versions v on v.id = vi.version_id \
             join app.files f on f.id = vi.file_id where vi.id = $2",
        )
        .bind(id)
        .bind(c.item)
        .bind(c.side)
        .bind(c.author.as_uuid())
        .bind(c.logged_by.map(|u| u.as_uuid()))
        .bind(c.body)
        .bind(c.status)
        .bind(c.number)
        .bind(c.round)
        .bind(sent)
        .bind(c.held_back_by.map(|u| u.as_uuid()))
        .bind(c.pending_verdict)
        .bind(c.reopens)
        .bind(c.not_changing_reason)
        .bind(c.addressed_in)
        .execute(&self.admin)
        .await?;
        if let Some(round) = c.round {
            // The send counts the comments it carries; so does the fixture (invariant R4).
            sqlx::query(
                "update app.rounds set comment_count =                  (select count(*) from app.comments where round_id = $1)::int where id = $1",
            )
            .bind(round)
            .execute(&self.admin)
            .await?;
        }
        Ok(id)
    }

    /// Client feedback logged by the studio (`logged`, D38), not recorded yet.
    pub async fn logged_comment(&self, item: Uuid, by: UserId, body: &str) -> sqlx::Result<Uuid> {
        self.comment(NewComment {
            status: "logged",
            body,
            logged_by: Some(by),
            ..NewComment::draft(item, by)
        })
        .await
    }

    /// An on-behalf record of `kind` about `subject`, or the existing one (one record covers a
    /// round and the approvals made in it). Returns its id.
    async fn review_record(
        &self,
        project: Uuid,
        kind: &str,
        subject: Uuid,
        r: Recorded<'_>,
    ) -> sqlx::Result<Uuid> {
        let existing: Option<Uuid> = sqlx::query_scalar(
            "select id from app.on_behalf_records where subject_kind = $1 and subject_id = $2",
        )
        .bind(kind)
        .bind(subject)
        .fetch_optional(&self.admin)
        .await?;
        if let Some(id) = existing {
            return Ok(id);
        }
        self.on_behalf(
            ProjectId(project),
            kind,
            subject,
            r.via,
            r.agreed_on,
            r.note,
            r.by,
        )
        .await
    }

    /// A counted round on `version` (its milestone and project), number `number`, sent by
    /// `sent_by`; with `recorded`, recorded on the client's behalf (a `round` record first, as
    /// the recorded paths write it, and `arrived_on` the day agreed). Returns the round id.
    pub async fn round(
        &self,
        version: Uuid,
        number: i32,
        sent_by: UserId,
        extra: bool,
        recorded: Option<Recorded<'_>>,
    ) -> sqlx::Result<Uuid> {
        let id = Uuid::now_v7();
        let project: Uuid = sqlx::query_scalar("select project_id from app.versions where id = $1")
            .bind(version)
            .fetch_one(&self.admin)
            .await?;
        let record = match recorded {
            Some(r) => Some(self.review_record(project, "round", id, r).await?),
            None => None,
        };
        let arrived = recorded.map(|r| r.agreed_on);
        sqlx::query(
            "insert into app.rounds (id, studio_id, project_id, milestone_id, version_id, number, \
             extra, sent_by, sent_at, feedback_due_on, arrived_on, on_behalf_id) \
             select $1, v.studio_id, v.project_id, v.milestone_id, v.id, $3, $4, $5, now(), \
             v.feedback_due_on, coalesce($6, (now() at time zone 'Asia/Kolkata')::date), $7 \
             from app.versions v where v.id = $2",
        )
        .bind(id)
        .bind(version)
        .bind(number)
        .bind(extra)
        .bind(sent_by.as_uuid())
        .bind(arrived)
        .bind(record)
        .execute(&self.admin)
        .await?;
        Ok(id)
    }

    /// An approval of an item's (slot, file), optionally made in `round`; with `recorded`,
    /// linked to the round's record (in a round) or to the version's `approval` record (a
    /// recorded whole-version approval). Returns its id.
    pub async fn approval(
        &self,
        item: Uuid,
        approved_by: UserId,
        round: Option<Uuid>,
        recorded: Option<Recorded<'_>>,
    ) -> sqlx::Result<Uuid> {
        let id = Uuid::now_v7();
        let (project, version): (Uuid, Uuid) =
            sqlx::query_as("select project_id, version_id from app.version_items where id = $1")
                .bind(item)
                .fetch_one(&self.admin)
                .await?;
        let record = match (recorded, round) {
            (None, _) => None,
            (Some(r), Some(round)) => Some(self.review_record(project, "round", round, r).await?),
            (Some(r), None) => Some(self.review_record(project, "approval", version, r).await?),
        };
        sqlx::query(
            "insert into app.approvals (id, studio_id, project_id, milestone_id, version_id, \
             slot_id, file_id, round_id, approved_by, approved_at, on_behalf_id) \
             select $1, vi.studio_id, vi.project_id, v.milestone_id, vi.version_id, vi.slot_id, \
             vi.file_id, $3, $4, now(), $5 \
             from app.version_items vi join app.versions v on v.id = vi.version_id where vi.id = $2",
        )
        .bind(id)
        .bind(item)
        .bind(round)
        .bind(approved_by.as_uuid())
        .bind(record)
        .execute(&self.admin)
        .await?;
        if let Some(round) = round {
            // A round counts the approvals made in it (invariant R4).
            sqlx::query(
                "update app.rounds set approved_count =                  (select count(*) from app.approvals where round_id = $1)::int where id = $1",
            )
            .bind(round)
            .execute(&self.admin)
            .await?;
        }
        Ok(id)
    }

    /// Finish `milestone` the way the last approval of its review does (D18): when it is a review
    /// milestone whose current shared version is fully approved and it was not reopened, its
    /// status becomes `done`. Call it after approving fixture items through [`Self::approval`],
    /// which only writes the approval (invariant R2 otherwise). A no-op when the review is not
    /// complete.
    pub async fn finish_review_if_complete(&self, milestone: MilestoneId) -> sqlx::Result<()> {
        sqlx::query(
            "update app.milestones m set status = 'done', completed_at = coalesce(m.completed_at, now())              where m.id = $1 and m.kind = 'review' and m.status <> 'done'                and m.review_reopened_at is null and app.review_complete_unscoped(m.id)",
        )
        .bind(milestone.as_uuid())
        .execute(&self.admin)
        .await?;
        Ok(())
    }

    /// A pending extra-round request for `round` (which should be `extra`), carrying the
    /// round's record when the round was recorded (D6). Returns its id.
    pub async fn extra_request(&self, round: Uuid, requested_by: UserId) -> sqlx::Result<Uuid> {
        let id = Uuid::now_v7();
        sqlx::query(
            "insert into app.approval_requests (id, studio_id, project_id, kind, round_id, \
             requested_by, requested_at, on_behalf_id) \
             select $1, r.studio_id, r.project_id, 'extra_round', r.id, $3, now(), r.on_behalf_id \
             from app.rounds r where r.id = $2",
        )
        .bind(id)
        .bind(round)
        .bind(requested_by.as_uuid())
        .execute(&self.admin)
        .await?;
        Ok(id)
    }

    /// Confirm `project`'s plan the way a Lead recording the client's confirmation leaves it
    /// (FX8, DATA-9): a confirmed plan snapshot with its on-behalf record, the history row,
    /// then the project's status. A bare `update app.projects set plan_status = 'confirmed'`
    /// leaves a state no writer can reach (invariants D8, T5, H3). A no-op when the plan is
    /// already confirmed. `by` must be a studio user of this studio. Written by the owner.
    pub async fn confirm_plan(&self, project: ProjectId, by: UserId) -> sqlx::Result<()> {
        // Before every fixed clock the tests use (late 2026): later project writes never carry an
        // earlier time than this event (RACE-1).
        let before_fixed_clocks = NaiveDate::from_ymd_opt(2026, 11, 30)
            .unwrap_or_default()
            .and_time(chrono::NaiveTime::MIN)
            .and_utc();
        self.confirm_plan_at(project, by, Utc::now().min(before_fixed_clocks))
            .await
    }

    /// [`Self::confirm_plan`] stamped at `at` (see [`Self::history_row_at`]).
    pub async fn confirm_plan_at(
        &self,
        project: ProjectId,
        by: UserId,
        at: DateTime<Utc>,
    ) -> sqlx::Result<()> {
        let status: String =
            sqlx::query_scalar("select plan_status from app.projects where id = $1")
                .bind(project.as_uuid())
                .fetch_one(&self.admin)
                .await?;
        if status == "confirmed" {
            return Ok(());
        }
        let snapshot = Uuid::now_v7();
        let today = at.date_naive();
        let version: i32 = sqlx::query_scalar(
            "select coalesce(max(version), 0) + 1 from app.plan_snapshots where project_id = $1",
        )
        .bind(project.as_uuid())
        .fetch_one(&self.admin)
        .await?;
        let record = self
            .on_behalf(
                project,
                "plan_confirmation",
                snapshot,
                "call",
                today,
                "Confirmed on the call (fixture)",
                by,
            )
            .await?;
        sqlx::query(
            "insert into app.plan_snapshots (id, studio_id, project_id, version, status, content,              sent_by, sent_at, confirmed_by, confirmed_at, on_behalf_id)              values ($1, $2, $3, $6, 'confirmed', '[]'::jsonb, $4, $7, $4, $7, $5)",
        )
        .bind(snapshot)
        .bind(self.id.as_uuid())
        .bind(project.as_uuid())
        .bind(by.as_uuid())
        .bind(record)
        .bind(version)
        .bind(at)
        .execute(&self.admin)
        .await?;
        self.history_row_at(
            project,
            "plan_confirmed",
            "studio",
            Some(by),
            Some(record),
            snapshot,
            today,
            serde_json::json!({ "version": version }),
            at,
        )
        .await?;
        sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
            .bind(project.as_uuid())
            .execute(&self.admin)
            .await?;
        Ok(())
    }

    /// Make `project` releasable (Plan 4 D23, B2-7), the way a Lead gets there: the plan is
    /// confirmed, and the final review (the last review milestone by position, else the
    /// Delivery milestone) gets a review version with one ready item, shared with the client
    /// and approved by `by`. Using a review milestone when there is one leaves the Delivery
    /// milestone's client numbers to the finals. Returns that review version. Written by the
    /// owner.
    pub async fn ready_to_release(&self, project: ProjectId, by: UserId) -> sqlx::Result<Uuid> {
        self.ready_to_release_at(project, by, Utc::now()).await
    }

    /// [`Self::ready_to_release`] with the confirmed plan stamped at `at`.
    pub async fn ready_to_release_at(
        &self,
        project: ProjectId,
        by: UserId,
        at: DateTime<Utc>,
    ) -> sqlx::Result<Uuid> {
        self.confirm_plan_at(project, by, at).await?;
        let delivery: Uuid = sqlx::query_scalar(
            "select id from app.milestones where project_id = $1 \
             and kind in ('review', 'delivery') \
             order by kind = 'review' desc, position desc limit 1",
        )
        .bind(project.as_uuid())
        .fetch_one(&self.admin)
        .await?;
        let (number, client_number): (i32, i32) = sqlx::query_as(
            "select coalesce(max(number), 0) + 1, coalesce(max(client_number), 0) + 1 \
             from app.versions where milestone_id = $1",
        )
        .bind(delivery)
        .fetch_one(&self.admin)
        .await?;
        let slot = self
            .slot(
                MilestoneId(delivery),
                100,
                &format!(
                    "Final review {}",
                    &Uuid::now_v7().simple().to_string()[20..]
                ),
                by,
            )
            .await?;
        let file = self
            .file(NewFile::ready(project, "review", "final_review.mp4", by))
            .await?;
        let version = self
            .version(NewVersion {
                shared_as: Some(client_number),
                items: &[(slot, file)],
                ..NewVersion::internal(MilestoneId(delivery), number, by)
            })
            .await?;
        let item: Uuid =
            sqlx::query_scalar("select id from app.version_items where version_id = $1")
                .bind(version)
                .fetch_one(&self.admin)
                .await?;
        self.approval(item, by, None, None).await?;
        Ok(version)
    }

    /// Set a version's feedback due date (D20), as a share stamps it.
    pub async fn set_feedback_due(&self, version: Uuid, due: NaiveDate) -> sqlx::Result<()> {
        sqlx::query(
            "update app.versions set feedback_due_on = $2, \
             review_opened_at = coalesce(review_opened_at, shared_at, now()) where id = $1",
        )
        .bind(version)
        .bind(due)
        .execute(&self.admin)
        .await?;
        Ok(())
    }
}
