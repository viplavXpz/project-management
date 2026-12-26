//! Forced row-level security, least-privilege grants and the SECURITY DEFINER auth surface.
//!
//! Every query "as the app" runs over a real `xp_app` login (`TestDb::app`), never `SET ROLE`.

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::testing::{
    MemberStatus, NewComment, NewFile, NewInvitation, NewUser, NewVersion, StudioFixture, TestDb,
    UserStatus,
};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{ClientCompanyId, ProjectId, RoleId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use sqlx::{PgConnection, PgPool, Row};
use uuid::Uuid;

/// Every table the foundation migration creates.
const ALL_TABLES: &[&str] = &[
    "approval_requests",
    "approvals",
    "audit_events",
    "client_delay_flags",
    "client_users",
    "comment_addresses",
    "comment_assignments",
    "comment_disputes",
    "comment_done",
    "comment_snapshots",
    "comments",
    "conflict_flags",
    "date_change_requests",
    // Delays (0127): the studio's decisions about a delay.
    "date_shifts",
    "files",
    "gc_queue",
    "holidays",
    "invitations",
    "invite_throttle_log",
    "jobs",
    "live_events",
    "live_state",
    "message_deliveries",
    "milestone_assignees",
    "milestone_templates",
    "milestones",
    "notifications",
    "notify_channel_state",
    "notify_outbox",
    "notify_prefs",
    "notify_profiles",
    "notify_provider_events",
    "notify_sends",
    "on_behalf_records",
    "otp_challenges",
    "otp_send_log",
    "pending_shares",
    "plan_questions",
    "plan_snapshots",
    "project_history",
    "project_members",
    // Pausing a project (0126).
    "project_pauses",
    "projects",
    // The team runs itself (0049): QC by a colleague.
    "qc_requests",
    "renditions",
    "role_capabilities",
    "roles",
    "ready_notices",
    "round_additions",
    "rounds",
    "sessions",
    "slots",
    "studio_memberships",
    "studio_notes",
    "studios",
    "tasks",
    "template_milestones",
    "upload_sessions",
    "users",
    "version_items",
    "versions",
    "whatsapp_consent",
    "working_calendar",
    // Plan 8:
    "media_batch",
    "privacy_requests",
    // Plan 8 H3:
    "decision_exports",
    // Plan 8 H8:
    "ops_backup_runs",
    // Plan 8 H7: the watchdog's checks and disk samples.
    "ops_checks",
    "ops_samples",
    // Plan 8 fix round (gate S-1/P-2): the per-person sign-in alert rows.
    "ops_sign_in_alerts",
    // Plan 7 x 8 (C7-3): hashes of opted-out numbers of erased people.
    "notify_whatsapp_tombstones",
    // AI helper (0080): the studio's helper switch and limits.
    "assistant_settings",
    // AI helper (0081): each person's messages and tokens per day.
    "assistant_usage",
    // AI helper (0082): each person's change cards.
    "assistant_cards",
    // AI helper, Phase 3 (0121): each person's project drafts.
    "assistant_drafts",
    // One company record (0097): the company and its sales part.
    "companies",
    "company_sales",
];

/// Tables xp_app must not touch directly (ruling R3): only via SECURITY DEFINER functions,
/// or (gc_queue) only the media worker.
const NO_DIRECT_ACCESS: &[&str] = &[
    "gc_queue",
    "invite_throttle_log",
    // Plan 7: read and written only through definer functions and the notifier.
    "live_events",
    "live_state",
    "notify_outbox",
    "notify_provider_events",
    "notify_whatsapp_tombstones",
    "otp_challenges",
    "ops_backup_runs",
    "ops_checks",
    "ops_samples",
    "ops_sign_in_alerts",
    "otp_send_log",
    "sessions",
];

const ARTIST_CAPS: &[Cap] = &[Cap::ProjectView, Cap::VersionViewShared, Cap::CommentCreate];
const CLIENT_LEAD_CAPS: &[Cap] = &[
    Cap::ProjectView,
    Cap::VersionViewShared,
    Cap::CommentCreate,
    Cap::ClientInvite,
];

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap()
}

fn sqlstate(err: &sqlx::Error) -> Option<String> {
    err.as_database_error()
        .and_then(|d| d.code())
        .map(|c| c.into_owned())
}

fn assert_permission_denied<T: std::fmt::Debug>(res: Result<T, sqlx::Error>, what: &str) {
    match res {
        Ok(v) => panic!("{what}: expected permission denied, got Ok({v:?})"),
        Err(e) => assert_eq!(
            sqlstate(&e).as_deref(),
            Some("42501"),
            "{what}: expected SQLSTATE 42501, got {e}"
        ),
    }
}

/// One studio: an Admin (scope all), an Artist assigned to P1, a client lead member of P1,
/// and two projects P1, P2 of the same client company.
struct World {
    db: TestDb,
    s: StudioFixture,
    admin_role: RoleId,
    client_lead_role: RoleId,
    company: ClientCompanyId,
    admin: UserId,
    artist: UserId,
    riya: UserId,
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
            ARTIST_CAPS,
        )
        .await
        .unwrap();
    let client_lead_role = s
        .role(Side::Client, "Client lead", None, CLIENT_LEAD_CAPS)
        .await
        .unwrap();
    let admin = s
        .staff("Asha Admin", "asha@xperie.nz", admin_role)
        .await
        .unwrap();
    let artist = s
        .staff("Arjun Artist", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let p1 = s.project(company, "KES-001", "Launch film").await.unwrap();
    let p2 = s
        .project(company, "KES-002", "Secret sequel")
        .await
        .unwrap();
    s.assign(p1, artist).await.unwrap();
    s.member(p1, riya, Some(client_lead_role), MemberStatus::Active)
        .await
        .unwrap();
    World {
        db,
        s,
        admin_role,
        client_lead_role,
        company,
        admin,
        artist,
        riya,
        p1,
        p2,
    }
}

async fn visible_projects(conn: &mut PgConnection) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar("select id from app.projects order by code")
        .fetch_all(conn)
        .await
}

async fn visible_member_projects(conn: &mut PgConnection) -> Result<Vec<Uuid>, sqlx::Error> {
    sqlx::query_scalar("select distinct project_id from app.project_members order by 1")
        .fetch_all(conn)
        .await
}

/// Put at least one row in every table, the auth tables through their definer functions as xp_app.
/// One row in every planning table, on project P1 (and studio-wide for templates, holidays).
async fn seed_planning(w: &World) {
    use domain::planning::MilestoneKind;
    let d = |day| NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
    let review =
        w.s.milestone(w.p1, 1, "Layout review", MilestoneKind::Review, d(1), d(5))
            .await
            .unwrap();
    w.s.milestone(w.p1, 2, "Delivery", MilestoneKind::Delivery, d(6), d(15))
        .await
        .unwrap();
    w.s.task(review, 1, "Block out scene", d(1), d(3), Some(w.artist))
        .await
        .unwrap();
    let studio = w.s.id.as_uuid();
    let statements: [(&str, Vec<Uuid>); 9] = [
        (
            "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
             values ($1, $2, $3, $4)",
            vec![review.as_uuid(), w.artist.as_uuid(), studio, w.p1.as_uuid()],
        ),
        (
            "insert into app.plan_snapshots (studio_id, project_id, version, status, content, sent_by, sent_at) \
             values ($1, $2, 1, 'sent', '{}'::jsonb, $3, now())",
            vec![studio, w.p1.as_uuid(), w.admin.as_uuid()],
        ),
        (
            "insert into app.plan_questions (studio_id, project_id, snapshot_id, body, asked_by, asked_at) \
             select $1, $2, s.id, 'Can Friday move?', $3, now() from app.plan_snapshots s where s.project_id = $2",
            vec![studio, w.p1.as_uuid(), w.admin.as_uuid()],
        ),
        (
            "insert into app.date_change_requests \
             (studio_id, project_id, milestone_id, from_date, to_date, reason, requested_by, requested_at) \
             values ($1, $2, $4, '2026-12-05', '2026-12-08', 'Assets arrived late', $3, now())",
            vec![studio, w.p1.as_uuid(), w.admin.as_uuid(), review.as_uuid()],
        ),
        (
            "insert into app.client_delay_flags \
             (studio_id, project_id, expected_on, arrived_on, note, source, flagged_by, created_at) \
             values ($1, $2, '2026-12-02', '2026-12-04', 'Feedback two days late', 'manual', $3, now())",
            vec![studio, w.p1.as_uuid(), w.admin.as_uuid()],
        ),
        (
            "insert into app.studio_notes (studio_id, project_id, body, posted_by, posted_at) \
             values ($1, $2, 'Render queue is busy this week', $3, now())",
            vec![studio, w.p1.as_uuid(), w.admin.as_uuid()],
        ),
        (
            "insert into app.holidays (studio_id, on_date, name) values ($1, '2026-12-25', 'Christmas')",
            vec![studio],
        ),
        (
            "insert into app.project_pauses (studio_id, project_id, paused_on, paused_at, paused_by) \
             values ($1, $2, '2026-12-02', now(), $3)",
            vec![studio, w.p1.as_uuid(), w.admin.as_uuid()],
        ),
        (
            "insert into app.date_shifts (studio_id, project_id, cause, subject_kind, subject_id, \
                 due_on, days, outcome, decided_by, decided_at) \
             values ($1, $2, 'client_late', 'version', $2, '2026-12-02', 1, 'kept', $3, now())",
            vec![studio, w.p1.as_uuid(), w.admin.as_uuid()],
        ),
    ];
    for (sql, binds) in statements {
        let mut q = sqlx::query(sql);
        for b in binds {
            q = q.bind(b);
        }
        q.execute(&w.db.admin).await.unwrap();
    }
    let template: Uuid = sqlx::query_scalar(
        "insert into app.milestone_templates (studio_id, name) values ($1, '3D product video') returning id",
    )
    .bind(studio)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.template_milestones (template_id, studio_id, position, name, kind) \
         values ($1, $2, 1, 'Final delivery', 'delivery')",
    )
    .bind(template)
    .bind(studio)
    .execute(&w.db.admin)
    .await
    .unwrap();
    seed_media(w, review).await;
    // Plan 3B (migration 0021): an on-behalf record and a history row.
    let subject = Uuid::now_v7();
    let record =
        w.s.on_behalf(
            w.p1,
            "plan_confirmation",
            subject,
            "call",
            d(1),
            "Agreed on a call",
            w.admin,
        )
        .await
        .unwrap();
    w.s.history_row(
        w.p1,
        "plan_confirmed",
        "studio",
        Some(w.admin),
        Some(record),
        subject,
        d(1),
        serde_json::json!({ "version": 1 }),
    )
    .await
    .unwrap();
}

/// One row in every media table (migration 0017), on project P1, created by the Admin.
async fn seed_media(w: &World, milestone: domain::ids::MilestoneId) {
    use db::testing::{NewFile, NewVersion};
    let slot = w.s.slot(milestone, 1, "Hero 16:9", w.admin).await.unwrap();
    let file =
        w.s.file(NewFile::ready(w.p1, "review", "hero.mov", w.admin))
            .await
            .unwrap();
    w.s.version(NewVersion {
        items: &[(slot, file)],
        shared_as: Some(1),
        ..NewVersion::internal(milestone, 1, w.admin)
    })
    .await
    .unwrap();
    // 0050: a share that waits.
    let waiting = NewVersion::internal(milestone, 2, w.admin);
    let waiting = w.s.version(waiting).await.unwrap();
    sqlx::query(
        "insert into app.pending_shares (version_id, studio_id, project_id, milestone_id,          asked_by, asked_at, due_at) values ($1, $2, $3, $4, $5, $6, $6)",
    )
    .bind(waiting)
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(milestone.as_uuid())
    .bind(w.admin.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    w.s.rendition(file, "video_720").await.unwrap();
    let uploading =
        w.s.file(NewFile {
            status: "uploading",
            ..NewFile::ready(w.p1, "review", "hero_v2.mov", w.admin)
        })
        .await
        .unwrap();
    sqlx::query(
        "insert into app.upload_sessions (studio_id, project_id, file_id, s3_upload_id, part_bytes, \
         parts, created_by, expires_at) values ($1, $2, $3, 'u-1', 16777216, 1, $4, $5)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(uploading)
    .bind(w.admin.as_uuid())
    .bind(t0() + Duration::days(7))
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.gc_queue (object_key, studio_id, reason, not_before) \
         values ('s/x/orphan', $1, 'lease_lost', $2)",
    )
    .bind(w.s.id.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
}

async fn populate_everything(w: &World) {
    // One company record (0097): a sales part.
    sqlx::query(
        "insert into app.company_sales (company_id, studio_id, notes) values ($1, $2, 'n')",
    )
    .bind(w.company.as_uuid())
    .bind(w.s.id.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let dev =
        w.s.user(NewUser {
            side: Side::Client,
            display_name: "Dev",
            email: Some("dev@kestrel.com"),
            phone: None,
            google_sub: None,
            status: UserStatus::Invited,
        })
        .await
        .unwrap();
    w.s.link_client(dev, w.company).await.unwrap();
    w.s.member(w.p1, dev, Some(w.client_lead_role), MemberStatus::Invited)
        .await
        .unwrap();
    let dev_invitation =
        w.s.invitation(NewInvitation {
            side: Side::Client,
            identifier: "dev@kestrel.com",
            user_id: dev,
            role_id: w.client_lead_role,
            project_id: Some(w.p1),
            invited_by: w.riya,
            expires_at: t0() + Duration::days(7),
        })
        .await
        .unwrap();
    sqlx::query("select app.delivery_start($1, 'invitation', 'email', $2)")
        .bind(w.s.id.as_uuid())
        .bind(dev_invitation.as_uuid())
        .execute(&w.db.app)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at) \
         values ($1, $2, 'invitation.created', 'user', $3, '{}'::jsonb, $4)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.riya.as_uuid())
    .bind(dev.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    seed_planning(w).await;
    // Job queue (migration 0016).
    sqlx::query(
        "insert into app.jobs (studio_id, kind, idempotency_key, run_after, max_attempts) \
         values ($1, 'process_image', 'process:seed:1', $2, 4)",
    )
    .bind(w.s.id.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query("select app.auth_create_session($1, $2, $3, $4, $5, 'test-agent', null)")
        .bind(w.s.id.as_uuid())
        .bind(w.admin.as_uuid())
        .bind(vec![7u8; 32])
        .bind(t0())
        .bind(t0() + Duration::days(30))
        .execute(&w.db.app)
        .await
        .unwrap();
    sqlx::query(
        "select app.auth_create_otp_challenge($1, 'riya@kestrel.com', 'email', $2, $3, $4)",
    )
    .bind(w.s.id.as_uuid())
    .bind(vec![1u8; 32])
    .bind(vec![2u8; 32])
    .bind(t0() + Duration::minutes(10))
    .execute(&w.db.app)
    .await
    .unwrap();
    let reserved: bool = sqlx::query_scalar(
        "select allowed from app.auth_otp_reserve_send($1, 'riya@kestrel.com', $2::inet, $3, decode('01', 'hex'), null, null, null, $4, 3, $4, 3, $5, 10)",
    )
    .bind(w.s.id.as_uuid())
    .bind("203.0.113.9")
    .bind(t0())
    .bind(Duration::minutes(15))
    .bind(Duration::hours(1))
    .fetch_one(&w.db.app)
    .await
    .unwrap();
    assert!(reserved);
    with_user(&w.db.app, w.riya, async |c| {
        let ok: bool = sqlx::query_scalar("select app.invite_reserve_request($1, 30, $2)")
            .bind(t0())
            .bind(Duration::hours(1))
            .fetch_one(&mut *c)
            .await?;
        assert!(ok);
        sqlx::query_scalar::<_, bool>(
            "select app.invite_reserve_delivery('dev@kestrel.com', $1, 3, $2)",
        )
        .bind(t0())
        .bind(Duration::hours(24))
        .fetch_one(c)
        .await
    })
    .await
    .unwrap();

    // Plan 4 (migration 0022): one row in every review table.
    let review =
        w.s.milestone(
            w.p1,
            90,
            "Review seed",
            MilestoneKind::Review,
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 5).unwrap(),
        )
        .await
        .unwrap();
    let slot = w.s.slot(review, 0, "Seed slot", w.admin).await.unwrap();
    let file =
        w.s.file(NewFile::ready(w.p1, "review", "seed.mp4", w.admin))
            .await
            .unwrap();
    let version =
        w.s.version(NewVersion {
            shared_as: Some(1),
            items: &[(slot, file)],
            ..NewVersion::internal(review, 1, w.admin)
        })
        .await
        .unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(version)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let round = w.s.round(version, 1, w.riya, true, None).await.unwrap();
    let sent =
        w.s.comment(NewComment::sent(item, w.riya, round, 1))
            .await
            .unwrap();
    let other =
        w.s.comment(NewComment::sent(item, w.riya, round, 2))
            .await
            .unwrap();
    w.s.approval(item, w.riya, Some(round), None).await.unwrap();
    w.s.extra_request(round, w.riya).await.unwrap();
    let (a, b) = if sent < other {
        (sent, other)
    } else {
        (other, sent)
    };
    for sql in [
        "insert into app.comment_assignments (comment_id, studio_id, project_id, assignee_id, \
         assigned_by, assigned_at) select id, studio_id, project_id, $2, $2, now() \
         from app.comments where id = $1",
        "insert into app.comment_addresses (comment_id, version_id, studio_id, project_id, \
         marked_by, marked_at) select id, version_id, studio_id, project_id, $2, now() \
         from app.comments where id = $1",
        "insert into app.comment_snapshots (comment_id, studio_id, project_id, object_key, \
         content_type, width, height, created_at) select id, studio_id, project_id, \
         'seed/' || id, 'image/jpeg', 480, 270, now() from app.comments where id = $1",
        "insert into app.comment_done (comment_id, studio_id, project_id, done_by, done_at)          select id, studio_id, project_id, $2, now() from app.comments where id = $1",
        "insert into app.comment_disputes (comment_id, user_id, studio_id, project_id, created_at) \
         select id, $2, studio_id, project_id, now() from app.comments where id = $1",
        "insert into app.round_additions (id, studio_id, project_id, round_id, added_by, added_at,          comment_count) select uuidv7(), studio_id, project_id, round_id, author_id, now(), 1          from app.comments where id = $1 and $2::uuid is not null",
        "insert into app.qc_requests (studio_id, project_id, version_id, asked_by, checker_id, asked_at)          select c.studio_id, c.project_id, c.version_id, $2, u.id, now() from app.comments c          join app.users u on u.display_name = 'Arjun Artist' and u.studio_id = c.studio_id where c.id = $1",
        "insert into app.ready_notices (version_id, user_id, studio_id, project_id, told_at, done_at)          select version_id, author_id, studio_id, project_id, now(), now() from app.comments          where id = $1 and $2::uuid is not null",
    ] {
        sqlx::query(sql)
            .bind(sent)
            .bind(w.admin.as_uuid())
            .execute(&w.db.admin)
            .await
            .unwrap();
    }
    sqlx::query(
        "insert into app.conflict_flags (studio_id, project_id, milestone_id, comment_a, \
         comment_b, side, flagged_by, created_at) select studio_id, project_id, milestone_id, \
         $1, $2, 'client', $3, now() from app.comments where id = $1",
    )
    .bind(a)
    .bind(b)
    .bind(w.riya.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();

    // Plan 7: one row in each notification table (the outbox and live hints also fill from
    // the triggers).
    for sql in [
        "insert into app.notify_outbox (studio_id, source, action, at, dedupe_key)          values ($1, 'scan', 'digest', now(), 'seed:' || $2::text)",
        "insert into app.notifications (studio_id, user_id, event, category, title, created_at)          values ($1, $2, 'review_ready', 'reviews', 'Seed', now())",
        "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, send_after)          values ($1, 'review_ready', $2, 'email', 'seed:' || $2::text, 'sent', now())",
        "insert into app.notify_profiles (user_id, studio_id, time_zone, time_zone_source)          values ($2, $1, 'Asia/Kolkata', 'manual')",
        "insert into app.notify_prefs (user_id, studio_id, category, channel, enabled)          values ($2, $1, 'reviews', 'email', false)",
        "insert into app.whatsapp_consent (studio_id, user_id, event, source, at)          values ($1, $2, 'informed', 'portal', now())",
        "insert into app.notify_channel_state (studio_id, channel) values ($1, 'email')",
        "insert into app.notify_whatsapp_tombstones (studio_id, phone_sha256, at)          select $1, encode(sha256(convert_to($2::text, 'UTF8')), 'hex'), now()",
        "insert into app.notify_provider_events (studio_id, provider, kind, at)          values ($1, 'ses', 'delivery', now())",
    ] {
        sqlx::query(sql)
            .bind(w.s.id.as_uuid())
            .bind(w.riya.as_uuid())
            .execute(&w.db.admin)
            .await
            .unwrap();
    }
    // Plan 8 H7: a check result and a disk sample.
    sqlx::query("select app.ops_check_report('site', true, 'seed', now())")
        .execute(&w.db.admin)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.ops_samples (name, free_bytes, total_bytes) values ('docker', 1, 2)",
    )
    .execute(&w.db.admin)
    .await
    .unwrap();
    // Plan 8 H8: a backup outcome.
    sqlx::query(
        "insert into app.ops_backup_runs (kind, ok, bytes, detail) values ('dump', true, 1, 'seed')",
    )
    .execute(&w.db.admin)
    .await
    .unwrap();
    // Plan 8 fix round (gate S-1/P-2): a sign-in alert row.
    sqlx::query(
        "insert into app.ops_sign_in_alerts (studio_id, user_id, day, failures, at) \
         values ($1, $2, current_date, 20, now())",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.riya.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    // Plan 8 H5: a privacy ledger row and a media batch.
    sqlx::query(
        "insert into app.privacy_requests (studio_id, kind, subject_user, at, by_user, reason)          values ($1, 'export', $2, now(), $3, 'Personal data export')",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.riya.as_uuid())
    .bind(w.admin.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query(
        "insert into app.media_batch (studio_id, project_id, file_ids, bytes, deleted_at, deleted_by)          values ($1, $2, array[gen_random_uuid()], 1, now(), $3)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(w.admin.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    // Plan 8 H3: a queued PDF export.
    sqlx::query(
        "insert into app.decision_exports (studio_id, project_id, requested_by, format, rows, fingerprint, created_at, expires_at)          values ($1, $2, $3, 'pdf', 1, repeat('a', 64), now(), now() + interval '1 day')",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(w.admin.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    // AI helper (0080): the studio's helper settings.
    sqlx::query(
        "insert into app.assistant_settings (studio_id, enabled, updated_by, updated_at) \
         values ($1, true, $2, now())",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.admin.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    // AI helper (0081): one person's day of helper use.
    sqlx::query(
        "insert into app.assistant_usage (studio_id, user_id, day, messages, tokens)          values ($1, $2, '2026-12-01', 1, 100)",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.admin.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap(); // AI helper (0082): one person's change card.
    sqlx::query(
        "insert into app.assistant_cards (id, studio_id, user_id, lines, created_at, expires_at)          values (uuidv7(), $1, $2, '[]', now(), now() + interval '30 minutes')",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.admin.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    // AI helper, Phase 3 (0121): one person's project draft.
    sqlx::query(
        "insert into app.assistant_drafts (id, studio_id, user_id, named, draft, created_at, expires_at) \
         values (uuidv7(), $1, $2, '{}', '{}', now(), now() + interval '1 day')",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.admin.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
}

async fn app_tables(admin: &PgPool) -> Vec<(String, bool, bool)> {
    sqlx::query(
        "select c.relname::text, c.relrowsecurity, c.relforcerowsecurity \
         from pg_class c join pg_namespace n on n.oid = c.relnamespace \
         where n.nspname = 'app' and c.relkind in ('r', 'p') order by 1",
    )
    .fetch_all(admin)
    .await
    .unwrap()
    .into_iter()
    .map(|r| (r.get(0), r.get(1), r.get(2)))
    .collect()
}

// ---------------------------------------------------------------- brief tests

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn forced_rls_hides_projects_without_context(pool: PgPool) {
    let w = world(pool).await;
    let stored: i64 = sqlx::query_scalar("select count(*) from app.projects")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(stored, 2);
    let seen: i64 = sqlx::query_scalar("select count(*) from app.projects")
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert_eq!(seen, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_sees_only_member_projects(pool: PgPool) {
    let w = world(pool).await;
    let (projects, members) = with_user(&w.db.app, w.artist, async |c| {
        Ok::<_, sqlx::Error>((
            visible_projects(c).await?,
            visible_member_projects(c).await?,
        ))
    })
    .await
    .unwrap();
    assert_eq!(projects, vec![w.p1.as_uuid()]);
    assert_eq!(members, vec![w.p1.as_uuid()]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_see_sibling_project_same_company(pool: PgPool) {
    let w = world(pool).await;
    let projects = with_user(&w.db.app, w.riya, async |c| visible_projects(c).await)
        .await
        .unwrap();
    assert_eq!(projects, vec![w.p1.as_uuid()]);
    let direct: Option<Uuid> = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query_scalar("select id from app.projects where id = $1")
            .bind(w.p2.as_uuid())
            .fetch_optional(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(direct, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn invited_or_removed_membership_grants_nothing(pool: PgPool) {
    let w = world(pool).await;
    for status in [MemberStatus::Invited, MemberStatus::Removed] {
        w.s.set_member_status(w.p1, w.riya, status).await.unwrap();
        let (projects, members) = with_user(&w.db.app, w.riya, async |c| {
            Ok::<_, sqlx::Error>((
                visible_projects(c).await?,
                visible_member_projects(c).await?,
            ))
        })
        .await
        .unwrap();
        assert!(projects.is_empty(), "{status:?} member sees projects");
        assert!(members.is_empty(), "{status:?} member sees memberships");
    }
    // A user who is not active (even with an active membership) sees nothing either.
    w.s.set_member_status(w.p1, w.riya, MemberStatus::Active)
        .await
        .unwrap();
    w.s.set_user_status(w.riya, UserStatus::Invited)
        .await
        .unwrap();
    let projects = with_user(&w.db.app, w.riya, async |c| visible_projects(c).await)
        .await
        .unwrap();
    assert!(projects.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn admin_scope_all_sees_all(pool: PgPool) {
    let w = world(pool).await;
    let projects = with_user(&w.db.app, w.admin, async |c| visible_projects(c).await)
        .await
        .unwrap();
    assert_eq!(projects, vec![w.p1.as_uuid(), w.p2.as_uuid()]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn app_role_cannot_update_audit(pool: PgPool) {
    let w = world(pool).await;
    // INSERT and SELECT are allowed (in the user's own studio)...
    let n: i64 = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query(
            "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at) \
             values ($1, $2, 'role.updated', 'role', $3, '{\"before\":[]}'::jsonb, $4)",
        )
        .bind(w.s.id.as_uuid())
        .bind(w.admin.as_uuid())
        .bind(w.admin_role.as_uuid())
        .bind(t0())
        .execute(&mut *c)
        .await?;
        sqlx::query_scalar("select count(*) from app.audit_events")
            .fetch_one(&mut *c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(n, 1);
    // ...UPDATE, DELETE and TRUNCATE are not.
    for stmt in [
        "update app.audit_events set action = 'tampered'",
        "delete from app.audit_events",
        "truncate app.audit_events",
    ] {
        let res = with_user(&w.db.app, w.admin, async |c| {
            sqlx::query(stmt)
                .execute(c)
                .await
                .map(|r| r.rows_affected())
        })
        .await;
        assert_permission_denied(res, stmt);
    }
    let still: i64 =
        sqlx::query_scalar("select count(*) from app.audit_events where action = 'role.updated'")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(still, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn app_role_is_not_owner(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let owner: String = sqlx::query_scalar(
        "select relowner::regrole::text from pg_class where relname = 'projects' \
         and relnamespace = 'app'::regnamespace",
    )
    .fetch_one(&db.app)
    .await
    .unwrap();
    assert_ne!(owner, "xp_app");
    assert_eq!(owner, "xp_migrator");
    let owners: Vec<String> = sqlx::query_scalar(
        "select distinct relowner::regrole::text from pg_class \
         where relnamespace = 'app'::regnamespace and relkind in ('r', 'p', 'S', 'v', 'm')",
    )
    .fetch_all(&db.app)
    .await
    .unwrap();
    assert_eq!(owners, vec!["xp_migrator".to_string()]);
    let (superuser, bypass): (bool, bool) =
        sqlx::query_as("select rolsuper, rolbypassrls from pg_roles where rolname = current_user")
            .fetch_one(&db.app)
            .await
            .unwrap();
    assert!(!superuser && !bypass);
}

// ---------------------------------------------------------------- additional hardening tests

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_user_context_is_zero_rows_on_every_table(pool: PgPool) {
    let w = world(pool).await;
    populate_everything(&w).await;
    {
        let mut c = w.db.admin.acquire().await.unwrap();
        db::sales::testing::populate_all(&mut c, w.s.id, w.admin)
            .await
            .unwrap();
    }
    let ghost = UserId(Uuid::now_v7());
    let gone =
        w.s.staff("Gone", "gone@xperie.nz", w.admin_role)
            .await
            .unwrap();
    w.s.set_user_status(gone, UserStatus::Deactivated)
        .await
        .unwrap();

    let tables = app_tables(&w.db.admin).await;
    // Sales CRM tables (`sales_*`, migrations 0051 on) are owned by the sales plans and listed
    // there; every one of them still passes the RLS and zero-rows checks below.
    let mut names: Vec<&str> = tables
        .iter()
        .map(|(n, _, _)| n.as_str())
        .filter(|n| !n.starts_with("sales_"))
        .collect();
    names.sort_unstable();
    let mut expected: Vec<&str> = ALL_TABLES.to_vec();
    expected.sort_unstable();
    assert_eq!(
        names, expected,
        "table set changed: update this test and its seed"
    );

    for (table, rls, force) in &tables {
        assert!(*rls && *force, "{table}: RLS must be ENABLEd and FORCEd");
        let sql = format!("select count(*) from app.\"{table}\"");
        let stored: i64 = sqlx::query_scalar(&sql)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
        assert!(
            stored > 0,
            "{table}: seed at least one row so zero is meaningful"
        );

        let can_select: bool =
            // Column-level grants count (app.comments hides the draft marks, Plan 4).
            sqlx::query_scalar("select has_any_column_privilege(current_user, $1, 'SELECT')")
                .bind(format!("app.{table}"))
                .fetch_one(&w.db.app)
                .await
                .unwrap();
        if !can_select {
            assert!(
                NO_DIRECT_ACCESS.contains(&table.as_str()),
                "{table}: xp_app unexpectedly lacks SELECT"
            );
            let res: Result<i64, _> = sqlx::query_scalar(&sql).fetch_one(&w.db.app).await;
            assert_permission_denied(res, table);
            continue;
        }
        // No context at all.
        let seen: i64 = sqlx::query_scalar(&sql).fetch_one(&w.db.app).await.unwrap();
        assert_eq!(seen, 0, "{table}: visible without app.user_id");
        // A context naming no real user, and a deactivated user.
        for who in [ghost, gone] {
            let seen: i64 = with_user(&w.db.app, who, async |c| {
                sqlx::query_scalar(&sql).fetch_one(c).await
            })
            .await
            .unwrap();
            assert_eq!(seen, 0, "{table}: visible to {who}");
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn with_user_context_does_not_leak_between_users_on_pooled_connection(pool: PgPool) {
    let w = world(pool).await;
    let one = w.db.app_pool(1).await.unwrap();
    let pid = async |c: &mut PgConnection| -> Result<i32, sqlx::Error> {
        sqlx::query_scalar("select pg_backend_pid()")
            .fetch_one(c)
            .await
    };

    let (pid_a, seen_a) = with_user(&one, w.admin, async |c| {
        Ok::<_, sqlx::Error>((pid(&mut *c).await?, visible_projects(c).await?))
    })
    .await
    .unwrap();
    assert_eq!(seen_a, vec![w.p1.as_uuid(), w.p2.as_uuid()]);

    let (pid_b, seen_b, ctx_b) = with_user(&one, w.riya, async |c| {
        let ctx: String = sqlx::query_scalar("select current_setting('app.user_id')")
            .fetch_one(&mut *c)
            .await?;
        Ok::<_, sqlx::Error>((pid(&mut *c).await?, visible_projects(c).await?, ctx))
    })
    .await
    .unwrap();
    assert_eq!(pid_a, pid_b, "test must reuse one pooled connection");
    assert_eq!(seen_b, vec![w.p1.as_uuid()]);
    assert_eq!(ctx_b, w.riya.to_string());

    // A failing with_user rolls back and leaves nothing behind either.
    let failed: Result<(), sqlx::Error> = with_user(&one, w.admin, async |c| {
        visible_projects(c).await?;
        Err(sqlx::Error::RowNotFound)
    })
    .await;
    assert!(matches!(failed, Err(sqlx::Error::RowNotFound)));

    // Plain use of the same connection after commit/rollback: no leftover context.
    let mut conn = one.acquire().await.unwrap();
    assert_eq!(pid(&mut conn).await.unwrap(), pid_a);
    let leftover: Option<String> =
        sqlx::query_scalar("select nullif(current_setting('app.user_id', true), '')")
            .fetch_one(&mut *conn)
            .await
            .unwrap();
    assert_eq!(leftover, None);
    let current: Option<Uuid> = sqlx::query_scalar("select app.current_user_id()")
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert_eq!(current, None);
    let seen: i64 = sqlx::query_scalar("select count(*) from app.projects")
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert_eq!(seen, 0);
    let users: i64 = sqlx::query_scalar("select count(*) from app.users")
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert_eq!(users, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn xp_app_has_no_direct_access_to_sessions_otp_tables(pool: PgPool) {
    let w = world(pool).await;
    populate_everything(&w).await;
    let statements = [
        "select count(*) from app.sessions",
        "insert into app.sessions (studio_id, user_id, token_hash, expires_at, last_seen_at) \
         select studio_id, id, '\\x00'::bytea, now(), now() from app.users limit 1",
        "update app.sessions set expires_at = now()",
        "delete from app.sessions",
        "select count(*) from app.otp_challenges",
        "insert into app.otp_challenges (studio_id, identifier, channel, code_hash, browser_binding, expires_at) \
         values (gen_random_uuid(), 'x', 'email', '\\x00', '\\x00', now())",
        "update app.otp_challenges set attempts = 0",
        "delete from app.otp_challenges",
        "select count(*) from app.otp_send_log",
        "insert into app.otp_send_log (studio_id, identifier, sent_at) values (gen_random_uuid(), 'x', now())",
        "delete from app.otp_send_log",
    ];
    for stmt in statements {
        // Even with a fully privileged Admin context.
        let res = with_user(&w.db.app, w.admin, async |c| {
            sqlx::query(stmt)
                .execute(c)
                .await
                .map(|r| r.rows_affected())
        })
        .await;
        assert_permission_denied(res, stmt);
    }
    for table in NO_DIRECT_ACCESS {
        let any: bool = sqlx::query_scalar(
            "select has_table_privilege('xp_app', $1, 'SELECT,INSERT,UPDATE,DELETE,TRUNCATE,REFERENCES,TRIGGER')",
        )
        .bind(format!("app.{table}"))
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
        assert!(!any, "{table}: xp_app holds a table privilege");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn definer_functions_pin_search_path(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let rows = sqlx::query(
        "select p.proname::text, p.prosecdef, p.provolatile::text, \
                pg_get_userbyid(p.proowner)::text, coalesce(p.proconfig, '{}')::text[], \
                coalesce((select bool_or(a.grantee = 0) from aclexplode(p.proacl) a), true), \
                has_function_privilege('xp_app', p.oid, 'EXECUTE') \
         from pg_proc p \
         where p.pronamespace = 'app'::regnamespace \
           and not exists (select 1 from pg_depend d where d.classid = 'pg_proc'::regclass \
                           and d.objid = p.oid and d.deptype = 'e') \
         order by 1",
    )
    .fetch_all(&db.admin)
    .await
    .unwrap();
    let expected_definers = [
        "admin_delete_invitee",
        "ask_plan_question",
        // AI helper (0081): the studio's monthly tokens and the once-a-month notice.
        "assistant_claim_warning",
        "assistant_studio_tokens",
        // Plan 8 H2: the audit project derivation (trigger and its map), the owner's alone.
        "audit_backfill_projects",
        "audit_commit_order",
        "audit_derive_project",
        "audit_project_of",
        "auth_accept_invitation",
        "auth_bind_google_sub",
        // Plan 8 fix round (gate P-2): an Admin clears a person's sign-in lock.
        "auth_clear_sign_in_lock",
        "auth_create_otp_challenge",
        "auth_create_session",
        "auth_delete_session",
        "auth_find_pending_invitation",
        "auth_find_session",
        "auth_find_user_by_google_sub",
        "auth_find_user_by_identifier",
        "auth_known_device_gen",
        // FX1 (SEC-2): the per-browser send limits. The older overloads are gone (XSEC-13).
        "auth_otp_reserve_send",
        "auth_purge",
        "auth_single_studio_id",
        "auth_touch_session",
        // FX1 (SEC-1): with the throttles. The older overloads are gone (XSEC-13).
        "auth_verify_otp",
        // The team runs itself (0048): a client's send gives the comments to their artists.
        "auto_assign_round",
        "can_create_projects",
        // 0050: sharing with the 5 minutes.
        "claim_share",
        "clear_comment_done",
        // Final review S1 (0047): how active client people are told, for studio users.
        "client_channels",
        "client_draft_marks",
        "client_has_drafts",
        "client_leads",
        "client_mate_user_ids",
        "client_review_started",
        // Round 3 of the 23 Dec audit (0145, 4.4): client time zones alone, the same for every
        // reader (D15).
        "client_time_zones",
        "client_unsent",
        "close_extra_on_approval",
        // 0048: busy days without project names, for whoever passes work on.
        "colleagues_busy",
        // One company record (0097): every write to a company holds its rule.
        "company_create",
        "company_delete_unused",
        "company_details",
        "company_duplicates",
        // 0105: a person edits the company's LinkedIn, switchboard and founded year.
        "company_facts_set",
        "company_import_create",
        // The lead page (0104): an import fills the company's Apollo facts where empty.
        "company_import_facts",
        "company_import_fill",
        "company_mark_client",
        "company_merge",
        "company_projects",
        "company_rename",
        "company_require",
        "company_sales_set",
        "company_visible_to_sales",
        "contact_eligible",
        "contact_eligible_raw",
        // UX 11.1 (0101): the person a client sees (contact, starter, Admin).
        "contact_person_raw",
        "contact_reaches_raw",
        "create_default_calendar",
        "current_side",
        "current_studio_id",
        // FX1 (DATA-2): the capability checks of the write policies.
        "current_user_has_project_cap",
        "current_user_has_studio_cap",
        // 0050: sharing with the 5 minutes.
        "current_user_is_freelancer",
        // Round 6 of the 23 Dec audit (0145, 6.1): whether the caller leads the project, so may
        // take a colleague off it (B16).
        "current_user_leads_project",
        // Round 5 of the 23 Dec audit (0142, 6.1): a freelancer, or a guest on the project, is
        // held to the freelancer's own jobs and no brief files.
        "current_user_limited_on",
        // 0142 (audit D14): who reads every company and every client person's contacts.
        "current_user_lists_companies",
        "current_user_sees_client_contacts",
        // UX 12.1 (0100): a freelancer's own jobs; for a file's writes (0109).
        "current_user_works_on_file",
        "current_user_works_on_milestone",
        "current_user_works_on_version",
        // 0128: whether a delay history row names a real subject.
        "delay_history_matches",
        "delivery_attempt",
        "delivery_start",
        "discard_client_drafts",
        // 0050: sharing with the 5 minutes.
        "due_shares",
        // 0049: what ends a QC request without an answer (the triggers' core, the daily scan).
        "end_qc",
        "end_stranded_qc",
        // 0048: a colleague from outside, for work passed on to them.
        "ensure_guest",
        // 0050: sharing with the 5 minutes.
        "fail_share",
        // 0050: sharing with the 5 minutes.
        "forget_share_reasons",
        "gc_rejected_original",
        "guard_comment_insert",
        "guard_delivery_milestone_status",
        "guard_plan_confirmed",
        "guard_round_addition",
        // 0125: the rounds mode is fixed once a round exists.
        "guard_round_mode",
        // 0050: sharing with the 5 minutes.
        "guard_share_pending",
        "guard_version_item",
        "guard_version_update",
        "history_matches_decision",
        "hold_project_company",
        "invite_find_user",
        "invite_insert_user",
        "invite_reserve_delivery",
        "invite_reserve_request",
        "job_enqueue",
        // 0085: an artist joins the project they have just created (only their own, only when
        // their role reaches only the projects they are on).
        "join_created_project",
        "joinable_round",
        // UX D4 (0100): milestones in date order (a trigger, and the sort).
        "keep_date_order",
        "live_capture",
        // 0044: who has a live invitation (no address), for the daily summary and the studio home.
        "live_client_invitations",
        "live_file_audience",
        "live_prune",
        "live_read",
        "live_session_gone",
        "live_version_audience",
        "lock_media_project",
        // 0050: sharing with the 5 minutes.
        "may_share_review",
        "may_write_project_member",
        "media_delete_project",
        "media_restore_project",
        "milestone_people",
        "milestones_in_date_order",
        "my_company_ids",
        "next_version_number",
        // UX redesign (0046): the trigger that remembers where dates were.
        "note_moved_dates",
        "notify_apply_provider_event",
        "notify_client_ready",
        "notify_context_is_studio",
        "notify_enqueue_test",
        "notify_forget_core",
        "notify_forget_person",
        "notify_from_audit",
        "notify_from_history",
        "notify_notice_target",
        "notify_person_data",
        "notify_project_contact",
        // UX 11.6 (0101): who signs a client email (xp_notifier only).
        "notify_project_signer",
        "notify_raise_alert",
        "notify_recent_alerts",
        "notify_set_suppressed",
        "notify_unsubscribe",
        "notify_whatsapp_event",
        "on_behalf_matches",
        // Plan 8 H4: the record limit's own count (xp_app), the burst query (owner; H7 grants xp_ops).
        "on_behalf_recorded_since",
        "on_behalf_subject_open",
        // 0089: a person holds a studio role or a sales role, never both (trigger).
        "one_role_guard",
        // Plan 8 H7: the watchdog's (xp_ops) and the System page's (xp_app) functions; H8:
        // backup outcomes (owner and superuser only); H4: the burst query.
        "ops_archiver",
        "ops_backup_status",
        "ops_check_report",
        "ops_check_since",
        "ops_dead_jobs",
        // Audit of 23 Dec (A14, 0143): the sales jobs' dead letter and the queues' ages.
        "ops_dead_sales_jobs",
        "ops_disk_latest",
        "ops_disk_report",
        "ops_queue_ages",
        "ops_record_backup",
        "ops_record_bursts",
        "ops_sign_in_alerts_since",
        "ops_stuck_alerts",
        "ops_system_archiver",
        "ops_system_backups",
        "ops_system_checks",
        "ops_system_disk",
        "otp_failures_today",
        // FX1 (SEC-1/SEC-2): internal to the sign-in definer functions.
        "otp_identifier_is_user",
        "otp_record_alert",
        "privacy_drop_exports",
        "privacy_erase_core",
        "privacy_erase_user",
        "privacy_log_export",
        "privacy_note_is_theirs",
        "privacy_reapply",
        "privacy_redact_core",
        "privacy_redact_note",
        "privacy_session_summary",
        "project_clock",
        "project_company_fixed",
        "project_company_fixed_raw",
        "project_contact",
        // UX 11.1 (0101): the person each project's client sees, with the id (API only).
        "project_contact_ids",
        // FX2 (FUZZ-1): whether a project is archived, whatever the caller's view.
        "project_is_archived",
        "projects_company_guard",
        "projects_contact_guard",
        "projects_default_contact",
        // 0049: the triggers of QC requests.
        "qc_checker_left",
        "qc_file_view_changed",
        "qc_items_changed",
        "qc_membership_gone",
        "qc_project_archived",
        "qc_version_gone",
        "recording_decision",
        // Round 4 of the 23 Dec audit (0145, 7.1): who goes and who stays as a guest when their
        // last assignment goes, decided inside the definer (a client cannot see the memberships).
        "release_or_keep_unassigned",
        // 0048: ends the access of guests with nothing left.
        "release_spent_guests",
        "release_unassigned",
        "review_complete",
        "review_complete_unscoped",
        "revoke_user_sessions",
        "role_is_builtin_admin",
        "round_touched",
        "set_pending_invitation_role",
        // 0050: sharing with the 5 minutes.
        "share_attempt_failed",
        // 0050: sharing with the 5 minutes.
        "share_forget_person",
        "soft_delete_comment",
        "soft_delete_file",
        "soft_delete_slot",
        "soft_delete_version",
        // 0086: when colleagues are busy on projects the caller cannot see (no project data).
        "studio_busy",
        "studio_working_days",
        // FX5 (MEDIA-7): a cancelled upload takes the slot its begin created away again.
        // UX redesign (0046): who still sends a file to a version, and the Lead's way to stop waiting.
        "unfinished_uploads",
        "upload_release_slot",
        "upload_set_created_slot",
        "version_stop_uploads",
        // 0142 (audit D14): the client people and companies of the projects the caller sees.
        "visible_project_client_ids",
        "visible_project_company_ids",
        "visible_project_ids",
        // Plan 8 H3: the render worker's checked entry points (xp_worker only).
        "worker_export_done",
        "worker_export_source",
        "worker_exports_sweep",
        "write_review_status",
    ];
    let mut definers = Vec::new();
    for r in &rows {
        let name: String = r.get(0);
        let secdef: bool = r.get(1);
        let volatility: String = r.get(2);
        let owner: String = r.get(3);
        let config: Vec<String> = r.get(4);
        let public_exec: bool = r.get(5);
        let app_exec: bool = r.get(6);
        assert_eq!(owner, "xp_migrator", "{name}: owner");
        assert!(!public_exec, "{name}: EXECUTE must be revoked from PUBLIC");
        // Plan 8 H5: the privacy cores and the restore replay are the owner's alone.
        let owner_only = [
            "privacy_erase_core",
            "privacy_reapply",
            "privacy_redact_core",
            "privacy_scrub",
            // FX8: the notification side of an erasure and its helpers (owner only).
            "notify_forget_core",
            "privacy_scrub_text",
            "privacy_scrub_text_json",
            "privacy_rx_literal",
            // Plan 8 H2: run by the audit_events trigger, never called by xp_app.
            "audit_derive_project",
            "audit_project_of",
            // Plan 8 fix round: the 0030 backfill (C-6) and the export drop of erasures (S-4).
            "audit_backfill_projects",
            "privacy_drop_exports",
            // Plan 8 H3: granted to xp_worker, not xp_app.
            "worker_export_done",
            "worker_export_source",
            "worker_exports_sweep",
            // Plan 8 H8: the backup scripts call these as the superuser; xp_app never may.
            "ops_backup_status",
            "ops_record_backup",
            // Plan 8 H6: the worker's purge and the ceiling count (used inside verification).
            "auth_purge",
            "otp_failures_today",
            // FX1: internal to the sign-in definer functions.
            "otp_identifier_is_user",
            "otp_record_alert",
            "otp_slowdown_seconds",
            // Plan 8 H4: the burst query is for the watchdog (xp_ops), never xp_app.
            "ops_record_bursts",
            // Plan 8 H7: the watchdog's functions (xp_ops; the worker also reports disks).
            "ops_archiver",
            "ops_check_report",
            "ops_check_since",
            "ops_dead_jobs",
            "ops_dead_sales_jobs",
            "ops_disk_latest",
            "ops_disk_report",
            "ops_queue_ages",
            "ops_sign_in_alerts_since",
            "ops_stuck_alerts",
            // Plan 6 S2: internal to the other definer functions; a client session may not ask.
            "contact_eligible_raw",
            "contact_reaches_raw",
            // UX S3 (0045): asked by `project_company_fixed` and the guard only.
            "project_company_fixed_raw",
            // Plan 7: pruning live hints is the notifier's maintenance, never the API's.
            "live_prune",
            // Plan 6 x 7: the notifier's read of the project contact (xp_notifier only).
            "notify_project_contact",
            // E2E FX3 (0033): asked by definer functions only.
            "review_complete_unscoped",
            "session_is_notifier",
            // UX redesign S1 (0043): asked by app.joinable_round.
            "round_touched",
            // XSEC-4 (0038): internal to the erasure.
            "privacy_clip",
            "privacy_html",
            "privacy_projects_of",
            // 0048: the hand-overs whose reason an erasure takes out.
            "privacy_hand_overs",
            "privacy_rules",
            "privacy_word_chars",
            // UX redesign (0046): a trigger.
            "note_moved_dates",
            // 0049: triggers of QC requests and their core; the daily scan is the notifier's.
            "can_check",
            "end_qc",
            "end_stranded_qc",
            "qc_checker_left",
            "qc_file_view_changed",
            "qc_items_changed",
            // 0089: the same when the studio role itself goes (a trigger).
            "qc_membership_gone",
            "qc_project_archived",
            "qc_version_gone",
            // 0089: read inside app.sales_strands_leads only.
            "sales_holds_leads",
            // Sales lane H (0062): the numbers' body, asked only by app.sales_numbers and
            // app.sales_numbers_reasons, which check sales.numbers / sales.see_all first.
            "sales_numbers_core",
            "sales_numbers_reasons_core",
            // Review fix C1 (0065): read inside app.sales_extra_person_ids only.
            "sales_cover_held",
            // 0134: what a new studio's reminder templates are, asked by its trigger only.
            "sales_reminder_templates",
            // One company record (0097): a trigger, and the rule inside the write functions.
            "company_require",
            "company_rows_write",
            // UX 11.1 (0101): asked by the contact functions only.
            "contact_person_raw",
            // UX D4 (0100): a trigger.
            "keep_date_order",
            // UX 11.6 (0101): the notifier's read of who signs (xp_notifier only).
            "notify_project_signer",
            // Review of the lead page (minor 6): the date-order sort runs from its trigger, as
            // the owner; xp_app may not reorder a project's milestones through it.
            "milestones_in_date_order",
            // My numbers (0133): checks no caller; asked by the numbers' functions only.
            "sales_rep_tz",
        ];
        assert_eq!(
            app_exec,
            !owner_only.contains(&name.as_str()),
            "{name}: xp_app EXECUTE"
        );
        if secdef {
            assert_eq!(
                config,
                vec!["search_path=app, pg_temp".to_string()],
                "{name}: SECURITY DEFINER must pin search_path"
            );
            definers.push(name.clone());
        }
        if [
            "current_user_id",
            "current_studio_id",
            "current_side",
            "can_create_projects",
            "client_mate_user_ids",
            "my_company_ids",
            "visible_project_ids",
        ]
        .contains(&name.as_str())
        {
            assert_eq!(volatility, "s", "{name}: must be STABLE");
        }
    }
    // Sales CRM definer functions (`sales_*`, 0051 on) belong to the sales plans; they are still
    // held to the search_path and EXECUTE rules above.
    definers.retain(|n| !n.starts_with("sales_"));
    assert_eq!(definers, expected_definers);
    assert!(
        rows.iter()
            .any(|r| r.get::<String, _>(0) == "current_user_id"),
        "current_user_id missing"
    );
    // No token-bearing invitation lookups (ruling R4).
    let token_cols: i64 = sqlx::query_scalar(
        "select count(*) from information_schema.columns \
         where table_schema = 'app' and table_name = 'invitations' and column_name = 'token_hash'",
    )
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(token_cols, 0);
}

/// Review of the lead page (minor 6): every SECURITY DEFINER function of the migrations is revoked
/// from PUBLIC by name, as the pattern goes. 0030's default privilege is a backstop for the
/// schema owner's own functions, not the rule (a function made by another role would keep
/// PUBLIC's EXECUTE). Read from the migration files: a database made by `xp_migrator` cannot
/// show the difference.
#[test]
fn definer_functions_are_revoked_from_public_in_their_migrations() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "sql"))
        .collect();
    files.sort();
    // Lower case, without `--` comments (a comment may stand between two statements).
    let all: String = files
        .iter()
        .flat_map(|p| {
            std::fs::read_to_string(p)
                .unwrap()
                .lines()
                .map(|l| l.split("--").next().unwrap_or("").to_lowercase())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>()
        .join("\n");
    // The names a statement revokes from public: `revoke ... app.name(...) ... from public;`,
    // or a `'app.name(...)'` listed in a block that runs `revoke all on function %s from public`.
    let mut revoked = std::collections::BTreeSet::new();
    let names_in = |text: &str, out: &mut std::collections::BTreeSet<String>| {
        let mut rest = text;
        while let Some(i) = rest.find("app.") {
            rest = &rest[i + 4..];
            let name: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if rest[name.len()..].trim_start().starts_with('(') {
                out.insert(name);
            }
        }
    };
    for stmt in all.split(';') {
        let stmt = stmt.trim();
        if stmt.starts_with("revoke") && stmt.contains("from public") {
            names_in(stmt, &mut revoked);
        }
    }
    for block in all.split("do $$").skip(1) {
        let block = block.split("end\n$$").next().unwrap_or(block);
        if block.contains("revoke all on function %s from public") {
            names_in(block, &mut revoked);
        }
    }
    let mut definers = std::collections::BTreeSet::new();
    for head in all.split("function app.").skip(1) {
        let name: String = head
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        // The header: up to the body's opening quote.
        let header = head.split("$$").next().unwrap_or(head);
        if header.contains("security definer") && !header.contains(';') {
            definers.insert(name);
        }
    }
    assert!(
        definers.len() > 100,
        "{} definer functions found",
        definers.len()
    );
    let missing: Vec<_> = definers.difference(&revoked).collect();
    assert!(
        missing.is_empty(),
        "SECURITY DEFINER functions never revoked from PUBLIC: {missing:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn policies_wrap_function_calls_in_subselects(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let rows = sqlx::query(
        "select tablename::text, policyname::text, roles::text[], permissive, \
                coalesce(qual, ''), coalesce(with_check, '') \
         from pg_policies where schemaname = 'app' order by 1, 2",
    )
    .fetch_all(&db.admin)
    .await
    .unwrap();
    for table in ALL_TABLES {
        let owner_policies: Vec<_> = rows
            .iter()
            .filter(|r| r.get::<String, _>(0) == *table)
            .filter(|r| r.get::<Vec<String>, _>(2) == vec!["xp_migrator".to_string()])
            .collect();
        assert_eq!(owner_policies.len(), 1, "{table}: one owner policy");
        assert_eq!(owner_policies[0].get::<String, _>(4), "true");
        assert_eq!(owner_policies[0].get::<String, _>(5), "true");
    }
    for r in &rows {
        let table: String = r.get(0);
        let roles: Vec<String> = r.get(2);
        let name: String = r.get(1);
        let permissive: String = r.get(3);
        // The only restrictive policies are the built-in role guards (ruling R17) and FX1's
        // capability guards on people and roles (DATA-2) and client role reads (DATA-5).
        let expected = if [
            ("roles", "app_builtin_not_deletable"),
            ("role_capabilities", "app_admin_caps_fixed_insert"),
            ("role_capabilities", "app_admin_caps_fixed_delete"),
        ]
        .contains(&(table.as_str(), name.as_str()))
            || name.starts_with("app_cap_")
            || name == "app_client_roles_only"
            // UX review 12.1 (0100): a freelancer writes versions only on her own jobs and
            // uploads no brief files, whatever her role allows.
            || name.starts_with("freelancer_own_jobs")
            || name == "freelancer_no_brief"
            // Audit D14 (0142): client contacts and company details for those who may see them.
            || name == "app_client_contacts"
            || name == "app_companies_right"
            // Round 6 of the 23 Dec audit (0145, 6.1): only the project's Lead (or the person)
            // ends a studio membership.
            || name == "studio_member_removed_by_lead"
        {
            assert_eq!(
                roles,
                vec!["xp_app".to_string()],
                "{table}.{name}: xp_app only"
            );
            "RESTRICTIVE"
        } else {
            "PERMISSIVE"
        };
        assert_eq!(permissive, expected, "{table}.{name}");
        // xp_worker (migration 0017) has its own policies, named worker_*, on the media tables
        // and the project's name only.
        assert!(
            roles == vec!["xp_migrator".to_string()]
                || roles == vec!["xp_app".to_string()]
                // The media worker (Plan 3, D12) has its own policies, all named worker_*.
                || (roles == vec!["xp_worker".to_string()] && name.starts_with("worker_"))
                // The notifier (Plan 7, D29): notifier_* policies.
                || (roles == vec!["xp_notifier".to_string()] && name.starts_with("notifier_")),
            "{table}: policy for unexpected roles {roles:?}"
        );
        for expr in [r.get::<String, _>(4), r.get::<String, _>(5)] {
            // Table references (`FROM app.t`) are not function calls.
            let calls = expr.matches("app.").count() - expr.matches("FROM app.").count();
            let wrapped = expr.matches("SELECT app.").count();
            assert_eq!(
                calls, wrapped,
                "{table}: unwrapped function call in policy: {expr}"
            );
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_isolation_two_studios(pool: PgPool) {
    let w = world(pool).await;
    populate_everything(&w).await;

    // Studio B, fully populated.
    let b = w.db.studio("Other studio").await.unwrap();
    let b_admin_role = b
        .role(
            Side::Studio,
            "Admin",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    let b_client_role = b
        .role(Side::Client, "Client lead", None, CLIENT_LEAD_CAPS)
        .await
        .unwrap();
    let b_admin = b
        .staff("Bea Admin", "bea@other.studio", b_admin_role)
        .await
        .unwrap();
    let b_company = b.client_company("Kestrel").await.unwrap();
    // Same email as studio A's client: per-studio uniqueness, separate identities.
    let b_client = b
        .client(b_company, "Riya elsewhere", "riya@kestrel.com")
        .await
        .unwrap();
    let b_project = b.project(b_company, "KES-001", "Other film").await.unwrap();
    b.member(
        b_project,
        b_client,
        Some(b_client_role),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    let b_invitation = b
        .invitation(NewInvitation {
            side: Side::Client,
            identifier: "zed@kestrel.com",
            user_id: b_client,
            role_id: b_client_role,
            project_id: Some(b_project),
            invited_by: b_admin,
            expires_at: t0() + Duration::days(7),
        })
        .await
        .unwrap();
    sqlx::query("select app.delivery_start($1, 'invitation', 'whatsapp', $2)")
        .bind(b.id.as_uuid())
        .bind(b_invitation.as_uuid())
        .execute(&w.db.app)
        .await
        .unwrap();
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, at) \
         values ($1, $2, 'role.created', 'role', $3)",
    )
    .bind(b.id.as_uuid())
    .bind(b_admin.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();

    let readable: Vec<&str> = ALL_TABLES
        .iter()
        .copied()
        .filter(|t| !NO_DIRECT_ACCESS.contains(t))
        .collect();
    for user in [w.admin, w.artist, w.riya] {
        for table in &readable {
            let (key, sql) = if *table == "studios" {
                ("id", "select count(*) from app.studios where id = $1")
            } else {
                ("studio_id", "")
            };
            let sql = if sql.is_empty() {
                format!("select count(*) from app.\"{table}\" where {key} = $1")
            } else {
                sql.to_string()
            };
            let (foreign, own): (i64, i64) = with_user(&w.db.app, user, async |c| {
                let foreign = sqlx::query_scalar(&sql)
                    .bind(b.id.as_uuid())
                    .fetch_one(&mut *c)
                    .await?;
                let own = sqlx::query_scalar(&sql)
                    .bind(w.s.id.as_uuid())
                    .fetch_one(&mut *c)
                    .await?;
                Ok::<_, sqlx::Error>((foreign, own))
            })
            .await
            .unwrap();
            assert_eq!(foreign, 0, "{table}: studio B row visible to {user}");
            // Plan 7: notices, mutes and consent are personal (the seed is the client's), and so is
            // "I'm done" (S1): the studio never reads one.
            let personal = [
                "notifications",
                "notify_prefs",
                "ready_notices",
                "whatsapp_consent",
            ]
            .contains(table);
            if user == w.admin && *table != "audit_events" && !personal {
                assert!(
                    own > 0,
                    "{table}: studio A admin should see own studio rows"
                );
            }
        }
    }

    // Studio B's admin (scope all) sees only studio B's project.
    let b_projects = with_user(&w.db.app, b_admin, async |c| visible_projects(c).await)
        .await
        .unwrap();
    assert_eq!(b_projects, vec![b_project.as_uuid()]);

    // Writes into another studio are rejected by WITH CHECK; updates simply match nothing.
    let res = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query(
            "insert into app.users (studio_id, side, display_name, email, status) \
             values ($1, 'client', 'Mole', 'mole@kestrel.com', 'invited')",
        )
        .bind(b.id.as_uuid())
        .execute(c)
        .await
        .map(|r| r.rows_affected())
    })
    .await;
    assert_permission_denied(res, "insert user into studio B");
    let touched = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query("update app.users set display_name = 'pwned' where studio_id = $1")
            .bind(b.id.as_uuid())
            .execute(c)
            .await
            .map(|r| r.rows_affected())
    })
    .await
    .unwrap();
    assert_eq!(touched, 0);
    // The same insert into the admin's own studio is allowed (grants are sufficient).
    let ok = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query(
            "insert into app.users (studio_id, side, display_name, email, status) \
             values ($1, 'client', 'Neha', 'neha@kestrel.com', 'invited')",
        )
        .bind(w.s.id.as_uuid())
        .execute(c)
        .await
        .map(|r| r.rows_affected())
    })
    .await
    .unwrap();
    assert_eq!(ok, 1);
    // An artist cannot add members to a project they cannot see.
    let res = with_user(&w.db.app, w.artist, async |c| {
        sqlx::query(
            "insert into app.project_members (project_id, user_id, studio_id, status) \
             values ($1, $2, $3, 'active')",
        )
        .bind(w.p2.as_uuid())
        .bind(w.artist.as_uuid())
        .bind(w.s.id.as_uuid())
        .execute(c)
        .await
        .map(|r| r.rows_affected())
    })
    .await;
    assert_permission_denied(res, "artist self-assigns to P2");

    // Identifier lookups are per studio.
    let find = "select user_id from app.auth_find_user_by_identifier($1, $2)";
    let in_a: Vec<Uuid> = sqlx::query_scalar(find)
        .bind(w.s.id.as_uuid())
        .bind("riya@kestrel.com")
        .fetch_all(&w.db.app)
        .await
        .unwrap();
    assert_eq!(in_a, vec![w.riya.as_uuid()]);
    let in_b: Vec<Uuid> = sqlx::query_scalar(find)
        .bind(b.id.as_uuid())
        .bind("riya@kestrel.com")
        .fetch_all(&w.db.app)
        .await
        .unwrap();
    assert_eq!(in_b, vec![b_client.as_uuid()]);
    let cross: Vec<Uuid> = sqlx::query_scalar(find)
        .bind(w.s.id.as_uuid())
        .bind("bea@other.studio")
        .fetch_all(&w.db.app)
        .await
        .unwrap();
    assert!(cross.is_empty());
    // Session revocation from studio A cannot reach studio B's users.
    sqlx::query("select app.auth_create_session($1, $2, $3, $4, $5, null, null)")
        .bind(b.id.as_uuid())
        .bind(b_admin.as_uuid())
        .bind(vec![9u8; 32])
        .bind(t0())
        .bind(t0() + Duration::days(30))
        .execute(&w.db.app)
        .await
        .unwrap();
    let revoked: i32 = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query_scalar("select app.revoke_user_sessions($1)")
            .bind(b_admin.as_uuid())
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(revoked, 0);
}

// ---------------------------------------------------------------- definer function behaviour

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn single_studio_id_requires_exactly_one(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let q = "select app.auth_single_studio_id()";
    assert!(
        sqlx::query_scalar::<_, Uuid>(q)
            .fetch_one(&db.app)
            .await
            .is_err()
    );
    let s = db.studio("Xperienz").await.unwrap();
    let id: Uuid = sqlx::query_scalar(q).fetch_one(&db.app).await.unwrap();
    assert_eq!(id, s.id.as_uuid());
    db.studio("Second").await.unwrap();
    assert!(
        sqlx::query_scalar::<_, Uuid>(q)
            .fetch_one(&db.app)
            .await
            .is_err()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn find_user_by_identifier_matches_email_or_phone(pool: PgPool) {
    let w = world(pool).await;
    let freelancer_role =
        w.s.role(
            Side::Studio,
            "Freelancer",
            Some(ProjectScope::Assigned),
            ARTIST_CAPS,
        )
        .await
        .unwrap();
    let ends = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
    let fl =
        w.s.freelancer("Farah", "farah@freelance.example", freelancer_role, ends)
            .await
            .unwrap();
    let phone_user =
        w.s.user(NewUser {
            side: Side::Client,
            display_name: "Phone only",
            email: None,
            phone: Some("+919876543210"),
            google_sub: None,
            status: UserStatus::Active,
        })
        .await
        .unwrap();
    let q = "select user_id, side, status, is_freelancer, access_ends_on \
             from app.auth_find_user_by_identifier($1, $2)";
    let row = sqlx::query(q)
        .bind(w.s.id.as_uuid())
        .bind("farah@freelance.example")
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert_eq!(row.get::<Uuid, _>(0), fl.as_uuid());
    assert_eq!(row.get::<String, _>(1), "studio");
    assert_eq!(row.get::<String, _>(2), "active");
    assert!(row.get::<bool, _>(3));
    assert_eq!(row.get::<Option<NaiveDate>, _>(4), Some(ends));
    let row = sqlx::query(q)
        .bind(w.s.id.as_uuid())
        .bind("+919876543210")
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert_eq!(row.get::<Uuid, _>(0), phone_user.as_uuid());
    assert_eq!(row.get::<String, _>(1), "client");
    assert!(!row.get::<bool, _>(3));
    // Staff are found too (the caller decides not to send them codes).
    let row = sqlx::query(q)
        .bind(w.s.id.as_uuid())
        .bind("asha@xperie.nz")
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert_eq!(row.get::<Uuid, _>(0), w.admin.as_uuid());
    assert!(!row.get::<bool, _>(3));
    // Email matching is case-insensitive inside the definer function (citext semantics),
    // even though callers pass normalised identifiers.
    let row = sqlx::query(q)
        .bind(w.s.id.as_uuid())
        .bind("Farah@Freelance.EXAMPLE")
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert_eq!(row.get::<Uuid, _>(0), fl.as_uuid());
    let none = sqlx::query(q)
        .bind(w.s.id.as_uuid())
        .bind("nobody@example.com")
        .fetch_optional(&w.db.app)
        .await
        .unwrap();
    assert!(none.is_none());
    // Email is stored as citext (schema app) and decodes straight into String.
    let email: Option<String> = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query_scalar("select email from app.users where id = $1")
            .bind(w.riya.as_uuid())
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(email.as_deref(), Some("riya@kestrel.com"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn google_sub_lookup_and_bind(pool: PgPool) {
    let w = world(pool).await;
    let invited =
        w.s.user(NewUser {
            side: Side::Studio,
            display_name: "New hire",
            email: Some("new@xperie.nz"),
            phone: None,
            google_sub: None,
            status: UserStatus::Invited,
        })
        .await
        .unwrap();
    w.s.membership(invited, w.admin_role, false, None)
        .await
        .unwrap();
    let bind = "select app.auth_bind_google_sub($1, $2)";
    let ok: bool = sqlx::query_scalar(bind)
        .bind(invited.as_uuid())
        .bind("sub-123")
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert!(ok);
    let again: bool = sqlx::query_scalar(bind)
        .bind(invited.as_uuid())
        .bind("sub-456")
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert!(!again, "an existing google_sub is never overwritten");
    let client: bool = sqlx::query_scalar(bind)
        .bind(w.riya.as_uuid())
        .bind("sub-789")
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert!(!client, "clients never get a google_sub");
    let found: Vec<Uuid> =
        sqlx::query_scalar("select user_id from app.auth_find_user_by_google_sub($1, $2)")
            .bind(w.s.id.as_uuid())
            .bind("sub-123")
            .fetch_all(&w.db.app)
            .await
            .unwrap();
    assert_eq!(found, vec![invited.as_uuid()]);
    let other_studio: Vec<Uuid> =
        sqlx::query_scalar("select user_id from app.auth_find_user_by_google_sub($1, $2)")
            .bind(Uuid::now_v7())
            .bind("sub-123")
            .fetch_all(&w.db.app)
            .await
            .unwrap();
    assert!(other_studio.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pending_invitation_lookup_and_accept(pool: PgPool) {
    let w = world(pool).await;
    let dev =
        w.s.user(NewUser {
            side: Side::Client,
            display_name: "Dev",
            email: Some("dev@kestrel.com"),
            phone: None,
            google_sub: None,
            status: UserStatus::Invited,
        })
        .await
        .unwrap();
    w.s.link_client(dev, w.company).await.unwrap();
    w.s.member(w.p1, dev, Some(w.client_lead_role), MemberStatus::Invited)
        .await
        .unwrap();
    let inv =
        w.s.invitation(NewInvitation {
            side: Side::Client,
            identifier: "dev@kestrel.com",
            user_id: dev,
            role_id: w.client_lead_role,
            project_id: Some(w.p1),
            invited_by: w.riya,
            expires_at: t0() + Duration::days(7),
        })
        .await
        .unwrap();
    let find = "select invitation_id, side, user_id, role_id, project_id, expires_at \
                from app.auth_find_pending_invitation($1, $2, $3)";
    let rows = sqlx::query(find)
        .bind(w.s.id.as_uuid())
        .bind("dev@kestrel.com")
        .bind(t0())
        .fetch_all(&w.db.app)
        .await
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get::<Uuid, _>(0), inv.as_uuid());
    assert_eq!(rows[0].get::<String, _>(1), "client");
    assert_eq!(rows[0].get::<Uuid, _>(2), dev.as_uuid());
    assert_eq!(rows[0].get::<Uuid, _>(3), w.client_lead_role.as_uuid());
    assert_eq!(rows[0].get::<Option<Uuid>, _>(4), Some(w.p1.as_uuid()));
    let late = t0() + Duration::days(7) + Duration::seconds(1);
    let expired = sqlx::query(find)
        .bind(w.s.id.as_uuid())
        .bind("dev@kestrel.com")
        .bind(late)
        .fetch_all(&w.db.app)
        .await
        .unwrap();
    assert!(expired.is_empty(), "expired invitations are not pending");

    // Before acceptance the invitee sees no project (membership still `invited`).
    let before = with_user(&w.db.app, dev, async |c| visible_projects(c).await)
        .await
        .unwrap();
    assert!(before.is_empty());

    let accept = "select app.auth_accept_invitation($1, $2)";
    let too_late: bool = sqlx::query_scalar(accept)
        .bind(inv.as_uuid())
        .bind(late)
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert!(!too_late);
    let accepted: bool = sqlx::query_scalar(accept)
        .bind(inv.as_uuid())
        .bind(t0() + Duration::days(1))
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert!(accepted);
    let (user_status, member_status, accepted_at): (String, String, Option<DateTime<Utc>>) =
        sqlx::query_as(
            "select u.status, m.status, i.accepted_at from app.users u \
             join app.project_members m on m.user_id = u.id and m.project_id = $2 \
             join app.invitations i on i.id = $3 where u.id = $1",
        )
        .bind(dev.as_uuid())
        .bind(w.p1.as_uuid())
        .bind(inv.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(user_status, "active");
    assert_eq!(member_status, "active");
    assert_eq!(accepted_at, Some(t0() + Duration::days(1)));
    let twice: bool = sqlx::query_scalar(accept)
        .bind(inv.as_uuid())
        .bind(t0() + Duration::days(1))
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert!(!twice);
    let gone = sqlx::query(find)
        .bind(w.s.id.as_uuid())
        .bind("dev@kestrel.com")
        .bind(t0())
        .fetch_all(&w.db.app)
        .await
        .unwrap();
    assert!(gone.is_empty());
    // The accepted member now sees P1 under RLS.
    let seen = with_user(&w.db.app, dev, async |c| visible_projects(c).await)
        .await
        .unwrap();
    assert_eq!(seen, vec![w.p1.as_uuid()]);

    // Revoked invitations are never pending.
    let other =
        w.s.invitation(NewInvitation {
            side: Side::Client,
            identifier: "dev@kestrel.com",
            user_id: dev,
            role_id: w.client_lead_role,
            project_id: Some(w.p2),
            invited_by: w.admin,
            expires_at: t0() + Duration::days(7),
        })
        .await
        .unwrap();
    sqlx::query("update app.invitations set revoked_at = $2 where id = $1")
        .bind(other.as_uuid())
        .bind(t0())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let revoked = sqlx::query(find)
        .bind(w.s.id.as_uuid())
        .bind("dev@kestrel.com")
        .bind(t0())
        .fetch_all(&w.db.app)
        .await
        .unwrap();
    assert!(revoked.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn otp_verify_enforces_binding_expiry_and_attempts(pool: PgPool) {
    let w = world(pool).await;
    let code = vec![1u8; 32];
    let wrong = vec![9u8; 32];
    let bind = vec![2u8; 32];
    let other_browser = vec![3u8; 32];
    let create =
        "select app.auth_create_otp_challenge($1, 'riya@kestrel.com', 'email', $2, $3, $4)";
    let verify = "select studio_id, identifier, channel from app.auth_verify_otp($1, $2, $3, $4, 5, 1000, interval '1 day', null, 1000, 1000, null, null) \n         where outcome = 'ok'";
    let new_challenge = async || -> Uuid {
        sqlx::query_scalar(create)
            .bind(w.s.id.as_uuid())
            .bind(&code)
            .bind(&bind)
            .bind(t0() + Duration::minutes(10))
            .fetch_one(&w.db.app)
            .await
            .unwrap()
    };
    let attempt = async |id: Uuid, code: &[u8], binding: &[u8], now: DateTime<Utc>| -> bool {
        sqlx::query(verify)
            .bind(id)
            .bind(code)
            .bind(binding)
            .bind(now)
            .fetch_optional(&w.db.app)
            .await
            .unwrap()
            .is_some()
    };

    // Right code from another browser, then after expiry: refused. In time: accepted, once.
    let c1 = new_challenge().await;
    assert!(!attempt(c1, &code, &other_browser, t0()).await);
    assert!(!attempt(c1, &code, &bind, t0() + Duration::minutes(10)).await);
    assert!(
        !attempt(
            c1,
            &code,
            &bind,
            t0() + Duration::minutes(10) + Duration::seconds(1)
        )
        .await
    );
    let row = sqlx::query(verify)
        .bind(c1)
        .bind(&code)
        .bind(&bind)
        .bind(t0() + Duration::minutes(5))
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert_eq!(row.get::<Uuid, _>(0), w.s.id.as_uuid());
    assert_eq!(row.get::<String, _>(1), "riya@kestrel.com");
    assert_eq!(row.get::<String, _>(2), "email");
    assert!(
        !attempt(c1, &code, &bind, t0() + Duration::minutes(5)).await,
        "consumed"
    );

    // Five wrong codes burn the challenge; the right one is then refused.
    let c2 = new_challenge().await;
    for _ in 0..5 {
        assert!(!attempt(c2, &wrong, &bind, t0()).await);
    }
    assert!(!attempt(c2, &code, &bind, t0()).await);
    let (attempts, consumed): (i32, bool) = sqlx::query_as(
        "select attempts, consumed_at is not null from app.otp_challenges where id = $1",
    )
    .bind(c2)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(attempts, 5);
    assert!(consumed);

    // Four wrong codes still leave the fifth attempt.
    let c3 = new_challenge().await;
    for _ in 0..4 {
        assert!(!attempt(c3, &wrong, &bind, t0()).await);
    }
    assert!(attempt(c3, &code, &bind, t0()).await);

    // Unknown challenge id.
    assert!(!attempt(Uuid::now_v7(), &code, &bind, t0()).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn otp_send_reservation_limits(pool: PgPool) {
    let w = world(pool).await;
    let reserve = async |ident: &str, ip: Option<&str>, now: DateTime<Utc>| -> bool {
        sqlx::query_scalar(
            "select allowed from app.auth_otp_reserve_send($1, $2, $3::inet, $4, decode('01', 'hex'),              null, null, null, $5, 3, $5, 3, $6, 4)",
        )
            .bind(w.s.id.as_uuid())
            .bind(ident)
            .bind(ip)
            .bind(now)
            .bind(Duration::minutes(15))
            .bind(Duration::hours(1))
            .fetch_one(&w.db.app)
            .await
            .unwrap()
    };
    let ip = Some("203.0.113.9");
    // Per identifier: 3 per 15 minutes.
    assert!(reserve("riya@kestrel.com", ip, t0()).await);
    assert!(reserve("riya@kestrel.com", ip, t0() + Duration::minutes(1)).await);
    assert!(reserve("riya@kestrel.com", ip, t0() + Duration::minutes(2)).await);
    assert!(!reserve("riya@kestrel.com", None, t0() + Duration::minutes(3)).await);
    assert!(
        reserve(
            "riya@kestrel.com",
            None,
            t0() + Duration::minutes(15) + Duration::seconds(1)
        )
        .await
    );
    // Per IP: 4 per hour (3 used above with this IP).
    assert!(reserve("a@kestrel.com", ip, t0() + Duration::minutes(5)).await);
    assert!(!reserve("b@kestrel.com", ip, t0() + Duration::minutes(6)).await);
    assert!(
        reserve(
            "b@kestrel.com",
            Some("198.51.100.1"),
            t0() + Duration::minutes(6)
        )
        .await
    );
    assert!(
        reserve(
            "c@kestrel.com",
            ip,
            t0() + Duration::hours(1) + Duration::seconds(1)
        )
        .await
    );
    // Refused reservations are not logged.
    let logged: i64 = sqlx::query_scalar("select count(*) from app.otp_send_log")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(logged, 7);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn session_definer_functions_respect_expiry(pool: PgPool) {
    let w = world(pool).await;
    let token = vec![5u8; 32];
    let expires = t0() + Duration::days(30);
    let sid: Uuid =
        sqlx::query_scalar("select app.auth_create_session($1, $2, $3, $4, $5, 'ua', null)")
            .bind(w.s.id.as_uuid())
            .bind(w.riya.as_uuid())
            .bind(&token)
            .bind(t0())
            .bind(expires)
            .fetch_one(&w.db.app)
            .await
            .unwrap();
    let find = "select session_id, studio_id, user_id, preview_target_id, expires_at, last_seen_at \
                from app.auth_find_session($1, $2)";
    let row = sqlx::query(find)
        .bind(&token)
        .bind(t0() + Duration::days(1))
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert_eq!(row.get::<Uuid, _>(0), sid);
    assert_eq!(row.get::<Uuid, _>(1), w.s.id.as_uuid());
    assert_eq!(row.get::<Uuid, _>(2), w.riya.as_uuid());
    assert_eq!(row.get::<Option<Uuid>, _>(3), None);
    assert_eq!(row.get::<DateTime<Utc>, _>(4), expires);
    assert_eq!(row.get::<DateTime<Utc>, _>(5), t0());
    assert!(
        sqlx::query(find)
            .bind(&token)
            .bind(expires)
            .fetch_optional(&w.db.app)
            .await
            .unwrap()
            .is_none(),
        "expired at expires_at"
    );
    assert!(
        sqlx::query(find)
            .bind(vec![6u8; 32])
            .bind(t0())
            .fetch_optional(&w.db.app)
            .await
            .unwrap()
            .is_none()
    );

    // Touch moves last_seen_at (never backwards) and the user's last_active_at.
    let later = t0() + Duration::hours(2);
    sqlx::query("select app.auth_touch_session($1, $2)")
        .bind(sid)
        .bind(later)
        .execute(&w.db.app)
        .await
        .unwrap();
    sqlx::query("select app.auth_touch_session($1, $2)")
        .bind(sid)
        .bind(t0())
        .execute(&w.db.app)
        .await
        .unwrap();
    let (seen, active): (DateTime<Utc>, Option<DateTime<Utc>>) = sqlx::query_as(
        "select s.last_seen_at, u.last_active_at from app.sessions s join app.users u on u.id = s.user_id \
         where s.id = $1",
    )
    .bind(sid)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(seen, later);
    assert_eq!(active, Some(later));

    // Preview sessions belong to the Admin and name the target.
    let preview_token = vec![8u8; 32];
    sqlx::query("select app.auth_create_session($1, $2, $3, $4, $5, 'ua', $6)")
        .bind(w.s.id.as_uuid())
        .bind(w.admin.as_uuid())
        .bind(&preview_token)
        .bind(t0())
        .bind(t0() + Duration::hours(1))
        .bind(w.riya.as_uuid())
        .execute(&w.db.app)
        .await
        .unwrap();
    let row = sqlx::query(find)
        .bind(&preview_token)
        .bind(t0())
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert_eq!(row.get::<Uuid, _>(2), w.admin.as_uuid());
    assert_eq!(row.get::<Option<Uuid>, _>(3), Some(w.riya.as_uuid()));

    // Revoking needs a context in the same studio; it also ends previews of that user.
    let no_ctx: i32 = sqlx::query_scalar("select app.revoke_user_sessions($1)")
        .bind(w.riya.as_uuid())
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert_eq!(no_ctx, 0);
    let revoked: i32 = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query_scalar("select app.revoke_user_sessions($1)")
            .bind(w.riya.as_uuid())
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(revoked, 2);

    // Sign-out deletes by token hash.
    sqlx::query("select app.auth_create_session($1, $2, $3, $4, $5, null, null)")
        .bind(w.s.id.as_uuid())
        .bind(w.artist.as_uuid())
        .bind(&token)
        .bind(t0())
        .bind(expires)
        .execute(&w.db.app)
        .await
        .unwrap();
    let del = "select app.auth_delete_session($1)";
    let deleted: bool = sqlx::query_scalar(del)
        .bind(&token)
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert!(deleted);
    let again: bool = sqlx::query_scalar(del)
        .bind(&token)
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert!(!again);
}

// ---------------------------------------------------------------- built-in role guards (R17)

/// A built-in Admin (scope all) and a built-in Artist (scope assigned).
struct Builtins {
    admin: RoleId,
    artist: RoleId,
}

async fn builtins(w: &World) -> Builtins {
    let admin =
        w.s.builtin_role(
            "admin",
            Side::Studio,
            "Built-in Admin",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    let artist =
        w.s.builtin_role(
            "artist",
            Side::Studio,
            "Built-in Artist",
            Some(ProjectScope::Assigned),
            ARTIST_CAPS,
        )
        .await
        .unwrap();
    Builtins { admin, artist }
}

async fn role_row(admin: &PgPool, role: RoleId) -> Option<(String, Option<String>)> {
    sqlx::query_as("select name, project_scope from app.roles where id = $1")
        .bind(role.as_uuid())
        .fetch_optional(admin)
        .await
        .unwrap()
}

async fn role_caps(admin: &PgPool, role: RoleId) -> Vec<String> {
    sqlx::query_scalar("select cap_key from app.role_capabilities where role_id = $1 order by 1")
        .bind(role.as_uuid())
        .fetch_all(admin)
        .await
        .unwrap()
}

/// Run one role statement ($1 role, $2 studio, $3 extra) on `pool`, as `user` when given
/// (xp_app under RLS) or directly (owner pool). Returns rows affected.
async fn exec_role(
    pool: &PgPool,
    user: Option<UserId>,
    sql: &str,
    role: RoleId,
    studio: Uuid,
    extra: Option<&str>,
) -> Result<u64, sqlx::Error> {
    let run = async |c: &mut PgConnection| {
        sqlx::query(sql)
            .bind(role.as_uuid())
            .bind(studio)
            .bind(extra)
            .execute(c)
            .await
            .map(|r| r.rows_affected())
    };
    match user {
        Some(u) => with_user(pool, u, run).await,
        None => {
            let mut c = pool.acquire().await?;
            run(&mut c).await
        }
    }
}

const DELETE_ROLE: &str =
    "delete from app.roles where id = $1 and studio_id = $2 and $3::text is null";
const SET_SCOPE: &str = "update app.roles set project_scope = $3 where id = $1 and studio_id = $2";
const SET_NAME: &str = "update app.roles set name = $3 where id = $1 and studio_id = $2";
const ADD_CAP: &str =
    "insert into app.role_capabilities (role_id, studio_id, cap_key) values ($1, $2, $3)";
const DROP_CAP: &str =
    "delete from app.role_capabilities where role_id = $1 and studio_id = $2 and cap_key = $3";

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn builtin_roles_cannot_be_deleted_or_rescoped_by_app(pool: PgPool) {
    let w = world(pool).await;
    let b = builtins(&w).await;
    let app = &w.db.app;
    let sid = w.s.id.as_uuid();
    // A client context and an Admin context alike.
    for user in [w.riya, w.admin] {
        for role in [b.admin, b.artist] {
            match exec_role(app, Some(user), DELETE_ROLE, role, sid, None).await {
                Ok(n) => assert_eq!(n, 0, "built-in role deleted"),
                Err(e) => assert!(e.as_database_error().is_some(), "{e}"),
            }
            assert!(
                role_row(&w.db.admin, role).await.is_some(),
                "built-in role gone"
            );
        }
        let before = role_row(&w.db.admin, b.artist).await;
        // Refused: by the built-in guard, or (a client, FX1 DATA-2) by roles.manage, which hides
        // the row from the update.
        let res = exec_role(app, Some(user), SET_SCOPE, b.artist, sid, Some("all")).await;
        if user == w.riya {
            assert!(matches!(res, Ok(0)), "rescope by a client: {res:?}");
        } else {
            assert_permission_denied(res, "rescope built-in Artist to all");
        }
        assert_eq!(role_row(&w.db.admin, b.artist).await, before);
        let res = exec_role(app, Some(user), SET_SCOPE, b.admin, sid, Some("assigned")).await;
        if user == w.riya {
            assert!(matches!(res, Ok(0)), "rescope by a client: {res:?}");
        } else {
            assert_permission_denied(res, "rescope built-in Admin to assigned");
        }
        assert_eq!(
            role_row(&w.db.admin, b.admin).await.unwrap().1.as_deref(),
            Some("all")
        );
    }
    // The name of a built-in stays editable.
    let n = exec_role(
        app,
        Some(w.admin),
        SET_NAME,
        b.artist,
        sid,
        Some("Animator"),
    )
    .await
    .unwrap();
    assert_eq!(n, 1);
    assert_eq!(role_row(&w.db.admin, b.artist).await.unwrap().0, "Animator");
    let n = exec_role(app, Some(w.admin), SET_NAME, b.admin, sid, Some("Owner"))
        .await
        .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn builtin_admin_capabilities_are_fixed_for_app(pool: PgPool) {
    let w = world(pool).await;
    let b = builtins(&w).await;
    let app = &w.db.app;
    let sid = w.s.id.as_uuid();
    // Make room so the insert below would otherwise be a legal new row.
    sqlx::query("delete from app.role_capabilities where role_id = $1 and cap_key = 'audit.view'")
        .bind(b.admin.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let before = role_caps(&w.db.admin, b.admin).await;
    for user in [w.admin, w.riya] {
        let res = exec_role(app, Some(user), ADD_CAP, b.admin, sid, Some("audit.view")).await;
        assert_permission_denied(res, "add cap to built-in Admin");
        match exec_role(
            app,
            Some(user),
            DROP_CAP,
            b.admin,
            sid,
            Some("users.manage"),
        )
        .await
        {
            Ok(n) => assert_eq!(n, 0, "cap removed from built-in Admin"),
            Err(e) => assert!(e.as_database_error().is_some(), "{e}"),
        }
        assert_eq!(role_caps(&w.db.admin, b.admin).await, before);
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn custom_roles_and_non_admin_builtins_stay_editable(pool: PgPool) {
    let w = world(pool).await;
    let b = builtins(&w).await;
    let app = &w.db.app;
    let sid = w.s.id.as_uuid();
    let me = Some(w.admin);
    // Built-in non-Admin: capabilities can be added and removed.
    let n = exec_role(app, me, ADD_CAP, b.artist, sid, Some("final.download"));
    assert_eq!(n.await.unwrap(), 1);
    let n = exec_role(app, me, DROP_CAP, b.artist, sid, Some("comment.create"));
    assert_eq!(n.await.unwrap(), 1);
    let caps = role_caps(&w.db.admin, b.artist).await;
    assert!(caps.contains(&"final.download".to_string()));
    assert!(!caps.contains(&"comment.create".to_string()));

    // Custom role: create, edit caps, rescope, rename, delete.
    let custom: Uuid = with_user(app, w.admin, async |c| {
        sqlx::query_scalar(
            "insert into app.roles (studio_id, side, name, project_scope) \
             values ($1, 'studio', 'Compositor', 'assigned') returning id",
        )
        .bind(sid)
        .fetch_one(c)
        .await
    })
    .await
    .unwrap();
    let custom = RoleId(custom);
    for (sql, extra) in [
        (ADD_CAP, Some("project.view")),
        (ADD_CAP, Some("comment.create")),
        (DROP_CAP, Some("comment.create")),
        (SET_SCOPE, Some("all")),
        (SET_NAME, Some("Lead compositor")),
    ] {
        let n = exec_role(app, me, sql, custom, sid, extra).await.unwrap();
        assert_eq!(n, 1, "{sql}");
    }
    assert_eq!(
        role_row(&w.db.admin, custom).await,
        Some(("Lead compositor".to_string(), Some("all".to_string())))
    );
    assert_eq!(role_caps(&w.db.admin, custom).await, vec!["project.view"]);
    let n = exec_role(app, me, DELETE_ROLE, custom, sid, None)
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert!(role_row(&w.db.admin, custom).await.is_none());
    assert!(
        role_caps(&w.db.admin, custom).await.is_empty(),
        "caps cascade with the role"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn owner_can_still_manage_builtin_roles(pool: PgPool) {
    let w = world(pool).await;
    let b = builtins(&w).await;
    let a = &w.db.admin;
    let sid = w.s.id.as_uuid();
    for (sql, role, extra) in [
        (SET_SCOPE, b.artist, Some("all")),
        (SET_NAME, b.artist, Some("Senior artist")),
        (DROP_CAP, b.admin, Some("audit.view")),
        (ADD_CAP, b.admin, Some("audit.view")),
        (DELETE_ROLE, b.artist, None),
    ] {
        let n = exec_role(a, None, sql, role, sid, extra).await.unwrap();
        assert_eq!(n, 1, "owner: {sql}");
    }
    assert!(role_row(a, b.artist).await.is_none());
    // Re-seeding a built-in (bootstrap path) works.
    w.s.builtin_role(
        "artist",
        Side::Studio,
        "Artist (re-seeded)",
        Some(ProjectScope::Assigned),
        ARTIST_CAPS,
    )
    .await
    .unwrap();
}

/// 0050: a share that waits is the studio's; who may write one is `app.may_share_review`, and the
/// runner's functions answer nobody with a user.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pending_shares_are_the_studios_and_follow_the_rule(pool: PgPool) {
    let w = world(pool).await;
    let d = |day| NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
    let ms =
        w.s.milestone(w.p1, 1, "Layout review", MilestoneKind::Review, d(1), d(5))
            .await
            .unwrap();
    sqlx::query(
        "insert into app.role_capabilities (role_id, studio_id, cap_key)          select role_id, studio_id, 'version.upload' from app.studio_memberships where user_id = $1",
    )
    .bind(w.artist.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let by_admin = db::testing::NewVersion::internal(ms, 1, w.admin);
    let by_artist = db::testing::NewVersion::internal(ms, 2, w.artist);
    let by_admin = w.s.version(by_admin).await.unwrap();
    let by_artist = w.s.version(by_artist).await.unwrap();
    let insert = async |user: UserId, version: Uuid, asker: UserId, discard: bool| {
        with_user(&w.db.app, user, async |c| {
            sqlx::query(
                "insert into app.pending_shares (version_id, studio_id, project_id, milestone_id, \
                 asked_by, asked_at, due_at, discard_drafts) \
                 values ($1, $2, $3, $4, $5, now(), now(), $6)",
            )
            .bind(version)
            .bind(w.s.id.as_uuid())
            .bind(w.p1.as_uuid())
            .bind(ms.as_uuid())
            .bind(asker.as_uuid())
            .bind(discard)
            .execute(c)
            .await
        })
        .await
    };
    for (what, got) in [
        (
            "another's",
            insert(w.artist, by_admin, w.artist, false).await,
        ),
        (
            "for somebody",
            insert(w.artist, by_artist, w.admin, false).await,
        ),
        ("discard", insert(w.artist, by_artist, w.artist, true).await),
        ("a client", insert(w.riya, by_artist, w.riya, false).await),
    ] {
        let e = got.expect_err(what);
        let code = e.as_database_error().and_then(|d| d.code()).unwrap();
        assert_eq!(code, "42501", "{what}");
    }
    insert(w.artist, by_artist, w.artist, false).await.unwrap();
    for (user, sees) in [(w.admin, 1_i64), (w.artist, 1), (w.riya, 0)] {
        let n: i64 = with_user(&w.db.app, user, async |c| {
            sqlx::query_scalar("select count(*) from app.pending_shares")
                .fetch_one(c)
                .await
        })
        .await
        .unwrap();
        assert_eq!(n, sees);
    }
    for sql in [
        "select count(*) from app.due_shares(now())",
        "select count(*) from app.claim_share(null, now())",
        "select count(*) from (select app.fail_share(null, 'x', now())) x",
    ] {
        let got = with_user(&w.db.app, w.admin, async |c| {
            sqlx::query_scalar::<_, i64>(sql).fetch_one(c).await
        })
        .await;
        let e = got.expect_err(sql);
        let code = e.as_database_error().and_then(|d| d.code()).unwrap();
        assert_eq!(code, "42501", "{sql}");
    }
}

/// AI helper (0080): every active studio person reads the studio's helper settings (the panel
/// needs the switch); only a holder of `settings.manage` writes them; clients read nothing and
/// nobody deletes the row.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assistant_settings_are_read_by_the_studio_and_written_by_settings_managers(pool: PgPool) {
    let w = world(pool).await;
    let studio = w.s.id.as_uuid();
    let insert = async |user: UserId| {
        with_user(&w.db.app, user, async |c| {
            sqlx::query(
                "insert into app.assistant_settings (studio_id, updated_by, updated_at) \
                 values ($1, $2, now())",
            )
            .bind(studio)
            .bind(user.as_uuid())
            .execute(c)
            .await
            .map(|r| r.rows_affected())
        })
        .await
    };
    let update = async |user: UserId| {
        with_user(&w.db.app, user, async |c| {
            sqlx::query("update app.assistant_settings set daily_messages = 5, updated_by = $1")
                .bind(user.as_uuid())
                .execute(c)
                .await
                .map(|r| r.rows_affected())
        })
        .await
    };
    let seen = async |user: UserId| {
        with_user(&w.db.app, user, async |c| {
            sqlx::query_scalar::<_, i64>("select count(*) from app.assistant_settings")
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    };

    // An artist (no settings.manage) and a client cannot create the row.
    assert_permission_denied(insert(w.artist).await, "artist insert");
    assert_permission_denied(insert(w.riya).await, "client insert");
    // The Admin can; the defaults are the design's.
    assert_eq!(insert(w.admin).await.unwrap(), 1);
    let defaults: (bool, i32, i64, Option<DateTime<Utc>>) = sqlx::query_as(
        "select enabled, daily_messages, monthly_tokens, warned_at from app.assistant_settings",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(defaults, (false, 100, 20_000_000, None));

    // Studio people read it; a client does not.
    assert_eq!(seen(w.admin).await, 1);
    assert_eq!(seen(w.artist).await, 1);
    assert_eq!(seen(w.riya).await, 0);

    // Only settings.manage changes it.
    assert_eq!(update(w.artist).await.unwrap(), 0);
    assert_eq!(update(w.riya).await.unwrap(), 0);
    assert_eq!(update(w.admin).await.unwrap(), 1);

    // Nobody deletes it through the app.
    let deleted = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query("delete from app.assistant_settings")
            .execute(c)
            .await
            .map(|r| r.rows_affected())
    })
    .await;
    assert_permission_denied(deleted, "admin delete");
}

/// AI helper (0081): a person counts and reads only their own usage; a holder of
/// `settings.manage` reads the studio's; the studio's monthly total and the once-a-month notice
/// go through definer functions that answer a number or a yes, never whose.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assistant_usage_is_each_persons_own(pool: PgPool) {
    let w = world(pool).await;
    let studio = w.s.id;
    let day = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    for (who, tokens) in [(w.artist, 100), (w.admin, 50)] {
        with_user(&w.db.app, who, async |c| {
            assert!(db::assistant::count_message(c, studio, who, day, 2).await?);
            db::assistant::add_tokens(c, studio, who, day, tokens).await
        })
        .await
        .unwrap();
    }
    let rows = async |user: UserId| {
        with_user(&w.db.app, user, async |c| {
            sqlx::query_scalar::<_, i64>("select count(*) from app.assistant_usage")
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    };
    assert_eq!(rows(w.artist).await, 1);
    assert_eq!(rows(w.admin).await, 2);
    assert_eq!(rows(w.riya).await, 0);

    // Nobody counts for someone else.
    let forged = with_user(&w.db.app, w.artist, async |c| {
        db::assistant::add_tokens(c, studio, w.admin, day, 1).await
    })
    .await;
    assert!(forged.is_err());

    // Everyone's tokens make the studio's month; the daily limit holds.
    let (total, third) = with_user(&w.db.app, w.artist, async |c| {
        let total = db::assistant::studio_tokens(c, day, day).await?;
        db::assistant::count_message(c, studio, w.artist, day, 2).await?;
        let third = db::assistant::count_message(c, studio, w.artist, day, 2).await?;
        Ok::<_, sqlx::Error>((total, third))
    })
    .await
    .unwrap();
    assert_eq!((total, third), (150, false));

    // The notice is claimed once per month, by anyone in the studio.
    sqlx::query("insert into app.assistant_settings (studio_id, enabled) values ($1, true)")
        .bind(studio.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let claim = async |user: UserId, month: DateTime<Utc>, now: DateTime<Utc>| {
        with_user(&w.db.app, user, async |c| {
            db::assistant::claim_warning(c, month, now).await
        })
        .await
        .unwrap()
    };
    let dec = Utc.with_ymd_and_hms(2026, 11, 30, 18, 30, 0).unwrap();
    let jan = Utc.with_ymd_and_hms(2026, 12, 31, 18, 30, 0).unwrap();
    assert!(claim(w.artist, dec, t0()).await);
    assert!(!claim(w.admin, dec, t0() + Duration::days(3)).await);
    assert!(claim(w.admin, jan, jan + Duration::hours(1)).await);
}

/// AI helper (0082): a change card is its maker's alone. Nobody else in the studio reads it or
/// changes it, and nobody stores one for someone else.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assistant_cards_are_their_makers(pool: PgPool) {
    let w = world(pool).await;
    let studio = w.s.id;
    let id = Uuid::now_v7();
    let lines = serde_json::json!([{ "n": 1, "tool": "send_plan", "args": {}, "text": "Send", "warning": null }]);
    with_user(&w.db.app, w.artist, async |c| {
        db::assistant::insert_card(
            c,
            studio,
            w.artist,
            id,
            &lines,
            t0(),
            t0() + Duration::minutes(30),
        )
        .await
    })
    .await
    .unwrap();
    let read = async |user: UserId| {
        with_user(&w.db.app, user, async |c| db::assistant::card(c, id).await)
            .await
            .unwrap()
    };
    let mine = read(w.artist).await.expect("the maker reads it");
    assert_eq!((mine.state.as_str(), mine.lines), ("open", lines.clone()));
    assert_eq!(read(w.admin).await, None);
    assert_eq!(read(w.riya).await, None);

    // Nobody else changes it, or stores one in someone else's name.
    let changed = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query("update app.assistant_cards set state = 'cancelled'")
            .execute(c)
            .await
            .map(|r| r.rows_affected())
    })
    .await
    .unwrap();
    assert_eq!(changed, 0);
    let forged = with_user(&w.db.app, w.admin, async |c| {
        db::assistant::insert_card(
            c,
            studio,
            w.artist,
            Uuid::now_v7(),
            &lines,
            t0(),
            t0() + Duration::minutes(30),
        )
        .await
    })
    .await;
    assert!(forged.is_err());
    let deleted = with_user(&w.db.app, w.artist, async |c| {
        sqlx::query("delete from app.assistant_cards")
            .execute(c)
            .await
    })
    .await;
    assert_permission_denied(deleted, "the maker deletes");
}

/// AI helper, Phase 3 (0121): a stored project draft is its maker's alone. Nobody else in the
/// studio reads it, changes it or marks it used, nobody stores one for someone else, and nobody
/// deletes one. Its maker rewrites what it holds (0130) only over the version they read, and never
/// once it has made a project.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assistant_drafts_are_their_makers(pool: PgPool) {
    let w = world(pool).await;
    let studio = w.s.id;
    let draft = db::assistant::Draft {
        id: Uuid::now_v7(),
        named: serde_json::json!({ "company": "Kestrel", "client_people": [{ "name": "Riya", "contact": "riya@kestrel.example" }] }),
        draft: serde_json::json!({ "name": "Spring film" }),
        notes: serde_json::json!([]),
        helper_fields: serde_json::json!(["name"]),
        created_at: t0(),
        expires_at: t0() + Duration::days(1),
        project_id: None,
        version: 1,
    };
    with_user(&w.db.app, w.artist, async |c| {
        db::assistant::insert_draft(c, studio, w.artist, &draft).await
    })
    .await
    .unwrap();
    let read = async |user: UserId| {
        with_user(&w.db.app, user, async |c| {
            db::assistant::draft(c, draft.id).await
        })
        .await
        .unwrap()
    };
    assert_eq!(
        read(w.artist).await,
        Some(draft.clone()),
        "the maker reads it"
    );
    assert_eq!(read(w.admin).await, None, "an Admin of the same studio");
    assert_eq!(read(w.riya).await, None, "a client");
    // A raw read sees no row either, whatever the filter.
    let seen: i64 = with_user(&w.db.app, w.admin, async |c| {
        sqlx::query_scalar("select count(*) from app.assistant_drafts where user_id = $1")
            .bind(w.artist.as_uuid())
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(seen, 0);

    // Nobody else marks it used, or stores one in someone else's name.
    let project = Uuid::now_v7();
    with_user(&w.db.app, w.admin, async |c| {
        db::assistant::set_draft_project(c, draft.id, project).await
    })
    .await
    .unwrap();
    assert_eq!(read(w.artist).await.unwrap().project_id, None);
    let forged = with_user(&w.db.app, w.admin, async |c| {
        db::assistant::insert_draft(
            c,
            studio,
            w.artist,
            &db::assistant::Draft {
                id: Uuid::now_v7(),
                ..draft.clone()
            },
        )
        .await
    })
    .await;
    assert!(forged.is_err());

    // Nobody else writes it, whatever version they name.
    let write = async |user: UserId, version: i32, name: &str| {
        let next = db::assistant::Draft {
            draft: serde_json::json!({ "name": name }),
            version,
            ..draft.clone()
        };
        with_user(&w.db.app, user, async |c| {
            db::assistant::update_draft(c, &next).await
        })
        .await
        .unwrap()
    };
    assert_eq!(write(w.admin, 1, "Not theirs").await, None);
    assert_eq!(write(w.riya, 1, "Not theirs").await, None);
    let locked = with_user(&w.db.app, w.admin, async |c| {
        db::assistant::lock_draft(c, draft.id).await
    })
    .await
    .unwrap();
    assert_eq!(locked, None, "an Admin of the same studio");
    assert_eq!(read(w.artist).await, Some(draft.clone()));
    // The maker does, over the version they read: the second writer of the same one is refused.
    assert_eq!(write(w.artist, 1, "Autumn film").await, Some(2));
    assert_eq!(write(w.artist, 1, "Too late").await, None);
    let now = read(w.artist).await.unwrap();
    assert_eq!(
        (now.version, now.draft["name"].as_str()),
        (2, Some("Autumn film"))
    );
    let moved = with_user(&w.db.app, w.artist, async |c| {
        sqlx::query("update app.assistant_drafts set user_id = $1")
            .bind(w.admin.as_uuid())
            .execute(c)
            .await
    })
    .await;
    assert_permission_denied(moved, "the maker gives it away");

    // The maker marks it once; from then on it is never rewritten, and nobody deletes it.
    let marked = with_user(&w.db.app, w.artist, async |c| {
        let first = db::assistant::set_draft_project(c, draft.id, project).await?;
        let second = db::assistant::set_draft_project(c, draft.id, Uuid::now_v7()).await?;
        Ok::<_, sqlx::Error>((first, second))
    })
    .await
    .unwrap();
    assert_eq!(marked, (true, false), "one draft, one project");
    assert_eq!(read(w.artist).await.unwrap().project_id, Some(project));
    assert_eq!(write(w.artist, 2, "After Create").await, None);
    let deleted = with_user(&w.db.app, w.artist, async |c| {
        sqlx::query("delete from app.assistant_drafts")
            .execute(c)
            .await
    })
    .await;
    assert_permission_denied(deleted, "the maker deletes");
}
