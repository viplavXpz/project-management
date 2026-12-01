//! Plan 5 S1: the schedule's read window, under the real `xp_app` login.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::date_changes::{Asked, RecordChangeOutcome, RequestInput, RequestOutcome};
use db::plans::{ConfirmOutcome, SendOutcome};
use db::schedule::{AgreedHow, Window, WindowOutcome, window};
use db::testing::{MemberStatus, StudioFixture, TestDb};
use db::tx::{with_user, with_user_read_only};
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::on_behalf::{Agreement, Channel};
use domain::planning::{ChangeKind, MilestoneKind};
use domain::principal::{ProjectScope, Side};
use domain::schedule::{MAX_BARS, Span};
use sqlx::PgPool;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 20, 9, 0, 0)
        .single()
        .expect("valid")
}

fn span(a: NaiveDate, b: NaiveDate) -> Span {
    Span::new(a, b).expect("ordered")
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    artist: UserId,
    client: UserId,
    alpha: ProjectId,
    beta: ProjectId,
}

/// A Lead (all projects), an Artist (assigned scope) on Alpha only, a client lead on Alpha.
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
            &[Cap::ProjectView, Cap::MilestoneViewInternalWork],
        )
        .await
        .unwrap();
    let client_role = s
        .role(
            Side::Client,
            "Client lead",
            None,
            &[Cap::ProjectView, Cap::PlanConfirm, Cap::DateChangeDecide],
        )
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", lead_role).await.unwrap();
    let artist = s
        .staff("Arjun", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let client = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let alpha = s.project(company, "KES-1", "Alpha").await.unwrap();
    let beta = s.project(company, "KES-2", "Beta").await.unwrap();
    s.member(alpha, client, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    s.assign(alpha, artist).await.unwrap();
    World {
        db,
        s,
        lead,
        artist,
        client,
        alpha,
        beta,
    }
}

async fn read(w: &World, user: UserId, window_span: Span) -> WindowOutcome {
    with_user_read_only(&w.db.app, user, async |c| window(c, window_span).await)
        .await
        .unwrap()
}

fn rows(outcome: WindowOutcome) -> Window {
    match outcome {
        WindowOutcome::Rows(w) => w,
        WindowOutcome::TooLarge => panic!("unexpectedly too large"),
    }
}

async fn assign_whole(s: &StudioFixture, project: ProjectId, m: MilestoneId, user: UserId) {
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(m.as_uuid())
    .bind(user.as_uuid())
    .bind(s.id.as_uuid())
    .bind(project.as_uuid())
    .execute(&s.admin)
    .await
    .unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn window_returns_overlapping_bars_only(pool: PgPool) {
    let w = world(pool).await;
    let before =
        w.s.milestone(
            w.alpha,
            0,
            "Before",
            MilestoneKind::Internal,
            d(11, 1),
            d(11, 30),
        )
        .await
        .unwrap();
    let touching =
        w.s.milestone(
            w.alpha,
            1,
            "Touching",
            MilestoneKind::Internal,
            d(11, 20),
            d(12, 1),
        )
        .await
        .unwrap();
    let inside =
        w.s.milestone(
            w.alpha,
            2,
            "Inside",
            MilestoneKind::Internal,
            d(12, 3),
            d(12, 5),
        )
        .await
        .unwrap();
    let across =
        w.s.milestone(
            w.beta,
            0,
            "Across",
            MilestoneKind::Internal,
            d(11, 1),
            d(12, 31),
        )
        .await
        .unwrap();
    let after =
        w.s.milestone(
            w.beta,
            1,
            "After",
            MilestoneKind::Internal,
            d(12, 11),
            d(12, 20),
        )
        .await
        .unwrap();
    let t_in =
        w.s.task(across, 0, "Lighting", d(12, 9), d(12, 12), Some(w.artist))
            .await
            .unwrap();
    w.s.task(across, 1, "Early", d(11, 2), d(11, 3), None)
        .await
        .unwrap();
    assign_whole(&w.s, w.alpha, inside, w.lead).await;
    sqlx::query("insert into app.holidays (studio_id, on_date, name) values ($1, $2, 'Founders day'), ($1, $3, 'Outside')")
        .bind(w.s.id.as_uuid())
        .bind(d(12, 4))
        .bind(d(12, 25))
        .execute(&w.s.admin)
        .await
        .unwrap();

    let got = rows(read(&w, w.lead, span(d(12, 1), d(12, 10))).await);
    let mut ids: Vec<_> = got.milestones.iter().map(|m| m.id).collect();
    ids.sort();
    let mut want = vec![touching, inside, across];
    want.sort();
    assert_eq!(ids, want, "before and after the window are left out");
    assert!(!ids.contains(&before) && !ids.contains(&after));
    assert_eq!(
        got.tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
        vec![t_in],
        "touching the window's last day counts; the early task does not"
    );
    let m = got.milestones.iter().find(|m| m.id == inside).unwrap();
    assert_eq!(m.assignees, vec![w.lead]);
    assert_eq!(m.task_count, 0);
    assert_eq!(m.span, span(d(12, 3), d(12, 5)));
    let a = got.milestones.iter().find(|m| m.id == across).unwrap();
    assert_eq!(
        a.task_count, 2,
        "every task of the milestone, in the window or not"
    );
    assert_eq!(got.tasks[0].assignee, Some(w.artist));
    assert_eq!(
        got.projects
            .iter()
            .map(|p| p.code.as_str())
            .collect::<Vec<_>>(),
        vec!["KES-1", "KES-2"]
    );
    assert_eq!(got.holidays, vec![(d(12, 4), "Founders day".to_string())]);
    assert_eq!(
        got.weekdays.len(),
        6,
        "the default calendar: Monday to Saturday"
    );
    let names: Vec<_> = got.people.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["Arjun", "Lena"], "studio people only, by name");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn people_assignable_or_booked(pool: PgPool) {
    let w = world(pool).await;
    let role =
        w.s.role(
            Side::Studio,
            "Free",
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let ended =
        w.s.freelancer("Esha", "esha@xperie.nz", role, d(11, 25))
            .await
            .unwrap();
    let ended_booked =
        w.s.freelancer("Farah", "farah@xperie.nz", role, d(11, 26))
            .await
            .unwrap();
    let current =
        w.s.freelancer("Gita", "gita@xperie.nz", role, d(12, 1))
            .await
            .unwrap();
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(11, 20),
            d(12, 5),
        )
        .await
        .unwrap();
    w.s.task(m, 0, "Rig", d(11, 20), d(12, 2), Some(ended_booked))
        .await
        .unwrap();
    let got = rows(read(&w, w.lead, span(d(12, 1), d(12, 10))).await);
    let ids: Vec<UserId> = got.people.iter().map(|p| p.id).collect();
    assert!(
        !ids.contains(&ended),
        "access ended before the window, nothing booked"
    );
    assert!(ids.contains(&ended_booked), "booked in the window");
    let gita = got.people.iter().find(|p| p.id == current).unwrap();
    assert!(gita.is_freelancer);
    assert_eq!(gita.access_ends_on, Some(d(12, 1)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn archived_projects_are_left_out(pool: PgPool) {
    let w = world(pool).await;
    let kept =
        w.s.milestone(
            w.alpha,
            0,
            "Kept",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let gone =
        w.s.milestone(
            w.beta,
            0,
            "Gone",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    w.s.task(gone, 0, "Gone task", d(12, 1), d(12, 2), None)
        .await
        .unwrap();
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.beta.as_uuid())
        .execute(&w.s.admin)
        .await
        .unwrap();
    let got = rows(read(&w, w.lead, span(d(12, 1), d(12, 10))).await);
    assert_eq!(
        got.milestones.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![kept]
    );
    assert!(got.tasks.is_empty());
    assert!(got.projects.iter().all(|p| p.id != w.beta));
}

/// Review (Dec 6-10) and delivery (Dec 11-15): the client confirms the plan in the portal, then
/// the studio records the client's agreement to move the delivery to Dec 18 on a call.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn agreed_how_portal_and_recorded(pool: PgPool) {
    let w = world(pool).await;
    let review =
        w.s.milestone(
            w.alpha,
            0,
            "Layout review",
            MilestoneKind::Review,
            d(12, 6),
            d(12, 10),
        )
        .await
        .unwrap();
    let delivery =
        w.s.milestone(
            w.alpha,
            1,
            "Final delivery",
            MilestoneKind::Delivery,
            d(12, 11),
            d(12, 15),
        )
        .await
        .unwrap();
    let old =
        w.s.milestone(
            w.beta,
            0,
            "Old data",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 3),
        )
        .await
        .unwrap();
    w.s.agree(old, d(12, 3)).await.unwrap();

    let version = with_user(&w.db.app, w.lead, async |c| {
        db::plans::send(c, w.alpha, w.lead, t0()).await
    })
    .await
    .unwrap();
    let SendOutcome::Sent { version, .. } = version else {
        panic!("not sent: {version:?}")
    };
    let confirmed_at = Utc.with_ymd_and_hms(2026, 11, 21, 19, 0, 0).unwrap(); // 22 Nov IST
    let confirmed = with_user(&w.db.app, w.client, async |c| {
        db::plans::confirm(c, w.alpha, version, w.client, confirmed_at).await
    })
    .await
    .unwrap();
    assert!(
        matches!(confirmed, ConfirmOutcome::Confirmed { .. }),
        "{confirmed:?}"
    );

    let agreement = Agreement {
        via: Channel::Call,
        agreed_on: d(11, 23),
        note: "Agreed on the Monday call".into(),
    };
    let recorded = with_user(&w.db.app, w.lead, async |c| {
        db::date_changes::record_agreed_change(
            c,
            w.alpha,
            &RequestInput {
                milestone: delivery,
                asked: Asked::Move(d(12, 18)),
                reason: "More shots".into(),
            },
            w.lead,
            &agreement,
            Utc.with_ymd_and_hms(2026, 11, 24, 9, 0, 0).unwrap(),
        )
        .await
    })
    .await
    .unwrap();
    assert!(
        matches!(recorded, RecordChangeOutcome::Approved(_)),
        "{recorded:?}"
    );

    let got = rows(read(&w, w.lead, span(d(12, 1), d(12, 31))).await);
    let by_id = |id| got.milestones.iter().find(|m| m.id == id).unwrap();
    assert_eq!(by_id(review).agreed_date, Some(d(12, 10)));
    assert_eq!(
        by_id(review).agreed_how,
        Some(AgreedHow {
            recorded: false,
            via: None,
            on: d(11, 22),
        }),
        "confirmed by the client in the portal, on the IST day"
    );
    assert_eq!(by_id(delivery).agreed_date, Some(d(12, 18)));
    assert_eq!(
        by_id(delivery).agreed_how,
        Some(AgreedHow {
            recorded: true,
            via: Some(Channel::Call),
            on: d(11, 23),
        }),
        "the newest approved move to that date, recorded on a call"
    );
    assert_eq!(by_id(old).agreed_how, None, "old data: no decision found");
    assert_eq!(by_id(old).agreed_date, Some(d(12, 3)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pending_change_is_returned(pool: PgPool) {
    let w = world(pool).await;
    let review =
        w.s.milestone(
            w.alpha,
            0,
            "Layout review",
            MilestoneKind::Review,
            d(12, 6),
            d(12, 10),
        )
        .await
        .unwrap();
    w.s.milestone(
        w.alpha,
        1,
        "Final delivery",
        MilestoneKind::Delivery,
        d(12, 11),
        d(12, 15),
    )
    .await
    .unwrap();
    let sent = with_user(&w.db.app, w.lead, async |c| {
        db::plans::send(c, w.alpha, w.lead, t0()).await
    })
    .await
    .unwrap();
    let SendOutcome::Sent { version, .. } = sent else {
        panic!("not sent: {sent:?}")
    };
    let confirmed = with_user(&w.db.app, w.client, async |c| {
        db::plans::confirm(c, w.alpha, version, w.client, t0()).await
    })
    .await
    .unwrap();
    assert!(
        matches!(confirmed, ConfirmOutcome::Confirmed { .. }),
        "{confirmed:?}"
    );
    let asked_at = Utc.with_ymd_and_hms(2026, 11, 25, 9, 0, 0).unwrap();
    let outcome = with_user(&w.db.app, w.lead, async |c| {
        db::date_changes::request(
            c,
            w.alpha,
            &RequestInput {
                milestone: review,
                asked: Asked::Move(d(12, 12)),
                reason: "Waiting on assets".into(),
            },
            w.lead,
            asked_at,
        )
        .await
    })
    .await
    .unwrap();
    assert!(matches!(outcome, RequestOutcome::Created(_)), "{outcome:?}");
    let got = rows(read(&w, w.lead, span(d(12, 1), d(12, 31))).await);
    let m = got.milestones.iter().find(|m| m.id == review).unwrap();
    let pending = m.pending_change.as_ref().expect("a pending change");
    assert_eq!(pending.kind, ChangeKind::Move);
    assert_eq!(pending.to_date, Some(d(12, 12)));
    assert_eq!(pending.requested_at, asked_at);
    assert!(
        got.milestones
            .iter()
            .filter(|x| x.id != review)
            .all(|x| x.pending_change.is_none())
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_context_sees_only_assigned_projects(pool: PgPool) {
    let w = world(pool).await;
    let mine =
        w.s.milestone(
            w.alpha,
            0,
            "Mine",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    let other =
        w.s.milestone(
            w.beta,
            0,
            "Other",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    w.s.task(other, 0, "Hidden", d(12, 1), d(12, 2), Some(w.lead))
        .await
        .unwrap();
    let got = rows(read(&w, w.artist, span(d(12, 1), d(12, 10))).await);
    assert_eq!(
        got.milestones.iter().map(|m| m.id).collect::<Vec<_>>(),
        vec![mine]
    );
    assert!(got.tasks.is_empty());
    assert_eq!(
        got.projects.iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![w.alpha]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn too_large_is_counted_before_loading(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Huge",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 31),
        )
        .await
        .unwrap();
    // MAX_BARS tasks plus their milestone: one bar too many.
    sqlx::query(
        "insert into app.tasks (studio_id, milestone_id, project_id, position, name, planned_start, planned_end) \
         select $1, $2, $3, g, 'T' || g, $4, $4 from generate_series(0, $5 - 1) g",
    )
    .bind(w.s.id.as_uuid())
    .bind(m.as_uuid())
    .bind(w.alpha.as_uuid())
    .bind(d(12, 2))
    .bind(i32::try_from(MAX_BARS).unwrap())
    .execute(&w.s.admin)
    .await
    .unwrap();
    assert_eq!(
        read(&w, w.lead, span(d(12, 1), d(12, 10))).await,
        WindowOutcome::TooLarge
    );
    // A window that misses the tasks is fine.
    let small = rows(read(&w, w.lead, span(d(12, 20), d(12, 31))).await);
    assert_eq!(small.milestones.len(), 1);
    assert!(small.tasks.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_context_reads_nothing(pool: PgPool) {
    let w = world(pool).await;
    let m =
        w.s.milestone(
            w.alpha,
            0,
            "Review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    w.s.task(m, 0, "Shot 1", d(12, 1), d(12, 2), Some(w.artist))
        .await
        .unwrap();
    assign_whole(&w.s, w.alpha, m, w.artist).await;
    let got = rows(read(&w, w.client, span(d(12, 1), d(12, 10))).await);
    assert!(got.tasks.is_empty(), "clients never see tasks");
    assert!(got.people.is_empty(), "clients never see studio people");
    assert!(
        got.milestones.iter().all(|m| m.assignees.is_empty()),
        "clients never see assignees"
    );
    assert!(
        got.holidays.is_empty() && got.weekdays.is_empty(),
        "the calendar is studio-only"
    );
}

/// 0024: the date-range indexes exist, and the grant section gives `work.status_own` to the
/// built-in studio roles of existing studios, never to custom roles (re-run here on roles made
/// after the migration, as on a database that had them before it).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn migration_0024_indexes_and_grant(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let indexes: Vec<String> = sqlx::query_scalar(
        "select indexname::text from pg_indexes where schemaname = 'app' \
         and indexname in ('milestones_dates_gist', 'tasks_dates_gist') order by 1",
    )
    .fetch_all(&db.admin)
    .await
    .unwrap();
    assert_eq!(indexes, vec!["milestones_dates_gist", "tasks_dates_gist"]);

    let s = db.studio("Xperienz").await.unwrap();
    let mut builtin = Vec::new();
    for (key, side, scope) in [
        ("admin", Side::Studio, Some(ProjectScope::All)),
        ("lead", Side::Studio, Some(ProjectScope::All)),
        ("artist", Side::Studio, Some(ProjectScope::Assigned)),
        ("freelancer", Side::Studio, Some(ProjectScope::Assigned)),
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
            Some(ProjectScope::Assigned),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let migration = include_str!("../../migrations/0024_schedule.sql");
    let grant = migration
        .split("-- 2. work.status_own for the built-in studio roles")
        .nth(1)
        .expect("the grant section");
    sqlx::raw_sql(grant).execute(&db.admin).await.unwrap();
    sqlx::raw_sql(grant).execute(&db.admin).await.unwrap(); // idempotent
    for (key, role) in builtin {
        let has: bool = sqlx::query_scalar(
            "select exists (select 1 from app.role_capabilities where role_id = $1 and cap_key = 'work.status_own')",
        )
        .bind(role.as_uuid())
        .fetch_one(&db.admin)
        .await
        .unwrap();
        assert_eq!(has, key != "client_lead", "{key}");
    }
    let custom_has: bool = sqlx::query_scalar(
        "select exists (select 1 from app.role_capabilities where role_id = $1 and cap_key = 'work.status_own')",
    )
    .bind(custom.as_uuid())
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert!(!custom_has, "custom roles are not touched");
    assert!(
        db::roles::BUILTIN_ROLES
            .iter()
            .filter(|r| ["artist", "freelancer", "lead", "admin"].contains(&r.key))
            .all(|r| r.caps().contains(&Cap::WorkStatusOwn)),
        "freshly seeded studio roles hold it too"
    );
}
