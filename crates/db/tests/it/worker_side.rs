//! The media worker's queries (`db::worker_side`, as `xp_worker`): fenced result commits, the
//! deleted-file case, atomic re-process supersession, garbage collection and upload expiry.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::jobs::{self, Claimed};
use db::testing::{MemberStatus, NewFile, StudioFixture, TestDb};
use db::tx::with_user;
use db::worker_side::{
    self, CommitResult, NewRendition, ProbeRow, StoreVerdict, UploadCheck, UploadCheckKind,
};
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{FileId, ProjectId, RenditionId, UserId};
use domain::media::{JobKind, Rendition};
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;
use uuid::Uuid;

const LEASE: StdDuration = StdDuration::from_secs(120);

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 30, 10, 0, 0).unwrap()
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    riya: UserId,
    project: ProjectId,
    worker: PgPool,
}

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
            &[Cap::ProjectView, Cap::BriefUpload],
        )
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", lead_role).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let project = s.project(company, "KES-1", "Alpha").await.unwrap();
    s.member(project, riya, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    let worker = db.worker_pool().await.unwrap();
    World {
        db,
        s,
        lead,
        riya,
        project,
        worker,
    }
}

/// A file in status `uploaded` (`purpose`, MP4 video or PDF brief).
async fn uploaded_file(w: &World, purpose: &str) -> FileId {
    let id =
        w.s.file(NewFile {
            status: "uploaded",
            ..NewFile::ready(w.project, purpose, "hero.mp4", w.lead)
        })
        .await
        .unwrap();
    sqlx::query("update app.files set ready_at = null where id = $1")
        .bind(id)
        .execute(&w.db.admin)
        .await
        .unwrap();
    FileId(id)
}

/// Enqueue (as the owner) a pipeline job for `file` and claim it as the worker.
async fn claimed_job(w: &World, kind: JobKind, file: FileId, key: &str) -> Claimed {
    sqlx::query(
        "insert into app.jobs (studio_id, kind, payload, idempotency_key, run_after, max_attempts) \
         values ($1, $2, $3, $4, $5, 3)",
    )
    .bind(w.s.id.as_uuid())
    .bind(kind.key())
    .bind(serde_json::json!({ "file_id": file.as_uuid() }))
    .bind(key)
    .bind(t0())
    .execute(&w.db.admin)
    .await
    .unwrap();
    jobs::claim(&w.worker, &[kind], "w1", LEASE, t0())
        .await
        .unwrap()
        .expect("a job to claim")
}

fn rendition(w: &World, file: FileId, kind: Rendition, name: &str) -> NewRendition {
    let id = RenditionId::new();
    NewRendition {
        id,
        kind,
        object_key: domain::media::object_key_rendition(w.s.id, w.project, file, id, name),
        content_type: "video/mp4".into(),
        size_bytes: 100,
        width: Some(1280),
        height: Some(720),
        meta: serde_json::json!({}),
    }
}

fn probe() -> ProbeRow {
    ProbeRow {
        width: Some(1920),
        height: Some(1080),
        fps: Some((24000, 1001)),
        frame_count: Some(48),
        duration_ms: Some(2002),
        has_alpha: Some(false),
        flags: vec!["vfr_source".into()],
        raw: serde_json::json!({ "codec": "h264" }),
    }
}

async fn current_renditions(w: &World, file: FileId) -> Vec<(String, String)> {
    sqlx::query_as(
        "select kind, object_key from app.renditions \
         where file_id = $1 and superseded_at is null order by kind",
    )
    .bind(file.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap()
}

async fn file_status(w: &World, file: FileId) -> (String, Option<String>) {
    sqlx::query_as("select status, failure_code from app.files where id = $1")
        .bind(file.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn job_status(w: &World, id: domain::ids::JobId) -> String {
    sqlx::query_scalar("select status from app.jobs where id = $1")
        .bind(id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

async fn gc_keys(w: &World) -> Vec<(String, DateTime<Utc>)> {
    sqlx::query_as("select object_key, not_before from app.gc_queue order by object_key")
        .fetch_all(&w.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn commit_is_fenced(pool: PgPool) {
    let w = world(pool).await;
    let file = uploaded_file(&w, "review").await;
    let first = claimed_job(&w, JobKind::ProcessVideo, file, "process:f:1").await;
    worker_side::mark_processing(&w.worker, file, t0())
        .await
        .unwrap();

    // The lease runs out and the reaper hands the job to a second worker.
    let later = t0() + Duration::minutes(5);
    assert_eq!(jobs::reap_expired(&w.worker, later).await.unwrap(), 1);
    let second = jobs::claim(&w.worker, &[JobKind::ProcessVideo], "w2", LEASE, later)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(first.lease_token, second.lease_token);

    // The stale worker's commit writes nothing.
    let stale = [rendition(&w, file, Rendition::Video720, "proxy.mp4")];
    let got =
        worker_side::commit_success(&w.worker, &first, file, [1; 32], &probe(), &stale, later)
            .await
            .unwrap();
    assert_eq!(got, CommitResult::LeaseLost);
    assert!(current_renditions(&w, file).await.is_empty());
    assert_eq!(file_status(&w, file).await.0, "processing");
    let failed = worker_side::commit_failure(
        &w.worker,
        &first,
        file,
        "failed",
        "unsupported_codec",
        "stale",
        later,
    )
    .await
    .unwrap();
    assert_eq!(failed, CommitResult::LeaseLost);
    assert_eq!(file_status(&w, file).await.0, "processing");

    // The current holder commits: renditions, file result and job state in one go.
    let fresh = [
        rendition(&w, file, Rendition::Video720, "proxy.mp4"),
        rendition(&w, file, Rendition::Poster, "poster.jpg"),
    ];
    worker_side::queue_gc(
        &w.worker,
        w.s.id,
        &[fresh[0].object_key.clone(), fresh[1].object_key.clone()],
        "pending_commit",
        later + Duration::hours(6),
    )
    .await
    .unwrap();
    let got =
        worker_side::commit_success(&w.worker, &second, file, [7; 32], &probe(), &fresh, later)
            .await
            .unwrap();
    assert_eq!(got, CommitResult::Committed);
    let current = current_renditions(&w, file).await;
    assert_eq!(
        current.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        ["poster", "video_720"]
    );
    type FileResult = (
        String,
        Option<String>,
        Option<Vec<u8>>,
        Option<i32>,
        Option<i64>,
        Vec<String>,
    );
    let (status, code, sha, fps_num, frames, flags): FileResult = sqlx::query_as(
        "select status, failure_code, sha256_verified, fps_num, frame_count, flags \
         from app.files where id = $1",
    )
    .bind(file.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(status, "ready");
    assert_eq!(code, None);
    assert_eq!(sha, Some(vec![7; 32]));
    assert_eq!(fps_num, Some(24000));
    assert_eq!(frames, Some(48));
    assert_eq!(flags, vec!["vfr_source".to_string()]);
    assert_eq!(job_status(&w, second.id).await, "succeeded");
    // The committed objects are no longer waiting for garbage collection.
    assert!(gc_keys(&w).await.is_empty());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn commit_on_deleted_file_writes_nothing(pool: PgPool) {
    let w = world(pool).await;
    let file = uploaded_file(&w, "review").await;
    let job = claimed_job(&w, JobKind::ProcessVideo, file, "process:f:1").await;
    worker_side::mark_processing(&w.worker, file, t0())
        .await
        .unwrap();
    // Deleted (as the studio would, through soft delete) while the worker was processing.
    sqlx::query("update app.files set deleted_at = $2, deleted_by = $3 where id = $1")
        .bind(file.as_uuid())
        .bind(t0())
        .bind(w.lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();

    let out = [rendition(&w, file, Rendition::Video720, "proxy.mp4")];
    let now = t0() + Duration::seconds(30);
    let got = worker_side::commit_success(&w.worker, &job, file, [1; 32], &probe(), &out, now)
        .await
        .unwrap();
    assert_eq!(got, CommitResult::FileDeleted);
    let n: i64 = sqlx::query_scalar("select count(*) from app.renditions where file_id = $1")
        .bind(file.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0);
    let (status, sha): (String, Option<Vec<u8>>) =
        sqlx::query_as("select status, sha256_verified from app.files where id = $1")
            .bind(file.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(status, "processing", "a deleted file's row is not touched");
    assert_eq!(sha, None);
    // The job ends (it must not run again) and the new object is due for collection now.
    assert_eq!(job_status(&w, job.id).await, "cancelled");
    assert_eq!(gc_keys(&w).await, vec![(out[0].object_key.clone(), now)]);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reprocess_supersedes_atomically(pool: PgPool) {
    let w = world(pool).await;
    // A brief: the client of the project can see it and its renditions.
    let file = uploaded_file(&w, "brief").await;
    let first = claimed_job(&w, JobKind::ProcessBrief, file, "process:f:1").await;
    let old = [rendition(&w, file, Rendition::ImageThumb, "thumb.jpg")];
    let got = worker_side::commit_success(&w.worker, &first, file, [1; 32], &probe(), &old, t0())
        .await
        .unwrap();
    assert_eq!(got, CommitResult::Committed);

    // A client keeps reading the renditions while the re-process commits.
    let stop = Arc::new(AtomicBool::new(false));
    let reads = Arc::new(AtomicUsize::new(0));
    let reader = {
        let app = w.db.app.clone();
        let riya = w.riya;
        let stop = stop.clone();
        let reads = reads.clone();
        tokio::spawn(async move {
            let mut min_seen = usize::MAX;
            while !stop.load(Ordering::SeqCst) {
                let n: i64 = with_user(&app, riya, async |c| {
                    sqlx::query_scalar(
                        "select count(*) from app.renditions \
                         where file_id = $1 and superseded_at is null",
                    )
                    .bind(file.as_uuid())
                    .fetch_one(c)
                    .await
                })
                .await
                .unwrap();
                min_seen = min_seen.min(n as usize);
                reads.fetch_add(1, Ordering::SeqCst);
            }
            min_seen
        })
    };

    let later = t0() + Duration::minutes(1);
    let second = claimed_job(&w, JobKind::ProcessBrief, file, "process:f:2").await;
    worker_side::mark_processing(&w.worker, file, later)
        .await
        .unwrap();
    let new = [
        rendition(&w, file, Rendition::ImageThumb, "thumb.jpg"),
        rendition(&w, file, Rendition::ImageReview, "review.jpg"),
    ];
    let got = worker_side::commit_success(&w.worker, &second, file, [1; 32], &probe(), &new, later)
        .await
        .unwrap();
    assert_eq!(got, CommitResult::Committed);
    while reads.load(Ordering::SeqCst) < 3 {
        tokio::time::sleep(StdDuration::from_millis(5)).await;
    }
    stop.store(true, Ordering::SeqCst);
    let min_seen = reader.await.unwrap();
    assert!(min_seen >= 1, "the client saw a file without renditions");

    let current = current_renditions(&w, file).await;
    assert_eq!(current.len(), 2);
    assert!(current.iter().any(|(_, k)| k == &new[0].object_key));
    let superseded: Vec<(String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "select object_key, superseded_at from app.renditions \
         where file_id = $1 and superseded_at is not null",
    )
    .bind(file.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(superseded, vec![(old[0].object_key.clone(), Some(later))]);
    // The old object is collected later, after any playback URL for it has expired.
    let gc = gc_keys(&w).await;
    assert_eq!(gc.len(), 1);
    assert_eq!(gc[0].0, old[0].object_key);
    assert!(gc[0].1 >= later + Duration::hours(1));
}

/// An upload session row (as the owner) for a fresh `uploading` file.
async fn session(w: &World, status: &str, expires_at: DateTime<Utc>) -> (Uuid, FileId, String) {
    let file =
        w.s.file(NewFile {
            status: "uploading",
            ..NewFile::ready(w.project, "review", "cut.mov", w.lead)
        })
        .await
        .unwrap();
    let completing_since = (status == "completing").then(|| t0() - Duration::minutes(30));
    let id: Uuid = sqlx::query_scalar(
        "insert into app.upload_sessions (studio_id, project_id, file_id, s3_upload_id, \
         part_bytes, parts, status, created_by, expires_at, completing_since) \
         values ($1, $2, $3, $4, 16777216, 1, $5, $6, $7, $8) returning id",
    )
    .bind(w.s.id.as_uuid())
    .bind(w.project.as_uuid())
    .bind(file)
    .bind(format!("mpu-{file}"))
    .bind(status)
    .bind(w.lead.as_uuid())
    .bind(expires_at)
    .bind(completing_since)
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    let key: String = sqlx::query_scalar("select object_key from app.files where id = $1")
        .bind(file)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    (id, FileId(file), key)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn expire_uploads_aborts_and_resolves_stuck_completing(pool: PgPool) {
    let w = world(pool).await;
    let now = t0();
    let future = now + Duration::days(3);
    let (expired, expired_file, expired_key) =
        session(&w, "active", now - Duration::hours(1)).await;
    let (fresh, fresh_file, _) = session(&w, "active", future).await;
    let (present, present_file, present_key) = session(&w, "completing", future).await;
    let (pending, _, pending_key) = session(&w, "completing", future).await;
    let (gone, gone_file, gone_key) = session(&w, "completing", future).await;
    // Completing for only 2 minutes: the API may still be finishing it.
    let (recent, _, recent_key) = session(&w, "completing", future).await;
    sqlx::query("update app.upload_sessions set completing_since = $2 where id = $1")
        .bind(recent)
        .bind(now - Duration::minutes(2))
        .execute(&w.db.admin)
        .await
        .unwrap();

    let seen = Arc::new(std::sync::Mutex::new(
        Vec::<(String, UploadCheckKind)>::new(),
    ));
    let log = seen.clone();
    let (pk, pdk) = (present_key.clone(), pending_key.clone());
    let resolved = worker_side::expire_uploads(
        &w.worker,
        w.s.id,
        move |c: UploadCheck| {
            log.lock().unwrap().push((c.object_key.clone(), c.kind));
            let verdict = if c.object_key == pk {
                StoreVerdict::Present { size: c.size }
            } else if c.object_key == pdk {
                StoreVerdict::Pending
            } else {
                StoreVerdict::Gone
            };
            async move { Ok::<_, String>(verdict) }
        },
        now,
    )
    .await
    .unwrap();
    assert_eq!(resolved, 4);

    let seen = seen.lock().unwrap().clone();
    assert!(seen.contains(&(expired_key.clone(), UploadCheckKind::Expired)));
    assert!(seen.contains(&(gone_key.clone(), UploadCheckKind::StuckCompleting)));
    assert!(
        !seen.iter().any(|(k, _)| k == &recent_key),
        "recent completions are left alone"
    );

    async fn session_status(w: &World, id: Uuid) -> String {
        sqlx::query_scalar("select status from app.upload_sessions where id = $1")
            .bind(id)
            .fetch_one(&w.db.admin)
            .await
            .unwrap()
    }
    // Expired: aborted in storage, session expired, file rejected, the key collected.
    assert_eq!(session_status(&w, expired).await, "expired");
    assert_eq!(
        file_status(&w, expired_file).await,
        ("rejected".into(), Some("upload_expired".into()))
    );
    // Untouched.
    assert_eq!(session_status(&w, fresh).await, "active");
    assert_eq!(file_status(&w, fresh_file).await.0, "uploading");
    assert_eq!(session_status(&w, recent).await, "completing");
    // Stuck, but the object (or the multipart upload) is still there: back to active, so the
    // uploader's retry of complete finishes it through the API (audit entry, job).
    assert_eq!(session_status(&w, present).await, "active");
    assert_eq!(file_status(&w, present_file).await.0, "uploading");
    assert_eq!(session_status(&w, pending).await, "active");
    // Stuck and nothing left in storage: aborted, file rejected.
    assert_eq!(session_status(&w, gone).await, "aborted");
    assert_eq!(
        file_status(&w, gone_file).await,
        ("rejected".into(), Some("upload_incomplete".into()))
    );
    let gc: Vec<String> = gc_keys(&w).await.into_iter().map(|(k, _)| k).collect();
    let mut want = vec![expired_key, gone_key];
    want.sort();
    assert_eq!(gc, want);
    assert!(!gc.contains(&present_key));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn gc_batch_never_returns_live_objects(pool: PgPool) {
    let w = world(pool).await;
    let file = uploaded_file(&w, "review").await;
    let live_key: String = sqlx::query_scalar("select object_key from app.files where id = $1")
        .bind(file.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    let job = claimed_job(&w, JobKind::ProcessVideo, file, "process:f:1").await;
    let out = [rendition(&w, file, Rendition::Video720, "proxy.mp4")];
    worker_side::commit_success(&w.worker, &job, file, [1; 32], &probe(), &out, t0())
        .await
        .unwrap();
    let orphan = format!(
        "s/{}/p/{}/f/{}/r/{}/x.mp4",
        w.s.id,
        w.project,
        file,
        Uuid::now_v7()
    );
    worker_side::queue_gc(
        &w.worker,
        w.s.id,
        &[live_key.clone(), out[0].object_key.clone(), orphan.clone()],
        "test",
        t0(),
    )
    .await
    .unwrap();
    let batch = worker_side::take_gc_batch(&w.worker, w.s.id, t0(), 100)
        .await
        .unwrap();
    assert_eq!(batch, vec![orphan.clone()]);
    worker_side::forget_gc(&w.worker, &batch).await.unwrap();
    assert!(
        gc_keys(&w).await.is_empty(),
        "live keys are dropped from the queue"
    );

    // Thirty days after a soft delete, the file's objects are queued once.
    sqlx::query("update app.files set deleted_at = $2, deleted_by = $3 where id = $1")
        .bind(file.as_uuid())
        .bind(t0())
        .bind(w.lead.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let day29 = t0() + Duration::days(29);
    assert_eq!(
        worker_side::queue_purged_files(&w.worker, w.s.id, day29)
            .await
            .unwrap(),
        0
    );
    let day31 = t0() + Duration::days(31);
    assert_eq!(
        worker_side::queue_purged_files(&w.worker, w.s.id, day31)
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        worker_side::queue_purged_files(&w.worker, w.s.id, day31)
            .await
            .unwrap(),
        0
    );
    let mut batch = worker_side::take_gc_batch(&w.worker, w.s.id, day31, 100)
        .await
        .unwrap();
    batch.sort();
    let mut want = vec![live_key, out[0].object_key.clone()];
    want.sort();
    assert_eq!(batch, want);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dead_job_fails_its_file(pool: PgPool) {
    let w = world(pool).await;
    let file = uploaded_file(&w, "review").await;
    let job = claimed_job(&w, JobKind::ProcessVideo, file, "process:f:1").await;
    worker_side::mark_processing(&w.worker, file, t0())
        .await
        .unwrap();
    sqlx::query("update app.jobs set attempts = max_attempts - 1 where id = $1")
        .bind(job.id.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let later = t0() + Duration::minutes(5);
    jobs::reap_expired(&w.worker, later).await.unwrap();
    assert_eq!(job_status(&w, job.id).await, "dead");
    assert_eq!(
        worker_side::fail_stranded_files(&w.worker).await.unwrap(),
        1
    );
    assert_eq!(
        file_status(&w, file).await,
        ("failed".into(), Some("processing_failed".into()))
    );
}
