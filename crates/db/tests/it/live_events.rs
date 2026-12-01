//! Plan 7 F: live hint rows (D22) and the gap-free horizon reader (D23).

use std::collections::BTreeSet;
use std::time::{Duration as StdDuration, Instant};

use chrono::NaiveDate;
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion, StudioFixture, TestDb};
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use serde_json::Value;
use sqlx::PgPool;
use uuid::Uuid;

fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, day).unwrap()
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    artist: UserId,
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
        .role(Side::Client, "Client lead", None, &[Cap::ProjectView])
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", lead_role).await.unwrap();
    let artist = s
        .staff("Arjun", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let project = s.project(company, "KES", "Kestrel film").await.unwrap();
    s.member(project, riya, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    s.assign(project, artist).await.unwrap();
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
        artist,
        riya,
        project,
        milestone,
    }
}

/// (audience, user, topic) of every hint, after clearing them.
type Hint = (String, Option<Uuid>, String);

async fn clear(w: &World) {
    sqlx::query("delete from app.live_events")
        .execute(&w.db.admin)
        .await
        .unwrap();
}

async fn hints(w: &World) -> BTreeSet<Hint> {
    let rows: Vec<Hint> = sqlx::query_as("select audience, user_id, topic from app.live_events")
        .fetch_all(&w.db.admin)
        .await
        .unwrap();
    rows.into_iter().collect()
}

fn set(items: &[(&str, Option<UserId>, &str)]) -> BTreeSet<Hint> {
    items
        .iter()
        .map(|(a, u, t)| (a.to_string(), u.map(|u| u.as_uuid()), t.to_string()))
        .collect()
}

async fn exec(w: &World, sql: &str, id: Uuid) {
    sqlx::query(sql)
        .bind(id)
        .execute(&w.db.admin)
        .await
        .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn live_audiences_table(pool: PgPool) {
    let w = world(pool).await;
    let slot = w.s.slot(w.milestone, 0, "Hero", w.lead).await.unwrap();
    let file =
        w.s.file(NewFile::ready(w.project, "review", "hero.mp4", w.lead))
            .await
            .unwrap();
    let items = [(slot, file)];

    // An internal version → studio; sharing it → both; unsharing still reaches the client.
    clear(&w).await;
    let version =
        w.s.version(NewVersion {
            items: &items,
            ..NewVersion::internal(w.milestone, 1, w.lead)
        })
        .await
        .unwrap();
    let h = hints(&w).await;
    assert!(
        h.contains(&("studio".into(), None, "versions".into())),
        "{h:?}"
    );
    assert!(
        !h.iter().any(|(a, _, _)| a == "both" || a == "client"),
        "{h:?}"
    );
    clear(&w).await;
    exec(
        &w,
        "update app.versions set visibility = 'shared', ever_shared = true, client_number = 1, \
              shared_at = now(), shared_by = created_by where id = $1",
        version,
    )
    .await;
    assert_eq!(hints(&w).await, set(&[("both", None, "versions")]));
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(version)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();

    // A client draft → client only; editing it → client only.
    clear(&w).await;
    let draft = w.s.comment(NewComment::draft(item, w.riya)).await.unwrap();
    assert_eq!(hints(&w).await, set(&[("client", None, "comments")]));
    clear(&w).await;
    exec(
        &w,
        "update app.comments set body = 'Darker still' where id = $1",
        draft,
    )
    .await;
    assert_eq!(hints(&w).await, set(&[("client", None, "comments")]));

    // A logged comment → studio; recording it (logged → open) → both.
    clear(&w).await;
    let logged =
        w.s.logged_comment(item, w.lead, "Client said: darker")
            .await
            .unwrap();
    assert_eq!(hints(&w).await, set(&[("studio", None, "comments")]));
    clear(&w).await;
    let round = w.s.round(version, 1, w.lead, false, None).await.unwrap();
    clear(&w).await;
    sqlx::query("update app.comments set status = 'open', round_id = $2, number = 1, sent_at = now() where id = $1")
        .bind(logged)
        .bind(round)
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(hints(&w).await, set(&[("both", None, "comments")]));

    // A studio comment → studio.
    clear(&w).await;
    w.s.comment(NewComment::studio(item, w.lead)).await.unwrap();
    assert_eq!(hints(&w).await, set(&[("studio", None, "comments")]));

    // A task update → studio planning, plus the assignee's work.
    let task =
        w.s.task(
            w.milestone,
            0,
            "Light rig",
            d(12, 2),
            d(12, 4),
            Some(w.artist),
        )
        .await
        .unwrap();
    clear(&w).await;
    exec(
        &w,
        "update app.tasks set planned_end = '2026-12-05' where id = $1",
        task.as_uuid(),
    )
    .await;
    assert_eq!(
        hints(&w).await,
        set(&[
            ("studio", None, "planning"),
            ("user", Some(w.artist), "work")
        ])
    );

    // A milestone → both (clients see the progress line).
    clear(&w).await;
    exec(
        &w,
        "update app.milestones set name = 'Lighting pass' where id = $1",
        w.milestone.as_uuid(),
    )
    .await;
    assert_eq!(hints(&w).await, set(&[("both", None, "planning")]));

    // A notice → its recipient only.
    clear(&w).await;
    sqlx::query(
        "insert into app.notifications (studio_id, user_id, event, category, title, created_at) \
         values ($1, $2, 'review_ready', 'reviews', 't', now())",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.riya.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(hints(&w).await, set(&[("user", Some(w.riya), "notices")]));

    // A member removal → that person's access.
    clear(&w).await;
    w.s.set_member_status(w.project, w.riya, MemberStatus::Removed)
        .await
        .unwrap();
    assert_eq!(hints(&w).await, set(&[("user", Some(w.riya), "access")]));

    // Deactivating a user → access; touching last_active_at → nothing.
    clear(&w).await;
    exec(
        &w,
        "update app.users set last_active_at = now() where id = $1",
        w.artist.as_uuid(),
    )
    .await;
    assert!(hints(&w).await.is_empty());
    w.s.set_user_status(w.artist, db::testing::UserStatus::Deactivated)
        .await
        .unwrap();
    assert_eq!(hints(&w).await, set(&[("user", Some(w.artist), "access")]));

    // A role's capabilities → every holder's access.
    clear(&w).await;
    let lead_role: Uuid =
        sqlx::query_scalar("select role_id from app.studio_memberships where user_id = $1")
            .bind(w.lead.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    exec(
        &w,
        "delete from app.role_capabilities where role_id = $1 and cap_key = 'audit.view'",
        lead_role,
    )
    .await;
    assert_eq!(hints(&w).await, set(&[("user", Some(w.lead), "access")]));

    // Hints never carry content: only ids and the fixed vocabulary.
    let cols: Vec<String> = sqlx::query_scalar(
        "select column_name::text from information_schema.columns \
         where table_schema = 'app' and table_name = 'live_events' order by ordinal_position",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        cols,
        vec![
            "id",
            "txid",
            "studio_id",
            "project_id",
            "audience",
            "user_id",
            "topic",
            "subject_id",
            "created_at"
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn statement_trigger_collapses(pool: PgPool) {
    let w = world(pool).await;
    for i in 0..20 {
        w.s.task(
            w.milestone,
            i,
            &format!("Task {i}"),
            d(12, 2),
            d(12, 4),
            Some(w.artist),
        )
        .await
        .unwrap();
    }
    clear(&w).await;
    sqlx::query("update app.tasks set planned_end = '2026-12-06' where milestone_id = $1")
        .bind(w.milestone.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let rows: Vec<(String, Option<Uuid>, String, Option<Uuid>)> = sqlx::query_as(
        "select audience, user_id, topic, subject_id from app.live_events order by audience",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        rows,
        vec![
            (
                "studio".into(),
                None,
                "planning".into(),
                Some(w.milestone.as_uuid())
            ),
            ("user".into(), Some(w.artist.as_uuid()), "work".into(), None),
        ]
    );
}

async fn read(pool: &PgPool, from: &str, limit: i32) -> (String, bool, Vec<Value>) {
    let (horizon, too_old, events): (String, bool, Value) = sqlx::query_as(
        "select horizon::text, too_old, events from app.live_read($1::text::xid8, $2)",
    )
    .bind(from)
    .bind(limit)
    .fetch_one(pool)
    .await
    .unwrap();
    (
        horizon,
        too_old,
        events.as_array().cloned().unwrap_or_default(),
    )
}

fn txids(events: &[Value]) -> BTreeSet<u64> {
    events
        .iter()
        .map(|e| e["txid"].as_str().unwrap().parse().unwrap())
        .collect()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn horizon_never_skips_out_of_order_commits(pool: PgPool) {
    let w = world(pool).await;
    clear(&w).await;
    let (start, _, _) = read(&w.db.app, "0", 1000).await;

    // A writes a hint and stays open; B writes after it and commits first.
    let mut a = w.db.admin.begin().await.unwrap();
    sqlx::query("update app.projects set name = 'A' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&mut *a)
        .await
        .unwrap();
    let a_txid: u64 = sqlx::query_scalar::<_, String>("select pg_current_xact_id()::text")
        .fetch_one(&mut *a)
        .await
        .unwrap()
        .parse()
        .unwrap();
    sqlx::query("update app.milestones set name = 'B' where id = $1")
        .bind(w.milestone.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let b_txid: u64 = sqlx::query_scalar::<_, String>(
        "select max(txid)::text from app.live_events where topic = 'planning'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap()
    .parse()
    .unwrap();
    assert!(b_txid > a_txid);

    // While A is open: B is committed but not returned, and the horizon stays at or below A.
    let (horizon, too_old, events) = read(&w.db.app, &start, 1000).await;
    assert!(!too_old);
    assert!(!txids(&events).contains(&b_txid), "B must wait for A");
    assert!(horizon.parse::<u64>().unwrap() <= a_txid);

    a.commit().await.unwrap();
    // From the returned horizon, both arrive (the cluster's other transactions may hold the
    // horizon back briefly: read until both are in).
    let deadline = Instant::now() + StdDuration::from_secs(20);
    let mut cursor = horizon;
    let mut seen = BTreeSet::new();
    while !(seen.contains(&a_txid) && seen.contains(&b_txid)) {
        assert!(Instant::now() < deadline, "A and B never arrived: {seen:?}");
        let (h, _, events) = read(&w.db.app, &cursor, 1000).await;
        seen.extend(txids(&events));
        cursor = h;
        tokio::time::sleep(StdDuration::from_millis(50)).await;
    }

    // A small limit never splits a transaction and never skips one.
    for i in 0..5 {
        sqlx::query("update app.milestones set position = $2 where id = $1")
            .bind(w.milestone.as_uuid())
            .bind(i + 1)
            .execute(&w.db.admin)
            .await
            .unwrap();
    }
    let all: Vec<String> = sqlx::query_scalar("select distinct txid::text from app.live_events")
        .fetch_all(&w.db.admin)
        .await
        .unwrap();
    let all: BTreeSet<u64> = all.iter().map(|t| t.parse().unwrap()).collect();
    let mut cursor = start;
    let mut got = BTreeSet::new();
    let deadline = Instant::now() + StdDuration::from_secs(20);
    while got != all {
        assert!(
            Instant::now() < deadline,
            "paging lost hints: {got:?} vs {all:?}"
        );
        let (h, _, events) = read(&w.db.app, &cursor, 1).await;
        got.extend(txids(&events));
        cursor = h;
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn live_read_reports_too_old(pool: PgPool) {
    let w = world(pool).await;
    let (fresh, too_old, _) = read(&w.db.app, "0", 10).await;
    assert!(!too_old, "nothing pruned yet");
    let notifier = w.db.notifier_pool().await.unwrap();
    let n: i32 = sqlx::query_scalar("select app.live_prune(now() + interval '1 minute')")
        .fetch_one(&notifier)
        .await
        .unwrap();
    assert!(n > 0);
    let (_, too_old, events) = read(&w.db.app, "0", 10).await;
    assert!(too_old && events.is_empty());
    let pruned: String = sqlx::query_scalar("select pruned_below::text from app.live_state")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let (_, too_old, _) = read(&w.db.app, &pruned, 10).await;
    assert!(!too_old);
    let _ = fresh;
    // xp_app reads only through the function; the notifier cannot read hints at all.
    let err = sqlx::query("select app.live_read('0'::xid8, 1)")
        .execute(&notifier)
        .await
        .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("42501")
    );
}
