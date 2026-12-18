//! Plan 4 Slice B (B1): send, approve, record feedback and approval, extra rounds, not counted,
//! addressed marks and verdicts, through `with_user` in each person's own RLS context. Drafts
//! and logged comments come from F3's owner fixtures, so these tests do not wait for Slice A.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::approval_requests::{DecideOutcome, decide_extra};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::rounds::{
    ApproveOutcome, RecordInput, SendInput, SendOutcome, approve_version, client_batch, counts,
    mark_not_counted, record_approval, record_feedback, send,
};
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion, StudioFixture, TestDb};
use db::tx::with_user;
use db::versions::Outcome;
use domain::approval::Decision;
use domain::capability::Cap;
use domain::ids::{
    ApprovalRequestId, CommentId, MilestoneId, ProjectId, RoundId, UserId, VersionId, VersionItemId,
};
use domain::on_behalf::{Agreement, Channel};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use domain::review::ClientPowers;
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

/// 09:00 UTC (14:30 IST) on `day` December 2026.
fn t(day: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, 9, 0, 0).unwrap()
}

const LEAD: ClientPowers = ClientPowers {
    comment: true,
    send: true,
    approve: true,
    request_extra: true,
};
/// The built-in Client reviewer in "Anyone at the client" mode (D2, D6): she sends her own
/// comments; asking for a round beyond the agreed ones is the client lead's (UX review 12.2).
const REVIEWER_ANY: ClientPowers = ClientPowers {
    comment: true,
    send: true,
    approve: false,
    request_extra: false,
};
/// A custom role holding `feedback.send` without `comment.create` or `extra_round.request`,
/// in "Only client leads" mode.
const SEND_ONLY: ClientPowers = ClientPowers {
    comment: false,
    send: true,
    approve: false,
    request_extra: false,
};

struct W {
    db: TestDb,
    s: StudioFixture,
    roles: BuiltinRoles,
    lead: UserId,
    artist: UserId,
    cl: UserId,
    rv: UserId,
    p1: ProjectId,
    ms: MilestoneId,
    slots: [Uuid; 2],
    files: [Uuid; 2],
    v1: VersionId,
    items: [VersionItemId; 2],
}

fn agreed(on: NaiveDate) -> Agreement {
    Agreement {
        via: Channel::Call,
        agreed_on: on,
        note: "Agreed on the review call.".into(),
    }
}

fn ids(v: &[Uuid]) -> Vec<CommentId> {
    v.iter().copied().map(CommentId).collect()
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
    let artist = s
        .staff("Arun", "arun@xperie.nz", roles.artist)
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
    s.assign(p1, artist).await.unwrap();
    s.member(p1, cl, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    s.member(p1, rv, Some(roles.client_reviewer), MemberStatus::Active)
        .await
        .unwrap();
    let ms = s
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
    let slots = [
        s.slot(ms, 0, "Hero 16:9", lead).await.unwrap(),
        s.slot(ms, 1, "Hero 9:16", lead).await.unwrap(),
    ];
    let mut world = W {
        db,
        s,
        roles,
        lead,
        artist,
        cl,
        rv,
        p1,
        ms,
        slots,
        files: [Uuid::nil(); 2],
        v1: VersionId(Uuid::nil()),
        items: [VersionItemId(Uuid::nil()); 2],
    };
    world.files = [world.image("a1.png").await, world.image("b1.png").await];
    let (v1, items) = world.version(1, world.files, Some(1)).await;
    world.v1 = v1;
    world.items = items;
    world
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

    /// A review version with one item per slot; shared as `shared_as` when given.
    async fn version(
        &self,
        number: i32,
        files: [Uuid; 2],
        shared_as: Option<i32>,
    ) -> (VersionId, [VersionItemId; 2]) {
        let items = [(self.slots[0], files[0]), (self.slots[1], files[1])];
        let v = self
            .s
            .version(NewVersion {
                shared_as,
                items: &items,
                ..NewVersion::internal(self.ms, number, self.lead)
            })
            .await
            .unwrap();
        let rows: Vec<Uuid> = sqlx::query_scalar(
            "select id from app.version_items where version_id = $1 order by position",
        )
        .bind(v)
        .fetch_all(&self.db.admin)
        .await
        .unwrap();
        (
            VersionId(v),
            [VersionItemId(rows[0]), VersionItemId(rows[1])],
        )
    }

    async fn draft(&self, item: VersionItemId, author: UserId) -> CommentId {
        CommentId(
            self.s
                .comment(NewComment::draft(item.as_uuid(), author))
                .await
                .unwrap(),
        )
    }

    async fn logged(&self, item: VersionItemId) -> CommentId {
        CommentId(
            self.s
                .logged_comment(item.as_uuid(), self.lead, "Logged on the call")
                .await
                .unwrap(),
        )
    }

    async fn batch(&self, who: UserId, v: VersionId) -> (Vec<CommentId>, Vec<CommentId>) {
        let (drafts, verdicts) = with_user(&self.db.app, who, async |c| client_batch(c, v).await)
            .await
            .unwrap();
        (drafts.into_iter().map(|(id, _)| id).collect(), verdicts)
    }

    async fn send_raw(
        &self,
        who: UserId,
        powers: ClientPowers,
        input: SendInput,
        now: DateTime<Utc>,
    ) -> SendOutcome {
        with_user(&self.db.app, who, async |c| {
            send(c, self.p1, who, powers, &input, now).await
        })
        .await
        .unwrap()
    }

    /// Send what the batch shows now, approving `approve`.
    async fn send_all(
        &self,
        who: UserId,
        powers: ClientPowers,
        v: VersionId,
        approve: &[VersionItemId],
        now: DateTime<Utc>,
    ) -> SendOutcome {
        let (drafts, verdicts) = self.batch(who, v).await;
        self.send_raw(
            who,
            powers,
            SendInput {
                version: v,
                expected_drafts: drafts,
                expected_verdicts: verdicts,
                approve_items: approve.to_vec(),
                expected_join: None,
                chosen: None,
            },
            now,
        )
        .await
    }

    async fn record(
        &self,
        v: VersionId,
        verdicts: Vec<(CommentId, bool)>,
        approve: &[VersionItemId],
        on: NaiveDate,
        now: DateTime<Utc>,
    ) -> SendOutcome {
        let logged: Vec<CommentId> = self.logged_ids(v).await;
        let checkable = self.checkable(v).await;
        with_user(&self.db.app, self.lead, async |c| {
            record_feedback(
                c,
                self.p1,
                self.lead,
                &agreed(on),
                &RecordInput {
                    version: v,
                    expected_logged: logged,
                    verdicts,
                    expected_verdicts: checkable,
                    approve_items: approve.to_vec(),
                },
                now,
            )
            .await
        })
        .await
        .unwrap()
    }

    async fn logged_ids(&self, v: VersionId) -> Vec<CommentId> {
        ids(&sqlx::query_scalar::<_, Uuid>(
            "select id from app.comments where version_id = $1 and status = 'logged' \
             and deleted_at is null order by id",
        )
        .bind(v.as_uuid())
        .fetch_all(&self.db.admin)
        .await
        .unwrap())
    }

    async fn checkable(&self, v: VersionId) -> Vec<CommentId> {
        ids(&sqlx::query_scalar::<_, Uuid>(
            "select id from app.comments where addressed_in_version_id = $1 \
             and status = 'addressed' order by id",
        )
        .bind(v.as_uuid())
        .fetch_all(&self.db.admin)
        .await
        .unwrap())
    }

    async fn n(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    async fn comment(&self, id: CommentId) -> (String, Option<i32>, Option<Uuid>) {
        sqlx::query_as("select status, number, round_id from app.comments where id = $1")
            .bind(id.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    async fn set_limit(&self, limit: i32, mode: &str) {
        sqlx::query(
            "update app.projects set round_limit = $2, feedback_send_mode = $3 where id = $1",
        )
        .bind(self.p1.as_uuid())
        .bind(limit)
        .bind(mode)
        .execute(&self.db.admin)
        .await
        .unwrap();
    }

    async fn milestone_status(&self) -> (String, Option<DateTime<Utc>>) {
        sqlx::query_as("select status, completed_at from app.milestones where id = $1")
            .bind(self.ms.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    /// A sent comment on `v1` in round `round` as `#number`, then a next version `v2`
    /// (shared) that addressed it. Returns (v2, its items, the addressed comment).
    async fn addressed_world(&self) -> (VersionId, [VersionItemId; 2], CommentId) {
        let round = self
            .s
            .round(self.v1.as_uuid(), 1, self.cl, false, None)
            .await
            .unwrap();
        let c = CommentId(
            self.s
                .comment(NewComment::sent(self.items[0].as_uuid(), self.cl, round, 1))
                .await
                .unwrap(),
        );
        let files = [self.image("a2.png").await, self.files[1]];
        let (v2, items) = self.version(2, files, None).await;
        let marked = with_user(&self.db.app, self.lead, async |conn| {
            db::addresses::mark(conn, self.p1, v2, c, self.lead, t(2)).await
        })
        .await
        .unwrap();
        assert_eq!(marked, Outcome::Done(()));
        let shared = with_user(&self.db.app, self.lead, async |conn| {
            db::versions::share(conn, self.p1, v2, self.lead, t(2)).await
        })
        .await
        .unwrap();
        assert_eq!(shared, Outcome::Done(2));
        (v2, items, c)
    }

    /// The studio starts on what was sent: the first sent comment gets an assignee.
    async fn start_work(&self) {
        let c: Uuid = sqlx::query_scalar(
            "select id from app.comments where round_id is not null and status = 'open' \
             order by number desc limit 1",
        )
        .fetch_one(&self.db.admin)
        .await
        .unwrap();
        assert_eq!(
            self.assign(CommentId(c), Some(self.artist)).await,
            Outcome::Done(())
        );
    }

    async fn assign(&self, c: CommentId, to: Option<UserId>) -> Outcome<()> {
        with_user(&self.db.app, self.lead, async |conn| {
            db::assignments::assign(conn, self.p1, c, to, self.lead, t(2)).await
        })
        .await
        .unwrap()
    }

    async fn done(&self, by: UserId, c: CommentId, done: bool, may_any: bool) -> Outcome<()> {
        with_user(&self.db.app, by, async |conn| {
            db::comment_status::set_done(conn, self.p1, c, by, done, may_any, t(2)).await
        })
        .await
        .unwrap()
    }

    /// The round a send joins now, as the client reads it.
    async fn joins(&self, v: VersionId) -> Option<i32> {
        with_user(&self.db.app, self.rv, async |c| {
            db::rounds::joinable_round(c, v).await
        })
        .await
        .unwrap()
        .map(|r| r.number)
    }

    async fn audit_count(&self) -> i64 {
        self.n("select count(*) from app.audit_events").await
    }
}

fn sent(o: &SendOutcome) -> (RoundId, i32, bool, bool) {
    match o {
        SendOutcome::Sent {
            round: Some(r),
            number: Some(n),
            extra,
            milestone_done,
            ..
        } => (*r, *n, *extra, *milestone_done),
        other => panic!("expected a round, got {other:?}"),
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_makes_one_round_and_numbers_comments(pool: PgPool) {
    let w = w(pool).await;
    let a = w.draft(w.items[0], w.rv).await;
    let b = w.draft(w.items[1], w.cl).await;
    let c = w.draft(w.items[0], w.rv).await;
    let held =
        w.s.comment(NewComment {
            held_back_by: Some(w.cl),
            ..NewComment::draft(w.items[1].as_uuid(), w.rv)
        })
        .await
        .unwrap();
    let o = w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await;
    let (round, number, extra, done) = sent(&o);
    assert_eq!((number, extra, done), (1, false, false));
    for (id, n) in [(a, 1), (b, 2), (c, 3)] {
        assert_eq!(
            w.comment(id).await,
            ("open".into(), Some(n), Some(round.as_uuid()))
        );
    }
    // The held-back draft stays a draft.
    assert_eq!(
        w.comment(CommentId(held)).await,
        ("pending".into(), None, None)
    );
    assert_eq!(w.n("select count(*) from app.rounds").await, 1);
    let (count, sent_by, arrived): (i32, Uuid, NaiveDate) =
        sqlx::query_as("select comment_count, sent_by, arrived_on from app.rounds")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!((count, sent_by, arrived), (3, w.cl.as_uuid(), d(12, 1)));
    // A snapshot job per sent comment (D30), one history row.
    assert_eq!(
        w.n("select count(*) from app.jobs where kind = 'comment_snapshot'")
            .await,
        3
    );
    assert_eq!(
        w.n("select count(*) from app.project_history where kind = 'feedback_sent'")
            .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_refuses_when_batch_changed(pool: PgPool) {
    let w = w(pool).await;
    let a = w.draft(w.items[0], w.rv).await;
    let (drafts, verdicts) = w.batch(w.cl, w.v1).await;
    assert_eq!(drafts, vec![a]);
    // A colleague adds a draft between the read and the send.
    let b = w.draft(w.items[1], w.rv).await;
    let o = w
        .send_raw(
            w.cl,
            LEAD,
            SendInput {
                version: w.v1,
                expected_drafts: drafts,
                expected_verdicts: verdicts,
                approve_items: vec![],
                expected_join: None,
                chosen: None,
            },
            t(1),
        )
        .await;
    assert_eq!(
        o,
        SendOutcome::BatchChanged {
            drafts: vec![a, b],
            verdicts: vec![]
        }
    );
    assert_eq!(w.n("select count(*) from app.rounds").await, 0);
    assert_eq!(w.comment(a).await.0, "pending");
    // Nothing to send at all.
    let w2 = w;
    sqlx::query("delete from app.comments")
        .execute(&w2.db.admin)
        .await
        .unwrap();
    let o = w2.send_all(w2.cl, LEAD, w2.v1, &[], t(1)).await;
    assert_eq!(o, SendOutcome::Refused("nothing_to_send"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn concurrent_sends_make_one_round(pool: PgPool) {
    let w = w(pool).await;
    w.draft(w.items[0], w.rv).await;
    w.draft(w.items[1], w.cl).await;
    let (drafts, verdicts) = w.batch(w.cl, w.v1).await;
    let input = SendInput {
        version: w.v1,
        expected_drafts: drafts,
        expected_verdicts: verdicts,
        approve_items: vec![],
        expected_join: None,
        chosen: None,
    };
    // Both may send the whole batch (UX review 12.2: a colleague's comment needs `approve`).
    let (a, b) = tokio::join!(
        w.send_raw(w.cl, LEAD, input.clone(), t(1)),
        w.send_raw(w.rv, LEAD, input.clone(), t(1)),
    );
    let rounds = [&a, &b]
        .iter()
        .filter(|o| matches!(o, SendOutcome::Sent { .. }))
        .count();
    assert_eq!(rounds, 1, "{a:?} {b:?}");
    let other = if matches!(a, SendOutcome::Sent { .. }) {
        b
    } else {
        a
    };
    assert!(
        matches!(
            &other,
            SendOutcome::BatchChanged { drafts, verdicts } if drafts.is_empty() && verdicts.is_empty()
        ),
        "{other:?}"
    );
    assert_eq!(w.n("select count(*) from app.rounds").await, 1);
    // A double click with the same (now stale) expectation: no second round.
    let again = w.send_raw(w.cl, LEAD, input, t(1)).await;
    assert!(
        matches!(again, SendOutcome::BatchChanged { .. }),
        "{again:?}"
    );
    assert_eq!(w.n("select count(*) from app.rounds").await, 1);
}

/// Fix C-11: a real race. The client has not started (an approval-only answer, no draft), so
/// the order decides: both requests queue on the project lock (held by a third transaction
/// until both wait), in a chosen order, and the second sees what the first did.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_vs_unshare_race(pool: PgPool) {
    race_send_unshare(pool, true).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unshare_vs_send_race(pool: PgPool) {
    race_send_unshare(pool, false).await;
}

async fn race_send_unshare(pool: PgPool, send_first: bool) {
    {
        let w = w(pool).await;
        let input = SendInput {
            version: w.v1,
            expected_drafts: vec![],
            expected_verdicts: vec![],
            approve_items: vec![w.items[0]],
            expected_join: None,
            chosen: None,
        };
        let waiting = || async {
            w.n("select count(*) from pg_stat_activity \
                 where datname = current_database() and wait_event_type = 'Lock'")
                .await
        };
        let mut gate = w.db.admin.begin().await.unwrap();
        sqlx::query("select 1 from app.projects where id = $1 for update")
            .bind(w.p1.as_uuid())
            .execute(&mut *gate)
            .await
            .unwrap();
        let send = w.send_raw(w.cl, LEAD, input, t(1));
        let unshare = async {
            with_user(&w.db.app, w.lead, async |c| {
                db::versions::unshare(c, w.p1, w.v1, w.lead, t(1)).await
            })
            .await
            .unwrap()
        };
        let release = async {
            // Both wait on the gate before it opens.
            for _ in 0..500 {
                if waiting().await >= 2 {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            assert_eq!(
                waiting().await,
                2,
                "both requests queue on the project lock"
            );
            gate.commit().await.unwrap();
        };
        // The first in the queue starts first; the other is started once it waits.
        let (o, u, ()) = if send_first {
            let (o, (u, ())) = tokio::join!(send, async {
                while waiting().await < 1 {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                tokio::join!(unshare, release)
            });
            (o, u, ())
        } else {
            let (u, (o, ())) = tokio::join!(unshare, async {
                while waiting().await < 1 {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
                tokio::join!(send, release)
            });
            (o, u, ())
        };
        let shared: String =
            sqlx::query_scalar("select visibility from app.versions where id = $1")
                .bind(w.v1.as_uuid())
                .fetch_one(&w.db.admin)
                .await
                .unwrap();
        if send_first {
            // The approval landed on the shared version; the client has started: no unshare.
            assert!(matches!(o, SendOutcome::Sent { round: None, .. }), "{o:?}");
            assert_eq!(u, Outcome::Refused("client_reviewing"));
            assert_eq!(shared, "shared");
            assert_eq!(w.n("select count(*) from app.approvals").await, 1);
        } else {
            // Taken back first: the client no longer sees the version at all.
            assert_eq!(u, Outcome::Done(()));
            assert_eq!(o, SendOutcome::NotFound);
            assert_eq!(shared, "internal");
            assert_eq!(w.n("select count(*) from app.approvals").await, 0);
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_vs_approve_race(pool: PgPool) {
    let w = w(pool).await;
    w.draft(w.items[0], w.rv).await;
    let (drafts, verdicts) = w.batch(w.rv, w.v1).await;
    let input = SendInput {
        version: w.v1,
        expected_drafts: drafts,
        expected_verdicts: verdicts,
        approve_items: vec![],
        expected_join: None,
        chosen: None,
    };
    let approve = async {
        with_user(&w.db.app, w.cl, async |c| {
            approve_version(c, w.p1, w.cl, w.v1, t(1)).await
        })
        .await
        .unwrap()
    };
    let (o, a) = tokio::join!(w.send_raw(w.rv, REVIEWER_ANY, input, t(1)), approve);
    match (&o, &a) {
        // The send first: the approval then goes through (the drafts were sent).
        (
            SendOutcome::Sent { .. },
            ApproveOutcome::Approved {
                milestone_done: true,
            },
        ) => {}
        // The approval first refuses the drafts; the send then goes through.
        (SendOutcome::Sent { .. }, ApproveOutcome::Refused("pending_comments")) => {}
        other => panic!("{other:?}"),
    }
    assert_eq!(w.n("select count(*) from app.rounds").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn extra_round_rule_follows_send_mode(pool: PgPool) {
    let w = w(pool).await;
    // Any member, at the limit (1 of 1 used): the built-in reviewer sends her own comments, but
    // an extra round is the client lead's to ask for (UX review 12.2).
    w.set_limit(1, "any_member").await;
    w.draft(w.items[0], w.rv).await;
    let o = w.send_all(w.rv, REVIEWER_ANY, w.v1, &[], t(1)).await;
    assert!(!sent(&o).2);
    w.start_work().await;
    w.draft(w.items[0], w.rv).await;
    let o = w.send_all(w.rv, REVIEWER_ANY, w.v1, &[], t(1)).await;
    assert_eq!(o, SendOutcome::Refused("extra_round_needs_lead"));
    let o = w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await;
    assert!(sent(&o).2, "the second send is extra");
    assert_eq!(
        w.n("select count(*) from app.approval_requests where status = 'pending'")
            .await,
        1
    );
    // Only client leads, at the limit: a send-only custom role is refused.
    w.set_limit(1, "client_lead_only").await;
    w.draft(w.items[0], w.cl).await;
    let o = w.send_all(w.cl, SEND_ONLY, w.v1, &[], t(1)).await;
    assert_eq!(o, SendOutcome::Refused("extra_round_needs_lead"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn limit_zero_every_send_is_extra(pool: PgPool) {
    let w = w(pool).await;
    w.set_limit(0, "any_member").await;
    w.draft(w.items[0], w.rv).await;
    // UX review 12.2: the reviewer may not ask for an extra round; the client lead sends it.
    let o = w.send_all(w.rv, REVIEWER_ANY, w.v1, &[], t(1)).await;
    assert_eq!(o, SendOutcome::Refused("extra_round_needs_lead"));
    let o = w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await;
    let (round, number, extra, _) = sent(&o);
    assert_eq!((number, extra), (1, true));
    let (kind, status, req_by): (String, String, Uuid) = sqlx::query_as(
        "select kind, status, requested_by from app.approval_requests where round_id = $1",
    )
    .bind(round.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (kind.as_str(), status.as_str(), req_by),
        ("extra_round", "pending", w.cl.as_uuid())
    );
    assert_eq!(
        w.n("select count(*) from app.project_history where kind = 'extra_round_requested'")
            .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn second_send_on_same_version_is_next_round(pool: PgPool) {
    let w = w(pool).await;
    w.draft(w.items[0], w.rv).await;
    let o = w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await;
    assert_eq!(sent(&o).1, 1);
    // Owner answer 1 (2 Dec 2026): a new round only once the studio started on the last one.
    w.start_work().await;
    let late = w.draft(w.items[1], w.rv).await;
    let o = w.send_all(w.cl, LEAD, w.v1, &[], t(2)).await;
    let (round, number, extra, _) = sent(&o);
    assert_eq!((number, extra), (2, false));
    // Comment numbers continue per milestone.
    assert_eq!(
        w.comment(late).await,
        ("open".into(), Some(2), Some(round.as_uuid()))
    );
    let (used, _) = with_user(&w.db.app, w.cl, async |c| counts(c, w.p1, None).await)
        .await
        .unwrap();
    assert_eq!(used, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn extra_approved_counts_extra_declined_closes_comments(pool: PgPool) {
    let w = w(pool).await;
    w.set_limit(0, "any_member").await;
    let a = w.draft(w.items[0], w.rv).await;
    let (r1, ..) = sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await);
    let request = |r: RoundId| {
        let w = &w;
        async move {
            ApprovalRequestId(
                sqlx::query_scalar("select id from app.approval_requests where round_id = $1")
                    .bind(r.as_uuid())
                    .fetch_one(&w.db.admin)
                    .await
                    .unwrap(),
            )
        }
    };
    let decide = |q: ApprovalRequestId, d: Decision, note: Option<&'static str>| {
        let w = &w;
        async move {
            with_user(&w.db.app, w.lead, async |c| {
                decide_extra(c, w.p1, q, d, note, w.lead, t(2)).await
            })
            .await
            .unwrap()
        }
    };
    let q1 = request(r1).await;
    assert_eq!(
        decide(q1, Decision::Approve, None).await,
        DecideOutcome::Approved
    );
    assert_eq!(
        decide(q1, Decision::Approve, None).await,
        DecideOutcome::Refused("already_decided")
    );
    // CLIENT-8: the next extra round only after the first was answered.
    w.start_work().await;
    let b = w.draft(w.items[1], w.rv).await;
    let (r2, ..) = sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await);
    let q2 = request(r2).await;
    assert_eq!(
        decide(q2, Decision::Decline, None).await,
        DecideOutcome::Refused("note_required")
    );
    assert_eq!(
        decide(q2, Decision::Decline, Some("Out of scope")).await,
        DecideOutcome::Declined
    );
    let counted: Vec<(i32, bool, Option<String>)> = sqlx::query_as(
        "select number, counted, not_counted_reason from app.rounds order by number",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        counted,
        vec![
            (1, true, None),
            (
                2,
                false,
                Some("Extra round not accepted: Out of scope".into())
            )
        ]
    );
    assert_eq!(w.comment(a).await.0, "open");
    let (status, reason): (String, Option<String>) =
        sqlx::query_as("select status, not_changing_reason from app.comments where id = $1")
            .bind(b.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (status.as_str(), reason.as_deref()),
        (
            "not_changing",
            Some("Extra round not accepted: Out of scope")
        )
    );
    let (used, extra) = with_user(&w.db.app, w.cl, async |c| counts(c, w.p1, None).await)
        .await
        .unwrap();
    assert_eq!((used, extra), (1, 1));
    assert_eq!(
        w.n("select count(*) from app.project_history where kind = 'extra_round_decided'")
            .await,
        2
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn not_counted_is_one_way_and_audited(pool: PgPool) {
    let w = w(pool).await;
    let client_round = RoundId(
        w.s.round(w.v1.as_uuid(), 1, w.cl, false, None)
            .await
            .unwrap(),
    );
    let logged_round = RoundId(
        w.s.round(
            w.v1.as_uuid(),
            2,
            w.lead,
            false,
            Some(db::testing::Recorded::call(d(12, 1), w.lead)),
        )
        .await
        .unwrap(),
    );
    let mark = |r: RoundId, reason: &'static str| {
        let w = &w;
        async move {
            with_user(&w.db.app, w.lead, async |c| {
                mark_not_counted(c, w.p1, r, reason, w.lead, t(2)).await
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(
        mark(client_round, "  ").await,
        Outcome::Refused("note_required")
    );
    assert_eq!(mark(client_round, "Tiny fix").await, Outcome::Done(()));
    assert_eq!(
        mark(client_round, "Again").await,
        Outcome::Refused("already_not_counted")
    );
    assert_eq!(
        mark(logged_round, "Logged by mistake").await,
        Outcome::Done(())
    );
    let audits: Vec<serde_json::Value> = sqlx::query_scalar(
        "select data from app.audit_events where action = 'round.not_counted' order by at, id",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(audits.len(), 2);
    assert_eq!(audits[0]["before"]["counted"], true);
    assert_eq!(audits[0]["after"]["counted"], false);
    assert_eq!(audits[0]["after"]["reason"], "Tiny fix");
    let (used, _) = with_user(&w.db.app, w.cl, async |c| counts(c, w.p1, None).await)
        .await
        .unwrap();
    assert_eq!(used, 0);
    // The database refuses counting it again.
    let back = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query("update app.rounds set counted = true where id = $1")
            .bind(client_round.as_uuid())
            .execute(c)
            .await
    })
    .await;
    assert!(back.is_err());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn partial_approval_in_send(pool: PgPool) {
    let w = w(pool).await;
    w.draft(w.items[1], w.rv).await;
    let o = w.send_all(w.cl, LEAD, w.v1, &[w.items[0]], t(1)).await;
    let (round, _, _, done) = sent(&o);
    assert!(!done);
    let (slot, file, r): (Uuid, Uuid, Option<Uuid>) =
        sqlx::query_as("select slot_id, file_id, round_id from app.approvals")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (slot, file, r),
        (w.slots[0], w.files[0], Some(round.as_uuid()))
    );
    assert_eq!(w.milestone_status().await.0, "not_started");
    // An item of another version is refused.
    let (_, other) = w.version(2, w.files, None).await;
    w.draft(w.items[1], w.rv).await;
    let o = w.send_all(w.cl, LEAD, w.v1, &[other[0]], t(1)).await;
    assert_eq!(o, SendOutcome::Refused("item_not_in_version"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cannot_approve_without_version_approve(pool: PgPool) {
    let w = w(pool).await;
    w.draft(w.items[1], w.rv).await;
    let o = w
        .send_all(w.rv, REVIEWER_ANY, w.v1, &[w.items[0]], t(1))
        .await;
    assert_eq!(o, SendOutcome::Refused("cannot_approve"));
    assert_eq!(w.n("select count(*) from app.rounds").await, 0);
    let o = w
        .send_all(w.rv, ClientPowers::default(), w.v1, &[], t(1))
        .await;
    assert_eq!(o, SendOutcome::Refused("cannot_send"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn carry_over_keeps_approval(pool: PgPool) {
    let w = w(pool).await;
    // Approve item 1 of V1 without comments: not a round (D4).
    let o = w.send_all(w.cl, LEAD, w.v1, &[w.items[0]], t(1)).await;
    assert_eq!(
        o,
        SendOutcome::Sent {
            round: None,
            number: None,
            extra: false,
            milestone_done: false,
            joined: false,
        }
    );
    assert_eq!(w.n("select count(*) from app.rounds").await, 0);
    // V2 keeps file a1 (carried over) and replaces b1.
    let b2 = w.image("b2.png").await;
    let (v2, items2) = w.version(2, [w.files[0], b2], Some(2)).await;
    let approved = with_user(&w.db.app, w.cl, async |c| {
        db::approvals::for_version(c, v2).await
    })
    .await
    .unwrap();
    assert_eq!(approved.len(), 1);
    assert_eq!(approved[0].item_id, items2[0]);
    assert_eq!(approved[0].approved_on_version, w.v1);
    // Approving the replaced item completes the review.
    let o = w.send_all(w.cl, LEAD, v2, &[items2[1]], t(2)).await;
    assert!(
        matches!(
            o,
            SendOutcome::Sent {
                milestone_done: true,
                ..
            }
        ),
        "{o:?}"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn complete_approval_sets_milestone_done(pool: PgPool) {
    let w = w(pool).await;
    let o = with_user(&w.db.app, w.cl, async |c| {
        approve_version(c, w.p1, w.cl, w.v1, t(3)).await
    })
    .await
    .unwrap();
    assert_eq!(
        o,
        ApproveOutcome::Approved {
            milestone_done: true
        }
    );
    let (status, completed) = w.milestone_status().await;
    assert_eq!((status.as_str(), completed), ("done", Some(t(3))));
    // Idempotent: a second approval is refused and completed_at stays.
    let o = with_user(&w.db.app, w.cl, async |c| {
        approve_version(c, w.p1, w.cl, w.v1, t(4)).await
    })
    .await
    .unwrap();
    assert_eq!(o, ApproveOutcome::Refused("review_approved"));
    assert_eq!(w.milestone_status().await.1, Some(t(3)));
    assert_eq!(
        w.n("select count(*) from app.project_history where kind = 'version_approved'")
            .await,
        1
    );
    // A later send is refused too.
    w.draft(w.items[0], w.rv).await;
    let o = w.send_all(w.cl, LEAD, w.v1, &[], t(4)).await;
    // The draft was written by the owner after approval; the send sees the review approved.
    assert_eq!(o, SendOutcome::Refused("review_approved"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn approve_refuses_with_pending_drafts(pool: PgPool) {
    let w = w(pool).await;
    w.draft(w.items[0], w.rv).await;
    let o = with_user(&w.db.app, w.cl, async |c| {
        approve_version(c, w.p1, w.cl, w.v1, t(3)).await
    })
    .await
    .unwrap();
    assert_eq!(o, ApproveOutcome::Refused("pending_comments"));
    assert_eq!(w.n("select count(*) from app.approvals").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn approve_verifies_unchecked_addressed(pool: PgPool) {
    let w = w(pool).await;
    let (v2, _, c) = w.addressed_world().await;
    assert_eq!(w.comment(c).await.0, "addressed");
    let o = with_user(&w.db.app, w.cl, async |conn| {
        approve_version(conn, w.p1, w.cl, v2, t(3)).await
    })
    .await
    .unwrap();
    assert_eq!(
        o,
        ApproveOutcome::Approved {
            milestone_done: true
        }
    );
    assert_eq!(w.comment(c).await.0, "verified");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn verdicts_applied_at_send_reopen_marks_original(pool: PgPool) {
    let w = w(pool).await;
    let (v2, items2, c1) = w.addressed_world().await;
    // A second addressed comment.
    let round: Uuid = sqlx::query_scalar("select id from app.rounds")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let c2 = CommentId(
        w.s.comment(NewComment {
            status: "addressed",
            addressed_in: Some(v2.as_uuid()),
            ..NewComment::sent(w.items[1].as_uuid(), w.cl, round, 2)
        })
        .await
        .unwrap(),
    );
    // "Looks good" on c2; "Still needs work" on c1.
    let ok = with_user(&w.db.app, w.rv, async |c| {
        db::verdicts::set_verdict(c, w.p1, c2, w.rv, true, t(3)).await
    })
    .await
    .unwrap();
    assert_eq!(ok, Outcome::Done(()));
    let reopen = with_user(&w.db.app, w.rv, async |c| {
        db::verdicts::reopen(
            c,
            w.p1,
            c1,
            w.rv,
            &db::verdicts::ReopenInput {
                item: items2[0],
                body: "Still too light".into(),
                anchor: domain::review::AnchorInput {
                    mark: domain::review::Mark::Whole,
                    frame: None,
                    range: None,
                },
            },
            t(3),
        )
        .await
    })
    .await
    .unwrap();
    let Outcome::Done(new) = reopen else {
        panic!("{reopen:?}")
    };
    // Verdicts on a non-addressed comment are refused.
    let bad = with_user(&w.db.app, w.rv, async |c| {
        db::verdicts::set_verdict(c, w.p1, new, w.rv, true, t(3)).await
    })
    .await
    .unwrap();
    assert_eq!(bad, Outcome::Refused("not_addressed"));
    let (drafts, verdicts) = w.batch(w.cl, v2).await;
    assert_eq!((drafts, verdicts.clone()), (vec![new], vec![c2]));
    let o = w.send_all(w.cl, LEAD, v2, &[], t(3)).await;
    let (_, number, _, _) = sent(&o);
    assert_eq!(number, 2);
    assert_eq!(w.comment(c1).await.0, "reopened");
    assert_eq!(w.comment(c2).await.0, "verified");
    assert_eq!(w.comment(new).await.0, "open");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn addressed_marks_only_until_shared_and_only_earlier_open_comments(pool: PgPool) {
    let w = w(pool).await;
    let round =
        w.s.round(w.v1.as_uuid(), 1, w.cl, false, None)
            .await
            .unwrap();
    let open = CommentId(
        w.s.comment(NewComment::sent(w.items[0].as_uuid(), w.cl, round, 1))
            .await
            .unwrap(),
    );
    let closed = CommentId(
        w.s.comment(NewComment {
            status: "not_changing",
            not_changing_reason: Some("Brand rule"),
            ..NewComment::sent(w.items[1].as_uuid(), w.cl, round, 2)
        })
        .await
        .unwrap(),
    );
    let studio = CommentId(
        w.s.comment(NewComment::studio(w.items[0].as_uuid(), w.lead))
            .await
            .unwrap(),
    );
    let other_ms =
        w.s.milestone(
            w.p1,
            2,
            "Look review",
            MilestoneKind::Review,
            d(12, 6),
            d(12, 9),
        )
        .await
        .unwrap();
    let other_slot = w.s.slot(other_ms, 0, "Look", w.lead).await.unwrap();
    let other_v =
        w.s.version(NewVersion {
            items: &[(other_slot, w.files[0])],
            ..NewVersion::internal(other_ms, 1, w.lead)
        })
        .await
        .unwrap();
    let (v2, _) = w.version(2, w.files, None).await;
    let mark = |v: VersionId, c: CommentId| {
        let w = &w;
        async move {
            with_user(&w.db.app, w.lead, async |conn| {
                db::addresses::mark(conn, w.p1, v, c, w.lead, t(2)).await
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(mark(v2, open).await, Outcome::Done(()));
    assert_eq!(mark(v2, open).await, Outcome::Done(()), "idempotent");
    assert_eq!(mark(v2, closed).await, Outcome::Refused("comment_not_open"));
    assert_eq!(mark(v2, studio).await, Outcome::Refused("comment_not_open"));
    // The comment's own version is not earlier than itself.
    assert_eq!(mark(w.v1, open).await, Outcome::Refused("version_frozen"));
    assert_eq!(
        mark(VersionId(other_v), open).await,
        Outcome::Refused("other_milestone")
    );
    assert_eq!(
        w.n("select count(*) from app.audit_events where action = 'comment.addressed_marked'")
            .await,
        1
    );
    // Shared: frozen.
    with_user(&w.db.app, w.lead, async |c| {
        db::versions::share(c, w.p1, v2, w.lead, t(2)).await
    })
    .await
    .unwrap();
    let unmark = with_user(&w.db.app, w.lead, async |c| {
        db::addresses::unmark(c, w.p1, v2, open, w.lead, t(2)).await
    })
    .await
    .unwrap();
    assert_eq!(unmark, Outcome::Refused("version_frozen"));
    // A client cannot see the marks of an internal version, but sees them once shared.
    let seen = with_user(&w.db.app, w.cl, async |c| {
        db::addresses::of_version(c, v2).await
    })
    .await
    .unwrap();
    assert_eq!(seen, vec![open]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn share_applies_addressed_marks(pool: PgPool) {
    let w = w(pool).await;
    let (v2, _, c) = w.addressed_world().await;
    let (status, addressed_in): (String, Option<Uuid>) =
        sqlx::query_as("select status, addressed_in_version_id from app.comments where id = $1")
            .bind(c.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (status.as_str(), addressed_in),
        ("addressed", Some(v2.as_uuid()))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn late_send_flags_delay_once(pool: PgPool) {
    let w = w(pool).await;
    w.s.set_feedback_due(w.v1.as_uuid(), d(12, 2))
        .await
        .unwrap();
    // On time: no flag.
    w.draft(w.items[0], w.rv).await;
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(2)).await);
    assert_eq!(w.n("select count(*) from app.client_delay_flags").await, 0);
    // Two days late: one flag for this round.
    w.start_work().await;
    w.draft(w.items[0], w.rv).await;
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(4)).await);
    let notes: Vec<(String, String, NaiveDate, NaiveDate)> =
        sqlx::query_as("select source, note, expected_on, arrived_on from app.client_delay_flags")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        notes,
        vec![(
            "auto".into(),
            "Feedback was due Wed 2 Dec and arrived Fri 4 Dec, 2 days late".into(),
            d(12, 2),
            d(12, 4)
        )]
    );
    // A later late answer on the same version adds none (fix C-11: one flag per version).
    w.logged(w.items[1]).await;
    sent(&w.record(w.v1, vec![], &[], d(12, 3), t(5)).await);
    assert_eq!(w.n("select count(*) from app.client_delay_flags").await, 1);
    // The next version: a round recorded late but agreed on time adds no flag.
    let (v2, items2) = w.version(2, w.files, Some(2)).await;
    w.s.set_feedback_due(v2.as_uuid(), d(12, 7)).await.unwrap();
    w.logged(items2[1]).await;
    sent(&w.record(v2, vec![], &[], d(12, 7), t(9)).await);
    assert_eq!(w.n("select count(*) from app.client_delay_flags").await, 1);
    // Agreed late: flagged with the day agreed, "(recorded by the studio)".
    w.logged(items2[1]).await;
    sent(&w.record(v2, vec![], &[], d(12, 8), t(9)).await);
    let note: String = sqlx::query_scalar(
        "select note from app.client_delay_flags where arrived_on = '2026-12-08'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        note,
        "Feedback was due Mon 7 Dec and arrived Tue 8 Dec, 1 day late (recorded by the studio)"
    );
    // A late approval of that version adds none either.
    let o = with_user(&w.db.app, w.cl, async |c| {
        approve_version(c, w.p1, w.cl, v2, t(10)).await
    })
    .await
    .unwrap();
    assert!(matches!(o, ApproveOutcome::Approved { .. }));
    assert_eq!(w.n("select count(*) from app.client_delay_flags").await, 2);
}

/// SPEC-3: a feedback day on a day off is the next working day on every screen, so feedback on
/// that day is not late.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn feedback_on_the_shown_due_day_is_not_late(pool: PgPool) {
    let w = w(pool).await;
    // Sunday 6 Dec; the client read "Mon 7 Dec".
    w.s.set_feedback_due(w.v1.as_uuid(), d(12, 6))
        .await
        .unwrap();
    w.draft(w.items[0], w.rv).await;
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(7)).await);
    assert_eq!(w.n("select count(*) from app.client_delay_flags").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_round_counts_and_numbers(pool: PgPool) {
    let w = w(pool).await;
    let a = w.logged(w.items[0]).await;
    let b = w.logged(w.items[1]).await;
    let draft = w.draft(w.items[0], w.rv).await;
    let o = w.record(w.v1, vec![], &[], d(12, 1), t(2)).await;
    let (round, number, extra, _) = sent(&o);
    assert_eq!((number, extra), (1, false));
    for (id, n) in [(a, 1), (b, 2)] {
        assert_eq!(
            w.comment(id).await,
            ("open".into(), Some(n), Some(round.as_uuid()))
        );
    }
    // The client's draft is untouched.
    assert_eq!(w.comment(draft).await.0, "pending");
    let (sent_by, record, arrived, counted): (Uuid, Option<Uuid>, NaiveDate, bool) =
        sqlx::query_as("select sent_by, on_behalf_id, arrived_on, counted from app.rounds")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (sent_by, arrived, counted),
        (w.lead.as_uuid(), d(12, 1), true)
    );
    let (kind, subject): (String, Uuid) =
        sqlx::query_as("select subject_kind, subject_id from app.on_behalf_records where id = $1")
            .bind(record.unwrap())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!((kind.as_str(), subject), ("round", round.as_uuid()));
    let (h_kind, h_side, h_record, h_day): (String, String, Option<Uuid>, NaiveDate) =
        sqlx::query_as(
            "select kind, actor_side, on_behalf_id, happened_on from app.project_history",
        )
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        (h_kind.as_str(), h_side.as_str(), h_record, h_day),
        ("feedback_sent", "studio", record, d(12, 1))
    );
    let (used, _) = with_user(&w.db.app, w.cl, async |c| counts(c, w.p1, None).await)
        .await
        .unwrap();
    assert_eq!(used, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_round_refuses_changed_logged_set(pool: PgPool) {
    let w = w(pool).await;
    let a = w.logged(w.items[0]).await;
    let stale = vec![a];
    let b = w.logged(w.items[1]).await;
    let o = with_user(&w.db.app, w.lead, async |c| {
        record_feedback(
            c,
            w.p1,
            w.lead,
            &agreed(d(12, 1)),
            &RecordInput {
                version: w.v1,
                expected_logged: stale,
                verdicts: vec![],
                expected_verdicts: vec![],
                approve_items: vec![],
            },
            t(2),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(
        o,
        SendOutcome::BatchChanged {
            drafts: vec![a, b],
            verdicts: vec![]
        }
    );
    assert_eq!(w.n("select count(*) from app.rounds").await, 0);
    assert_eq!(w.n("select count(*) from app.on_behalf_records").await, 0);
    // Nothing logged: nothing to record.
    sqlx::query("delete from app.comments")
        .execute(&w.db.admin)
        .await
        .unwrap();
    let o = w.record(w.v1, vec![], &[], d(12, 1), t(2)).await;
    assert_eq!(o, SendOutcome::Refused("nothing_to_record"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_round_and_client_send_race_one_round(pool: PgPool) {
    let w = w(pool).await;
    let logged = w.logged(w.items[0]).await;
    let draft = w.draft(w.items[1], w.rv).await;
    let record = w.record(w.v1, vec![], &[], d(12, 1), t(2));
    let client = w.send_all(w.cl, LEAD, w.v1, &[], t(2));
    let (r, c) = tokio::join!(record, client);
    let (r_round, r_n, ..) = sent(&r);
    let (c_round, c_n, ..) = sent(&c);
    // Owner answer 1: recorded first, the client's own comments join that round; sent first, the
    // recorded ones are a round of their own (their record belongs to it).
    if r_n == 1 {
        assert_eq!((c_round, c_n), (r_round, 1));
        assert!(joined(&c));
    } else {
        assert_eq!((c_n, r_n), (1, 2));
        assert_ne!(r_round, c_round);
    }
    assert_eq!(w.comment(logged).await.2, Some(r_round.as_uuid()));
    assert_eq!(w.comment(draft).await.2, Some(c_round.as_uuid()));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn logged_round_at_limit_is_extra_with_recorded_request(pool: PgPool) {
    let w = w(pool).await;
    w.set_limit(0, "client_lead_only").await;
    w.logged(w.items[0]).await;
    let (round, _, extra, _) = sent(&w.record(w.v1, vec![], &[], d(12, 1), t(2)).await);
    assert!(extra);
    let (q, q_record, r_record, by): (Uuid, Option<Uuid>, Option<Uuid>, Uuid) = sqlx::query_as(
        "select q.id, q.on_behalf_id, r.on_behalf_id, q.requested_by from app.approval_requests q \
         join app.rounds r on r.id = q.round_id where r.id = $1",
    )
    .bind(round.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert!(q_record.is_some());
    assert_eq!((q_record, by), (r_record, w.lead.as_uuid()));
    // The studio then decides it as usual.
    let o = with_user(&w.db.app, w.lead, async |c| {
        decide_extra(
            c,
            w.p1,
            ApprovalRequestId(q),
            Decision::Approve,
            None,
            w.lead,
            t(2),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(o, DecideOutcome::Approved);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_reopen_marks_original_reopened(pool: PgPool) {
    let w = w(pool).await;
    let (v2, items2, c1) = w.addressed_world().await;
    w.s.comment(NewComment {
        status: "logged",
        body: "Client: still too light",
        logged_by: Some(w.lead),
        reopens: Some(c1.as_uuid()),
        ..NewComment::draft(items2[0].as_uuid(), w.lead)
    })
    .await
    .unwrap();
    sent(&w.record(v2, vec![], &[], d(12, 3), t(3)).await);
    assert_eq!(w.comment(c1).await.0, "reopened");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_approval_with_client_drafts(pool: PgPool) {
    let w = w(pool).await;
    let draft = w.draft(w.items[0], w.rv).await;
    let (o, _started) = with_user(&w.db.app, w.lead, async |c| {
        record_approval(c, w.p1, w.lead, &agreed(d(12, 2)), w.v1, t(3)).await
    })
    .await
    .unwrap();
    assert_eq!(
        o,
        ApproveOutcome::Approved {
            milestone_done: true
        }
    );
    assert_eq!(w.milestone_status().await.0, "done");
    assert_eq!(w.comment(draft).await.0, "pending");
    let records: i64 = w
        .n(
            "select count(*) from app.approvals a join app.on_behalf_records r \
            on r.id = a.on_behalf_id where r.subject_kind = 'approval'",
        )
        .await;
    assert_eq!(records, 2);
    // The client's later send is refused: the review is approved.
    let o = w.send_all(w.cl, LEAD, w.v1, &[], t(4)).await;
    assert_eq!(o, SendOutcome::Refused("review_approved"));
    // Recording it again: the review is complete.
    let (o, _) = with_user(&w.db.app, w.lead, async |c| {
        record_approval(c, w.p1, w.lead, &agreed(d(12, 2)), w.v1, t(3)).await
    })
    .await
    .unwrap();
    assert_eq!(o, ApproveOutcome::Refused("review_approved"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_verdicts_apply_like_the_clients(pool: PgPool) {
    let w = w(pool).await;
    let (v2, items2, c1) = w.addressed_world().await;
    w.logged(items2[1]).await;
    sent(&w.record(v2, vec![(c1, true)], &[], d(12, 3), t(3)).await);
    assert_eq!(w.comment(c1).await.0, "verified");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn nothing_is_audited_before_send(pool: PgPool) {
    let w = w(pool).await;
    let (v2, items2, c1) = w.addressed_world().await;
    let before = w.audit_count().await;
    // Drafts (fixtures), a verdict and a "still needs work" draft: no audit row.
    w.draft(items2[1], w.rv).await;
    with_user(&w.db.app, w.rv, async |c| {
        db::verdicts::set_verdict(c, w.p1, c1, w.rv, true, t(3)).await?;
        db::verdicts::set_verdict(c, w.p1, c1, w.rv, false, t(3)).await
    })
    .await
    .unwrap();
    assert_eq!(w.audit_count().await, before);
    let o = w.send_all(w.cl, LEAD, v2, &[], t(3)).await;
    let (round, ..) = sent(&o);
    let audits: Vec<(String, serde_json::Value)> =
        sqlx::query_as("select action, data from app.audit_events order by at, id offset $1")
            .bind(before)
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(audits.len(), 1, "{audits:?}");
    assert_eq!(audits[0].0, "round.sent");
    assert_eq!(audits[0].1["number"], 2);
    assert!(
        !audits[0].1.to_string().contains("Make the cap darker"),
        "no bodies"
    );
    let _ = round;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn date_change_decide_uses_shared_primitive(pool: PgPool) {
    let w = w(pool).await;
    // A pending date change, decided twice by the client: the second is already decided.
    let id: Uuid = sqlx::query_scalar(
        "insert into app.date_change_requests \
         (studio_id, project_id, milestone_id, from_date, to_date, reason, requested_by, requested_at) \
         values ($1, $2, $3, '2026-12-05', '2026-12-08', 'Assets arrived late', $4, now()) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(w.ms.as_uuid())
    .bind(w.lead.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    let decide = || async {
        with_user(&w.db.app, w.cl, async |c| {
            db::date_changes::decide(
                c,
                domain::ids::DateChangeId(id),
                false,
                Some("Not now"),
                w.cl,
                t(1),
            )
            .await
        })
        .await
        .unwrap()
    };
    assert_eq!(decide().await, db::date_changes::DecideOutcome::Declined);
    assert_eq!(
        decide().await,
        db::date_changes::DecideOutcome::AlreadyDecided
    );
    // Withdrawing a decided request changes nothing.
    let withdrawn = with_user(&w.db.app, w.lead, async |c| {
        db::date_changes::withdraw(c, domain::ids::DateChangeId(id), w.lead, t(1)).await
    })
    .await
    .unwrap();
    assert!(!withdrawn);
    let _ = (
        Cap::ExtraRoundDecide,
        ProjectScope::All,
        Side::Client,
        w.artist,
        w.roles.lead,
    );
}

// =============================================================================================
// Plan 4 fix round A (gate findings C-2, C-4, C-5, C-6, C-11, P-2, S-4)
// =============================================================================================

impl W {
    /// Check "looks good" on `c` as `who` (a client draft mark).
    async fn check(&self, who: UserId, c: CommentId) {
        let o = with_user(&self.db.app, who, async |conn| {
            db::verdicts::set_verdict(conn, self.p1, c, who, true, t(3)).await
        })
        .await
        .unwrap();
        assert_eq!(o, Outcome::Done(()));
    }

    async fn client_started(&self, v: VersionId) -> bool {
        with_user(&self.db.app, self.lead, async |c| {
            db::rounds::client_started(c, v).await
        })
        .await
        .unwrap()
    }

    /// The pending extra round of a fresh send (limit 0): its round and its one comment.
    async fn pending_extra(&self) -> (RoundId, CommentId) {
        self.set_limit(0, "any_member").await;
        let c = self.draft(self.items[0], self.rv).await;
        let (round, _, extra, _) = sent(&self.send_all(self.cl, LEAD, self.v1, &[], t(1)).await);
        assert!(extra);
        (round, c)
    }

    async fn approve(&self, who: UserId, v: VersionId, now: DateTime<Utc>) -> ApproveOutcome {
        with_user(&self.db.app, who, async |c| {
            approve_version(c, self.p1, who, v, now).await
        })
        .await
        .unwrap()
    }

    async fn reopen(&self, now: DateTime<Utc>) -> Outcome<()> {
        with_user(&self.db.app, self.lead, async |c| {
            db::milestones::reopen_review(
                c,
                self.ms,
                "The client changed the brand colour",
                self.lead,
                now,
            )
            .await
        })
        .await
        .unwrap()
    }

    async fn facts(&self, who: UserId, v: VersionId) -> domain::review::ReviewFacts {
        with_user(&self.db.app, who, async |c| {
            db::review_core::review_facts(c, v).await
        })
        .await
        .unwrap()
        .unwrap()
    }
}

/// C-2: a send of "looks good" checks only (no comments, no approvals) is not a round, but it
/// is audited and has a history line like every client answer.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn verdicts_only_send_is_audited_and_in_history(pool: PgPool) {
    let w = w(pool).await;
    let (v2, _, c) = w.addressed_world().await;
    w.check(w.rv, c).await;
    let o = w.send_all(w.cl, LEAD, v2, &[], t(3)).await;
    assert!(matches!(o, SendOutcome::Sent { round: None, .. }), "{o:?}");
    assert_eq!(w.comment(c).await.0, "verified");
    let audits: Vec<serde_json::Value> =
        sqlx::query_scalar("select data from app.audit_events where action = 'verdicts.sent'")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(audits.len(), 1, "one audit row");
    assert_eq!(audits[0]["verdicts"], serde_json::json!([c]));
    let (side, facts): (String, serde_json::Value) = sqlx::query_as(
        "select actor_side, facts from app.project_history where kind = 'changes_checked'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(side, "client");
    assert_eq!(facts["checked"], 1);
}

/// C-2: once the client checked a change of a version (verified or still needs work), the
/// client has started on it (the version can no longer be taken back).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn checked_changes_count_as_client_started(pool: PgPool) {
    let w = w(pool).await;
    let (v2, _, c) = w.addressed_world().await;
    assert!(!w.client_started(v2).await);
    w.check(w.rv, c).await;
    sent_none(&w.send_all(w.cl, LEAD, v2, &[], t(3)).await);
    assert!(
        w.client_started(v2).await,
        "a verified change of v2 is the client's answer"
    );
    let unshare = with_user(&w.db.app, w.lead, async |conn| {
        db::versions::unshare(conn, w.p1, v2, w.lead, t(4)).await
    })
    .await
    .unwrap();
    assert_eq!(unshare, Outcome::Refused("client_reviewing"));
}

fn sent_none(o: &SendOutcome) {
    assert!(matches!(o, SendOutcome::Sent { round: None, .. }), "{o:?}");
}

/// C-4: the comments of an extra round waiting for a Lead cannot be ticked as addressed.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn extra_round_pending_refuses_ticks(pool: PgPool) {
    let w = w(pool).await;
    let (_, c) = w.pending_extra().await;
    let (v2, _) = w.version(2, w.files, None).await;
    let o = with_user(&w.db.app, w.lead, async |conn| {
        db::addresses::mark(conn, w.p1, v2, c, w.lead, t(2)).await
    })
    .await
    .unwrap();
    assert_eq!(o, Outcome::Refused("extra_round_pending"));
}

/// C-4: a share skips ticks on comments of a pending extra round (ticked before the round was
/// sent as extra), and a decline removes them.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn share_skips_and_decline_unticks_pending_extra_comments(pool: PgPool) {
    let w = w(pool).await;
    let (round, c) = w.pending_extra().await;
    let (v2, _) = w.version(2, w.files, None).await;
    let (v3, _) = w.version(3, w.files, None).await;
    for v in [v2, v3] {
        sqlx::query(
            "insert into app.comment_addresses (comment_id, version_id, studio_id, project_id, \
             marked_by, marked_at) values ($1, $2, $3, $4, $5, now())",
        )
        .bind(c.as_uuid())
        .bind(v.as_uuid())
        .bind(w.s.id.as_uuid())
        .bind(w.p1.as_uuid())
        .bind(w.lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    let shared = with_user(&w.db.app, w.lead, async |conn| {
        db::versions::share(conn, w.p1, v2, w.lead, t(2)).await
    })
    .await
    .unwrap();
    assert!(matches!(shared, Outcome::Done(_)), "{shared:?}");
    assert_eq!(
        w.comment(c).await.0,
        "open",
        "the share skipped the waiting comment"
    );
    let q: Uuid = sqlx::query_scalar("select id from app.approval_requests where round_id = $1")
        .bind(round.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let d = with_user(&w.db.app, w.lead, async |conn| {
        decide_extra(
            conn,
            w.p1,
            ApprovalRequestId(q),
            Decision::Decline,
            Some("Out of scope"),
            w.lead,
            t(3),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(d, DecideOutcome::Declined);
    assert_eq!(
        w.n(&format!(
            "select count(*) from app.comment_addresses where comment_id = '{}'",
            c.as_uuid()
        ))
        .await,
        0,
        "the decline unticked the closed comment"
    );
}

/// C-5 (ruling): a client send that would complete the review while also sending comments is
/// refused; the comments go first.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn send_completing_with_comments_is_refused(pool: PgPool) {
    let w = w(pool).await;
    w.draft(w.items[0], w.rv).await;
    let o = w.send_all(w.cl, LEAD, w.v1, &w.items, t(1)).await;
    assert_eq!(o, SendOutcome::Refused("send_comments_first"));
    assert_eq!(w.n("select count(*) from app.rounds").await, 0);
    assert_eq!(w.n("select count(*) from app.approvals").await, 0);
    // Approving part of the version with the comments is fine.
    let o = w.send_all(w.cl, LEAD, w.v1, &[w.items[1]], t(1)).await;
    assert!(!sent(&o).3);
}

/// C-6 (ruling): after Reopen review and until it is approved again the client may comment,
/// the review does not read Approved and the release gate is closed; approving again completes.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reopened_review_takes_comments_until_approved_again(pool: PgPool) {
    let w = w(pool).await;
    assert!(matches!(
        w.approve(w.cl, w.v1, t(2)).await,
        ApproveOutcome::Approved {
            milestone_done: true
        }
    ));
    assert!(w.facts(w.cl, w.v1).await.complete);
    assert_eq!(w.reopen(t(3)).await, Outcome::Done(()));
    let f = w.facts(w.cl, w.v1).await;
    assert!(!f.complete, "a reopened review is not complete");
    assert_eq!(domain::review::client_may_comment(&f), Ok(()));
    assert_eq!(
        domain::review::review_state(&f),
        domain::review::ReviewState::WithClient
    );
    let gate = with_user(&w.db.app, w.lead, async |c| {
        db::review_state::release_facts(c, w.p1, w.ms).await
    })
    .await
    .unwrap();
    assert_eq!(domain::review::release_gate(&gate.0), Err("not_approved"));
    // The client comments and sends.
    w.draft(w.items[0], w.rv).await;
    let (_, _, _, done) = sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(4)).await);
    assert!(!done);
    assert_eq!(
        domain::review::review_state(&w.facts(w.cl, w.v1).await),
        domain::review::ReviewState::WithStudio
    );
    // Approved again: complete, Done, the gate open.
    assert!(matches!(
        w.approve(w.cl, w.v1, t(5)).await,
        ApproveOutcome::Approved {
            milestone_done: true
        }
    ));
    assert_eq!(w.milestone_status().await.0, "done");
    assert!(w.facts(w.cl, w.v1).await.complete);
}

/// C-6: an archived project's review cannot be reopened.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reopen_refuses_archived_projects(pool: PgPool) {
    let w = w(pool).await;
    assert!(matches!(
        w.approve(w.cl, w.v1, t(2)).await,
        ApproveOutcome::Approved { .. }
    ));
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(w.reopen(t(3)).await, Outcome::Refused("project_archived"));
    assert_eq!(w.milestone_status().await.0, "done");
}

/// C-11: one automatic delay flag per version, however many late answers it gets.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn one_delay_flag_per_version(pool: PgPool) {
    let w = w(pool).await;
    w.s.set_feedback_due(w.v1.as_uuid(), d(12, 2))
        .await
        .unwrap();
    w.draft(w.items[0], w.rv).await;
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(4)).await);
    w.start_work().await;
    w.draft(w.items[1], w.rv).await;
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(5)).await);
    assert!(matches!(
        w.approve(w.cl, w.v1, t(6)).await,
        ApproveOutcome::Approved { .. }
    ));
    assert_eq!(w.n("select count(*) from app.client_delay_flags").await, 1);
}

/// C-11: a recorded "still needs work" reopens only a comment addressed in the version it is
/// logged on (the client's rule): not one addressed in an earlier version.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_reopen_only_of_changes_addressed_here(pool: PgPool) {
    let w = w(pool).await;
    let (_, _, c) = w.addressed_world().await;
    let (v3, items3) = w.version(3, w.files, Some(3)).await;
    let log = with_user(&w.db.app, w.lead, async |conn| {
        db::comments::create_logged(
            conn,
            w.p1,
            w.lead,
            &db::comments::NewComment {
                version: v3,
                item: items3[0],
                body: "Client: still too light",
                anchor: domain::review::AnchorInput {
                    mark: domain::review::Mark::Whole,
                    frame: None,
                    range: None,
                },
                reopens: Some(c),
                whole_version: false,
            },
            t(3),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(log, Outcome::Refused("not_addressed"));
}

/// P-2: the studio records an answer that is only checks (no logged comment): not a round, the
/// checks applied, one `approval` record, audited, with a history line carrying the note.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_checks_only_answer(pool: PgPool) {
    let w = w(pool).await;
    let (v2, _, c) = w.addressed_world().await;
    let o = w.record(v2, vec![(c, true)], &[], d(12, 3), t(3)).await;
    sent_none(&o);
    assert_eq!(w.comment(c).await.0, "verified");
    assert_eq!(
        w.n("select count(*) from app.rounds where on_behalf_id is not null")
            .await,
        0
    );
    let (kind, side, note): (String, String, String) = sqlx::query_as(
        "select h.kind, h.actor_side, r.note from app.project_history h \
         join app.on_behalf_records r on r.id = h.on_behalf_id",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (kind.as_str(), side.as_str(), note.as_str()),
        ("changes_checked", "studio", "Agreed on the review call.")
    );
    let audit: serde_json::Value =
        sqlx::query_scalar("select data from app.audit_events where action = 'verdicts.sent'")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert!(audit["on_behalf"].is_object(), "{audit}");
    // Nothing at all: nothing to record.
    let o = w.record(v2, vec![], &[], d(12, 3), t(3)).await;
    assert_eq!(o, SendOutcome::Refused("nothing_to_record"));
}

/// P-2: item approvals recorded without comments, twice on one version (one item, then the
/// other): each its own answer with its own record; the second completes the review.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_item_approvals_only_answers(pool: PgPool) {
    let w = w(pool).await;
    sent_none(&w.record(w.v1, vec![], &[w.items[0]], d(12, 2), t(2)).await);
    let o = w.record(w.v1, vec![], &[w.items[1]], d(12, 3), t(3)).await;
    assert!(
        matches!(
            o,
            SendOutcome::Sent {
                round: None,
                milestone_done: true,
                ..
            }
        ),
        "{o:?}"
    );
    assert_eq!(
        w.n(
            "select count(*) from app.approvals a join app.on_behalf_records r \
             on r.id = a.on_behalf_id where r.subject_kind = 'approval' and a.round_id is null"
        )
        .await,
        2
    );
    assert_eq!(w.n("select count(*) from app.on_behalf_records").await, 2);
    // CLIENT-1: one item of two is "items approved"; the second completes the version.
    for kind in ["items_approved", "version_approved"] {
        assert_eq!(
            w.n(&format!(
                "select count(*) from app.project_history where kind = '{kind}' \
                 and on_behalf_id is not null"
            ))
            .await,
            1,
            "{kind}"
        );
    }
}

/// S-4: the database backstop for studio contexts: an addressed comment moves to verified or
/// reopened only inside a recorded decision, a logged comment opens only into a recorded
/// round, and a sent comment's number, round and send time never change.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_comment_moves_are_backstopped(pool: PgPool) {
    let w = w(pool).await;
    let (v2, items2, c) = w.addressed_world().await;
    let raw = |sql: String| {
        let w = &w;
        async move {
            with_user(&w.db.app, w.lead, async |conn| {
                sqlx::query(&sql).execute(conn).await.map(|_| ())
            })
            .await
            .map_err(|e| e.to_string())
        }
    };
    let err = raw(format!(
        "update app.comments set status = 'verified' where id = '{}'",
        c.as_uuid()
    ))
    .await
    .unwrap_err();
    assert!(err.contains("comment_not_recorded"), "{err}");
    // A logged comment into a round the client sent (no record): refused.
    let logged = w.logged(items2[0]).await;
    let client_round: Uuid =
        sqlx::query_scalar("select id from app.rounds order by number limit 1")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    let err = raw(format!(
        "update app.comments set status = 'open', number = 9, round_id = '{client_round}', \
         sent_at = now() where id = '{}'",
        logged.as_uuid()
    ))
    .await
    .unwrap_err();
    assert!(err.contains("comment_not_recorded"), "{err}");
    // A sent comment's number is fixed.
    let err = raw(format!(
        "update app.comments set number = 42 where id = '{}'",
        c.as_uuid()
    ))
    .await
    .unwrap_err();
    assert!(err.contains("comment_fixed"), "{err}");
    // The recorded flows still work.
    sent(&w.record(v2, vec![(c, true)], &[], d(12, 3), t(3)).await);
    assert_eq!(w.comment(c).await.0, "verified");
}

/// P-1 support (fix round A): the studio's list of a version also holds the comments that
/// version addressed (made on earlier versions), so Log mode can record "still needs work".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_list_of_a_version_holds_what_it_addressed(pool: PgPool) {
    let w = w(pool).await;
    let (v2, _, c) = w.addressed_world().await;
    let rows = with_user(&w.db.app, w.lead, async |conn| {
        db::comments::list_studio(
            conn,
            w.p1,
            &db::comments::StudioFilter {
                version: Some(v2),
                ..Default::default()
            },
        )
        .await
    })
    .await
    .unwrap();
    assert!(
        rows.iter().any(|r| r.id == c && r.addressed_in == Some(v2)),
        "{rows:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// UX redesign S1
// ---------------------------------------------------------------------------------------------

fn joined(o: &SendOutcome) -> bool {
    matches!(o, SendOutcome::Sent { joined: true, .. })
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn late_comments_join_the_untouched_round(pool: PgPool) {
    let w = w(pool).await;
    w.set_limit(1, "any_member").await;
    w.s.set_feedback_due(w.v1.as_uuid(), d(12, 2))
        .await
        .unwrap();
    assert_eq!(w.joins(w.v1).await, None, "nothing sent yet");
    w.draft(w.items[0], w.rv).await;
    let (r1, ..) = sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(2)).await);
    assert_eq!(w.joins(w.v1).await, Some(1));

    // Another member, at the round limit, two days after the due day, with an item approved:
    // the same round, no extra-round request, no delay flag.
    let late = w.draft(w.items[0], w.rv).await;
    let o = w.send_all(w.cl, LEAD, w.v1, &[w.items[1]], t(4)).await;
    assert!(joined(&o));
    let (round, number, extra, _) = sent(&o);
    assert_eq!((round, number, extra), (r1, 1, false));
    let later = w.draft(w.items[0], w.rv).await;
    assert!(joined(
        &w.send_all(w.rv, REVIEWER_ANY, w.v1, &[], t(4)).await
    ));
    assert_eq!(
        w.comment(late).await,
        ("open".into(), Some(2), Some(r1.as_uuid()))
    );
    assert_eq!(w.comment(later).await.1, Some(3));
    assert_eq!(w.n("select count(*) from app.rounds").await, 1);
    assert_eq!(w.n("select count(*) from app.approval_requests").await, 0);
    assert_eq!(w.n("select count(*) from app.client_delay_flags").await, 0);
    // The row as it was sent, the additions next to it; readers get the sum.
    assert_eq!(w.n("select comment_count::bigint from app.rounds").await, 1);
    for who in [w.lead, w.rv] {
        let rows = with_user(&w.db.app, who, async |c| db::rounds::list(c, w.p1).await)
            .await
            .unwrap();
        assert_eq!((rows[0].comment_count, rows[0].approved_count), (3, 1));
        assert_eq!(rows[0].sent_by, w.cl);
    }
    // History and audit say comments were added to round 1, by whom.
    let history: Vec<(Uuid, serde_json::Value)> = sqlx::query_as(
        "select actor_id, facts from app.project_history where kind = 'feedback_sent' order by seq",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(history[0].1.get("added"), None);
    assert_eq!(history[1].0, w.cl.as_uuid());
    assert_eq!(history[2].0, w.rv.as_uuid());
    assert_eq!(history[2].1["added"], true);
    assert_eq!(history[2].1["round"], 1);
    assert_eq!(
        w.n("select count(*) from app.audit_events where action = 'round.added'")
            .await,
        2
    );
    assert_eq!(
        w.n("select count(*) from app.notify_outbox where action = 'round.added'")
            .await,
        2
    );
}

/// Everything that ends a round's being open, each on its own, undone or not.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn started_rounds_take_no_more_comments(pool: PgPool) {
    use domain::review::StudioAction as A;
    let act = async |w: &W, c: CommentId, a: A| {
        with_user(&w.db.app, w.lead, async |conn| {
            db::comment_status::studio_action(conn, w.p1, c, w.lead, a, None, true, t(2)).await
        })
        .await
        .unwrap()
    };
    for case in [
        "assigned",
        "unassigned",
        "started",
        "reopened",
        "done",
        "undone",
        "version",
        "deleted",
    ] {
        let w = w(pool.clone()).await;
        let c = w.draft(w.items[0], w.rv).await;
        sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await);
        assert_eq!(w.joins(w.v1).await, Some(1), "{case}");
        match case {
            "assigned" | "unassigned" => {
                w.assign(c, Some(w.artist)).await;
                if case == "unassigned" {
                    w.assign(c, None).await;
                }
            }
            "started" | "reopened" => {
                assert!(matches!(act(&w, c, A::Start).await, Outcome::Done(_)));
                if case == "reopened" {
                    assert!(matches!(act(&w, c, A::Reopen).await, Outcome::Done(_)));
                }
            }
            "done" | "undone" => {
                assert_eq!(w.done(w.lead, c, true, true).await, Outcome::Done(()));
                if case == "undone" {
                    assert_eq!(w.done(w.lead, c, false, true).await, Outcome::Done(()));
                }
            }
            _ => {
                let (v2, _) = w.version(2, w.files, None).await;
                if case == "deleted" {
                    let gone = with_user(&w.db.app, w.lead, async |conn| {
                        db::versions::delete(conn, w.p1, v2, w.lead, t(2)).await
                    })
                    .await
                    .unwrap();
                    assert_eq!(gone, Outcome::Done(()));
                }
            }
        }
        assert_eq!(w.joins(w.v1).await, None, "{case}");
        w.draft(w.items[1], w.rv).await;
        let o = w.send_all(w.cl, LEAD, w.v1, &[], t(3)).await;
        assert!(!joined(&o), "{case}");
        assert_eq!(sent(&o).1, 2, "{case}: a new round");
        // Round 2 is open again, unless a newer version exists.
        let open = !matches!(case, "version" | "deleted");
        assert_eq!(w.joins(w.v1).await, open.then_some(2), "{case}");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn extra_not_counted_and_reopened_rounds(pool: PgPool) {
    let w = w(pool).await;
    // An extra round waiting for the studio takes nothing (CLIENT-8 stands).
    w.set_limit(0, "any_member").await;
    w.draft(w.items[0], w.rv).await;
    let (r1, _, extra, _) = sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await);
    assert!(extra);
    assert_eq!(w.joins(w.v1).await, None);
    w.draft(w.items[0], w.rv).await;
    assert_eq!(
        w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await,
        SendOutcome::Refused("extra_round_waiting")
    );
    // Accepted and untouched: it takes them, from someone who may ask for an extra round only.
    let q: Uuid = sqlx::query_scalar("select id from app.approval_requests")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    with_user(&w.db.app, w.lead, async |c| {
        decide_extra(
            c,
            w.p1,
            ApprovalRequestId(q),
            Decision::Approve,
            None,
            w.lead,
            t(2),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(w.joins(w.v1).await, Some(1));
    // UX review 12.2: without `approve` only one's own comments go, and these are a
    // colleague's, so a send-only role is refused before the extra round is asked about.
    assert_eq!(
        w.send_all(w.cl, SEND_ONLY, w.v1, &[], t(2)).await,
        SendOutcome::Refused("not_your_comments")
    );
    assert!(joined(&w.send_all(w.cl, LEAD, w.v1, &[], t(2)).await));
    assert_eq!(w.n("select count(*) from app.approval_requests").await, 1);
    // Not counted: not joined.
    with_user(&w.db.app, w.lead, async |c| {
        mark_not_counted(c, w.p1, r1, "Our mistake", w.lead, t(2)).await
    })
    .await
    .unwrap();
    assert_eq!(w.joins(w.v1).await, None);

    // After a reopen the old round is over.
    w.set_limit(3, "any_member").await;
    w.draft(w.items[0], w.rv).await;
    assert_eq!(sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(2)).await).1, 2);
    assert_eq!(w.joins(w.v1).await, Some(2));
    assert!(matches!(
        w.approve(w.cl, w.v1, t(3)).await,
        ApproveOutcome::Approved { .. }
    ));
    assert_eq!(w.reopen(t(4)).await, Outcome::Done(()));
    assert_eq!(w.joins(w.v1).await, None);
    w.draft(w.items[0], w.rv).await;
    assert_eq!(sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(5)).await).1, 3);
}

/// What the dialog said is what happens: a send that expected to join writes nothing once the
/// studio started.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn expected_join_is_checked(pool: PgPool) {
    let w = w(pool).await;
    w.draft(w.items[0], w.rv).await;
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await);
    w.draft(w.items[1], w.rv).await;
    let (drafts, _) = w.batch(w.cl, w.v1).await;
    let input = SendInput {
        version: w.v1,
        expected_drafts: drafts,
        expected_join: Some(1),
        ..SendInput::default()
    };
    w.start_work().await;
    let before = w.audit_count().await;
    assert_eq!(
        w.send_raw(w.cl, LEAD, input.clone(), t(2)).await,
        SendOutcome::RoundChanged { joins: None }
    );
    assert_eq!(w.audit_count().await, before);
    assert_eq!(w.n("select count(*) from app.rounds").await, 1);
    let o = w
        .send_raw(
            w.cl,
            LEAD,
            SendInput {
                expected_join: None,
                ..input
            },
            t(2),
        )
        .await;
    assert_eq!(sent(&o).1, 2);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn late_send_first_then_assign_race(pool: PgPool) {
    race_join_start(pool, true, Started::Assigned).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn assign_first_then_late_send_race(pool: PgPool) {
    race_join_start(pool, false, Started::Assigned).await;
}

/// Review Focus 1 of "the team runs itself": the artist who got the round by itself presses
/// "In progress" as the late comment arrives.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn late_send_first_then_in_progress_race(pool: PgPool) {
    race_join_start(pool, true, Started::InProgress).await;
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn in_progress_first_then_late_send_race(pool: PgPool) {
    race_join_start(pool, false, Started::InProgress).await;
}

#[derive(Clone, Copy, PartialEq)]
enum Started {
    Assigned,
    InProgress,
}

/// Both requests queue on the project lock in a chosen order; the second decides on what the
/// first committed.
async fn race_join_start(pool: PgPool, send_first: bool, how: Started) {
    let w = w(pool).await;
    if how == Started::InProgress {
        w.uploaded_by(w.files, w.artist).await;
    }
    let c1 = w.draft(w.items[0], w.rv).await;
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await);
    w.draft(w.items[1], w.rv).await;
    let (drafts, _) = w.batch(w.cl, w.v1).await;
    let input = SendInput {
        version: w.v1,
        expected_drafts: drafts,
        ..SendInput::default()
    };
    let waiting = || async {
        w.n("select count(*) from pg_stat_activity \
             where datname = current_database() and wait_event_type = 'Lock'")
            .await
    };
    let until = async |n: i64| {
        for _ in 0..1000 {
            if waiting().await >= n {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!("{n} requests never queued on the project lock");
    };
    let mut gate = w.db.admin.begin().await.unwrap();
    sqlx::query("select 1 from app.projects where id = $1 for update")
        .bind(w.p1.as_uuid())
        .execute(&mut *gate)
        .await
        .unwrap();
    let send = w.send_raw(w.cl, LEAD, input, t(2));
    let assign = async {
        match how {
            Started::Assigned => w.assign(c1, Some(w.artist)).await,
            Started::InProgress => w.start(w.artist, c1).await,
        }
    };
    let (o, a) = if send_first {
        let (o, a) = tokio::join!(send, async {
            until(1).await;
            let (a, ()) = tokio::join!(assign, async {
                until(2).await;
                gate.commit().await.unwrap();
            });
            a
        });
        (o, a)
    } else {
        let (a, o) = tokio::join!(assign, async {
            until(1).await;
            let (o, ()) = tokio::join!(send, async {
                until(2).await;
                gate.commit().await.unwrap();
            });
            o
        });
        (o, a)
    };
    assert_eq!(a, Outcome::Done(()));
    assert_eq!(joined(&o), send_first);
    assert_eq!(sent(&o).1, if send_first { 1 } else { 2 });
    assert_eq!(w.joins(w.v1).await, (!send_first).then_some(2));
    if how == Started::InProgress {
        // One holder and one round for each comment, whoever came first.
        assert_eq!(
            w.n(
                "select count(*) from app.comments c join app.comment_assignments a \
                 on a.comment_id = c.id where a.auto and c.round_id is not null"
            )
            .await,
            2
        );
    }
}

/// The database refuses an addition the send would not have made, whatever the caller does.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn additions_are_backstopped(pool: PgPool) {
    let w = w(pool).await;
    w.draft(w.items[0], w.rv).await;
    let (r1, ..) = sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await);
    let add = async |who: UserId, by: UserId, window: bool| {
        with_user(&w.db.app, who, async |c| {
            let sql = "insert into app.round_additions (id, studio_id, project_id, round_id, \
                 added_by, added_at, comment_count) \
                 select uuidv7(), studio_id, id, $1, $2, now(), 1 from app.projects";
            let run = async |c: &mut sqlx::PgConnection| {
                sqlx::query(sql)
                    .bind(r1.as_uuid())
                    .bind(by.as_uuid())
                    .execute(c)
                    .await
                    .map(|_| ())
            };
            if window {
                db::review_core::allowing_review_write_for_tests(c, run).await
            } else {
                run(c).await
            }
        })
        .await
    };
    assert!(add(w.cl, w.cl, false).await.is_err(), "outside the window");
    assert!(add(w.cl, w.rv, true).await.is_err(), "as someone else");
    assert!(add(w.lead, w.lead, true).await.is_err(), "the studio");
    assert!(add(w.cl, w.cl, true).await.is_ok());
    w.start_work().await;
    let e = add(w.cl, w.cl, true).await.unwrap_err().to_string();
    assert!(e.contains("round_touched"), "{e}");
    // Written once: nobody changes or removes one.
    for sql in [
        "update app.round_additions set comment_count = 9",
        "delete from app.round_additions",
    ] {
        let r = with_user(&w.db.app, w.cl, async |c| sqlx::query(sql).execute(c).await).await;
        assert!(r.is_err(), "{sql}");
    }
}

/// Owner answer 6: the mark is the studio's alone. The client's rows, their `updated_at` and their
/// live hints do not move until the share.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn done_is_invisible_to_the_client(pool: PgPool) {
    let w = w(pool).await;
    let c = w.draft(w.items[0], w.rv).await;
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await);
    let client_view = || async {
        with_user(&w.db.app, w.rv, async |conn| {
            db::comments::list_client(conn, w.p1, w.v1, w.rv, None).await
        })
        .await
        .unwrap()
    };
    // Only the assignee or a Lead.
    assert_eq!(w.done(w.artist, c, true, false).await, Outcome::NotFound);
    w.assign(c, Some(w.artist)).await;
    let before = client_view().await;
    let hints = "select count(*) from app.live_events where audience in ('both', 'client')";
    let hints_before = w.n(hints).await;
    assert_eq!(w.done(w.artist, c, true, false).await, Outcome::Done(()));
    assert_eq!(
        w.done(w.artist, c, true, false).await,
        Outcome::Done(()),
        "idempotent"
    );
    assert_eq!(client_view().await, before);
    assert_eq!(w.n(hints).await, hints_before, "no hint reaches the client");
    assert_eq!(
        w.n("select count(*) from app.audit_events where action = 'comment.done'")
            .await,
        1
    );
    // Row-level security: a client reads no mark and writes none.
    let seen: i64 = with_user(&w.db.app, w.cl, async |conn| {
        sqlx::query_scalar("select count(*) from app.comment_done")
            .fetch_one(conn)
            .await
    })
    .await
    .unwrap();
    assert_eq!(seen, 0);
    let gone = with_user(&w.db.app, w.cl, async |conn| {
        sqlx::query("delete from app.comment_done")
            .execute(conn)
            .await
    })
    .await
    .unwrap();
    assert_eq!(gone.rows_affected(), 0);

    // The artist sees it as done; the next version's picker offers it pre-ticked.
    let fixes = with_user(&w.db.app, w.artist, async |conn| {
        db::assignments::fixes_for(conn, w.artist).await
    })
    .await
    .unwrap();
    assert!(fixes[0].done);
    let files = [w.image("a2.png").await, w.files[1]];
    let (v2, _) = w.version(2, files, None).await;
    let (cands, compared) = with_user(&w.db.app, w.lead, async |conn| {
        Ok::<_, sqlx::Error>((
            db::addresses::candidates(conn, v2, w.lead).await?,
            db::share_check::compare(conn, v2).await?.unwrap(),
        ))
    })
    .await
    .unwrap();
    assert!(cands[0].done && !cands[0].ticked);
    assert_eq!(compared.client_number, 1);
    assert_eq!(compared.unchanged.len(), 1);
    assert_eq!(compared.unchanged[0].slot_name, "Hero 9:16");
    // Shared with the tick: the client sees the change, the mark is gone.
    with_user(&w.db.app, w.lead, async |conn| {
        db::addresses::mark(conn, w.p1, v2, c, w.lead, t(3)).await?;
        db::versions::share(conn, w.p1, v2, w.lead, t(3)).await
    })
    .await
    .unwrap();
    assert_eq!(w.comment(c).await.0, "addressed");
    assert_eq!(w.n("select count(*) from app.comment_done").await, 0);
    assert_eq!(
        w.done(w.lead, c, true, true).await,
        Outcome::Refused("bad_transition")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn done_ends_with_a_new_assignee_or_status(pool: PgPool) {
    use domain::review::StudioAction;
    let w = w(pool).await;
    let c = w.draft(w.items[0], w.rv).await;
    let unsent = w.draft(w.items[0], w.rv).await;
    assert_eq!(w.done(w.lead, unsent, true, true).await, Outcome::NotFound);
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await);
    let marks = "select count(*) from app.comment_done";
    w.assign(c, Some(w.artist)).await;
    w.done(w.artist, c, true, false).await;
    // Taken back from the artist: still made. Given to someone else: to do again.
    w.assign(c, None).await;
    assert_eq!(w.n(marks).await, 1);
    w.assign(c, Some(w.lead)).await;
    assert_eq!(w.n(marks).await, 0);
    w.done(w.lead, c, true, true).await;
    with_user(&w.db.app, w.lead, async |conn| {
        db::comment_status::studio_action(
            conn,
            w.p1,
            c,
            w.lead,
            StudioAction::NotChanging,
            Some("Brand rule"),
            true,
            t(2),
        )
        .await
    })
    .await
    .unwrap();
    assert_eq!(w.n(marks).await, 0);
    let studio = CommentId(
        w.s.comment(NewComment::studio(w.items[0].as_uuid(), w.lead))
            .await
            .unwrap(),
    );
    assert_eq!(
        w.done(w.lead, studio, true, true).await,
        Outcome::Refused("bad_transition")
    );
}

/// "I'm done": once per person and version in 12 hours, however many requests race, and no trace
/// of it where the studio reads.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn ready_is_once_in_12_hours_and_never_the_studios(pool: PgPool) {
    let w = w(pool).await;
    let audits = w.audit_count().await;
    let tell = async |who: UserId, at: DateTime<Utc>| {
        with_user(&w.db.app, who, async |c| {
            db::ready::tell(c, w.p1, w.v1, at).await
        })
        .await
    };
    let outbox = "select count(*) from app.notify_outbox where action = 'client_ready'";
    let (a, b, c) = tokio::join!(tell(w.rv, t(1)), tell(w.rv, t(1)), tell(w.rv, t(1)));
    let told = [a.unwrap(), b.unwrap(), c.unwrap()]
        .iter()
        .filter(|o| **o == Outcome::Done(true))
        .count();
    assert_eq!(told, 1);
    assert_eq!(w.n(outbox).await, 1);
    let later = |m: i64| t(1) + chrono::Duration::minutes(m);
    assert_eq!(tell(w.rv, later(719)).await.unwrap(), Outcome::Done(false));
    assert_eq!(tell(w.rv, later(720)).await.unwrap(), Outcome::Done(true));
    assert_eq!(w.n(outbox).await, 2);
    // The only client lead has nobody to tell.
    assert_eq!(
        tell(w.cl, t(1)).await.unwrap(),
        Outcome::Refused("no_client_lead")
    );
    // Nothing for the studio: no audit, no history, no hint, no row, and no way to call it.
    assert_eq!(w.audit_count().await, audits);
    assert_eq!(w.n("select count(*) from app.project_history").await, 0);
    assert_eq!(
        w.n(
            "select count(*) from app.live_events where audience in ('both', 'studio') \
             and topic not in ('project', 'planning', 'versions', 'work', 'access')"
        )
        .await,
        0
    );
    let seen: i64 = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query_scalar(
            "select (select count(*) from app.ready_notices) \
                  + (select count(*) from app.client_leads($1))",
        )
        .bind(w.p1.as_uuid())
        .fetch_one(c)
        .await
    })
    .await
    .unwrap();
    assert_eq!(seen, 0);
    assert!(
        with_user(&w.db.app, w.lead, async |c| {
            sqlx::query("select app.notify_client_ready($1, now())")
                .bind(w.v1.as_uuid())
                .execute(c)
                .await
        })
        .await
        .is_err()
    );
    // The sent message stays out of the studio's delivery log.
    for event in ["client_ready", "review_ready"] {
        sqlx::query(
            "insert into app.notify_sends (studio_id, event, user_id, channel, idempotency_key, \
             status, send_after) \
             select u.studio_id, $2, u.id, 'email', $2, 'queued', now() from app.users u where u.id = $1",
        )
        .bind(w.cl.as_uuid())
        .bind(event)
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    let log: Vec<String> = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query_scalar("select event from app.notify_sends")
            .fetch_all(c)
            .await
    })
    .await
    .unwrap();
    assert_eq!(log, vec!["review_ready"]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn pasted_lines_are_logged_in_order(pool: PgPool) {
    let w = w(pool).await;
    let line = |body: &str, item: Option<VersionItemId>| db::comments::LoggedLine {
        body: body.into(),
        item,
    };
    let out = with_user(&w.db.app, w.lead, async |c| {
        db::comments::create_logged_many(
            c,
            w.p1,
            w.v1,
            w.lead,
            &[
                line("Darker cap", None),
                line("Crop the top", Some(w.items[1])),
                line("Warmer light", None),
            ],
            t(1),
        )
        .await
    })
    .await
    .unwrap();
    let Outcome::Done(ids) = out else {
        panic!("{out:?}")
    };
    // Recorded, they are numbered in the order pasted.
    sent(&w.record(w.v1, vec![], &[], d(12, 1), t(1)).await);
    let rows: Vec<(Uuid, String, bool, Uuid)> = sqlx::query_as(
        "select id, body, whole_version, version_item_id from app.comments order by number",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    let want = [
        (0, "Darker cap", true, 0),
        (1, "Crop the top", false, 1),
        (2, "Warmer light", true, 0),
    ];
    for (row, (i, body, whole, item)) in rows.iter().zip(want) {
        assert_eq!(
            (row.0, row.1.as_str(), row.2, row.3),
            (ids[i].as_uuid(), body, whole, w.items[item].as_uuid())
        );
    }
    let client = with_user(&w.db.app, w.cl, async |c| {
        db::comments::list_client(c, w.p1, w.v1, w.cl, None).await
    })
    .await
    .unwrap();
    assert_eq!(
        client
            .rows
            .iter()
            .map(|r| r.whole_version)
            .collect::<Vec<_>>(),
        vec![true, false, true]
    );
}

// ---------------------------------------------------------------------------------------------
// Automatic assignment (the team runs itself, Task 3)
// ---------------------------------------------------------------------------------------------

impl W {
    async fn uploaded_by(&self, files: [Uuid; 2], who: UserId) {
        sqlx::query("update app.files set uploaded_by = $2 where id = any($1)")
            .bind(files.to_vec())
            .bind(who.as_uuid())
            .execute(&self.db.admin)
            .await
            .unwrap();
    }

    async fn on_milestone(&self, who: UserId) {
        sqlx::query(
            "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
             select id, $2, studio_id, project_id from app.milestones where id = $1",
        )
        .bind(self.ms.as_uuid())
        .bind(who.as_uuid())
        .execute(&self.db.admin)
        .await
        .unwrap();
    }

    /// `(holder, by itself)` of a comment.
    async fn holder(&self, c: CommentId) -> Option<(Uuid, bool)> {
        sqlx::query_as(
            "select assignee_id, auto from app.comment_assignments where comment_id = $1",
        )
        .bind(c.as_uuid())
        .fetch_optional(&self.db.admin)
        .await
        .unwrap()
    }

    async fn start(&self, who: UserId, c: CommentId) -> Outcome<()> {
        with_user(&self.db.app, who, async |conn| {
            db::comment_status::studio_action(
                conn,
                self.p1,
                c,
                who,
                domain::review::StudioAction::Start,
                None,
                false,
                t(2),
            )
            .await
        })
        .await
        .map(|o| match o {
            Outcome::Done(_) => Outcome::Done(()),
            Outcome::Refused(code) => Outcome::Refused(code),
            Outcome::NotFound => Outcome::NotFound,
        })
        .unwrap()
    }

    /// A comment on the first item, sent: the late ones too.
    async fn one_more(&self, day: u32) -> (CommentId, SendOutcome) {
        let c = self.draft(self.items[0], self.rv).await;
        let o = self.send_all(self.cl, LEAD, self.v1, &[], t(day)).await;
        sent(&o);
        (c, o)
    }
}

/// D5: the uploader, else the milestone's only assignee, else nobody.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn feedback_goes_to_the_uploader_else_the_only_assignee(pool: PgPool) {
    let w = w(pool).await;
    let mia =
        w.s.staff("Mia", "mia@xperie.nz", w.roles.artist)
            .await
            .unwrap();
    w.s.assign(w.p1, mia).await.unwrap();
    let fay =
        w.s.freelancer("Fay", "fay@mail.com", w.roles.freelancer, d(12, 1))
            .await
            .unwrap();
    w.s.assign(w.p1, fay).await.unwrap();
    let away =
        w.s.staff("Omar", "omar@xperie.nz", w.roles.artist)
            .await
            .unwrap();
    let gone =
        w.s.staff("Gone", "gone@xperie.nz", w.roles.artist)
            .await
            .unwrap();
    w.s.assign(w.p1, gone).await.unwrap();
    sqlx::query(
        "update app.users set status = 'deactivated', deactivated_at = now() where id = $1",
    )
    .bind(gone.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    // Nobody to give it to: a Lead uploaded, nobody is on the milestone.
    let (c, _) = w.one_more(1).await;
    assert_eq!(w.holder(c).await, None);

    w.on_milestone(mia).await;
    for (uploader, want, what) in [
        (w.artist, w.artist, "the uploader"),
        (w.lead, mia, "a Lead never gets the fixes"),
        (gone, mia, "deactivated"),
        (fay, mia, "access ended on 1 Dec"),
        (away, mia, "no longer on the project"),
    ] {
        w.uploaded_by(w.files, uploader).await;
        let (c, _) = w.one_more(2).await;
        assert_eq!(w.holder(c).await, Some((want.as_uuid(), true)), "{what}");
    }
    // On their last day a freelancer still can.
    w.uploaded_by(w.files, fay).await;
    sqlx::query(
        "update app.studio_memberships set access_ends_on = '2026-12-02' where user_id = $1",
    )
    .bind(fay.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let (c, _) = w.one_more(2).await;
    assert_eq!(w.holder(c).await, Some((fay.as_uuid(), true)));

    // Two people on the milestone and a Lead's file: it stays for the Lead.
    w.uploaded_by(w.files, w.lead).await;
    w.on_milestone(w.artist).await;
    let (c, _) = w.one_more(2).await;
    assert_eq!(w.holder(c).await, None);
    // Each item's own uploader.
    sqlx::query("update app.files set uploaded_by = $2 where id = $1")
        .bind(w.files[1])
        .bind(w.artist.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let a = w.draft(w.items[0], w.rv).await;
    let b = w.draft(w.items[1], w.rv).await;
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(2)).await);
    assert_eq!(w.holder(a).await, None);
    assert_eq!(w.holder(b).await, Some((w.artist.as_uuid(), true)));

    // The audit says nobody did it, per comment.
    let rows: Vec<(Option<Uuid>, serde_json::Value)> = sqlx::query_as(
        "select actor_user_id, data from app.audit_events \
         where action = 'comment.auto_assigned' and target_id = $1",
    )
    .bind(b.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, None);
    assert_eq!(rows[0].1["before"]["assignee"], serde_json::Value::Null);
    assert_eq!(
        rows[0].1["after"]["assignee"],
        w.artist.as_uuid().to_string()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_feedback_assigns_itself(pool: PgPool) {
    let w = w(pool).await;
    w.uploaded_by(w.files, w.artist).await;
    let c = w.logged(w.items[0]).await;
    sent(&w.record(w.v1, vec![], &[], d(12, 1), t(1)).await);
    assert_eq!(w.holder(c).await, Some((w.artist.as_uuid(), true)));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn disputed_and_waiting_comments_are_not_assigned(pool: PgPool) {
    let w = w(pool).await;
    w.uploaded_by(w.files, w.artist).await;
    let disputed = w.draft(w.items[0], w.rv).await;
    let plain = w.draft(w.items[0], w.rv).await;
    sqlx::query(
        "insert into app.comment_disputes (comment_id, user_id, studio_id, project_id, created_at) \
         select id, $2, studio_id, project_id, now() from app.comments where id = $1",
    )
    .bind(disputed.as_uuid())
    .bind(w.cl.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await);
    assert_eq!(w.holder(disputed).await, None);
    assert!(w.holder(plain).await.is_some());

    // Over the limit: nothing before the Lead said yes, then the same rule.
    w.start_work().await;
    w.set_limit(1, "any_member").await;
    let extra = w.draft(w.items[0], w.cl).await;
    let (round, _, is_extra, _) = sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(2)).await);
    assert!(is_extra);
    assert_eq!(w.holder(extra).await, None);
    let decide = async |round: RoundId, what: Decision, note: Option<&str>| {
        let request: Uuid =
            sqlx::query_scalar("select id from app.approval_requests where round_id = $1")
                .bind(round.as_uuid())
                .fetch_one(&w.db.admin)
                .await
                .unwrap();
        with_user(&w.db.app, w.lead, async |c| {
            decide_extra(
                c,
                w.p1,
                ApprovalRequestId(request),
                what,
                note,
                w.lead,
                t(2),
            )
            .await
        })
        .await
        .unwrap()
    };
    assert_eq!(
        decide(round, Decision::Approve, None).await,
        DecideOutcome::Approved
    );
    assert_eq!(w.holder(extra).await, Some((w.artist.as_uuid(), true)));
    assert_eq!(
        w.joins(w.v1).await,
        Some(2),
        "still open for a late comment"
    );

    // Declined: nobody has it.
    w.start(w.artist, extra).await;
    let no = w.draft(w.items[0], w.cl).await;
    let (round, ..) = sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(3)).await);
    assert_eq!(
        decide(round, Decision::Decline, Some("Not in the plan")).await,
        DecideOutcome::Declined
    );
    assert_eq!(w.holder(no).await, None);
}

/// D6: what the portal gave by itself does not close the round; a person's doing does.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_automatic_assignment_keeps_the_round_open(pool: PgPool) {
    let w = w(pool).await;
    w.uploaded_by(w.files, w.artist).await;
    let round_of = |o: &SendOutcome| (sent(o).1, joined(o));
    let (c, o) = w.one_more(1).await;
    assert_eq!(round_of(&o), (1, false));
    assert!(w.holder(c).await.is_some());
    let (c, o) = w.one_more(1).await;
    assert_eq!(round_of(&o), (1, true));
    assert_eq!(w.holder(c).await, Some((w.artist.as_uuid(), true)));

    // In progress.
    assert_eq!(w.start(w.artist, c).await, Outcome::Done(()));
    let (c, o) = w.one_more(2).await;
    assert_eq!(round_of(&o), (2, false));
    // Done.
    assert_eq!(w.done(w.artist, c, true, false).await, Outcome::Done(()));
    let (c, o) = w.one_more(2).await;
    assert_eq!(round_of(&o), (3, false));
    // A Lead gave it to someone. A late comment makes a round of its own and the Lead's choice
    // stands, also when the round is gone over again.
    w.set_limit(20, "any_member").await;
    assert_eq!(w.assign(c, Some(w.lead)).await, Outcome::Done(()));
    assert_eq!(w.holder(c).await, Some((w.lead.as_uuid(), false)));
    let (_, o) = w.one_more(2).await;
    assert_eq!(round_of(&o), (4, false));
    let again: i32 = with_user(&w.db.app, w.lead, async |conn| {
        sqlx::query_scalar(
            "select app.auto_assign_round(round_id, $2) from app.comments where id = $1",
        )
        .bind(c.as_uuid())
        .bind(t(3))
        .fetch_one(conn)
        .await
    })
    .await
    .unwrap();
    assert_eq!(again, 0);
    assert_eq!(w.holder(c).await, Some((w.lead.as_uuid(), false)));
    // A newer version.
    w.version(2, w.files, None).await;
    let (_, o) = w.one_more(3).await;
    assert_eq!(round_of(&o), (5, false));
}

/// The definer function takes a round, answers a number, and does nothing for a caller who is not
/// in the middle of a send or may not decide for the studio.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn auto_assign_is_no_way_around_the_rules(pool: PgPool) {
    let w = w(pool).await;
    let (c, _) = w.one_more(1).await;
    w.uploaded_by(w.files, w.artist).await;
    let round: Uuid = sqlx::query_scalar("select round_id from app.comments where id = $1")
        .bind(c.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    // A client of another company, on a project of their own.
    let other = w.s.client_company("Other").await.unwrap();
    let eve = w.s.client(other, "Eve", "eve@other.com").await.unwrap();
    let p2 = w.s.project(other, "OTH-1", "Beta").await.unwrap();
    w.s.member(p2, eve, Some(w.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let out =
        w.s.staff("Omar", "omar@xperie.nz", w.roles.artist)
            .await
            .unwrap();
    // An artist on the project whose role may neither record nor decide (the built-in Artist may
    // both since 9 Dec 2026, migration 0085).
    let plain =
        w.s.staff("Pia", "pia@xperie.nz", w.s.limited_artist().await.unwrap())
            .await
            .unwrap();
    let project: Uuid = sqlx::query_scalar("select project_id from app.rounds where id = $1")
        .bind(round)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    w.s.assign(domain::ids::ProjectId(project), plain)
        .await
        .unwrap();
    let call = async |who: UserId, round: Uuid, window: bool| {
        with_user(&w.db.app, who, async |conn| {
            let run = async |conn: &mut sqlx::PgConnection| {
                sqlx::query_scalar::<_, i32>("select app.auto_assign_round($1, $2)")
                    .bind(round)
                    .bind(t(1))
                    .fetch_one(conn)
                    .await
            };
            if window {
                db::review_core::allowing_review_write_for_tests(conn, run).await
            } else {
                run(conn).await
            }
        })
        .await
        .map_err(|e| e.to_string())
    };
    let unknown = call(eve, Uuid::now_v7(), true).await.unwrap_err();
    assert!(unknown.contains("not_allowed"), "{unknown}");
    for (who, window, what) in [
        (eve, true, "another company's round"),
        (eve, false, "another company's round, no window"),
        (w.cl, false, "their own round outside a send"),
        (out, true, "a studio person not on the project"),
        (
            plain,
            false,
            "an artist whose role may neither record nor decide",
        ),
    ] {
        assert_eq!(
            call(who, round, window).await.unwrap_err(),
            unknown,
            "the same refusal as an unknown round: {what}"
        );
    }
    assert_eq!(w.holder(c).await, None);
    // In a send a client learns a number; the rows stay out of reach.
    assert_eq!(call(w.cl, round, true).await.unwrap(), 1);
    for sql in [
        "select count(*) from app.comment_assignments",
        "select count(*) from app.audit_events",
        "select count(*) from app.users where side = 'studio'",
    ] {
        let seen: i64 = with_user(&w.db.app, w.cl, async |conn| {
            sqlx::query_scalar(sql).fetch_one(conn).await
        })
        .await
        .unwrap();
        assert_eq!(seen, 0, "{sql}");
    }
    // Who may call it: the app's own login alone.
    let may: Vec<String> = sqlx::query_scalar(
        "select rolname::text from pg_roles \
         where rolname like 'xp\\_%' and rolname <> 'xp_migrator' \
           and has_function_privilege(oid, 'app.auto_assign_round(uuid, timestamptz)', 'execute') \
         order by 1",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(may, ["xp_app"]);
    let public: bool = sqlx::query_scalar(
        "select exists (select 1 from pg_proc p, aclexplode(p.proacl) a \
         where p.oid = 'app.auto_assign_round(uuid, timestamptz)'::regprocedure and a.grantee = 0)",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert!(!public);
}

/// 0125 (owner decision, 18 Dec 2026): on each review step, a step's own rounds decide whether a
/// send is extra; the mode is fixed once a round exists.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn rounds_per_step_count_on_their_step_and_fix_the_mode(pool: PgPool) {
    let w = w(pool).await;
    w.set_limit(1, "any_member").await;
    let look =
        w.s.milestone(
            w.p1,
            2,
            "Look review",
            MilestoneKind::Review,
            d(12, 7),
            d(12, 9),
        )
        .await
        .unwrap();
    // No round yet: the mode changes freely.
    let patch = db::projects::ProjectPatch {
        round_mode: Some("milestone"),
        ..Default::default()
    };
    assert!(
        with_user(&w.db.app, w.lead, async |c| {
            db::projects::update(c, w.p1, &patch, t(1)).await
        })
        .await
        .unwrap()
    );
    w.draft(w.items[0], w.rv).await;
    let (_, number, extra, _) = sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(1)).await);
    assert_eq!((number, extra), (1, false));
    let next = |step: Option<MilestoneId>| {
        let w = &w;
        async move {
            with_user(&w.db.app, w.cl, async |c| {
                db::rounds::next_round(c, w.p1, step).await
            })
            .await
            .unwrap()
        }
    };
    // The layout step used its one round; the look step has all of its own.
    assert_eq!(next(Some(w.ms)).await.2, domain::review::SendKind::Extra);
    assert_eq!(next(Some(look)).await.2, domain::review::SendKind::Included);
    assert_eq!(next(Some(look)).await.0, 1);
    let (used, _) = with_user(&w.db.app, w.cl, async |c| counts(c, w.p1, Some(look)).await)
        .await
        .unwrap();
    assert_eq!(used, 0);
    // Counting the whole project (as the shared mode does), the one round is used up.
    assert_eq!(next(None).await.2, domain::review::SendKind::Extra);
    let back = db::projects::ProjectPatch {
        round_mode: Some("project"),
        ..Default::default()
    };
    let err = with_user(&w.db.app, w.lead, async |c| {
        db::projects::update(c, w.p1, &back, t(2)).await
    })
    .await
    .expect_err("the mode is fixed once a round exists");
    assert!(err.to_string().contains("round_mode_locked"), "{err}");
    // The number may still change.
    let more = db::projects::ProjectPatch {
        round_limit: Some(2),
        ..Default::default()
    };
    assert!(
        with_user(&w.db.app, w.lead, async |c| {
            db::projects::update(c, w.p1, &more, t(2)).await
        })
        .await
        .unwrap()
    );
    assert_eq!(next(Some(w.ms)).await.2, domain::review::SendKind::Included);
}

/// 0126: feedback that arrives while the project is on hold is never late.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn feedback_on_hold_is_never_late(pool: PgPool) {
    let w = w(pool).await;
    sqlx::query(
        "update app.versions set review_opened_at = $2, feedback_due_on = $3 where id = $1",
    )
    .bind(w.v1.as_uuid())
    .bind(t(1))
    .bind(d(12, 3))
    .execute(&w.db.admin)
    .await
    .unwrap();
    with_user(&w.db.app, w.lead, async |c| {
        db::delays::pause(c, w.p1, None, w.lead, t(2)).await
    })
    .await
    .unwrap();
    w.draft(w.items[0], w.rv).await;
    sent(&w.send_all(w.cl, LEAD, w.v1, &[], t(9)).await);
    assert_eq!(w.n("select count(*) from app.client_delay_flags").await, 0);
    assert_eq!(
        w.n("select count(*) from app.rounds where feedback_due_on is not null")
            .await,
        0
    );
}
