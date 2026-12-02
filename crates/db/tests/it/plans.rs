//! Plan send/confirm, date-change requests and client delay flags, under the real `xp_app`
//! login. The studio acts as a Lead; the client as a client lead who may confirm and decide.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::date_changes::{Asked, DecideOutcome, RequestInput, RequestOutcome};
use db::delay_flags::{FlagOutcome, NewFlag};
use db::plans::{ConfirmOutcome, SendOutcome};
use db::testing::{MemberStatus, StudioFixture, TestDb};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{DateChangeId, MilestoneId, ProjectId, RoleId, UserId};
use domain::planning::{ChangeKind, MilestoneKind};
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0)
        .single()
        .expect("valid")
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    riya: UserId,
    dev: UserId,
    client_role: RoleId,
    project: ProjectId,
    internal: MilestoneId,
    review: MilestoneId,
    delivery: MilestoneId,
}

/// A project with internal (Dec 1-5), review (Dec 6-10) and delivery (Dec 11-15) milestones and
/// two client leads who can confirm plans and decide date changes.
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
    let internal = s
        .milestone(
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
        client_role,
        project,
        internal,
        review,
        delivery,
    }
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
        db::plans::confirm(
            c,
            w.project,
            version,
            who,
            t0() + chrono::Duration::hours(2),
        )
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

async fn audit_count(w: &World, action: &str) -> i64 {
    sqlx::query_scalar("select count(*) from app.audit_events where action = $1")
        .bind(action)
        .fetch_one(&w.db.admin)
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

async fn request(w: &World, milestone: MilestoneId, to: NaiveDate) -> RequestOutcome {
    ask(w, milestone, Asked::Move(to)).await
}

async fn ask(w: &World, milestone: MilestoneId, asked: Asked) -> RequestOutcome {
    with_user(&w.db.app, w.lead, async |c| {
        db::date_changes::request(
            c,
            w.project,
            &RequestInput {
                milestone,
                asked,
                reason: "Assets arrived late".into(),
            },
            w.lead,
            t0(),
        )
        .await
    })
    .await
    .unwrap()
}

async fn decide(w: &World, who: UserId, id: DateChangeId, approve: bool) -> DecideOutcome {
    with_user(&w.db.app, who, async |c| {
        db::date_changes::decide(
            c,
            id,
            approve,
            Some("ok"),
            who,
            t0() + chrono::Duration::hours(3),
        )
        .await
    })
    .await
    .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_refuses_incomplete_plans(pool: PgPool) {
    let w = world(pool).await;
    // Delivery missing.
    sqlx::query("delete from app.milestones where id = $1")
        .bind(w.delivery.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(send(&w).await, SendOutcome::Refused("delivery_required"));
    // Client-facing dates out of order: a late review before an early delivery.
    let late =
        w.s.milestone(
            w.project,
            2,
            "Late delivery",
            MilestoneKind::Delivery,
            d(12, 1),
            d(12, 9),
        )
        .await
        .unwrap();
    let _ = late;
    assert_eq!(send(&w).await, SendOutcome::Refused("dates_out_of_order"));
    // Nothing at all.
    sqlx::query("delete from app.milestones where project_id = $1")
        .bind(w.project.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(send(&w).await, SendOutcome::Refused("empty_plan"));
    let status: String = sqlx::query_scalar("select plan_status from app.projects where id = $1")
        .bind(w.project.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "draft");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_without_a_client_confirmer_gives_a_notice(pool: PgPool) {
    // Plan 3B D8: a project may run with no client login; the studio records confirmations.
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
    // A reviewer who cannot confirm does not count.
    let reviewer_role =
        w.s.role(Side::Client, "Reviewer", None, &[Cap::ProjectView])
            .await
            .unwrap();
    w.s.member(w.project, w.dev, Some(reviewer_role), MemberStatus::Active)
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
    // Someone who can confirm clears the notice.
    w.s.member(w.project, w.riya, Some(w.client_role), MemberStatus::Active)
        .await
        .unwrap();
    assert!(matches!(
        send(&w).await,
        SendOutcome::Sent {
            version: 1,
            no_confirmer: false,
            ..
        }
    ));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resending_supersedes_the_earlier_snapshot(pool: PgPool) {
    let w = world(pool).await;
    assert!(matches!(
        send(&w).await,
        SendOutcome::Sent { version: 1, .. }
    ));
    // Unchanged: the same version stays (review P-9).
    assert!(matches!(
        send(&w).await,
        SendOutcome::Sent { version: 1, .. }
    ));
    // An internal change alone keeps the version too: the client confirms the client-facing
    // plan (review P3-6).
    sqlx::query("update app.milestones set name = 'Modelling and rigging' where id = $1")
        .bind(w.internal.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert!(matches!(
        send(&w).await,
        SendOutcome::Sent { version: 1, .. }
    ));
    // A client-facing change is a new version.
    sqlx::query("update app.milestones set name = 'Layout check' where id = $1")
        .bind(w.review.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert!(matches!(
        send(&w).await,
        SendOutcome::Sent { version: 2, .. }
    ));
    let statuses: Vec<(i32, String)> =
        sqlx::query_as("select version, status from app.plan_snapshots order by version")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        statuses,
        vec![(1, "superseded".to_string()), (2, "sent".to_string())]
    );
    assert_eq!(audit_count(&w, "plan.sent").await, 2);
    // The old version can no longer be confirmed.
    assert_eq!(confirm(&w, w.riya, 1).await, ConfirmOutcome::PlanChanged);
    assert!(matches!(
        confirm(&w, w.riya, 2).await,
        ConfirmOutcome::Confirmed { .. }
    ));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn confirm_locks_client_facing_dates_only(pool: PgPool) {
    let w = world(pool).await;
    send(&w).await;
    let out = confirm(&w, w.riya, 1).await;
    let ConfirmOutcome::Confirmed { locked } = out else {
        panic!("not confirmed: {out:?}")
    };
    assert_eq!(locked.len(), 2);
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
    assert_eq!(agreed(&w, w.delivery).await, Some(d(12, 15)));
    assert_eq!(agreed(&w, w.internal).await, None);
    let plan: (String, Option<UserId>) = sqlx::query_as(
        "select p.plan_status, (select confirmed_by from app.plan_snapshots where project_id = p.id) \
         from app.projects p where p.id = $1",
    )
    .bind(w.project.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .map(|(s, b): (String, Option<uuid::Uuid>)| (s, b.map(UserId)))
    .unwrap();
    assert_eq!(plan, ("confirmed".to_string(), Some(w.riya)));
    assert_eq!(audit_count(&w, "plan.confirmed").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn confirm_keeps_already_agreed_dates_after_reopening(pool: PgPool) {
    let w = confirmed_world(pool).await;
    // The lead adds a second review and the plan goes back to Draft; the old dates stay locked.
    let outcome = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::create(
            c,
            w.project,
            MilestoneId::new(),
            &db::milestones::MilestoneInput {
                name: "Extra review",
                kind: MilestoneKind::Review,
                planned_start: d(12, 12),
                // Appended after the delivery, so its date may not be earlier than the delivery's.
                planned_end: d(12, 15),
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    assert!(matches!(
        outcome,
        db::milestones::EditOutcome::Applied { .. }
    ));
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
    let SendOutcome::Sent { version, .. } = send(&w).await else {
        panic!("not sent")
    };
    assert_eq!(version, 2);
    let ConfirmOutcome::Confirmed { locked } = confirm(&w, w.dev, 2).await else {
        panic!("not confirmed")
    };
    assert_eq!(
        locked.len(),
        1,
        "only the new milestone gets an agreed date"
    );
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
    let statuses: Vec<(i32, String)> =
        sqlx::query_as("select version, status from app.plan_snapshots order by version")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        statuses,
        vec![(1, "superseded".to_string()), (2, "confirmed".to_string())]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn confirming_a_stale_version_is_plan_changed(pool: PgPool) {
    let w = world(pool).await;
    send(&w).await;
    // The lead edits a client-facing date: the sent plan is withdrawn.
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::update(
            c,
            w.review,
            &db::milestones::MilestonePatch {
                planned_end: Some(d(12, 9)),
                ..Default::default()
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(confirm(&w, w.riya, 1).await, ConfirmOutcome::PlanChanged);
    assert_eq!(agreed(&w, w.review).await, None, "nothing locked");
    // A version that was never sent is simply not waiting for confirmation.
    assert_eq!(confirm(&w, w.riya, 9).await, ConfirmOutcome::NotSent);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn confirm_when_not_sent_is_not_sent(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(confirm(&w, w.riya, 1).await, ConfirmOutcome::NotSent);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_confirmations_record_one(pool: PgPool) {
    let w = world(pool).await;
    send(&w).await;
    let (a, b) = tokio::join!(confirm(&w, w.riya, 1), confirm(&w, w.dev, 1));
    let results = [a, b];
    let confirmed = results
        .iter()
        .filter(|r| matches!(r, ConfirmOutcome::Confirmed { .. }))
        .count();
    let already = results
        .iter()
        .filter(|r| **r == ConfirmOutcome::AlreadyConfirmed)
        .count();
    assert_eq!((confirmed, already), (1, 1), "{results:?}");
    assert_eq!(audit_count(&w, "plan.confirmed").await, 1);
    let confirmations: i64 =
        sqlx::query_scalar("select count(*) from app.plan_snapshots where status = 'confirmed'")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(confirmations, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_snapshot_has_no_confirmed_by_or_internal_dates(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let snapshot = with_user(&w.db.app, w.dev, async |c| {
        db::plans::current_for_client(c, w.project).await
    })
    .await
    .unwrap()
    .expect("a confirmed plan");
    assert_eq!(
        (snapshot.version, snapshot.status.as_str()),
        (1, "confirmed")
    );
    let internal = snapshot
        .milestones
        .iter()
        .find(|m| m.kind == MilestoneKind::Internal)
        .unwrap();
    assert_eq!((internal.start, internal.due), (None, None));
    let review = snapshot
        .milestones
        .iter()
        .find(|m| m.kind == MilestoneKind::Review)
        .unwrap();
    assert_eq!(review.due, Some(d(12, 10)));
    // The studio view additionally knows who confirmed.
    let studio = with_user(&w.db.app, w.lead, async |c| {
        db::plans::current_for_studio(c, w.project).await
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(studio.confirmed_by, Some(w.riya));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn date_change_request_rules(pool: PgPool) {
    let w = world(pool).await;
    // Not agreed yet.
    assert_eq!(
        request(&w, w.review, d(12, 12)).await,
        RequestOutcome::Refused("not_agreed")
    );
    send(&w).await;
    confirm(&w, w.riya, 1).await;
    assert_eq!(
        request(&w, w.review, d(12, 10)).await,
        RequestOutcome::Refused("same_date")
    );
    // Earlier than the planned end is refused; at the planned end is fine (re-plan first).
    assert_eq!(
        request(&w, w.review, d(12, 9)).await,
        RequestOutcome::Refused("earlier_than_planned_end")
    );
    assert_eq!(
        request(&w, w.internal, d(12, 9)).await,
        RequestOutcome::Refused("not_agreed")
    );
    let created = request(&w, w.review, d(12, 12)).await;
    assert!(matches!(created, RequestOutcome::Created(_)), "{created:?}");
    assert_eq!(
        request(&w, w.review, d(12, 14)).await,
        RequestOutcome::Refused("request_pending")
    );
    assert_eq!(audit_count(&w, "date_change.requested").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn approve_changes_only_agreed_date_and_clears_pending(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let RequestOutcome::Created(id) = request(&w, w.review, d(12, 12)).await else {
        panic!("not created")
    };
    let facts = with_user(&w.db.app, w.lead, async |c| {
        db::projects::facts(c, w.project).await
    })
    .await
    .unwrap()
    .unwrap();
    assert!(facts.pending_date_change);
    assert_eq!(decide(&w, w.riya, id, true).await, DecideOutcome::Approved);
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 12)));
    let planned_end: NaiveDate =
        sqlx::query_scalar("select planned_end from app.milestones where id = $1")
            .bind(w.review.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(planned_end, d(12, 10), "planned dates are not moved");
    let facts = with_user(&w.db.app, w.lead, async |c| {
        db::projects::facts(c, w.project).await
    })
    .await
    .unwrap()
    .unwrap();
    assert!(!facts.pending_date_change);
    assert_eq!(audit_count(&w, "date_change.approved").await, 1);
    // A new request is possible again.
    assert!(matches!(
        request(&w, w.review, d(12, 15)).await,
        RequestOutcome::Created(_)
    ));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn decline_leaves_dates(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let RequestOutcome::Created(id) = request(&w, w.review, d(12, 12)).await else {
        panic!("not created")
    };
    assert_eq!(decide(&w, w.dev, id, false).await, DecideOutcome::Declined);
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
    assert_eq!(audit_count(&w, "date_change.declined").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn double_decide_is_already_decided(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let RequestOutcome::Created(id) = request(&w, w.review, d(12, 12)).await else {
        panic!("not created")
    };
    assert_eq!(decide(&w, w.riya, id, true).await, DecideOutcome::Approved);
    assert_eq!(
        decide(&w, w.dev, id, false).await,
        DecideOutcome::AlreadyDecided
    );
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 12)));
    assert_eq!(
        decide(&w, w.dev, DateChangeId::new(), true).await,
        DecideOutcome::NotFound
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_decisions_one_wins(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let RequestOutcome::Created(id) = request(&w, w.review, d(12, 12)).await else {
        panic!("not created")
    };
    let (a, b) = tokio::join!(decide(&w, w.riya, id, true), decide(&w, w.dev, id, false));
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
    let decisions: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action in ('date_change.approved', 'date_change.declined')",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(decisions, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdrawing_a_pending_request(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let RequestOutcome::Created(id) = request(&w, w.review, d(12, 12)).await else {
        panic!("not created")
    };
    let withdrawn = with_user(&w.db.app, w.lead, async |c| {
        db::date_changes::withdraw(c, id, w.lead, t0()).await
    })
    .await
    .unwrap();
    assert!(withdrawn);
    assert_eq!(decide(&w, w.riya, id, true).await, DecideOutcome::Withdrawn);
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn approval_is_refused_when_planned_end_moved_past_the_new_date(pool: PgPool) {
    let w = confirmed_world(pool).await;
    // Request an earlier agreed date (planned end 10 -> request 10 is the same; use delivery 15).
    // The delivery is planned to end on the 15th; first finish the plan earlier, then ask for the 13th.
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::update(
            c,
            w.delivery,
            &db::milestones::MilestonePatch {
                planned_end: Some(d(12, 13)),
                ..Default::default()
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    let RequestOutcome::Created(id) = request(&w, w.delivery, d(12, 13)).await else {
        panic!("not created")
    };
    // Before the decision the lead stretches the plan again, up to the still-agreed 15th:
    // refused (CLIENT-13), it would leave the client a request nobody can approve.
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::update(
            c,
            w.delivery,
            &db::milestones::MilestonePatch {
                planned_end: Some(d(12, 15)),
                ..Default::default()
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(out, db::milestones::EditOutcome::Refused("request_pending"));
    // Dates that got past it some other way (before this rule) are still refused at the decision.
    let stretch = async |day: u32| {
        sqlx::query("update app.milestones set planned_end = $2 where id = $1")
            .bind(w.delivery.as_uuid())
            .bind(d(12, day))
            .execute(&w.db.admin)
            .await
            .unwrap();
    };
    stretch(15).await;
    assert_eq!(
        decide(&w, w.riya, id, true).await,
        DecideOutcome::Refused("planned_end_after_new_date")
    );
    assert_eq!(agreed(&w, w.delivery).await, Some(d(12, 15)));
    stretch(13).await;
    assert_eq!(decide(&w, w.riya, id, true).await, DecideOutcome::Approved);
}

async fn edit(
    w: &World,
    id: MilestoneId,
    patch: db::milestones::MilestonePatch<'_>,
) -> db::milestones::EditOutcome {
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::update(c, id, &patch, t0()).await
    })
    .await
    .unwrap()
}

async fn delete(w: &World, id: MilestoneId) -> db::milestones::EditOutcome {
    with_user(&w.db.app, w.lead, async |c| {
        db::milestones::delete(c, id, t0()).await
    })
    .await
    .unwrap()
}

async fn plan_status(w: &World) -> String {
    sqlx::query_scalar("select plan_status from app.projects where id = $1")
        .bind(w.project.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn exists(w: &World, id: MilestoneId) -> bool {
    sqlx::query_scalar("select exists (select 1 from app.milestones where id = $1)")
        .bind(id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn kind_of(w: &World, id: MilestoneId) -> String {
    sqlx::query_scalar("select kind from app.milestones where id = $1")
        .bind(id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_agreed_milestone_is_not_made_internal_or_deleted_by_an_edit(pool: PgPool) {
    // Review C-2: making it internal used to erase the agreed date silently.
    let w = confirmed_world(pool).await;
    let out = edit(
        &w,
        w.review,
        db::milestones::MilestonePatch {
            kind: Some(MilestoneKind::Internal),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(out, db::milestones::EditOutcome::Refused("date_locked"));
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
    assert_eq!(kind_of(&w, w.review).await, "review");
    assert_eq!(
        delete(&w, w.review).await,
        db::milestones::EditOutcome::Refused("date_locked")
    );
    assert!(exists(&w, w.review).await);
    assert_eq!(plan_status(&w).await, "confirmed");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn without_an_agreed_date_kind_changes_and_deletes_are_direct(pool: PgPool) {
    let w = world(pool).await;
    let out = edit(
        &w,
        w.review,
        db::milestones::MilestonePatch {
            kind: Some(MilestoneKind::Internal),
            ..Default::default()
        },
    )
    .await;
    assert!(
        matches!(out, db::milestones::EditOutcome::Applied { .. }),
        "{out:?}"
    );
    assert!(matches!(
        delete(&w, w.review).await,
        db::milestones::EditOutcome::Applied { .. }
    ));
    assert!(!exists(&w, w.review).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_approved_removal_deletes_the_milestone_and_keeps_the_history(pool: PgPool) {
    // Review P-1 / C-2 / B2-3: removal is a client-approved request, and the decided request
    // survives the milestone it was about.
    let w = confirmed_world(pool).await;
    w.s.task(w.review, 0, "Blocking", d(12, 6), d(12, 7), Some(w.lead))
        .await
        .unwrap();
    let RequestOutcome::Created(id) = ask(&w, w.review, Asked::Remove).await else {
        panic!("not created")
    };
    // One pending request per milestone, whatever its kind.
    assert_eq!(
        request(&w, w.review, d(12, 12)).await,
        RequestOutcome::Refused("request_pending")
    );
    assert!(
        exists(&w, w.review).await,
        "nothing changes before the client decides"
    );
    assert_eq!(decide(&w, w.riya, id, true).await, DecideOutcome::Approved);
    assert!(!exists(&w, w.review).await);
    assert_eq!(
        plan_status(&w).await,
        "draft",
        "removing a client milestone reopens the plan"
    );
    for who in [w.lead, w.riya] {
        let rows = with_user(&w.db.app, who, async |c| {
            db::date_changes::list(c, w.project).await
        })
        .await
        .unwrap();
        assert_eq!(rows.len(), 1);
        let r = &rows[0];
        assert_eq!(
            (
                r.kind,
                r.milestone_id,
                r.milestone_name.as_str(),
                r.status.as_str(),
                r.from_date,
                r.to_date
            ),
            (
                ChangeKind::Remove,
                None,
                "Layout review",
                "approved",
                d(12, 10),
                None
            )
        );
    }
    assert_eq!(audit_count(&w, "date_change.approved").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_declined_removal_keeps_the_milestone(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let RequestOutcome::Created(id) = ask(&w, w.review, Asked::Remove).await else {
        panic!("not created")
    };
    assert_eq!(decide(&w, w.dev, id, false).await, DecideOutcome::Declined);
    assert!(exists(&w, w.review).await);
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
    assert_eq!(plan_status(&w).await, "confirmed");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_approved_make_internal_drops_the_agreed_date(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let RequestOutcome::Created(id) = ask(&w, w.review, Asked::MakeInternal).await else {
        panic!("not created")
    };
    assert_eq!(decide(&w, w.riya, id, true).await, DecideOutcome::Approved);
    assert_eq!(kind_of(&w, w.review).await, "internal");
    assert_eq!(agreed(&w, w.review).await, None);
    assert_eq!(plan_status(&w).await, "draft");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn removal_requests_need_an_agreed_date_and_never_touch_the_delivery(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(
        ask(&w, w.review, Asked::Remove).await,
        RequestOutcome::Refused("not_agreed")
    );
    send(&w).await;
    confirm(&w, w.riya, 1).await;
    assert_eq!(
        ask(&w, w.delivery, Asked::Remove).await,
        RequestOutcome::Refused("delivery_required")
    );
    assert_eq!(
        ask(&w, w.delivery, Asked::MakeInternal).await,
        RequestOutcome::Refused("delivery_required")
    );
    assert_eq!(
        ask(&w, w.internal, Asked::Remove).await,
        RequestOutcome::Refused("not_agreed")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn requests_and_approvals_wait_while_a_plan_is_sent(pool: PgPool) {
    // Review B2-2: approving while Sent changed live dates under the snapshot the client confirms.
    let w = confirmed_world(pool).await;
    let RequestOutcome::Created(id) = request(&w, w.review, d(12, 12)).await else {
        panic!("not created")
    };
    // The lead adds a client milestone (the plan reopens) and sends the plan again.
    let added = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::create(
            c,
            w.project,
            MilestoneId::new(),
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
    assert!(matches!(
        send(&w).await,
        SendOutcome::Sent { version: 2, .. }
    ));
    assert_eq!(
        decide(&w, w.riya, id, true).await,
        DecideOutcome::Refused("plan_sent")
    );
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
    assert_eq!(
        request(&w, w.delivery, d(12, 20)).await,
        RequestOutcome::Refused("plan_sent")
    );
    assert_eq!(
        ask(&w, w.delivery, Asked::Remove).await,
        RequestOutcome::Refused("plan_sent")
    );
    // Declining changes nothing, so it is allowed.
    assert_eq!(decide(&w, w.riya, id, false).await, DecideOutcome::Declined);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn confirm_checks_the_sent_snapshot_against_the_live_plan(pool: PgPool) {
    // Review B2-2: confirmation locks what the client was shown, never something else.
    let w = world(pool).await;
    send(&w).await;
    // Renaming the internal milestone and status changes are not part of what the client confirms.
    sqlx::query(
        "update app.milestones set name = 'Sculpting', status = 'in_progress' where id = $1",
    )
    .bind(w.internal.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    // A client-facing change that bypassed the normal paths is.
    sqlx::query("update app.milestones set planned_end = '2026-12-09' where id = $1")
        .bind(w.review.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(confirm(&w, w.riya, 1).await, ConfirmOutcome::PlanChanged);
    assert_eq!(agreed(&w, w.review).await, None, "nothing locked");
    sqlx::query("update app.milestones set planned_end = '2026-12-10' where id = $1")
        .bind(w.review.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert!(matches!(
        confirm(&w, w.riya, 1).await,
        ConfirmOutcome::Confirmed { .. }
    ));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_move_must_keep_client_facing_dates_in_order(pool: PgPool) {
    // Review P-5 / B2-4: a review could be moved past the final delivery.
    let w = confirmed_world(pool).await;
    assert_eq!(
        request(&w, w.review, d(12, 16)).await,
        RequestOutcome::Refused("dates_out_of_order")
    );
    let RequestOutcome::Created(review_move) = request(&w, w.review, d(12, 14)).await else {
        panic!("not created")
    };
    // The delivery may not be asked for the 13th while the client holds the review's 14th: approving
    // one would make the other impossible (CLIENT-13).
    edit(
        &w,
        w.delivery,
        db::milestones::MilestonePatch {
            planned_end: Some(d(12, 13)),
            ..Default::default()
        },
    )
    .await;
    assert_eq!(
        request(&w, w.delivery, d(12, 13)).await,
        RequestOutcome::Refused("strands_request")
    );
    // Something outside the normal paths agreed the 13th all the same: the review's move would now
    // put it after the delivery.
    w.s.agree(w.delivery, d(12, 13)).await.unwrap();
    assert_eq!(
        decide(&w, w.riya, review_move, true).await,
        DecideOutcome::Refused("dates_out_of_order")
    );
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 10)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_request_about_a_date_that_is_no_longer_agreed_cannot_be_approved(pool: PgPool) {
    let w = confirmed_world(pool).await;
    let RequestOutcome::Created(id) = request(&w, w.review, d(12, 12)).await else {
        panic!("not created")
    };
    // Something outside the normal paths moved the agreed date while the request was open.
    w.s.agree(w.review, d(12, 11)).await.unwrap();
    assert_eq!(
        decide(&w, w.riya, id, true).await,
        DecideOutcome::Refused("request_stale")
    );
    assert_eq!(agreed(&w, w.review).await, Some(d(12, 11)));
    // It is still pending: a decline is allowed and records the decision.
    assert_eq!(decide(&w, w.riya, id, false).await, DecideOutcome::Declined);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_edit_cannot_give_an_unagreed_milestone_an_agreed_date(pool: PgPool) {
    let w = world(pool).await;
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::update(
            c,
            w.review,
            &db::milestones::MilestonePatch {
                agreed_date: Some(Some(d(12, 10))),
                ..Default::default()
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(out, db::milestones::EditOutcome::Refused("date_locked"));
    assert_eq!(agreed(&w, w.review).await, None);
    // Not even together with a kind change, which skips the date rules.
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::milestones::update(
            c,
            w.internal,
            &db::milestones::MilestonePatch {
                kind: Some(MilestoneKind::Review),
                agreed_date: Some(Some(d(12, 5))),
                ..Default::default()
            },
            t0(),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(out, db::milestones::EditOutcome::Refused("date_locked"));
    assert_eq!(agreed(&w, w.internal).await, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_agreed_date_cannot_be_inserted_outside_the_change_window(pool: PgPool) {
    let w = world(pool).await;
    let res = sqlx::query(
        "insert into app.milestones (studio_id, project_id, position, name, kind, planned_start, planned_end, agreed_date) \
         values ($1, $2, 9, 'Sneaky', 'review', '2026-12-01', '2026-12-02', '2026-12-02')",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .execute(&w.db.admin)
    .await;
    let err = res.unwrap_err();
    assert!(err.to_string().contains("agreed_date_locked"), "{err}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delay_flag_days_late_is_arrived_minus_expected(pool: PgPool) {
    let w = world(pool).await;
    let flag = |expected: NaiveDate, arrived: NaiveDate, milestone: Option<MilestoneId>| NewFlag {
        project: w.project,
        milestone,
        expected_on: expected,
        arrived_on: arrived,
        note: "Feedback two days late",
        by: w.lead,
    };
    let (created, on_time, foreign) = with_user(&w.db.app, w.lead, async |c| {
        let created =
            db::delay_flags::create(c, &flag(d(12, 2), d(12, 4), Some(w.review)), t0()).await?;
        let on_time = db::delay_flags::create(c, &flag(d(12, 4), d(12, 4), None), t0()).await?;
        let foreign =
            db::delay_flags::create(c, &flag(d(12, 2), d(12, 4), Some(MilestoneId::new())), t0())
                .await?;
        Ok::<_, sqlx::Error>((created, on_time, foreign))
    })
    .await
    .unwrap();
    assert!(matches!(created, FlagOutcome::Created(_)));
    assert_eq!(on_time, FlagOutcome::Refused("not_late"));
    assert_eq!(foreign, FlagOutcome::NotFound);
    let rows = with_user(&w.db.app, w.lead, async |c| {
        db::delay_flags::list(c, w.project).await
    })
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].days_late, rows[0].source.as_str()), (2, "manual"));
    assert_eq!(rows[0].milestone_name.as_deref(), Some("Layout review"));
    // Clients read nothing from that table.
    let seen = with_user(&w.db.app, w.riya, async |c| {
        db::delay_flags::list(c, w.project).await
    })
    .await
    .unwrap();
    assert!(seen.is_empty());
}
