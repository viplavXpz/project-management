//! The Postgres job queue (migration 0016, `db::jobs`): idempotent enqueue, SKIP LOCKED claims,
//! leases and heartbeats, fencing tokens, backoff and the dead letter, and the row-level security
//! of `app.jobs` for `xp_app` (request side) and `xp_worker` (the media worker).

use std::collections::HashSet;
use std::time::Duration as StdDuration;

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::jobs::{self, Claimed, JobOutcome, NewJob};
use db::testing::{MemberStatus, TestDb};
use db::tx::with_user;
use domain::capability::{Cap, studio_offerable_caps};
use domain::ids::{JobId, ProjectId, StudioId, UserId};
use domain::media::{FailureClass, JobKind, backoff};
use domain::principal::{ProjectScope, Side};
use sqlx::PgPool;
use uuid::Uuid;

const LEASE: StdDuration = StdDuration::from_secs(120);

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 11, 30, 10, 0, 0).unwrap()
}

fn secs(n: i64) -> Duration {
    Duration::seconds(n)
}

struct World {
    db: TestDb,
    studio: StudioId,
    other_studio: StudioId,
    admin: UserId,
    riya: UserId,
    worker: PgPool,
    #[allow(dead_code)]
    project: ProjectId,
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let other = db.studio("Other studio").await.unwrap();
    let admin_role = s
        .role(
            Side::Studio,
            "Admin",
            Some(ProjectScope::All),
            &studio_offerable_caps(),
        )
        .await
        .unwrap();
    let client_role = s
        .role(Side::Client, "Client lead", None, &[Cap::ProjectView])
        .await
        .unwrap();
    let admin = s.staff("Asha", "asha@xperie.nz", admin_role).await.unwrap();
    let company = s.client_company("Kestrel").await.unwrap();
    let riya = s.client(company, "Riya", "riya@kestrel.com").await.unwrap();
    let project = s.project(company, "KES-001", "Launch film").await.unwrap();
    s.member(project, riya, Some(client_role), MemberStatus::Active)
        .await
        .unwrap();
    let worker = db.worker_pool().await.unwrap();
    World {
        studio: s.id,
        other_studio: other.id,
        db,
        admin,
        riya,
        worker,
        project,
    }
}

fn new_job(kind: JobKind, key: &str, priority: i16, run_after: DateTime<Utc>) -> NewJob<'_> {
    NewJob {
        kind,
        payload: serde_json::json!({ "file_id": key }),
        idempotency_key: key,
        priority,
        run_after,
    }
}

/// Enqueue a pipeline job as `user` over the real `xp_app` login.
async fn enqueue_as(
    w: &World,
    user: UserId,
    studio: StudioId,
    job: &NewJob<'_>,
) -> Result<JobId, sqlx::Error> {
    with_user(&w.db.app, user, async |c| {
        jobs::enqueue(c, studio, job, t0()).await
    })
    .await
}

async fn enqueue_image(w: &World, key: &str) -> JobId {
    enqueue_as(
        w,
        w.admin,
        w.studio,
        &new_job(JobKind::ProcessImage, key, 100, t0()),
    )
    .await
    .unwrap()
}

async fn claim_all(w: &World, now: DateTime<Utc>) -> Option<Claimed> {
    jobs::claim(&w.worker, &ALL_KINDS, "worker-a", LEASE, now)
        .await
        .unwrap()
}

const ALL_KINDS: [JobKind; 8] = [
    JobKind::ProcessVideo,
    JobKind::ProcessImage,
    JobKind::ProcessModel,
    JobKind::ProcessFinal,
    JobKind::ProcessBrief,
    JobKind::RenderModelPoster,
    JobKind::ExpireUploads,
    JobKind::GcObjects,
];

#[derive(Debug, sqlx::FromRow)]
struct Stored {
    status: String,
    attempts: i32,
    run_after: DateTime<Utc>,
    lease_token: Option<Uuid>,
    last_error: Option<String>,
    finished_at: Option<DateTime<Utc>>,
}

async fn stored(w: &World, id: JobId) -> Stored {
    sqlx::query_as(
        "select status, attempts, run_after, lease_token, last_error, finished_at \
         from app.jobs where id = $1",
    )
    .bind(id.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap()
}

fn assert_permission_denied<T: std::fmt::Debug>(res: Result<T, sqlx::Error>, what: &str) {
    match res {
        Err(sqlx::Error::Database(e)) => {
            assert_eq!(e.code().as_deref(), Some("42501"), "{what}: {e}");
        }
        other => panic!("{what}: expected permission denied, got {other:?}"),
    }
}

// ------------------------------------------------------------------------------------ enqueue

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn enqueue_is_idempotent_per_key(pool: PgPool) {
    let w = world(pool).await;
    let a = enqueue_image(&w, "process:f1:1").await;
    let again = enqueue_image(&w, "process:f1:1").await;
    assert_eq!(a, again, "same key, same job");
    let b = enqueue_image(&w, "process:f1:2").await;
    assert_ne!(a, b);

    // A client (brief upload) enqueues through the same path without being able to read jobs,
    // and still gets the existing id back on a repeat.
    let brief = new_job(JobKind::ProcessBrief, "process:b1:1", 100, t0());
    let c1 = enqueue_as(&w, w.riya, w.studio, &brief).await.unwrap();
    let c2 = enqueue_as(&w, w.riya, w.studio, &brief).await.unwrap();
    assert_eq!(c1, c2);

    let n: i64 = sqlx::query_scalar("select count(*) from app.jobs")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(n, 3);
    let (attempts, max_attempts, status): (i32, i32, String) =
        sqlx::query_as("select attempts, max_attempts, status from app.jobs where id = $1")
            .bind(a.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(attempts, 0);
    assert_eq!(max_attempts, JobKind::ProcessImage.max_attempts() as i32);
    assert_eq!(status, "queued");
}

// -------------------------------------------------------------------------------------- claims

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn skip_locked_claims_each_job_once(pool: PgPool) {
    let w = world(pool).await;
    for i in 0..20 {
        enqueue_image(&w, &format!("process:f{i}:1")).await;
    }
    let mut handles = Vec::new();
    for n in 0..8 {
        let worker = w.worker.clone();
        handles.push(tokio::spawn(async move {
            let owner = format!("worker-{n}");
            let mut got = Vec::new();
            while let Some(c) = jobs::claim(&worker, &ALL_KINDS, &owner, LEASE, t0())
                .await
                .unwrap()
            {
                got.push((c.id, c.lease_token));
            }
            got
        }));
    }
    let mut all = Vec::new();
    for h in handles {
        all.extend(h.await.unwrap());
    }
    assert_eq!(all.len(), 20, "every job claimed exactly once in total");
    let ids: HashSet<JobId> = all.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids.len(), 20, "no job claimed twice");
    let tokens: HashSet<Uuid> = all.iter().map(|(_, t)| *t).collect();
    assert_eq!(tokens.len(), 20, "every claim has its own lease token");
    let running: i64 = sqlx::query_scalar("select count(*) from app.jobs where status = 'running'")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(running, 20);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn claim_respects_kinds_priority_and_run_after(pool: PgPool) {
    let w = world(pool).await;
    let enq = async |kind, key: &str, priority, run_after| {
        enqueue_as(
            &w,
            w.admin,
            w.studio,
            &new_job(kind, key, priority, run_after),
        )
        .await
        .unwrap()
    };
    let img_now = enq(JobKind::ProcessImage, "img-now", 100, t0()).await;
    let img_earlier = enq(JobKind::ProcessImage, "img-earlier", 100, t0() - secs(60)).await;
    let img_urgent_later = enq(JobKind::ProcessImage, "img-later", 10, t0() + secs(3600)).await;
    let video = enq(JobKind::ProcessVideo, "video", 50, t0()).await;
    let img_low = enq(JobKind::ProcessImage, "img-low", 200, t0() - secs(600)).await;

    let images = [JobKind::ProcessImage];
    let next = async |now| {
        jobs::claim(&w.worker, &images, "w", LEASE, now)
            .await
            .unwrap()
            .map(|c| c.id)
    };
    // Priority first (lower runs first), then the earliest run_after; future jobs wait.
    assert_eq!(next(t0()).await, Some(img_earlier));
    assert_eq!(next(t0()).await, Some(img_now));
    assert_eq!(next(t0()).await, Some(img_low));
    assert_eq!(
        next(t0()).await,
        None,
        "the video is another kind, img-later not due"
    );
    assert_eq!(next(t0() + secs(3600)).await, Some(img_urgent_later));

    let c = jobs::claim(&w.worker, &[JobKind::ProcessVideo], "v", LEASE, t0())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(c.id, video);
    assert_eq!(c.kind, JobKind::ProcessVideo);
    assert_eq!(c.attempt, 1);
    assert_eq!(c.payload, serde_json::json!({ "file_id": "video" }));
    assert!(
        jobs::claim(&w.worker, &[], "none", LEASE, t0() + secs(7200))
            .await
            .unwrap()
            .is_none(),
        "no kinds, no claim"
    );
}

/// Small-server ageing: a job gains 10 priority points for every hour it has been due, so a
/// busy general pool cannot starve a 3D model behind a stream of quicker jobs for ever.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn an_old_job_beats_a_newer_quicker_one_after_enough_hours(pool: PgPool) {
    let w = world(pool).await;
    let kinds = [JobKind::ProcessModel, JobKind::ProcessFinal];
    let hour = |h: i64| t0() + secs(3600 * h);
    let model = enqueue_as(
        &w,
        w.admin,
        w.studio,
        &new_job(JobKind::ProcessModel, "model", 110, t0()),
    )
    .await
    .unwrap();
    let final1 = enqueue_as(
        &w,
        w.admin,
        w.studio,
        &new_job(JobKind::ProcessFinal, "final-1", 80, hour(2)),
    )
    .await
    .unwrap();
    let final2 = enqueue_as(
        &w,
        w.admin,
        w.studio,
        &new_job(JobKind::ProcessFinal, "final-2", 80, hour(4)),
    )
    .await
    .unwrap();
    // After 2 hours the model is worth 90: the final (80, just due) still goes first.
    let first = jobs::claim(&w.worker, &kinds, "w", LEASE, hour(2))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(first.id, final1);
    // After 4 hours it is worth 70: it now beats a new final.
    let second = jobs::claim(&w.worker, &kinds, "w", LEASE, hour(4))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(second.id, model);
    let third = jobs::claim(&w.worker, &kinds, "w", LEASE, hour(4))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(third.id, final2);
}

// ----------------------------------------------------------------------- leases and fencing

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn heartbeat_extends_lease(pool: PgPool) {
    let w = world(pool).await;
    let id = enqueue_image(&w, "process:f1:1").await;
    let c = claim_all(&w, t0()).await.unwrap();
    assert_eq!(c.id, id);

    assert!(
        jobs::heartbeat(&w.worker, id, c.lease_token, LEASE, t0() + secs(100))
            .await
            .unwrap()
    );
    // The lease now ends at t0 + 220 s: not reaped at 150 s, reaped after 220 s.
    assert_eq!(
        jobs::reap_expired(&w.worker, t0() + secs(150))
            .await
            .unwrap(),
        0
    );
    assert_eq!(stored(&w, id).await.status, "running");
    assert!(
        !jobs::heartbeat(&w.worker, id, Uuid::now_v7(), LEASE, t0() + secs(150))
            .await
            .unwrap(),
        "a foreign token cannot extend the lease"
    );
    assert_eq!(
        jobs::reap_expired(&w.worker, t0() + secs(221))
            .await
            .unwrap(),
        1
    );
    let s = stored(&w, id).await;
    assert_eq!(s.status, "queued");
    assert_eq!(s.attempts, 1, "a lost lease counts as an attempt");
    assert_eq!(s.lease_token, None);
    assert!(
        !jobs::heartbeat(&w.worker, id, c.lease_token, LEASE, t0() + secs(222))
            .await
            .unwrap(),
        "after the reap the old lease is gone"
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn stale_lease_cannot_commit(pool: PgPool) {
    let w = world(pool).await;
    let id = enqueue_image(&w, "process:f1:1").await;
    let first = claim_all(&w, t0()).await.unwrap();
    assert_eq!(
        jobs::reap_expired(&w.worker, t0() + secs(121))
            .await
            .unwrap(),
        1
    );
    let second = claim_all(&w, t0() + secs(122)).await.unwrap();
    assert_eq!(second.id, id);
    assert_eq!(second.attempt, 2);
    assert_ne!(second.lease_token, first.lease_token);

    // The stale worker: fencing refuses every write.
    let mut tx = w.worker.begin().await.unwrap();
    assert!(
        !jobs::lock_fenced(&mut tx, id, first.lease_token)
            .await
            .unwrap()
    );
    assert!(
        !jobs::succeed(&mut tx, id, first.lease_token, t0() + secs(130))
            .await
            .unwrap()
    );
    tx.rollback().await.unwrap();
    let outcome = jobs::fail(
        &w.worker,
        id,
        first.lease_token,
        "processing_failed",
        "late",
        FailureClass::Transient,
        t0() + secs(130),
        0.5,
    )
    .await
    .unwrap();
    assert_eq!(outcome, JobOutcome::LeaseLost);
    assert_eq!(stored(&w, id).await.status, "running");

    // The current holder commits.
    let mut tx = w.worker.begin().await.unwrap();
    assert!(
        jobs::lock_fenced(&mut tx, id, second.lease_token)
            .await
            .unwrap()
    );
    assert!(
        jobs::succeed(&mut tx, id, second.lease_token, t0() + secs(140))
            .await
            .unwrap()
    );
    tx.commit().await.unwrap();
    let s = stored(&w, id).await;
    assert_eq!(s.status, "succeeded");
    assert_eq!(s.finished_at, Some(t0() + secs(140)));
    assert_eq!(s.lease_token, None);
    assert!(claim_all(&w, t0() + secs(200)).await.is_none());
}

// ------------------------------------------------------------------------- failures, retries

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn transient_failures_back_off_then_dead(pool: PgPool) {
    let w = world(pool).await;
    let id = enqueue_image(&w, "process:f1:1").await;
    let max = JobKind::ProcessImage.max_attempts();
    let mut now = t0();
    for attempt in 1..=max {
        let c = claim_all(&w, now).await.unwrap();
        assert_eq!(c.attempt, attempt as i32);
        let outcome = jobs::fail(
            &w.worker,
            id,
            c.lease_token,
            "storage_unavailable",
            "GET https://s3.example/obj?X-Amz-Signature=abc123&X-Amz-Credential=key failed",
            FailureClass::Transient,
            now,
            0.25,
        )
        .await
        .unwrap();
        if attempt < max {
            let expected = now + Duration::from_std(backoff(attempt, 0.25)).unwrap();
            assert_eq!(
                outcome,
                JobOutcome::Retrying {
                    run_after: expected
                }
            );
            let s = stored(&w, id).await;
            assert_eq!(s.status, "queued");
            assert_eq!(s.attempts, attempt as i32);
            assert_eq!(s.run_after, expected);
            assert!(
                claim_all(&w, expected - secs(1)).await.is_none(),
                "not before the backoff"
            );
            now = expected;
        } else {
            assert_eq!(outcome, JobOutcome::Dead);
        }
    }
    let s = stored(&w, id).await;
    assert_eq!(s.status, "dead");
    assert_eq!(s.attempts, max as i32);
    assert_eq!(s.finished_at, Some(now));
    assert_eq!(s.lease_token, None);
    let err = s.last_error.unwrap();
    assert!(err.starts_with("storage_unavailable"), "{err}");
    assert!(
        !err.contains("abc123") && !err.contains("X-Amz"),
        "scrubbed: {err}"
    );
    assert!(claim_all(&w, now + secs(86_400)).await.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn permanent_failure_stops_immediately(pool: PgPool) {
    let w = world(pool).await;
    let id = enqueue_image(&w, "process:f1:1").await;
    let c = claim_all(&w, t0()).await.unwrap();
    let long = "x".repeat(10_000);
    let outcome = jobs::fail(
        &w.worker,
        id,
        c.lease_token,
        "corrupt",
        &long,
        FailureClass::Permanent,
        t0() + secs(5),
        0.5,
    )
    .await
    .unwrap();
    assert_eq!(outcome, JobOutcome::Failed);
    let s = stored(&w, id).await;
    assert_eq!(s.status, "failed");
    assert_eq!(s.attempts, 1);
    assert_eq!(s.finished_at, Some(t0() + secs(5)));
    let err = s.last_error.unwrap();
    assert!(err.starts_with("corrupt"));
    assert!(
        err.len() <= 2048 + "corrupt: ".len(),
        "detail capped: {}",
        err.len()
    );
    assert!(claim_all(&w, t0() + secs(86_400)).await.is_none());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn release_and_defer_do_not_count_attempts(pool: PgPool) {
    let w = world(pool).await;
    let id = enqueue_image(&w, "process:f1:1").await;

    let c = claim_all(&w, t0()).await.unwrap();
    jobs::release(&w.worker, id, c.lease_token, t0() + secs(10))
        .await
        .unwrap();
    let s = stored(&w, id).await;
    assert_eq!((s.status.as_str(), s.attempts), ("queued", 0));
    assert_eq!(s.run_after, t0() + secs(10));
    assert_eq!(s.lease_token, None);

    let c = claim_all(&w, t0() + secs(10)).await.unwrap();
    assert_eq!(c.attempt, 1, "a released run was not an attempt");
    jobs::defer(
        &w.worker,
        id,
        c.lease_token,
        StdDuration::from_secs(300),
        t0() + secs(20),
    )
    .await
    .unwrap();
    let s = stored(&w, id).await;
    assert_eq!((s.status.as_str(), s.attempts), ("queued", 0));
    assert_eq!(s.run_after, t0() + secs(320));
    assert!(claim_all(&w, t0() + secs(319)).await.is_none());
    let c = claim_all(&w, t0() + secs(320)).await.unwrap();
    assert_eq!(c.attempt, 1);

    // A stale token releases or defers nothing.
    jobs::release(&w.worker, id, Uuid::now_v7(), t0() + secs(330))
        .await
        .unwrap();
    assert_eq!(stored(&w, id).await.status, "running");
}

// ------------------------------------------------------------------------------ admin replay

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn replay_resets_dead_job(pool: PgPool) {
    let w = world(pool).await;
    let id = enqueue_as(
        &w,
        w.admin,
        w.studio,
        &new_job(JobKind::ProcessVideo, "process:v1:1", 100, t0()),
    )
    .await
    .unwrap();
    let queued = enqueue_image(&w, "process:f2:1").await;
    let mut now = t0();
    loop {
        let c = jobs::claim(&w.worker, &[JobKind::ProcessVideo], "v", LEASE, now)
            .await
            .unwrap()
            .unwrap();
        match jobs::fail(
            &w.worker,
            id,
            c.lease_token,
            "processing_failed",
            "ffmpeg exited 1",
            FailureClass::Transient,
            now,
            0.0,
        )
        .await
        .unwrap()
        {
            JobOutcome::Retrying { run_after } => now = run_after,
            JobOutcome::Dead => break,
            other => panic!("unexpected {other:?}"),
        }
    }

    let dead = with_user(&w.db.app, w.admin, async |c| {
        jobs::list_for_admin(c, &["dead"], 50).await
    })
    .await
    .unwrap();
    assert_eq!(dead.len(), 1);
    assert_eq!(dead[0].id, id);
    assert_eq!(dead[0].kind, JobKind::ProcessVideo);
    assert_eq!(dead[0].status, "dead");
    assert!(
        dead[0]
            .last_error
            .as_deref()
            .unwrap()
            .starts_with("processing_failed")
    );

    // A client can neither list nor replay.
    let seen = with_user(&w.db.app, w.riya, async |c| {
        jobs::list_for_admin(c, &["dead", "queued"], 50).await
    })
    .await
    .unwrap();
    assert!(seen.is_empty());
    let replayed = with_user(&w.db.app, w.riya, async |c| jobs::replay(c, id, now).await)
        .await
        .unwrap();
    assert!(!replayed);

    let later = now + secs(60);
    let replayed = with_user(&w.db.app, w.admin, async |c| {
        jobs::replay(c, id, later).await
    })
    .await
    .unwrap();
    assert!(replayed);
    let s = stored(&w, id).await;
    assert_eq!((s.status.as_str(), s.attempts), ("queued", 0));
    assert_eq!(s.run_after, later);
    // Only dead or failed jobs replay.
    for target in [id, queued] {
        let again = with_user(&w.db.app, w.admin, async |c| {
            jobs::replay(c, target, later).await
        })
        .await
        .unwrap();
        assert!(!again);
    }
    let c = jobs::claim(&w.worker, &[JobKind::ProcessVideo], "v", LEASE, later)
        .await
        .unwrap()
        .unwrap();
    assert_eq!((c.id, c.attempt), (id, 1));
    assert_eq!(stored(&w, id).await.finished_at, None);
}

// ------------------------------------------------------------------------- row-level security

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn app_cannot_insert_maintenance_kinds_or_other_studio(pool: PgPool) {
    let w = world(pool).await;
    for kind in [
        JobKind::GcObjects,
        JobKind::ExpireUploads,
        JobKind::RenderModelPoster,
    ] {
        let res = enqueue_as(&w, w.admin, w.studio, &new_job(kind, "m", 100, t0())).await;
        assert_permission_denied(res, kind.key());
    }
    let res = enqueue_as(
        &w,
        w.admin,
        w.other_studio,
        &new_job(JobKind::ProcessImage, "x", 100, t0()),
    )
    .await;
    assert_permission_denied(res, "other studio");
    let res = enqueue_as(
        &w,
        w.riya,
        w.other_studio,
        &new_job(JobKind::ProcessBrief, "x", 100, t0()),
    )
    .await;
    assert_permission_denied(res, "client into other studio");
    // Without a user context nothing can be enqueued.
    let mut conn = w.db.app.acquire().await.unwrap();
    let res = jobs::enqueue(
        &mut conn,
        w.studio,
        &new_job(JobKind::ProcessImage, "x", 100, t0()),
        t0(),
    )
    .await;
    assert_permission_denied(res, "no context");
    drop(conn);

    // xp_app may change only the replay columns.
    let id = enqueue_image(&w, "process:f1:1").await;
    for stmt in [
        "update app.jobs set lease_token = gen_random_uuid() where id = $1",
        "update app.jobs set kind = 'gc_objects' where id = $1",
        "update app.jobs set payload = '{}' where id = $1",
        "delete from app.jobs where id = $1",
    ] {
        let res = with_user(&w.db.app, w.admin, async |c| {
            sqlx::query(stmt)
                .bind(id.as_uuid())
                .execute(c)
                .await
                .map(|r| r.rows_affected())
        })
        .await;
        assert_permission_denied(res, stmt);
    }

    // The worker enqueues maintenance kinds, never pipeline kinds.
    let mut wc = w.worker.acquire().await.unwrap();
    let gc = jobs::enqueue(
        &mut wc,
        w.studio,
        &new_job(JobKind::GcObjects, "gc:2026-11-30", 200, t0()),
        t0(),
    )
    .await
    .unwrap();
    let gc_again = jobs::enqueue(
        &mut wc,
        w.studio,
        &new_job(JobKind::GcObjects, "gc:2026-11-30", 200, t0()),
        t0(),
    )
    .await
    .unwrap();
    assert_eq!(gc, gc_again);
    let res = jobs::enqueue(
        &mut wc,
        w.studio,
        &new_job(JobKind::ProcessImage, "forged", 100, t0()),
        t0(),
    )
    .await;
    assert_permission_denied(res, "worker inserting a pipeline job");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_cannot_select_jobs(pool: PgPool) {
    let w = world(pool).await;
    enqueue_image(&w, "process:f1:1").await;
    let brief = new_job(JobKind::ProcessBrief, "process:b1:1", 100, t0());
    enqueue_as(&w, w.riya, w.studio, &brief).await.unwrap();
    let count = async |user| {
        with_user(&w.db.app, user, async |c| {
            sqlx::query_scalar::<_, i64>("select count(*) from app.jobs")
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    };
    assert_eq!(count(w.admin).await, 2);
    assert_eq!(
        count(w.riya).await,
        0,
        "not even the client's own brief job"
    );
    let none: i64 = sqlx::query_scalar("select count(*) from app.jobs")
        .fetch_one(&w.db.app)
        .await
        .unwrap();
    assert_eq!(none, 0, "no context, no rows");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn worker_role_cannot_read_users_or_sessions(pool: PgPool) {
    let w = world(pool).await;
    for table in [
        "users",
        "sessions",
        "otp_challenges",
        "studio_memberships",
        "roles",
        "invitations",
        "audit_events",
        "milestones",
        "tasks",
    ] {
        let sql = format!("select count(*) from app.{table}");
        let res: Result<i64, _> = sqlx::query_scalar(&sql).fetch_one(&w.worker).await;
        assert_permission_denied(res, table);
    }
    // ...but it sees every job (no user context is involved).
    enqueue_image(&w, "process:f1:1").await;
    let n: i64 = sqlx::query_scalar("select count(*) from app.jobs")
        .fetch_one(&w.worker)
        .await
        .unwrap();
    assert_eq!(n, 1);
    let (superuser, bypass): (bool, bool) =
        sqlx::query_as("select rolsuper, rolbypassrls from pg_roles where rolname = current_user")
            .fetch_one(&w.worker)
            .await
            .unwrap();
    assert!(!superuser && !bypass);
}

/// Manual check (documented): on a cluster without the role, `sqlx migrate run` stops at 0016
/// with the message below. Automated here by reading the guard, since the shared dev cluster
/// must keep the role.
#[test]
fn migration_refuses_without_worker_role() {
    let sql = include_str!("../../migrations/0016_jobs.sql");
    let guard = sql
        .find("from pg_roles where rolname = 'xp_worker'")
        .expect("existence guard on pg_roles");
    let raise = sql.find("raise exception").expect("guard raises");
    assert!(raise > guard, "the guard raises when the role is missing");
    assert!(sql.contains("run scripts/dev-db.ps1 or deploy/roles/add-worker-role.sql"));
    let first_create = sql.find("create table").expect("creates app.jobs");
    assert!(
        guard < first_create,
        "the guard runs before anything is created"
    );
}
