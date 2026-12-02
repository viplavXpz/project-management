//! Task 13: Brief and references. Everyone on the project sees the brief files; other clients
//! never do. Uploaders delete their own, studio users with `project.edit` any. Downloads are
//! always attachments of type `application/octet-stream`.

use axum::http::{Method, StatusCode};
use db::testing::NewFile;
use db::tx::with_user;
use db::uploads::NewUpload;
use db::versions::Outcome;
use domain::ids::{FileId, UploadId, UserId};
use domain::media::FilePurpose;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;
use crate::media_access::{MediaWorld, assert_no_internal_keys, snapshot, world};

/// Upload a brief the way the upload routes do (begin, complete), as `user`.
async fn upload_brief(w: &MediaWorld, user: UserId, name: &str, note: Option<&str>) -> Uuid {
    let now = w.h.clock_now();
    let file = FileId::new();
    let upload = UploadId::new();
    let begun = with_user(&w.h.db.app, user, async |c| {
        db::uploads::begin(
            c,
            w.p1,
            user,
            &NewUpload {
                purpose: FilePurpose::Brief,
                filename: name,
                size: 2048,
                note,
                target: None,
            },
            "memory-upload-1",
            (upload, file),
            now,
        )
        .await
    })
    .await
    .unwrap();
    assert!(matches!(begun, Outcome::Done(_)), "{begun:?}");
    let done = with_user(&w.h.db.app, user, async |c| {
        db::uploads::mark_completing(c, upload, now).await?;
        db::uploads::finish(c, upload, None, now).await
    })
    .await
    .unwrap();
    assert!(matches!(done, Outcome::Done(_)), "{done:?}");
    file.as_uuid()
}

trait ClockNow {
    fn clock_now(&self) -> chrono::DateTime<chrono::Utc>;
}

impl ClockNow for Harness {
    fn clock_now(&self) -> chrono::DateTime<chrono::Utc> {
        use domain::clock::Clock;
        self.clock.now()
    }
}

async fn studio_brief(w: &MediaWorld) -> Uuid {
    w.h.studio
        .file(NewFile::ready(w.p1, "brief", "storyboard_lena.pdf", w.lead))
        .await
        .unwrap()
}

fn brief_uri(w: &MediaWorld) -> String {
    format!("/api/projects/{}/brief", w.p1)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_uploads_and_sees_own_project_briefs(pool: PgPool) {
    let w = world(pool).await;
    let mine = upload_brief(
        &w,
        w.client,
        "Brand guide.pdf",
        Some("Use the 2026 palette"),
    )
    .await;
    let theirs = studio_brief(&w).await;

    let (status, list) = w.get_json(&brief_uri(&w), &w.client_s).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    assert_no_internal_keys(&list);
    let files = list["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "{list}");
    let own = files.iter().find(|f| f["id"] == json!(mine)).unwrap();
    assert_eq!(own["name"], "Brand guide.pdf");
    assert_eq!(own["uploaded_by_name"], "Riya");
    assert_eq!(own["mine"], true);
    assert_eq!(own["can_delete"], true);
    assert_eq!(own["note"], "Use the 2026 palette");
    let studio = files.iter().find(|f| f["id"] == json!(theirs)).unwrap();
    assert_eq!(
        studio["uploaded_by_name"], "Studio",
        "studio uploaders are not named to clients"
    );
    assert_eq!(studio["can_delete"], false);

    // The studio sees uploader names, status and the client's note.
    let (status, list) = w.get_json(&brief_uri(&w), &w.lead_s).await;
    assert_eq!(status, StatusCode::OK);
    let files = list["files"].as_array().unwrap();
    let client_file = files.iter().find(|f| f["id"] == json!(mine)).unwrap();
    assert_eq!(client_file["uploaded_by_name"], "Riya");
    assert_eq!(client_file["status"], "uploaded");
    let studio_file = files.iter().find(|f| f["id"] == json!(theirs)).unwrap();
    assert_eq!(studio_file["uploaded_by_name"], "Lena");

    // A client's note is fixed at upload.
    let res = w
        .call(
            Method::PATCH,
            &format!("{}/{mine}", brief_uri(&w)),
            &w.client_s,
            Some(json!({"note": "changed"})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "brief_note_locked");
    // The studio may edit notes.
    let res = w
        .call(
            Method::PATCH,
            &format!("{}/{theirs}", brief_uri(&w)),
            &w.lead_s,
            Some(json!({"note": "Second pass"})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(w.audit("brief.updated").await.len(), 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn other_client_gets_404(pool: PgPool) {
    let w = world(pool).await;
    let brief = studio_brief(&w).await;
    let unknown = snapshot(
        w.call(
            Method::GET,
            &format!("/api/projects/{}/brief", Uuid::now_v7()),
            &w.other_client_s,
            None,
        )
        .await,
    )
    .await;
    let res = snapshot(
        w.call(Method::GET, &brief_uri(&w), &w.other_client_s, None)
            .await,
    )
    .await;
    assert_eq!(res, unknown);
    let dl_unknown = snapshot(
        w.call(
            Method::POST,
            &w.download_uri(w.p1, Uuid::now_v7()),
            &w.other_client_s,
            None,
        )
        .await,
    )
    .await;
    let dl = snapshot(
        w.call(
            Method::POST,
            &w.download_uri(w.p1, brief),
            &w.other_client_s,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(dl, dl_unknown);
    let del = snapshot(
        w.call(
            Method::DELETE,
            &format!("{}/{brief}", brief_uri(&w)),
            &w.other_client_s,
            None,
        )
        .await,
    )
    .await;
    assert_eq!(del.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_on_project_sees_briefs(pool: PgPool) {
    let w = world(pool).await;
    let client_brief = upload_brief(&w, w.client, "Moodboard.zip", None).await;
    studio_brief(&w).await;
    let (status, list) = w.get_json(&brief_uri(&w), &w.artist_s).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["files"].as_array().unwrap().len(), 2);
    let res = w
        .call(
            Method::POST,
            &w.download_uri(w.p1, client_brief),
            &w.artist_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    // Not on P2.
    let (status, _) = w
        .get_json(&format!("/api/projects/{}/brief", w.p2), &w.artist_s)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_deletes_own_not_others(pool: PgPool) {
    let w = world(pool).await;
    let mine = upload_brief(&w, w.client, "Logo.ai", None).await;
    let second = upload_brief(&w, w.client, "Logo dark.ai", None).await;
    let theirs = studio_brief(&w).await;

    let res = w
        .call(
            Method::DELETE,
            &format!("{}/{theirs}", brief_uri(&w)),
            &w.client_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body_json(res).await["error"], "not_own_brief");
    // The artist has no project.edit: only their own.
    let res = w
        .call(
            Method::DELETE,
            &format!("{}/{mine}", brief_uri(&w)),
            &w.artist_s,
            None,
        )
        .await;
    assert_eq!(body_json(res).await["error"], "not_own_brief");

    let res = w
        .call(
            Method::DELETE,
            &format!("{}/{mine}", brief_uri(&w)),
            &w.client_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let res = w
        .call(
            Method::DELETE,
            &format!("{}/{mine}", brief_uri(&w)),
            &w.client_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NOT_FOUND, "already deleted");
    // A Lead (project.edit) deletes anyone's.
    let res = w
        .call(
            Method::DELETE,
            &format!("{}/{second}", brief_uri(&w)),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let deleted = w.audit("brief.deleted").await;
    assert_eq!(deleted.len(), 2);
    assert_eq!(deleted[0]["before"]["original_name"], "Logo.ai");
    let (_, list) = w.get_json(&brief_uri(&w), &w.client_s).await;
    assert_eq!(list["files"].as_array().unwrap().len(), 1);

    // Archived projects refuse deletes.
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let res = w
        .call(
            Method::DELETE,
            &format!("{}/{theirs}", brief_uri(&w)),
            &w.lead_s,
            None,
        )
        .await;
    assert_eq!(body_json(res).await["error"], "project_archived");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn brief_downloads_are_attachments_octet_stream(pool: PgPool) {
    let w = world(pool).await;
    let brief = studio_brief(&w).await;
    let res = w
        .call(
            Method::POST,
            &w.download_uri(w.p1, brief),
            &w.client_s,
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::OK);
    let gets = w.rec.gets();
    assert_eq!(gets.len(), 1);
    assert_eq!(gets[0].content_type, "application/octet-stream");
    assert_eq!(
        gets[0].disposition,
        "attachment; filename=\"storyboard_lena.pdf\"; filename*=UTF-8''storyboard_lena.pdf"
    );
    assert_eq!(gets[0].ttl, std::time::Duration::from_secs(300));
    let logged = w.audit("file.downloaded").await;
    assert_eq!(logged.len(), 1);
    assert_eq!(logged[0]["purpose"], "brief");
}

/// FUZZ-13: a note edit names the note. `{}` or a misspelt field must not clear it; `null`
/// clears it on purpose.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn note_edit_needs_the_field(pool: PgPool) {
    let w = world(pool).await;
    let file = studio_brief(&w).await;
    let uri = format!("{}/{file}", brief_uri(&w));
    let note = |w: &MediaWorld| {
        let pool = w.h.db.admin.clone();
        async move {
            sqlx::query_scalar::<_, Option<String>>("select note from app.files where id = $1")
                .bind(file)
                .fetch_one(&pool)
                .await
                .unwrap()
        }
    };
    let res = w
        .call(
            Method::PATCH,
            &uri,
            &w.lead_s,
            Some(json!({"note": "Keep me"})),
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    for body in [
        json!({}),
        json!({"nte": "typo"}),
        json!({"note": "ok", "extra": 1}),
    ] {
        let res = w
            .call(Method::PATCH, &uri, &w.lead_s, Some(body.clone()))
            .await;
        assert_eq!(res.status(), StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(note(&w).await.as_deref(), Some("Keep me"), "{body}");
    }
    let res = w
        .call(Method::PATCH, &uri, &w.lead_s, Some(json!({"note": null})))
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(note(&w).await, None);
}
