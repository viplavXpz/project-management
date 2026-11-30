//! Plan 4 F4: `db::review_core`, the review helpers every slice builds on.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use db::review_core::{
    allowing_review_write_for_tests, apply_review_status, approved_pairs, file_facts, is_complete,
    review_facts,
};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, NewFile, NewVersion, StudioFixture, TestDb};
use db::tx::with_user;
use domain::ids::{
    FileId, MilestoneId, ProjectId, RenditionId, SlotId, UserId, VersionId, VersionItemId,
};
use domain::media::{Fps, MediaKind};
use domain::planning::{MilestoneKind, WorkStatus};
use domain::review::{ReviewEvent, ReviewFacts};
use sqlx::PgPool;
use uuid::Uuid;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).unwrap()
}

fn t(day: u32, hour: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, day, hour, 0, 0).unwrap()
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    riya: UserId,
    p1: ProjectId,
    review: MilestoneId,
    internal: MilestoneId,
    slot: Uuid,
}

async fn world(pool: PgPool) -> World {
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
    let kestrel = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(kestrel, "Riya", "riya@kestrel.com").await.unwrap();
    let p1 = s.project(kestrel, "KES-1", "Alpha").await.unwrap();
    s.member(p1, riya, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let internal = s
        .milestone(
            p1,
            0,
            "Modelling",
            MilestoneKind::Internal,
            d(11, 20),
            d(11, 30),
        )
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
    let slot = s.slot(review, 0, "Hero 16:9", lead).await.unwrap();
    World {
        db,
        s,
        lead,
        riya,
        p1,
        review,
        internal,
        slot,
    }
}

impl World {
    async fn file(&self, name: &str) -> Uuid {
        self.s
            .file(NewFile::ready(self.p1, "review", name, self.lead))
            .await
            .unwrap()
    }

    /// A review version of the milestone with one item (the slot, `file`), shared as client
    /// number `shared_as` when given. Returns (version, item).
    async fn version(&self, number: i32, file: Uuid, shared_as: Option<i32>) -> (Uuid, Uuid) {
        let v = self
            .s
            .version(NewVersion {
                shared_as,
                items: &[(self.slot, file)],
                ..NewVersion::internal(self.review, number, self.lead)
            })
            .await
            .unwrap();
        let item = sqlx::query_scalar("select id from app.version_items where version_id = $1")
            .bind(v)
            .fetch_one(&self.db.admin)
            .await
            .unwrap();
        (v, item)
    }

    async fn facts(&self, who: UserId, v: Uuid) -> Option<ReviewFacts> {
        with_user(&self.db.app, who, async |c| {
            review_facts(c, VersionId(v)).await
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
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn facts_pick_the_latest_shared_review_version(pool: PgPool) {
    let w = world(pool).await;
    let (f1, f2, f3) = (
        w.file("v1.mp4").await,
        w.file("v2.mp4").await,
        w.file("v3.mp4").await,
    );
    let (v1, _) = w.version(1, f1, Some(1)).await;
    let (v2, item2) = w.version(2, f2, Some(2)).await;
    let (v3, _) = w.version(3, f3, None).await;
    let base = ReviewFacts {
        version_shared: true,
        is_current: true,
        complete: false,
        sends_on_version: 0,
        extra_pending: false,
        archived: false,
    };
    for who in [w.lead, w.riya] {
        assert_eq!(
            w.facts(who, v1).await,
            Some(ReviewFacts {
                is_current: false,
                ..base
            })
        );
        assert_eq!(w.facts(who, v2).await, Some(base));
    }
    // The studio sees the internal V3; the client does not see it at all.
    assert_eq!(
        w.facts(w.lead, v3).await,
        Some(ReviewFacts {
            version_shared: false,
            is_current: false,
            ..base
        })
    );
    assert_eq!(w.facts(w.riya, v3).await, None);
    // A send, an extra round waiting, an approval and an archived project.
    let round = w.s.round(v2, 1, w.riya, false, None).await.unwrap();
    let extra = w.s.round(v2, 2, w.riya, true, None).await.unwrap();
    w.s.extra_request(extra, w.riya).await.unwrap();
    w.s.approval(item2, w.riya, Some(round), None)
        .await
        .unwrap();
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    for who in [w.lead, w.riya] {
        assert_eq!(
            w.facts(who, v2).await,
            Some(ReviewFacts {
                complete: true,
                sends_on_version: 2,
                extra_pending: true,
                archived: true,
                ..base
            })
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn file_facts_copy_fps_and_list_glb_web(pool: PgPool) {
    let w = world(pool).await;
    let video = w.file("hero.mp4").await;
    sqlx::query(
        "update app.files set fps_num = 24000, fps_den = 1001, frame_count = 240 where id = $1",
    )
    .bind(video)
    .execute(&w.db.admin)
    .await
    .unwrap();
    let model =
        w.s.file(NewFile {
            media_kind: "model",
            source_format: "glb",
            content_type: "model/gltf-binary",
            ..NewFile::ready(w.p1, "review", "bottle.glb", w.lead)
        })
        .await
        .unwrap();
    let old_web = w.s.rendition(model, "glb_web").await.unwrap();
    sqlx::query("update app.renditions set superseded_at = now() where id = $1")
        .bind(old_web)
        .execute(&w.db.admin)
        .await
        .unwrap();
    let web = w.s.rendition(model, "glb_web").await.unwrap();
    w.s.rendition(model, "glb_mobile").await.unwrap();
    let v =
        w.s.version(NewVersion {
            shared_as: Some(1),
            items: &[(w.slot, video)],
            ..NewVersion::internal(w.review, 1, w.lead)
        })
        .await
        .unwrap();
    let slot2 = w.s.slot(w.review, 1, "Bottle", w.lead).await.unwrap();
    sqlx::query(
        "insert into app.version_items (studio_id, project_id, version_id, slot_id, file_id, position) \
         select studio_id, project_id, $1, $2, $3, 2 from app.versions where id = $1",
    )
    .bind(
        w.s.version(NewVersion::internal(w.review, 2, w.lead))
            .await
            .unwrap(),
    )
    .bind(slot2)
    .bind(model)
    .execute(&w.db.admin)
    .await
    .unwrap();
    let items: Vec<(Uuid, Uuid)> =
        sqlx::query_as("select id, file_id from app.version_items order by position")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    let item_of = |file: Uuid| items.iter().find(|(_, f)| *f == file).unwrap().0;
    let _ = v;

    let (file, slot, facts) = with_user(&w.db.app, w.lead, async |c| {
        file_facts(c, VersionItemId(item_of(video))).await
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!((file, slot), (FileId(video), SlotId(w.slot)));
    assert_eq!(facts.kind, MediaKind::Video);
    assert_eq!(facts.frame_count, Some(240));
    assert_eq!(facts.fps, Some(Fps::new(24000, 1001).unwrap()));
    assert!(facts.glb_web.is_empty());

    let (_, _, facts) = with_user(&w.db.app, w.lead, async |c| {
        file_facts(c, VersionItemId(item_of(model))).await
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(facts.kind, MediaKind::Model);
    assert_eq!(facts.fps, None);
    assert_eq!(facts.glb_web, vec![RenditionId(old_web), RenditionId(web)]);

    // The client sees the shared item only.
    let shared = with_user(&w.db.app, w.riya, async |c| {
        file_facts(c, VersionItemId(item_of(video))).await
    })
    .await
    .unwrap();
    assert!(shared.is_some());
    let unshared = with_user(&w.db.app, w.riya, async |c| {
        file_facts(c, VersionItemId(item_of(model))).await
    })
    .await
    .unwrap();
    assert!(unshared.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn apply_review_status_table(pool: PgPool) {
    let w = world(pool).await;
    let f1 = w.file("v1.mp4").await;
    let (v1, item1) = w.version(1, f1, Some(1)).await;
    let apply = |who: UserId, m: MilestoneId, e: ReviewEvent, now: DateTime<Utc>| {
        let w = &w;
        async move {
            with_user(&w.db.app, who, async |c| {
                apply_review_status(c, m, e, who, now).await
            })
            .await
        }
    };
    // Share: not started -> in progress; a second share changes nothing.
    assert_eq!(
        apply(w.lead, w.review, ReviewEvent::Shared, t(1, 9))
            .await
            .unwrap(),
        Some(WorkStatus::InProgress)
    );
    assert_eq!(
        apply(w.lead, w.review, ReviewEvent::Shared, t(1, 10))
            .await
            .unwrap(),
        None
    );
    assert_eq!(w.status(w.review).await, ("in_progress".to_string(), None));
    // Complete before every item is approved: the database refuses.
    let err = apply(w.riya, w.review, ReviewEvent::Completed, t(2, 9))
        .await
        .unwrap_err();
    assert_eq!(
        err.as_database_error().map(|e| e.message().to_string()),
        Some("review_not_complete".to_string())
    );
    // The client's approval completes it: done, completed_at once.
    let round = w.s.round(v1, 1, w.riya, false, None).await.unwrap();
    w.s.approval(item1, w.riya, Some(round), None)
        .await
        .unwrap();
    let mut pairs = std::collections::HashSet::new();
    pairs.insert((SlotId(w.slot), FileId(f1)));
    assert_eq!(
        with_user(&w.db.app, w.riya, async |c| approved_pairs(c, w.review)
            .await)
        .await
        .unwrap(),
        pairs
    );
    assert!(
        with_user(&w.db.app, w.riya, async |c| is_complete(c, w.review).await)
            .await
            .unwrap()
    );
    assert_eq!(
        apply(w.riya, w.review, ReviewEvent::Completed, t(2, 9))
            .await
            .unwrap(),
        Some(WorkStatus::Done)
    );
    assert_eq!(
        apply(w.riya, w.review, ReviewEvent::Completed, t(3, 9))
            .await
            .unwrap(),
        None
    );
    assert_eq!(
        w.status(w.review).await,
        ("done".to_string(), Some(t(2, 9)))
    );
    // A client never reopens; a Lead does.
    let err = apply(w.riya, w.review, ReviewEvent::Reopened, t(4, 9))
        .await
        .unwrap_err();
    assert_eq!(
        err.as_database_error().map(|e| e.message().to_string()),
        Some("review_status_automatic".to_string())
    );
    assert_eq!(
        apply(w.lead, w.review, ReviewEvent::Reopened, t(4, 9))
            .await
            .unwrap(),
        Some(WorkStatus::InProgress)
    );
    assert_eq!(w.status(w.review).await, ("in_progress".to_string(), None));
    // Another kind of milestone is never moved.
    for e in [
        ReviewEvent::Shared,
        ReviewEvent::Completed,
        ReviewEvent::Reopened,
    ] {
        assert_eq!(apply(w.lead, w.internal, e, t(5, 9)).await.unwrap(), None);
    }
    assert_eq!(
        w.status(w.internal).await,
        ("not_started".to_string(), None)
    );
    // Audit: one entry per change, with before and after.
    let audit: Vec<(String, serde_json::Value)> = sqlx::query_as(
        "select action, data from app.audit_events where target_id = $1 order by at, id",
    )
    .bind(w.review.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    let moves: Vec<(String, String, String)> = audit
        .iter()
        .map(|(action, data)| {
            assert_eq!(action, "milestone.status");
            (
                data["event"].as_str().unwrap().to_string(),
                data["before"]["status"].as_str().unwrap().to_string(),
                data["after"]["status"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        moves,
        vec![
            ("shared".into(), "not_started".into(), "in_progress".into()),
            ("completed".into(), "in_progress".into(), "done".into()),
            ("reopened".into(), "done".into(), "in_progress".into()),
        ]
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn review_window_is_reentrant(pool: PgPool) {
    let w = world(pool).await;
    let setting = "select coalesce(current_setting('app.allow_review_write', true), '')";
    let seen: Vec<String> = with_user(&w.db.app, w.riya, async |c| {
        let mut seen = vec![sqlx::query_scalar(setting).fetch_one(&mut *c).await?];
        allowing_review_write_for_tests(c, async |c| {
            seen.push(sqlx::query_scalar(setting).fetch_one(&mut *c).await?);
            allowing_review_write_for_tests(c, async |c| {
                seen.push(sqlx::query_scalar(setting).fetch_one(&mut *c).await?);
                Ok(())
            })
            .await?;
            // The inner window closing keeps the outer one open.
            seen.push(sqlx::query_scalar(setting).fetch_one(&mut *c).await?);
            Ok(())
        })
        .await?;
        seen.push(sqlx::query_scalar(setting).fetch_one(&mut *c).await?);
        Ok::<_, sqlx::Error>(seen)
    })
    .await
    .unwrap();
    assert_eq!(seen, vec!["", "on", "on", "on", ""]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn review_milestone_ignores_its_tasks(pool: PgPool) {
    // D18: tasks on a review milestone no longer drive its status.
    let w = world(pool).await;
    let task =
        w.s.task(w.review, 0, "Blocking", d(12, 1), d(12, 3), None)
            .await
            .unwrap();
    with_user(&w.db.app, w.lead, async |c| {
        db::tasks::set_status(c, task, WorkStatus::Done, t(2, 9)).await
    })
    .await
    .unwrap();
    assert_eq!(w.status(w.review).await, ("not_started".to_string(), None));
}
