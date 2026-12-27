//! Sales CRM Wave 0 Task 2: the shared tables and functions, as `xp_app` under forced RLS.

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::sales::calls::{self, CallResult, Direction, NewCall};
use db::sales::people::{self, SetStatusError};
use db::sales::testing::{self as fx, SalesWorld};
use db::sales::{inbox, settings, timeline, with_system};
use db::testing::TestDb;
use db::tx::with_user;
use domain::ids::UserId;
use domain::sales::inbox::Channel;
use domain::sales::settings::{LostReasons, LostReasonsKey, RepDay, RepDayKey};
use domain::sales::status::{SetStatus, StatusError};
use domain::sales::wrapup::CallSource;
use sqlx::PgPool;

fn t(h: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 8, h, 0, 0).unwrap()
}

/// Rows of each sales table `user` can read.
async fn counts(db: &TestDb, user: UserId) -> [i64; 5] {
    with_user(&db.app, user, async |c| {
        let mut out = [0i64; 5];
        for (i, table) in [
            "company_sales",
            "sales_people",
            "sales_phones",
            "sales_timeline",
            "sales_calls",
        ]
        .iter()
        .enumerate()
        {
            out[i] = sqlx::query_scalar(&format!("select count(*) from app.{table}"))
                .fetch_one(&mut *c)
                .await?;
        }
        Ok::<_, sqlx::Error>(out)
    })
    .await
    .unwrap()
}

/// Rep B's company with one person, a phone, a note and a call.
async fn rep_b_book(db: &TestDb, w: &SalesWorld) -> domain::sales::ids::SalesPersonId {
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_b), "Nord Home")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Sana Iqbal", "UNKNOWN", Some("+919876501234"))
        .await
        .unwrap();
    db::sales::set_local_system(&mut c, w.studio).await.ok();
    fx::call(&mut c, p, w.rep_b, "no_answer", t(9))
        .await
        .unwrap();
    sqlx::query(
        "insert into app.sales_timeline (studio_id, person_id, at, kind, summary) values ($1, $2, $3, 'note', 'hi')",
    )
    .bind(w.studio.as_uuid())
    .bind(p.as_uuid())
    .bind(t(9))
    .execute(&mut *c)
    .await
    .unwrap();
    p
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_sees_only_their_own(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let p = rep_b_book(&db, &w).await;
    assert_eq!(counts(&db, w.rep_a).await, [0, 0, 0, 0, 0]);
    assert_eq!(counts(&db, w.rep_b).await, [1, 1, 1, 1, 1]);
    assert_eq!(counts(&db, w.lead).await, [1, 1, 1, 1, 1]);
    assert_eq!(counts(&db, w.admin).await, [1, 1, 1, 1, 1]);
    assert_eq!(counts(&db, w.artist).await, [0, 0, 0, 0, 0]);
    // The generic helpers see nothing either.
    let found = with_user(&db.app, w.rep_a, async |c| people::person(c, p).await)
        .await
        .unwrap();
    assert!(found.is_none());
    let by_phone = with_user(&db.app, w.rep_a, async |c| {
        people::owner_of_phone(c, w.studio, "+919876501234").await
    })
    .await
    .unwrap();
    assert!(by_phone.is_none());
    let err = with_user(&db.app, w.rep_a, async |c| {
        Ok::<_, SetStatusError>(
            people::set_status(
                c,
                w.rep_a,
                p,
                &SetStatus {
                    code: "NI".into(),
                    ..Default::default()
                },
                t(10),
            )
            .await,
        )
    })
    .await
    .unwrap();
    assert!(matches!(err, Err(SetStatusError::NotFound)), "{err:?}");
    // A rep cannot write a company directly at all (definer functions only, 0097).
    let res = with_user(&db.app, w.rep_a, async |c| {
        sqlx::query("insert into app.companies (studio_id, name) values ($1, 'X')")
            .bind(w.studio.as_uuid())
            .execute(&mut *c)
            .await
    })
    .await;
    assert!(res.is_err(), "a rep cannot write app.companies");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unassigned_is_for_the_lead_only(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, None, "Tidal Watches")
        .await
        .unwrap();
    fx::person(&mut c, co, "Vikram Bose", "UNKNOWN", Some("+919812345678"))
        .await
        .unwrap();
    fx::person_alone(&mut c, w.studio, None, "Nobody", "UNKNOWN", None)
        .await
        .unwrap();
    drop(c);
    for who in [w.rep_a, w.rep_b, w.artist] {
        let n = counts(&db, who).await;
        assert_eq!((n[0], n[1]), (0, 0), "{who}");
    }
    for who in [w.lead, w.admin] {
        let n = counts(&db, who).await;
        assert_eq!((n[0], n[1]), (1, 2), "{who}");
    }
    // The system context sees them too.
    let n: i64 = with_system(&db.app, w.studio, async |c| {
        sqlx::query_scalar("select count(*) from app.sales_people")
            .fetch_one(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(n, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assign_company_moves_everyone(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    for name in ["Anita Rao", "Ben", "Chitra"] {
        fx::person(&mut c, co, name, "UNKNOWN", None).await.unwrap();
    }
    drop(c);
    assert_eq!(counts(&db, w.rep_a).await[1], 3);
    // A rep cannot give their company away.
    let res = with_user(&db.app, w.rep_a, async |c| {
        people::assign_company(c, Some(w.rep_a), co, Some(w.rep_b), t(10)).await
    })
    .await;
    assert!(res.is_err());
    with_user(&db.app, w.lead, async |c| {
        people::assign_company(c, Some(w.lead), co, Some(w.rep_b), t(10)).await
    })
    .await
    .unwrap();
    // The company rep A added is not theirs to see once people of others are there (0097).
    assert_eq!(counts(&db, w.rep_a).await[..2], [0, 0]);
    assert_eq!(counts(&db, w.rep_b).await[..2], [1, 3]);
    let owner_entries: i64 = sqlx::query_scalar(
        "select count(*) from app.sales_timeline where kind = 'owner' and actor_id = $1",
    )
    .bind(w.lead.as_uuid())
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(owner_entries, 3);
    let audits: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'sales.owner_changed'",
    )
    .fetch_one(&db.admin)
    .await
    .unwrap();
    assert_eq!(audits, 1);
    // Hints reached the old and new owner and the sales_all audience.
    let hints: Vec<(String, Option<uuid::Uuid>, String)> = sqlx::query_as(
        "select audience, user_id, topic from app.live_events where topic like 'sales%' order by id",
    )
    .fetch_all(&db.admin)
    .await
    .unwrap();
    assert!(hints.contains(&("user".into(), Some(w.rep_a.as_uuid()), "sales_today".into())));
    assert!(hints.contains(&("user".into(), Some(w.rep_b.as_uuid()), "sales_today".into())));
    assert!(hints.iter().any(|h| h.0 == "sales_all"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn set_status_writes_fields_timeline_and_refuses_bad_input(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anita Rao", "NR", None)
        .await
        .unwrap();
    sqlx::query("update app.sales_people set tries = 2, next_try_at = $2 where id = $1")
        .bind(p.as_uuid())
        .bind(t(12))
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let day = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
    let change = with_user(&db.app, w.rep_a, async |c| {
        people::set_status(
            c,
            w.rep_a,
            p,
            &SetStatus {
                code: "CB".into(),
                follow_up_on: Some(day),
                ..Default::default()
            },
            t(10),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!((change.from.as_str(), change.to.as_str()), ("NR", "CB"));
    let row = with_user(&db.app, w.rep_a, async |c| people::person(c, p).await)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.status, "CB");
    assert_eq!(row.lane, "working");
    assert_eq!(row.follow_up_on, Some(day));
    assert_eq!(
        (row.tries, row.next_try_at),
        (0, None),
        "a status change by the rep resets tries"
    );
    assert_eq!(row.last_activity_at, Some(t(10)));
    let entries = with_user(&db.app, w.rep_a, async |c| {
        timeline::page(c, p, None, 10).await
    })
    .await
    .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].kind, "status");
    assert_eq!(entries[0].id, change.timeline_id);

    for (req, want) in [
        (
            SetStatus {
                code: "CB".into(),
                ..Default::default()
            },
            StatusError::FollowUpDateRequired,
        ),
        (
            SetStatus {
                code: "MS".into(),
                ..Default::default()
            },
            StatusError::MeetingTimeRequired,
        ),
        (
            SetStatus {
                code: "ZZ".into(),
                ..Default::default()
            },
            StatusError::UnknownStatus,
        ),
    ] {
        let res = with_user(&db.app, w.rep_a, async |c| {
            Ok::<_, sqlx::Error>(people::set_status(c, w.rep_a, p, &req, t(11)).await)
        })
        .await
        .unwrap();
        match res {
            Err(SetStatusError::Status(e)) => assert_eq!(e, want),
            other => panic!("{req:?}: {other:?}"),
        }
    }
    // A closed status clears the follow-up.
    with_user(&db.app, w.rep_a, async |c| {
        people::set_status(
            c,
            w.rep_a,
            p,
            &SetStatus {
                code: "NI".into(),
                lost_reason: Some("Budget".into()),
                ..Default::default()
            },
            t(12),
        )
        .await
    })
    .await
    .unwrap();
    let row = with_user(&db.app, w.rep_a, async |c| people::person(c, p).await)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((row.lane.as_str(), row.follow_up_on), ("closed", None));
    assert_eq!(row.lost_reason.as_deref(), Some("Budget"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn owner_of_phone_finds_the_main_and_extra_numbers(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anita Rao", "CB", Some("+919876501234"))
        .await
        .unwrap();
    fx::phone_for(&mut c, w.studio, p, "+447911123456", false)
        .await
        .unwrap();
    drop(c);
    for number in ["+919876501234", "+447911123456"] {
        let o = with_system(&db.app, w.studio, async |c| {
            people::owner_of_phone(c, w.studio, number).await
        })
        .await
        .unwrap()
        .unwrap_or_else(|| panic!("{number}"));
        assert_eq!(o.person, p);
        assert_eq!(o.company, Some(co));
        assert_eq!(o.owner, Some(w.rep_a));
        assert_eq!(o.name, "Anita Rao");
        assert_eq!(o.company_name.as_deref(), Some("Brightleaf"));
    }
    let none = with_system(&db.app, w.studio, async |c| {
        people::owner_of_phone(c, w.studio, "+910000000000").await
    })
    .await
    .unwrap();
    assert!(none.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn inbox_raise_keeps_the_oldest_and_clear_is_compare_and_swap(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anita Rao", "CB", None)
        .await
        .unwrap();
    drop(c);
    let (t0, t1, t2) = (t(8), t(9), t(10));
    with_system(&db.app, w.studio, async |c| {
        inbox::raise(c, p, Channel::WhatsApp, t1, "Hello").await?;
        inbox::raise(c, p, Channel::WhatsApp, t2, "Hello again").await
    })
    .await
    .unwrap();
    let row = with_user(&db.app, w.rep_a, async |c| people::person(c, p).await)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.needs_whatsapp_at, Some(t1));
    assert_eq!(row.needs_preview.as_deref(), Some("Hello again"));
    let cleared = with_user(&db.app, w.rep_a, async |c| {
        inbox::clear(c, p, Channel::WhatsApp, t0).await
    })
    .await
    .unwrap();
    assert!(!cleared, "a newer message keeps the row");
    let cleared = with_user(&db.app, w.rep_a, async |c| {
        inbox::clear(c, p, Channel::WhatsApp, t2).await
    })
    .await
    .unwrap();
    assert!(cleared);
    let row = with_user(&db.app, w.rep_a, async |c| people::person(c, p).await)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((row.needs_whatsapp_at, row.needs_preview), (None, None));
    // Rep B cannot touch rep A's inbox.
    let res = with_user(&db.app, w.rep_b, async |c| {
        inbox::raise(c, p, Channel::Email, t2, "x").await
    })
    .await;
    assert!(res.is_err());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn call_finish_is_idempotent_and_never_goes_backwards(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anita Rao", "CB", Some("+919876501234"))
        .await
        .unwrap();
    drop(c);
    let id = with_user(&db.app, w.rep_a, async |c| {
        calls::start(
            c,
            &NewCall {
                studio: w.studio,
                person: Some(p),
                rep: w.rep_a,
                direction: Direction::Out,
                source: CallSource::Browser,
                number_e164: "+919876501234".into(),
                provider: Some("exotel".into()),
                provider_call_id: Some("sid-1".into()),
                started_at: t(10),
            },
        )
        .await
    })
    .await
    .unwrap();
    let answered = CallResult {
        result: "answered".into(),
        answered_at: Some(t(10) + Duration::seconds(8)),
        ended_at: Some(t(10) + Duration::seconds(140)),
        duration_s: Some(140),
        talk_s: Some(132),
        provider_raw: Some(serde_json::json!({"Status": "completed"})),
    };
    let late_no_answer = CallResult {
        result: "no_answer".into(),
        answered_at: None,
        ended_at: Some(t(11)),
        duration_s: Some(20),
        talk_s: None,
        provider_raw: None,
    };
    with_system(&db.app, w.studio, async |c| {
        calls::finish(c, id, &answered).await?;
        calls::finish(c, id, &answered).await?;
        calls::finish(c, id, &late_no_answer).await
    })
    .await
    .unwrap();
    let row = with_user(&db.app, w.rep_a, async |c| calls::get(c, id).await)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.result.as_deref(), Some("answered"));
    assert_eq!(row.ended_at, Some(t(10) + Duration::seconds(140)));
    assert_eq!((row.duration_s, row.talk_s), (Some(140), Some(132)));
    let person = with_user(&db.app, w.rep_a, async |c| people::person(c, p).await)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(person.last_call_at, Some(t(10)));
    // A no-answer can still become answered when the provider's record says so.
    let id2 = with_user(&db.app, w.rep_a, async |c| {
        calls::start(
            c,
            &NewCall {
                studio: w.studio,
                person: Some(p),
                rep: w.rep_a,
                direction: Direction::Out,
                source: CallSource::Browser,
                number_e164: "+919876501234".into(),
                provider: Some("exotel".into()),
                provider_call_id: Some("sid-2".into()),
                started_at: t(12),
            },
        )
        .await
    })
    .await
    .unwrap();
    with_system(&db.app, w.studio, async |c| {
        calls::finish(c, id2, &late_no_answer).await?;
        calls::finish(c, id2, &answered).await
    })
    .await
    .unwrap();
    let row = with_user(&db.app, w.rep_a, async |c| calls::get(c, id2).await)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.result.as_deref(), Some("answered"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn settings_default_then_round_trip(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let got = with_user(&db.app, w.rep_a, async |c| {
        settings::get::<LostReasonsKey>(c, w.studio).await
    })
    .await
    .unwrap();
    assert_eq!(got, LostReasons::default());
    let mine = LostReasons(vec!["Budget".into(), "Other".into()]);
    with_user(&db.app, w.lead, async |c| {
        settings::put::<LostReasonsKey>(c, w.studio, w.lead, &mine).await
    })
    .await
    .unwrap();
    let got = with_user(&db.app, w.rep_a, async |c| {
        settings::get::<LostReasonsKey>(c, w.studio).await
    })
    .await
    .unwrap();
    assert_eq!(got, mine);
    // A rep cannot write studio settings.
    let res = with_user(&db.app, w.rep_a, async |c| {
        settings::put::<LostReasonsKey>(c, w.studio, w.rep_a, &LostReasons::default()).await
    })
    .await;
    assert!(res.is_err());
    // Rep settings: default, then the lead writes, the rep reads; the other rep sees nothing.
    let day = with_user(&db.app, w.rep_a, async |c| {
        settings::rep_get::<RepDayKey>(c, w.rep_a).await
    })
    .await
    .unwrap();
    assert_eq!(day, RepDay::default());
    let custom = RepDay {
        target: 40,
        working_days: vec![1, 2, 3, 4, 5, 6],
        time_zone: "Asia/Dubai".into(),
    };
    with_user(&db.app, w.lead, async |c| {
        settings::rep_put::<RepDayKey>(c, w.studio, w.rep_a, &custom).await
    })
    .await
    .unwrap();
    let day = with_user(&db.app, w.rep_a, async |c| {
        settings::rep_get::<RepDayKey>(c, w.rep_a).await
    })
    .await
    .unwrap();
    assert_eq!(day, custom);
    let other = with_user(&db.app, w.rep_b, async |c| {
        settings::rep_get::<RepDayKey>(c, w.rep_a).await
    })
    .await
    .unwrap();
    assert_eq!(
        other,
        RepDay::default(),
        "rep B cannot read rep A's settings"
    );
    // The reps list knows the zone, and leaves Admin out.
    let reps = with_system(&db.app, w.studio, async |c| {
        db::sales::access::sales_reps(c, w.studio).await
    })
    .await
    .unwrap();
    let ids: Vec<UserId> = reps.iter().map(|r| r.user_id).collect();
    assert!(ids.contains(&w.rep_a) && ids.contains(&w.rep_b) && ids.contains(&w.lead));
    assert!(!ids.contains(&w.admin));
    assert_eq!(
        reps.iter()
            .find(|r| r.user_id == w.rep_a)
            .unwrap()
            .time_zone,
        "Asia/Dubai"
    );
    assert!(reps.iter().find(|r| r.user_id == w.lead).unwrap().is_lead);
}

// ---------------------------------------------------------------- Wave 0 review fix round

/// 15 Dec (one company record): a person's owner is their own; a rep may place a person at a
/// company another rep works, and the other rep's people there stay hidden.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_person_keeps_their_own_rep_at_any_company(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    let theirs = fx::company(&mut c, w.studio, Some(w.rep_b), "Nord Home")
        .await
        .unwrap();
    fx::person(&mut c, theirs, "Bina Nord", "UNKNOWN", None)
        .await
        .unwrap();
    drop(c);
    let owner: Option<uuid::Uuid> = with_user(&db.app, w.rep_a, async |c| {
        sqlx::query_scalar(
            "insert into app.sales_people (studio_id, company_id, owner_id, name) values ($1, $2, $3, 'Placed') returning owner_id",
        )
        .bind(w.studio.as_uuid())
        .bind(theirs.as_uuid())
        .bind(w.rep_a.as_uuid())
        .fetch_one(&mut *c)
        .await
    })
    .await
    .unwrap();
    assert_eq!(owner, Some(w.rep_a.as_uuid()));
    let (companies, people): (i64, i64) = with_user(&db.app, w.rep_a, async |c| {
        let companies: i64 = sqlx::query_scalar("select count(*) from app.companies where id = $1")
            .bind(theirs.as_uuid())
            .fetch_one(&mut *c)
            .await?;
        let people: i64 =
            sqlx::query_scalar("select count(*) from app.sales_people where company_id = $1")
                .bind(theirs.as_uuid())
                .fetch_one(&mut *c)
                .await?;
        Ok::<_, sqlx::Error>((companies, people))
    })
    .await
    .unwrap();
    assert_eq!(
        (companies, people),
        (1, 1),
        "the company, and only rep A's own person there"
    );
    // A rep still cannot give a person to another rep.
    let res = with_user(&db.app, w.rep_a, async |c| {
        sqlx::query(
            "insert into app.sales_people (studio_id, company_id, owner_id, name) values ($1, $2, $3, 'Gift')",
        )
        .bind(w.studio.as_uuid())
        .bind(theirs.as_uuid())
        .bind(w.rep_b.as_uuid())
        .execute(&mut *c)
        .await
    })
    .await;
    assert!(res.is_err());
}

/// I2: Done after reading must not swallow a reply that arrived after the read.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn inbox_clear_keeps_a_newer_reply(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anita Rao", "CB", None)
        .await
        .unwrap();
    drop(c);
    let (first, read, second) = (t(10), t(11), t(12));
    with_system(&db.app, w.studio, async |c| {
        inbox::raise(c, p, Channel::WhatsApp, first, "Hello").await?;
        inbox::raise(c, p, Channel::WhatsApp, second, "Are you there?").await
    })
    .await
    .unwrap();
    let cleared = with_user(&db.app, w.rep_a, async |c| {
        inbox::clear(c, p, Channel::WhatsApp, read).await
    })
    .await
    .unwrap();
    assert!(!cleared, "the 12:00 reply came after the 11:00 read");
    let row = with_user(&db.app, w.rep_a, async |c| people::person(c, p).await)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        row.needs_whatsapp_at,
        Some(first),
        "the row keeps its place (oldest wait)"
    );
    assert!(
        with_user(&db.app, w.rep_a, async |c| inbox::clear(
            c,
            p,
            Channel::WhatsApp,
            second
        )
        .await)
        .await
        .unwrap()
    );
}

/// I3: the lead's brochure (no person) is readable by every sales user.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_rep_reads_the_brochure(pool: PgPool) {
    use db::sales::attachments::{self, AttachmentKind, NewAttachment};
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let row = with_user(&db.app, w.lead, async |c| {
        attachments::create(
            c,
            &NewAttachment {
                studio: w.studio,
                kind: AttachmentKind::Brochure,
                file_name: "brochure.pdf".into(),
                content_type: "application/pdf".into(),
                bytes: 10,
                person: None,
                ref_id: None,
                created_by: Some(w.lead),
            },
        )
        .await
    })
    .await
    .unwrap();
    let seen = with_user(&db.app, w.rep_a, async |c| {
        attachments::get(c, row.id).await
    })
    .await
    .unwrap();
    assert!(seen.is_some());
    let artist = with_user(&db.app, w.artist, async |c| {
        attachments::get(c, row.id).await
    })
    .await
    .unwrap();
    assert!(artist.is_none());
    // A rep cannot change it.
    let n = with_user(&db.app, w.rep_a, async |c| {
        sqlx::query("update app.sales_attachments set file_name = 'x' where id = $1")
            .bind(row.id)
            .execute(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(n.rows_affected(), 0);
}

/// 17 Dec: a template's files (the brochure PDF on "Brochure") are read by every sales user and
/// changed only by holders of sales.settings; nobody outside sales sees them.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn every_sales_user_reads_template_files_and_only_the_lead_changes_them(pool: PgPool) {
    use db::sales::attachments::{self, AttachmentKind, NewAttachment};
    use db::sales::google::templates;
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let now = t(9);
    let (template, file) = with_user(&db.app, w.lead, async |c| {
        // The studio's "Brochure" (named on the lead page only once it has a file).
        let template = sqlx::query_scalar::<_, uuid::Uuid>(
            "select id from app.sales_email_templates where name = 'Brochure'",
        )
        .fetch_one(&mut *c)
        .await?;
        let row = attachments::create(
            c,
            &NewAttachment {
                studio: w.studio,
                kind: AttachmentKind::TemplateFile,
                file_name: "Brochure.pdf".into(),
                content_type: "application/pdf".into(),
                bytes: 10,
                person: None,
                ref_id: Some(template),
                created_by: Some(w.lead),
            },
        )
        .await?;
        templates::add_file(c, w.studio, template, row.id, now).await?;
        Ok::<_, sqlx::Error>((template, row.id))
    })
    .await
    .unwrap();
    // With its file, a rep's lead page names it.
    let named = with_user(&db.app, w.rep_a, async |c| {
        templates::brochure_template_id(c).await
    })
    .await
    .unwrap();
    assert_eq!(named, Some(template));
    let seen = with_user(&db.app, w.rep_a, async |c| {
        templates::files_of(c, &[template]).await
    })
    .await
    .unwrap();
    assert_eq!(seen.iter().map(|f| f.id).collect::<Vec<_>>(), [file]);
    let artist = with_user(&db.app, w.artist, async |c| {
        templates::files_of(c, &[template]).await
    })
    .await
    .unwrap();
    assert!(artist.is_empty());
    // A rep cannot take it off.
    let removed = with_user(&db.app, w.rep_a, async |c| {
        templates::remove_file(c, template, file).await
    })
    .await
    .unwrap();
    assert!(!removed);
    // The lead takes it off; the file is not in use any more.
    let gone = with_user(&db.app, w.lead, async |c| {
        let removed = templates::remove_file(c, template, file).await?;
        Ok::<_, sqlx::Error>((removed, templates::file_in_use(c, file).await?))
    })
    .await
    .unwrap();
    assert_eq!(gone, (true, false));
    // A rep cannot put one on.
    let added = with_user(&db.app, w.rep_a, async |c| {
        templates::add_file(c, w.studio, template, file, now).await
    })
    .await;
    assert!(added.is_err(), "a rep added a file");
}

/// Review of 17 Dec (8): a holder of sales.settings who did not add a template's file (and does
/// not see every sales record) can still remove it: no orphan file is left behind.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_settings_holder_removes_a_file_someone_else_added(pool: PgPool) {
    use db::roles::seed_builtin_roles;
    use db::sales::attachments::{self, AttachmentKind, NewAttachment};
    use db::sales::google::templates;
    use domain::capability::Cap;
    let db = TestDb::new(pool).await.unwrap();
    let studio = db.studio("Xperienz").await.unwrap();
    let w = {
        let mut c = db.admin.acquire().await.unwrap();
        let roles = seed_builtin_roles(&mut c, studio.id).await.unwrap();
        fx::world_in(&studio, &mut c, roles).await.unwrap()
    };
    let role: uuid::Uuid = sqlx::query_scalar(
        "insert into app.roles (studio_id, side, name, project_scope, area) \
         values ($1, 'studio', 'Sales settings only', 'all', 'sales') returning id",
    )
    .bind(w.studio.as_uuid())
    .fetch_one(&db.admin)
    .await
    .unwrap();
    let role = domain::ids::RoleId(role);
    studio
        .set_role_caps(role, &[Cap::SalesUse, Cap::SalesSettings])
        .await
        .unwrap();
    let keeper = fx::sales_user(&studio, "Kiran Keeper", "kiran@xperie.nz", role)
        .await
        .unwrap();
    let now = t(9);
    let (template, file) = with_user(&db.app, w.lead, async |c| {
        let template = sqlx::query_scalar::<_, uuid::Uuid>(
            "select id from app.sales_email_templates where name = 'Brochure'",
        )
        .fetch_one(&mut *c)
        .await?;
        let row = attachments::create(
            c,
            &NewAttachment {
                studio: w.studio,
                kind: AttachmentKind::TemplateFile,
                file_name: "Brochure.pdf".into(),
                content_type: "application/pdf".into(),
                bytes: 10,
                person: None,
                ref_id: Some(template),
                created_by: Some(w.lead),
            },
        )
        .await?;
        templates::add_file(c, w.studio, template, row.id, now).await?;
        Ok::<_, sqlx::Error>((template, row.id))
    })
    .await
    .unwrap();
    let gone = with_user(&db.app, keeper, async |c| {
        let off = templates::remove_file(c, template, file).await?;
        let row = attachments::delete(c, file).await?;
        Ok::<_, sqlx::Error>((off, row.map(|r| r.id)))
    })
    .await
    .unwrap();
    assert_eq!(gone, (true, Some(file)));
    let left: i64 = sqlx::query_scalar("select count(*) from app.sales_attachments where id = $1")
        .bind(file)
        .fetch_one(&db.admin)
        .await
        .unwrap();
    assert_eq!(left, 0);
    // A rep (no sales.settings) still cannot delete one.
    let other = with_user(&db.app, w.lead, async |c| {
        attachments::create(
            c,
            &NewAttachment {
                studio: w.studio,
                kind: AttachmentKind::TemplateFile,
                file_name: "Rates.pdf".into(),
                content_type: "application/pdf".into(),
                bytes: 10,
                person: None,
                ref_id: Some(template),
                created_by: Some(w.lead),
            },
        )
        .await
    })
    .await
    .unwrap();
    let by_rep = with_user(&db.app, w.rep_a, async |c| {
        attachments::delete(c, other.id).await
    })
    .await
    .unwrap();
    assert!(by_rep.is_none());
}

/// Picking the same status again with a new day cancels the retry the lead was waiting on (the
/// new date is what happens next) and keeps the count of tries.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn re_picking_the_same_status_with_a_new_day_cancels_the_old_retry(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    let co = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let p = fx::person(&mut c, co, "Anita Rao", "CB", None)
        .await
        .unwrap();
    sqlx::query(
        "update app.sales_people set tries = 2, follow_up_on = '2026-12-09', \
           next_try_at = '2026-12-10 10:30+05:30' where id = $1",
    )
    .bind(p.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);
    let day = NaiveDate::from_ymd_opt(2026, 12, 11).unwrap();
    with_user(&db.app, w.rep_a, async |c| {
        people::set_status(
            c,
            w.rep_a,
            p,
            &SetStatus {
                code: "CB".into(),
                follow_up_on: Some(day),
                ..Default::default()
            },
            t(10),
        )
        .await
    })
    .await
    .unwrap();
    let row = with_user(&db.app, w.rep_a, async |c| people::person(c, p).await)
        .await
        .unwrap()
        .unwrap();
    // A new next action is what happens next: the old retry is cancelled (sdr #11, 23 Dec), and
    // the count of tries stays (B1, the owner, 24 Dec).
    assert_eq!(
        (row.tries, row.next_try_at, row.follow_up_on),
        (2, None, Some(day))
    );
}

/// I6: a sales grant can be written only by someone who holds every capability of the role.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_sales_grant_needs_every_cap_of_the_role(pool: PgPool) {
    use domain::capability::Cap;
    use domain::principal::{ProjectScope, Side};
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let fxs = db::testing::StudioFixture {
        admin: db.admin.clone(),
        id: w.studio,
    };
    let hr_role = fxs
        .role(
            Side::Studio,
            "People admin",
            Some(ProjectScope::All),
            &[Cap::UsersManage, Cap::ProjectView],
        )
        .await
        .unwrap();
    let hr = fxs
        .staff("Hema HR", "hema@xperie.nz", hr_role)
        .await
        .unwrap();
    // One role per person (0089): the grant goes to someone with no studio role.
    let seller = fxs
        .user(db::testing::NewUser {
            side: Side::Studio,
            display_name: "Sita Seller",
            email: Some("sita@xperie.nz"),
            phone: None,
            google_sub: None,
            status: db::testing::UserStatus::Active,
        })
        .await
        .unwrap();
    let res = with_user(&db.app, hr, async |c| {
        sqlx::query(
            "insert into app.sales_grants (user_id, studio_id, role_id) values ($1, $2, $3)",
        )
        .bind(seller.as_uuid())
        .bind(w.studio.as_uuid())
        .bind(w.roles.sales_lead.as_uuid())
        .execute(c)
        .await
    })
    .await;
    assert!(
        res.is_err(),
        "users.manage alone cannot hand out Sales lead"
    );
    with_user(&db.app, w.admin, async |c| {
        sqlx::query(
            "insert into app.sales_grants (user_id, studio_id, role_id) values ($1, $2, $3)",
        )
        .bind(seller.as_uuid())
        .bind(w.studio.as_uuid())
        .bind(w.roles.sales_rep.as_uuid())
        .execute(c)
        .await
    })
    .await
    .unwrap();
}

/// M4: a missed call from an unknown number may have no rep.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_unknown_incoming_call_has_no_rep(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    with_system(&db.app, w.studio, async |c| {
        sqlx::query(
            "insert into app.sales_calls (studio_id, rep_id, direction, source, number_e164, result, started_at) \
             values ($1, null, 'in', 'browser', '+919811111111', 'missed', $2)",
        )
        .bind(w.studio.as_uuid())
        .bind(t(9))
        .execute(c)
        .await
    })
    .await
    .unwrap();
    let res = with_system(&db.app, w.studio, async |c| {
        sqlx::query(
            "insert into app.sales_calls (studio_id, rep_id, direction, source, number_e164, started_at) \
             values ($1, null, 'out', 'browser', '+919811111111', $2)",
        )
        .bind(w.studio.as_uuid())
        .bind(t(9))
        .execute(c)
        .await
    })
    .await;
    assert!(res.is_err(), "an outgoing call always has a rep");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_number_on_two_owners_is_not_routed_to_the_newest(pool: PgPool) {
    let db = TestDb::new(pool).await.unwrap();
    let w = fx::world(&db).await.unwrap();
    let mut c = db.admin.acquire().await.unwrap();
    let ca = fx::company(&mut c, w.studio, Some(w.rep_a), "Brightleaf")
        .await
        .unwrap();
    let cb = fx::company(&mut c, w.studio, Some(w.rep_b), "Lumen")
        .await
        .unwrap();
    let anita = fx::person(&mut c, ca, "Anita Rao", "CB", Some("+919876501234"))
        .await
        .unwrap();
    // An unassigned duplicate does not make a number shared: the rep's person wins.
    let pool_dupe = fx::person_alone(&mut c, w.studio, None, "Anita R", "UNKNOWN", None)
        .await
        .unwrap();
    fx::phone_for(&mut c, w.studio, pool_dupe, "+919876501234", true)
        .await
        .unwrap();
    sqlx::query("update app.sales_people set last_activity_at = now() where id = $1")
        .bind(pool_dupe.as_uuid())
        .execute(&mut *c)
        .await
        .unwrap();
    drop(c);
    let owner = |number: &'static str| {
        let app = db.app.clone();
        let studio = w.studio;
        async move {
            with_system(&app, studio, async |c| {
                people::owner_of_phone(c, studio, number).await
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(owner("+919876501234").await.map(|o| o.person), Some(anita));
    // Rep B's person gets the number too (old data), as main, touched last.
    let mut c = db.admin.acquire().await.unwrap();
    let rohan = fx::person(&mut c, cb, "Rohan Shah", "CB", Some("+919876501234"))
        .await
        .unwrap();
    sqlx::query(
        "update app.sales_people set last_activity_at = now() + interval '1 hour' where id = $1",
    )
    .bind(rohan.as_uuid())
    .execute(&mut *c)
    .await
    .unwrap();
    drop(c);
    // Nobody's guess: treated as an unknown number.
    assert_eq!(owner("+919876501234").await, None);
    // A missed call from it goes to one unassigned, closed person for the number (the sales
    // lead's), the same one each time; never a lead a rep may claim.
    let now = Utc::now();
    let studio = w.studio;
    let first = with_system(&db.app, studio, async |c| {
        db::sales::calling::inbound::unknown_caller(c, studio, "+919876501234", None, None, now)
            .await
    })
    .await
    .unwrap();
    let again = with_system(&db.app, studio, async |c| {
        db::sales::calling::inbound::unknown_caller(c, studio, "+919876501234", None, None, now)
            .await
    })
    .await
    .unwrap();
    assert_eq!(first, again);
    assert!(![anita, rohan, pool_dupe].contains(&first));
    let (owner_id, lane): (Option<uuid::Uuid>, String) =
        sqlx::query_as("select owner_id, lane from app.sales_people where id = $1")
            .bind(first.as_uuid())
            .fetch_one(&db.admin)
            .await
            .unwrap();
    assert_eq!((owner_id, lane.as_str()), (None, "closed"));
}
