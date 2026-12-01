//! F: principals for the notifier equal the API's, and the recipient rules.

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::notify_side::{contacts, principals_for_project, studio_principals};
use db::principal_loader::load_principal;
use db::testing::{MemberStatus, NewUser, StudioFixture, TestDb, UserStatus};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::clock::FixedClock;
use domain::ids::{MilestoneId, ProjectId, StudioId, UserId};
use domain::notify::catalogue::{Category, Channel};
use domain::planning::MilestoneKind;
use domain::principal::{Principal, ProjectScope, Side};
use notify::alerts::{self, AdminAlert, AlertKind};
use notify::recipients::{Who, resolve};
use sqlx::PgPool;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 6, 0, 0).unwrap()
}

fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, day).unwrap()
}

#[allow(dead_code)]
struct World {
    db: TestDb,
    s: StudioFixture,
    project: ProjectId,
    other_project: ProjectId,
    milestone: MilestoneId,
    admin: UserId,
    lead: UserId,
    artist_on: UserId,
    artist_off: UserId,
    freelancer_before: UserId,
    freelancer_after: UserId,
    deactivated: UserId,
    client_lead: UserId,
    client_reviewer: UserId,
    removed: UserId,
    invited: UserId,
}

const CLIENT_LEAD: &[Cap] = &[
    Cap::ProjectView,
    Cap::VersionViewShared,
    Cap::CommentCreate,
    Cap::FeedbackSend,
    Cap::VersionApprove,
    Cap::PlanConfirm,
    Cap::DateChangeDecide,
    Cap::ExtraRoundRequest,
    Cap::FinalDownload,
];
const CLIENT_REVIEWER: &[Cap] = &[Cap::ProjectView, Cap::VersionViewShared, Cap::CommentCreate];
const ARTIST: &[Cap] = &[
    Cap::ProjectView,
    Cap::VersionViewInternal,
    Cap::CommentCreate,
];

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let admin_role = s
        .builtin_role(
            "admin",
            Side::Studio,
            "Admin",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    let lead_caps: Vec<Cap> = studio_offerable_caps()
        .into_iter()
        .filter(|c| {
            !matches!(
                c,
                Cap::UsersManage
                    | Cap::RolesManage
                    | Cap::SettingsManage
                    | Cap::AuditView
                    | Cap::PreviewAsUse
                    | Cap::AlertsReceive
            )
        })
        .collect();
    let lead_role = s
        .builtin_role(
            "lead",
            Side::Studio,
            "Lead",
            Some(ProjectScope::All),
            &lead_caps,
        )
        .await
        .unwrap();
    let artist_role = s
        .builtin_role(
            "artist",
            Side::Studio,
            "Artist",
            Some(ProjectScope::Assigned),
            ARTIST,
        )
        .await
        .unwrap();
    let client_lead_role = s
        .builtin_role(
            "client_lead",
            Side::Client,
            "Client lead",
            None,
            CLIENT_LEAD,
        )
        .await
        .unwrap();
    let client_reviewer_role = s
        .builtin_role(
            "client_reviewer",
            Side::Client,
            "Client reviewer",
            None,
            CLIENT_REVIEWER,
        )
        .await
        .unwrap();

    let company = s.client_company("Kestrel").await.unwrap();
    let project = s.project(company, "KES", "Kestrel film").await.unwrap();
    let other_project = s.project(company, "KE2", "Kestrel two").await.unwrap();
    let milestone = s
        .milestone(
            project,
            0,
            "Lighting",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 10),
        )
        .await
        .unwrap();

    let admin = s
        .staff("Ada Admin", "ada@xperie.nz", admin_role)
        .await
        .unwrap();
    let lead = s
        .staff("Lena Lead", "lena@xperie.nz", lead_role)
        .await
        .unwrap();
    let artist_on = s
        .staff("Arjun", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    s.assign(project, artist_on).await.unwrap();
    s.assign(other_project, artist_on).await.unwrap();
    let artist_off = s
        .staff("Omar", "omar@xperie.nz", artist_role)
        .await
        .unwrap();
    s.assign(other_project, artist_off).await.unwrap();
    let freelancer_before = s
        .freelancer("Fay", "fay@example.com", artist_role, d(12, 31))
        .await
        .unwrap();
    s.assign(project, freelancer_before).await.unwrap();
    let freelancer_after = s
        .freelancer("Finn", "finn@example.com", artist_role, d(11, 30))
        .await
        .unwrap();
    s.assign(project, freelancer_after).await.unwrap();
    let deactivated = s.staff("Dev", "dev@xperie.nz", lead_role).await.unwrap();
    s.set_user_status(deactivated, UserStatus::Deactivated)
        .await
        .unwrap();

    let client_lead = s
        .client(company, "Riya Rao", "riya@kestrel.com")
        .await
        .unwrap();
    s.member(
        project,
        client_lead,
        Some(client_lead_role),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    s.member(
        other_project,
        client_lead,
        Some(client_reviewer_role),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    let client_reviewer = s.client(company, "Ravi", "ravi@kestrel.com").await.unwrap();
    s.member(
        project,
        client_reviewer,
        Some(client_reviewer_role),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    let removed = s.client(company, "Rex", "rex@kestrel.com").await.unwrap();
    s.member(
        project,
        removed,
        Some(client_lead_role),
        MemberStatus::Removed,
    )
    .await
    .unwrap();
    let invited = s
        .user(NewUser {
            side: Side::Client,
            display_name: "Ina",
            email: Some("ina@kestrel.com"),
            phone: None,
            google_sub: None,
            status: UserStatus::Invited,
        })
        .await
        .unwrap();
    s.link_client(invited, company).await.unwrap();
    s.member(
        project,
        invited,
        Some(client_lead_role),
        MemberStatus::Invited,
    )
    .await
    .unwrap();

    World {
        db,
        s,
        project,
        other_project,
        milestone,
        admin,
        lead,
        artist_on,
        artist_off,
        freelancer_before,
        freelancer_after,
        deactivated,
        client_lead,
        client_reviewer,
        removed,
        invited,
    }
}

fn same(a: &Principal, b: &Principal) -> bool {
    a.user_id == b.user_id
        && a.studio_id == b.studio_id
        && a.side == b.side
        && a.studio_role == b.studio_role
        && a.memberships == b.memberships
        && a.preview_of == b.preview_of
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn principals_match_principal_loader(pool: PgPool) {
    let w = world(pool).await;
    let notifier = w.db.notifier_pool().await.unwrap();
    let mut conn = notifier.acquire().await.unwrap();
    let got = principals_for_project(&mut conn, w.project, now())
        .await
        .unwrap();
    let clock = FixedClock::new(now());
    let everyone = [
        (w.admin, true),
        (w.lead, true),
        (w.artist_on, true),
        (w.artist_off, false),
        (w.freelancer_before, true),
        (w.freelancer_after, false),
        (w.deactivated, false),
        (w.client_lead, true),
        (w.client_reviewer, true),
        (w.removed, false),
        (w.invited, false),
    ];
    for (user, expected) in everyone {
        let api = with_user(&w.db.app, user, async |c| {
            load_principal(c, user, &clock).await
        })
        .await
        .unwrap();
        let mine = got.iter().find(|p| p.user_id == user);
        assert_eq!(mine.is_some(), expected, "{user:?} candidate");
        if let Some(mine) = mine {
            let api = api.expect("a candidate has an API principal");
            assert!(
                same(mine, &api),
                "{user:?}:\n notifier {mine:?}\n api {api:?}"
            );
        }
    }
    // Studio-wide: every active studio person, same principals.
    let studio = studio_principals(&mut conn, w.s.id, now()).await.unwrap();
    let ids: Vec<UserId> = studio.iter().map(|p| p.user_id).collect();
    for u in [
        w.admin,
        w.lead,
        w.artist_on,
        w.artist_off,
        w.freelancer_before,
    ] {
        assert!(ids.contains(&u), "{u:?}");
    }
    for u in [w.freelancer_after, w.deactivated, w.client_lead] {
        assert!(!ids.contains(&u), "{u:?}");
    }
    for p in &studio {
        let api = with_user(&w.db.app, p.user_id, async |c| {
            load_principal(c, p.user_id, &clock).await
        })
        .await
        .unwrap()
        .unwrap();
        assert!(same(p, &api), "{:?}", p.user_id);
    }
    // A later clock ends the freelancer's access for both.
    let later = Utc.with_ymd_and_hms(2027, 1, 2, 0, 0, 0).unwrap();
    let got = principals_for_project(&mut conn, w.project, later)
        .await
        .unwrap();
    assert!(!got.iter().any(|p| p.user_id == w.freelancer_before));
}

async fn run(
    w: &World,
    project: Option<ProjectId>,
    who: &[Who],
    exclude: &[UserId],
) -> Vec<UserId> {
    let notifier = w.db.notifier_pool().await.unwrap();
    let mut conn = notifier.acquire().await.unwrap();
    resolve(&mut conn, w.s.id, project, who, exclude, now())
        .await
        .unwrap()
}

fn sorted(mut v: Vec<UserId>) -> Vec<UserId> {
    v.sort();
    v
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resolve_rules_table(pool: PgPool) {
    let w = world(pool).await;
    let p = Some(w.project);
    assert_eq!(
        run(&w, p, &[Who::ClientHolders(Cap::PlanConfirm)], &[]).await,
        vec![w.client_lead]
    );
    assert_eq!(
        run(&w, p, &[Who::ClientAll], &[]).await,
        sorted(vec![w.client_lead, w.client_reviewer])
    );
    // Send mode any_member: everyone who may comment may send.
    assert_eq!(
        run(&w, p, &[Who::ClientSenders], &[]).await,
        sorted(vec![w.client_lead, w.client_reviewer])
    );
    sqlx::query("update app.projects set feedback_send_mode = 'client_lead_only' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        run(&w, p, &[Who::ClientSenders], &[]).await,
        vec![w.client_lead]
    );
    assert_eq!(
        run(&w, p, &[Who::ClientExtraRequesters], &[]).await,
        vec![w.client_lead]
    );
    // Deciders: holders, else every active client member.
    assert_eq!(
        run(&w, p, &[Who::ClientDeciders("plan_confirmed")], &[]).await,
        vec![w.client_lead]
    );
    sqlx::query("delete from app.role_capabilities where cap_key = 'plan.confirm'")
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        run(&w, p, &[Who::ClientDeciders("plan_confirmed")], &[]).await,
        sorted(vec![w.client_lead, w.client_reviewer])
    );
    // Studio holders reaching the project (Leads and Admins reach all; the assigned artist too).
    assert_eq!(
        run(&w, p, &[Who::StudioHolders(Cap::CommentAssign)], &[]).await,
        sorted(vec![w.admin, w.lead])
    );
    assert_eq!(
        run(&w, p, &[Who::StudioHolders(Cap::ProjectView)], &[]).await,
        sorted(vec![w.admin, w.lead, w.artist_on, w.freelancer_before])
    );
    // Milestone people: assignees of the milestone and its tasks, still on the project.
    sqlx::query("insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) values ($1, $2, $3, $4)")
        .bind(w.milestone.as_uuid())
        .bind(w.artist_on.as_uuid())
        .bind(w.s.id.as_uuid())
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    w.s.task(
        w.milestone,
        0,
        "Rig",
        d(12, 2),
        d(12, 3),
        Some(w.freelancer_after),
    )
    .await
    .unwrap();
    w.s.task(
        w.milestone,
        1,
        "Lights",
        d(12, 2),
        d(12, 3),
        Some(w.freelancer_before),
    )
    .await
    .unwrap();
    assert_eq!(
        run(&w, p, &[Who::MilestonePeople(w.milestone)], &[]).await,
        sorted(vec![w.artist_on, w.freelancer_before])
    );
    // One person: only when active and on the project.
    assert_eq!(
        run(&w, p, &[Who::User(w.artist_on)], &[]).await,
        vec![w.artist_on]
    );
    assert!(run(&w, p, &[Who::User(w.artist_off)], &[]).await.is_empty());
    assert!(
        run(&w, p, &[Who::User(w.deactivated)], &[])
            .await
            .is_empty()
    );
    assert_eq!(
        run(&w, None, &[Who::User(w.artist_off)], &[]).await,
        vec![w.artist_off]
    );
    // Studio-global capabilities: the digest to Admin and Lead, alerts to Admin only.
    assert_eq!(
        run(&w, None, &[Who::StudioGlobal(Cap::NotifyDigest)], &[]).await,
        sorted(vec![w.admin, w.lead])
    );
    assert_eq!(
        run(&w, None, &[Who::StudioGlobal(Cap::AlertsReceive)], &[]).await,
        vec![w.admin]
    );
    // A project-scoped capability is never studio-global.
    assert!(
        run(&w, None, &[Who::StudioGlobal(Cap::ProjectView)], &[])
            .await
            .is_empty()
    );
    // The actor is excluded; rules union.
    assert_eq!(
        run(
            &w,
            p,
            &[
                Who::StudioHolders(Cap::CommentAssign),
                Who::MilestonePeople(w.milestone)
            ],
            &[w.lead]
        )
        .await,
        sorted(vec![w.admin, w.artist_on, w.freelancer_before])
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_client_login_no_client_recipients(pool: PgPool) {
    let w = world(pool).await;
    let company = w.s.client_company("Solo").await.unwrap();
    let lonely = w.s.project(company, "SOL", "No login").await.unwrap();
    let p = Some(lonely);
    for rule in [
        Who::ClientAll,
        Who::ClientSenders,
        Who::ClientDeciders("plan_confirmed"),
        Who::ClientHolders(Cap::FinalDownload),
    ] {
        assert!(run(&w, p, &[rule], &[]).await.is_empty(), "{rule:?}");
    }
    assert_eq!(
        run(&w, p, &[Who::StudioHolders(Cap::PlanSend)], &[]).await,
        sorted(vec![w.admin, w.lead])
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn contacts_carry_reachability_and_mutes(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.users set phone = '+919876543210' where id = $1")
        .bind(w.client_lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.notify_profiles (user_id, studio_id, time_zone, time_zone_source, whatsapp_informed_at, \
           whatsapp_unreachable_at, whatsapp_unreachable_phone, email_suppressed_at, email_suppressed_reason, email_suppressed_address) \
         values ($1, $2, 'America/Los_Angeles', 'browser', $3, $3, '+919876543210', $3, 'bounce', 'RIYA@kestrel.com')",
    )
    .bind(w.client_lead.as_uuid())
    .bind(w.s.id.as_uuid())
    .bind(now() - Duration::days(1))
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.notify_prefs (user_id, studio_id, category, channel, enabled) values ($1, $2, 'reviews', 'email', false)",
    )
    .bind(w.client_lead.as_uuid())
    .bind(w.s.id.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let notifier = w.db.notifier_pool().await.unwrap();
    let mut conn = notifier.acquire().await.unwrap();
    let got = contacts(&mut conn, &[w.client_lead, w.lead], now())
        .await
        .unwrap();
    assert_eq!(got.len(), 2);
    let riya = got.iter().find(|c| c.user == w.client_lead).unwrap();
    assert_eq!(riya.first_name(), "Riya");
    assert_eq!(riya.tz.as_deref(), Some("America/Los_Angeles"));
    assert!(riya.whatsapp_informed && riya.whatsapp_unreachable && riya.email_suppressed);
    assert!(!riya.pref(Category::Reviews, Channel::Email));
    assert!(riya.pref(Category::Reviews, Channel::WhatsApp));
    let lena = got.iter().find(|c| c.user == w.lead).unwrap();
    assert!(!lena.whatsapp_informed && !lena.email_suppressed && lena.phone.is_none());
    // 30 days later the number is reachable again; a new address is not suppressed.
    let later = contacts(&mut conn, &[w.client_lead], now() + Duration::days(31))
        .await
        .unwrap();
    assert!(!later[0].whatsapp_unreachable);
    sqlx::query("update app.users set email = 'riya.new@kestrel.com' where id = $1")
        .bind(w.client_lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let moved = contacts(&mut conn, &[w.client_lead], now()).await.unwrap();
    assert!(!moved[0].email_suppressed);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn alerts_dedupe_within_six_hours(pool: PgPool) {
    let w = world(pool).await;
    let a = AdminAlert {
        kind: AlertKind::BackupFailed,
        dedupe_key: "backup:nightly".into(),
        title: "Backups failing".into(),
        detail: "The nightly backup has failed twice in a row.".into(),
    };
    // From the API's role, inside a business transaction.
    let mut tx = w.db.app.begin().await.unwrap();
    assert!(alerts::raise(&mut tx, &a, now()).await.unwrap());
    tx.commit().await.unwrap();
    // From the worker's and the notifier's roles.
    let worker = w.db.worker_pool().await.unwrap();
    let mut c = worker.acquire().await.unwrap();
    assert!(
        !alerts::raise(&mut c, &a, now() + Duration::hours(5))
            .await
            .unwrap()
    );
    let notifier = w.db.notifier_pool().await.unwrap();
    let mut c = notifier.acquire().await.unwrap();
    assert!(
        alerts::raise(
            &mut c,
            &a,
            now() + Duration::hours(6) + Duration::seconds(1)
        )
        .await
        .unwrap()
    );
    let other = AdminAlert {
        dedupe_key: "disk:/var".into(),
        kind: AlertKind::DiskFull,
        ..a.clone()
    };
    assert!(
        alerts::raise_in(&mut c, Some(w.s.id), &other, now())
            .await
            .unwrap()
    );
    // Every kind is known to the database.
    for kind in AlertKind::ALL {
        assert_eq!(AlertKind::parse(kind.as_str()), Some(kind));
        let ok = alerts::raise(
            &mut c,
            &AdminAlert {
                kind,
                dedupe_key: format!("k:{}", kind.as_str()),
                ..a.clone()
            },
            now(),
        )
        .await
        .unwrap();
        assert!(ok, "{kind:?}");
    }
    let rows: Vec<(String, serde_json::Value)> = sqlx::query_as(
        "select action, data from app.notify_outbox where source = 'alert' order by created_at",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(rows.len(), 3 + AlertKind::ALL.len());
    assert_eq!(rows[0].0, "backup_failed");
    assert_eq!(rows[0].1["title"], "Backups failing");
    // Rolled back with its transaction.
    let mut tx = w.db.app.begin().await.unwrap();
    let rb = AdminAlert {
        dedupe_key: "rolled-back".into(),
        ..a.clone()
    };
    assert!(alerts::raise(&mut tx, &rb, now()).await.unwrap());
    tx.rollback().await.unwrap();
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.notify_outbox where data->>'dedupe_key' = 'rolled-back'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(n, 0);
    let _: StudioId = w.s.id;
}
