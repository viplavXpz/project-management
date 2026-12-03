//! Plan 8 H5 (D15): an Admin deletes, and may restore, an archived project's media.

use chrono::{DateTime, Duration, TimeZone, Utc};
use db::privacy::{MediaOutcome, delete_project_media, media_status, restore_project_media};
use db::roles::{BuiltinRoles, seed_builtin_roles};
use db::testing::{MemberStatus, NewFile, StudioFixture, TestDb};
use db::tx::with_user;
use domain::ids::{ProjectId, UserId};
use sqlx::PgPool;
use uuid::Uuid;

fn t0() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 2, 6, 0, 0).single().unwrap()
}

struct World {
    db: TestDb,
    s: StudioFixture,
    #[allow(dead_code)]
    roles: BuiltinRoles,
    admin: UserId,
    lead: UserId,
    project: ProjectId,
    other: ProjectId,
    /// review, final, brief, and one deleted before.
    files: Vec<Uuid>,
    earlier_deleted: Uuid,
    other_file: Uuid,
}

async fn world(pool: PgPool) -> World {
    let db = TestDb::new(pool).await.unwrap();
    let s = db.studio("Xperienz").await.unwrap();
    let mut conn = db.admin.acquire().await.unwrap();
    let roles = seed_builtin_roles(&mut conn, s.id).await.unwrap();
    drop(conn);
    let admin = s
        .staff("Asha", "asha@xperie.nz", roles.admin)
        .await
        .unwrap();
    let lead = s.staff("Lena", "lena@xperie.nz", roles.lead).await.unwrap();
    let company = s.client_company("Lumen").await.unwrap();
    let client = s.client(company, "Ravi", "ravi@lumen.in").await.unwrap();
    let project = s.project(company, "LUM-1", "Lobby").await.unwrap();
    let other = s.project(company, "LUM-2", "Tower").await.unwrap();
    s.member(
        project,
        client,
        Some(roles.client_lead),
        MemberStatus::Active,
    )
    .await
    .unwrap();
    let mut files = Vec::new();
    for (purpose, name) in [("review", "a.mp4"), ("final", "b.mp4"), ("brief", "c.pdf")] {
        let f = s
            .file(NewFile::ready(project, purpose, name, lead))
            .await
            .unwrap();
        s.rendition(
            f,
            if purpose == "brief" {
                "image_thumb"
            } else {
                "video_720"
            },
        )
        .await
        .unwrap();
        files.push(f);
    }
    let earlier_deleted = s
        .file(NewFile {
            deleted_at: Some(t0() - Duration::days(2)),
            ..NewFile::ready(project, "review", "old.mp4", lead)
        })
        .await
        .unwrap();
    let other_file = s
        .file(NewFile::ready(other, "review", "x.mp4", lead))
        .await
        .unwrap();
    World {
        db,
        s,
        roles,
        admin,
        lead,
        project,
        other,
        files,
        earlier_deleted,
        other_file,
    }
}

async fn archive(w: &World, p: ProjectId) {
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(p.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
}

async fn del(w: &World, by: UserId, p: ProjectId, now: DateTime<Utc>) -> MediaOutcome {
    with_user(&w.db.app, by, async |c| {
        delete_project_media(c, p, by, now).await
    })
    .await
    .unwrap()
}

async fn restore(w: &World, by: UserId, p: ProjectId, now: DateTime<Utc>) -> MediaOutcome {
    with_user(&w.db.app, by, async |c| {
        restore_project_media(c, p, by, now).await
    })
    .await
    .unwrap()
}

async fn live(w: &World, ids: &[Uuid]) -> Vec<bool> {
    let mut out = Vec::new();
    for id in ids {
        let alive: bool =
            sqlx::query_scalar("select deleted_at is null from app.files where id = $1")
                .bind(id)
                .fetch_one(&w.db.admin)
                .await
                .unwrap();
        out.push(alive);
    }
    out
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delete_needs_archived(pool: PgPool) {
    let w = world(pool).await;
    assert_eq!(
        del(&w, w.admin, w.project, t0()).await,
        MediaOutcome::Refused("project_not_archived")
    );
    assert_eq!(live(&w, &w.files).await, vec![true, true, true]);
    // An unknown project is not found.
    assert_eq!(
        del(&w, w.admin, ProjectId(Uuid::now_v7()), t0()).await,
        MediaOutcome::NotFound
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delete_soft_deletes_every_kind(pool: PgPool) {
    let w = world(pool).await;
    archive(&w, w.project).await;
    assert_eq!(
        del(&w, w.admin, w.project, t0()).await,
        MediaOutcome::Deleted {
            files: 3,
            bytes: 3 * 1024
        }
    );
    assert_eq!(live(&w, &w.files).await, vec![false, false, false]);
    let status = with_user(&w.db.app, w.admin, async |c| {
        media_status(c, w.project).await
    })
    .await
    .unwrap()
    .unwrap();
    assert_eq!(status.live_files, 0);
    let batch = status.deleted.unwrap();
    assert_eq!(
        (batch.files, batch.deleted_by.as_str(), batch.restorable),
        (3, "Asha", true)
    );
    assert_eq!(batch.restore_until, t0() + Duration::days(30));
    let audit: serde_json::Value = sqlx::query_scalar(
        "select data from app.audit_events where action = 'project.media_deleted'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(audit["files"], 3);
    assert_eq!(audit["bytes"], 3072);
    // A Lead (no settings.manage) is refused by the database too.
    let e = with_user(&w.db.app, w.lead, async |c| {
        sqlx::query("select * from app.media_delete_project($1, now())")
            .bind(w.project.as_uuid())
            .execute(c)
            .await
    })
    .await
    .expect_err("refused");
    assert_eq!(
        e.as_database_error().and_then(|d| d.code()).as_deref(),
        Some("42501")
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn restore_before_purge_only(pool: PgPool) {
    let w = world(pool).await;
    archive(&w, w.project).await;
    assert_eq!(
        restore(&w, w.admin, w.project, t0()).await,
        MediaOutcome::Refused("nothing_to_restore")
    );
    del(&w, w.admin, w.project, t0()).await;
    assert_eq!(
        restore(&w, w.admin, w.project, t0() + Duration::days(1)).await,
        MediaOutcome::Restored { files: 3 }
    );
    assert_eq!(live(&w, &w.files).await, vec![true, true, true]);
    // The file deleted before the batch stays deleted.
    assert_eq!(live(&w, &[w.earlier_deleted]).await, vec![false]);
    assert_eq!(
        restore(&w, w.admin, w.project, t0()).await,
        MediaOutcome::Refused("nothing_to_restore")
    );
    // Delete again, let the purge queue it: too late.
    del(&w, w.admin, w.project, t0() + Duration::days(2)).await;
    let worker = w.db.worker_pool().await.unwrap();
    let queued = db::worker_side::queue_purged_files(&worker, w.s.id, t0() + Duration::days(33))
        .await
        .unwrap();
    assert!(queued >= 3);
    assert_eq!(
        restore(&w, w.admin, w.project, t0() + Duration::days(33)).await,
        MediaOutcome::Refused("too_late_to_restore")
    );
    let n: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'project.media_restored'",
    )
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(n, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn gc_purges_after_30_days(pool: PgPool) {
    let w = world(pool).await;
    archive(&w, w.project).await;
    del(&w, w.admin, w.project, t0()).await;
    let worker = w.db.worker_pool().await.unwrap();
    // Day 29: nothing of the batch is queued.
    db::worker_side::queue_purged_files(&worker, w.s.id, t0() + Duration::days(29))
        .await
        .unwrap();
    let keys = db::worker_side::take_gc_batch(&worker, w.s.id, t0() + Duration::days(29), 100)
        .await
        .unwrap();
    let batch_keys: Vec<String> = sqlx::query_scalar(
        "select object_key from app.files where id = any($1) union \
         select object_key from app.renditions where file_id = any($1)",
    )
    .bind(&w.files)
    .fetch_all(&w.db.admin)
    .await
    .unwrap();
    assert!(keys.iter().all(|k| !batch_keys.contains(k)), "{keys:?}");
    // Day 31: every object of the batch (originals and renditions) is due.
    db::worker_side::queue_purged_files(&worker, w.s.id, t0() + Duration::days(31))
        .await
        .unwrap();
    let keys = db::worker_side::take_gc_batch(&worker, w.s.id, t0() + Duration::days(31), 100)
        .await
        .unwrap();
    for k in &batch_keys {
        assert!(keys.contains(k), "{k} not due");
    }
    assert_eq!(batch_keys.len(), 6);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn other_project_data_untouched(pool: PgPool) {
    let w = world(pool).await;
    archive(&w, w.project).await;
    archive(&w, w.other).await;
    let before: i64 = sqlx::query_scalar("select count(*) from app.project_history")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    del(&w, w.admin, w.project, t0()).await;
    assert_eq!(live(&w, &[w.other_file]).await, vec![true]);
    let after: i64 = sqlx::query_scalar("select count(*) from app.project_history")
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(before, after);
    // The project itself, its people and milestones stay.
    let exists: bool =
        sqlx::query_scalar("select exists (select 1 from app.projects where id = $1)")
            .bind(w.project.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert!(exists);
}

/// Gate C-8: a restore that races the purge. The purge holds a file of the batch locked and is
/// about to mark it purged; the restore must wait for it, see the flag and refuse, never undo a
/// file whose objects are queued for deletion.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn restore_waits_for_a_purge_in_flight(pool: PgPool) {
    let w = world(pool).await;
    archive(&w, w.project).await;
    del(&w, w.admin, w.project, t0()).await;

    // The purge's transaction: lock one file of the batch and flag it, not yet committed.
    let mut purge = w.db.admin.begin().await.unwrap();
    sqlx::query("select id from app.files where id = $1 for update")
        .bind(w.files[0])
        .execute(&mut *purge)
        .await
        .unwrap();
    sqlx::query("update app.files set flags = flags || 'objects_purged'::text where id = $1")
        .bind(w.files[0])
        .execute(&mut *purge)
        .await
        .unwrap();

    let app = w.db.app.clone();
    let (admin, project) = (w.admin, w.project);
    let racing = tokio::spawn(async move {
        with_user(&app, admin, async |c| {
            restore_project_media(c, project, admin, t0() + Duration::days(1)).await
        })
        .await
        .unwrap()
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    purge.commit().await.unwrap();
    assert_eq!(
        racing.await.unwrap(),
        MediaOutcome::Refused("too_late_to_restore")
    );
    assert_eq!(live(&w, &w.files).await, vec![false, false, false]);
}

/// MEDIA-20 (the archived project's bulk delete): the project's queued and running processing
/// jobs end with the delete, and a restore queues a fresh run for each file still waiting for
/// processing, so no file is left "processing" with nothing behind it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn bulk_delete_cancels_jobs_and_restore_requeues(pool: PgPool) {
    let w = world(pool).await;
    let waiting =
        w.s.file(NewFile {
            status: "uploaded",
            ..NewFile::ready(w.project, "review", "wait.mp4", w.lead)
        })
        .await
        .unwrap();
    let running =
        w.s.file(NewFile {
            status: "processing",
            ..NewFile::ready(w.project, "review", "run.mp4", w.lead)
        })
        .await
        .unwrap();
    let elsewhere =
        w.s.file(NewFile {
            status: "uploaded",
            ..NewFile::ready(w.other, "review", "else.mp4", w.lead)
        })
        .await
        .unwrap();
    for (f, st, lease) in [
        (waiting, "queued", false),
        (running, "running", true),
        (elsewhere, "queued", false),
    ] {
        sqlx::query(
            "insert into app.jobs (studio_id, kind, payload, idempotency_key, status, run_after, \
             max_attempts, lease_token, lease_owner, lease_expires_at) \
             values ($1, 'process_video', jsonb_build_object('file_id', $2::text), $3, $4, now(), 5, \
             case when $5 then gen_random_uuid() end, case when $5 then 'w1' end, \
             case when $5 then now() + interval '1 minute' end)",
        )
        .bind(w.s.id.as_uuid())
        .bind(f)
        .bind(format!("process:{f}:1"))
        .bind(st)
        .bind(lease)
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    archive(&w, w.project).await;
    del(&w, w.admin, w.project, t0()).await;
    let state = async |f: Uuid| -> Vec<String> {
        sqlx::query_scalar(
            "select status from app.jobs where payload->>'file_id' = $1 order by created_at",
        )
        .bind(f.to_string())
        .fetch_all(&w.db.admin)
        .await
        .unwrap()
    };
    assert_eq!(state(waiting).await, vec!["cancelled"]);
    assert_eq!(state(running).await, vec!["cancelled"]);
    let lease: Option<Uuid> =
        sqlx::query_scalar("select lease_token from app.jobs where payload->>'file_id' = $1")
            .bind(running.to_string())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert!(lease.is_none(), "the running job lost its lease");
    // Another project's job is untouched.
    assert_eq!(state(elsewhere).await, vec!["queued"]);
    // Restore: the files that were still waiting get a new queued run.
    assert_eq!(
        restore(&w, w.admin, w.project, t0() + Duration::days(1)).await,
        MediaOutcome::Restored { files: 5 }
    );
    // Sorted: the restore job's clock is t0 + 1 day, which is no longer later than the real
    // `now()` of the jobs inserted above, so creation order would make this test date-dependent.
    let sorted = async |f: Uuid| {
        let mut v = state(f).await;
        v.sort();
        v
    };
    assert_eq!(sorted(waiting).await, vec!["cancelled", "queued"]);
    assert_eq!(sorted(running).await, vec!["cancelled", "queued"]);
    // Ready files get no job.
    let n: i64 =
        sqlx::query_scalar("select count(*) from app.jobs where payload->>'file_id' = any($1)")
            .bind(w.files.iter().map(Uuid::to_string).collect::<Vec<_>>())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(n, 0);
}

/// Retest NEW-4: the count and bytes the Admin confirms (`media_status`, which leaves rejected
/// uploads out) equal what the delete reports and what the batch stores.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delete_reports_exactly_what_the_status_showed(pool: PgPool) {
    let w = world(pool).await;
    for name in ["bad1.mp4", "bad2.mp4"] {
        w.s.file(NewFile {
            status: "rejected",
            size_bytes: 777,
            ..NewFile::ready(w.project, "review", name, w.lead)
        })
        .await
        .unwrap();
    }
    archive(&w, w.project).await;
    let shown = with_user(&w.db.app, w.admin, async |c| {
        media_status(c, w.project).await
    })
    .await
    .unwrap()
    .unwrap();
    let outcome = del(&w, w.admin, w.project, t0()).await;
    assert_eq!(
        outcome,
        MediaOutcome::Deleted {
            files: i32::try_from(shown.live_files).unwrap(),
            bytes: shown.live_bytes
        }
    );
    let after = with_user(&w.db.app, w.admin, async |c| {
        media_status(c, w.project).await
    })
    .await
    .unwrap()
    .unwrap();
    let batch = after.deleted.unwrap();
    assert_eq!(
        (i64::from(batch.files), batch.bytes),
        (shown.live_files, shown.live_bytes)
    );
}
