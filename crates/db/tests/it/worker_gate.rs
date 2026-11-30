//! Plan 3 gate fixes on the worker side (`db::worker_side`, as `xp_worker`): newer runs make
//! older commits no-ops (B-1, W-13), a failed re-process keeps a ready file ready (W-4),
//! superseded renditions of shared files and every `glb_web` are kept (B-2/S-4), and old jobs
//! are purged (W-11/O-13).

use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use db::jobs::{self, Claimed};
use db::testing::{NewFile, NewVersion, StudioFixture, TestDb};
use db::worker_side::{self, CommitResult, NewRendition, ProbeRow};
use domain::capability::studio_offerable_caps;
use domain::ids::{FileId, ProjectId, RenditionId, UserId};
use domain::media::{JobKind, Rendition};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;

const LEASE: StdDuration = StdDuration::from_secs(120);

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 30, 10, 0, 0).unwrap()
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    project: ProjectId,
    worker: PgPool,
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
    let lead = s.staff("Lena", "lena@xperie.nz", role).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let project = s.project(company, "KES-1", "Alpha").await.unwrap();
    let worker = db.worker_pool().await.unwrap();
    World {
        db,
        s,
        lead,
        project,
        worker,
    }
}

async fn file(w: &World, status: &str) -> FileId {
    let id =
        w.s.file(NewFile {
            status,
            ..NewFile::ready(w.project, "review", "hero.mp4", w.lead)
        })
        .await
        .unwrap();
    FileId(id)
}

async fn insert_job(w: &World, file: FileId, key: &str) {
    sqlx::query(
        "insert into app.jobs (studio_id, kind, payload, idempotency_key, run_after, max_attempts) \
         values ($1, 'process_video', $2, $3, $4, 3)",
    )
    .bind(w.s.id.as_uuid())
    .bind(serde_json::json!({ "file_id": file.as_uuid() }))
    .bind(key)
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
}

/// Claim the newest queued job (older queued ones are left alone).
async fn claim(w: &World) -> Claimed {
    sqlx::query(
        "update app.jobs set run_after = $1 \
         where status = 'queued' and id <> ( \
             select id from app.jobs where status = 'queued' order by id desc limit 1)",
    )
    .bind(t0() + Duration::days(1))
    .execute(&w.db.admin)
    .await
    .unwrap();
    jobs::claim(&w.worker, &[JobKind::ProcessVideo], "w1", LEASE, t0())
        .await
        .unwrap()
        .expect("a job to claim")
}

fn rendition(w: &World, file: FileId, kind: Rendition) -> NewRendition {
    let id = RenditionId::new();
    NewRendition {
        id,
        kind,
        object_key: domain::media::object_key_rendition(w.s.id, w.project, file, id, "x"),
        content_type: "video/mp4".into(),
        size_bytes: 100,
        width: Some(1280),
        height: Some(720),
        meta: serde_json::json!({}),
    }
}

fn probe(width: u32) -> ProbeRow {
    ProbeRow {
        width: Some(width),
        height: Some(1080),
        fps: Some((25, 1)),
        frame_count: Some(50),
        duration_ms: Some(2000),
        has_alpha: Some(false),
        flags: vec![],
        raw: serde_json::json!({}),
    }
}

async fn status_flags(w: &World, file: FileId) -> (String, Option<String>, Vec<String>) {
    sqlx::query_as("select status, failure_code, flags from app.files where id = $1")
        .bind(file.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn job_row(w: &World, id: domain::ids::JobId) -> (String, Option<String>) {
    sqlx::query_as("select status, last_error from app.jobs where id = $1")
        .bind(id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn gc(w: &World) -> Vec<(String, DateTime<Utc>)> {
    sqlx::query_as("select object_key, not_before from app.gc_queue order by object_key")
        .fetch_all(&w.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn newer_run_turns_older_commits_into_no_ops(pool: PgPool) {
    let w = world(pool).await;
    let f = file(&w, "uploaded").await;
    insert_job(&w, f, &format!("process:{}:1", f.as_uuid())).await;
    let old = claim(&w).await;
    assert!(!worker_side::superseded(&w.worker, &old).await.unwrap());
    // A re-process is requested while run 1 is still working.
    insert_job(&w, f, &format!("process:{}:2", f.as_uuid())).await;
    assert!(worker_side::superseded(&w.worker, &old).await.unwrap());

    let outputs = [rendition(&w, f, Rendition::Video720)];
    let got =
        worker_side::commit_success(&w.worker, &old, f, [1; 32], &probe(1920), &outputs, t0())
            .await
            .unwrap();
    assert_eq!(got, CommitResult::Superseded);
    assert_eq!(job_row(&w, old.id).await.0, "cancelled");
    assert_eq!(
        status_flags(&w, f).await.0,
        "uploaded",
        "nothing written to the file"
    );
    let renditions: i64 =
        sqlx::query_scalar("select count(*) from app.renditions where file_id = $1")
            .bind(f.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(renditions, 0);
    // Its objects are due for collection at once.
    assert_eq!(gc(&w).await, vec![(outputs[0].object_key.clone(), t0())]);

    // A failure of an older run (a replay of run 1, say) writes nothing either.
    let g = file(&w, "ready").await;
    insert_job(&w, g, &format!("process:{}:1", g.as_uuid())).await;
    let older = claim(&w).await;
    insert_job(&w, g, &format!("process:{}:3", g.as_uuid())).await;
    let got = worker_side::commit_failure(
        &w.worker,
        &older,
        g,
        "failed",
        "unsupported_codec",
        "",
        t0(),
    )
    .await
    .unwrap();
    assert_eq!(got, CommitResult::Superseded);
    assert_eq!(status_flags(&w, g).await, ("ready".into(), None, vec![]));
    assert_eq!(job_row(&w, older.id).await.0, "cancelled");

    // cancel_superseded ends a claimed job before it is processed (fenced).
    let h = file(&w, "uploaded").await;
    insert_job(&w, h, &format!("process:{}:1", h.as_uuid())).await;
    let early = claim(&w).await;
    insert_job(&w, h, &format!("process:{}:2", h.as_uuid())).await;
    assert!(
        worker_side::cancel_superseded(&w.worker, &early, t0())
            .await
            .unwrap()
    );
    let (status, error) = job_row(&w, early.id).await;
    assert_eq!(status, "cancelled");
    assert_eq!(error.as_deref(), Some("superseded"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn failed_reprocess_keeps_a_ready_file_ready(pool: PgPool) {
    let w = world(pool).await;
    let f = file(&w, "ready").await;
    w.s.rendition(f.as_uuid(), "video_720").await.unwrap();
    insert_job(&w, f, &format!("process:{}:2", f.as_uuid())).await;
    let job = claim(&w).await;
    worker_side::mark_processing(&w.worker, f, t0())
        .await
        .unwrap();
    let got = worker_side::commit_failure(
        &w.worker,
        &job,
        f,
        "failed",
        "unsupported_codec",
        "ffmpeg exited with 1",
        t0(),
    )
    .await
    .unwrap();
    assert_eq!(got, CommitResult::Committed);
    assert_eq!(
        status_flags(&w, f).await,
        ("ready".into(), None, vec!["reprocess_failed".into()]),
        "the current renditions stay in use"
    );
    assert_eq!(job_row(&w, job.id).await.0, "failed");

    // The next successful run clears the flag.
    insert_job(&w, f, &format!("process:{}:3", f.as_uuid())).await;
    let next = claim(&w).await;
    let outputs = [rendition(&w, f, Rendition::Video720)];
    let got =
        worker_side::commit_success(&w.worker, &next, f, [1; 32], &probe(1920), &outputs, t0())
            .await
            .unwrap();
    assert_eq!(got, CommitResult::Committed);
    assert_eq!(status_flags(&w, f).await, ("ready".into(), None, vec![]));

    // A re-process that ends in the dead letter flags the ready file too (it stays ready).
    insert_job(&w, f, &format!("process:{}:4", f.as_uuid())).await;
    let dying = claim(&w).await;
    sqlx::query("update app.jobs set attempts = max_attempts - 1 where id = $1")
        .bind(dying.id.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    jobs::reap_expired(&w.worker, t0() + Duration::minutes(5))
        .await
        .unwrap();
    worker_side::fail_stranded_files(&w.worker).await.unwrap();
    assert_eq!(
        status_flags(&w, f).await,
        ("ready".into(), None, vec!["reprocess_failed".into()])
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn superseded_renditions_of_shared_files_and_glb_web_are_kept(pool: PgPool) {
    let w = world(pool).await;
    let day = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
    let milestone =
        w.s.milestone(w.project, 1, "Animatic", MilestoneKind::Review, day, day)
            .await
            .unwrap();
    let slot = w.s.slot(milestone, 1, "Item 1", w.lead).await.unwrap();
    let shared = file(&w, "ready").await;
    let plain = file(&w, "ready").await;
    let mut old_keys = Vec::new();
    for (f, kind) in [
        (shared, "video_720"),
        (plain, "video_720"),
        (plain, "glb_web"),
    ] {
        let id = w.s.rendition(f.as_uuid(), kind).await.unwrap();
        let key: String = sqlx::query_scalar("select object_key from app.renditions where id = $1")
            .bind(id)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
        old_keys.push(key);
    }
    sqlx::query("update app.files set width = 1920, height = 1080 where id = $1")
        .bind(shared.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    w.s.version(NewVersion {
        shared_as: Some(1),
        items: &[(slot, shared.as_uuid())],
        ..NewVersion::internal(milestone, 1, w.lead)
    })
    .await
    .unwrap();

    for f in [shared, plain] {
        insert_job(&w, f, &format!("process:{}:2", f.as_uuid())).await;
        let job = claim(&w).await;
        let outputs = [
            rendition(&w, f, Rendition::Video720),
            rendition(&w, f, Rendition::GlbWeb),
        ];
        let got =
            worker_side::commit_success(&w.worker, &job, f, [1; 32], &probe(1280), &outputs, t0())
                .await
                .unwrap();
        assert_eq!(got, CommitResult::Committed);
    }
    // Only the plain file's superseded video proxy may be collected.
    let queued: Vec<String> = gc(&w).await.into_iter().map(|(k, _)| k).collect();
    assert_eq!(queued, vec![old_keys[1].clone()]);
    // The shared file keeps the facts the client reviewed against.
    let (width, height): (Option<i32>, Option<i32>) =
        sqlx::query_as("select width, height from app.files where id = $1")
            .bind(shared.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!((width, height), (Some(1920), Some(1080)));

    // Whoever queues them, the collector never hands out protected keys.
    worker_side::queue_gc(&w.worker, w.s.id, &old_keys, "test", t0())
        .await
        .unwrap();
    let batch = worker_side::take_gc_batch(&w.worker, w.s.id, t0(), 100)
        .await
        .unwrap();
    assert_eq!(batch, vec![old_keys[1].clone()]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn old_finished_jobs_are_purged(pool: PgPool) {
    let w = world(pool).await;
    let f = file(&w, "ready").await;
    let rows = [
        ("a", "succeeded", 31),
        ("b", "succeeded", 5),
        ("c", "cancelled", 40),
        ("d", "failed", 40),
        ("e", "dead", 91),
        ("f", "queued", 400),
    ];
    for (key, status, days) in rows {
        let at = t0() - Duration::days(days);
        sqlx::query(
            "insert into app.jobs (studio_id, kind, payload, idempotency_key, status, run_after, \
             max_attempts, created_at, updated_at, finished_at) \
             values ($1, 'process_video', $2, $3, $4, $5, 3, $5, $5, \
                     case when $4 <> 'queued' then $5 end)",
        )
        .bind(w.s.id.as_uuid())
        .bind(serde_json::json!({ "file_id": f.as_uuid() }))
        .bind(key)
        .bind(status)
        .bind(at)
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    assert_eq!(
        worker_side::purge_old_jobs(&w.worker, t0()).await.unwrap(),
        3
    );
    let left: Vec<String> =
        sqlx::query_scalar("select idempotency_key from app.jobs order by idempotency_key")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(left, ["b", "d", "f"]);
}
