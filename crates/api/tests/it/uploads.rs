//! Resumable browser-to-bucket uploads over HTTP (Plan 3 Task 12), against the in-memory store:
//! begin, presign part batches, resume, complete (two phases), abort. Runs under a real `xp_app`
//! login with a `FixedClock` at Tue 2026-12-01 09:00 UTC.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use api::{AppState, build_app};
use async_trait::async_trait;
use axum::body::Body;
use axum::http::{Method, Response, StatusCode};
use chrono::{DateTime, NaiveDate, Utc};
use db::testing::{MemberStatus, NewComment};
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;
use storage::{
    Disposition, MemoryStore, ObjectMeta, ObjectStore, PartInfo, Presigned, StorageError,
};
use uuid::Uuid;

use crate::common::*;

const MIB: u64 = 1024 * 1024;
const PART: u64 = 16 * MIB;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

struct World {
    h: Harness,
    p1: ProjectId,
    p2: ProjectId,
    review: MilestoneId,
    lena: UserId,
    lena_s: String,
    omar_s: String,
    riya_s: String,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let omar = h
        .studio
        .staff("Omar", "omar@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let p1 = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let p2 = h.studio.project(company, "KES-2", "Beta").await.unwrap();
    let riya = h
        .studio
        .client(company, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    h.studio
        .member(p1, riya, Some(h.roles.client_lead), MemberStatus::Active)
        .await
        .unwrap();
    let review = h
        .studio
        .milestone(
            p1,
            0,
            "Layout review",
            MilestoneKind::Review,
            d(12, 6),
            d(12, 10),
        )
        .await
        .unwrap();
    World {
        lena_s: h.session_for(lena).await,
        omar_s: h.session_for(omar).await,
        riya_s: h.session_for(riya).await,
        h,
        p1,
        p2,
        review,
        lena,
    }
}

async fn call(
    w: &World,
    method: Method,
    uri: &str,
    s: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let res = w.h.call(method, uri, Some(s), body).await;
    (res.status(), body_json(res).await)
}

async fn raw(res: Response<Body>) -> (StatusCode, Vec<u8>) {
    let status = res.status();
    (
        status,
        res.into_body().collect().await.unwrap().to_bytes().to_vec(),
    )
}

fn refused(code: &str) -> (StatusCode, Value) {
    (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code }))
}

fn not_found() -> (StatusCode, Value) {
    (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
}

async fn begin(w: &World, s: &str, body: Value) -> (StatusCode, Value) {
    call(
        w,
        Method::POST,
        &format!("/api/projects/{}/uploads", w.p1),
        s,
        Some(body),
    )
    .await
}

/// Begin a review upload of `size` bytes as Lena; returns the upload id.
async fn begin_review(w: &World, name: &str, size: u64) -> String {
    let (status, body) = begin(
        w,
        &w.lena_s,
        json!({ "purpose": "review", "filename": name, "size": size }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["upload_id"].as_str().unwrap().to_string()
}

/// `(object_key, s3_upload_id)` of a session, read as the owner.
async fn keys(w: &World, upload: &str) -> (String, String) {
    sqlx::query_as(
        "select f.object_key, s.s3_upload_id from app.upload_sessions s \
         join app.files f on f.id = s.file_id where s.id = $1::uuid",
    )
    .bind(upload)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap()
}

/// Put parts into the store as the browser would.
async fn put_parts(w: &World, upload: &str, sizes: &[(u32, u64)]) {
    let (key, s3) = keys(w, upload).await;
    for &(n, size) in sizes {
        w.h.storage()
            .accept_part(&key, &s3, n, &vec![7u8; size as usize]);
    }
}

async fn count(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

fn sha_hex() -> String {
    "ab".repeat(32)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn full_upload_flow_creates_file_and_job(pool: PgPool) {
    let w = world(pool).await;
    let size = 2 * PART + 1000;
    let (status, began) = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "review", "filename": "hero.mp4", "size": size }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{began}");
    assert_eq!(began["part_bytes"], json!(PART));
    assert_eq!(began["parts"], json!(3));
    assert_eq!(began["expires_at"], json!("2026-12-08T09:00:00Z"));
    let upload = began["upload_id"].as_str().unwrap();
    let file = began["file_id"].as_str().unwrap();

    let (status, signed) = call(
        &w,
        Method::POST,
        &format!("/api/uploads/{upload}/parts"),
        &w.lena_s,
        Some(json!({ "parts": [1, 2, 3] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{signed}");
    let parts = signed["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 3);
    for (i, p) in parts.iter().enumerate() {
        assert_eq!(p["number"], json!(i + 1));
        assert!(p["url"].as_str().unwrap().starts_with("memory://"));
        assert_eq!(p["expires_at"], json!("2026-12-01T10:00:00Z"));
    }

    put_parts(&w, upload, &[(1, PART), (2, PART), (3, 1000)]).await;
    let (status, done) = call(
        &w,
        Method::POST,
        &format!("/api/uploads/{upload}/complete"),
        &w.lena_s,
        Some(json!({ "sha256": sha_hex() })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done, json!({ "file_id": file, "status": "uploaded" }));

    let (file_status, claimed): (String, Option<Vec<u8>>) =
        sqlx::query_as("select status, sha256_claimed from app.files where id = $1::uuid")
            .bind(file)
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(file_status, "uploaded");
    assert_eq!(claimed, Some(vec![0xab; 32]));
    let jobs = count(
        &w,
        &format!("select count(*) from app.jobs where kind = 'process_video' and payload->>'file_id' = '{file}'"),
    )
    .await;
    assert_eq!(jobs, 1);
    let (key, _) = keys(&w, upload).await;
    assert_eq!(
        w.h.storage().object(&key).map(|b| b.len() as u64),
        Some(size)
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn size_mismatch_aborts(pool: PgPool) {
    let w = world(pool).await;
    let upload = begin_review(&w, "hero.mov", PART + 10).await;
    // Part 1 is one byte short; the total is still the declared size.
    put_parts(&w, &upload, &[(1, PART - 1), (2, 11)]).await;
    let res = call(
        &w,
        Method::POST,
        &format!("/api/uploads/{upload}/complete"),
        &w.lena_s,
        Some(json!({})),
    )
    .await;
    assert_eq!(res, refused("size_mismatch"));

    let (session, file): (String, String) = sqlx::query_as(
        "select s.status, f.status from app.upload_sessions s join app.files f on f.id = s.file_id \
         where s.id = $1::uuid",
    )
    .bind(&upload)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!((session.as_str(), file.as_str()), ("aborted", "rejected"));
    assert_eq!(count(&w, "select count(*) from app.jobs").await, 0);
    let (key, s3) = keys(&w, &upload).await;
    assert_eq!(
        w.h.storage().list_parts(&key, &s3).await,
        Err(StorageError::NoSuchUpload),
        "the multipart upload is aborted in storage"
    );
    // A later complete keeps refusing.
    let again = call(
        &w,
        Method::POST,
        &format!("/api/uploads/{upload}/complete"),
        &w.lena_s,
        Some(json!({})),
    )
    .await;
    assert_eq!(again, refused("upload_not_active"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn missing_part_is_parts_missing(pool: PgPool) {
    let w = world(pool).await;
    let upload = begin_review(&w, "hero.mp4", PART + 10).await;
    put_parts(&w, &upload, &[(1, PART)]).await;
    let res = call(
        &w,
        Method::POST,
        &format!("/api/uploads/{upload}/complete"),
        &w.lena_s,
        Some(json!({})),
    )
    .await;
    assert_eq!(res, refused("parts_missing"));
    assert_eq!(
        count(
            &w,
            "select count(*) from app.upload_sessions where status = 'aborted'"
        )
        .await,
        1
    );
    assert_eq!(count(&w, "select count(*) from app.jobs").await, 0);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn someone_elses_upload_is_404(pool: PgPool) {
    let w = world(pool).await;
    let upload = begin_review(&w, "hero.mp4", 1000).await;
    let unknown = Uuid::now_v7().to_string();
    let mut bodies = Vec::new();
    for (session, id) in [
        (&w.omar_s, upload.as_str()),
        (&w.riya_s, upload.as_str()),
        (&w.lena_s, unknown.as_str()),
        (&w.lena_s, "not-a-uuid"),
    ] {
        let cookie = Some(session.as_str());
        let requests = [
            (Method::GET, format!("/api/uploads/{id}"), None),
            (
                Method::POST,
                format!("/api/uploads/{id}/parts"),
                Some(json!({ "parts": [1] })),
            ),
            (
                Method::POST,
                format!("/api/uploads/{id}/complete"),
                Some(json!({})),
            ),
            (Method::DELETE, format!("/api/uploads/{id}"), None),
        ];
        for (method, uri, body) in requests {
            let res = w.h.call(method.clone(), &uri, cookie, body).await;
            let (status, bytes) = raw(res).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {uri}");
            bodies.push(bytes);
        }
    }
    assert!(
        bodies.windows(2).all(|b| b[0] == b[1]),
        "byte-identical 404s"
    );
    // Nothing happened to Lena's session.
    assert_eq!(
        count(
            &w,
            "select count(*) from app.upload_sessions where status = 'active'"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_lead_uploads_brief_only(pool: PgPool) {
    let w = world(pool).await;
    for purpose in ["review", "final"] {
        let res = begin(
            &w,
            &w.riya_s,
            json!({ "purpose": purpose, "filename": "hero.mp4", "size": 1000 }),
        )
        .await;
        assert_eq!(res, not_found(), "{purpose}");
    }
    let (status, body) = begin(
        &w,
        &w.riya_s,
        json!({ "purpose": "brief", "filename": "brand-guide.pdf", "size": 1000, "note": "Fonts on p. 4" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["parts"], json!(1));
    // A brief has no version or slot.
    let res = begin(
        &w,
        &w.riya_s,
        json!({ "purpose": "brief", "filename": "a.pdf", "size": 10, "version_id": Uuid::now_v7() }),
    )
    .await;
    assert_eq!(res.0, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.1);
    assert_eq!(count(&w, "select count(*) from app.files").await, 1);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn part_batch_limits(pool: PgPool) {
    let w = world(pool).await;
    let upload = begin_review(&w, "long.mov", 60 * PART).await;
    let uri = format!("/api/uploads/{upload}/parts");
    let fifty_one: Vec<u32> = (1..=51).collect();
    for parts in [
        json!(fifty_one),
        json!([]),
        json!([0]),
        json!([61]),
        json!([2, 2]),
    ] {
        let res = call(
            &w,
            Method::POST,
            &uri,
            &w.lena_s,
            Some(json!({ "parts": parts })),
        )
        .await;
        assert_eq!(res, refused("bad_part_numbers"), "{parts}");
    }
    let fifty: Vec<u32> = (11..=60).collect();
    let (status, body) = call(
        &w,
        Method::POST,
        &uri,
        &w.lena_s,
        Some(json!({ "parts": fifty })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["parts"].as_array().unwrap().len(), 50);
    let res = call(
        &w,
        Method::POST,
        &uri,
        &w.lena_s,
        Some(json!({ "parts": "1" })),
    )
    .await;
    assert_eq!(res.0, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn resume_lists_done_parts(pool: PgPool) {
    let w = world(pool).await;
    let upload = begin_review(&w, "hero.mp4", 2 * PART + 5).await;
    put_parts(&w, &upload, &[(1, PART), (3, 5)]).await;
    let (status, body) = call(
        &w,
        Method::GET,
        &format!("/api/uploads/{upload}"),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({
            "upload_id": upload,
            "file_id": body["file_id"],
            "project_id": w.p1,
            "purpose": "review",
            "status": "active",
            "parts_done": [1, 3],
            "parts": 3,
            "part_bytes": PART,
            "size": 2 * PART + 5,
            "original_name": "hero.mp4",
            "expires_at": "2026-12-08T09:00:00Z",
        })
    );

    let (status, mine) = call(&w, Method::GET, "/api/me/uploads", &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let mine = mine.as_array().unwrap();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0]["upload_id"], json!(upload));
    assert_eq!(mine[0]["original_name"], json!("hero.mp4"));
    let (_, other) = call(
        &w,
        Method::GET,
        &format!("/api/me/uploads?project={}", w.p2),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(other, json!([]));
    let (_, same) = call(
        &w,
        Method::GET,
        &format!("/api/me/uploads?project={}", w.p1),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(same.as_array().unwrap().len(), 1);
    // Someone else's list does not show it.
    let (_, omar) = call(&w, Method::GET, "/api/me/uploads", &w.omar_s, None).await;
    assert_eq!(omar, json!([]));

    // Past its expiry it is no longer offered.
    w.h.clock.set(t0() + chrono::Duration::days(8));
    let (_, later) = call(&w, Method::GET, "/api/me/uploads", &w.lena_s, None).await;
    assert_eq!(later, json!([]));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn complete_twice_same_answer(pool: PgPool) {
    let w = world(pool).await;
    let upload = begin_review(&w, "still.png", 2000).await;
    put_parts(&w, &upload, &[(1, 2000)]).await;
    let uri = format!("/api/uploads/{upload}/complete");
    let first =
        w.h.call(Method::POST, &uri, Some(&w.lena_s), Some(json!({})))
            .await;
    let first = raw(first).await;
    let second =
        w.h.call(Method::POST, &uri, Some(&w.lena_s), Some(json!({})))
            .await;
    let second = raw(second).await;
    assert_eq!(first.0, StatusCode::OK);
    assert_eq!(first, second);
    assert_eq!(
        count(
            &w,
            "select count(*) from app.jobs where kind = 'process_image'"
        )
        .await,
        1
    );
    assert_eq!(
        count(
            &w,
            "select count(*) from app.audit_events where action = 'file.uploaded'"
        )
        .await,
        1
    );
    // The browser hash was missing: verified on the server only.
    assert_eq!(
        count(
            &w,
            "select count(*) from app.files where 'client_hash_missing' = any(flags)"
        )
        .await,
        1
    );
    // Aborting a completed upload is refused.
    let res = call(
        &w,
        Method::DELETE,
        &format!("/api/uploads/{upload}"),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(res, refused("upload_not_active"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn abort_cancels_and_completing_is_409(pool: PgPool) {
    let w = world(pool).await;
    let upload = begin_review(&w, "hero.mp4", 1000).await;
    let (key, s3) = keys(&w, &upload).await;
    let res =
        w.h.call(
            Method::DELETE,
            &format!("/api/uploads/{upload}"),
            Some(&w.lena_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        w.h.storage().list_parts(&key, &s3).await,
        Err(StorageError::NoSuchUpload)
    );
    let (_, mine) = call(&w, Method::GET, "/api/me/uploads", &w.lena_s, None).await;
    assert_eq!(mine, json!([]));

    let other = begin_review(&w, "cut.mp4", 1000).await;
    sqlx::query(
        "update app.upload_sessions set status = 'completing', completing_since = now() where id = $1::uuid",
    )
    .bind(&other)
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let res = call(
        &w,
        Method::DELETE,
        &format!("/api/uploads/{other}"),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(
        res,
        (
            StatusCode::CONFLICT,
            json!({ "error": "upload_completing" })
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn begin_validates_version_and_slot(pool: PgPool) {
    let w = world(pool).await;
    let (status, version) = call(
        &w,
        Method::POST,
        &format!("/api/projects/{}/versions", w.p1),
        &w.lena_s,
        Some(json!({ "milestone_id": w.review, "kind": "review" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{version}");
    let vid = version["id"].as_str().unwrap();
    // A new slot by name, then the same name finds it again (ignoring case).
    let (status, first) = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "review", "filename": "a.mp4", "size": 10, "version_id": vid, "slot_name": "Hero 16:9" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    let slot = first["slot_id"].as_str().unwrap().to_string();
    let (status, second) = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "review", "filename": "b.mp4", "size": 10, "version_id": vid, "slot_name": "hero 16:9" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{second}");
    assert_eq!(second["slot_id"], json!(slot));
    assert_eq!(count(&w, "select count(*) from app.slots").await, 1);
    // Wrong purpose for the version, an unknown slot, a slot without a version.
    let res = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "final", "filename": "a.mp4", "size": 10, "version_id": vid, "slot_id": slot }),
    )
    .await;
    assert_eq!(res, refused("file_purpose_mismatch"));
    let res = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "review", "filename": "a.mp4", "size": 10, "version_id": vid, "slot_id": Uuid::now_v7() }),
    )
    .await;
    assert_eq!(res, refused("slot_not_found"));
    let res = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "review", "filename": "a.mp4", "size": 10, "slot_name": "X" }),
    )
    .await;
    assert_eq!(res.0, StatusCode::BAD_REQUEST);
    // A version of another project is the uniform 404.
    let res = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "review", "filename": "a.mp4", "size": 10, "version_id": Uuid::now_v7(), "slot_id": slot }),
    )
    .await;
    assert_eq!(res, not_found());
    // Classification refusals are 422s and leave no file behind.
    for (name, size, code) in [
        ("a.txt", 10_u64, "unsupported_type"),
        ("a.mp4", 0, "empty_file"),
        ("a.mp4", 2 * 1024 * MIB + 1, "file_too_large"),
        ("a.exr", 2 * 1024 * MIB + 1, "file_too_large"),
        ("a.glb", 10 * 1024 * MIB + 1, "file_too_large"),
    ] {
        let res = begin(
            &w,
            &w.lena_s,
            json!({ "purpose": "review", "filename": name, "size": size }),
        )
        .await;
        assert_eq!(res, refused(code), "{name}");
    }
    assert_eq!(count(&w, "select count(*) from app.files").await, 2);
    let _ = w.lena;
}

/// A draft of the review milestone, made by Lena; its id.
async fn draft(w: &World) -> String {
    let (status, version) = call(
        w,
        Method::POST,
        &format!("/api/projects/{}/versions", w.p1),
        &w.lena_s,
        Some(json!({ "milestone_id": w.review, "kind": "review" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{version}");
    version["id"].as_str().unwrap().to_string()
}

/// Begin an upload of `size` bytes into `slot` of the draft; `(upload, file, slot)`.
async fn begin_into(w: &World, s: &str, vid: &str, slot: &str, size: u64) -> (String, String) {
    let (status, body) = begin(
        w,
        s,
        json!({ "purpose": "review", "filename": "cut.mp4", "size": size, "version_id": vid, "slot_name": slot }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    (
        body["upload_id"].as_str().unwrap().to_string(),
        body["file_id"].as_str().unwrap().to_string(),
    )
}

async fn complete_one(w: &World, s: &str, upload: &str, size: u64) -> (StatusCode, Value) {
    put_parts(w, upload, &[(1, size)]).await;
    call(
        w,
        Method::POST,
        &format!("/api/uploads/{upload}/complete"),
        s,
        Some(json!({})),
    )
    .await
}

async fn share(w: &World, vid: &str) -> (StatusCode, Value) {
    w.h.share(
        &format!("/api/projects/{}/versions/{vid}/share", w.p1),
        &w.lena_s,
    )
    .await
}

async fn all_files_ready(w: &World) {
    sqlx::query(
        "update app.files set status = 'ready', ready_at = now() where status = 'uploaded'",
    )
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    // As the worker leaves it: its run ended with the file.
    sqlx::query("update app.jobs set status = 'succeeded' where status = 'queued'")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
}

async fn version(w: &World, vid: &str) -> Value {
    let (status, v) = call(
        w,
        Method::GET,
        &format!("/api/projects/{}/versions/{vid}", w.p1),
        &w.omar_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

/// Critique M2: a draft is not shared while a file is still on its way to it, whoever sends it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_half_arrived_draft_is_not_shared(pool: PgPool) {
    let w = world(pool).await;
    let vid = draft(&w).await;
    let (first, file) = begin_into(&w, &w.lena_s, &vid, "Hero", 1000).await;
    let (status, done) = complete_one(&w, &w.lena_s, &first, 1000).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    // The end of the upload put the file in the version: no second call was needed.
    let v = version(&w, &vid).await;
    assert_eq!(v["items"][0]["file"]["id"], json!(file));
    assert!(v.get("uploading").is_none());
    all_files_ready(&w).await;
    // Omar, in another browser, still sends the second item.
    let (second, _) = begin_into(&w, &w.omar_s, &vid, "Still", 1000).await;
    assert_eq!(version(&w, &vid).await["uploading"], json!(["Omar"]));
    assert_eq!(share(&w, &vid).await, refused("upload_unfinished"));
    // Lena still sees no session of Omar's; the client is told nothing.
    let (_, mine) = call(&w, Method::GET, "/api/me/uploads", &w.lena_s, None).await;
    assert_eq!(mine, json!([]));
    let (status, _) = complete_one(&w, &w.omar_s, &second, 1000).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(share(&w, &vid).await, refused("files_not_ready"));
    all_files_ready(&w).await;
    let (status, body) = share(&w, &vid).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        version(&w, &vid).await["items"].as_array().unwrap().len(),
        2
    );
    // A shared version takes no more files, and says so before anything is sent.
    let (status, body) = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "review", "filename": "cut.mp4", "size": 10, "version_id": vid, "slot_name": "Hero" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
}

/// A10: a QC note on a file never locks it in the draft. The artist's new file for the same item
/// goes in at the end of its upload (no second call), the item keeps its row, and the note stays
/// on the file it was written on. When the version no longer takes the file, the answer says so.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_qc_note_never_locks_a_file_in_the_draft(pool: PgPool) {
    let w = world(pool).await;
    let vid = draft(&w).await;
    let (first, old_file) = begin_into(&w, &w.lena_s, &vid, "Hero", 1000).await;
    let (status, _) = complete_one(&w, &w.lena_s, &first, 1000).await;
    assert_eq!(status, StatusCode::OK);
    let item: Uuid =
        sqlx::query_scalar("select id from app.version_items where version_id = $1::uuid")
            .bind(&vid)
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    // "Needs work": the checker's note on the file.
    let note =
        w.h.studio
            .comment(NewComment::studio(item, w.lena))
            .await
            .unwrap();
    // The fix, into the same item: accepted at the start, attached at the end.
    let (second, new_file) = begin_into(&w, &w.omar_s, &vid, "Hero", 2000).await;
    let (status, done) = complete_one(&w, &w.omar_s, &second, 2000).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert!(done.get("not_attached").is_none(), "{done}");
    let v = version(&w, &vid).await;
    let items = v["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{v}");
    assert_eq!(items[0]["file"]["id"], json!(new_file));
    let (kept, on_file): (Uuid, Uuid) =
        sqlx::query_as("select c.version_item_id, c.file_id from app.comments c where c.id = $1")
            .bind(note)
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(kept, item, "the item keeps its row and its note");
    assert_eq!(
        on_file.to_string(),
        old_file,
        "the note stays on the file it was written on"
    );

    // A version that stopped taking files while one was on its way: the end says so.
    let (third, _) = begin_into(&w, &w.omar_s, &vid, "Still", 1000).await;
    sqlx::query(
        "update app.versions set ever_shared = true, visibility = 'shared', client_number = 1, \
         shared_at = now() where id = $1::uuid",
    )
    .bind(&vid)
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let (status, done) = complete_one(&w, &w.omar_s, &third, 1000).await;
    assert_eq!(status, StatusCode::OK, "{done}");
    assert_eq!(done["not_attached"], json!("version_frozen"), "{done}");
    // Asking again gives the same answer.
    let (_, again) = call(
        &w,
        Method::POST,
        &format!("/api/uploads/{third}/complete"),
        &w.omar_s,
        Some(json!({})),
    )
    .await;
    assert_eq!(again["not_attached"], json!("not_attached"), "{again}");
}

/// A cancelled or expired upload holds nothing up, and a Lead may stop waiting for one.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_lead_may_stop_waiting_for_an_upload(pool: PgPool) {
    let w = world(pool).await;
    let vid = draft(&w).await;
    let (first, _) = begin_into(&w, &w.lena_s, &vid, "Hero", 1000).await;
    complete_one(&w, &w.lena_s, &first, 1000).await;
    all_files_ready(&w).await;
    // Cancelled by its own person.
    let (cancelled, _) = begin_into(&w, &w.omar_s, &vid, "Still", 1000).await;
    assert_eq!(share(&w, &vid).await, refused("upload_unfinished"));
    let uri = format!("/api/uploads/{cancelled}");
    call(&w, Method::DELETE, &uri, &w.omar_s, None).await;
    assert!(version(&w, &vid).await.get("uploading").is_none());
    // Left unfinished: the Lead stops waiting.
    let (left, _) = begin_into(&w, &w.omar_s, &vid, "Still", 1000).await;
    let stop = format!("/api/projects/{}/versions/{vid}/stop-uploads", w.p1);
    assert_eq!(
        call(&w, Method::POST, &stop, &w.riya_s, None).await,
        not_found(),
        "never a client"
    );
    assert_eq!(
        call(&w, Method::POST, &stop, &w.lena_s, None).await,
        (StatusCode::OK, json!({ "stopped": 1 }))
    );
    assert_eq!(
        call(&w, Method::POST, &stop, &w.lena_s, None).await,
        (StatusCode::OK, json!({ "stopped": 0 }))
    );
    assert_eq!(
        count(
            &w,
            "select count(*) from app.audit_events where action = 'version.uploads_stopped'"
        )
        .await,
        1
    );
    assert_eq!(
        complete_one(&w, &w.omar_s, &left, 1000).await,
        refused("upload_expired")
    );
    let (status, body) = share(&w, &vid).await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

/// The race: a share and the end of an upload at the same moment. Whichever goes first, the
/// client never gets the version without a file that was on its way to it.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_share_never_slips_in_at_the_end_of_an_upload(pool: PgPool) {
    let w = world(pool).await;
    for round in 0..12 {
        let vid = draft(&w).await;
        let (first, _) = begin_into(&w, &w.lena_s, &vid, "Hero", 1000).await;
        complete_one(&w, &w.lena_s, &first, 1000).await;
        all_files_ready(&w).await;
        let (second, file) = begin_into(&w, &w.omar_s, &vid, "Still", 1000).await;
        put_parts(&w, &second, &[(1, 1000)]).await;
        let uri = format!("/api/uploads/{second}/complete");
        let ((done, _), (shared, body)) = tokio::join!(
            call(&w, Method::POST, &uri, &w.omar_s, Some(json!({}))),
            async {
                tokio::time::sleep(Duration::from_millis(round * 2)).await;
                share(&w, &vid).await
            }
        );
        assert_eq!(done, StatusCode::OK);
        // The second file is never ready here, so no share may succeed at all.
        assert_eq!(shared, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(
            ["upload_unfinished", "files_not_ready"].contains(&body["error"].as_str().unwrap()),
            "{body}"
        );
        let v = version(&w, &vid).await;
        let items = v["items"].as_array().unwrap();
        assert!(items.iter().any(|i| i["file"]["id"] == json!(file)), "{v}");
        // The next round's draft needs this one out of the way.
        let uri = format!("/api/projects/{}/versions/{vid}", w.p1);
        call(&w, Method::DELETE, &uri, &w.lena_s, None).await;
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn archived_project_refuses_uploads(pool: PgPool) {
    let w = world(pool).await;
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    for (s, purpose, name) in [
        (&w.lena_s, "review", "hero.mp4"),
        (&w.lena_s, "final", "master.mov"),
        (&w.riya_s, "brief", "brief.pdf"),
    ] {
        let res = begin(
            &w,
            s,
            json!({ "purpose": purpose, "filename": name, "size": 1000 }),
        )
        .await;
        assert_eq!(res, refused("project_archived"), "{purpose}");
    }
    assert_eq!(count(&w, "select count(*) from app.files").await, 0);
    assert_eq!(
        count(&w, "select count(*) from app.upload_sessions").await,
        0
    );
}

/// A store that fails every call while `down` is set, and is a `MemoryStore` otherwise.
struct Switch {
    inner: Arc<MemoryStore>,
    down: AtomicBool,
}

impl Switch {
    fn check(&self) -> Result<(), StorageError> {
        if self.down.load(Ordering::SeqCst) {
            Err(StorageError::Unavailable(
                "X-Amz-Signature=secret connection refused".into(),
            ))
        } else {
            Ok(())
        }
    }
}

#[async_trait]
impl ObjectStore for Switch {
    async fn create_multipart(&self, key: &str, ct: &str) -> Result<String, StorageError> {
        self.check()?;
        self.inner.create_multipart(key, ct).await
    }
    async fn presign_part(
        &self,
        key: &str,
        upload_id: &str,
        part: u32,
        content_length: u64,
        ttl: Duration,
        now: DateTime<Utc>,
    ) -> Result<Presigned, StorageError> {
        self.check()?;
        self.inner
            .presign_part(key, upload_id, part, content_length, ttl, now)
            .await
    }
    async fn list_parts(&self, key: &str, upload_id: &str) -> Result<Vec<PartInfo>, StorageError> {
        self.check()?;
        self.inner.list_parts(key, upload_id).await
    }
    async fn complete_multipart(
        &self,
        key: &str,
        upload_id: &str,
        parts: &[PartInfo],
    ) -> Result<(), StorageError> {
        self.check()?;
        self.inner.complete_multipart(key, upload_id, parts).await
    }
    async fn abort_multipart(&self, key: &str, upload_id: &str) -> Result<(), StorageError> {
        self.check()?;
        self.inner.abort_multipart(key, upload_id).await
    }
    async fn head(&self, key: &str) -> Result<Option<ObjectMeta>, StorageError> {
        self.check()?;
        self.inner.head(key).await
    }
    async fn presign_get(
        &self,
        key: &str,
        ttl: Duration,
        now: DateTime<Utc>,
        ct: &str,
        disposition: Disposition,
    ) -> Result<Presigned, StorageError> {
        self.check()?;
        self.inner.presign_get(key, ttl, now, ct, disposition).await
    }
    async fn get_range(
        &self,
        key: &str,
        start: u64,
        end: u64,
    ) -> Result<bytes::Bytes, StorageError> {
        self.check()?;
        self.inner.get_range(key, start, end).await
    }
    async fn put_file(&self, key: &str, path: &Path, ct: &str) -> Result<(), StorageError> {
        self.check()?;
        self.inner.put_file(key, path, ct).await
    }
    async fn delete(&self, key: &str) -> Result<(), StorageError> {
        self.check()?;
        self.inner.delete(key).await
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn storage_down_is_503_and_nothing_written(pool: PgPool) {
    let mut w = world(pool).await;
    let switch = Arc::new(Switch {
        inner: w.h.storage.clone(),
        down: AtomicBool::new(true),
    });
    w.h.app = build_app(AppState {
        db: w.h.db.app.clone(),
        live: api::live::Hub::new(w.h.db.app.clone()),
        config: Arc::new(api::Config::test_default()),
        clock: w.h.clock.clone(),
        email: Arc::new(w.h.email.clone()),
        whatsapp: Arc::new(w.h.wa.clone()),
        google: w.h.google.clone(),
        storage: switch.clone(),
        sales: std::sync::Arc::new(api::sales_deps::SalesDeps::fake()),
        assistant: api::state::AssistantDeps::not_configured(),
    });
    let body = json!({ "purpose": "review", "filename": "hero.mp4", "size": 1000 });
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/projects/{}/uploads", w.p1),
            Some(&w.lena_s),
            Some(body),
        )
        .await;
    let (status, bytes) = raw(res).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        bytes,
        br#"{"error":"storage_unavailable"}"#.to_vec(),
        "no storage detail leaks"
    );
    assert_eq!(count(&w, "select count(*) from app.files").await, 0);
    assert_eq!(
        count(&w, "select count(*) from app.upload_sessions").await,
        0
    );

    // Up again: begin works; down during complete is a retryable 503 with no job.
    switch.down.store(false, Ordering::SeqCst);
    let upload = begin_review(&w, "hero.mp4", 1000).await;
    put_parts(&w, &upload, &[(1, 1000)]).await;
    switch.down.store(true, Ordering::SeqCst);
    let uri = format!("/api/uploads/{upload}/complete");
    let res = call(&w, Method::POST, &uri, &w.lena_s, Some(json!({}))).await;
    assert_eq!(
        res,
        (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({ "error": "storage_unavailable" })
        )
    );
    let res = call(
        &w,
        Method::POST,
        &format!("/api/uploads/{upload}/parts"),
        &w.lena_s,
        Some(json!({ "parts": [1] })),
    )
    .await;
    assert_eq!(
        res.0,
        StatusCode::UNPROCESSABLE_ENTITY,
        "no new parts while completing: {}",
        res.1
    );
    assert_eq!(count(&w, "select count(*) from app.jobs").await, 0);
    switch.down.store(false, Ordering::SeqCst);
    let (status, _) = call(&w, Method::POST, &uri, &w.lena_s, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(count(&w, "select count(*) from app.jobs").await, 1);
}
