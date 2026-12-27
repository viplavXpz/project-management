//! Upload sessions (Plan 3 Task 5): classification and limits at begin, the two-phase complete
//! (idempotent, racing an abort), client brief uploads and brief deletes.

use db::tx::with_user;
use db::uploads::{self, NewUpload};
use db::versions::Outcome;
use db::{briefs, testing::NewFile};
use domain::ids::{FileId, UploadId, UserId};
use domain::media::{FilePurpose, MAX_FILE_BYTES, MAX_REVIEW_FILE_BYTES};
use sqlx::PgPool;

use crate::versions::{World, audit_actions, now, run, world};

fn upload(purpose: FilePurpose, name: &str, size: u64) -> NewUpload<'_> {
    NewUpload {
        purpose,
        filename: name,
        size,
        note: None,
        target: None,
    }
}

async fn begin(w: &World, by: UserId, u: &NewUpload<'_>) -> Outcome<uploads::UploadRow> {
    let p1 = w.p1;
    let ids = (UploadId::new(), FileId::new());
    run(w, by, async |c| {
        uploads::begin(c, p1, by, u, "s3-upload-id", ids, now()).await
    })
    .await
}

async fn begun(w: &World, by: UserId, u: &NewUpload<'_>) -> uploads::UploadRow {
    match begin(w, by, u).await {
        Outcome::Done(row) => row,
        other => panic!("begin: {other:?}"),
    }
}

async fn job_count(w: &World, file: FileId) -> i64 {
    sqlx::query_scalar("select count(*) from app.jobs where payload->>'file_id' = $1")
        .bind(file.to_string())
        .fetch_one(&w.db.admin)
        .await
        .unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn begin_upload_classifies_and_limits(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    assert_eq!(
        begin(
            &w,
            lead,
            &upload(FilePurpose::Review, "hero.mov", MAX_REVIEW_FILE_BYTES + 1)
        )
        .await,
        Outcome::Refused("file_too_large")
    );
    // Finals may be 10 GiB: one byte over is refused.
    assert_eq!(
        begin(
            &w,
            lead,
            &upload(FilePurpose::Final, "master.mov", MAX_FILE_BYTES + 1)
        )
        .await,
        Outcome::Refused("file_too_large")
    );
    assert_eq!(
        begin(&w, lead, &upload(FilePurpose::Review, "brief.pdf", 10)).await,
        Outcome::Refused("unsupported_type")
    );
    assert_eq!(
        begin(&w, lead, &upload(FilePurpose::Review, "empty.mov", 0)).await,
        Outcome::Refused("empty_file")
    );
    let row = begun(
        &w,
        lead,
        &upload(FilePurpose::Review, "Hero Shot.MOV", 40 * 1024 * 1024),
    )
    .await;
    assert_eq!(row.plan.parts, 3);
    assert_eq!(row.status, "active");
    assert_eq!(row.original_name, "Hero Shot.MOV");
    assert!(!row.object_key.contains("Hero"), "keys carry no user text");
    assert_eq!(row.expires_at, now() + chrono::Duration::days(7));
    let (status, ctype, kind): (String, String, String) =
        sqlx::query_as("select status, content_type, media_kind from app.files where id = $1")
            .bind(row.file_id.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(
        (status.as_str(), ctype.as_str(), kind.as_str()),
        ("uploading", "video/quicktime", "video")
    );
    // 50 active sessions per user, then `too_many_uploads`.
    for i in 1..50 {
        let name = format!("still_{i}.png");
        begun(&w, lead, &upload(FilePurpose::Review, &name, 10)).await;
    }
    assert_eq!(
        begin(&w, lead, &upload(FilePurpose::Review, "one_more.png", 10)).await,
        Outcome::Refused("too_many_uploads")
    );
    // Another user is not affected.
    let artist = w.artist;
    begun(&w, artist, &upload(FilePurpose::Review, "mine.png", 10)).await;
    // Archived projects take no uploads.
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(
        begin(&w, artist, &upload(FilePurpose::Review, "late.png", 10)).await,
        Outcome::Refused("project_archived")
    );
    let active = run(&w, lead, async |c| uploads::list_own_active(c, None).await).await;
    assert_eq!(active.len(), 50);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn double_complete_is_idempotent(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    let row = begun(&w, lead, &upload(FilePurpose::Review, "hero.mov", 1024)).await;
    let id = row.id;
    let marked = run(&w, lead, async |c| {
        uploads::mark_completing(c, id, now()).await
    })
    .await;
    let Outcome::Done(marked) = marked else {
        panic!("{marked:?}")
    };
    assert_eq!(marked.status, "completing");
    let sha = [7u8; 32];
    for _ in 0..2 {
        let out = run(&w, lead, async |c| {
            uploads::finish(c, id, Some(sha), now()).await
        })
        .await;
        assert_eq!(
            out,
            Outcome::Done(uploads::Finished {
                file_id: row.file_id,
                not_attached: None
            })
        );
    }
    // Completing again after the end answers the finished session.
    let again = run(&w, lead, async |c| {
        uploads::mark_completing(c, id, now()).await
    })
    .await;
    let Outcome::Done(again) = again else {
        panic!("{again:?}")
    };
    assert_eq!(again.status, "completed");
    assert_eq!(job_count(&w, row.file_id).await, 1);
    let key: String =
        sqlx::query_scalar("select idempotency_key from app.jobs where payload->>'file_id' = $1")
            .bind(row.file_id.to_string())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(key, format!("process:{}:1", row.file_id));
    let audited = audit_actions(&w, row.file_id.as_uuid()).await;
    assert_eq!(audited.iter().filter(|a| a.0 == "file.uploaded").count(), 1);
    let (status, claimed): (String, Option<Vec<u8>>) =
        sqlx::query_as("select status, sha256_claimed from app.files where id = $1")
            .bind(row.file_id.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(status, "uploaded");
    assert_eq!(claimed, Some(sha.to_vec()));
    assert!(
        run(&w, lead, async |c| uploads::list_own_active(c, None).await)
            .await
            .is_empty()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn complete_vs_abort_race(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    // Abort while completing is refused.
    let row = begun(&w, lead, &upload(FilePurpose::Review, "a.mov", 1024)).await;
    let id = row.id;
    let out = run(&w, lead, async |c| {
        uploads::mark_completing(c, id, now()).await
    })
    .await;
    assert!(matches!(out, Outcome::Done(_)));
    let out = run(&w, lead, async |c| uploads::abort(c, id, lead, now()).await).await;
    assert_eq!(out, Outcome::Refused("upload_completing"));
    // Complete after an abort is refused.
    let row = begun(&w, lead, &upload(FilePurpose::Review, "b.mov", 1024)).await;
    let id = row.id;
    let out = run(&w, lead, async |c| uploads::abort(c, id, lead, now()).await).await;
    assert!(matches!(out, Outcome::Done(_)));
    let out = run(&w, lead, async |c| {
        uploads::mark_completing(c, id, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Refused("upload_not_active"));
    let out = run(&w, lead, async |c| {
        uploads::finish(c, id, None, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Refused("upload_not_active"));
    let status: String = sqlx::query_scalar("select status from app.files where id = $1")
        .bind(row.file_id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "rejected");
    // Racing: exactly one of complete and abort wins, many times over.
    let app = w.db.app_pool(4).await.unwrap();
    for i in 0..8 {
        let name = format!("race_{i}.mov");
        let row = begun(&w, lead, &upload(FilePurpose::Review, &name, 1024)).await;
        let id = row.id;
        let (a, b) = (app.clone(), app.clone());
        let complete = tokio::spawn(async move {
            with_user(&a, lead, async |c| {
                uploads::mark_completing(c, id, now()).await
            })
            .await
        });
        let abort = tokio::spawn(async move {
            with_user(&b, lead, async |c| uploads::abort(c, id, lead, now()).await).await
        });
        let completed = matches!(complete.await.unwrap().unwrap(), Outcome::Done(_));
        let aborted = matches!(abort.await.unwrap().unwrap(), Outcome::Done(_));
        assert!(
            completed ^ aborted,
            "exactly one wins (completed {completed}, aborted {aborted})"
        );
        if completed {
            let out = run(&w, lead, async |c| {
                uploads::finish(c, id, None, now()).await
            })
            .await;
            assert_eq!(
                out,
                Outcome::Done(uploads::Finished {
                    file_id: row.file_id,
                    not_attached: None
                })
            );
            assert_eq!(job_count(&w, row.file_id).await, 1);
        } else {
            assert_eq!(job_count(&w, row.file_id).await, 0);
        }
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn failed_complete_rejects_the_file(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    let row = begun(&w, lead, &upload(FilePurpose::Review, "a.mov", 1024)).await;
    let id = row.id;
    run(&w, lead, async |c| {
        uploads::mark_completing(c, id, now()).await
    })
    .await;
    run(&w, lead, async |c| {
        uploads::fail_completing(c, id, "size_mismatch", now()).await
    })
    .await;
    let (session, status, code): (String, String, Option<String>) = sqlx::query_as(
        "select s.status, f.status, f.failure_code from app.upload_sessions s \
         join app.files f on f.id = s.file_id where s.id = $1",
    )
    .bind(id.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(
        (session.as_str(), status.as_str(), code.as_deref()),
        ("aborted", "rejected", Some("size_mismatch"))
    );
    assert_eq!(job_count(&w, row.file_id).await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_can_upload_brief_but_not_review(pool: PgPool) {
    let w = world(pool).await;
    let (riya, omar, lead) = (w.riya, w.omar, w.lead);
    assert_eq!(
        begin(&w, riya, &upload(FilePurpose::Review, "cut.mov", 1024)).await,
        Outcome::Refused("purpose_not_allowed")
    );
    assert_eq!(
        begin(&w, riya, &upload(FilePurpose::Final, "cut.mov", 1024)).await,
        Outcome::Refused("purpose_not_allowed")
    );
    let note = NewUpload {
        purpose: FilePurpose::Brief,
        filename: "Brand guide.pdf",
        size: 2048,
        note: Some("Use the 2026 logo"),
        target: None,
    };
    let row = begun(&w, riya, &note).await;
    let id = row.id;
    // Only the creator sees the session.
    assert!(
        run(&w, omar, async |c| uploads::get_own(c, id).await)
            .await
            .is_none()
    );
    assert!(
        run(&w, lead, async |c| uploads::get_own(c, id).await)
            .await
            .is_none()
    );
    assert!(
        run(&w, riya, async |c| uploads::get_own(c, id).await)
            .await
            .is_some()
    );
    let out = run(&w, riya, async |c| {
        uploads::mark_completing(c, id, now()).await
    })
    .await;
    assert!(matches!(out, Outcome::Done(_)), "{out:?}");
    // No browser hash: flagged for the studio.
    let out = run(&w, riya, async |c| {
        uploads::finish(c, id, None, now()).await
    })
    .await;
    assert_eq!(
        out,
        Outcome::Done(uploads::Finished {
            file_id: row.file_id,
            not_attached: None
        })
    );
    let (status, flags, kind): (String, Vec<String>, String) = sqlx::query_as(
        "select f.status, f.flags, j.kind from app.files f join app.jobs j on j.payload->>'file_id' = f.id::text \
         where f.id = $1",
    )
    .bind(row.file_id.as_uuid())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(status, "uploaded");
    assert_eq!(flags, vec!["client_hash_missing".to_string()]);
    assert_eq!(kind, "process_brief");
    // Both sides list it; the client list has no uploader identity beyond "mine".
    let p1 = w.p1;
    let studio = run(&w, lead, async |c| briefs::list_studio(c, p1).await).await;
    assert_eq!(studio.len(), 1);
    assert_eq!(studio[0].note.as_deref(), Some("Use the 2026 logo"));
    assert_eq!(studio[0].uploaded_by, riya);
    let client = run(&w, riya, async |c| briefs::list_client(c, p1).await).await;
    assert_eq!(client.len(), 1);
    assert!(client[0].mine);
    assert!(
        run(&w, omar, async |c| briefs::list_client(c, p1).await)
            .await
            .is_empty()
    );
    // A client upload that fails is rejected (the failure code stays the studio's).
    let row = begun(&w, riya, &upload(FilePurpose::Brief, "bad.zip", 2048)).await;
    let id = row.id;
    run(&w, riya, async |c| {
        uploads::mark_completing(c, id, now()).await
    })
    .await;
    run(&w, riya, async |c| {
        uploads::fail_completing(c, id, "size_mismatch", now()).await
    })
    .await;
    let status: String = sqlx::query_scalar("select status from app.files where id = $1")
        .bind(row.file_id.as_uuid())
        .fetch_one(&w.db.admin)
        .await
        .unwrap();
    assert_eq!(status, "rejected");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn brief_delete_own_or_with_project_edit(pool: PgPool) {
    let w = world(pool).await;
    let (p1, riya, lead, artist) = (w.p1, w.riya, w.lead, w.artist);
    let mine = FileId(
        w.s.file(NewFile::ready(p1, "brief", "riya.pdf", riya))
            .await
            .unwrap(),
    );
    let studio_brief = FileId(
        w.s.file(NewFile::ready(p1, "brief", "studio.pdf", lead))
            .await
            .unwrap(),
    );
    let other_mine = FileId(
        w.s.file(NewFile::ready(p1, "brief", "riya2.pdf", riya))
            .await
            .unwrap(),
    );
    // A client deletes only their own brief.
    let out = run(&w, riya, async |c| {
        briefs::delete(c, p1, studio_brief, false, riya, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Refused("not_own_brief"));
    let out = run(&w, riya, async |c| {
        briefs::delete(c, p1, mine, false, riya, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    // A studio user without project.edit deletes only their own; with it, any.
    let out = run(&w, artist, async |c| {
        briefs::delete(c, p1, other_mine, false, artist, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Refused("not_own_brief"));
    let out = run(&w, lead, async |c| {
        briefs::delete(c, p1, other_mine, true, lead, now()).await
    })
    .await;
    assert_eq!(out, Outcome::Done(()));
    // Another client never reaches it.
    let omar = w.omar;
    let out = run(&w, omar, async |c| {
        briefs::delete(c, p1, studio_brief, false, omar, now()).await
    })
    .await;
    assert_eq!(out, Outcome::NotFound);
    let actions = audit_actions(&w, mine.as_uuid()).await;
    assert_eq!(actions.len(), 1);
    assert_eq!(actions[0].0, "brief.deleted");
    assert_eq!(actions[0].1["before"]["original_name"], "riya.pdf");
    let left = run(&w, lead, async |c| briefs::list_studio(c, p1).await).await;
    assert_eq!(
        left.iter()
            .map(|b| b.original_name.as_str())
            .collect::<Vec<_>>(),
        ["studio.pdf"]
    );
}

/// Product call (d): a new EXR is shown through the ACES view, so `begin` records it; other
/// formats have no view.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn begin_upload_sets_aces_for_exr(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    let view = async |file: FileId| -> Option<String> {
        sqlx::query_scalar("select exr_view from app.files where id = $1")
            .bind(file.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap()
    };
    let exr = begun(
        &w,
        lead,
        &upload(FilePurpose::Review, "Beauty.0101.EXR", 10),
    )
    .await;
    assert_eq!(view(exr.file_id).await.as_deref(), Some("aces_sdr"));
    let png = begun(&w, lead, &upload(FilePurpose::Review, "still.png", 10)).await;
    assert_eq!(view(png.file_id).await, None);
    // A brief EXR too: its thumbnail uses the same view.
    let brief = begun(&w, lead, &upload(FilePurpose::Brief, "ref.exr", 10)).await;
    assert_eq!(view(brief.file_id).await.as_deref(), Some("aces_sdr"));
}

// ---------------------------------------------------------------------------------------------
// FX5 (media fixes)
// ---------------------------------------------------------------------------------------------

async fn live_slot_names(w: &World) -> Vec<String> {
    sqlx::query_scalar(
        "select name from app.slots where milestone_id = $1 and deleted_at is null order by name",
    )
    .bind(w.m_delivery.as_uuid())
    .fetch_all(&w.db.admin)
    .await
    .unwrap()
}

/// MEDIA-7: a cancelled begin takes the neutral slot it made away again, so the next master is
/// "Master 1", not "Master 3".
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn cancelled_begins_leave_no_empty_slots(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    let (p1, m) = (w.p1, w.m_delivery);
    let before = live_slot_names(&w).await;
    for _ in 0..2 {
        let row = begun(&w, lead, &upload(FilePurpose::Final, "m.mov", 1024)).await;
        let slot = run(&w, lead, async |c| {
            db::slots::create_neutral(c, p1, m, "Master", lead, now()).await
        })
        .await;
        let Outcome::Done(slot) = slot else {
            panic!("slot: {slot:?}")
        };
        run(&w, lead, async |c| {
            uploads::set_created_slot(c, row.id, slot).await
        })
        .await;
        assert_eq!(live_slot_names(&w).await.len(), before.len() + 1);
        run(&w, lead, async |c| {
            uploads::abort(c, row.id, lead, now()).await
        })
        .await;
        assert_eq!(
            live_slot_names(&w).await,
            before,
            "the slot went with the upload"
        );
    }
    // The next master is numbered from what is left.
    let name = run(&w, lead, async |c| {
        db::slots::next_default_name(c, m, "Master").await
    })
    .await;
    assert_eq!(
        name,
        format!(
            "Master {}",
            before.iter().filter(|n| n.starts_with("Master ")).count() + 1
        )
    );
}

/// MEDIA-7: a slot a file already sits in is never taken away by a late abort.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_slot_in_use_stays_when_its_upload_is_aborted(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    let row = begun(&w, lead, &upload(FilePurpose::Review, "a.png", 1024)).await;
    let slot = w.slot_hero; // already holds an item in the fixture world
    run(&w, lead, async |c| {
        uploads::set_created_slot(c, row.id, slot).await
    })
    .await;
    let held: bool =
        sqlx::query_scalar("select exists (select 1 from app.version_items where slot_id = $1)")
            .bind(slot.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    run(&w, lead, async |c| {
        uploads::abort(c, row.id, lead, now()).await
    })
    .await;
    let deleted: bool =
        sqlx::query_scalar("select deleted_at is not null from app.slots where id = $1")
            .bind(slot.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap();
    assert!(!held || !deleted, "a slot with an item is not released");
}

/// MEDIA-20: deleting a file cancels its queued and running jobs.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deleting_a_file_cancels_its_jobs(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    let row = begun(&w, lead, &upload(FilePurpose::Review, "a.mov", 1024)).await;
    let file = row.file_id;
    let studio = w.s.id;
    // A queued and a running job of the file (owner pool).
    for (key, status) in [("process:x:1", "queued"), ("process:x:2", "running")] {
        sqlx::query(
            "insert into app.jobs (studio_id, kind, payload, idempotency_key, status, run_after, \
             attempts, max_attempts, lease_token, lease_expires_at) \
             values ($1, 'process_video', $2, $3, $4, now(), 0, 3, \
                     case when $4 = 'running' then gen_random_uuid() end, \
                     case when $4 = 'running' then now() + interval '1 minute' end)",
        )
        .bind(studio.as_uuid())
        .bind(serde_json::json!({ "file_id": file.as_uuid() }))
        .bind(key)
        .bind(status)
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    let gone: bool = run(&w, lead, async |c| {
        sqlx::query_scalar("select app.soft_delete_file($1, now())")
            .bind(file.as_uuid())
            .fetch_one(c)
            .await
    })
    .await;
    assert!(gone);
    let states: Vec<String> =
        sqlx::query_scalar("select status from app.jobs where payload->>'file_id' = $1")
            .bind(file.to_string())
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert!(
        !states.is_empty() && states.iter().all(|s| s == "cancelled"),
        "{states:?}"
    );
}

/// MEDIA-5: a new processing run supersedes the dead and failed runs of the same file.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_new_run_supersedes_dead_ones(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    let row = begun(&w, lead, &upload(FilePurpose::Review, "a.mov", 1024)).await;
    let file = row.file_id;
    sqlx::query(
        "update app.jobs set status = 'dead', finished_at = now() where payload->>'file_id' = $1",
    )
    .bind(file.to_string())
    .execute(&w.db.admin)
    .await
    .unwrap();
    // File status is what the reprocess rules need.
    sqlx::query(
        "update app.files set status = 'failed', failure_code = 'tool_failed' where id = $1",
    )
    .bind(file.as_uuid())
    .execute(&w.db.admin)
    .await
    .unwrap();
    run(&w, lead, async |c| {
        sqlx::query_scalar::<_, uuid::Uuid>(
            "select app.job_enqueue(uuidv7(), $1, 'process_video', $2, $3, 100::smallint, now(), 3, now())",
        )
        .bind(w.s.id.as_uuid())
        .bind(serde_json::json!({ "file_id": file.as_uuid() }))
        .bind(format!("process:{file}:2"))
        .fetch_one(c)
        .await
    })
    .await;
    let dead: i64 = sqlx::query_scalar(
        "select count(*) from app.jobs where payload->>'file_id' = $1 and status = 'dead'",
    )
    .bind(file.to_string())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(dead, 0, "the dead run was superseded");
    let queued: i64 = sqlx::query_scalar(
        "select count(*) from app.jobs where payload->>'file_id' = $1 and status = 'queued'",
    )
    .bind(file.to_string())
    .fetch_one(&w.db.admin)
    .await
    .unwrap();
    assert_eq!(queued, 1);
}

/// MEDIA-4: smaller videos are claimed first, and a waiting file says how many are ahead.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn small_videos_are_claimed_first_and_waiting_files_say_how_many_are_ahead(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    let big = begun(
        &w,
        lead,
        &upload(FilePurpose::Review, "big.mov", 1_500_000_000),
    )
    .await;
    let small = begun(
        &w,
        lead,
        &upload(FilePurpose::Review, "small.mov", 50_000_000),
    )
    .await;
    // Complete both: the uploads' jobs are enqueued at complete.
    for (row, size) in [(&big, 1_500_000_000i64), (&small, 50_000_000)] {
        sqlx::query("update app.files set status = 'uploaded' where id = $1")
            .bind(row.file_id.as_uuid())
            .execute(&w.db.admin)
            .await
            .unwrap();
        run(&w, lead, async |c| {
            db::files::enqueue_pipeline(
                c,
                w.s.id,
                row.file_id,
                domain::media::JobKind::ProcessVideo,
                1,
                now(),
            )
            .await
        })
        .await;
        let _ = size;
    }
    let prios: Vec<(String, i16)> =
        sqlx::query_as("select payload->>'file_id', priority from app.jobs order by priority")
            .fetch_all(&w.db.admin)
            .await
            .unwrap();
    assert_eq!(prios[0].0, small.file_id.to_string(), "{prios:?}");
    assert!(prios[0].1 < prios[1].1);

    // The big one waits behind the small one; the small one has nobody in front of it.
    let p1 = w.p1;
    let ahead = |file: FileId| {
        let w = &w;
        async move {
            run(w, lead, async |c| {
                db::files::get_for_media(c, p1, file).await
            })
            .await
            .map(|(f, _, _)| f.queue_ahead)
        }
    };
    assert_eq!(ahead(small.file_id).await, Some(Some(0)));
    assert_eq!(ahead(big.file_id).await, Some(Some(1)));

    // A ready file whose re-process is queued says so (MEDIA-19).
    sqlx::query("update app.files set status = 'ready' where id = $1")
        .bind(big.file_id.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    let (summary, _, _) = run(&w, lead, async |c| {
        db::files::get_for_media(c, p1, big.file_id).await
    })
    .await
    .unwrap();
    assert!(summary.reprocessing);
    assert_eq!(summary.queue_ahead, None);
}

/// Small-server: "waiting in line" counts every job of the pool that runs before this one (a
/// snapshot, a final), not only jobs of the same kind, and nothing from the other pool.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn queue_position_counts_every_job_that_runs_before_it_in_the_pool(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    let img = begun(&w, lead, &upload(FilePurpose::Review, "a.jpg", 1_000_000)).await;
    sqlx::query("update app.files set status = 'uploaded' where id = $1")
        .bind(img.file_id.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    run(&w, lead, async |c| {
        db::files::enqueue_pipeline(
            c,
            w.s.id,
            img.file_id,
            domain::media::JobKind::ProcessImage,
            1,
            now(),
        )
        .await
    })
    .await;
    // Before it (general pool): a snapshot (60), a final (80). After it: a poster (110). Another
    // pool: a video (90). A job not due yet runs after.
    // Due times relative to the file's own job (the test clock is not the database's).
    let at = "(select run_after from app.jobs where idempotency_key like 'process:%' limit 1)";
    for (kind, key, priority, due) in [
        (
            "comment_snapshot",
            "s",
            60,
            format!("{at} - interval '1 minute'"),
        ),
        (
            "process_final",
            "f",
            80,
            format!("{at} - interval '1 minute'"),
        ),
        (
            "render_model_poster",
            "p",
            110,
            format!("{at} - interval '1 minute'"),
        ),
        (
            "process_video",
            "v",
            90,
            format!("{at} - interval '1 minute'"),
        ),
        (
            "process_final",
            "later",
            80,
            format!("{at} + interval '10 years'"),
        ),
    ] {
        sqlx::query(&format!(
            "insert into app.jobs (studio_id, kind, payload, idempotency_key, priority, status,              run_after, max_attempts) values ($1, $2, '{{}}'::jsonb, $3, $4, 'queued', {due}, 3)"
        ))
        .bind(w.s.id.as_uuid())
        .bind(kind)
        .bind(key)
        .bind(priority as i16)
        .execute(&w.db.admin)
        .await
        .unwrap();
    }
    let p1 = w.p1;
    let (f, _, _) = run(&w, lead, async |c| {
        db::files::get_for_media(c, p1, img.file_id).await
    })
    .await
    .unwrap();
    assert_eq!(f.queue_ahead, Some(2));
}

/// XSEC-10: the two slot functions trust nothing: only an empty slot the person made on that
/// project is remembered, and only an ended upload releases it, for someone who may upload there.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn upload_slot_functions_check_their_arguments(pool: PgPool) {
    let w = world(pool).await;
    let lead = w.lead;
    let row = begun(&w, lead, &upload(FilePurpose::Final, "m.mov", 1024)).await;
    let remembered = async || -> Option<uuid::Uuid> {
        sqlx::query_scalar("select created_slot_id from app.upload_sessions where id = $1")
            .bind(row.id.as_uuid())
            .fetch_one(&w.db.admin)
            .await
            .unwrap()
    };
    // A slot of someone else, a slot that holds an item, a slot that does not exist.
    let theirs = w.s.slot(w.m_delivery, 7, "Theirs", w.artist).await.unwrap();
    let used = w.s.slot(w.m_delivery, 6, "Used", lead).await.unwrap();
    let file =
        w.s.file(db::testing::NewFile::ready(w.p1, "final", "x.mov", lead))
            .await
            .unwrap();
    w.s.version(db::testing::NewVersion {
        kind: "final",
        items: &[(used, file)],
        ..db::testing::NewVersion::internal(w.m_delivery, 1, lead)
    })
    .await
    .unwrap();
    for slot in [theirs, used, uuid::Uuid::now_v7()] {
        run(&w, lead, async |c| {
            uploads::set_created_slot(c, row.id, domain::ids::SlotId(slot)).await
        })
        .await;
        assert_eq!(remembered().await, None);
    }
    let mine = w.s.slot(w.m_delivery, 8, "Mine", lead).await.unwrap();
    run(&w, lead, async |c| {
        uploads::set_created_slot(c, row.id, domain::ids::SlotId(mine)).await
    })
    .await;
    assert_eq!(remembered().await, Some(mine));
    let release = async |user: UserId| -> bool {
        run(&w, user, async |c| {
            sqlx::query_scalar("select app.upload_release_slot($1, now())")
                .bind(row.id.as_uuid())
                .fetch_one(c)
                .await
        })
        .await
    };
    assert!(!release(lead).await, "still uploading");
    sqlx::query("update app.upload_sessions set status = 'aborted' where id = $1")
        .bind(row.id.as_uuid())
        .execute(&w.db.admin)
        .await
        .unwrap();
    assert!(!release(w.riya).await, "a client");
    assert!(release(lead).await);
}
