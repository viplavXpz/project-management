//! Plan 4 Slice E (E1): comment assignments, studio status actions, the My work feed. Every
//! call runs through `with_user` (the real `xp_app` pool under forced RLS) in the caller's own
//! context; comments, rounds and requests come from F3's owner fixtures.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::assignments::{assign, assignable, clear_for_user, fixes_for};
use db::comment_status::studio_action;
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion, Recorded, StudioFixture, TestDb};
use db::tx::with_user;
use db::versions::Outcome;
use domain::ids::{CommentId, MilestoneId, ProjectId, UserId, VersionItemId};
use domain::planning::MilestoneKind;
use domain::review::{CommentStatus, StudioAction};
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

fn t(day: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, 9, 0, 0).unwrap()
}

struct W {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    arun: UserId,
    bea: UserId,
    outsider: UserId,
    cl: UserId,
    p1: ProjectId,
    ms: MilestoneId,
    item: VersionItemId,
    round: Uuid,
}

async fn w(pool: PgPool) -> W {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles: BuiltinRoles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lead = s
        .staff("Lena Lead", "lena@xperie.nz", roles.lead)
        .await
        .unwrap();
    let arun = s
        .staff("Arun", "arun@xperie.nz", roles.artist)
        .await
        .unwrap();
    let bea = s.staff("Bea", "bea@xperie.nz", roles.artist).await.unwrap();
    let outsider = s
        .staff("Omar", "omar@xperie.nz", roles.artist)
        .await
        .unwrap();
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let cl = s.client(kestrel, "Riya", "riya@kestrel.com").await.unwrap();
    let p1 = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    for u in [lead, arun, bea] {
        s.assign(p1, u).await.unwrap();
    }
    s.member(p1, cl, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let ms = s
        .milestone(
            p1,
            1,
            "Layout review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 9),
        )
        .await
        .unwrap();
    let slot = s.slot(ms, 0, "Hero 16:9", lead).await.unwrap();
    let file = s
        .file(NewFile {
            media_kind: "image",
            source_format: "png",
            content_type: "image/png",
            ..NewFile::ready(p1, "review", "a1.png", lead)
        })
        .await
        .unwrap();
    let v = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(slot, file)],
            ..NewVersion::internal(ms, 1, lead)
        })
        .await
        .unwrap();
    let item: Uuid = sqlx::query_scalar("select id from app.version_items where version_id = $1")
        .bind(v)
        .fetch_one(&db.admin)
        .await
        .unwrap();
    let round = s.round(v, 1, cl, false, None).await.unwrap();
    W {
        db,
        s,
        lead,
        arun,
        bea,
        outsider,
        cl,
        p1,
        ms,
        item: VersionItemId(item),
        round,
    }
}

impl W {
    /// A sent client comment `#number` in the round.
    async fn sent(&self, number: i32) -> CommentId {
        CommentId(
            self.s
                .comment(NewComment::sent(
                    self.item.as_uuid(),
                    self.cl,
                    self.round,
                    number,
                ))
                .await
                .unwrap(),
        )
    }

    async fn assign(&self, by: UserId, c: CommentId, to: Option<UserId>) -> Outcome<()> {
        with_user(&self.db.app, by, async |conn| {
            assign(conn, self.p1, c, to, by, t(3)).await
        })
        .await
        .unwrap()
    }

    async fn act(
        &self,
        by: UserId,
        c: CommentId,
        a: StudioAction,
        reason: Option<&str>,
        may_any: bool,
    ) -> Outcome<CommentStatus> {
        with_user(&self.db.app, by, async |conn| {
            studio_action(conn, self.p1, c, by, a, reason, may_any, t(4)).await
        })
        .await
        .unwrap()
    }

    async fn assignee(&self, c: CommentId) -> Option<Uuid> {
        sqlx::query_scalar("select assignee_id from app.comment_assignments where comment_id = $1")
            .bind(c.as_uuid())
            .fetch_optional(&self.db.admin)
            .await
            .unwrap()
    }

    async fn status(&self, c: CommentId) -> (String, Option<String>) {
        sqlx::query_as("select status, not_changing_reason from app.comments where id = $1")
            .bind(c.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    async fn audit(&self, action: &str) -> Vec<serde_json::Value> {
        sqlx::query_scalar("select data from app.audit_events where action = $1 order by at, id")
            .bind(action)
            .fetch_all(&self.db.admin)
            .await
            .unwrap()
    }

    /// Make the round an extra round with a pending request.
    async fn extra_pending(&self) {
        sqlx::query("update app.rounds set extra = true where id = $1")
            .bind(self.round)
            .execute(&self.db.admin)
            .await
            .unwrap();
        self.s.extra_request(self.round, self.cl).await.unwrap();
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assign_requires_project_member_and_clears_on_removal(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    // Someone with no access to the project cannot be assigned.
    assert_eq!(
        w.assign(w.lead, c, Some(w.outsider)).await,
        Outcome::Refused("not_on_project")
    );
    // A client cannot be assigned either.
    assert_eq!(
        w.assign(w.lead, c, Some(w.cl)).await,
        Outcome::Refused("not_on_project")
    );
    assert_eq!(w.assign(w.lead, c, Some(w.arun)).await, Outcome::Done(()));
    assert_eq!(w.assignee(c).await, Some(w.arun.as_uuid()));
    // Reassigning replaces the assignee: one current assignee.
    assert_eq!(w.assign(w.lead, c, Some(w.bea)).await, Outcome::Done(()));
    assert_eq!(w.assignee(c).await, Some(w.bea.as_uuid()));
    let audit = w.audit("comment.assigned").await;
    assert_eq!(audit.len(), 2);
    assert_eq!(audit[1]["before"]["assignee"], w.arun.as_uuid().to_string());
    assert_eq!(audit[1]["after"]["assignee"], w.bea.as_uuid().to_string());
    // Unassigning is allowed and audited.
    assert_eq!(w.assign(w.lead, c, None).await, Outcome::Done(()));
    assert_eq!(w.assignee(c).await, None);
    assert_eq!(w.audit("comment.assigned").await.len(), 3);

    // Taking Bea off Studio people clears her assignments in the same transaction.
    let c2 = w.sent(2).await;
    let c3 = w.sent(3).await;
    w.assign(w.lead, c2, Some(w.bea)).await;
    w.assign(w.lead, c3, Some(w.arun)).await;
    let removed = with_user(&w.db.app, w.lead, async |conn| {
        db::project_people::remove_studio_member(conn, w.p1, w.bea, w.lead, t(5)).await
    })
    .await
    .unwrap();
    assert!(removed);
    assert_eq!(w.assignee(c2).await, None);
    assert_eq!(w.assignee(c3).await, Some(w.arun.as_uuid()));
    assert_eq!(w.audit("comment.unassigned").await.len(), 1);
    // And she is no longer assignable.
    assert_eq!(
        w.assign(w.lead, c2, Some(w.bea)).await,
        Outcome::Refused("not_on_project")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn clear_for_user_counts_and_scopes_to_project(pool: PgPool) {
    let w = w(pool).await;
    let (c1, c2) = (w.sent(1).await, w.sent(2).await);
    w.assign(w.lead, c1, Some(w.arun)).await;
    w.assign(w.lead, c2, Some(w.arun)).await;
    let n = with_user(&w.db.app, w.lead, async |conn| {
        clear_for_user(conn, w.p1, w.arun, t(5)).await
    })
    .await
    .unwrap();
    assert_eq!(n, 2);
    assert_eq!(w.assignee(c1).await, None);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assignable_lists_project_studio_people_only(pool: PgPool) {
    let w = w(pool).await;
    let list = with_user(&w.db.app, w.lead, async |conn| {
        assignable(conn, w.p1, d(12, 3)).await
    })
    .await
    .unwrap();
    let ids: Vec<UserId> = list.iter().map(|(u, _)| *u).collect();
    assert!(ids.contains(&w.arun) && ids.contains(&w.bea) && ids.contains(&w.lead));
    assert!(!ids.contains(&w.outsider) && !ids.contains(&w.cl));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn no_assignment_or_start_while_extra_pending(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    w.extra_pending().await;
    assert_eq!(
        w.assign(w.lead, c, Some(w.arun)).await,
        Outcome::Refused("extra_round_pending")
    );
    assert_eq!(
        w.act(w.lead, c, StudioAction::Start, None, true).await,
        Outcome::Refused("extra_round_pending")
    );
    assert_eq!(w.status(c).await.0, "open");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn closed_comments_cannot_be_assigned(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    sqlx::query("update app.comments set status = 'not_changing', not_changing_reason = 'Brand rule' where id = $1")
        .bind(c.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        w.assign(w.lead, c, Some(w.arun)).await,
        Outcome::Refused("comment_closed")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_action_transitions_and_audit(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    assert_eq!(
        w.act(w.lead, c, StudioAction::Start, None, true).await,
        Outcome::Done(CommentStatus::InProgress)
    );
    assert_eq!(w.status(c).await.0, "in_progress");
    assert_eq!(
        w.act(w.lead, c, StudioAction::Reopen, None, true).await,
        Outcome::Done(CommentStatus::Open)
    );
    // A transition the rules do not allow is refused and writes nothing.
    assert_eq!(
        w.act(w.lead, c, StudioAction::Resolve, None, true).await,
        Outcome::Refused("bad_transition")
    );
    let audit = w.audit("comment.status_changed").await;
    assert_eq!(audit.len(), 2);
    assert_eq!(audit[0]["before"]["status"], "open");
    assert_eq!(audit[0]["after"]["status"], "in_progress");
    assert_eq!(audit[0]["action"], "start");
    // A studio comment resolves and reopens.
    let sc = CommentId(
        w.s.comment(NewComment::studio(w.item.as_uuid(), w.lead))
            .await
            .unwrap(),
    );
    assert_eq!(
        w.act(w.lead, sc, StudioAction::Resolve, None, true).await,
        Outcome::Done(CommentStatus::Resolved)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn not_changing_needs_reason(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    for bad in [None, Some("   ")] {
        assert_eq!(
            w.act(w.lead, c, StudioAction::NotChanging, bad, true).await,
            Outcome::Refused("reason_required")
        );
    }
    let long = "x".repeat(601);
    assert_eq!(
        w.act(w.lead, c, StudioAction::NotChanging, Some(&long), true)
            .await,
        Outcome::Refused("reason_too_long")
    );
    assert_eq!(
        w.act(
            w.lead,
            c,
            StudioAction::NotChanging,
            Some("  The logo size is fixed by the brand book. "),
            true
        )
        .await,
        Outcome::Done(CommentStatus::NotChanging)
    );
    assert_eq!(
        w.status(c).await,
        (
            "not_changing".into(),
            Some("The logo size is fixed by the brand book.".into())
        )
    );
    // Reopening clears the reason.
    assert_eq!(
        w.act(w.lead, c, StudioAction::Reopen, None, true).await,
        Outcome::Done(CommentStatus::Open)
    );
    assert_eq!(w.status(c).await, ("open".into(), None));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resolve_own_only_for_assignee(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    w.assign(w.lead, c, Some(w.arun)).await;
    // Bea holds resolve_own but is not the assignee: the uniform not-found.
    assert_eq!(
        w.act(w.bea, c, StudioAction::Start, None, false).await,
        Outcome::NotFound
    );
    assert_eq!(
        w.act(w.arun, c, StudioAction::Start, None, false).await,
        Outcome::Done(CommentStatus::InProgress)
    );
    // `may_any` skips the assignee check (resolve_any).
    assert_eq!(
        w.act(
            w.bea,
            c,
            StudioAction::NotChanging,
            Some("Brand rule"),
            true
        )
        .await,
        Outcome::Done(CommentStatus::NotChanging)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fixes_for_lists_my_open_assignments(pool: PgPool) {
    let w = w(pool).await;
    let (c1, c2, c3) = (w.sent(1).await, w.sent(2).await, w.sent(3).await);
    w.assign(w.lead, c1, Some(w.arun)).await;
    w.assign(w.lead, c2, Some(w.arun)).await;
    w.assign(w.lead, c3, Some(w.bea)).await;
    w.act(
        w.arun,
        c2,
        StudioAction::NotChanging,
        Some("Brand rule"),
        false,
    )
    .await;
    let mine = with_user(&w.db.app, w.arun, async |conn| {
        fixes_for(conn, w.arun).await
    })
    .await
    .unwrap();
    // c2 is closed (not changing), c3 is Bea's.
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].comment_id, c1);
    assert_eq!(mine[0].number, Some(1));
    assert_eq!(mine[0].project_name, "Alpha");
    assert_eq!(mine[0].milestone_name, "Layout review");
    assert_eq!(mine[0].status, CommentStatus::Open);
    assert_eq!(mine[0].due, Some(d(12, 9)));
    // Someone else asking for Arun's feed gets only their own rows.
    let theirs = with_user(&w.db.app, w.bea, async |conn| fixes_for(conn, w.arun).await)
        .await
        .unwrap();
    assert!(theirs.is_empty());
    let _ = w.ms;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_assign_and_send_do_not_deadlock(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    let (a, b) = tokio::join!(
        w.assign(w.lead, c, Some(w.arun)),
        w.act(w.lead, c, StudioAction::Start, None, true),
    );
    assert!(matches!(a, Outcome::Done(())));
    assert!(matches!(b, Outcome::Done(_)));
}

/// S-5 (fix round A): an assignment is studio-only: it does not move the comment's
/// `updated_at` (which the client's poll reads), neither when given nor when cleared because
/// the assignee left the project.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assignments_leave_the_comment_untouched(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    let before: DateTime<Utc> =
        sqlx::query_scalar("select updated_at from app.comments where id = $1")
            .bind(c.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(w.assign(w.lead, c, Some(w.bea)).await, Outcome::Done(()));
    let removed = with_user(&w.db.app, w.lead, async |conn| {
        db::project_people::remove_studio_member(conn, w.p1, w.bea, w.lead, t(5)).await
    })
    .await
    .unwrap();
    assert!(removed);
    let after: DateTime<Utc> =
        sqlx::query_scalar("select updated_at from app.comments where id = $1")
            .bind(c.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(after, before);
}

/// S-6 (fix round A): `app.review_complete` answers false for a milestone the caller cannot
/// see (another studio's, or a project the client is not on): no cross-tenant oracle.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn review_complete_answers_only_for_visible_milestones(pool: PgPool) {
    let w = w(pool).await;
    // The milestone's review complete: its one item approved (owner fixture).
    let (slot, file): (Uuid, Uuid) =
        sqlx::query_as("select slot_id, file_id from app.version_items where id = $1")
            .bind(w.item.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    let version: Uuid =
        sqlx::query_scalar("select version_id from app.version_items where id = $1")
            .bind(w.item.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    sqlx::query(
        "insert into app.approvals (studio_id, project_id, milestone_id, version_id, slot_id, \
         file_id, approved_by, approved_at) \
         select v.studio_id, v.project_id, v.milestone_id, v.id, $2, $3, $4, now() \
         from app.versions v where v.id = $1",
    )
    .bind(version)
    .bind(slot)
    .bind(file)
    .bind(w.cl.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let ask = |who: UserId| {
        let w = &w;
        async move {
            with_user(&w.db.app, who, async |c| {
                sqlx::query_scalar::<_, bool>("select app.review_complete($1)")
                    .bind(w.ms.as_uuid())
                    .fetch_one(c)
                    .await
            })
            .await
            .unwrap()
        }
    };
    assert!(ask(w.lead).await, "visible: complete");
    // Someone of another studio.
    let other = w.db.studio("Other studio").await.unwrap();
    let roles = {
        let mut conn = w.db.admin.acquire().await.unwrap();
        db::roles::seed_builtin_roles(&mut conn, other.id)
            .await
            .unwrap()
    };
    let stranger = other
        .staff("Sam", "sam@other.example", roles.admin)
        .await
        .unwrap();
    assert!(
        !ask(stranger).await,
        "another studio's milestone answers false"
    );
}

// Plan 5 S5 (D17): the feed carries the version's feedback day, the recorded-call wording and
// whether a snapshot exists, and never an unrecorded logged comment.

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn fixes_join_my_work_groups(pool: PgPool) {
    let w = w(pool).await;
    let c = w.sent(1).await;
    w.assign(w.lead, c, Some(w.arun)).await;
    let rows = |w: &W| {
        let (db, arun) = (w.db.app.clone(), w.arun);
        async move {
            with_user(&db, arun, async |conn| fixes_for(conn, arun).await)
                .await
                .unwrap()
        }
    };
    // No feedback day on the version: the milestone's date.
    let fix = rows(&w).await.remove(0);
    assert_eq!(fix.due, Some(d(12, 9)));
    assert!(!fix.due_is_placeholder);
    // The version's feedback day wins when set.
    sqlx::query("update app.versions set feedback_due_on = $1 where id = $2")
        .bind(d(12, 5))
        .bind(fix.version_id.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(rows(&w).await[0].due, Some(d(12, 5)));
    // The body and the snapshot flag come along.
    let fix = rows(&w).await.remove(0);
    assert!(!fix.body.is_empty());
    assert!(!fix.has_snapshot);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_feedback_reads_from_the_clients_call(pool: PgPool) {
    let w = w(pool).await;
    let v: Uuid = sqlx::query_scalar("select version_id from app.version_items where id = $1")
        .bind(w.item.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let recorded =
        w.s.round(v, 2, w.lead, false, Some(Recorded::call(d(12, 2), w.lead)))
            .await
            .unwrap();
    let logged = CommentId(
        w.s.comment(NewComment {
            side: "client",
            status: "open",
            round: Some(recorded),
            number: Some(7),
            logged_by: Some(w.lead),
            ..NewComment::draft(w.item.as_uuid(), w.lead)
        })
        .await
        .unwrap(),
    );
    let own = w.sent(1).await;
    w.assign(w.lead, logged, Some(w.arun)).await;
    w.assign(w.lead, own, Some(w.arun)).await;
    let rows = with_user(&w.db.app, w.arun, async |conn| {
        fixes_for(conn, w.arun).await
    })
    .await
    .unwrap();
    let by = |c: CommentId| rows.iter().find(|r| r.comment_id == c).unwrap();
    let r = by(logged).recorded.as_ref().expect("recorded on a call");
    assert_eq!((r.via.as_str(), r.agreed_on), ("call", d(12, 2)));
    assert!(by(own).recorded.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unrecorded_logged_comments_never_appear(pool: PgPool) {
    let w = w(pool).await;
    let logged = CommentId(
        w.s.comment(NewComment {
            side: "client",
            status: "logged",
            logged_by: Some(w.lead),
            ..NewComment::draft(w.item.as_uuid(), w.lead)
        })
        .await
        .unwrap(),
    );
    // Even a stray assignment row (the API refuses one: comment_not_sent) shows nothing.
    sqlx::query(
        "insert into app.comment_assignments (comment_id, studio_id, project_id, assignee_id, assigned_by, assigned_at)          select $1, studio_id, project_id, $2, $3, now() from app.comments where id = $1",
    )
    .bind(logged.as_uuid())
    .bind(w.arun.as_uuid())
    .bind(w.lead.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let rows = with_user(&w.db.app, w.arun, async |conn| {
        fixes_for(conn, w.arun).await
    })
    .await
    .unwrap();
    assert!(rows.is_empty(), "{rows:?}");
}
