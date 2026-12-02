//! Plan 7 F: the notification schema of 0028 — the outbox producer triggers, the roles'
//! reach (xp_notifier, xp_app), the definer functions and the capability grants.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::audit::{AuditEntry, record};
use db::notices::{self, ConsentSource, TimeZoneSource};
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{MilestoneId, NoticeId, ProjectId, UserId};
use domain::notify::catalogue::{AUDIT_ACTIONS, Category, Channel};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap()
}

fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, day).unwrap()
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    lena: UserId,
    riya: UserId,
    project: ProjectId,
    milestone: MilestoneId,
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
    let client_role = s
        .role(
            Side::Client,
            "Client lead",
            None,
            &[Cap::ProjectView, Cap::FeedbackSend],
        )
        .await
        .unwrap();
    let lead = s
        .staff("Asha Lead", "asha@xperie.nz", lead_role)
        .await
        .unwrap();
    let lena = s.staff("Lena", "lena@xperie.nz", lead_role).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let project = s.project(company, "KES", "Kestrel film").await.unwrap();
    s.member(project, riya, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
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
    World {
        db,
        s,
        lead,
        lena,
        riya,
        project,
        milestone,
    }
}

fn entry(
    actor: UserId,
    action: &'static str,
    target_type: &'static str,
    target: Option<Uuid>,
    data: Value,
) -> AuditEntry {
    AuditEntry {
        actor: Some(actor),
        preview_of: None,
        action,
        target_type,
        target_id: target,
        data,
        at: t0(),
    }
}

async fn outbox(
    w: &World,
) -> Vec<(
    String,
    String,
    Option<Uuid>,
    Option<Uuid>,
    Value,
    DateTime<Utc>,
)> {
    sqlx::query_as(
        "select source, action, project_id, actor_id, data, at from app.notify_outbox order by created_at, id",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap()
}

#[derive(Debug)]
struct Rollback;
impl From<sqlx::Error> for Rollback {
    fn from(e: sqlx::Error) -> Self {
        panic!("{e}")
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn outbox_row_only_when_committed(pool: PgPool) {
    let w = world(pool).await;
    // Rolled back: no row.
    let r: Result<(), Rollback> = with_user(&w.db.app, w.lead, async |c| {
        record(
            c,
            entry(
                w.lead,
                "version.shared",
                "version",
                Some(Uuid::now_v7()),
                json!({"project": w.project}),
            ),
        )
        .await?;
        Err(Rollback)
    })
    .await;
    assert!(r.is_err());
    assert!(
        outbox(&w).await.is_empty(),
        "a rolled-back change is never announced"
    );

    // Committed: one row, project from data.project, the business instant.
    with_user(&w.db.app, w.lead, async |c| {
        record(
            c,
            entry(
                w.lead,
                "version.shared",
                "version",
                Some(Uuid::now_v7()),
                json!({"project": w.project}),
            ),
        )
        .await
    })
    .await
    .unwrap();
    // studio_note.posted: project from target_id (target type project), Plan 6 data shape.
    let note = Uuid::now_v7();
    with_user(&w.db.app, w.lead, async |c| {
        record(
            c,
            entry(
                w.lead,
                "studio_note.posted",
                "project",
                Some(w.project.as_uuid()),
                json!({"cleared": false, "send_to_client": true, "note_id": note}),
            ),
        )
        .await
    })
    .await
    .unwrap();
    // Not a catalogue action: nothing.
    with_user(&w.db.app, w.lead, async |c| {
        record(
            c,
            entry(
                w.lead,
                "comment.created",
                "comment",
                None,
                json!({"project": w.project}),
            ),
        )
        .await
    })
    .await
    .unwrap();

    let rows = outbox(&w).await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0].0, "audit");
    assert_eq!(rows[0].1, "version.shared");
    assert_eq!(rows[0].2, Some(w.project.as_uuid()));
    assert_eq!(rows[0].3, Some(w.lead.as_uuid()));
    assert_eq!(rows[0].5, t0());
    assert_eq!(rows[1].1, "studio_note.posted");
    assert_eq!(rows[1].2, Some(w.project.as_uuid()));
    assert_eq!(rows[1].4["note_id"], json!(note));

    // A history row is copied whole (kind, facts, actor side, on-behalf, subject).
    let record_id =
        w.s.on_behalf(
            w.project,
            "plan_confirmation",
            Uuid::now_v7(),
            "call",
            d(11, 30),
            "Agreed on the call",
            w.lead,
        )
        .await
        .unwrap();
    let subject: Uuid =
        sqlx::query_scalar("select subject_id from app.on_behalf_records where id = $1")
            .bind(record_id)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    let _ = subject;
    let hist =
        w.s.history_row(
            w.project,
            "finals_released",
            "studio",
            Some(w.lead),
            None,
            Uuid::now_v7(),
            d(12, 1),
            json!({"label": "Final 1"}),
        )
        .await
        .unwrap();
    let (source, source_id, action, project, actor_side, data): (
        String,
        Option<String>,
        String,
        Option<Uuid>,
        Option<String>,
        Value,
    ) = sqlx::query_as(
        "select source, source_id, action, project_id, actor_side, data from app.notify_outbox \
             where source = 'history'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(source, "history");
    assert_eq!(source_id, Some(hist.to_string()));
    assert_eq!(action, "finals_released");
    assert_eq!(project, Some(w.project.as_uuid()));
    assert_eq!(actor_side.as_deref(), Some("studio"));
    assert_eq!(data, json!({"label": "Final 1"}));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn trigger_never_blocks_odd_data(pool: PgPool) {
    let w = world(pool).await;
    for data in [
        json!({"project": "x"}),
        json!({}),
        json!([1, 2]),
        json!("text"),
        json!({"project": 12, "on_behalf": "nope"}),
        json!({"project": null, "on_behalf": {"id": "not-a-uuid"}}),
    ] {
        with_user(&w.db.app, w.lead, async |c| {
            record(c, entry(w.lead, "round.sent", "round", None, data.clone())).await
        })
        .await
        .unwrap_or_else(|e| panic!("{data}: {e}"));
    }
    let rows: Vec<(Option<Uuid>, Option<Uuid>)> =
        sqlx::query_as("select project_id, on_behalf_id from app.notify_outbox")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(rows.len(), 6);
    assert!(rows.iter().all(|r| *r == (None, None)));
    // A recorded decision's on-behalf id is copied when it is a uuid.
    let ob = Uuid::now_v7();
    with_user(&w.db.app, w.lead, async |c| {
        record(
            c,
            entry(
                w.lead,
                "plan.confirmed",
                "project",
                Some(w.project.as_uuid()),
                json!({"on_behalf": {"id": ob, "via": "call"}}),
            ),
        )
        .await
    })
    .await
    .unwrap();
    let copied: Option<Uuid> = sqlx::query_scalar(
        "select on_behalf_id from app.notify_outbox where action = 'plan.confirmed'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(copied, Some(ob));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn catalogue_actions_match_trigger_list(pool: PgPool) {
    let mut sql: Vec<String> = sqlx::query_scalar("select unnest(app.notify_audit_actions())")
        .fetch_all(&pool)
        .await
        .unwrap();
    sql.sort();
    let mut rust: Vec<String> = AUDIT_ACTIONS.iter().map(|s| s.to_string()).collect();
    rust.sort();
    assert_eq!(sql, rust);
}

async fn notice(w: &World, user: UserId, title: &str, at: DateTime<Utc>) -> Uuid {
    sqlx::query_scalar(
        "insert into app.notifications (studio_id, user_id, event, category, project_id, title, target, created_at) \
         values ($1, $2, 'review_ready', 'reviews', $3, $4, '/projects/x', $5) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(user.as_uuid())
    .bind(w.project.as_uuid())
    .bind(title)
    .bind(at)
    .fetch_one(&w.db.admin)
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn xp_notifier_cannot_read_sessions_or_drafts(pool: PgPool) {
    let w = world(pool).await;
    let notifier = w.db.notifier_pool().await.unwrap();
    for table in [
        "sessions",
        "otp_challenges",
        "otp_send_log",
        "invitations",
        "jobs",
        "live_events",
    ] {
        let err = sqlx::query(&format!("select 1 from app.{table} limit 1"))
            .execute(&notifier)
            .await
            .expect_err(table);
        assert_eq!(
            err.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501"),
            "{table}: {err}"
        );
    }
    // It may ask who has a live invitation (the daily summary's "not signed in yet", 0044), never
    // where one was sent.
    let columns: String = sqlx::query_scalar(
        "select pg_get_function_result('app.live_client_invitations(uuid[])'::regprocedure)",
    )
    .fetch_one(&notifier)
    .await
    .unwrap();
    assert!(!columns.contains("identifier"), "{columns}");
    sqlx::query("select * from app.live_client_invitations('{}'::uuid[])")
        .execute(&notifier)
        .await
        .unwrap();
    // Business tables are read-only for it.
    let err = sqlx::query("update app.projects set name = 'x'")
        .execute(&notifier)
        .await
        .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("42501")
    );

    // Comments: a client draft and a logged comment are invisible; sent and studio ones are not.
    let slot = w.s.slot(w.milestone, 0, "Hero", w.lead).await.unwrap();
    let file =
        w.s.file(NewFile::ready(w.project, "review", "hero.mp4", w.lead))
            .await
            .unwrap();
    let items = [(slot, file)];
    let version =
        w.s.version(NewVersion {
            shared_as: Some(1),
            items: &items,
            ..NewVersion::internal(w.milestone, 1, w.lead)
        })
        .await
        .unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(version)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let draft = w.s.comment(NewComment::draft(item, w.riya)).await.unwrap();
    let logged =
        w.s.logged_comment(item, w.lead, "Client said: darker")
            .await
            .unwrap();
    let studio = w.s.comment(NewComment::studio(item, w.lead)).await.unwrap();
    let round = w.s.round(version, 1, w.riya, false, None).await.unwrap();
    let sent =
        w.s.comment(NewComment::sent(item, w.riya, round, 1))
            .await
            .unwrap();
    let mut seen: Vec<Uuid> = sqlx::query_scalar("select id from app.comments order by id")
        .fetch_all(&notifier)
        .await
        .unwrap();
    seen.sort();
    let mut expected = vec![studio, sent];
    expected.sort();
    assert_eq!(seen, expected);
    assert!(!seen.contains(&draft) && !seen.contains(&logged));

    // It reads people, roles and audit rows, and writes notification tables.
    let n: i64 = sqlx::query_scalar("select count(*) from app.users")
        .fetch_one(&notifier)
        .await
        .unwrap();
    assert_eq!(n, 3);
    sqlx::query("select count(*) from app.audit_events")
        .execute(&notifier)
        .await
        .unwrap();
    notice(&w, w.lena, "x", t0()).await;
    let n = sqlx::query("update app.notifications set read_at = now()")
        .execute(&notifier)
        .await
        .unwrap()
        .rows_affected();
    assert_eq!(n, 1);
    // Prune is a function, not a table right.
    let pruned: i32 = sqlx::query_scalar("select app.live_prune(now() + interval '1 day')")
        .fetch_one(&notifier)
        .await
        .unwrap();
    assert!(pruned > 0, "fixture writes left hints");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn xp_app_sees_only_own_notices_and_prefs(pool: PgPool) {
    let w = world(pool).await;
    let mine = notice(&w, w.lead, "Mine", t0()).await;
    let mine2 = notice(
        &w,
        w.lead,
        "Mine later",
        t0() + chrono::Duration::minutes(1),
    )
    .await;
    let theirs = notice(&w, w.lena, "Theirs", t0()).await;

    let (page, unread) = with_user(&w.db.app, w.lead, async |c| {
        let page = notices::page(c, None, 10, None, false).await?;
        let unread = notices::unread_count(c, false).await?;
        Ok::<_, sqlx::Error>((page, unread))
    })
    .await
    .unwrap();
    assert_eq!(
        page.iter().map(|n| n.id.as_uuid()).collect::<Vec<_>>(),
        vec![mine2, mine]
    );
    assert_eq!(unread, 2);
    // Keyset paging.
    let next = with_user(&w.db.app, w.lead, async |c| {
        notices::page(c, Some(NoticeId(mine2)), 10, Some(Category::Reviews), false).await
    })
    .await
    .unwrap();
    assert_eq!(
        next.iter().map(|n| n.id.as_uuid()).collect::<Vec<_>>(),
        vec![mine]
    );

    // Marking someone else's notice read changes nothing.
    let n = with_user(&w.db.app, w.lead, async |c| {
        notices::mark_read(c, Some(&[NoticeId(theirs)]), t0()).await
    })
    .await
    .unwrap();
    assert_eq!(n, 0);
    let n = with_user(&w.db.app, w.lead, async |c| {
        notices::mark_read(c, None, t0()).await
    })
    .await
    .unwrap();
    assert_eq!(n, 2);
    let theirs_read: Option<DateTime<Utc>> =
        sqlx::query_scalar("select read_at from app.notifications where id = $1")
            .bind(theirs)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(theirs_read, None);
    // Only read_at is writable.
    let err = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query("update app.notifications set title = 'x' where id = $1")
            .bind(mine)
            .execute(c)
            .await
    })
    .await
    .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("42501")
    );

    // The link target of another person's notice: path and project, not mine.
    let t = with_user(&w.db.app, w.lead, async |c| {
        notices::link_target(c, NoticeId(theirs)).await
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(t.path, "/projects/x");
    assert_eq!(t.project, Some(w.project));
    assert!(!t.mine);
    // A client of the studio sees the same target (the API then checks project access).
    let none = with_user(&w.db.app, w.riya, async |c| {
        notices::link_target(c, NoticeId(Uuid::now_v7())).await
    })
    .await
    .unwrap();
    assert_eq!(none, None);

    // Preferences: own rows only.
    with_user(&w.db.app, w.lead, async |c| {
        notices::set_pref(c, Category::Reviews, Channel::Email, false).await?;
        notices::set_pref(c, Category::Reviews, Channel::Email, false).await
    })
    .await
    .unwrap();
    let lead_prefs = with_user(&w.db.app, w.lead, async |c| notices::prefs(c).await)
        .await
        .unwrap();
    assert_eq!(lead_prefs, vec![(Category::Reviews, Channel::Email, false)]);
    let lena_prefs = with_user(&w.db.app, w.lena, async |c| notices::prefs(c).await)
        .await
        .unwrap();
    assert!(lena_prefs.is_empty());

    // Profile: time zone, WhatsApp switch with consent history, informed once.
    with_user(&w.db.app, w.riya, async |c| {
        notices::set_time_zone(c, "America/Los_Angeles", TimeZoneSource::Browser).await?;
        assert!(notices::mark_informed(c, t0()).await?);
        assert!(!notices::mark_informed(c, t0()).await?);
        assert!(notices::set_whatsapp(c, false, ConsentSource::Portal, t0()).await?);
        assert!(!notices::set_whatsapp(c, false, ConsentSource::Portal, t0()).await?);
        assert!(notices::set_whatsapp(c, true, ConsentSource::Portal, t0()).await?);
        Ok::<_, sqlx::Error>(())
    })
    .await
    .unwrap();
    let p = with_user(&w.db.app, w.riya, async |c| notices::profile(c).await)
        .await
        .unwrap();
    assert_eq!(p.time_zone.as_deref(), Some("America/Los_Angeles"));
    assert_eq!(p.time_zone_source, Some(TimeZoneSource::Browser));
    assert_eq!(p.whatsapp_informed_at, Some(t0()));
    assert_eq!(p.whatsapp_opted_out_at, None);
    let consent: Vec<String> = sqlx::query_scalar(
        "select event from app.whatsapp_consent where user_id = $1 order by created_at, id",
    )
    .bind(w.riya.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(consent, vec!["informed", "opted_out", "opted_in"]);
    // The client cannot forge a STOP or suppress itself.
    let err = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query(
            "insert into app.whatsapp_consent (studio_id, user_id, event, source, at) \
             values (app.current_studio_id(), app.current_user_id(), 'stop_received', 'whatsapp_reply', now())",
        )
        .execute(c)
        .await
    })
    .await
    .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("42501")
    );
    let err = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query("update app.notify_profiles set email_suppressed_at = now() where user_id = app.current_user_id()")
            .execute(c)
            .await
    })
    .await
    .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("42501")
    );
    // Consent history is append-only, even for one's own rows.
    let err = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query("delete from app.whatsapp_consent")
            .execute(c)
            .await
    })
    .await
    .unwrap_err();
    assert!(err.as_database_error().is_some());

    // The outbox, live hints and provider events are not tables for xp_app.
    for table in ["notify_outbox", "live_events", "notify_provider_events"] {
        let err = with_user(&w.db.app, w.lead, async |c| {
            sqlx::query(&format!("select 1 from app.{table}"))
                .execute(c)
                .await
        })
        .await
        .unwrap_err();
        assert_eq!(
            err.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("42501"),
            "{table}"
        );
    }
    // Studio people read send metadata (never payload); clients read none.
    let err = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query("select payload from app.notify_sends")
            .execute(c)
            .await
    })
    .await
    .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("42501")
    );
    sqlx::query(
        "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, send_after, payload) \
         values ($1, 'review_ready', $2, 'email', 'k1', 'queued', now(), '{}')",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.riya.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let studio_sees: i64 = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query_scalar("select count(*) from app.notify_sends")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    let client_sees: i64 = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query_scalar("select count(*) from app.notify_sends")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!((studio_sees, client_sees), (1, 0));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn test_message_is_rate_limited(pool: PgPool) {
    let w = world(pool).await;
    for i in 0..3 {
        let ok = with_user(&w.db.app, w.riya, async |c| {
            notices::enqueue_test(c, t0() + chrono::Duration::minutes(i)).await
        })
        .await
        .unwrap();
        assert!(ok, "test {i}");
    }
    let fourth = with_user(&w.db.app, w.riya, async |c| {
        notices::enqueue_test(c, t0() + chrono::Duration::minutes(10)).await
    })
    .await
    .unwrap();
    assert!(!fourth);
    let later = with_user(&w.db.app, w.riya, async |c| {
        notices::enqueue_test(c, t0() + chrono::Duration::minutes(61)).await
    })
    .await
    .unwrap();
    assert!(later, "an hour later");
    let rows: Vec<Value> =
        sqlx::query_scalar("select data from app.notify_outbox where source = 'test'")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0]["user"], json!(w.riya));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn webhook_functions_apply_events(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.users set phone = '+919876543210' where id = $1")
        .bind(w.riya.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let send = |key: &'static str,
                channel: &'static str,
                status: &'static str,
                provider: Option<&'static str>| {
        let admin = w.db.admin.clone();
        let studio = w.s.id.as_uuid();
        let riya = w.riya.as_uuid();
        async move {
            sqlx::query_scalar::<_, Uuid>(
                "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, status, send_after, provider_message_id, payload) \
                 values ($1, 'review_ready', $2, $3, $4, $5, now(), $6, case when $5 in ('held', 'queued') then '{}'::jsonb end) returning id",
            )
            .bind(studio)
            .bind(riya)
            .bind(channel)
            .bind(key)
            .bind(status)
            .bind(provider)
            .fetch_one(&admin)
            .await
            .unwrap()
        }
    };
    let sent_wa = send("a", "whatsapp", "sent", Some("wamid.1")).await;
    let queued_wa = send("b", "whatsapp", "queued", None).await;
    let queued_mail = send("c", "email", "queued", None).await;
    let sent_mail = send("d", "email", "sent", Some("ses-1")).await;

    let status = |id: Uuid| {
        let admin = w.db.admin.clone();
        async move {
            sqlx::query_as::<_, (String, Option<String>)>(
                "select status, skip_reason from app.notify_sends where id = $1",
            )
            .bind(id)
            .fetch_one(&admin)
            .await
            .unwrap()
        }
    };
    let apply = |provider: &'static str,
                 id: Option<&'static str>,
                 kind: &'static str,
                 code: Option<&'static str>,
                 data: Value| {
        let app = w.db.app.clone();
        async move {
            let mut c = app.acquire().await.unwrap();
            sqlx::query_scalar::<_, bool>(
                "select app.notify_apply_provider_event($1, $2, $3, $4, $5, $6)",
            )
            .bind(provider)
            .bind(id)
            .bind(kind)
            .bind(code)
            .bind(t0())
            .bind(data)
            .fetch_one(&mut *c)
            .await
            .unwrap()
        }
    };
    // Delivery and failure by provider message id; 131026 marks the number unreachable.
    assert!(apply("ses", Some("ses-1"), "delivery", None, json!({})).await);
    assert_eq!(status(sent_mail).await.0, "delivered");
    assert!(apply("meta", Some("wamid.1"), "failed", Some("131026"), json!({})).await);
    assert_eq!(status(sent_wa).await.0, "failed");
    let unreachable: Option<String> = sqlx::query_scalar(
        "select whatsapp_unreachable_phone from app.notify_profiles where user_id = $1",
    )
    .bind(w.riya.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(unreachable.as_deref(), Some("+919876543210"));
    assert!(!apply("meta", Some("wamid.unknown"), "delivered", None, json!({})).await);

    // Inbound text: one outbox row per message id, with the matched user.
    let data = json!({"from": "+919876543210", "text": "Looks good"});
    assert!(apply("meta", Some("wamid.in1"), "inbound", None, data.clone()).await);
    assert!(
        !apply("meta", Some("wamid.in1"), "inbound", None, data).await,
        "Meta retries are deduped"
    );
    let inbound: Value =
        sqlx::query_scalar("select data from app.notify_outbox where source = 'inbound'")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(inbound["text"], "Looks good");
    assert_eq!(inbound["users"], json!([w.riya]));

    // STOP: opted out, consent row, pending WhatsApp sends skipped (email untouched).
    let mut c = w.db.app.acquire().await.unwrap();
    let n: i32 =
        sqlx::query_scalar("select app.notify_whatsapp_event('+919876543210', 'stop', $1)")
            .bind(t0())
            .fetch_one(&mut *c)
            .await
            .unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        status(queued_wa).await,
        ("skipped".into(), Some("opted_out".into()))
    );
    assert_eq!(status(queued_mail).await.0, "queued");
    let consent: String =
        sqlx::query_scalar("select event from app.whatsapp_consent where user_id = $1")
            .bind(w.riya.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(consent, "stop_received");

    // A bounce suppresses the address and skips queued email.
    let n: i32 =
        sqlx::query_scalar("select app.notify_set_suppressed('RIYA@kestrel.com', 'bounce', $1)")
            .bind(t0())
            .fetch_one(&mut *c)
            .await
            .unwrap();
    assert_eq!(n, 1);
    assert_eq!(
        status(queued_mail).await,
        ("skipped".into(), Some("suppressed".into()))
    );

    // One-click unsubscribe; recorded_for_you keeps one working channel (0029 answers why).
    let unsub = async |c: &mut sqlx::PgConnection, cat: &str, ch: &str| -> String {
        sqlx::query_scalar("select app.notify_unsubscribe($1, $2, $3)")
            .bind(w.riya.as_uuid())
            .bind(cat)
            .bind(ch)
            .fetch_one(c)
            .await
            .unwrap()
    };
    assert_eq!(unsub(&mut *c, "reviews", "email").await, "ok");
    // Riya's address bounced and she replied STOP above: neither channel can reach her, so
    // neither switch of "recorded for you" can be stopped (P-7, the settings page's rule).
    for ch in ["whatsapp", "email"] {
        assert_eq!(
            unsub(&mut *c, "recorded_for_you", ch).await,
            "last_channel",
            "{ch}"
        );
    }
    assert_eq!(
        unsub(&mut *c, "admin_alerts", "email").await,
        "not_found",
        "alerts cannot be muted"
    );
    assert_eq!(unsub(&mut *c, "nonsense", "email").await, "not_found");

    // The worker may not call webhook functions.
    let worker = w.db.worker_pool().await.unwrap();
    let err = sqlx::query("select app.notify_set_suppressed('a@b.c', 'bounce', now())")
        .execute(&worker)
        .await
        .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("42501")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn alerts_from_every_role_dedupe(pool: PgPool) {
    let w = world(pool).await;
    let raise = |pool: PgPool, key: &'static str, at: DateTime<Utc>| async move {
        sqlx::query_scalar::<_, bool>(
            "select app.notify_raise_alert(null, 'backup_failed', $1, 'Backups failing', 'Twice in a row.', $2)",
        )
        .bind(key)
        .bind(at)
        .fetch_one(&pool)
        .await
    };
    assert!(raise(w.db.app.clone(), "backup:1", t0()).await.unwrap());
    let worker = w.db.worker_pool().await.unwrap();
    assert!(
        !raise(
            worker.clone(),
            "backup:1",
            t0() + chrono::Duration::hours(5)
        )
        .await
        .unwrap()
    );
    let notifier = w.db.notifier_pool().await.unwrap();
    assert!(
        raise(notifier, "backup:1", t0() + chrono::Duration::hours(7))
            .await
            .unwrap()
    );
    assert!(raise(worker, "backup:2", t0()).await.unwrap());
    let err = sqlx::query("select app.notify_raise_alert(null, 'made_up', 'k', 't', 'd', now())")
        .execute(&w.db.app)
        .await
        .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("22023")
    );
    let n: i64 =
        sqlx::query_scalar("select count(*) from app.notify_outbox where source = 'alert'")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(n, 3);
}

/// 0028 section 11: notify.digest for built-in Lead and Admin, alerts.receive for Admin only,
/// never custom roles (re-run on roles made after the migration).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn capabilities_granted_to_builtins(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut builtin = Vec::new();
    for (key, side, scope) in [
        ("admin", Side::Studio, Some(ProjectScope::All)),
        ("lead", Side::Studio, Some(ProjectScope::All)),
        ("artist", Side::Studio, Some(ProjectScope::Assigned)),
        ("client_lead", Side::Client, None),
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
    let migration = include_str!("../../migrations/0028_notifications.sql");
    let grant = migration
        .split("-- 11. Capabilities (D28)")
        .nth(1)
        .expect("the grant section");
    sqlx::raw_sql(grant).execute(&db.admin).await.unwrap();
    sqlx::raw_sql(grant).execute(&db.admin).await.unwrap();
    let has = |role: domain::ids::RoleId, cap: &'static str| {
        let admin = db.admin.clone();
        async move {
            sqlx::query_scalar::<_, bool>(
                "select exists (select 1 from app.role_capabilities where role_id = $1 and cap_key = $2)",
            )
            .bind(role.as_uuid())
            .bind(cap)
            .fetch_one(&admin)
            .await
            .unwrap()
        }
    };
    for (key, role) in builtin {
        assert_eq!(
            has(role, "notify.digest").await,
            key == "admin" || key == "lead",
            "{key}"
        );
        assert_eq!(has(role, "alerts.receive").await, key == "admin", "{key}");
    }
    assert!(!has(custom, "notify.digest").await && !has(custom, "alerts.receive").await);
    let lead = db::roles::BUILTIN_ROLES
        .iter()
        .find(|r| r.key == "lead")
        .unwrap();
    assert!(lead.caps().contains(&Cap::NotifyDigest));
    assert!(!lead.caps().contains(&Cap::AlertsReceive));
    let admin = db::roles::BUILTIN_ROLES
        .iter()
        .find(|r| r.key == "admin")
        .unwrap();
    assert!(
        admin.caps().contains(&Cap::NotifyDigest) && admin.caps().contains(&Cap::AlertsReceive)
    );
}
