//! S1 fixtures: a small studio with one project, its review milestone and a shared version,
//! studio people (Admin, Lead, an assigned Artist) and client people (two who can send and
//! approve, one in Los Angeles, and a viewer who can do neither). Everyone with a phone has
//! seen the WhatsApp notice. The engine runs as `xp_notifier` with the fake senders.

#![allow(dead_code)]

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::testing::{NewFile, NewVersion, StudioFixture, TestDb};
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{MilestoneId, ProjectId, RoleId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use notify::config::NotifierConfig;
use notify::deliver::{DeliverReport, deliver_once};
use notify::fanout::{FanoutReport, fanout_once};
use notify::senders::Senders;
use providers::{CaptureEmail, FakeWhatsApp};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

/// Tue 1 Dec 2026, 09:00 IST (03:30 UTC; 19:30 the evening before in Los Angeles).
pub fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 3, 30, 0).unwrap()
}

pub fn mins(m: i64) -> DateTime<Utc> {
    t0() + Duration::minutes(m)
}

pub fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, day).unwrap()
}

pub const ORIGIN: &str = "http://localhost:5173";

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
const CLIENT_VIEWER: &[Cap] = &[Cap::ProjectView, Cap::VersionViewShared];
const ARTIST: &[Cap] = &[
    Cap::ProjectView,
    Cap::VersionViewInternal,
    Cap::CommentCreate,
    Cap::PeopleViewArtistNames,
];

pub struct World {
    pub db: TestDb,
    pub s: StudioFixture,
    pub notifier: PgPool,
    pub project: ProjectId,
    pub milestone: MilestoneId,
    pub slot: Uuid,
    pub item: Uuid,
    /// Shared as client version 3, feedback due Fri 4 Dec.
    pub version: Uuid,
    pub admin: UserId,
    pub lead: UserId,
    pub artist: UserId,
    pub riya: UserId,
    /// A client lead in Los Angeles.
    pub lou: UserId,
    pub viewer: UserId,
    pub client_lead_role: RoleId,
    pub company: domain::ids::ClientCompanyId,
    pub cfg: NotifierConfig,
    pub email: CaptureEmail,
    pub wa: FakeWhatsApp,
    pub senders: Senders,
}

pub async fn set_phone(w: &World, user: UserId, phone: &str, informed: bool) {
    sqlx::query("update app.users set phone = $2 where id = $1")
        .bind(user.as_uuid())
        .bind(phone)
        .execute(&w.db.admin)
        .await
        .unwrap();
    if informed {
        sqlx::query(
            "insert into app.notify_profiles (user_id, studio_id, whatsapp_informed_at) \
             values ($1, $2, $3) on conflict (user_id) do update \
             set whatsapp_informed_at = excluded.whatsapp_informed_at",
        )
        .bind(user.as_uuid())
        .bind(w.s.id.as_uuid())
        .bind(t0() - Duration::days(1))
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
}

pub async fn set_tz(w: &World, user: UserId, tz: &str) {
    sqlx::query(
        "insert into app.notify_profiles (user_id, studio_id, time_zone, time_zone_source) \
         values ($1, $2, $3, 'browser') on conflict (user_id) do update \
         set time_zone = excluded.time_zone, time_zone_source = 'browser'",
    )
    .bind(user.as_uuid())
    .bind(w.s.id.as_uuid())
    .bind(tz)
    .execute(&w.db.admin)
    .await
    .unwrap();
}

pub async fn mute(w: &World, user: UserId, category: &str, channel: &str) {
    sqlx::query(
        "insert into app.notify_prefs (user_id, studio_id, category, channel, enabled) \
         values ($1, $2, $3, $4, false)",
    )
    .bind(user.as_uuid())
    .bind(w.s.id.as_uuid())
    .bind(category)
    .bind(channel)
    .execute(&w.db.admin)
    .await
    .unwrap();
}

pub async fn world(pool: PgPool) -> World {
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
    let viewer_role = s
        .role(Side::Client, "Viewer", None, CLIENT_VIEWER)
        .await
        .unwrap();

    let company = s.client_company("Kestrel").await.unwrap();
    let project = s.project(company, "KES", "Kestrel film").await.unwrap();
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
    let artist = s
        .staff("Arjun Artist", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    s.assign(project, artist).await.unwrap();
    sqlx::query(
        "insert into app.milestone_assignees (studio_id, project_id, milestone_id, user_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(s.id.as_uuid())
    .bind(project.as_uuid())
    .bind(milestone.as_uuid())
    .bind(artist.as_uuid())
    .execute(&db.admin)
    .await
    .unwrap();

    let riya = s
        .client(company, "Riya Rao", "riya@kestrel.com")
        .await
        .unwrap();
    let lou = s
        .client(company, "Lou Lane", "lou@kestrel.com")
        .await
        .unwrap();
    let viewer = s
        .client(company, "Vic Viewer", "vic@kestrel.com")
        .await
        .unwrap();
    for (u, r) in [
        (riya, client_lead_role),
        (lou, client_lead_role),
        (viewer, viewer_role),
    ] {
        s.member(project, u, Some(r), db::testing::MemberStatus::Active)
            .await
            .unwrap();
    }

    let slot = s.slot(milestone, 1, "Hero shot", lead).await.unwrap();
    let file = s
        .file(NewFile::ready(project, "review", "hero.mp4", lead))
        .await
        .unwrap();
    let version = s
        .version(NewVersion {
            shared_as: Some(3),
            items: &[(slot, file)],
            ..NewVersion::internal(milestone, 4, lead)
        })
        .await
        .unwrap();
    s.set_feedback_due(version, d(12, 4)).await.unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(version)
        .fetch_one(&db.admin)
        .await
        .unwrap();

    let notifier = db.notifier_pool().await.unwrap();
    let email = CaptureEmail::new();
    let wa = FakeWhatsApp::new();
    let senders = Senders::fakes(&email, &wa);
    let w = World {
        db,
        s,
        notifier,
        project,
        milestone,
        slot,
        item,
        version,
        admin,
        lead,
        artist,
        riya,
        lou,
        viewer,
        client_lead_role,
        company,
        cfg: NotifierConfig::for_tests(ORIGIN),
        email,
        wa,
        senders,
    };
    set_phone(&w, w.admin, "+919800000001", true).await;
    set_phone(&w, w.lead, "+919800000002", true).await;
    set_phone(&w, w.artist, "+919800000003", true).await;
    set_phone(&w, w.riya, "+919800000010", true).await;
    set_phone(&w, w.lou, "+13105550100", true).await;
    set_tz(&w, w.lou, "America/Los_Angeles").await;
    w
}

/// An audit row written as `actor` (the producer trigger copies catalogue actions into the
/// outbox in the same transaction).
pub async fn audit(
    w: &World,
    actor: UserId,
    action: &str,
    target_type: &str,
    target_id: Uuid,
    data: Value,
    at: DateTime<Utc>,
) {
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at) \
         values ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(w.s.id.as_uuid())
    .bind(actor.as_uuid())
    .bind(action)
    .bind(target_type)
    .bind(target_id)
    .bind(data)
    .bind(at)
    .execute(&w.db.admin)
    .await
    .unwrap();
}

/// The Lead shares the world's version (as the share writes its audit row).
pub async fn share(w: &World, at: DateTime<Utc>) {
    audit(
        w,
        w.lead,
        "version.shared",
        "version",
        w.version,
        json!({
            "project": w.project, "milestone": w.milestone,
            "before": {"visibility": "internal", "client_number": null},
            "after": {"visibility": "shared", "client_number": 3},
        }),
        at,
    )
    .await;
}

/// When a change of who does what, made at `at`, is told: it waits 30 seconds for an Undo.
pub fn settled(at: DateTime<Utc>) -> DateTime<Utc> {
    at + Duration::seconds(domain::notify::undo::HOLD_SECS)
}

pub async fn fanout(w: &World, now: DateTime<Utc>) -> FanoutReport {
    fanout_once(&w.notifier, &w.cfg, now, 50).await.unwrap()
}

pub async fn deliver(w: &World, now: DateTime<Utc>) -> DeliverReport {
    deliver_once(&w.notifier, &w.senders, &w.cfg, now, 20)
        .await
        .unwrap()
}

/// One send, as stored.
#[derive(Debug, Clone)]
pub struct SendView {
    pub id: Uuid,
    pub user: UserId,
    pub event: String,
    pub channel: String,
    pub status: String,
    pub skip_reason: Option<String>,
    pub cancel_reason: Option<String>,
    pub send_after: DateTime<Utc>,
    pub batch_count: i32,
    pub has_payload: bool,
    pub fallback_of: Option<Uuid>,
    pub attempts: i32,
    pub last_error: Option<String>,
    pub provider_message_id: Option<String>,
    pub notice: Option<Uuid>,
}

pub async fn sends(w: &World) -> Vec<SendView> {
    type Row = (
        Uuid,
        Uuid,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        DateTime<Utc>,
        i32,
        bool,
        Option<Uuid>,
        i32,
        Option<String>,
        Option<String>,
        Option<Uuid>,
    );
    let rows: Vec<Row> = sqlx::query_as(
        "select id, user_id, event, channel, status, skip_reason, cancel_reason, send_after, \
                batch_count, payload is not null, fallback_of, attempts, last_error, \
                provider_message_id, notice_id \
         from app.notify_sends order by created_at, id",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    rows.into_iter()
        .map(|r| SendView {
            id: r.0,
            user: UserId(r.1),
            event: r.2,
            channel: r.3,
            status: r.4,
            skip_reason: r.5,
            cancel_reason: r.6,
            send_after: r.7,
            batch_count: r.8,
            has_payload: r.9,
            fallback_of: r.10,
            attempts: r.11,
            last_error: r.12,
            provider_message_id: r.13,
            notice: r.14,
        })
        .collect()
}

pub fn of(all: &[SendView], user: UserId, channel: &str) -> Vec<SendView> {
    all.iter()
        .filter(|s| s.user == user && s.channel == channel)
        .cloned()
        .collect()
}

/// (id, user, event, title, body, target, batch_key)
pub type NoticeRow = (Uuid, Uuid, String, String, String, String, Option<String>);

pub async fn notices(w: &World) -> Vec<NoticeRow> {
    sqlx::query_as(
        "select id, user_id, event, title, body, target, batch_key from app.notifications \
         order by created_at, id",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap()
}

pub fn notices_of(all: &[NoticeRow], user: UserId) -> Vec<NoticeRow> {
    all.iter()
        .filter(|n| n.1 == user.as_uuid())
        .cloned()
        .collect()
}

pub async fn outbox_status(w: &World) -> Vec<(String, String)> {
    sqlx::query_as("select action, status from app.notify_outbox order by created_at, id")
        .fetch_all(&w.db.admin)
        .await
        .unwrap()
}

/// A sent client comment `#number` on the world's item in `round`.
pub async fn sent_comment(w: &World, round: Uuid, number: i32) -> Uuid {
    w.s.comment(db::testing::NewComment::sent(w.item, w.riya, round, number))
        .await
        .unwrap()
}
