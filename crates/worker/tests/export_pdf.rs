//! Plan 8 H3: decision-history PDFs through the runner, against the real queue (`xp_worker` on
//! a test database), the in-memory store and a stub of the render service's `POST /pdf`.
//!
//! The runner reads `RENDER_URL` and `RENDER_SECRET` from the environment, so the tests of this
//! binary take one lock while they set them.

// Each `#[sqlx::test]` runs on its own runtime; the std lock is held for the whole test on
// purpose, so no two tests of this binary see each other's render settings.
#![allow(clippy::await_holding_lock)]

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Duration, TimeZone, Utc};
use db::exports::{NewPdfExport, pdf_key, source_key};
use db::jobs::JobOutcome;
use db::roles::seed_builtin_roles;
use db::testing::{StudioFixture, TestDb};
use db::tx::with_user;
use domain::clock::{Clock, FixedClock};
use domain::ids::{ProjectId, UserId};
use domain::media::Pool;
use sqlx::PgPool;
use storage::{MemoryStore, ObjectStore};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use worker::pipelines::{JobCtx, Outcome, PipelineError, Processor};
use worker::runner::{Report, Runner, RunnerOptions};
use worker::scratch::Scratch;

static ENV: Mutex<()> = Mutex::new(());
const SECRET: &str = "test-render-secret-0123456789";
const HTML: &str = "<!doctype html><title>Decision history</title><p>Riya agreed</p>";

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 10, 0, 0).unwrap()
}

struct NoPipelines;

#[async_trait]
impl Processor for NoPipelines {
    async fn process(&self, _ctx: &JobCtx<'_>) -> Result<Outcome, PipelineError> {
        Err(PipelineError::Permanent(
            "unsupported_type",
            "not used".into(),
        ))
    }
}

struct World {
    db: TestDb,
    s: StudioFixture,
    lena: UserId,
    p1: ProjectId,
    store: Arc<MemoryStore>,
    runner: Runner,
    _scratch: tempfile::TempDir,
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let roles = {
        let mut conn = db.admin.acquire().await.unwrap();
        seed_builtin_roles(&mut conn, s.id).await.unwrap()
    };
    let lena = s.staff("Lena", "lena@xperie.nz", roles.lead).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let p1 = s.project(company, "KES-1", "Alpha").await.unwrap();
    let store = Arc::new(MemoryStore::new());
    let scratch = tempfile::tempdir().unwrap();
    let store_dyn: Arc<dyn ObjectStore> = store.clone();
    let clock: Arc<dyn Clock> = Arc::new(FixedClock::new(t0()));
    let runner = Runner::new(
        db.worker_pool().await.unwrap(),
        store_dyn,
        Arc::new(Scratch::new(&scratch.path().join("general"), None).unwrap()),
        clock,
        Arc::new(NoPipelines),
        RunnerOptions::for_pool(Pool::General, "test-worker"),
        CancellationToken::new(),
    );
    World {
        db,
        s,
        lena,
        p1,
        store,
        runner,
        _scratch: scratch,
    }
}

impl World {
    /// A queued export, as the API makes it: the row, its job and the HTML document.
    async fn export(&self) -> Uuid {
        let id = Uuid::now_v7();
        with_user(&self.db.app, self.lena, async |c| {
            db::exports::create_pdf(
                c,
                &NewPdfExport {
                    id,
                    studio: self.s.id,
                    project: self.p1,
                    requested_by: self.lena,
                    rows: 1,
                    fingerprint: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
                },
                t0(),
            )
            .await
        })
        .await
        .unwrap();
        self.store
            .put_object(&source_key(self.s.id, id), HTML.as_bytes());
        id
    }

    async fn export_state(&self, id: Uuid) -> (String, Option<String>, Option<i64>) {
        sqlx::query_as("select status, object_key, bytes from app.decision_exports where id = $1")
            .bind(id)
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }

    async fn job_state(&self, id: Uuid) -> (String, Option<String>) {
        sqlx::query_as("select status, last_error from app.jobs where idempotency_key = $1")
            .bind(format!("export:{id}"))
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }
}

/// A stub of the render service: answers every request with `status` and `body`, and sends what
/// it read (the request, and the document found at `html_path` at that moment) to the channel.
async fn stub(
    status: u16,
    body: &'static [u8],
) -> (
    String,
    tokio::sync::mpsc::UnboundedReceiver<(String, String)>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = sock.read(&mut buf).await.unwrap_or(0);
                seen.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&seen).to_string();
                if let Some(i) = text.find("\r\n\r\n") {
                    let len: usize = text[..i]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse().unwrap())
                        })
                        .unwrap_or(0);
                    if seen.len() >= i + 4 + len {
                        break;
                    }
                }
                if n == 0 {
                    break;
                }
            }
            let request = String::from_utf8_lossy(&seen).to_string();
            let json_at = request
                .find("\r\n\r\n")
                .map(|i| i + 4)
                .unwrap_or(request.len());
            let doc = serde_json::from_str::<serde_json::Value>(&request[json_at..])
                .ok()
                .and_then(|v| v["html_path"].as_str().map(str::to_string))
                .and_then(|p| std::fs::read_to_string(p).ok())
                .unwrap_or_default();
            let _ = tx.send((request, doc));
            let head = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/pdf\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(body).await;
            let _ = sock.shutdown().await;
        }
    });
    (format!("http://{addr}"), rx)
}

fn set_render_env(url: &str) {
    // SAFETY: every test of this binary holds `ENV` while it sets and reads these.
    unsafe {
        std::env::set_var("RENDER_URL", url);
        std::env::set_var("RENDER_SECRET", SECRET);
        std::env::remove_var("RENDER_SCRATCH_DIR");
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn export_pdf_happy_path(pool: PgPool) {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(pool).await;
    let (url, mut seen) = stub(200, b"%PDF-1.7 a printed export").await;
    set_render_env(&url);
    let id = w.export().await;

    let report = w.runner.run_once().await.unwrap().expect("a job ran");
    assert_eq!(report, Report::Committed);

    let (request, doc) = seen.recv().await.unwrap();
    assert!(request.starts_with("POST /pdf HTTP/1.1\r\n"), "{request}");
    assert!(request.contains(&format!("X-Render-Token: {SECRET}\r\n")));
    // The service gets a path to a copy of the document, never a URL.
    assert!(request.contains("\"html_path\""));
    assert!(!request.contains("http://") && !request.contains("https://"));
    assert_eq!(doc, HTML);

    let (status, key, bytes) = w.export_state(id).await;
    assert_eq!(status, "ready");
    assert_eq!(key.as_deref(), Some(pdf_key(w.s.id, id).as_str()));
    assert_eq!(bytes, Some(25));
    assert_eq!(
        w.store.object(&pdf_key(w.s.id, id)).unwrap(),
        b"%PDF-1.7 a printed export"
    );
    assert!(
        w.store.object(&source_key(w.s.id, id)).is_none(),
        "the HTML is deleted"
    );
    assert_eq!(w.job_state(id).await.0, "succeeded");
    // The PDF is queued for collection at the export's expiry.
    let due: DateTime<Utc> =
        sqlx::query_scalar("select not_before from app.gc_queue where object_key = $1")
            .bind(pdf_key(w.s.id, id))
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(due, t0() + Duration::hours(24));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn export_pdf_render_failure_marks_failed(pool: PgPool) {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(pool).await;
    let (url, _seen) = stub(500, b"{\"error\":\"render_failed\"}").await;
    set_render_env(&url);
    let id = w.export().await;

    // The first failure retries; the export keeps waiting.
    match w.runner.run_once().await.unwrap().expect("a job ran") {
        Report::Failed {
            code: "render_failed",
            job: JobOutcome::Retrying { .. },
        } => {}
        other => panic!("expected a retry, got {other:?}"),
    }
    assert_eq!(w.export_state(id).await.0, "queued");

    // The last attempt fails: the job is dead and the export failed (the page stops waiting).
    sqlx::query("update app.jobs set attempts = 2, run_after = $2 where idempotency_key = $1")
        .bind(format!("export:{id}"))
        .bind(t0())
        .execute(&w.db.admin)
        .await
        .unwrap();
    match w.runner.run_once().await.unwrap().expect("a job ran") {
        Report::Failed {
            job: JobOutcome::Dead,
            ..
        } => {}
        other => panic!("expected the dead letter, got {other:?}"),
    }
    let (status, key, _) = w.export_state(id).await;
    assert_eq!((status.as_str(), key), ("failed", None));
    assert!(w.store.object(&pdf_key(w.s.id, id)).is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn export_pdf_skips_a_finished_export_and_refuses_a_non_pdf(pool: PgPool) {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let w = world(pool).await;
    let (url, _seen) = stub(200, b"<html>not a pdf</html>").await;
    set_render_env(&url);
    let done = w.export().await;
    sqlx::query("update app.decision_exports set status = 'failed' where id = $1")
        .bind(done)
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(w.runner.run_once().await.unwrap(), Some(Report::Cancelled));
    assert_eq!(
        w.job_state(done).await,
        ("cancelled".to_string(), Some("export_finished".to_string()))
    );

    let id = w.export().await;
    match w.runner.run_once().await.unwrap().expect("a job ran") {
        Report::Failed { code, .. } => assert_eq!(code, "render_failed"),
        other => panic!("{other:?}"),
    }
    assert_eq!(w.export_state(id).await.0, "queued");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn export_sweep_queues_the_objects(pool: PgPool) {
    let w = world(pool).await;
    let id = w.export().await;
    let worker = w.db.worker_pool().await.unwrap();
    assert_eq!(
        worker::maintenance::sweep_exports(&worker, t0() + Duration::hours(1))
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        worker::maintenance::sweep_exports(&worker, t0() + Duration::hours(24))
            .await
            .unwrap(),
        2
    );
    let mut queued: Vec<String> =
        sqlx::query_scalar("select object_key from app.gc_queue order by object_key")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    queued.sort();
    assert_eq!(queued, vec![pdf_key(w.s.id, id), source_key(w.s.id, id)]);
}
