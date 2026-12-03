//! Plan 4 Slice C: snapshot and poster jobs through the runner against the real queue
//! (`xp_worker` on a test database) and the in-memory store. The render service is not running
//! here: these tests cover what must happen without it (nothing is rendered for a draft; a down
//! renderer retries and never fails the file).

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Duration, TimeZone, Utc};
use db::jobs::JobOutcome;
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion, StudioFixture, TestDb};
use domain::clock::{Clock, FixedClock};
use domain::ids::UserId;
use domain::media::Pool;
use domain::planning::MilestoneKind;
use sqlx::PgPool;
use storage::{MemoryStore, ObjectStore};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use worker::pipelines::{JobCtx, Outcome, PipelineError, Processor};
use worker::runner::{Report, Runner, RunnerOptions};
use worker::scratch::Scratch;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 10, 0, 0).unwrap()
}

/// File pipelines are not part of these tests.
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
    riya: UserId,
    model_file: Uuid,
    model_item: Uuid,
    glb_web: Uuid,
    round: Uuid,
    runner: Arc<Runner>,
    _scratch: tempfile::TempDir,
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
    let slot = s.slot(ms, 0, "Bottle", lead).await.unwrap();
    let mut model = NewFile::ready(p1, "review", "bottle.glb", lead);
    model.media_kind = "model";
    model.source_format = "glb";
    model.content_type = "model/gltf-binary";
    let model_file = s.file(model).await.unwrap();
    let glb_web = s.rendition(model_file, "glb_web").await.unwrap();
    let v = s
        .version(NewVersion {
            shared_as: Some(1),
            items: &[(slot, model_file)],
            ..NewVersion::internal(ms, 1, lead)
        })
        .await
        .unwrap();
    let model_item: Uuid =
        sqlx::query_scalar("select id from app.version_items where version_id = $1")
            .bind(v)
            .fetch_one(&db.admin)
            .await
            .unwrap();
    let round = s.round(v, 1, riya, false, None).await.unwrap();

    let store = Arc::new(MemoryStore::new());
    let key: String = sqlx::query_scalar("select object_key from app.renditions where id = $1")
        .bind(glb_web)
        .fetch_one(&db.admin)
        .await
        .unwrap();
    store.put_object(&key, b"glTF not really");
    let scratch = tempfile::tempdir().unwrap();
    let store_dyn: Arc<dyn ObjectStore> = store;
    let clock: Arc<dyn Clock> = Arc::new(FixedClock::new(t0()));
    let runner = Arc::new(Runner::new(
        db.worker_pool().await.unwrap(),
        store_dyn,
        Arc::new(Scratch::new(&scratch.path().join("general"), None).unwrap()),
        clock,
        Arc::new(NoPipelines),
        RunnerOptions::for_pool(Pool::General, "test-worker"),
        CancellationToken::new(),
    ));
    World {
        db,
        s,
        riya,
        model_file,
        model_item,
        glb_web,
        round,
        runner,
        _scratch: scratch,
    }
}

impl World {
    async fn pin(&self, comment: Uuid) {
        let pin = serde_json::json!({
            "rendition_id": self.glb_web, "mesh_path": "Bottle", "face_index": 1,
            "local_point": [0, 0, 0], "normal": [0, 1, 0], "eye": [0, 1, 3], "target": [0, 0, 0],
            "fov": 40, "render_mode": "shaded", "lighting": "studio", "exposure": 1,
            "approximate": false
        });
        sqlx::query("update app.comments set anchor_kind = 'pin', pin = $2, frame_index = null, fps_num = null, fps_den = null where id = $1")
            .bind(comment)
            .bind(pin)
            .execute(&self.db.admin)
            .await
            .unwrap();
    }

    async fn job(&self, kind: &str, payload: serde_json::Value, key: &str) -> Uuid {
        sqlx::query_scalar(
            "insert into app.jobs (studio_id, kind, payload, idempotency_key, run_after, \
             max_attempts) values ($1, $2, $3, $4, $5, 3) returning id",
        )
        .bind(self.s.id.as_uuid())
        .bind(kind)
        .bind(payload)
        .bind(key)
        .bind(t0())
        .fetch_one(&self.db.admin)
        .await
        .unwrap()
    }

    async fn job_status(&self, id: Uuid) -> (String, Option<String>) {
        sqlx::query_as("select status, last_error from app.jobs where id = $1")
            .bind(id)
            .fetch_one(&self.db.admin)
            .await
            .unwrap()
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn draft_is_never_snapshotted(pool: PgPool) {
    let w = world(pool).await;
    let draft =
        w.s.comment(NewComment::draft(w.model_item, w.riya))
            .await
            .unwrap();
    w.pin(draft).await;
    // A job queued for a draft by mistake: cancelled, nothing rendered, nothing stored.
    let job = w
        .job(
            "comment_snapshot",
            serde_json::json!({"comment_id": draft}),
            "snapshot:draft",
        )
        .await;
    let report = w.runner.run_once().await.unwrap().expect("a job ran");
    assert_eq!(report, Report::FileDeleted);
    let (status, why) = w.job_status(job).await;
    assert_eq!(status, "cancelled");
    assert_eq!(why.as_deref(), Some("comment_not_snapshotable"));
    let n: i64 = sqlx::query_scalar("select count(*) from app.comment_snapshots")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn renderer_down_retries_and_never_fails_the_file(pool: PgPool) {
    let w = world(pool).await;
    let sent =
        w.s.comment(NewComment::sent(w.model_item, w.riya, w.round, 1))
            .await
            .unwrap();
    w.pin(sent).await;
    let job = w
        .job(
            "comment_snapshot",
            serde_json::json!({"comment_id": sent}),
            "snapshot:sent",
        )
        .await;
    // `RENDER_URL` is unset in the test run: `http://render:8090` does not resolve here.
    let report = w.runner.run_once().await.unwrap().expect("a job ran");
    match report {
        Report::Failed {
            code,
            job: JobOutcome::Retrying { .. },
        } => {
            assert!(code == "renderer_down" || code == "render_failed", "{code}");
        }
        other => panic!("expected a retry, got {other:?}"),
    }
    let (status, _) = w.job_status(job).await;
    assert_eq!(status, "queued", "back in the queue with a backoff");
    // The model file is untouched.
    let (fstatus, flags): (String, Vec<String>) =
        sqlx::query_as("select status, flags from app.files where id = $1")
            .bind(w.model_file)
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(fstatus, "ready");
    assert!(flags.is_empty(), "{flags:?}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn dead_poster_job_does_not_flag_the_ready_file(pool: PgPool) {
    let w = world(pool).await;
    let job = w
        .job(
            "render_model_poster",
            serde_json::json!({"file_id": w.model_file}),
            "poster:x:1",
        )
        .await;
    sqlx::query("update app.jobs set status = 'dead', finished_at = $2 where id = $1")
        .bind(job)
        .bind(t0() + Duration::hours(1))
        .execute(&w.db.admin)
        .await
        .unwrap();
    let pool = w.db.worker_pool().await.unwrap();
    let changed = db::worker_side::fail_stranded_files(&pool).await.unwrap();
    assert_eq!(
        changed, 0,
        "a poster that could not be drawn is not a failed re-process"
    );
    let flags: Vec<String> = sqlx::query_scalar("select flags from app.files where id = $1")
        .bind(w.model_file)
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert!(flags.is_empty());
}

/// Small-server M7: the render service's limit, the worker's waits and the jobs' limits move
/// together. 180 s in the service, 195 s of waiting, and every job that waits has more than that.
#[test]
fn render_limits_agree_and_the_jobs_outlast_them() {
    use domain::media::{JobKind, SourceFormat, tool_timeout};
    use std::time::Duration;
    let mjs = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../deploy/render/render.mjs"
    ))
    .unwrap();
    assert!(
        mjs.contains("const REQUEST_LIMIT_MS = 180_000;"),
        "the render service's limit"
    );
    // Every page navigation waits as long as the request may take (Playwright's own default is
    // 30 s, which a slow CPU can miss while the 180 s request is still fine).
    let gotos: Vec<&str> = mjs
        .match_indices("page.goto(")
        .map(|(i, _)| &mjs[i..])
        .collect();
    assert_eq!(gotos.len(), 2, "printPdf and render navigate once each");
    for g in gotos {
        let call = &g[..g.find(");").unwrap()];
        assert!(call.contains("timeout: REQUEST_LIMIT_MS"), "{call}");
    }
    assert_eq!(
        worker::pipelines::model_render::RENDER_TIMEOUT,
        Duration::from_secs(195)
    );
    assert_eq!(
        worker::pipelines::export_pdf::PDF_TIMEOUT,
        Duration::from_secs(195)
    );
    for kind in [
        JobKind::CommentSnapshot,
        JobKind::DecisionExportPdf,
        JobKind::RenderModelPoster,
    ] {
        assert!(
            tool_timeout(kind, SourceFormat::Other, 0, None) > Duration::from_secs(195) * 2,
            "{kind:?} outlasts one wait with time to fetch and upload"
        );
    }
}
