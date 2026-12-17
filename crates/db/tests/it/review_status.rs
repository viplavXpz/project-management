//! Plan 4 Slice D (SD1): automatic review status, share/unshare/release/withdraw against the
//! review, the facts planning reads, and the three 0023 schema fixes. Every call runs through
//! `with_user` in the person's own RLS context.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::milestones::{self, StatusOutcome};
use db::review_state;
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::rounds::{self, ApproveOutcome, SendInput, SendOutcome};
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion, StudioFixture, TestDb};
use db::tx::with_user;
use db::versions::{self, FileRef, ItemInput, Outcome};
use domain::ids::{FileId, MilestoneId, ProjectId, SlotId, UserId, VersionId};
use domain::media::VersionKind;
use domain::on_behalf::{Agreement, Channel};
use domain::planning::{ClientReview, MilestoneKind, WorkStatus};
use domain::principal::Side;
use domain::review::{ClientPowers, ReviewState};
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

/// 09:00 UTC (14:30 IST) on `day` December 2026.
fn t(day: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, 9, 0, 0).unwrap()
}

const LEAD_POWERS: ClientPowers = ClientPowers {
    comment: true,
    send: true,
    approve: true,
    request_extra: true,
};

struct W {
    db: TestDb,
    s: StudioFixture,
    #[allow(dead_code)]
    roles: BuiltinRoles,
    lead: UserId,
    cl: UserId,
    rv: UserId,
    p1: ProjectId,
    /// Review milestones at positions 1 and 2, the Delivery milestone at 3, internal at 4.
    m1: MilestoneId,
    m2: MilestoneId,
    md: MilestoneId,
    mi: MilestoneId,
}

async fn w(pool: PgPool) -> W {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lead = s
        .staff("Lena Lead", "lena@xperie.nz", roles.lead)
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let cl = s.client(kestrel, "Riya", "riya@kestrel.com").await.unwrap();
    let rv = s.client(kestrel, "Asha", "asha@kestrel.com").await.unwrap();
    let p1 = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    sqlx::query("update app.projects set created_at = '2026-11-01T00:00:00Z' where id = $1")
        .bind(p1.as_uuid())
        .execute(&db.admin)
        .await
        .unwrap();
    s.assign(p1, lead).await.unwrap();
    s.member(p1, cl, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.member(p1, rv, Some(roles.client_reviewer), MemberStatus::Active)
        .await
        .unwrap();
    let m1 = s
        .milestone(
            p1,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(11, 25),
            d(12, 1),
        )
        .await
        .unwrap();
    let m2 = s
        .milestone(
            p1,
            2,
            "Final look",
            MilestoneKind::Review,
            d(12, 2),
            d(12, 12),
        )
        .await
        .unwrap();
    let md = s
        .milestone(
            p1,
            3,
            "Delivery",
            MilestoneKind::Delivery,
            d(12, 13),
            d(12, 20),
        )
        .await
        .unwrap();
    let mi = s
        .milestone(p1, 4, "Grade", MilestoneKind::Internal, d(12, 2), d(12, 6))
        .await
        .unwrap();
    W {
        db,
        s,
        roles,
        lead,
        cl,
        rv,
        p1,
        m1,
        m2,
        md,
        mi,
    }
}

fn agreed(on: NaiveDate) -> Agreement {
    Agreement {
        via: Channel::Call,
        agreed_on: on,
        note: "Approved on the review call.".into(),
    }
}

impl W {
    async fn image(&self, name: &str) -> Uuid {
        self.s
            .file(NewFile {
                media_kind: "image",
                source_format: "png",
                content_type: "image/png",
                ..NewFile::ready(self.p1, "review", name, self.lead)
            })
            .await
            .unwrap()
    }

    /// An internal review version of `m` with one item (a new slot unless `slot` is given).
    async fn review_version(
        &self,
        m: MilestoneId,
        number: i32,
        slot: Option<Uuid>,
        file: Uuid,
    ) -> (VersionId, Uuid) {
        let slot = match slot {
            Some(s) => s,
            None => self
                .s
                .slot(m, number, &format!("Hero {}", Uuid::now_v7()), self.lead)
                .await
                .unwrap(),
        };
        // Numbers are per milestone over every kind of version.
        let number: i32 = sqlx::query_scalar(
            "select coalesce(max(number), 0) + 1 from app.versions where milestone_id = $1",
        )
        .bind(m.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .unwrap();
        let v = self
            .s
            .version(NewVersion {
                items: &[(slot, file)],
                ..NewVersion::internal(m, number, self.lead)
            })
            .await
            .unwrap();
        (VersionId(v), slot)
    }

    async fn item_of(&self, v: VersionId) -> Uuid {
        sqlx::query_scalar("select id from app.version_items where version_id = $1")
            .bind(v.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    async fn share(&self, v: VersionId, now: DateTime<Utc>) -> Outcome<i32> {
        let (p1, lead) = (self.p1, self.lead);
        with_user(&self.db.app, lead, async |c| {
            versions::share(c, p1, v, lead, now).await
        })
        .await
        .unwrap()
    }

    async fn unshare(&self, v: VersionId) -> Outcome<()> {
        let (p1, lead) = (self.p1, self.lead);
        with_user(&self.db.app, lead, async |c| {
            versions::unshare(c, p1, v, lead, t(9)).await
        })
        .await
        .unwrap()
    }

    async fn approve(&self, v: VersionId, now: DateTime<Utc>) -> ApproveOutcome {
        let (p1, cl) = (self.p1, self.cl);
        with_user(&self.db.app, cl, async |c| {
            rounds::approve_version(c, p1, cl, v, now).await
        })
        .await
        .unwrap()
    }

    async fn record_approval(&self, v: VersionId, now: DateTime<Utc>) -> ApproveOutcome {
        let (p1, lead) = (self.p1, self.lead);
        with_user(&self.db.app, lead, async |c| {
            rounds::record_approval(c, p1, lead, &agreed(d(12, 3)), v, now).await
        })
        .await
        .unwrap()
        .0
    }

    async fn reopen(&self, m: MilestoneId, reason: &str) -> Outcome<()> {
        let lead = self.lead;
        let reason = reason.to_string();
        with_user(&self.db.app, lead, async |c| {
            milestones::reopen_review(c, m, &reason, lead, t(8)).await
        })
        .await
        .unwrap()
    }

    async fn set_status(&self, m: MilestoneId, s: WorkStatus) -> StatusOutcome {
        with_user(&self.db.app, self.lead, async |c| {
            milestones::set_status(c, m, s, t(4)).await
        })
        .await
        .unwrap()
    }

    async fn status(&self, m: MilestoneId) -> (String, Option<DateTime<Utc>>) {
        sqlx::query_as("select status, completed_at from app.milestones where id = $1")
            .bind(m.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    async fn due_and_opened(&self, v: VersionId) -> (Option<NaiveDate>, Option<DateTime<Utc>>) {
        sqlx::query_as("select feedback_due_on, review_opened_at from app.versions where id = $1")
            .bind(v.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    async fn delivered_at(&self) -> Option<DateTime<Utc>> {
        sqlx::query_scalar("select delivered_at from app.projects where id = $1")
            .bind(self.p1.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    async fn confirm_plan(&self) {
        sqlx::query("update app.projects set plan_status = 'confirmed' where id = $1")
            .bind(self.p1.as_uuid())
            .execute(&self.db.admin)
            .await
            .unwrap();
    }

    /// A final on the Delivery milestone with one ready master; not released.
    async fn ready_final(&self) -> VersionId {
        let master = self
            .s
            .file(NewFile::ready(self.p1, "final", "master.mov", self.lead))
            .await
            .unwrap();
        let slot = SlotId(self.s.slot(self.md, 50, "Master", self.lead).await.unwrap());
        let (p1, md, lead) = (self.p1, self.md, self.lead);
        with_user(&self.db.app, lead, async |c| {
            let Outcome::Done(v) =
                versions::create(c, p1, md, VersionKind::Final, None, lead, t(1)).await?
            else {
                panic!("final not created");
            };
            let item = ItemInput {
                slot,
                file: FileRef::Uploaded(FileId(master)),
            };
            assert_eq!(
                versions::put_item(c, p1, v, item, lead, t(1)).await?,
                Outcome::Done(())
            );
            Ok::<_, sqlx::Error>(v)
        })
        .await
        .unwrap()
    }

    async fn release(&self, v: VersionId, now: DateTime<Utc>) -> Outcome<()> {
        let (p1, lead) = (self.p1, self.lead);
        with_user(&self.db.app, lead, async |c| {
            versions::release(c, p1, v, lead, now).await
        })
        .await
        .unwrap()
    }

    async fn withdraw(&self, v: VersionId) -> Outcome<()> {
        let (p1, lead) = (self.p1, self.lead);
        with_user(&self.db.app, lead, async |c| {
            versions::withdraw(c, p1, v, "Wrong grade on the master.", lead, t(16)).await
        })
        .await
        .unwrap()
    }

    async fn audit_actions(&self) -> Vec<(String, serde_json::Value)> {
        sqlx::query_as("select action, data from app.audit_events order by at, id")
            .fetch_all(&self.db.admin)
            .await
            .unwrap()
    }
}

// ---------------------------------------------------------------------------------------------
// Share and the automatic status (D18, D19, D20)
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn share_opens_review_and_stamps_due(pool: PgPool) {
    let w = w(pool).await;
    // Monday 7 Dec is a holiday; Sunday is not a working day (Mon–Sat by default).
    sqlx::query(
        "insert into app.holidays (studio_id, on_date, name) values ($1, $2, 'Studio day')",
    )
    .bind(w.s.id.as_uuid())
    .bind(d(12, 7))
    .execute(&w.db.admin)
    .await
    .unwrap();
    let file = w.image("a1.png").await;
    let (v1, _) = w.review_version(w.m1, 1, None, file).await;
    assert_eq!(w.status(w.m1).await.0, "not_started");

    // Shared on Saturday 5 Dec: the milestone was due 1 Dec, the next working day is Tue 8 Dec.
    assert_eq!(w.share(v1, t(5)).await, Outcome::Done(1));
    assert_eq!(w.status(w.m1).await.0, "in_progress");
    assert_eq!(w.due_and_opened(v1).await, (Some(d(12, 8)), Some(t(5))));

    // SPEC-7: unshared and shared again later: the review opens afresh, with a new due day.
    assert_eq!(w.unshare(v1).await, Outcome::Done(()));
    assert_eq!(w.due_and_opened(v1).await, (None, None));
    assert_eq!(w.share(v1, t(10)).await, Outcome::Done(1));
    assert_eq!(w.due_and_opened(v1).await, (Some(d(12, 11)), Some(t(10))));

    // A milestone due later than the next working day keeps its own due date.
    let (v2, _) = w
        .review_version(w.m2, 1, None, w.image("b1.png").await)
        .await;
    assert_eq!(w.share(v2, t(1)).await, Outcome::Done(1));
    assert_eq!(w.due_and_opened(v2).await.0, Some(d(12, 12)));

    // The status change is audited as the review's, with before and after.
    let audit = w.audit_actions().await;
    let status: Vec<_> = audit
        .iter()
        .filter(|(a, data)| a == "milestone.status" && data["by"] == "review")
        .collect();
    assert_eq!(status.len(), 2, "{status:?}");
    assert_eq!(status[0].1["before"]["status"], "not_started");
    assert_eq!(status[0].1["after"]["status"], "in_progress");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn share_after_approval_refused_until_reopened(pool: PgPool) {
    let w = w(pool).await;
    let (v1, slot) = w
        .review_version(w.m1, 1, None, w.image("a1.png").await)
        .await;
    assert_eq!(w.share(v1, t(1)).await, Outcome::Done(1));
    assert_eq!(
        w.approve(v1, t(2)).await,
        ApproveOutcome::Approved {
            milestone_done: true
        }
    );
    assert_eq!(w.status(w.m1).await.0, "done");

    let (v2, _) = w
        .review_version(w.m1, 2, Some(slot), w.image("a2.png").await)
        .await;
    assert_eq!(w.share(v2, t(3)).await, Outcome::Refused("review_approved"));

    assert_eq!(
        w.reopen(w.m1, "The client wants one more pass.").await,
        Outcome::Done(())
    );
    assert_eq!(w.share(v2, t(9)).await, Outcome::Done(2));
    assert_eq!(w.status(w.m1).await.0, "in_progress");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn share_of_an_already_approved_version_completes_the_review(pool: PgPool) {
    // After a reopen, a version whose every item is already approved (carried over) is
    // complete as soon as it is shared: the milestone is Done again, never stuck In progress.
    let w = w(pool).await;
    let file = w.image("a1.png").await;
    let (v1, slot) = w.review_version(w.m1, 1, None, file).await;
    w.share(v1, t(1)).await;
    w.approve(v1, t(2)).await;
    assert_eq!(w.reopen(w.m1, "Check it again").await, Outcome::Done(()));
    let (v2, _) = w.review_version(w.m1, 2, Some(slot), file).await;
    assert_eq!(w.share(v2, t(9)).await, Outcome::Done(2));
    assert_eq!(w.status(w.m1).await.0, "done");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reopen_review_sets_in_progress_and_keeps_approvals(pool: PgPool) {
    let w = w(pool).await;
    let (v1, _) = w
        .review_version(w.m1, 1, None, w.image("a1.png").await)
        .await;
    w.share(v1, t(1)).await;
    // Not complete yet: nothing to reopen.
    assert_eq!(
        w.reopen(w.m1, "Again").await,
        Outcome::Refused("review_not_complete")
    );
    // Not a review milestone.
    assert_eq!(
        w.reopen(w.mi, "Again").await,
        Outcome::Refused("review_not_complete")
    );
    w.approve(v1, t(2)).await;
    assert_eq!(
        w.reopen(w.m1, "   ").await,
        Outcome::Refused("note_required")
    );
    assert_eq!(
        w.reopen(w.m1, &"x".repeat(501)).await,
        Outcome::Refused("note_too_long")
    );
    assert_eq!(w.reopen(w.m1, " One more pass. ").await, Outcome::Done(()));

    let (status, completed) = w.status(w.m1).await;
    assert_eq!((status.as_str(), completed), ("in_progress", None));
    let (at, reason): (Option<DateTime<Utc>>, Option<String>) = sqlx::query_as(
        "select review_reopened_at, review_reopen_reason from app.milestones where id = $1",
    )
    .bind(w.m1.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (at, reason.as_deref()),
        (Some(t(8)), Some("One more pass."))
    );
    let approvals: i64 =
        sqlx::query_scalar("select count(*) from app.approvals where milestone_id = $1")
            .bind(w.m1.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(approvals, 1, "a reopen keeps the approvals (D17)");

    let audit = w.audit_actions().await;
    let reopened: Vec<_> = audit
        .iter()
        .filter(|(a, _)| a == "review.reopened")
        .collect();
    assert_eq!(reopened.len(), 1);
    assert_eq!(reopened[0].1["reason"], "One more pass.");
    assert_eq!(reopened[0].1["before"]["status"], "done");
    assert_eq!(reopened[0].1["after"]["status"], "in_progress");

    let kinds: Vec<(String, Uuid, serde_json::Value)> = sqlx::query_as(
        "select kind, subject_id, facts from app.project_history where project_id = $1 order by at",
    )
    .bind(w.p1.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    let reopen = kinds
        .iter()
        .find(|(k, _, _)| k == "review_reopened")
        .unwrap();
    assert_eq!(reopen.1, w.m1.as_uuid());
    assert_eq!(reopen.2["milestone_name"], "Layout review");
    // The client reads the reason in the history (ReviewEventFacts.reason).
    assert_eq!(reopen.2["reason"], "One more pass.");

    // Reopened once already: not complete-and-done any more.
    assert_eq!(
        w.reopen(w.m1, "Again").await,
        Outcome::Refused("review_not_complete")
    );
}

// ---------------------------------------------------------------------------------------------
// Unshare (D24)
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unshare_refused_once_client_started(pool: PgPool) {
    let w = w(pool).await;
    let (v1, _) = w
        .review_version(w.m1, 1, None, w.image("a1.png").await)
        .await;
    w.share(v1, t(1)).await;
    // Nothing from the client yet: a wrong share can be taken back.
    assert_eq!(w.unshare(v1).await, Outcome::Done(()));
    w.share(v1, t(2)).await;
    let item = w.item_of(v1).await;
    w.s.comment(NewComment::draft(item, w.rv)).await.unwrap();
    assert_eq!(w.unshare(v1).await, Outcome::Refused("client_reviewing"));

    // A round alone (recorded ones included) is enough too.
    let (v2, _) = w
        .review_version(w.m2, 1, None, w.image("b1.png").await)
        .await;
    w.share(v2, t(2)).await;
    w.s.round(v2.as_uuid(), 1, w.cl, false, None).await.unwrap();
    assert_eq!(w.unshare(v2).await, Outcome::Refused("client_reviewing"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unshare_refused_with_logged_feedback(pool: PgPool) {
    let w = w(pool).await;
    let (v1, _) = w
        .review_version(w.m1, 1, None, w.image("a1.png").await)
        .await;
    w.share(v1, t(1)).await;
    let item = w.item_of(v1).await;
    w.s.logged_comment(item, w.lead, "Said on the call: darker cap")
        .await
        .unwrap();
    assert_eq!(
        w.unshare(v1).await,
        Outcome::Refused("logged_feedback_pending")
    );
}

// ---------------------------------------------------------------------------------------------
// Manual status (D18)
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn manual_status_refused_on_every_review_milestone(pool: PgPool) {
    let w = w(pool).await;
    // m1 has no portal version at all; m2 has a shared one.
    let (v2, _) = w
        .review_version(w.m2, 1, None, w.image("b1.png").await)
        .await;
    w.share(v2, t(1)).await;
    for m in [w.m1, w.m2] {
        for s in [
            WorkStatus::NotStarted,
            WorkStatus::InProgress,
            WorkStatus::Done,
        ] {
            assert_eq!(
                w.set_status(m, s).await,
                StatusOutcome::Refused("review_status_automatic")
            );
        }
    }
    // An internal milestone still takes a manual status.
    assert_eq!(
        w.set_status(w.mi, WorkStatus::Done).await,
        StatusOutcome::Applied
    );
    assert_eq!(w.status(w.mi).await.0, "done");

    // A review milestone set Done by hand before 0022 stays Done, and stays put.
    sqlx::query("update app.milestones set status = 'done', completed_at = now() where id = $1")
        .bind(w.m1.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        w.set_status(w.m1, WorkStatus::InProgress).await,
        StatusOutcome::Refused("review_status_automatic")
    );
    assert_eq!(w.status(w.m1).await.0, "done");
}

// ---------------------------------------------------------------------------------------------
// Release (D23)
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn release_needs_final_review_approval_recorded_or_given(pool: PgPool) {
    // Given in the portal by the client lead.
    let w = w(pool.clone()).await;
    w.confirm_plan().await;
    let (vd, _) = w
        .review_version(w.md, 1, None, w.image("d1.png").await)
        .await;
    w.share(vd, t(1)).await;
    let fin = w.ready_final().await;
    assert_eq!(w.release(fin, t(2)).await, Outcome::Refused("not_approved"));
    w.approve(vd, t(3)).await;
    assert_eq!(w.release(fin, t(4)).await, Outcome::Done(()));
    let (status, completed) = w.status(w.md).await;
    assert_eq!((status.as_str(), completed), ("done", Some(t(4))));
    assert_eq!(w.delivered_at().await, Some(t(4)));
    let audit = w.audit_actions().await;
    assert!(
        audit.iter().any(|(a, data)| a == "milestone.status"
            && data["by"] == "release"
            && data["after"]["status"] == "done"),
        "{audit:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn release_after_a_recorded_approval(pool: PgPool) {
    let w = w(pool).await;
    let (vd, _) = w
        .review_version(w.md, 1, None, w.image("d1.png").await)
        .await;
    w.share(vd, t(1)).await;
    let fin = w.ready_final().await;
    assert!(matches!(
        w.record_approval(vd, t(3)).await,
        ApproveOutcome::Approved { .. }
    ));
    // B2-7: the plan was never confirmed, so nothing is delivered yet.
    assert_eq!(
        w.release(fin, t(4)).await,
        Outcome::Refused("plan_not_confirmed")
    );
    w.confirm_plan().await;
    assert_eq!(w.release(fin, t(4)).await, Outcome::Done(()));
    assert_eq!(w.status(w.md).await.0, "done");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn release_uses_last_review_milestone_without_delivery_review(pool: PgPool) {
    let w = w(pool).await;
    w.confirm_plan().await;
    let (v1, _) = w
        .review_version(w.m1, 1, None, w.image("a1.png").await)
        .await;
    let (v2, _) = w
        .review_version(w.m2, 1, None, w.image("b1.png").await)
        .await;
    w.share(v1, t(1)).await;
    w.share(v2, t(1)).await;
    let fin = w.ready_final().await;
    // The earlier review approved does not open it: the last one decides.
    w.approve(v1, t(2)).await;
    assert_eq!(w.release(fin, t(3)).await, Outcome::Refused("not_approved"));
    let names = with_user(&w.db.app, w.lead, async |c| {
        review_state::release_facts(c, w.p1, w.md).await
    })
    .await
    .unwrap()
    .1
    .unwrap();
    assert_eq!(names.milestone_name, "Final look");
    assert_eq!(names.version_client_number, 1);
    assert_eq!(names.version, v2);
    // An earlier open review does not block once the last one is approved.
    let (v1b, _) = w
        .review_version(w.m1, 2, None, w.image("a2.png").await)
        .await;
    sqlx::query(
        "update app.milestones set status = 'in_progress', completed_at = null where id = $1",
    )
    .bind(w.m1.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    w.share(v1b, t(3)).await;
    w.approve(v2, t(4)).await;
    assert_eq!(w.release(fin, t(5)).await, Outcome::Done(()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn release_refused_without_final_review(pool: PgPool) {
    let w = w(pool).await;
    w.confirm_plan().await;
    // A review version that was never shared is not a review in the tool.
    let (_v1, _) = w
        .review_version(w.m1, 1, None, w.image("a1.png").await)
        .await;
    let fin = w.ready_final().await;
    assert_eq!(
        w.release(fin, t(3)).await,
        Outcome::Refused("no_final_review")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn withdraw_reopens_delivery(pool: PgPool) {
    let w = w(pool).await;
    w.confirm_plan().await;
    let (vd, slot) = w
        .review_version(w.md, 1, None, w.image("d1.png").await)
        .await;
    w.share(vd, t(1)).await;
    w.approve(vd, t(2)).await;
    let fin = w.ready_final().await;
    assert_eq!(w.release(fin, t(4)).await, Outcome::Done(()));
    assert_eq!(w.status(w.md).await.0, "done");

    assert_eq!(w.withdraw(fin).await, Outcome::Done(()));
    let (status, completed) = w.status(w.md).await;
    assert_eq!((status.as_str(), completed), ("in_progress", None));
    assert_eq!(w.delivered_at().await, None);

    // A new delivery review replaces the approved one: re-release checks the gate again.
    let (vd2, _) = w
        .review_version(w.md, 2, Some(slot), w.image("d2.png").await)
        .await;
    w.share(vd2, t(17)).await;
    assert_eq!(
        w.release(fin, t(18)).await,
        Outcome::Refused("not_approved")
    );
    w.approve(vd2, t(18)).await;
    assert_eq!(w.release(fin, t(19)).await, Outcome::Done(()));
    assert_eq!(w.status(w.md).await.0, "done");
}

// ---------------------------------------------------------------------------------------------
// Facts and review state (D21, D4)
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn facts_fill_client_reviews_and_counts(pool: PgPool) {
    let w = w(pool).await;
    let (v1, _) = w
        .review_version(w.m1, 1, None, w.image("a1.png").await)
        .await;
    let (v2, _) = w
        .review_version(w.m2, 1, None, w.image("b1.png").await)
        .await;
    w.share(v1, t(1)).await;
    w.share(v2, t(1)).await;
    let facts = |who: UserId| {
        let app = w.db.app.clone();
        let p1 = w.p1;
        async move {
            with_user(&app, who, async |c| db::projects::facts(c, p1).await)
                .await
                .unwrap()
                .unwrap()
        }
    };
    for who in [w.lead, w.cl] {
        let f = facts(who).await;
        // UX D4: a new project keeps its milestones in date order, numbered from 0.
        assert_eq!(
            f.client_reviews,
            vec![
                ClientReview {
                    position: 0,
                    feedback_due: d(12, 2)
                },
                ClientReview {
                    position: 2,
                    feedback_due: d(12, 12)
                }
            ]
        );
        assert_eq!((f.rounds_used, f.extra_rounds), (0, 0));
    }

    // A send on v1 hands the turn back to the studio for that milestone; it counts.
    let item = w.item_of(v1).await;
    let draft = w.s.comment(NewComment::draft(item, w.cl)).await.unwrap();
    let (p1, cl) = (w.p1, w.cl);
    let out = with_user(&w.db.app, cl, async |c| {
        rounds::send(
            c,
            p1,
            cl,
            LEAD_POWERS,
            &SendInput {
                version: v1,
                expected_drafts: vec![domain::ids::CommentId(draft)],
                expected_verdicts: vec![],
                approve_items: vec![],
                expected_join: None,
                chosen: None,
            },
            t(2),
        )
        .await
    })
    .await
    .unwrap();
    assert!(matches!(out, SendOutcome::Sent { .. }), "{out:?}");
    // An approved extra round counts as used and as extra.
    let r2 = w.s.round(v2.as_uuid(), 2, w.cl, true, None).await.unwrap();
    let q = w.s.extra_request(r2, w.cl).await.unwrap();
    sqlx::query("update app.approval_requests set status = 'approved', decided_by = $2, decided_at = now() where id = $1")
        .bind(q)
        .bind(w.lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let f = facts(w.lead).await;
    assert_eq!(f.client_reviews, vec![]);
    assert_eq!((f.rounds_used, f.extra_rounds), (2, 1));

    // The per-milestone review state, per audience.
    let studio = with_user(&w.db.app, w.lead, async |c| {
        review_state::for_project(c, w.p1, Side::Studio).await
    })
    .await
    .unwrap();
    let m1 = studio.iter().find(|r| r.milestone_id == w.m1).unwrap();
    assert_eq!(m1.state, ReviewState::WithStudio);
    assert_eq!((m1.items_total, m1.items_approved, m1.drafts), (1, 0, 0));
    let m2 = studio.iter().find(|r| r.milestone_id == w.m2).unwrap();
    assert_eq!(m2.current_version, Some(v2));
    // Drafts are counted for client callers only.
    let item2 = w.item_of(v2).await;
    w.s.comment(NewComment::draft(item2, w.rv)).await.unwrap();
    let client = with_user(&w.db.app, w.cl, async |c| {
        review_state::for_project(c, w.p1, Side::Client).await
    })
    .await
    .unwrap();
    assert_eq!(
        client
            .iter()
            .find(|r| r.milestone_id == w.m2)
            .unwrap()
            .drafts,
        1
    );
    // The internal milestone is never a review; the Delivery one is listed (no version yet).
    assert!(client.iter().all(|r| r.milestone_id != w.mi));
    let md = client.iter().find(|r| r.milestone_id == w.md).unwrap();
    assert_eq!(
        (md.state, md.current_version),
        (ReviewState::NotShared, None)
    );
}

// ---------------------------------------------------------------------------------------------
// Lock order (Concurrency rule 1)
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn share_release_withdraw_keep_lock_order(pool: PgPool) {
    let w = w(pool).await;
    w.confirm_plan().await;
    let (v1, _) = w
        .review_version(w.m1, 1, None, w.image("a1.png").await)
        .await;
    w.share(v1, t(1)).await;
    let (vd, _) = w
        .review_version(w.md, 1, None, w.image("d1.png").await)
        .await;
    w.share(vd, t(1)).await;
    w.approve(vd, t(1)).await;
    let (v2, _) = w
        .review_version(w.m2, 1, None, w.image("b1.png").await)
        .await;
    let fin = w.ready_final().await;
    let item = w.item_of(v1).await;
    let draft = w.s.comment(NewComment::draft(item, w.cl)).await.unwrap();
    let app = w.db.app_pool(8).await.unwrap();
    let (p1, lead, cl) = (w.p1, w.lead, w.cl);
    let input = SendInput {
        version: v1,
        expected_drafts: vec![domain::ids::CommentId(draft)],
        expected_verdicts: vec![],
        approve_items: vec![],
        expected_join: None,
        chosen: None,
    };
    for _ in 0..3 {
        let (share, send, release, withdraw) = tokio::join!(
            with_user(&app, lead, async |c| versions::share(c, p1, v2, lead, t(2))
                .await),
            with_user(&app, cl, async |c| {
                rounds::send(c, p1, cl, LEAD_POWERS, &input, t(2)).await
            }),
            with_user(&app, lead, async |c| versions::release(
                c,
                p1,
                fin,
                lead,
                t(2)
            )
            .await),
            with_user(&app, lead, async |c| {
                versions::withdraw(c, p1, fin, "Taken back", lead, t(2)).await
            }),
        );
        share.expect("share: no deadlock");
        send.expect("send: no deadlock");
        release.expect("release: no deadlock");
        withdraw.expect("withdraw: no deadlock");
    }
}

// ---------------------------------------------------------------------------------------------
// Migration 0023
// ---------------------------------------------------------------------------------------------

/// An addressed client comment of v1 (sent in round 1) addressed in `v2`, carrying the client's
/// unsent check.
async fn addressed_with_check(w: &W) -> (Uuid, VersionId) {
    let file = w.image("a1.png").await;
    let (v1, slot) = w.review_version(w.m1, 1, None, file).await;
    w.share(v1, t(1)).await;
    let round = w.s.round(v1.as_uuid(), 1, w.cl, false, None).await.unwrap();
    let item = w.item_of(v1).await;
    let (v2, _) = w
        .review_version(w.m1, 2, Some(slot), w.image("a2.png").await)
        .await;
    let c =
        w.s.comment(NewComment {
            status: "addressed",
            addressed_in: Some(v2.as_uuid()),
            pending_verdict: true,
            ..NewComment::sent(item, w.cl, round, 1)
        })
        .await
        .unwrap();
    (c, v2)
}

async fn addressed_with_check_version(w: &W, c: Uuid) -> Uuid {
    sqlx::query_scalar("select addressed_in_version_id from app.comments where id = $1")
        .bind(c)
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_clears_check_only_when_moving_out_of_addressed(pool: PgPool) {
    let w = w(pool).await;
    let (c, _) = addressed_with_check(&w).await;
    let try_update = |sql: &'static str| {
        let app = w.db.app.clone();
        let lead = w.lead;
        async move {
            with_user(&app, lead, async |conn| {
                sqlx::query(sql).bind(c).execute(&mut *conn).await
            })
            .await
        }
    };
    // Setting a check, or clearing it while staying addressed, is still refused.
    let err = try_update("update app.comments set pending_verdict = null where id = $1")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("comment_not_visible"), "{err}");
    // Moving out of addressed (inside a recorded decision, fix round A S-4) and clearing the
    // check in one update works.
    let v2 = addressed_with_check_version(&w, c).await;
    let record: Uuid = sqlx::query_scalar(
        "insert into app.on_behalf_records (studio_id, project_id, subject_kind, subject_id, via, \
         agreed_on, note, recorded_by, recorded_at) \
         select v.studio_id, v.project_id, 'approval', v.id, 'call', '2026-12-02', 'On the call', \
                $2, now() from app.versions v where v.id = $1 returning id",
    )
    .bind(v2)
    .bind(w.lead.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    let done = with_user(&w.db.app, w.lead, async |conn| {
        sqlx::query("select set_config('app.recorded_decision', $1, true)")
            .bind(record.to_string())
            .execute(&mut *conn)
            .await?;
        sqlx::query(
            "update app.comments set status = 'verified', pending_verdict = null where id = $1",
        )
        .bind(c)
        .execute(&mut *conn)
        .await
    })
    .await
    .unwrap();
    assert_eq!(done.rows_affected(), 1);
    let (status, verdict): (String, Option<String>) =
        sqlx::query_as("select status, pending_verdict from app.comments where id = $1")
            .bind(c)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!((status.as_str(), verdict), ("verified", None));
    let err = try_update("update app.comments set pending_verdict = 'verified' where id = $1")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("comment_not_visible")
            || err.to_string().contains("23514")
            || err.to_string().contains("check"),
        "{err}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_review_started_is_one_bit_for_the_studio(pool: PgPool) {
    let w = w(pool).await;
    let started = |v: VersionId| {
        let app = w.db.app.clone();
        let lead = w.lead;
        async move {
            with_user(&app, lead, async |c| {
                sqlx::query_scalar::<_, bool>("select app.client_review_started($1)")
                    .bind(v.as_uuid())
                    .fetch_one(&mut *c)
                    .await
            })
            .await
            .unwrap()
        }
    };
    let (v1, _) = w
        .review_version(w.m1, 1, None, w.image("a1.png").await)
        .await;
    w.share(v1, t(1)).await;
    assert!(!started(v1).await);
    // A held-back draft is still a draft.
    let item = w.item_of(v1).await;
    w.s.comment(NewComment {
        held_back_by: Some(w.cl),
        ..NewComment::draft(item, w.rv)
    })
    .await
    .unwrap();
    assert!(started(v1).await);
    // A logged comment is the studio's, not the client's.
    let (v2, _) = w
        .review_version(w.m2, 1, None, w.image("b1.png").await)
        .await;
    w.share(v2, t(1)).await;
    w.s.logged_comment(w.item_of(v2).await, w.lead, "From the call")
        .await
        .unwrap();
    assert!(!started(v2).await);
    // An unsent check on a comment the version addressed.
    let (_, addressed_in) = addressed_with_check(&w).await;
    assert!(started(addressed_in).await);
    // An approval alone.
    let (vd, _) = w
        .review_version(w.md, 1, None, w.image("d1.png").await)
        .await;
    w.share(vd, t(1)).await;
    assert!(!started(vd).await);
    w.s.approval(w.item_of(vd).await, w.cl, None, None)
        .await
        .unwrap();
    assert!(started(vd).await);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn conflict_flag_pairs_are_per_side(pool: PgPool) {
    let w = w(pool).await;
    let (v1, _) = w
        .review_version(w.m1, 1, None, w.image("a1.png").await)
        .await;
    w.share(v1, t(1)).await;
    let item = w.item_of(v1).await;
    let a = w.s.comment(NewComment::draft(item, w.cl)).await.unwrap();
    let b = w.s.comment(NewComment::draft(item, w.rv)).await.unwrap();
    let (a, b) = if a < b { (a, b) } else { (b, a) };
    let flag = |side: &'static str, by: UserId| {
        let admin = w.db.admin.clone();
        let (p1, m1) = (w.p1, w.m1);
        async move {
            sqlx::query(
                "insert into app.conflict_flags (studio_id, project_id, milestone_id, comment_a, \
                 comment_b, side, flagged_by, created_at) \
                 select studio_id, id, $2, $3, $4, $5, $6, now() from app.projects where id = $1",
            )
            .bind(p1.as_uuid())
            .bind(m1.as_uuid())
            .bind(a)
            .bind(b)
            .bind(side)
            .bind(by.as_uuid())
            .execute(&admin)
            .await
        }
    };
    flag("client", w.cl).await.unwrap();
    flag("studio", w.lead).await.unwrap();
    let err = flag("client", w.rv).await.unwrap_err();
    assert!(
        err.to_string().contains("conflict_flags_active_pair_key"),
        "{err}"
    );
}

/// A sent client comment (#7) of a shared version.
async fn sent_comment(w: &W) -> Uuid {
    let (v1, _) = w
        .review_version(w.m1, 1, None, w.image("a1.png").await)
        .await;
    w.share(v1, t(1)).await;
    let round = w.s.round(v1.as_uuid(), 1, w.cl, false, None).await.unwrap();
    w.s.comment(NewComment::sent(w.item_of(v1).await, w.cl, round, 7))
        .await
        .unwrap()
}

/// One column of a comment, read as the worker role.
async fn worker_reads(w: &W, c: Uuid, column: &str) -> Result<String, sqlx::Error> {
    let worker = w.db.worker_pool().await.unwrap();
    sqlx::query_scalar(&format!(
        "select {column}::text from app.comments where id = $1"
    ))
    .bind(c)
    .fetch_one(&worker)
    .await
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn worker_reads_comment_number(pool: PgPool) {
    // Slice C: a pin snapshot draws the comment's number.
    let w = w(pool).await;
    let c = sent_comment(&w).await;
    assert_eq!(worker_reads(&w, c, "number").await.unwrap(), "7");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn worker_reads_comment_side(pool: PgPool) {
    // Slice C: the worker checks a comment is a sent client comment before snapshotting it.
    let w = w(pool).await;
    let c = sent_comment(&w).await;
    assert_eq!(worker_reads(&w, c, "side").await.unwrap(), "client");
    // Still never the words.
    let err = worker_reads(&w, c, "body").await.unwrap_err();
    assert!(err.to_string().contains("permission denied"), "{err}");
}
