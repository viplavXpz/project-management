//! Plan 4 Slice C (C1): the worker's snapshot and poster queries (`db::worker_side`, as
//! `xp_worker`): never snapshot a draft, fenced commits, the poster as one more rendition.

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::jobs::{self, Claimed};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion, StudioFixture, TestDb};
use db::worker_side::{self, CommitResult};
use domain::ids::{CommentId, FileId, RenditionId, UserId};
use domain::media::{JobKind, MediaKind, Rendition};
use domain::planning::MilestoneKind;
use serde_json::json;
use sqlx::PgPool;
use std::time::Duration as StdDuration;
use uuid::Uuid;

const LEASE: StdDuration = StdDuration::from_secs(120);

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 10, 0, 0).unwrap()
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    riya: UserId,
    worker: PgPool,
    /// A shared version with one model item (a glb_web rendition) and one video item.
    model_file: Uuid,
    model_item: Uuid,
    glb_web: Uuid,
    video_item: Uuid,
    round: Uuid,
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles: BuiltinRoles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lead = s.staff("Lena", "lena@xperie.nz", roles.lead).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let p1 = s.project(company, "KES-1", "Alpha").await.unwrap();
    s.member(p1, riya, Some(roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let ms = s
        .milestone(
            p1,
            1,
            "Review",
            MilestoneKind::Review,
            day,
            day + Duration::days(5),
        )
        .await
        .unwrap();
    let slot_model = s.slot(ms, 0, "Bottle", lead).await.unwrap();
    let slot_video = s.slot(ms, 1, "Hero", lead).await.unwrap();
    let mut model = NewFile::ready(p1, "review", "bottle.glb", lead);
    model.media_kind = "model";
    model.source_format = "glb";
    model.content_type = "model/gltf-binary";
    let model_file = s.file(model).await.unwrap();
    let glb_web = s.rendition(model_file, "glb_web").await.unwrap();
    let video_file = s
        .file(NewFile::ready(p1, "review", "hero.mp4", lead))
        .await
        .unwrap();
    s.rendition(video_file, "video_720").await.unwrap();
    sqlx::query("update app.files set fps_num = 24, fps_den = 1, frame_count = 100 where id = $1")
        .bind(video_file)
        .execute(&db.admin)
        .await
        .unwrap();
    let v = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(slot_model, model_file), (slot_video, video_file)],
            ..NewVersion::internal(ms, 1, lead)
        })
        .await
        .unwrap();
    let items: Vec<Uuid> = sqlx::query_scalar(
        "select id from app.version_items where version_id = $1 order by position",
    )
    .bind(v)
    .fetch_all(&db.admin)
    .await
    .unwrap();
    let round = s.round(v, 1, riya, false, None).await.unwrap();
    let worker = db.worker_pool().await.unwrap();
    World {
        db,
        s,
        lead,
        riya,
        worker,
        model_file,
        model_item: items[0],
        glb_web,
        video_item: items[1],
        round,
    }
}

impl World {
    /// A sent pin comment on the model item (open, `#number`), the pin on `glb_web`.
    async fn sent_pin(&self, number: i32) -> CommentId {
        let id = self
            .s
            .comment(NewComment::sent(
                self.model_item,
                self.riya,
                self.round,
                number,
            ))
            .await
            .unwrap();
        self.set_pin(id).await;
        CommentId(id)
    }

    async fn set_pin(&self, id: Uuid) {
        let pin = json!({
            "rendition_id": self.glb_web, "mesh_path": "Bottle/Cap", "face_index": 12,
            "local_point": [0.1, 0.2, 0.3], "normal": [0.0, 1.0, 0.0],
            "eye": [0.0, 1.0, 3.0], "target": [0.0, 0.0, 0.0], "fov": 40.0,
            "render_mode": "shaded", "lighting": "studio", "exposure": 1.0,
            "approximate": false
        });
        sqlx::query(
            "update app.comments set anchor_kind = 'pin', pin = $2, frame_index = null, \
             fps_num = null, fps_den = null where id = $1",
        )
        .bind(id)
        .bind(pin)
        .execute(&self.db.admin)
        .await
        .unwrap();
    }

    async fn claimed(&self, kind: JobKind, payload: serde_json::Value, key: &str) -> Claimed {
        sqlx::query(
            "insert into app.jobs (studio_id, kind, payload, idempotency_key, run_after, \
             max_attempts) values ($1, $2, $3, $4, $5, 3)",
        )
        .bind(self.s.id.as_uuid())
        .bind(kind.key())
        .bind(payload)
        .bind(key)
        .bind(t0())
        .execute(&self.db.admin)
        .await
        .unwrap();
        jobs::claim(&self.worker, &[kind], "w1", LEASE, t0())
            .await
            .unwrap()
            .expect("a job to claim")
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn draft_is_never_snapshotted(pool: PgPool) {
    let w = world(pool).await;
    let draft =
        w.s.comment(NewComment::draft(w.model_item, w.riya))
            .await
            .unwrap();
    w.set_pin(draft).await;
    assert!(
        worker_side::comment_for_snapshot(&w.worker, CommentId(draft))
            .await
            .unwrap()
            .is_none(),
        "a pending comment is the client's private draft"
    );
    // The same comment once sent is snapshotted.
    sqlx::query(
        "update app.comments set status = 'open', round_id = $2, number = 1, sent_at = now() \
         where id = $1",
    )
    .bind(draft)
    .bind(w.round)
    .execute(&w.db.admin)
    .await
    .unwrap();
    let got = worker_side::comment_for_snapshot(&w.worker, CommentId(draft))
        .await
        .unwrap()
        .expect("sent comment");
    assert_eq!(got.kind, MediaKind::Model);
    assert_eq!(got.source_rendition, Rendition::GlbWeb);
    assert!(got.source_key.contains("glb_web"), "{}", got.source_key);
    assert_eq!(got.file, FileId(w.model_file));
    assert_eq!(got.pin.as_ref().unwrap()["mesh_path"], "Bottle/Cap");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn logged_unrecorded_is_never_snapshotted(pool: PgPool) {
    let w = world(pool).await;
    let logged =
        w.s.logged_comment(w.video_item, w.lead, "On the call: darker")
            .await
            .unwrap();
    assert!(
        worker_side::comment_for_snapshot(&w.worker, CommentId(logged))
            .await
            .unwrap()
            .is_none()
    );
    // Recorded: it is `open` with a round and a number.
    sqlx::query(
        "update app.comments set status = 'open', round_id = $2, number = 1, sent_at = now(), \
         frame_index = 47 where id = $1",
    )
    .bind(logged)
    .bind(w.round)
    .execute(&w.db.admin)
    .await
    .unwrap();
    let got = worker_side::comment_for_snapshot(&w.worker, CommentId(logged))
        .await
        .unwrap()
        .expect("recorded comment");
    assert_eq!(got.kind, MediaKind::Video);
    assert_eq!(got.frame, Some(47));
    assert_eq!(got.fps.map(|f| (f.num(), f.den())), Some((24, 1)));
    assert_eq!(got.source_rendition, Rendition::Video720);
    assert!(got.pin.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn soft_deleted_draft_is_never_snapshotted(pool: PgPool) {
    let w = world(pool).await;
    let draft =
        w.s.comment(NewComment::draft(w.model_item, w.riya))
            .await
            .unwrap();
    w.set_pin(draft).await;
    sqlx::query("update app.comments set deleted_at = now(), deleted_by = $2 where id = $1")
        .bind(draft)
        .bind(w.riya.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert!(
        worker_side::comment_for_snapshot(&w.worker, CommentId(draft))
            .await
            .unwrap()
            .is_none()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn commit_snapshot_is_fenced(pool: PgPool) {
    let w = world(pool).await;
    let c = w.sent_pin(1).await;
    let key = format!("s/{}/p/x/c/{}/snapshot.jpg", w.s.id.as_uuid(), c.as_uuid());
    let first = w
        .claimed(
            JobKind::CommentSnapshot,
            json!({"comment_id": c.as_uuid()}),
            &format!("snapshot:{}", c.as_uuid()),
        )
        .await;
    // The lease runs out; the job goes to a second worker.
    let later = t0() + Duration::minutes(5);
    assert_eq!(jobs::reap_expired(&w.worker, later).await.unwrap(), 1);
    let second = jobs::claim(&w.worker, &[JobKind::CommentSnapshot], "w2", LEASE, later)
        .await
        .unwrap()
        .unwrap();

    let got = worker_side::commit_snapshot(&w.worker, &first, c, &key, 480, 270, later)
        .await
        .unwrap();
    assert_eq!(got, CommitResult::LeaseLost);
    let n: i64 = sqlx::query_scalar("select count(*) from app.comment_snapshots")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0, "the stale worker wrote nothing");

    let got = worker_side::commit_snapshot(&w.worker, &second, c, &key, 480, 270, later)
        .await
        .unwrap();
    assert_eq!(got, CommitResult::Committed);
    let row: (String, i32, i32, String) = sqlx::query_as(
        "select object_key, width, height, content_type from app.comment_snapshots \
         where comment_id = $1",
    )
    .bind(c.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(row, (key.clone(), 480, 270, "image/jpeg".to_string()));
    let status: String = sqlx::query_scalar("select status from app.jobs where id = $1")
        .bind(second.id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "succeeded");

    // A re-run replaces the snapshot and queues the old object for collection.
    let again = w
        .claimed(
            JobKind::CommentSnapshot,
            json!({"comment_id": c.as_uuid()}),
            "snapshot:again",
        )
        .await;
    let key2 = format!("{key}.2");
    let got = worker_side::commit_snapshot(&w.worker, &again, c, &key2, 480, 270, later)
        .await
        .unwrap();
    assert_eq!(got, CommitResult::Committed);
    let (stored,): (String,) =
        sqlx::query_as("select object_key from app.comment_snapshots where comment_id = $1")
            .bind(c.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(stored, key2);
    let gc: Vec<String> = sqlx::query_scalar("select object_key from app.gc_queue")
        .fetch_all(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(gc, vec![key.clone()]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn commit_snapshot_of_a_draft_writes_nothing(pool: PgPool) {
    let w = world(pool).await;
    // A job queued by mistake for a draft: the commit refuses under the lock.
    let draft =
        w.s.comment(NewComment::draft(w.model_item, w.riya))
            .await
            .unwrap();
    w.set_pin(draft).await;
    let c = CommentId(draft);
    let job = w
        .claimed(
            JobKind::CommentSnapshot,
            json!({"comment_id": draft}),
            "snapshot:x",
        )
        .await;
    let key = "s/a/p/b/c/d/snapshot.jpg";
    let got = worker_side::commit_snapshot(&w.worker, &job, c, key, 480, 270, t0())
        .await
        .unwrap();
    assert_eq!(got, CommitResult::FileDeleted);
    let n: i64 = sqlx::query_scalar("select count(*) from app.comment_snapshots")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0);
    let gc: Vec<String> = sqlx::query_scalar("select object_key from app.gc_queue")
        .fetch_all(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(gc, vec![key.to_string()], "the new object is due now");
    let status: String = sqlx::query_scalar("select status from app.jobs where id = $1")
        .bind(job.id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "cancelled");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn commit_poster_is_fenced(pool: PgPool) {
    let w = world(pool).await;
    let file = FileId(w.model_file);
    let first = w
        .claimed(
            JobKind::RenderModelPoster,
            json!({"file_id": file.as_uuid()}),
            &format!("poster:{}:1", file.as_uuid()),
        )
        .await;
    let later = t0() + Duration::minutes(5);
    assert_eq!(jobs::reap_expired(&w.worker, later).await.unwrap(), 1);
    let second = jobs::claim(&w.worker, &[JobKind::RenderModelPoster], "w2", LEASE, later)
        .await
        .unwrap()
        .unwrap();
    let rid = RenditionId::new();
    let key = domain::media::object_key_rendition(
        w.s.id,
        project_of(&w, file).await,
        file,
        rid,
        "poster.png",
    );
    let got = worker_side::commit_poster(
        &w.worker,
        &first,
        file,
        rid,
        RenditionId(w.glb_web),
        &key,
        2048,
        960,
        540,
        later,
    )
    .await
    .unwrap();
    assert_eq!(got, CommitResult::LeaseLost);
    assert_eq!(posters(&w, file).await, Vec::<String>::new());

    let got = worker_side::commit_poster(
        &w.worker,
        &second,
        file,
        rid,
        RenditionId(w.glb_web),
        &key,
        2048,
        960,
        540,
        later,
    )
    .await
    .unwrap();
    assert_eq!(got, CommitResult::Committed);
    assert_eq!(posters(&w, file).await, vec![key.clone()]);
    // Only the poster changed: the glb_web rendition stays current.
    let kinds: Vec<String> = sqlx::query_scalar(
        "select kind from app.renditions where file_id = $1 and superseded_at is null order by kind",
    )
    .bind(file.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(kinds, ["glb_web", "model_poster"]);

    // A second poster supersedes the first and queues its object.
    let third = w
        .claimed(
            JobKind::RenderModelPoster,
            json!({"file_id": file.as_uuid()}),
            "poster:again",
        )
        .await;
    let rid2 = RenditionId::new();
    let key2 = domain::media::object_key_rendition(
        w.s.id,
        project_of(&w, file).await,
        file,
        rid2,
        "poster.png",
    );
    let got = worker_side::commit_poster(
        &w.worker,
        &third,
        file,
        rid2,
        RenditionId(w.glb_web),
        &key2,
        2048,
        960,
        540,
        later,
    )
    .await
    .unwrap();
    assert_eq!(got, CommitResult::Committed);
    assert_eq!(posters(&w, file).await, vec![key2]);
    let gc: Vec<String> = sqlx::query_scalar("select object_key from app.gc_queue")
        .fetch_all(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(gc, vec![key]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn poster_job_follows_a_committed_model_run(pool: PgPool) {
    let w = world(pool).await;
    let file = FileId(w.model_file);
    // A model's process job commits: a render_model_poster job `poster:{file}:{n}` is queued
    // in the same transaction (n from the process run).
    sqlx::query("update app.files set status = 'uploaded', ready_at = null where id = $1")
        .bind(file.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let job = w
        .claimed(
            JobKind::ProcessModel,
            json!({"file_id": file.as_uuid()}),
            &format!("process:{}:2", file.as_uuid()),
        )
        .await;
    let rid = RenditionId::new();
    let rendition = worker_side::NewRendition {
        id: rid,
        kind: Rendition::GlbWeb,
        object_key: format!("k/{rid}"),
        content_type: "model/gltf-binary".into(),
        size_bytes: 10,
        width: None,
        height: None,
        meta: json!({}),
    };
    let got = worker_side::commit_success(
        &w.worker,
        &job,
        file,
        [1; 32],
        &worker_side::ProbeRow::default(),
        &[rendition],
        t0(),
    )
    .await
    .unwrap();
    assert_eq!(got, CommitResult::Committed);
    let queued: Vec<(String, String)> = sqlx::query_as(
        "select kind, idempotency_key from app.jobs where kind = 'render_model_poster'",
    )
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        queued,
        vec![(
            "render_model_poster".to_string(),
            format!("poster:{}:2", file.as_uuid())
        )]
    );
    // It runs with the priority of its kind (small-server M6), not a hard-coded 100.
    let priority: i16 =
        sqlx::query_scalar("select priority from app.jobs where kind = 'render_model_poster'")
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        priority,
        domain::media::job_priority(JobKind::RenderModelPoster, 0)
    );
}

// ---------------------------------------------------------------------------------------------
// Plan 4 fix round A (C-1/S-7, C-7, C-8, C-9)
// ---------------------------------------------------------------------------------------------

/// C-1/S-7: a run that lost its lease (or failed) queues its own object for collection; a key
/// the live snapshot row names is never collected, whoever queued it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn gc_never_collects_a_live_snapshot(pool: PgPool) {
    let w = world(pool).await;
    let c = w.sent_pin(1).await;
    let job = w
        .claimed(
            JobKind::CommentSnapshot,
            json!({"comment_id": c.as_uuid()}),
            "snapshot:live",
        )
        .await;
    let live = format!(
        "s/{}/p/x/c/{}/run-a/snapshot.jpg",
        w.s.id.as_uuid(),
        c.as_uuid()
    );
    assert_eq!(
        worker_side::commit_snapshot(&w.worker, &job, c, &live, 480, 270, t0())
            .await
            .unwrap(),
        CommitResult::Committed
    );
    // A stale run queued the same key (the old same-key-every-run bug, or any mistake).
    worker_side::queue_gc(
        &w.worker,
        w.s.id,
        std::slice::from_ref(&live),
        "fenced_out",
        t0(),
    )
    .await
    .unwrap();
    let due = worker_side::take_gc_batch(&w.worker, w.s.id, t0() + Duration::hours(1), 100)
        .await
        .unwrap();
    assert!(
        !due.contains(&live),
        "the live snapshot is protected: {due:?}"
    );
}

/// C-7: a poster made from a `glb_web` rendition that a re-process has superseded meanwhile is
/// not committed (an older render never replaces a newer one); its object is collected.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn poster_from_a_superseded_glb_is_refused(pool: PgPool) {
    let w = world(pool).await;
    let file = FileId(w.model_file);
    let job = w
        .claimed(
            JobKind::RenderModelPoster,
            json!({"file_id": file.as_uuid()}),
            "poster:old",
        )
        .await;
    // A re-process replaced the glb_web the job rendered.
    sqlx::query("update app.renditions set superseded_at = $2 where id = $1")
        .bind(w.glb_web)
        .bind(t0())
        .execute(&w.db.admin)
        .await
        .unwrap();
    w.s.rendition(w.model_file, "glb_web").await.unwrap();
    let rid = RenditionId::new();
    let key = format!("poster/{rid}");
    let got = worker_side::commit_poster(
        &w.worker,
        &job,
        file,
        rid,
        RenditionId(w.glb_web),
        &key,
        2048,
        960,
        540,
        t0(),
    )
    .await
    .unwrap();
    assert_eq!(got, CommitResult::Superseded);
    assert_eq!(posters(&w, file).await, Vec::<String>::new());
    let gc: Vec<String> = sqlx::query_scalar("select object_key from app.gc_queue")
        .fetch_all(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(gc, vec![key]);
}

/// C-8: the snapshot job reads the comment's number (the pin badge draws it).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn snapshot_reads_the_comment_number(pool: PgPool) {
    let w = world(pool).await;
    let c = w.sent_pin(7).await;
    let got = worker_side::comment_for_snapshot(&w.worker, c)
        .await
        .unwrap()
        .expect("sent comment");
    assert_eq!(got.number, Some(7));
}

/// C-9: only client comments are snapshotted (a studio note never is), at read and at commit.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn studio_comment_is_never_snapshotted(pool: PgPool) {
    let w = world(pool).await;
    let note =
        w.s.comment(NewComment::studio(w.video_item, w.lead))
            .await
            .unwrap();
    assert!(
        worker_side::comment_for_snapshot(&w.worker, CommentId(note))
            .await
            .unwrap()
            .is_none(),
        "a studio note is not a client comment"
    );
    let job = w
        .claimed(
            JobKind::CommentSnapshot,
            json!({"comment_id": note}),
            "snapshot:note",
        )
        .await;
    let got = worker_side::commit_snapshot(&w.worker, &job, CommentId(note), "k/n", 480, 270, t0())
        .await
        .unwrap();
    assert_eq!(got, CommitResult::FileDeleted);
}

async fn project_of(w: &World, file: FileId) -> domain::ids::ProjectId {
    let p: Uuid = sqlx::query_scalar("select project_id from app.files where id = $1")
        .bind(file.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    domain::ids::ProjectId(p)
}

async fn posters(w: &World, file: FileId) -> Vec<String> {
    sqlx::query_scalar(
        "select object_key from app.renditions where file_id = $1 and kind = 'model_poster' \
         and superseded_at is null",
    )
    .bind(file.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap()
}

/// Small-server C1: a video has one 1080 copy (or 720, or the old three, or a re-processed
/// mix): the frame snapshot is cut from the current copy, smallest first.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn video_snapshot_uses_the_current_copy_whatever_its_size(pool: PgPool) {
    let w = world(pool).await;
    let file: Uuid = sqlx::query_scalar("select file_id from app.version_items where id = $1")
        .bind(w.video_item)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let c = CommentId(
        w.s.comment(NewComment::sent(w.video_item, w.riya, w.round, 1))
            .await
            .unwrap(),
    );
    sqlx::query(
        "update app.comments set frame_index = 10, fps_num = 24, fps_den = 1 where id = $1",
    )
    .bind(c.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    let reset = async || {
        sqlx::query("delete from app.renditions where file_id = $1 and kind like 'video_%'")
            .bind(file)
            .execute(&w.db.admin)
            .await
            .unwrap();
    };
    let source = async || {
        let got = worker_side::comment_for_snapshot(&w.worker, c)
            .await
            .unwrap()
            .expect("a video with a copy has a snapshot source");
        assert!(
            got.source_key.contains(got.source_rendition.key()),
            "{got:?}"
        );
        got.source_rendition
    };

    // 1080 only (every new file).
    reset().await;
    w.s.rendition(file, "video_1080").await.unwrap();
    assert_eq!(source().await, Rendition::Video1080);
    // 720 only (a small source).
    reset().await;
    w.s.rendition(file, "video_720").await.unwrap();
    assert_eq!(source().await, Rendition::Video720);
    // An old file with all three: the smallest.
    reset().await;
    for k in ["video_2160", "video_1080", "video_720"] {
        w.s.rendition(file, k).await.unwrap();
    }
    assert_eq!(source().await, Rendition::Video720);
    // Re-processed: the old three are superseded, one new 1080 is current.
    sqlx::query("update app.renditions set superseded_at = now() where file_id = $1")
        .bind(file)
        .execute(&w.db.admin)
        .await
        .unwrap();
    w.s.rendition(file, "video_1080").await.unwrap();
    assert_eq!(source().await, Rendition::Video1080);
}
