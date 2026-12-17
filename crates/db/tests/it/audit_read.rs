//! Plan 8 H2: the audit viewer's data (migration 0030 section H2, `db::audit_read`), under the
//! real `xp_app` login.

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::audit::{AuditEntry, record};
use db::audit_read::{ActionGroup, AuditFilter, AuditRow, group_of, page};
use db::testing::{MemberStatus, TestDb};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 20, 9, 0, 0)
        .single()
        .unwrap()
}

/// Target types the 0030 trigger maps to a project (a `when '<type>'` branch each).
const MAPPED: &[&str] = &[
    "project",
    "milestone",
    "task",
    "version",
    "file",
    "slot",
    "date_change_request",
    "plan_snapshot",
    "round",
    "approval",
    "approval_request",
    "comment",
    "conflict_flag",
    "delay_flag",
    "studio_note",
    "on_behalf_record",
];

/// Target types that name no project: studio level on purpose.
const STUDIO_LEVEL: &[&str] = &[
    "user",
    "role",
    "invitation",
    "company",
    "client_company",
    "calendar",
    "template",
    "milestone_template",
    "job",
    "preview",
    "studio",
    "privacy_request",
    "ops_alert",
    "delivery",
    // The companies table's export (one company record, 15 Dec: it was `sales_companies`).
    "companies",
];

struct World {
    db: TestDb,
    studio: db::testing::StudioFixture,
    admin: UserId,
    riya: UserId,
    project: ProjectId,
    other_project: ProjectId,
    milestone: MilestoneId,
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
    let client_role = s
        .role(Side::Client, "Client lead", None, &[Cap::ProjectView])
        .await
        .unwrap();
    let admin = s.staff("Asha", "asha@xperie.nz", admin_role).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let project = s.project(company, "KES-001", "Launch film").await.unwrap();
    let other_project = s.project(company, "KES-002", "Teaser").await.unwrap();
    s.member(project, riya, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    let milestone = s
        .milestone(
            project,
            0,
            "Storyboard",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    World {
        db,
        studio: s,
        admin,
        riya,
        project,
        other_project,
        milestone,
    }
}

fn filter() -> AuditFilter {
    AuditFilter {
        from: d(11, 1),
        to: d(12, 31),
        actor: None,
        project: None,
        groups: vec![],
        recorded_only: false,
        source: None,
        before: None,
    }
}

/// Append an audit entry through the real call path (xp_app, so the trigger runs).
async fn audit(
    w: &World,
    action: &'static str,
    target_type: &'static str,
    target: Option<Uuid>,
    data: serde_json::Value,
    at: DateTime<Utc>,
) {
    with_user(&w.db.app, w.admin, async |c| {
        record(
            c,
            AuditEntry {
                actor: Some(w.admin),
                preview_of: None,
                action,
                target_type,
                target_id: target,
                data,
                at,
            },
        )
        .await
    })
    .await
    .unwrap();
}

async fn read(w: &World, user: UserId, f: &AuditFilter, limit: i64) -> Vec<AuditRow> {
    with_user(&w.db.app, user, async |c| page(c, f, limit).await)
        .await
        .unwrap()
}

async fn derived(w: &World, target_type: &str, target: Uuid) -> Option<Uuid> {
    sqlx::query_scalar("select app.audit_project_of($1, $2, $3, '{}'::jsonb)")
        .bind(w.studio.id.as_uuid())
        .bind(target_type)
        .bind(target)
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn derive_project_for_each_target(pool: PgPool) {
    let w = world(pool).await;
    let p = w.project.as_uuid();
    let task = w
        .studio
        .task(w.milestone, 0, "Boards", d(12, 1), d(12, 3), None)
        .await
        .unwrap();
    let slot = w.studio.slot(w.milestone, 0, "Cut", w.admin).await.unwrap();
    let version = w
        .studio
        .version(db::testing::NewVersion::internal(w.milestone, 1, w.admin))
        .await
        .unwrap();
    let on_behalf = w
        .studio
        .on_behalf(
            w.project,
            "plan_confirmation",
            Uuid::now_v7(),
            "call",
            d(11, 20),
            "Agreed on a call",
            w.admin,
        )
        .await
        .unwrap();
    let note: Uuid = sqlx::query_scalar(
        "insert into app.studio_notes (studio_id, project_id, body, posted_by, posted_at) \
         values ($1, $2, 'Hello', $3, now()) returning id",
    )
    .bind(w.studio.id.as_uuid())
    .bind(p)
    .bind(w.admin.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();

    for (ty, id) in [
        ("project", p),
        ("milestone", w.milestone.as_uuid()),
        ("task", task.as_uuid()),
        ("slot", slot),
        ("version", version),
        ("on_behalf_record", on_behalf),
        ("studio_note", note),
    ] {
        assert_eq!(derived(&w, ty, id).await, Some(p), "target type {ty}");
    }

    // Through the trigger, with no project in `data`: the call sites stay unchanged.
    audit(
        &w,
        "milestone.updated",
        "milestone",
        Some(w.milestone.as_uuid()),
        json!({}),
        t0(),
    )
    .await;
    let rows = read(&w, w.admin, &filter(), 10).await;
    assert_eq!(rows[0].project.as_ref().map(|x| x.0), Some(w.project));
    assert_eq!(
        rows[0].project.as_ref().map(|x| x.1.as_str()),
        Some("KES-001")
    );

    // `data.project` wins over the target and must be a project of this studio.
    audit(
        &w,
        "task.updated",
        "task",
        Some(task.as_uuid()),
        json!({ "project": w.other_project }),
        t0() + Duration::minutes(1),
    )
    .await;
    let rows = read(&w, w.admin, &filter(), 10).await;
    assert_eq!(rows[0].project.as_ref().map(|x| x.0), Some(w.other_project));

    // A uuid that is no project of the studio is ignored; an unknown target stays studio level.
    audit(
        &w,
        "user.deleted",
        "user",
        Some(w.riya.as_uuid()),
        json!({ "project": Uuid::now_v7() }),
        t0() + Duration::minutes(2),
    )
    .await;
    let rows = read(&w, w.admin, &filter(), 10).await;
    assert!(rows[0].project.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unknown_target_is_studio_level(pool: PgPool) {
    let w = world(pool).await;
    audit(
        &w,
        "role.created",
        "role",
        Some(Uuid::now_v7()),
        json!({ "name": "X" }),
        t0(),
    )
    .await;
    audit(
        &w,
        "calendar.updated",
        "studio",
        None,
        json!({}),
        t0() + Duration::minutes(1),
    )
    .await;
    let rows = read(&w, w.admin, &filter(), 10).await;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r.project.is_none()));
    assert_eq!(derived(&w, "no_such_type", w.project.as_uuid()).await, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn backfill_sets_project_for_existing_rows(pool: PgPool) {
    let w = world(pool).await;
    // Rows from before the trigger: written with the trigger off, then the migration's own
    // backfill statement.
    sqlx::query("alter table app.audit_events disable trigger audit_events_project")
        .execute(&w.db.admin)
        .await
        .unwrap();
    for _ in 0..2 {
        sqlx::query(
            "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, data, at) \
             values ($1, $2, 'milestone.updated', 'milestone', $3, '{}', $4)",
        )
        .bind(w.studio.id.as_uuid())
        .bind(w.admin.as_uuid())
        .bind(w.milestone.as_uuid())
        .bind(t0())
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    sqlx::query("alter table app.audit_events enable trigger audit_events_project")
        .execute(&w.db.admin)
        .await
        .unwrap();
    let before: i64 =
        sqlx::query_scalar("select count(*) from app.audit_events where project_id is null")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(before, 2);
    let n = sqlx::query(
        "update app.audit_events \
            set project_id = app.audit_project_of(studio_id, target_type, target_id, data) \
          where project_id is null",
    )
    .execute(&w.db.admin)
    .await
    .unwrap()
    .rows_affected();
    assert_eq!(n, 2);
    let rows = read(&w, w.admin, &filter(), 10).await;
    assert!(
        rows.iter()
            .all(|r| r.project.as_ref().map(|x| x.0) == Some(w.project))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_filter_matches_on_behalf_rows(pool: PgPool) {
    let w = world(pool).await;
    let ob = Uuid::now_v7();
    audit(
        &w,
        "plan.confirmed",
        "project",
        Some(w.project.as_uuid()),
        json!({ "on_behalf": { "id": ob, "via": "call", "agreed_on": "2026-11-18", "note": "Agreed on a call" } }),
        t0(),
    )
    .await;
    audit(
        &w,
        "plan.sent",
        "project",
        Some(w.project.as_uuid()),
        json!({}),
        t0() + Duration::minutes(1),
    )
    .await;
    let all = read(&w, w.admin, &filter(), 10).await;
    assert_eq!(all.len(), 2);

    let mut f = filter();
    f.recorded_only = true;
    let rows = read(&w, w.admin, &f, 10).await;
    assert_eq!(rows.len(), 1);
    let o = rows[0].on_behalf.as_ref().expect("on_behalf parsed");
    assert_eq!(o.record.as_uuid(), ob);
    assert_eq!(o.via.as_str(), "call");
    assert_eq!(o.agreed_on, d(11, 18));
    assert_eq!(o.note, "Agreed on a call");
    assert_eq!(rows[0].actor.as_ref().map(|a| a.1.as_str()), Some("Asha"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn filters_combine(pool: PgPool) {
    let w = world(pool).await;
    audit(
        &w,
        "milestone.updated",
        "milestone",
        Some(w.milestone.as_uuid()),
        json!({ "source": "schedule" }),
        t0(),
    )
    .await;
    audit(
        &w,
        "milestone.updated",
        "milestone",
        Some(w.milestone.as_uuid()),
        json!({ "source": "my_work" }),
        t0() + Duration::minutes(1),
    )
    .await;
    audit(
        &w,
        "project.updated",
        "project",
        Some(w.other_project.as_uuid()),
        json!({}),
        t0() + Duration::minutes(2),
    )
    .await;
    audit(
        &w,
        "user.deleted",
        "user",
        Some(w.riya.as_uuid()),
        json!({}),
        t0() + Duration::minutes(3),
    )
    .await;
    audit(
        &w,
        "calendar.updated",
        "studio",
        None,
        json!({}),
        t0() + Duration::minutes(4),
    )
    .await;

    let mut f = filter();
    f.source = Some("schedule".into());
    assert_eq!(read(&w, w.admin, &f, 10).await.len(), 1);

    let mut f = filter();
    f.project = Some(w.project);
    assert_eq!(read(&w, w.admin, &f, 10).await.len(), 2);

    let mut f = filter();
    f.groups = vec![ActionGroup::Schedule];
    assert_eq!(read(&w, w.admin, &f, 10).await.len(), 2);

    let mut f = filter();
    f.groups = vec![ActionGroup::Schedule, ActionGroup::People];
    assert_eq!(read(&w, w.admin, &f, 10).await.len(), 3);

    let mut f = filter();
    f.groups = vec![ActionGroup::Schedule];
    f.project = Some(w.project);
    f.source = Some("my_work".into());
    f.actor = Some(w.admin);
    assert_eq!(read(&w, w.admin, &f, 10).await.len(), 1);

    let mut f = filter();
    f.actor = Some(w.riya);
    assert_eq!(read(&w, w.admin, &f, 10).await.len(), 0);

    // Dates are IST days: 09:00 UTC on 20 Nov is 14:30 IST the same day; 19:00 UTC is the
    // next IST day.
    audit(
        &w,
        "calendar.updated",
        "studio",
        None,
        json!({}),
        Utc.with_ymd_and_hms(2026, 11, 20, 19, 0, 0)
            .single()
            .unwrap(),
    )
    .await;
    let mut f = filter();
    f.from = d(11, 21);
    f.to = d(11, 21);
    assert_eq!(read(&w, w.admin, &f, 10).await.len(), 1);
    f.from = d(11, 20);
    f.to = d(11, 20);
    assert_eq!(read(&w, w.admin, &f, 10).await.len(), 5);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn other_group_is_what_no_group_claims(pool: PgPool) {
    let w = world(pool).await;
    audit(&w, "brand_new.thing", "studio", None, json!({}), t0()).await;
    audit(
        &w,
        "calendar.updated",
        "studio",
        None,
        json!({}),
        t0() + Duration::minutes(1),
    )
    .await;
    let mut f = filter();
    f.groups = vec![ActionGroup::Other];
    let rows = read(&w, w.admin, &f, 10).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].action, "brand_new.thing");
    assert_eq!(group_of("whatsapp.opted_out"), ActionGroup::Notifications);
    assert_eq!(
        group_of("notification_prefs.updated"),
        ActionGroup::Notifications
    );
    assert_eq!(
        group_of("notification.failed_permanently"),
        ActionGroup::Notifications
    );
    assert_eq!(group_of("project.contact_set"), ActionGroup::Plans);
    assert_eq!(group_of("studio_note.posted"), ActionGroup::Plans);
    assert_eq!(group_of("milestone.updated"), ActionGroup::Schedule);
    assert_eq!(group_of("preview.started"), ActionGroup::Preview);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pagination_is_stable(pool: PgPool) {
    let w = world(pool).await;
    // Many rows share one instant: the keyset is (at, id).
    for i in 0..7 {
        let at = if i < 4 {
            t0()
        } else {
            t0() + Duration::minutes(i)
        };
        audit(
            &w,
            "calendar.updated",
            "studio",
            None,
            json!({ "i": i }),
            at,
        )
        .await;
    }
    let first = read(&w, w.admin, &filter(), 3).await;
    assert_eq!(first.len(), 3);
    // A newer row arrives between the two page loads: it must not shift the next page.
    audit(
        &w,
        "calendar.updated",
        "studio",
        None,
        json!({ "i": 99 }),
        t0() + Duration::hours(1),
    )
    .await;
    let last = first.last().unwrap();
    let mut f = filter();
    f.before = Some((last.at, last.id));
    let second = read(&w, w.admin, &f, 3).await;
    let last2 = second.last().unwrap();
    f.before = Some((last2.at, last2.id));
    let third = read(&w, w.admin, &f, 3).await;

    let rows: Vec<&AuditRow> = first.iter().chain(&second).chain(&third).collect();
    assert_eq!(
        rows.len(),
        7,
        "every old row exactly once, the new one not repeated"
    );
    // Exactly the seven old rows (gate C-13: the newer row is on none of these pages).
    let mut is: Vec<i64> = rows
        .iter()
        .map(|r| r.data["i"].as_i64().expect("i"))
        .collect();
    is.sort_unstable();
    assert_eq!(
        is,
        (0..7).collect::<Vec<i64>>(),
        "no duplicates, none missing"
    );
    // Newest first across the pages, as served (strictly descending by (at, id)), not re-sorted.
    for pair in rows.windows(2) {
        assert!(
            (pair[0].at, pair[0].id) > (pair[1].at, pair[1].id),
            "{:?} then {:?}",
            (pair[0].at, pair[0].id),
            (pair[1].at, pair[1].id)
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_context_reads_nothing(pool: PgPool) {
    let w = world(pool).await;
    audit(&w, "calendar.updated", "studio", None, json!({}), t0()).await;
    assert_eq!(read(&w, w.admin, &filter(), 10).await.len(), 1);
    assert!(read(&w, w.riya, &filter(), 10).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn other_studios_rows_are_never_read(pool: PgPool) {
    let w = world(pool).await;
    let other = w.db.studio("Other").await.unwrap();
    sqlx::query(
        "insert into app.audit_events (studio_id, action, target_type, data, at) \
         values ($1, 'calendar.updated', 'studio', '{}', $2)",
    )
    .bind(other.id.as_uuid())
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    assert!(read(&w, w.admin, &filter(), 10).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn year_query_within_budget(pool: PgPool) {
    let w = world(pool).await;
    // 200k rows over a year, a third of them with a project, 2% recorded for the client.
    sqlx::query(
        "insert into app.audit_events (studio_id, actor_user_id, action, target_type, target_id, \
                                       project_id, data, at) \
         select $1, case when g % 5 = 0 then $2 else null end, \
                (array['milestone.updated','comment.created','file.uploaded','user.role_changed'])[1 + g % 4], \
                'milestone', null, case when g % 3 = 0 then $3 else null end, \
                case when g % 50 = 0 then '{\"on_behalf\": {\"id\": \"a\"}}'::jsonb \
                     when g % 7 = 0 then '{\"source\": \"schedule\"}'::jsonb else '{}'::jsonb end, \
                $4::timestamptz - (g * interval '2 minutes') \
           from generate_series(1, 200000) g",
    )
    .bind(w.studio.id.as_uuid())
    .bind(w.admin.as_uuid())
    .bind(w.project.as_uuid())
    .bind(Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).single().unwrap())
    .execute(&w.db.admin)
    .await
    .unwrap();
    sqlx::query("analyze app.audit_events")
        .execute(&w.db.admin)
        .await
        .unwrap();

    let mut f = filter();
    f.from = d(1, 1);
    f.to = d(12, 1);
    let cases: Vec<(&str, AuditFilter)> = vec![
        ("unfiltered", f.clone()),
        (
            "project",
            AuditFilter {
                project: Some(w.project),
                ..f.clone()
            },
        ),
        (
            "recorded",
            AuditFilter {
                recorded_only: true,
                ..f.clone()
            },
        ),
        (
            "actor",
            AuditFilter {
                actor: Some(w.admin),
                ..f.clone()
            },
        ),
        (
            "group",
            AuditFilter {
                groups: vec![ActionGroup::Files],
                ..f.clone()
            },
        ),
        (
            "source",
            AuditFilter {
                source: Some("schedule".into()),
                ..f.clone()
            },
        ),
    ];
    for (name, case) in cases {
        let started = std::time::Instant::now();
        let rows = read(&w, w.admin, &case, 51).await;
        let took = started.elapsed();
        eprintln!("audit year query [{name}]: {} rows in {took:?}", rows.len());
        assert!(!rows.is_empty(), "{name}");
        assert!(
            took < std::time::Duration::from_secs(1),
            "{name} took {took:?}"
        );
    }
}

/// Every `target_type: "..."` literal in the crates names a project-mapped type or a studio-level
/// one, so a type a later plan adds cannot silently lose its project.
#[test]
fn audit_target_types_are_mapped() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = std::collections::BTreeSet::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                let name = path.file_name().unwrap().to_string_lossy().to_string();
                if name != "tests" && name != "target" {
                    stack.push(path);
                }
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).unwrap();
                for part in text.split("target_type: \"").skip(1) {
                    if let Some(end) = part.find('"') {
                        found.insert(part[..end].to_owned());
                    }
                }
            }
        }
    }
    assert!(
        found.contains("project") && found.contains("milestone"),
        "scan found {found:?}"
    );
    for ty in &found {
        assert!(
            MAPPED.contains(&ty.as_str())
                || STUDIO_LEVEL.contains(&ty.as_str())
                // Sales CRM audit events are studio-level (no project), whichever lane adds them.
                || ty.starts_with("sales_"),
            "target type {ty:?} is in neither the project map (0030, audit_project_of) nor the \
             studio-level list: add it to one of them (and to this test)"
        );
    }
    // The map in the migration names every mapped type.
    let sql = std::fs::read_to_string(root.join("db/migrations/0030_hardening.sql")).unwrap();
    for ty in MAPPED {
        assert!(
            sql.contains(&format!("when '{ty}'")),
            "0030 has no branch for {ty}"
        );
    }
}

/// Gate C-6: entries about a milestone that was deleted before the trigger existed (or a
/// reorder, whose target is the project) get their project from the backfill: the reorder from
/// its target, the deleted milestone from the project of its earlier entries.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn backfill_finds_deleted_milestones_project(pool: PgPool) {
    let w = world(pool).await;
    let m = w.milestone.as_uuid();
    audit(
        &w,
        "milestone.created",
        "milestone",
        Some(m),
        json!({}),
        t0(),
    )
    .await;
    sqlx::query("delete from app.milestones where id = $1")
        .bind(m)
        .execute(&w.db.admin)
        .await
        .unwrap();
    // As the old call sites wrote them: no project in `data`.
    audit(
        &w,
        "milestone.deleted",
        "milestone",
        Some(m),
        json!({}),
        t0(),
    )
    .await;
    audit(
        &w,
        "milestone.reordered",
        "milestone",
        Some(w.project.as_uuid()),
        json!({ "count": 3 }),
        t0(),
    )
    .await;
    let nulls: i64 =
        sqlx::query_scalar("select count(*) from app.audit_events where project_id is null")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(nulls, 2, "the trigger alone cannot place them");
    sqlx::query("select app.audit_backfill_projects()")
        .execute(&w.db.admin)
        .await
        .unwrap();
    let placed: Vec<(String, Option<Uuid>)> =
        sqlx::query_as("select action, project_id from app.audit_events order by action")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    let p = Some(w.project.as_uuid());
    assert_eq!(
        placed,
        vec![
            ("milestone.created".to_string(), p),
            ("milestone.deleted".to_string(), p),
            ("milestone.reordered".to_string(), p),
        ]
    );
    // The runtime role cannot run it.
    assert!(
        sqlx::query("select app.audit_backfill_projects()")
            .execute(&w.db.app)
            .await
            .is_err()
    );
}
