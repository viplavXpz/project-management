//! Task 5 data layer: built-in role seed, principal loader, runtime pool hygiene.

use std::collections::BTreeSet;

use chrono::{NaiveDate, TimeZone, Utc};
use db::principal_loader::load_principal;
use db::roles::{BUILTIN_ROLES, seed_builtin_roles};
use db::testing::{MemberStatus, TestDb, UserStatus};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::clock::FixedClock;
use domain::ids::{RoleId, UserId};
use domain::principal::{Principal, ProjectScope, Side};
use sqlx::PgPool;
use uuid::Uuid;

fn keys(caps: impl IntoIterator<Item = Cap>) -> BTreeSet<&'static str> {
    caps.into_iter().map(Cap::key).collect()
}

async fn stored_caps(pool: &PgPool, role: RoleId) -> BTreeSet<String> {
    sqlx::query_scalar::<_, String>("select cap_key from app.role_capabilities where role_id = $1")
        .bind(role.as_uuid())
        .fetch_all(pool)
        .await
        .unwrap()
        .into_iter()
        .collect()
}

fn as_strings(set: &BTreeSet<&str>) -> BTreeSet<String> {
    set.iter().map(|s| s.to_string()).collect()
}

/// What the Freelancer role holds: the built-in Artist's list before 9 Dec 2026, less the AI helper.
const FREELANCER: &[&str] = &[
    "project.view",
    "milestone.view_internal_work",
    "version.view_internal",
    "version.view_shared",
    "version.upload",
    "comment.create",
    "comment.resolve_own",
    "files.view_internal",
    "brief.upload",
    "final.download",
    "final.upload",
    "work.status_own",
    "people.view_artist_names",
];
/// The built-in Artist: since 9 Dec 2026 (migration 0085) an artist runs their own projects.
const ARTIST: &[&str] = &[
    "project.view",
    "project.create",
    "project.edit",
    "project.archive",
    "milestone.edit",
    "task.edit",
    "task.assign",
    "plan.send",
    "date_change.request",
    "client_decision.record",
    "delay_flag.view",
    "studio_note.post",
    "schedule.view_all",
    "version.share",
    "comment.assign",
    "comment.resolve_any",
    "round.mark_not_counted",
    "extra_round.decide",
    "watermark.manage",
    "people.view_client_contacts",
    "client.invite",
    "history.export",
    "milestone.view_internal_work",
    "version.view_internal",
    "version.view_shared",
    "version.upload",
    "comment.create",
    "comment.resolve_own",
    "files.view_internal",
    "brief.upload",
    "final.download",
    "final.upload",
    "work.status_own",
    "people.view_artist_names",
    // AI helper: on for Artist, not for the Freelancer role (controller ruling); being a
    // freelancer is refused by the helper whatever the role.
    "assistant.use",
];
const CLIENT_LEAD: &[&str] = &[
    "project.view",
    "version.view_shared",
    "comment.create",
    "feedback.send",
    "version.approve",
    "plan.confirm",
    "date_change.decide",
    "extra_round.request",
    "client.invite",
    "brief.upload",
    "final.download",
];
const CLIENT_REVIEWER: &[&str] = &[
    "project.view",
    "version.view_shared",
    "comment.create",
    "brief.upload",
    "final.download",
];
const LEAD_EXCLUDED: &[&str] = &[
    "users.manage",
    "roles.manage",
    "settings.manage",
    "audit.view",
    "preview_as.use",
    // Plan 7 (D28): system alerts go to Admins only.
    "alerts.receive",
];

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn builtin_role_capabilities_match_brief(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();

    let all_studio = keys(studio_offerable_caps());
    let lead: BTreeSet<&str> = all_studio
        .iter()
        .copied()
        .filter(|k| !LEAD_EXCLUDED.contains(k) && !k.starts_with("sales."))
        .collect();
    let artist: BTreeSet<&str> = ARTIST.iter().copied().collect();
    let freelancer: BTreeSet<&str> = FREELANCER.iter().copied().collect();
    let expect = [
        (
            "admin",
            roles.admin,
            "studio",
            Some("all"),
            "Admin",
            all_studio.clone(),
        ),
        (
            "lead",
            roles.lead,
            "studio",
            Some("all"),
            "Lead Artist",
            lead,
        ),
        (
            "artist",
            roles.artist,
            "studio",
            Some("assigned"),
            "Artist",
            artist.clone(),
        ),
        (
            "freelancer",
            roles.freelancer,
            "studio",
            Some("assigned"),
            "Freelancer",
            freelancer,
        ),
        (
            "client_lead",
            roles.client_lead,
            "client",
            None,
            "Client lead",
            CLIENT_LEAD.iter().copied().collect(),
        ),
        (
            "client_reviewer",
            roles.client_reviewer,
            "client",
            None,
            "Client reviewer",
            CLIENT_REVIEWER.iter().copied().collect(),
        ),
    ];
    for (key, id, side, scope, name, caps) in expect {
        let row: (String, String, Option<String>, String, bool, Uuid) = sqlx::query_as(
            "select builtin_key, side, project_scope, name, is_builtin, studio_id \
             from app.roles where id = $1",
        )
        .bind(id.as_uuid())
        .fetch_one(&db.admin)
        .await
        .unwrap();
        assert_eq!(
            row,
            (
                key.to_string(),
                side.to_string(),
                scope.map(str::to_string),
                name.to_string(),
                true,
                s.id.as_uuid()
            )
        );
        assert_eq!(stored_caps(&db.admin, id).await, as_strings(&caps), "{key}");
        let def = BUILTIN_ROLES.iter().find(|r| r.key == key).unwrap();
        assert_eq!(keys(def.caps()), caps, "{key} definition");
    }
    let n: i64 = sqlx::query_scalar("select count(*) from app.roles")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(n, 8, "six studio built-ins and the two sales roles");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn seed_builtin_roles_is_idempotent(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let first = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    let caps_before: i64 = sqlx::query_scalar("select count(*) from app.role_capabilities")
        .fetch_one(&db.admin)
        .await
        .unwrap();

    let second = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    assert_eq!(first, second, "same role ids");
    let caps_after: i64 = sqlx::query_scalar("select count(*) from app.role_capabilities")
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(caps_before, caps_after);

    // Re-seeding keeps edits to editable built-ins but restores the fixed Admin set.
    s.set_role_caps(first.lead, &[Cap::ProjectView])
        .await
        .unwrap();
    s.set_role_caps(first.admin, &[Cap::ProjectView])
        .await
        .unwrap();
    seed_builtin_roles(&mut conn, s.id).await.unwrap();
    assert_eq!(
        stored_caps(&db.admin, first.lead).await,
        as_strings(&keys([Cap::ProjectView]))
    );
    assert_eq!(
        stored_caps(&db.admin, first.admin).await,
        as_strings(&keys(studio_offerable_caps()))
    );
}

/// AI helper (0080): `assistant.use` is on for the built-in Lead and Artist, in a new studio
/// (the seed) and in an existing one (the migration's top-up, re-run here on roles made after
/// the migration, as on a database that had them before it). The top-up mirrors the seed: Admin
/// (whose set is every capability) gets it too; the built-in Freelancer role does not (controller
/// ruling), and the helper refuses anyone marked as a freelancer whatever their role. Client and
/// custom roles are never touched.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn built_in_lead_and_artist_hold_assistant_use(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();

    // A new studio: the seed.
    let fresh = db.studio("Fresh").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, fresh.id).await.unwrap();
    drop(conn);
    for (key, role, holds) in [
        ("admin", roles.admin, true),
        ("lead", roles.lead, true),
        ("artist", roles.artist, true),
        ("freelancer", roles.freelancer, false),
        ("client_lead", roles.client_lead, false),
        ("client_reviewer", roles.client_reviewer, false),
    ] {
        assert_eq!(
            stored_caps(&db.admin, role).await.contains("assistant.use"),
            holds,
            "seeded {key}"
        );
    }

    // An existing studio: the migration's top-up.
    let s = db.studio("Xperienz").await.unwrap();
    let mut builtin = Vec::new();
    for (key, side, scope) in [
        ("admin", Side::Studio, Some(ProjectScope::All)),
        ("lead", Side::Studio, Some(ProjectScope::All)),
        ("artist", Side::Studio, Some(ProjectScope::Assigned)),
        ("freelancer", Side::Studio, Some(ProjectScope::Assigned)),
        ("client_lead", Side::Client, None),
        ("client_reviewer", Side::Client, None),
    ] {
        builtin.push((
            key,
            s.builtin_role(key, side, key, scope, &[Cap::ProjectView])
                .await
                .unwrap(),
        ));
    }
    let custom = s
        .role(
            Side::Studio,
            "Custom",
            Some(ProjectScope::All),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let migration = include_str!("../../migrations/0080_assistant_access.sql");
    let grant = migration
        .split("-- Top-up: assistant.use for the built-in studio roles of existing studios.")
        .nth(1)
        .expect("the top-up")
        .split("\n----")
        .next()
        .unwrap();
    // 0084 takes it back from the built-in Freelancer role, which 0080 gave it.
    let correction = include_str!("../../migrations/0084_freelancer_no_assistant.sql");
    for _ in 0..2 {
        // Idempotent.
        sqlx::raw_sql(grant).execute(&db.admin).await.unwrap();
        sqlx::raw_sql(correction).execute(&db.admin).await.unwrap();
    }
    for (key, role) in builtin {
        assert_eq!(
            stored_caps(&db.admin, role).await.contains("assistant.use"),
            ["admin", "lead", "artist"].contains(&key),
            "existing {key}"
        );
    }
    assert!(
        !stored_caps(&db.admin, custom)
            .await
            .contains("assistant.use"),
        "custom roles are not touched"
    );
}

// ---------------------------------------------------------------------------------------------
// load_principal
// ---------------------------------------------------------------------------------------------

async fn load(db: &TestDb, user: UserId, clock: &FixedClock) -> Option<Principal> {
    with_user(&db.app, user, async |c| {
        load_principal(c, user, clock).await
    })
    .await
    .unwrap()
}

fn clock() -> FixedClock {
    FixedClock::new(Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap())
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn load_principal_builds_studio_and_client_principals(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let p1 = s.project(company, "P1", "One").await.unwrap();
    let p2 = s.project(company, "P2", "Two").await.unwrap();
    let admin = s
        .staff("Asha", "asha@xperie.nz", roles.admin)
        .await
        .unwrap();
    let artist = s
        .staff("Arun", "arun@xperie.nz", roles.artist)
        .await
        .unwrap();
    s.assign(p1, artist).await.unwrap();
    s.member(p2, artist, None, MemberStatus::Removed)
        .await
        .unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    s.member(p1, riya, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.member(p2, riya, Some(roles.client_reviewer), MemberStatus::Invited)
        .await
        .unwrap();
    let c = clock();

    let a = load(&db, admin, &c).await.unwrap();
    assert_eq!(
        (a.user_id, a.studio_id, a.side),
        (admin, s.id, Side::Studio)
    );
    let role = a.studio_role.as_ref().unwrap();
    assert_eq!(role.role_id, roles.admin);
    assert_eq!(role.scope, ProjectScope::All);
    assert_eq!(keys(role.caps.iter()), keys(studio_offerable_caps()));
    assert!(a.preview_of.is_none());

    let ar = load(&db, artist, &c).await.unwrap();
    let role = ar.studio_role.as_ref().unwrap();
    assert_eq!(role.scope, ProjectScope::Assigned);
    assert_eq!(
        ar.memberships.keys().copied().collect::<Vec<_>>(),
        vec![p1],
        "removed membership excluded"
    );
    assert!(domain::can::can(&ar, Cap::ProjectView, Some(p1)));
    assert!(!domain::can::can(&ar, Cap::ProjectView, Some(p2)));

    let r = load(&db, riya, &c).await.unwrap();
    assert_eq!(r.side, Side::Client);
    assert!(r.studio_role.is_none());
    assert_eq!(r.memberships.len(), 1, "invited membership excluded");
    let grant = &r.memberships[&p1];
    assert_eq!(grant.role_id, roles.client_lead);
    assert_eq!(
        keys(grant.caps.iter()),
        CLIENT_LEAD.iter().copied().collect()
    );
    assert!(domain::can::can(&r, Cap::VersionApprove, Some(p1)));
    assert!(!domain::can::can(&r, Cap::ProjectView, Some(p2)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn load_principal_returns_none_for_deactivated(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let arun = s
        .staff("Arun", "arun@xperie.nz", roles.artist)
        .await
        .unwrap();
    let c = clock();
    assert!(load(&db, riya, &c).await.is_some());
    assert!(load(&db, arun, &c).await.is_some());

    s.set_user_status(riya, UserStatus::Deactivated)
        .await
        .unwrap();
    s.set_user_status(arun, UserStatus::Deactivated)
        .await
        .unwrap();
    assert!(load(&db, riya, &c).await.is_none());
    assert!(load(&db, arun, &c).await.is_none());

    // Invited (not yet accepted) users have no principal either.
    let inv = s.client(company, "Dev", "dev@kestrel.com").await.unwrap();
    s.set_user_status(inv, UserStatus::Invited).await.unwrap();
    assert!(load(&db, inv, &c).await.is_none());
    // Unknown user.
    assert!(load(&db, UserId::new(), &c).await.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn load_principal_ends_freelancer_access_at_ist_end_of_day(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    let kai = s
        .freelancer(
            "Kai",
            "kai@freelance.example",
            roles.freelancer,
            NaiveDate::from_ymd_opt(2026, 12, 15).unwrap(),
        )
        .await
        .unwrap();
    let c = FixedClock::new(Utc.with_ymd_and_hms(2026, 12, 15, 18, 29, 59).unwrap());
    assert!(load(&db, kai, &c).await.is_some());
    c.set(Utc.with_ymd_and_hms(2026, 12, 15, 18, 30, 0).unwrap());
    assert!(load(&db, kai, &c).await.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn load_principal_reads_capabilities_fresh(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    let arun = s
        .staff("Arun", "arun@xperie.nz", roles.artist)
        .await
        .unwrap();
    let c = clock();
    let before = load(&db, arun, &c).await.unwrap();
    assert!(before.studio_role.unwrap().caps.contains(Cap::ProjectView));

    s.set_role_caps(roles.artist, &[Cap::CommentCreate])
        .await
        .unwrap();
    let after = load(&db, arun, &c).await.unwrap();
    let caps = after.studio_role.unwrap().caps;
    assert!(!caps.contains(Cap::ProjectView));
    assert!(caps.contains(Cap::CommentCreate));
}

// ---------------------------------------------------------------------------------------------
// Runtime pool hygiene (Task 4 review M2)
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn runtime_pool_resets_session_guc_on_release(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let opts = (*db.app.connect_options()).clone();
    let runtime = db::pool::app_pool_options(1)
        .connect_with(opts)
        .await
        .unwrap();

    let mut c = runtime.acquire().await.unwrap();
    let pid: i32 = sqlx::query_scalar("select pg_backend_pid()")
        .fetch_one(&mut *c)
        .await
        .unwrap();
    // A session-level (not transaction-local) setting: exactly what with_user never does.
    sqlx::query("select set_config('app.user_id', $1, false)")
        .bind(Uuid::now_v7().to_string())
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);

    let mut c = runtime.acquire().await.unwrap();
    let (pid2, setting): (i32, Option<String>) =
        sqlx::query_as("select pg_backend_pid(), nullif(current_setting('app.user_id', true), '')")
            .fetch_one(&mut *c)
            .await
            .unwrap();
    assert_eq!(pid, pid2, "same pooled connection");
    assert_eq!(setting, None, "session GUC reset on release");
}
