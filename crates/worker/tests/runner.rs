//! The job runner end to end against the real queue (`xp_worker` on a test database) and the
//! in-memory object store, with the media pipelines replaced by a test double.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration as StdDuration;

use async_trait::async_trait;
use chrono::{DateTime, Duration, TimeZone, Utc};
use db::jobs::{self, JobOutcome};
use db::testing::{NewFile, StudioFixture, TestDb};
use domain::capability::studio_offerable_caps;
use domain::clock::{Clock, FixedClock};
use domain::ids::{FileId, JobId, ProjectId, UserId};
use domain::media::{Pool, Rendition};
use domain::principal::{ProjectScope, Side};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use storage::{MemoryStore, ObjectStore};
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;
use worker::pipelines::{JobCtx, Outcome, PipelineError, Probe, Processor, Produced};
use worker::runner::{Report, Runner, RunnerOptions, Step};
use worker::scratch::Scratch;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 30, 10, 0, 0).unwrap()
}

/// What the stand-in pipeline does.
enum Behaviour {
    /// Writes a proxy and a poster.
    Produce,
    /// Signals `entered`, then waits until the job is cancelled.
    BlockUntilCancelled(Arc<Notify>),
    /// Fails transiently with this code and detail.
    FailTransient(&'static str, &'static str),
}

struct StubProcessor(Behaviour);

#[async_trait]
impl Processor for StubProcessor {
    async fn process(&self, ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
        match &self.0 {
            Behaviour::Produce => {
                let proxy = ctx.dir.path().join("proxy.mp4");
                let poster = ctx.dir.path().join("poster.jpg");
                tokio::fs::write(&proxy, b"proxy bytes").await.unwrap();
                tokio::fs::write(&poster, b"poster bytes").await.unwrap();
                Ok(Outcome {
                    probe: Probe {
                        width: Some(1920),
                        height: Some(1080),
                        ..Probe::default()
                    },
                    renditions: vec![
                        Produced {
                            kind: Rendition::Video720,
                            local: proxy,
                            content_type: "video/mp4",
                            width: Some(1280),
                            height: Some(720),
                            meta: serde_json::json!({}),
                        },
                        Produced {
                            kind: Rendition::Poster,
                            local: poster,
                            content_type: "image/jpeg",
                            width: Some(1280),
                            height: Some(720),
                            meta: serde_json::json!({}),
                        },
                    ],
                })
            }
            Behaviour::BlockUntilCancelled(entered) => {
                entered.notify_one();
                ctx.cancel.cancelled().await;
                Err(PipelineError::Transient("cancelled", String::new()))
            }
            Behaviour::FailTransient(code, detail) => {
                Err(PipelineError::Transient(code, (*detail).to_string()))
            }
        }
    }
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lead: UserId,
    project: ProjectId,
    worker: PgPool,
    store: Arc<MemoryStore>,
    clock: Arc<FixedClock>,
    scratch_root: tempfile::TempDir,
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
        store: Arc::new(MemoryStore::new()),
        clock: Arc::new(FixedClock::new(t0())),
        scratch_root: tempfile::tempdir().unwrap(),
    }
}

impl World {
    fn runner(&self, behaviour: Behaviour, scratch_cap: Option<u64>) -> Arc<Runner> {
        self.runner_with(behaviour, scratch_cap, CancellationToken::new())
    }

    fn runner_with(
        &self,
        behaviour: Behaviour,
        scratch_cap: Option<u64>,
        shutdown: CancellationToken,
    ) -> Arc<Runner> {
        let scratch = Scratch::new(&self.scratch_root.path().join("video"), scratch_cap).unwrap();
        let store: Arc<dyn ObjectStore> = self.store.clone();
        let clock: Arc<dyn Clock> = self.clock.clone();
        Arc::new(Runner::new(
            self.worker.clone(),
            store,
            Arc::new(scratch),
            clock,
            Arc::new(StubProcessor(behaviour)),
            RunnerOptions::for_pool(Pool::Video, "test-worker"),
            shutdown,
        ))
    }

    /// An uploaded MP4 review file whose object holds `bytes`, with the browser's hash `claimed`
    /// (the real hash when `None`), and a queued `process_video` job for it.
    async fn uploaded(&self, bytes: &[u8], claimed: Option<[u8; 32]>) -> (FileId, JobId) {
        let id = self
            .s
            .file(NewFile {
                status: "uploaded",
                size_bytes: bytes.len() as i64,
                ..NewFile::ready(self.project, "review", "hero.mp4", self.lead)
            })
            .await
            .unwrap();
        let sha: [u8; 32] = claimed.unwrap_or_else(|| Sha256::digest(bytes).into());
        let key: String = sqlx::query_scalar(
            "update app.files set sha256_claimed = $2, ready_at = null where id = $1 \
             returning object_key",
        )
        .bind(id)
        .bind(sha.as_slice())
        .fetch_one(&self.db.admin)
        .await
        .unwrap();
        self.store.put_object(&key, bytes);
        let job: uuid::Uuid = sqlx::query_scalar(
            "insert into app.jobs (studio_id, kind, payload, idempotency_key, run_after, \
             max_attempts) values ($1, 'process_video', $2, $3, $4, 3) returning id",
        )
        .bind(self.s.id.as_uuid())
        .bind(serde_json::json!({ "file_id": id }))
        .bind(format!("process:{id}:1"))
        .bind(t0())
        .fetch_one(&self.db.admin)
        .await
        .unwrap();
        (FileId(id), JobId(job))
    }

    async fn file(&self, id: FileId) -> (String, Option<String>) {
        sqlx::query_as("select status, failure_code from app.files where id = $1")
            .bind(id.as_uuid())
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    async fn job(&self, id: JobId) -> JobState {
        let (status, attempts, run_after, lease, last_error): (
            String,
            i32,
            DateTime<Utc>,
            Option<uuid::Uuid>,
            Option<String>,
        ) = sqlx::query_as(
            "select status, attempts, run_after, lease_token, last_error from app.jobs \
             where id = $1",
        )
        .bind(id.as_uuid())
        .fetch_one(&self.db.admin)
        .await
        .unwrap();
        JobState {
            status,
            attempts,
            run_after,
            leased: lease.is_some(),
            last_error,
        }
    }

    async fn gc_keys(&self) -> Vec<String> {
        sqlx::query_scalar("select object_key from app.gc_queue order by object_key")
            .fetch_all(&self.db.admin)
            .await
            .unwrap()
    }
}

#[derive(Debug)]
struct JobState {
    status: String,
    attempts: i32,
    run_after: DateTime<Utc>,
    leased: bool,
    last_error: Option<String>,
}

const VIDEO_HEAD: &[u8] = b"\0\0\0\x18ftypisom\0\0\0\0isomavc1 the rest of a tiny mp4";

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn hash_mismatch_marks_corrupt(pool: PgPool) {
    let w = world(pool).await;
    let (file, job) = w.uploaded(VIDEO_HEAD, Some([0xAB; 32])).await;
    let report = w.runner(Behaviour::Produce, None).run_once().await.unwrap();
    assert!(
        matches!(
            report,
            Some(Report::Failed {
                code: "corrupt",
                ..
            })
        ),
        "{report:?}"
    );
    assert_eq!(
        w.file(file).await,
        ("corrupt".into(), Some("corrupt".into()))
    );
    let j = w.job(job).await;
    assert_eq!(j.status, "failed");
    assert!(!j.leased);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sniff_mismatch_is_type_mismatch(pool: PgPool) {
    let w = world(pool).await;
    let (file, job) = w.uploaded(b"%PDF-1.7 not a video at all", None).await;
    let report = w.runner(Behaviour::Produce, None).run_once().await.unwrap();
    assert!(
        matches!(
            report,
            Some(Report::Failed {
                code: "type_mismatch",
                ..
            })
        ),
        "{report:?}"
    );
    assert_eq!(
        w.file(file).await,
        ("failed".into(), Some("type_mismatch".into()))
    );
    assert_eq!(w.job(job).await.status, "failed");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn crash_mid_job_reruns_and_commits_once(pool: PgPool) {
    let w = world(pool).await;
    let (file, job) = w.uploaded(VIDEO_HEAD, None).await;

    // First run: processes and uploads its renditions, then "crashes" before the commit.
    let first = w.runner(Behaviour::Produce, None);
    let claimed = first.claim().await.unwrap().expect("a job");
    let ready = match first.execute(claimed).await.unwrap() {
        Step::Ready(r) => r,
        Step::Done(r) => panic!("expected renditions ready to commit, got {r:?}"),
    };
    let orphans = ready.rendition_keys();
    assert_eq!(orphans.len(), 2);
    for k in &orphans {
        assert!(w.store.object(k).is_some(), "uploaded before the commit");
    }
    drop(ready);
    drop(first);

    // The lease runs out; the reaper requeues the job and a second worker runs it.
    w.clock.set(t0() + Duration::minutes(10));
    assert_eq!(
        jobs::reap_expired(&w.worker, w.clock.now()).await.unwrap(),
        1
    );
    let second = w.runner(Behaviour::Produce, None);
    let report = second.run_once().await.unwrap();
    assert!(matches!(report, Some(Report::Committed)), "{report:?}");

    let current: Vec<(String, String)> = sqlx::query_as(
        "select kind, object_key from app.renditions \
         where file_id = $1 and superseded_at is null order by kind",
    )
    .bind(file.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        current.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
        ["poster", "video_720"],
        "exactly one current rendition per kind"
    );
    let all: i64 = sqlx::query_scalar("select count(*) from app.renditions where file_id = $1")
        .bind(file.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(all, 2, "the crashed run committed nothing");
    for (_, key) in &current {
        assert!(!orphans.contains(key));
        assert!(w.store.object(key).is_some());
    }
    // The crashed run's objects are queued for collection; the committed ones are not.
    let mut want = orphans.clone();
    want.sort();
    assert_eq!(w.gc_keys().await, want);
    assert_eq!(w.file(file).await.0, "ready");
    let j = w.job(job).await;
    assert_eq!((j.status.as_str(), j.attempts), ("succeeded", 1));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn insufficient_scratch_defers_without_attempt(pool: PgPool) {
    let w = world(pool).await;
    let (file, job) = w.uploaded(VIDEO_HEAD, None).await;
    // 1 GiB of scratch cannot hold `size × 2.5 + 2 GiB`.
    let report = w
        .runner(Behaviour::Produce, Some(1024 * 1024 * 1024))
        .run_once()
        .await
        .unwrap();
    assert!(matches!(report, Some(Report::Deferred)), "{report:?}");
    let j = w.job(job).await;
    assert_eq!(j.status, "queued");
    assert_eq!(j.attempts, 0);
    assert!(!j.leased);
    assert_eq!(j.run_after, t0() + Duration::minutes(5));
    assert_eq!(w.file(file).await.0, "uploaded", "not marked processing");
    // Nothing else is due before then.
    let again = w.runner(Behaviour::Produce, None).run_once().await.unwrap();
    assert!(again.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn sigterm_releases_lease(pool: PgPool) {
    let w = world(pool).await;
    let (_, job) = w.uploaded(VIDEO_HEAD, None).await;
    let entered = Arc::new(Notify::new());
    let shutdown = CancellationToken::new();
    let runner = w.runner_with(
        Behaviour::BlockUntilCancelled(entered.clone()),
        None,
        shutdown.clone(),
    );
    let task = tokio::spawn({
        let runner = runner.clone();
        async move { runner.run_once().await }
    });
    tokio::time::timeout(StdDuration::from_secs(30), entered.notified())
        .await
        .expect("the pipeline started");
    assert!(w.job(job).await.leased);
    shutdown.cancel();
    let report = tokio::time::timeout(StdDuration::from_secs(10), task)
        .await
        .expect("the runner stops promptly")
        .unwrap()
        .unwrap();
    assert!(matches!(report, Some(Report::Released)), "{report:?}");
    let j = w.job(job).await;
    assert_eq!(j.status, "queued");
    assert_eq!(j.attempts, 0, "a release is not an attempt");
    assert!(!j.leased);
    // A stopping runner claims nothing more.
    assert!(runner.run_once().await.unwrap().is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn last_error_has_no_presigned_query(pool: PgPool) {
    let w = world(pool).await;
    let (file, job) = w.uploaded(VIDEO_HEAD, None).await;
    let report = w
        .runner(
            Behaviour::FailTransient(
                "storage_unavailable",
                "GET https://s3.example/b/k?X-Amz-Credential=AKIAEXAMPLE&X-Amz-Signature=deadbeef \
                 failed with 503",
            ),
            None,
        )
        .run_once()
        .await
        .unwrap();
    assert!(
        matches!(
            report,
            Some(Report::Failed {
                code: "storage_unavailable",
                job: JobOutcome::Retrying { .. }
            })
        ),
        "{report:?}"
    );
    let j = w.job(job).await;
    assert_eq!((j.status.as_str(), j.attempts), ("queued", 1));
    let err = j.last_error.unwrap();
    assert!(err.starts_with("storage_unavailable"), "{err}");
    for secret in ["X-Amz", "AKIAEXAMPLE", "deadbeef"] {
        assert!(!err.contains(secret), "{err}");
    }
    // The file waits for the retry.
    assert_eq!(w.file(file).await.0, "processing");
}

#[test]
fn scratch_swept_on_start() {
    let shared = tempfile::tempdir().unwrap();
    let root = shared.path().join("general");
    let scratch = Scratch::new(&root, None).unwrap();
    // Leftovers of a run that died with the container.
    let old = scratch.job_dir(JobId::new()).unwrap();
    let left = old.path().to_path_buf();
    std::fs::write(left.join("source"), b"partial download").unwrap();
    std::mem::forget(old);
    std::fs::create_dir_all(left.parent().unwrap().join("stray/nested")).unwrap();
    // Files beside the job directories (the heartbeat file) are kept.
    std::fs::write(root.join(".heartbeat"), b"").unwrap();

    let removed = Scratch::new(&root, None).unwrap().sweep_on_start().unwrap();
    assert_eq!(removed, 2);
    assert!(!left.exists());
    assert!(root.join(".heartbeat").exists());

    // A job directory removes itself when dropped.
    let dir = scratch.job_dir(JobId::new()).unwrap();
    let path = dir.path().to_path_buf();
    std::fs::write(path.join("x"), b"x").unwrap();
    drop(dir);
    assert!(!Path::new(&path).exists());
}

#[cfg(unix)]
#[tokio::test]
async fn tool_timeout_kills_process_group() {
    use worker::tools::{self, ToolError, ToolRun};
    let dir = tempfile::tempdir().unwrap();
    let started = std::time::Instant::now();
    let got = tools::run(
        ToolRun {
            program: "sh",
            args: vec!["-c".into(), "sleep 600 & echo $! > child.pid; wait".into()],
            cwd: dir.path().to_path_buf(),
            timeout: StdDuration::from_secs(1),
            stderr_cap: 64 * 1024,
        },
        &CancellationToken::new(),
    )
    .await;
    assert!(matches!(got, Err(ToolError::Timeout { .. })), "{got:?}");
    assert!(started.elapsed() < StdDuration::from_secs(2));
    let pid: i32 = std::fs::read_to_string(dir.path().join("child.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // The grandchild in the same process group is gone (or a zombie waiting for init).
    let deadline = std::time::Instant::now() + StdDuration::from_secs(2);
    loop {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
        let alive = !stat.is_empty() && !stat.contains(") Z ");
        if !alive {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "orphan {pid} still running"
        );
        tokio::time::sleep(StdDuration::from_millis(50)).await;
    }
}
