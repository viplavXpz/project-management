//! Plan 3B Task 5: plan confirmations and date-change decisions the studio records on the
//! client's behalf, and the client history both paths write. Under the real `xp_app` login; the
//! studio acts as a Lead, the client as client leads who may confirm and decide.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::date_changes::{Asked, DecideOutcome, RecordChangeOutcome, RequestInput, RequestOutcome};
use db::plans::{
    ConfirmOutcome, OnBehalfClientView, OnBehalfView, RecordConfirmOutcome, SeenDate, SendOutcome,
};
use db::testing::{MemberStatus, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{DateChangeId, MilestoneId, ProjectId, UserId};
use domain::on_behalf::{Agreement, Channel};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0)
        .single()
        .expect("valid")
}

fn agreement() -> Agreement {
    Agreement {
        via: Channel::Call,
        agreed_on: d(11, 30),
        note: "Agreed on the Monday call".into(),
    }
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    riya: UserId,
    dev: UserId,
    project: ProjectId,
    review: MilestoneId,
    delivery: MilestoneId,
}

/// Internal (Dec 1-5), review (Dec 6-10) and delivery (Dec 11-15) milestones, a Lead and two
/// client leads who can confirm plans and decide date changes.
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
            &[Cap::ProjectView, Cap::PlanConfirm, Cap::DateChangeDecide],
        )
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", lead_role).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let dev = s.client(company, "Dev", "dev@kestrel.com").await.unwrap();
    let project = s.project(company, "KES-1", "Alpha").await.unwrap();
    for client in [riya, dev] {
        s.member(project, client, Some(client_role), MemberStatus::Active)
            .await
            .unwrap();
    }
    s.milestone(
        project,
        0,
        "Modelling",
        MilestoneKind::Internal,
        d(12, 1),
        d(12, 5),
    )
    .await
    .unwrap();
    let review = s
        .milestone(
            project,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(12, 6),
            d(12, 10),
        )
        .await
        .unwrap();
    let delivery = s
        .milestone(
            project,
            2,
            "Final delivery",
            MilestoneKind::Delivery,
            d(12, 11),
            d(12, 15),
        )
        .await
        .unwrap();
    World {
        db,
        s,
        lead,
        riya,
        dev,
        project,
        review,
        delivery,
    }
}

/// The client-facing dates the lead sees now.
fn seen(w: &World) -> Vec<SeenDate> {
    vec![
        SeenDate {
            milestone: w.review,
            due: d(12, 10),
            name: None,
        },
        SeenDate {
            milestone: w.delivery,
            due: d(12, 15),
            name: None,
        },
    ]
}

async fn send(w: &World) -> SendOutcome {
    with_user(&w.db.app, w.lead, async |c| {
        db::plans::send(c, w.project, w.lead, t0()).await
    })
    .await
    .unwrap()
}

async fn confirm(w: &World, who: UserId, version: i32) -> ConfirmOutcome {
    with_user(&w.db.app, who, async |c| {
        db::plans::confirm(c, w.project, version, who, t0()).await
    })
    .await
    .unwrap()
}

async fn record(w: &World, version: Option<i32>, seen: &[SeenDate]) -> RecordConfirmOutcome {
    with_user(&w.db.app, w.lead, async |c| {
        db::plans::record_confirmation(c, w.project, version, seen, w.lead, &agreement(), t0())
            .await
    })
    .await
    .unwrap()
}

async fn agreed(w: &World, id: MilestoneId) -> Option<NaiveDate> {
    sqlx::query_scalar("select agreed_date from app.milestones where id = $1")
        .bind(id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn count(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn audit_count(w: &World, action: &str) -> i64 {
    sqlx::query_scalar("select count(*) from app.audit_events where action = $1")
        .bind(action)
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

/// (kind, actor_side, actor_id, on_behalf_id is set, happened_on, facts) of every history row.
type HistoryLine = (
    String,
    String,
    Option<Uuid>,
    bool,
    NaiveDate,
    serde_json::Value,
);

async fn history(w: &World) -> Vec<HistoryLine> {
    sqlx::query_as(
        "select kind, actor_side, actor_id, on_behalf_id is not null, happened_on, facts \
         from app.project_history where project_id = $1 order by at, id",
    )
    .bind(w.project.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap()
}

async fn confirmed_world(pool: PgPool) -> World {
    let w = world(pool).await;
    assert!(matches!(send(&w).await, SendOutcome::Sent { .. }));
    assert!(matches!(
        confirm(&w, w.riya, 1).await,
        ConfirmOutcome::Confirmed { .. }
    ));
    w
}

async fn ask(w: &World, milestone: MilestoneId, asked: Asked) -> RequestOutcome {
    with_user(&w.db.app, w.lead, async |c| {
        db::date_changes::request(c, w.project, &input(milestone, asked), w.lead, t0()).await
    })
    .await
    .unwrap()
}

fn input(milestone: MilestoneId, asked: Asked) -> RequestInput {
    RequestInput {
        milestone,
        asked,
        reason: "Assets arrived late".into(),
    }
}

async fn requested(w: &World, milestone: MilestoneId, asked: Asked) -> DateChangeId {
    match ask(w, milestone, asked).await {
        RequestOutcome::Created(id) => id,
        other => panic!("not created: {other:?}"),
    }
}

async fn decide(w: &World, who: UserId, id: DateChangeId, approve: bool) -> DecideOutcome {
    with_user(&w.db.app, who, async |c| {
        db::date_changes::decide(c, id, approve, Some("ok"), who, t0()).await
    })
    .await
    .unwrap()
}

async fn record_decision(w: &World, id: DateChangeId, approve: bool) -> DecideOutcome {
    with_user(&w.db.app, w.lead, async |c| {
        db::date_changes::record_decision(c, id, approve, w.lead, &agreement(), t0()).await
    })
    .await
    .unwrap()
}

async fn record_change(w: &World, milestone: MilestoneId, asked: Asked) -> RecordChangeOutcome {
    with_user(&w.db.app, w.lead, async |c| {
        db::date_changes::record_agreed_change(
            c,
            w.project,
            &input(milestone, asked),
            w.lead,
            &agreement(),
            t0(),
        )
        .await
    })
    .await
    .unwrap()
}

// ---------------------------------------------------------------------------------------------
// Plan confirmations
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_from_sent_confirms_and_links_the_record(pool: PgPool) {
    let w = world(pool).await;
    assert!(matches!(
        send(&w).await,
        SendOutcome::Sent {
            version: 1,
            no_confirmer: false,
            ..
        }
    ));
    let RecordConfirmOutcome::Confirmed { version, locked } = record(&w, Some(1), &seen(&w)).await
    else {
        panic!("not confirmed")
    };
    assert_eq!(version, 1);
    assert_eq!(locked.len(), 2);
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
    assert_eq!(agreed(&w, w.delivery).await, Some(d(12, 15)));
    let (status, confirmed_by, record): (String, Option<Uuid>, Option<Uuid>) = sqlx::query_as(
        "select status, confirmed_by, on_behalf_id from app.plan_snapshots where version = 1",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(status, "confirmed");
    assert_eq!(confirmed_by, Some(w.lead.as_uuid()));
    let record = record.expect("the record is linked");
    let (kind, via, note): (String, String, String) =
        sqlx::query_as("select subject_kind, via, note from app.on_behalf_records where id = $1")
            .bind(record)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (kind.as_str(), via.as_str(), note.as_str()),
        ("plan_confirmation", "call", "Agreed on the Monday call")
    );
    let h = history(&w).await;
    assert_eq!(h.len(), 1, "{h:?}");
    assert_eq!(
        (h[0].0.as_str(), h[0].1.as_str(), h[0].2, h[0].3, h[0].4),
        (
            "plan_confirmed",
            "studio",
            Some(w.lead.as_uuid()),
            true,
            d(11, 30)
        )
    );
    assert_eq!(h[0].5["version"], 1);
    assert!(
        h[0].5.get("actor_name").is_none(),
        "studio rows name nobody"
    );
    let data: serde_json::Value =
        sqlx::query_scalar("select data from app.audit_events where action = 'plan.confirmed'")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(data["version"], 1);
    assert_eq!(data["on_behalf"]["id"], serde_json::json!(record));
    assert_eq!(data["on_behalf"]["via"], "call");
    assert_eq!(data["on_behalf"]["agreed_on"], "2026-11-30");
    assert_eq!(data["on_behalf"]["note"], "Agreed on the Monday call");
    assert_eq!(audit_count(&w, "plan.confirmed").await, 1);
    // The studio view carries the record and the recorder.
    let snapshot = with_user(&w.db.app, w.lead, async |c| {
        db::plans::current_for_studio(c, w.project).await
    })
    .await
    .unwrap()
    .unwrap();
    let ob: OnBehalfView = snapshot.on_behalf.expect("recorded");
    assert_eq!(
        (ob.via, ob.agreed_on, ob.note.as_str(), ob.recorded_by),
        (
            Channel::Call,
            d(11, 30),
            "Agreed on the Monday call",
            w.lead
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_from_sent_checks_the_version_and_the_dates(pool: PgPool) {
    let w = world(pool).await;
    send(&w).await;
    assert_eq!(
        record(&w, Some(2), &seen(&w)).await,
        RecordConfirmOutcome::PlanChanged
    );
    assert_eq!(
        record(&w, None, &seen(&w)).await,
        RecordConfirmOutcome::PlanChanged,
        "the lead saw a draft; the plan is sent now"
    );
    let mut other = seen(&w);
    other[0].due = d(12, 9);
    assert_eq!(
        record(&w, Some(1), &other).await,
        RecordConfirmOutcome::PlanChanged
    );
    assert_eq!(
        count(&w, "select count(*) from app.on_behalf_records").await,
        0
    );
    assert_eq!(agreed(&w, w.review).await, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_from_draft_locks_what_was_shown(pool: PgPool) {
    let w = world(pool).await;
    let RecordConfirmOutcome::Confirmed { version, locked } = record(&w, None, &seen(&w)).await
    else {
        panic!("not confirmed")
    };
    assert_eq!(version, 1);
    assert_eq!(locked.len(), 2);
    for s in seen(&w) {
        assert_eq!(agreed(&w, s.milestone).await, Some(s.due));
    }
    let snapshots: Vec<(i32, String, Uuid, Option<Uuid>, bool)> = sqlx::query_as(
        "select version, status, sent_by, confirmed_by, on_behalf_id is not null \
         from app.plan_snapshots order by version",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        snapshots,
        vec![(
            1,
            "confirmed".to_string(),
            w.lead.as_uuid(),
            Some(w.lead.as_uuid()),
            true
        )]
    );
    let plan: String = sqlx::query_scalar("select plan_status from app.projects where id = $1")
        .bind(w.project.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(plan, "confirmed");
    assert_eq!(history(&w).await.len(), 1);
    assert_eq!(audit_count(&w, "plan.confirmed").await, 1);
    // A second recording finds it confirmed.
    assert_eq!(
        record(&w, None, &seen(&w)).await,
        RecordConfirmOutcome::AlreadyConfirmed
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_from_draft_refuses_changed_dates(pool: PgPool) {
    let w = world(pool).await;
    // The lead's page showed the review on the 9th; someone moved it to the 10th since.
    let mut stale = seen(&w);
    stale[0].due = d(12, 9);
    assert_eq!(
        record(&w, None, &stale).await,
        RecordConfirmOutcome::PlanChanged
    );
    // A milestone the lead never saw is a change too.
    assert_eq!(
        record(&w, None, &seen(&w)[..1]).await,
        RecordConfirmOutcome::PlanChanged
    );
    assert_eq!(
        count(&w, "select count(*) from app.plan_snapshots").await,
        0
    );
    assert_eq!(
        count(&w, "select count(*) from app.on_behalf_records").await,
        0
    );
    assert_eq!(
        count(&w, "select count(*) from app.project_history").await,
        0
    );
    assert_eq!(agreed(&w, w.review).await, None);
}

/// Gate C-6: the Draft path compares what the Lead was shown, not just the dates: the
/// milestones in plan order and, when the dialog sent them, their names.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_from_draft_compares_names_and_order(pool: PgPool) {
    let w = world(pool).await;
    let mut swapped = seen(&w);
    swapped.reverse();
    assert_eq!(
        record(&w, None, &swapped).await,
        RecordConfirmOutcome::PlanChanged,
        "another order"
    );
    let mut renamed = seen(&w);
    renamed[0].name = Some("Layout check".to_string());
    renamed[1].name = Some("Final delivery".to_string());
    assert_eq!(
        record(&w, None, &renamed).await,
        RecordConfirmOutcome::PlanChanged,
        "another name"
    );
    assert_eq!(
        count(&w, "select count(*) from app.plan_snapshots").await,
        0
    );
    assert_eq!(
        count(&w, "select count(*) from app.on_behalf_records").await,
        0
    );
    let mut named = seen(&w);
    named[0].name = Some("Layout review".to_string());
    named[1].name = Some("Final delivery".to_string());
    assert!(matches!(
        record(&w, None, &named).await,
        RecordConfirmOutcome::Confirmed { version: 1, .. }
    ));
    // The snapshot was sent by the recorder and confirmed in the same step.
    let row: (String, Uuid, Uuid) = sqlx::query_as(
        "select status, sent_by, confirmed_by from app.plan_snapshots where version = 1",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        row,
        ("confirmed".to_string(), w.lead.as_uuid(), w.lead.as_uuid())
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_from_draft_applies_send_rules(pool: PgPool) {
    let w = world(pool).await;
    // Placeholder dates on a client-facing milestone.
    sqlx::query("update app.milestones set dates_placeholder = true where id = $1")
        .bind(w.review.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        record(&w, None, &seen(&w)).await,
        RecordConfirmOutcome::Refused("dates_not_set")
    );
    // No delivery.
    sqlx::query("delete from app.milestones where id = $1")
        .bind(w.delivery.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        record(&w, None, &seen(&w)[..1]).await,
        RecordConfirmOutcome::Refused("delivery_required")
    );
    assert_eq!(
        count(&w, "select count(*) from app.on_behalf_records").await,
        0
    );
    assert_eq!(
        count(&w, "select count(*) from app.plan_snapshots").await,
        0
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_plan_update_keeps_earlier_agreed_dates(pool: PgPool) {
    let w = confirmed_world(pool).await;
    // The lead appends a review (the plan reopens to Draft); the earlier dates stay agreed.
    let extra = MilestoneId::new();
    let added = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::create(
            c,
            w.project,
            extra,
            &db::milestones::MilestoneInput {
                name: "Extra review",
                kind: MilestoneKind::Review,
                planned_start: d(12, 12),
                planned_end: d(12, 15),
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    assert!(matches!(added, db::milestones::EditOutcome::Applied { .. }));
    let mut shown = seen(&w);
    // UX D4: the plan is in date order with Final delivery last, so the new review is shown
    // before the delivery.
    shown.insert(
        1,
        SeenDate {
            milestone: extra,
            due: d(12, 15),
            name: None,
        },
    );
    let outcome = record(&w, None, &shown).await;
    let RecordConfirmOutcome::Confirmed { version, locked } = outcome else {
        panic!("not confirmed: {outcome:?}")
    };
    assert_eq!(version, 2);
    assert_eq!(locked, vec![extra], "only the new milestone gets a date");
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
    assert_eq!(agreed(&w, extra).await, Some(d(12, 15)));
    let statuses: Vec<(i32, String)> =
        sqlx::query_as("select version, status from app.plan_snapshots order by version")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        statuses,
        vec![(1, "superseded".to_string()), (2, "confirmed".to_string())]
    );
    let kinds: Vec<(String, String)> = history(&w).await.into_iter().map(|h| (h.0, h.1)).collect();
    assert_eq!(
        kinds,
        vec![
            ("plan_confirmed".to_string(), "client".to_string()),
            ("plan_confirmed".to_string(), "studio".to_string())
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_confirm_and_studio_record_race_one_wins(pool: PgPool) {
    let w = world(pool).await;
    send(&w).await;
    let shown = seen(&w);
    let (a, b) = tokio::join!(confirm(&w, w.riya, 1), record(&w, Some(1), &shown));
    let client_won = matches!(a, ConfirmOutcome::Confirmed { .. });
    let studio_won = matches!(b, RecordConfirmOutcome::Confirmed { .. });
    assert!(client_won != studio_won, "{a:?} / {b:?}");
    if client_won {
        assert_eq!(b, RecordConfirmOutcome::AlreadyConfirmed);
    } else {
        assert_eq!(a, ConfirmOutcome::AlreadyConfirmed);
    }
    assert_eq!(
        count(
            &w,
            "select count(*) from app.plan_snapshots where status = 'confirmed'"
        )
        .await,
        1
    );
    assert_eq!(history(&w).await.len(), 1);
    assert_eq!(audit_count(&w, "plan.confirmed").await, 1);
    assert_eq!(
        count(&w, "select count(*) from app.on_behalf_records").await,
        i64::from(studio_won)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_without_a_client_confirmer_gives_a_notice(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("delete from app.project_members where role_id is not null")
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert!(matches!(
        send(&w).await,
        SendOutcome::Sent {
            version: 1,
            no_confirmer: true,
            ..
        }
    ));
    // The studio records the confirmation instead.
    assert!(matches!(
        record(&w, Some(1), &seen(&w)).await,
        RecordConfirmOutcome::Confirmed { version: 1, .. }
    ));
}

// ---------------------------------------------------------------------------------------------
// Date-change decisions
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_decision_approve_and_decline(pool: PgPool) {
    let w = confirmed_world(pool).await;
    // A move.
    let moved = requested(&w, w.review, Asked::Move(d(12, 12))).await;
    assert_eq!(
        record_decision(&w, moved, true).await,
        DecideOutcome::Approved
    );
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 12)));
    let (status, decided_by, note, record): (String, Option<Uuid>, Option<String>, Option<Uuid>) =
        sqlx::query_as(
            "select status, decided_by, decision_note, on_behalf_id \
             from app.date_change_requests where id = $1",
        )
        .bind(moved.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        (status.as_str(), decided_by, note),
        ("approved", Some(w.lead.as_uuid()), None)
    );
    let record = record.expect("linked");
    let data: serde_json::Value = sqlx::query_scalar(
        "select data from app.audit_events where action = 'date_change.approved'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(data["on_behalf"]["id"], serde_json::json!(record));
    // A declined move leaves the date.
    let declined = requested(&w, w.delivery, Asked::Move(d(12, 20))).await;
    assert_eq!(
        record_decision(&w, declined, false).await,
        DecideOutcome::Declined
    );
    assert_eq!(agreed(&w, w.delivery).await, Some(d(12, 15)));
    // Make internal: the agreed date goes and the plan reopens, as for the client.
    let internal = requested(&w, w.review, Asked::MakeInternal).await;
    assert_eq!(
        record_decision(&w, internal, true).await,
        DecideOutcome::Approved
    );
    let kind: String = sqlx::query_scalar("select kind from app.milestones where id = $1")
        .bind(w.review.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(kind, "internal");
    assert_eq!(agreed(&w, w.review).await, None);
    let h = history(&w).await;
    let studio: Vec<(&str, bool, NaiveDate)> = h
        .iter()
        .filter(|l| l.1 == "studio")
        .map(|l| (l.0.as_str(), l.3, l.4))
        .collect();
    assert_eq!(
        studio,
        vec![
            ("date_change_approved", true, d(11, 30)),
            ("date_change_declined", true, d(11, 30)),
            ("date_change_approved", true, d(11, 30)),
        ]
    );
    let moved_facts = &h.iter().find(|l| l.1 == "studio").unwrap().5;
    assert_eq!(moved_facts["change_kind"], "move");
    assert_eq!(moved_facts["milestone_name"], "Layout review");
    assert_eq!(moved_facts["from"], "2026-12-10");
    assert_eq!(moved_facts["to"], "2026-12-12");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_decision_removes_a_milestone(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let removal = requested(&w, w.review, Asked::Remove).await;
    assert_eq!(
        record_decision(&w, removal, true).await,
        DecideOutcome::Approved
    );
    assert_eq!(
        count(
            &w,
            "select count(*) from app.milestones where name = 'Layout review'"
        )
        .await,
        0
    );
    let plan: String = sqlx::query_scalar("select plan_status from app.projects where id = $1")
        .bind(w.project.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        plan, "draft",
        "removing a client milestone reopens the plan"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_decision_keeps_the_client_rules(pool: PgPool) {
    let w = confirmed_world(pool).await;
    // request_stale: the agreed date moved outside the normal paths.
    let stale = requested(&w, w.review, Asked::Move(d(12, 12))).await;
    w.s.agree(w.review, d(12, 11)).await.unwrap();
    assert_eq!(
        record_decision(&w, stale, true).await,
        DecideOutcome::Refused("request_stale")
    );
    assert_eq!(
        record_decision(&w, stale, false).await,
        DecideOutcome::Declined
    );
    // already_decided.
    assert_eq!(
        record_decision(&w, stale, true).await,
        DecideOutcome::AlreadyDecided
    );
    // planned_end_after_new_date: the delivery is asked earlier (the 13th, when its planned end
    // was the 13th); the plan is stretched back to the 15th before the decision.
    let set_planned_end = async |day: NaiveDate| {
        sqlx::query("update app.milestones set planned_end = $2 where id = $1")
            .bind(w.delivery.as_uuid())
            .bind(day)
            .execute(&w.db.admin)
            .await
            .unwrap();
    };
    set_planned_end(d(12, 13)).await;
    let late = requested(&w, w.delivery, Asked::Move(d(12, 13))).await;
    set_planned_end(d(12, 15)).await;
    assert_eq!(
        record_decision(&w, late, true).await,
        DecideOutcome::Refused("planned_end_after_new_date")
    );
    assert_eq!(
        record_decision(&w, late, false).await,
        DecideOutcome::Declined
    );
    // dates_out_of_order: the review's move would pass a delivery agreed earlier meanwhile.
    let review_move = requested(&w, w.review, Asked::Move(d(12, 14))).await;
    set_planned_end(d(12, 13)).await;
    w.s.agree(w.delivery, d(12, 13)).await.unwrap();
    assert_eq!(
        record_decision(&w, review_move, true).await,
        DecideOutcome::Refused("dates_out_of_order")
    );
    assert_eq!(
        record_decision(&w, review_move, false).await,
        DecideOutcome::Declined
    );
    // plan_sent: a new client milestone reopens the plan and it is sent again.
    let pending = requested(&w, w.review, Asked::Move(d(12, 12))).await;
    sqlx::query("update app.projects set plan_status = 'sent' where id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        record_decision(&w, pending, true).await,
        DecideOutcome::Refused("plan_sent")
    );
    // Refusals leave no record behind.
    let records = count(&w, "select count(*) from app.on_behalf_records").await;
    let decided = count(
        &w,
        "select count(*) from app.date_change_requests where status in ('approved', 'declined')",
    )
    .await;
    assert_eq!(
        records, decided,
        "one record per recorded decision, no more"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_decide_and_studio_record_race_one_wins(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let id = requested(&w, w.review, Asked::Move(d(12, 12))).await;
    let (a, b) = tokio::join!(decide(&w, w.riya, id, false), record_decision(&w, id, true));
    let results = [a, b];
    let decided = results
        .iter()
        .filter(|r| matches!(r, DecideOutcome::Approved | DecideOutcome::Declined))
        .count();
    let already = results
        .iter()
        .filter(|r| **r == DecideOutcome::AlreadyDecided)
        .count();
    assert_eq!((decided, already), (1, 1), "{results:?}");
    assert_eq!(
        count(
            &w,
            "select count(*) from app.project_history where kind like 'date_change_%'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &w,
            "select count(*) from app.audit_events \
             where action in ('date_change.approved', 'date_change.declined')"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_agreed_change_in_one_step(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let RecordChangeOutcome::Approved(id) =
        record_change(&w, w.delivery, Asked::Move(d(12, 20))).await
    else {
        panic!("not approved")
    };
    assert_eq!(agreed(&w, w.delivery).await, Some(d(12, 20)));
    let (status, record): (String, Option<Uuid>) =
        sqlx::query_as("select status, on_behalf_id from app.date_change_requests where id = $1")
            .bind(id.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(status, "approved");
    let record = record.expect("linked");
    let entries: Vec<(String, serde_json::Value)> = sqlx::query_as(
        "select action, data -> 'on_behalf' -> 'id' from app.audit_events \
         where target_id = $1 order by at, id",
    )
    .bind(id.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        entries,
        vec![
            (
                "date_change.requested".to_string(),
                serde_json::json!(record)
            ),
            (
                "date_change.approved".to_string(),
                serde_json::json!(record)
            ),
        ]
    );
    let studio: Vec<String> = history(&w)
        .await
        .into_iter()
        .filter(|l| l.1 == "studio")
        .map(|l| l.0)
        .collect();
    assert_eq!(studio, vec!["date_change_approved".to_string()]);

    // Refusals: the request's rules, and nothing is written.
    let before = count(&w, "select count(*) from app.date_change_requests").await;
    let records = count(&w, "select count(*) from app.on_behalf_records").await;
    assert_eq!(
        record_change(&w, w.delivery, Asked::Move(d(12, 20))).await,
        RecordChangeOutcome::Refused("same_date")
    );
    assert_eq!(
        record_change(&w, w.delivery, Asked::Remove).await,
        RecordChangeOutcome::Refused("delivery_required")
    );
    let pending = requested(&w, w.review, Asked::Move(d(12, 12))).await;
    assert_eq!(
        record_change(&w, w.review, Asked::Move(d(12, 13))).await,
        RecordChangeOutcome::Refused("request_pending")
    );
    assert_eq!(
        decide(&w, w.riya, pending, false).await,
        DecideOutcome::Declined
    );
    w.s.version(db::testing::NewVersion::internal(w.review, 1, w.lead))
        .await
        .unwrap();
    assert_eq!(
        record_change(&w, w.review, Asked::Remove).await,
        RecordChangeOutcome::Refused("has_versions")
    );
    // An unagreed milestone (a new one, on the reopened plan).
    let fresh = MilestoneId::new();
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::create(
            c,
            w.project,
            fresh,
            &db::milestones::MilestoneInput {
                name: "Extra review",
                kind: MilestoneKind::Review,
                planned_start: d(12, 16),
                planned_end: d(12, 20),
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(
        record_change(&w, fresh, Asked::Move(d(12, 21))).await,
        RecordChangeOutcome::Refused("not_agreed")
    );
    assert_eq!(
        count(&w, "select count(*) from app.date_change_requests").await,
        before + 1,
        "only the client's pending request was added"
    );
    assert_eq!(
        count(&w, "select count(*) from app.on_behalf_records").await,
        records
    );
    assert_eq!(
        record_change(&w, MilestoneId::new(), Asked::Move(d(12, 21))).await,
        RecordChangeOutcome::NotFound
    );
}

// ---------------------------------------------------------------------------------------------
// The client's own paths, and what the client reads
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_paths_write_client_history(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let id = requested(&w, w.review, Asked::Move(d(12, 12))).await;
    assert_eq!(decide(&w, w.dev, id, true).await, DecideOutcome::Approved);
    let h = history(&w).await;
    assert_eq!(h.len(), 2, "{h:?}");
    // t0 is 09:00 UTC on 1 Dec: 14:30 IST the same day.
    assert_eq!(
        (h[0].0.as_str(), h[0].1.as_str(), h[0].2, h[0].3, h[0].4),
        (
            "plan_confirmed",
            "client",
            Some(w.riya.as_uuid()),
            false,
            d(12, 1)
        )
    );
    assert_eq!(h[0].5["actor_name"], "Riya");
    assert_eq!(h[0].5["version"], 1);
    assert_eq!(
        (h[1].0.as_str(), h[1].1.as_str(), h[1].2, h[1].3, h[1].4),
        (
            "date_change_approved",
            "client",
            Some(w.dev.as_uuid()),
            false,
            d(12, 1)
        )
    );
    assert_eq!(h[1].5["actor_name"], "Dev");
    assert_eq!(h[1].5["to"], "2026-12-12");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_rows_never_carry_the_recorder(pool: PgPool) {
    let w = world(pool).await;
    send(&w).await;
    record(&w, Some(1), &seen(&w)).await;
    let id = requested(&w, w.review, Asked::Move(d(12, 12))).await;
    assert_eq!(record_decision(&w, id, true).await, DecideOutcome::Approved);
    let snapshot = with_user(&w.db.app, w.riya, async |c| {
        db::plans::current_for_client(c, w.project).await
    })
    .await
    .unwrap()
    .expect("a confirmed plan");
    // Exhaustive patterns: a recorder field on the client types would not compile.
    let OnBehalfClientView {
        via,
        agreed_on,
        note,
    } = snapshot.on_behalf.expect("recorded");
    assert_eq!(
        (via, agreed_on, note.as_str()),
        (Channel::Call, d(11, 30), "Agreed on the Monday call")
    );
    let rows = with_user(&w.db.app, w.riya, async |c| {
        db::date_changes::list_client(c, w.project).await
    })
    .await
    .unwrap();
    let OnBehalfClientView {
        via,
        agreed_on,
        note,
    } = rows[0].on_behalf.clone().expect("recorded");
    assert_eq!(
        (via, agreed_on, note.as_str()),
        (Channel::Call, d(11, 30), "Agreed on the Monday call")
    );
    // The studio list carries the recorder; a client's own decision carries no record.
    let studio = with_user(&w.db.app, w.lead, async |c| {
        db::date_changes::list(c, w.project).await
    })
    .await
    .unwrap();
    assert_eq!(
        studio[0].on_behalf.as_ref().map(|r| r.recorded_by),
        Some(w.lead)
    );
    let other = requested(&w, w.delivery, Asked::Move(d(12, 20))).await;
    assert_eq!(
        decide(&w, w.riya, other, false).await,
        DecideOutcome::Declined
    );
    let rows = with_user(&w.db.app, w.riya, async |c| {
        db::date_changes::list_client(c, w.project).await
    })
    .await
    .unwrap();
    let mine = rows.iter().find(|r| r.id == other).unwrap();
    assert!(mine.on_behalf.is_none());
}
