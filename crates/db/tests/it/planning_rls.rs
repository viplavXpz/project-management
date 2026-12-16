//! The planning schema: constraints, the agreed-date backstop and client-aware row-level security.
//! Every "as the app" query runs over a real `xp_app` login under forced RLS.

use chrono::NaiveDate;
use db::testing::{MemberStatus, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{ClientCompanyId, MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

fn sqlstate(err: &sqlx::Error) -> Option<String> {
    err.as_database_error()
        .and_then(|e| e.code())
        .map(|c| c.into_owned())
}

struct World {
    db: TestDb,
    s: StudioFixture,
    company: ClientCompanyId,
    lead: UserId,
    artist: UserId,
    riya: UserId,
    other_client: UserId,
    p1: ProjectId,
    p2: ProjectId,
    review: MilestoneId,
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
        .role(
            Side::Client,
            "Client lead",
            None,
            &[Cap::ProjectView, Cap::PlanConfirm],
        )
        .await
        .unwrap();
    let lead = s
        .staff("Lena Lead", "lena@xperie.nz", lead_role)
        .await
        .unwrap();
    let artist = s
        .staff("Arjun", "arjun@xperie.nz", artist_role)
        .await
        .unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let other_company = s.client_company("Falcon").await.unwrap();
    let other_client = s
        .client(other_company, "Omar", "omar@falcon.com")
        .await
        .unwrap();
    let p1 = s.project(company, "KES-1", "Alpha").await.unwrap();
    let p2 = s.project(other_company, "FAL-1", "Beta").await.unwrap();
    s.assign(p1, artist).await.unwrap();
    s.member(p1, riya, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    s.member(p2, other_client, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    let review = s
        .milestone(
            p1,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    s.milestone(
        p2,
        1,
        "Their review",
        MilestoneKind::Review,
        d(12, 1),
        d(12, 5),
    )
    .await
    .unwrap();
    World {
        db,
        s,
        company,
        lead,
        artist,
        riya,
        other_client,
        p1,
        p2,
        review,
    }
}

async fn insert_project(
    w: &World,
    user: UserId,
    studio: Uuid,
    code: &str,
) -> Result<u64, sqlx::Error> {
    // No RETURNING: the new row is not visible to the visibility function mid-statement.
    with_user(&w.db.app, user, async |c| {
        sqlx::query(
            "insert into app.projects (id, studio_id, client_company_id, code, name, created_at) \
             values ($1, $2, $3, $4, 'New', now())",
        )
        .bind(Uuid::now_v7())
        .bind(studio)
        .bind(w.company.as_uuid())
        .bind(code)
        .execute(c)
        .await
        .map(|r| r.rows_affected())
    })
    .await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lead_can_insert_a_project_without_returning(pool: PgPool) {
    let w = world(pool).await;
    let studio = w.s.id.as_uuid();
    assert_eq!(
        insert_project(&w, w.lead, studio, "NEW-1").await.unwrap(),
        1
    );
    // The same transaction cannot see it, a later one can, and the lead can then edit it.
    let (seen, updated): (i64, u64) = with_user(&w.db.app, w.lead, async |c| {
        let seen = sqlx::query_scalar("select count(*) from app.projects where code = 'NEW-1'")
            .fetch_one(&mut *c)
            .await?;
        let updated = sqlx::query("update app.projects set name = 'Renamed' where code = 'NEW-1'")
            .execute(&mut *c)
            .await?
            .rows_affected();
        Ok::<_, sqlx::Error>((seen, updated))
    })
    .await
    .unwrap();
    assert_eq!((seen, updated), (1, 1));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_a_studio_user_who_reaches_every_project_can_insert_one(pool: PgPool) {
    let w = world(pool).await;
    let studio = w.s.id.as_uuid();
    for (who, label) in [(w.artist, "artist"), (w.riya, "client")] {
        let err = insert_project(&w, who, studio, "NOPE-1").await.unwrap_err();
        assert_eq!(sqlstate(&err).as_deref(), Some("42501"), "{label}: {err}");
    }
    let stored: i64 = sqlx::query_scalar("select count(*) from app.projects where code = 'NOPE-1'")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(stored, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cross_studio_insert_is_refused(pool: PgPool) {
    let w = world(pool).await;
    let other = w.db.studio("Other").await.unwrap();
    let err = insert_project(&w, w.lead, other.id.as_uuid(), "X-1")
        .await
        .unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("42501"), "{err}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn milestone_constraints_hold(pool: PgPool) {
    let w = world(pool).await;
    let studio = w.s.id.as_uuid();
    let project = w.p1.as_uuid();
    // UX D4: a project in date order renumbers its milestones at commit (`keep_date_order`),
    // which would mend a duplicate position; the order by hand leaves positions as written.
    sqlx::query("update app.projects set milestone_order = 'manual' where id = $1")
        .bind(project)
        .execute(&w.db.admin)
        .await
        .unwrap();
    let insert = |position: i32, kind: &'static str, start: NaiveDate, end: NaiveDate| {
        let pool = w.db.admin.clone();
        async move {
            sqlx::query(
                "insert into app.milestones (studio_id, project_id, position, name, kind, planned_start, planned_end) \
                 values ($1, $2, $3, 'M', $4, $5, $6)",
            )
            .bind(studio)
            .bind(project)
            .bind(position)
            .bind(kind)
            .bind(start)
            .bind(end)
            .execute(&pool)
            .await
        }
    };
    // end before start
    let err = insert(5, "internal", d(12, 9), d(12, 8)).await.unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("23514"));
    // duplicate position (deferred: fails at commit, which a single statement reaches at once);
    // a position already taken (the world's milestones were made in date order, UX D4, so they
    // are numbered from 0).
    let taken: i32 =
        sqlx::query_scalar("select min(position) from app.milestones where project_id = $1")
            .bind(project)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    let err = insert(taken, "internal", d(12, 1), d(12, 2))
        .await
        .unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("23505"));
    // one delivery per project
    insert(6, "delivery", d(12, 1), d(12, 20)).await.unwrap();
    let err = insert(7, "delivery", d(12, 1), d(12, 21))
        .await
        .unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("23505"));
    // an agreed date is never earlier than the planned end, and never on an internal milestone
    let err = sqlx::query("update app.milestones set planned_end = '2026-12-10' where id = $1")
        .bind(w.review.as_uuid())
        .execute(&w.db.admin)
        .await;
    err.unwrap();
    let err = w.s.agree(w.review, d(12, 9)).await.unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("23514"),
        "agreed before planned_end"
    );
    let internal =
        w.s.milestone(
            w.p1,
            9,
            "Internal",
            MilestoneKind::Internal,
            d(12, 1),
            d(12, 2),
        )
        .await
        .unwrap();
    let err = w.s.agree(internal, d(12, 3)).await.unwrap_err();
    assert_eq!(
        sqlstate(&err).as_deref(),
        Some("23514"),
        "agreed on internal"
    );
}

/// Review of the lead page (minor 7): date order re-sorts a draft plan only. On a plan the client
/// has (sent or confirmed) a date change leaves the positions alone: moving client milestones
/// past each other there is `db::milestones::reorder`'s call (it takes the plan back), never a
/// silent trigger's.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn date_order_resorts_a_draft_plan_only(pool: PgPool) {
    let w = world(pool).await;
    let model =
        w.s.milestone(
            w.p1,
            2,
            "Model review",
            MilestoneKind::Review,
            d(12, 10),
            d(12, 12),
        )
        .await
        .unwrap();
    let positions = || {
        let admin = w.db.admin.clone();
        let (review, model) = (w.review.as_uuid(), model.as_uuid());
        async move {
            let r: i32 = sqlx::query_scalar("select position from app.milestones where id = $1")
                .bind(review)
                .fetch_one(&admin)
                .await
                .unwrap();
            let m: i32 = sqlx::query_scalar("select position from app.milestones where id = $1")
                .bind(model)
                .fetch_one(&admin)
                .await
                .unwrap();
            (r, m)
        }
    };
    assert_eq!(positions().await, (0, 1), "date order");
    let move_model = |start: NaiveDate, end: NaiveDate| {
        let admin = w.db.admin.clone();
        let model = model.as_uuid();
        async move {
            sqlx::query(
                "update app.milestones set planned_start = $2, planned_end = $3 where id = $1",
            )
            .bind(model)
            .bind(start)
            .bind(end)
            .execute(&admin)
            .await
            .unwrap();
        }
    };
    for status in ["sent", "confirmed"] {
        sqlx::query("update app.projects set plan_status = $2 where id = $1")
            .bind(w.p1.as_uuid())
            .bind(status)
            .execute(&w.db.admin)
            .await
            .unwrap();
        move_model(d(11, 20), d(11, 25)).await;
        assert_eq!(positions().await, (0, 1), "{status}: not re-sorted");
        move_model(d(12, 10), d(12, 12)).await;
    }
    sqlx::query("update app.projects set plan_status = 'draft' where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    move_model(d(11, 20), d(11, 25)).await;
    assert_eq!(positions().await, (1, 0), "draft: re-sorted");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_agreed_date_changes_only_inside_a_declared_transaction(pool: PgPool) {
    let w = world(pool).await;
    w.s.agree(w.review, d(12, 12)).await.unwrap();
    // Even the schema owner cannot move it without declaring the reason.
    let err = sqlx::query("update app.milestones set agreed_date = '2026-12-20' where id = $1")
        .bind(w.review.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("agreed_date_locked"), "{err}");
    // The app role cannot either, even as a lead who may edit milestones.
    let err = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query("update app.milestones set agreed_date = '2026-12-20' where id = $1")
            .bind(w.review.as_uuid())
            .execute(c)
            .await
    })
    .await
    .unwrap_err();
    assert!(err.to_string().contains("agreed_date_locked"), "{err}");
    // Declared, it works (this is what plan confirmation and an approved request do).
    w.s.agree(w.review, d(12, 20)).await.unwrap();
    let now: NaiveDate = sqlx::query_scalar("select agreed_date from app.milestones where id = $1")
        .bind(w.review.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(now, d(12, 20));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_only_tables_are_invisible_to_clients(pool: PgPool) {
    let w = world(pool).await;
    let studio = w.s.id.as_uuid();
    w.s.task(w.review, 1, "Block out", d(12, 1), d(12, 3), Some(w.artist))
        .await
        .unwrap();
    for (sql, binds) in [
        (
            "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) values ($1, $2, $3, $4)",
            vec![
                w.review.as_uuid(),
                w.artist.as_uuid(),
                studio,
                w.p1.as_uuid(),
            ],
        ),
        (
            "insert into app.client_delay_flags (studio_id, project_id, expected_on, arrived_on, source, created_at) \
             values ($1, $2, '2026-12-02', '2026-12-04', 'manual', now())",
            vec![studio, w.p1.as_uuid()],
        ),
        (
            "insert into app.studio_notes (studio_id, project_id, body, posted_by, posted_at) values ($1, $2, 'hi', $3, now())",
            vec![studio, w.p1.as_uuid(), w.lead.as_uuid()],
        ),
    ] {
        let mut q = sqlx::query(sql);
        for b in binds {
            q = q.bind(b);
        }
        q.execute(&w.db.admin).await.unwrap();
    }
    sqlx::query("insert into app.holidays (studio_id, on_date, name) values ($1, '2026-12-25', 'Christmas')")
        .bind(studio)
        .execute(&w.db.admin)
        .await
        .unwrap();

    let count = async |user: UserId, table: &str| -> i64 {
        let sql = format!("select count(*) from app.\"{table}\"");
        with_user(&w.db.app, user, async |c| {
            sqlx::query_scalar(&sql).fetch_one(c).await
        })
        .await
        .unwrap()
    };
    for table in [
        "tasks",
        "milestone_assignees",
        "client_delay_flags",
        "holidays",
        "working_calendar",
    ] {
        assert_eq!(count(w.riya, table).await, 0, "client sees {table}");
        assert!(count(w.lead, table).await > 0, "lead sees no {table}");
    }
    // Client-visible tables: own project's rows only.
    assert_eq!(count(w.riya, "milestones").await, 1);
    assert_eq!(count(w.riya, "studio_notes").await, 1);
    assert_eq!(count(w.other_client, "milestones").await, 1);
    assert_eq!(count(w.other_client, "studio_notes").await, 0);
    // Direct writes to studio-only tables by a client are refused by row-level security.
    let res = with_user(&w.db.app, w.riya, async |c| {
        sqlx::query(
            "insert into app.client_delay_flags (studio_id, project_id, expected_on, arrived_on, source, created_at) \
             values ($1, $2, '2026-12-02', '2026-12-04', 'manual', now())",
        )
        .bind(studio)
        .bind(w.p1.as_uuid())
        .execute(c)
        .await
    })
    .await;
    assert_eq!(sqlstate(&res.unwrap_err()).as_deref(), Some("42501"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_sees_only_assigned_project_rows(pool: PgPool) {
    let w = world(pool).await;
    w.s.task(w.review, 1, "Block out", d(12, 1), d(12, 3), Some(w.artist))
        .await
        .unwrap();
    let second =
        sqlx::query_scalar::<_, Uuid>("select id from app.milestones where project_id = $1")
            .bind(w.p2.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    w.s.task(MilestoneId(second), 1, "Hidden", d(12, 1), d(12, 3), None)
        .await
        .unwrap();
    let (milestones, tasks): (Vec<String>, Vec<String>) =
        with_user(&w.db.app, w.artist, async |c| {
            let m = sqlx::query_scalar("select name from app.milestones order by name")
                .fetch_all(&mut *c)
                .await?;
            let t = sqlx::query_scalar("select name from app.tasks order by name")
                .fetch_all(&mut *c)
                .await?;
            Ok::<_, sqlx::Error>((m, t))
        })
        .await
        .unwrap();
    assert_eq!(milestones, vec!["Layout review".to_string()]);
    assert_eq!(tasks, vec!["Block out".to_string()]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_second_pending_date_change_for_the_same_milestone_is_refused(pool: PgPool) {
    let w = world(pool).await;
    let studio = w.s.id.as_uuid();
    let insert = async |status: &str, to: &str| {
        sqlx::query(&format!(
            "insert into app.date_change_requests \
             (studio_id, project_id, milestone_id, from_date, to_date, reason, status, requested_by, requested_at) \
             values ($1, $2, $3, '2026-12-05', '{to}', 'why', '{status}', $4, now())"
        ))
        .bind(studio)
        .bind(w.p1.as_uuid())
        .bind(w.review.as_uuid())
        .bind(w.lead.as_uuid())
        .execute(&w.db.admin)
        .await
    };
    insert("pending", "2026-12-08").await.unwrap();
    let err = insert("pending", "2026-12-09").await.unwrap_err();
    assert_eq!(sqlstate(&err).as_deref(), Some("23505"));
    // Decided requests do not block a new one.
    insert("declined", "2026-12-10").await.unwrap();
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_studio_gets_a_default_calendar(pool: PgPool) {
    let w = world(pool).await;
    let other = w.db.studio("Another").await.unwrap();
    for studio in [w.s.id, other.id] {
        let (days, start): (Vec<i16>, chrono::NaiveTime) = sqlx::query_as(
            "select working_weekdays, day_start from app.working_calendar where studio_id = $1",
        )
        .bind(studio.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
        assert_eq!(days, vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(start, chrono::NaiveTime::from_hms_opt(9, 0, 0).unwrap());
    }
}
