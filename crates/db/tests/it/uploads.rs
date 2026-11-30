//! Upload sessions (Plan 3 Task 5): classification and limits at begin, the two-phase complete
//! (idempotent, racing an abort), client brief uploads and brief deletes.

use db::tx::with_user;
use db::uploads::{self, NewUpload};
use db::versions::Outcome;
use db::{briefs, testing::NewFile};
use domain::ids::{FileId, UploadId, UserId};
use domain::media::{FilePurpose, MAX_FILE_BYTES};
use sqlx::PgPool;

use crate::versions::{World, audit_actions, now, run, world};

fn upload(purpose: FilePurpose, name: &str, size: u64) -> NewUpload<'_> {
    NewUpload {
        purpose,
        filename: name,
        size,
        note: None,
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
            &upload(FilePurpose::Review, "hero.mov", MAX_FILE_BYTES + 1)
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
        assert_eq!(out, Outcome::Done(row.file_id));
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
            assert_eq!(out, Outcome::Done(row.file_id));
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
    assert_eq!(out, Outcome::Done(row.file_id));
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
