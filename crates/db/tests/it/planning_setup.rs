//! Companies, project writes, templates, the working calendar and studio notes, exercised as a
//! Lead over the real `xp_app` login (forced row-level security on).

use chrono::{NaiveDate, NaiveTime, TimeZone, Utc, Weekday};
use db::calendar::Calendar;
use db::projects::{NewProject, ProjectPatch};
use db::templates::{ApplyOutcome, CreateOutcome, TemplateItem};
use db::testing::{StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::studio_offerable_caps;
use domain::ids::{ClientCompanyId, ProjectId, UserId};
use domain::planning::{MilestoneKind, PlanStatus};
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

fn t0() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0)
        .single()
        .expect("valid")
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    company: ClientCompanyId,
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let role = s
        .role(
            Side::Studio,
            "Lead",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    let lead = s.staff("Lena Lead", "lena@xperie.nz", role).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    World {
        db,
        s,
        lead,
        company,
    }
}

fn new_project<'a>(w: &World, code: &'a str) -> NewProject<'a> {
    NewProject {
        id: ProjectId::new(),
        company: w.company,
        code,
        name: "Launch film",
        job_type: Some("3D video"),
        round_limit: 3,
        round_mode: "project",
        feedback_send_mode: "any_member",
        now: t0(),
    }
}

fn items() -> Vec<TemplateItem> {
    vec![
        TemplateItem {
            name: "Layout".into(),
            kind: MilestoneKind::Review,
            length_days: None,
        },
        TemplateItem {
            name: "Lighting".into(),
            kind: MilestoneKind::Internal,
            length_days: None,
        },
        TemplateItem {
            name: "Final delivery".into(),
            kind: MilestoneKind::Delivery,
            length_days: None,
        },
    ]
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn company_names_unique_ignoring_case(pool: PgPool) {
    let w = world(pool).await;
    let client = |name: &str| db::companies::NewCompany {
        name: name.into(),
        as_client: true,
        ..Default::default()
    };
    let (first, dup, other) = with_user(&w.db.app, w.lead, async |c| {
        let first = db::companies::create(c, &client("Falcon Films"), t0()).await;
        let dup = db::companies::create(c, &client("FALCON films"), t0()).await;
        let other = db::companies::list(
            c,
            &db::companies::Filter {
                limit: 50,
                ..Default::default()
            },
        )
        .await?
        .0;
        Ok::<_, sqlx::Error>((first, dup, other))
    })
    .await
    .unwrap();
    assert!(first.is_ok());
    assert!(matches!(dup, Err(db::companies::Fail::NameTaken)));
    let names: Vec<_> = other.into_iter().map(|c| c.name).collect();
    assert_eq!(
        names,
        vec!["Falcon Films".to_string(), "Kestrel".to_string()]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn project_code_unique_per_studio_and_insert_reads_back(pool: PgPool) {
    let w = world(pool).await;
    let first = new_project(&w, "KES-9");
    let id = first.id;
    let (a, b) = with_user(&w.db.app, w.lead, async |c| {
        let a = db::projects::insert(c, &first).await?;
        let b = db::projects::insert(c, &new_project(&w, "KES-9")).await?;
        Ok::<_, sqlx::Error>((a, b))
    })
    .await
    .unwrap();
    assert!(a && !b, "second insert with the same code is refused");
    // A later transaction can read it back, with the company name and the defaults.
    let row = with_user(&w.db.app, w.lead, async |c| {
        db::projects::get_studio(c, id).await
    })
    .await
    .unwrap()
    .expect("visible to the lead");
    assert_eq!(row.client_company_name, "Kestrel");
    assert_eq!(row.job_type.as_deref(), Some("3D video"));
    assert_eq!(
        (
            row.round_limit,
            row.feedback_send_mode.as_str(),
            row.plan_status.as_str()
        ),
        (3, "any_member", "draft")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn update_changes_only_given_fields(pool: PgPool) {
    let w = world(pool).await;
    let p = new_project(&w, "KES-10");
    let id = p.id;
    with_user(&w.db.app, w.lead, async |c| {
        db::projects::insert(c, &p).await
    })
    .await
    .unwrap();
    let patch = ProjectPatch {
        name: Some("Renamed"),
        round_limit: Some(5),
        round_mode: Some("milestone"),
        ..Default::default()
    };
    let changed = with_user(&w.db.app, w.lead, async |c| {
        db::projects::update(c, id, &patch, t0()).await
    })
    .await
    .unwrap();
    assert!(changed);
    let row = with_user(&w.db.app, w.lead, async |c| {
        db::projects::get_studio(c, id).await
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!((row.name.as_str(), row.round_limit), ("Renamed", 5));
    // 0125: the mode changes while the project has no round.
    assert_eq!(row.round_mode, "milestone");
    assert_eq!(row.job_type.as_deref(), Some("3D video"), "untouched");
    // Clearing the job type.
    let clear = ProjectPatch {
        job_type: Some(None),
        ..Default::default()
    };
    with_user(&w.db.app, w.lead, async |c| {
        db::projects::update(c, id, &clear, t0()).await
    })
    .await
    .unwrap();
    let row = with_user(&w.db.app, w.lead, async |c| {
        db::projects::get_studio(c, id).await
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(row.job_type, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn archived_projects_stay_readable(pool: PgPool) {
    let w = world(pool).await;
    let p = new_project(&w, "KES-11");
    let id = p.id;
    with_user(&w.db.app, w.lead, async |c| {
        db::projects::insert(c, &p).await
    })
    .await
    .unwrap();
    let (hidden, with_archived, direct) = with_user(&w.db.app, w.lead, async |c| {
        db::projects::set_archived(c, id, true, t0()).await?;
        let hidden = db::projects::list_studio(c).await?.len();
        let with_archived = db::projects::list_studio_filtered(c, true).await?.len();
        let direct = db::projects::get_studio(c, id).await?;
        Ok::<_, sqlx::Error>((hidden, with_archived, direct))
    })
    .await
    .unwrap();
    assert_eq!((hidden, with_archived), (0, 1));
    assert!(direct.is_some_and(|p| p.archived_at.is_some()));
    let after = with_user(&w.db.app, w.lead, async |c| {
        db::projects::set_archived(c, id, false, t0()).await?;
        db::projects::list_studio(c).await
    })
    .await
    .unwrap();
    assert_eq!(after.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn template_applies_in_order_with_one_delivery(pool: PgPool) {
    let w = world(pool).await;
    let p = new_project(&w, "KES-12");
    let pid = p.id;
    let (outcome, dup, bad, applied, again) = with_user(&w.db.app, w.lead, async |c| {
        db::projects::insert(c, &p).await?;
        let created = db::templates::create(c, "3D product video", &items(), t0()).await?;
        let dup = db::templates::create(c, "3d PRODUCT video", &items(), t0()).await?;
        let bad = db::templates::create(
            c,
            "No delivery",
            &[TemplateItem {
                name: "Only".into(),
                kind: MilestoneKind::Review,
                length_days: None,
            }],
            t0(),
        )
        .await?;
        let CreateOutcome::Created(tid) = created else {
            panic!("template not created: {created:?}");
        };
        let applied = db::templates::apply_to_project(c, tid, pid, d(12, 10)).await?;
        let again = db::templates::apply_to_project(c, tid, pid, d(12, 10)).await?;
        Ok::<_, sqlx::Error>((created, dup, bad, applied, again))
    })
    .await
    .unwrap();
    assert!(matches!(outcome, CreateOutcome::Created(_)));
    assert_eq!(dup, CreateOutcome::DuplicateName);
    assert_eq!(bad, CreateOutcome::Invalid("delivery_required"));
    assert_eq!(applied, ApplyOutcome::Applied(3));
    assert_eq!(again, ApplyOutcome::ProjectNotEmpty);
    let rows: Vec<(i32, String, String)> =
        sqlx::query_as("select position, name, kind from app.milestones order by position")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        rows,
        vec![
            (0, "Layout".to_string(), "review".to_string()),
            (1, "Lighting".to_string(), "internal".to_string()),
            (2, "Final delivery".to_string(), "delivery".to_string()),
        ]
    );
    // And a template can be read back and deleted.
    let listed = with_user(&w.db.app, w.lead, async |c| {
        let l = db::templates::list(c).await?;
        let id = l[0].id;
        let removed = db::templates::delete(c, id).await?;
        Ok::<_, sqlx::Error>((l, removed))
    })
    .await
    .unwrap();
    assert_eq!(listed.0[0].items, items());
    assert!(listed.1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn calendar_put_replaces_holidays_and_weekdays(pool: PgPool) {
    let w = world(pool).await;
    let initial = with_user(&w.db.app, w.lead, async |c| db::calendar::get(c).await)
        .await
        .unwrap();
    assert_eq!(initial.weekdays.len(), 6);
    assert!(!initial.weekdays.contains(&Weekday::Sun));
    assert_eq!(initial.day_start, NaiveTime::from_hms_opt(9, 0, 0).unwrap());
    let next = Calendar {
        weekdays: vec![
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
        ],
        day_start: NaiveTime::from_hms_opt(10, 0, 0).unwrap(),
        day_end: NaiveTime::from_hms_opt(19, 0, 0).unwrap(),
        holidays: vec![
            (d(12, 25), "Christmas".into()),
            (d(1, 26), "Republic Day".into()),
        ],
    };
    let got = with_user(&w.db.app, w.lead, async |c| {
        db::calendar::put(c, &next).await?;
        db::calendar::get(c).await
    })
    .await
    .unwrap();
    assert_eq!(got.weekdays, next.weekdays);
    assert_eq!(
        got.holidays,
        vec![
            (d(1, 26), "Republic Day".to_string()),
            (d(12, 25), "Christmas".to_string())
        ]
    );
    let replaced = Calendar {
        holidays: vec![],
        ..next
    };
    let got = with_user(&w.db.app, w.lead, async |c| {
        db::calendar::put(c, &replaced).await?;
        db::calendar::get(c).await
    })
    .await
    .unwrap();
    assert!(got.holidays.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn note_clears_with_empty_body_and_caps_at_200_chars(pool: PgPool) {
    let w = world(pool).await;
    let p = new_project(&w, "KES-13");
    let pid = p.id;
    with_user(&w.db.app, w.lead, async |c| {
        db::projects::insert(c, &p).await
    })
    .await
    .unwrap();
    let later = t0() + chrono::Duration::hours(1);
    let (first, cleared) = with_user(&w.db.app, w.lead, async |c| {
        db::notes::post(c, pid, "Render queue is busy", w.lead, t0(), false).await?;
        let first = db::notes::current(c, pid).await?;
        db::notes::post(c, pid, "", w.lead, later, false).await?;
        let cleared = db::notes::current(c, pid).await?;
        Ok::<_, sqlx::Error>((first, cleared))
    })
    .await
    .unwrap();
    assert_eq!(first.map(|n| n.0), Some("Render queue is busy".to_string()));
    assert_eq!(cleared, None);
    let too_long = "x".repeat(201);
    let err = with_user(&w.db.app, w.lead, async |c| {
        db::notes::post(c, pid, &too_long, w.lead, later, false).await
    })
    .await
    .unwrap_err();
    assert_eq!(
        err.as_database_error().and_then(|e| e.code()).as_deref(),
        Some("23514")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn facts_report_pending_date_change(pool: PgPool) {
    let w = world(pool).await;
    let project = w.s.project(w.company, "KES-14", "Facts").await.unwrap();
    let m =
        w.s.milestone(
            project,
            1,
            "Review",
            MilestoneKind::Delivery,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    w.s.agree(m, d(12, 8)).await.unwrap();
    let before = with_user(&w.db.app, w.lead, async |c| {
        db::projects::facts(c, project).await
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(before.plan, PlanStatus::Draft);
    assert!(!before.pending_date_change);
    assert_eq!(before.milestones.len(), 1);
    assert_eq!(before.milestones[0].agreed_date, Some(d(12, 8)));
    sqlx::query(
        "insert into app.date_change_requests \
         (studio_id, project_id, milestone_id, from_date, to_date, reason, requested_by, requested_at) \
         values ($1, $2, $3, '2026-12-08', '2026-12-12', 'Late assets', $4, now())",
    )
    .bind(w.s.id.as_uuid())
    .bind(project.as_uuid())
    .bind(m.as_uuid())
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let all = with_user(&w.db.app, w.lead, async |c| {
        db::projects::facts_all(c).await
    })
    .await
    .unwrap();
    assert!(all[&project.as_uuid()].pending_date_change);
}
