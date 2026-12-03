//! Plan 3 gate review, request side: neutral slot names and slot removal, unattached uploads,
//! a new version from another, `created_by_me`, `exr_view`, the client's archived flag, finals
//! off the client's versions list, the reprocess exclusion, file deletes, attach validation,
//! archived-project refusals, the brief byte budget and the final-only uploader.

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::{MemberStatus, NewFile, NewVersion};
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

struct World {
    h: Harness,
    p1: ProjectId,
    p2: ProjectId,
    review: MilestoneId,
    delivery: MilestoneId,
    lena: UserId,
    arun: UserId,
    lena_s: String,
    arun_s: String,
    riya_s: String,
}

async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let lena = h
        .studio
        .staff("Lena", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    let arun = h
        .studio
        .staff("Arun", "arun@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let p1 = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let p2 = h.studio.project(company, "KES-2", "Beta").await.unwrap();
    h.studio.assign(p1, arun).await.unwrap();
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
    let delivery = h
        .studio
        .milestone(
            p1,
            1,
            "Final delivery",
            MilestoneKind::Delivery,
            d(12, 11),
            d(12, 15),
        )
        .await
        .unwrap();
    World {
        lena_s: h.session_for(lena).await,
        arun_s: h.session_for(arun).await,
        riya_s: h.session_for(riya).await,
        h,
        p1,
        p2,
        review,
        delivery,
        lena,
        arun,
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

fn refused(code: &str) -> (StatusCode, Value) {
    (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code }))
}

fn not_found() -> (StatusCode, Value) {
    (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
}

async fn scalar_i64(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

async fn new_version(w: &World, s: &str, milestone: MilestoneId, kind: &str) -> String {
    let (status, body) = call(
        w,
        Method::POST,
        &format!("/api/projects/{}/versions", w.p1),
        s,
        Some(json!({ "milestone_id": milestone, "kind": kind })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_string()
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

async fn slot_names(w: &World, milestone: MilestoneId) -> Vec<String> {
    sqlx::query_scalar(
        "select name from app.slots where milestone_id = $1 and deleted_at is null order by position",
    )
    .bind(milestone.as_uuid())
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap()
}

// ---------------------------------------------------------------------------------------------
// P-1 / F-1 / S-1 / QA3-2: neutral default names, slot removal; final.upload-only uploader
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn upload_without_a_slot_gets_a_neutral_name_never_the_file_name(pool: PgPool) {
    let w = world(pool).await;
    let v = new_version(&w, &w.lena_s, w.review, "review").await;
    let mut slots = Vec::new();
    for name in ["arun_hero_v3_FINAL.mp4", "arun_hero_v3_FINAL.mov"] {
        let (status, body) = begin(
            &w,
            &w.lena_s,
            json!({ "purpose": "review", "filename": name, "size": 10, "version_id": v }),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{body}");
        slots.push(
            body["slot_id"]
                .as_str()
                .expect("a slot is made")
                .to_string(),
        );
    }
    assert_ne!(
        slots[0], slots[1],
        "same-stem files never collide into one slot"
    );
    assert_eq!(slot_names(&w, w.review).await, ["Item 1", "Item 2"]);

    let f = new_version(&w, &w.lena_s, w.delivery, "final").await;
    let (status, body) = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "final", "filename": "studio_042_master.mov", "size": 10, "version_id": f }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(slot_names(&w, w.delivery).await, ["Final file 1"]);
}

/// Two uploads begun at the same moment (two people, or two tabs) each get their own new item:
/// the neutral name is chosen under the project lock, so neither is refused `slot_name_taken`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn uploads_begun_at_once_get_two_neutral_items(pool: PgPool) {
    let w = world(pool).await;
    let v = new_version(&w, &w.lena_s, w.review, "review").await;
    for round in 0..5 {
        let body = |name: &str| json!({ "purpose": "review", "filename": name, "size": 10, "version_id": v });
        let (a, b) = tokio::join!(
            begin(&w, &w.lena_s, body("a.mp4")),
            begin(&w, &w.lena_s, body("b.mp4"))
        );
        assert_eq!(a.0, StatusCode::CREATED, "round {round}: {}", a.1);
        assert_eq!(b.0, StatusCode::CREATED, "round {round}: {}", b.1);
        assert_ne!(a.1["slot_id"], b.1["slot_id"], "round {round}");
    }
    let names = slot_names(&w, w.review).await;
    let expected: Vec<String> = (1..=10).map(|n| format!("Item {n}")).collect();
    assert_eq!(names, expected);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_final_only_uploader_names_and_renames_masters(pool: PgPool) {
    let w = world(pool).await;
    let role =
        w.h.studio
            .role(
                Side::Studio,
                "Finisher",
                Some(ProjectScope::Assigned),
                &[Cap::ProjectView, Cap::FinalUpload],
            )
            .await
            .unwrap();
    let fin =
        w.h.studio
            .staff("Fin", "fin@xperie.nz", role)
            .await
            .unwrap();
    w.h.studio.assign(w.p1, fin).await.unwrap();
    let fin_s = w.h.session_for(fin).await;
    let f = new_version(&w, &fin_s, w.delivery, "final").await;
    let (status, body) = begin(
        &w,
        &fin_s,
        json!({ "purpose": "final", "filename": "m.mov", "size": 10, "version_id": f, "slot_name": "Hero film" }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let slot = body["slot_id"].as_str().unwrap().to_string();
    let uri = format!(
        "/api/projects/{}/milestones/{}/slots/{slot}",
        w.p1, w.delivery
    );
    let res = call(
        &w,
        Method::PATCH,
        &uri,
        &fin_s,
        Some(json!({ "name": "Hero film 16:9" })),
    )
    .await;
    assert_eq!(res.0, StatusCode::NO_CONTENT, "{}", res.1);
    assert_eq!(slot_names(&w, w.delivery).await, ["Hero film 16:9"]);
    // Not on a review milestone.
    let review_slot =
        w.h.studio
            .slot(w.review, 0, "Shot 1", w.lena)
            .await
            .unwrap();
    let uri = format!(
        "/api/projects/{}/milestones/{}/slots/{review_slot}",
        w.p1, w.review
    );
    assert_eq!(
        call(
            &w,
            Method::PATCH,
            &uri,
            &fin_s,
            Some(json!({ "name": "x" }))
        )
        .await,
        not_found()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn slot_delete_refuses_a_slot_in_use_and_frees_its_name(pool: PgPool) {
    let w = world(pool).await;
    let slots_uri = format!("/api/projects/{}/milestones/{}/slots", w.p1, w.review);
    let (_, hero) = call(
        &w,
        Method::POST,
        &slots_uri,
        &w.lena_s,
        Some(json!({ "name": "Hero" })),
    )
    .await;
    let hero = hero["id"].as_str().unwrap().to_string();
    let v = new_version(&w, &w.lena_s, w.review, "review").await;
    let file =
        w.h.studio
            .file(NewFile::ready(w.p1, "review", "a.mp4", w.lena))
            .await
            .unwrap();
    let item_uri = format!("/api/projects/{}/versions/{v}/items/{hero}", w.p1);
    let (status, _) = call(
        &w,
        Method::PUT,
        &item_uri,
        &w.lena_s,
        Some(json!({ "file_id": file })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let slot_uri = format!("{slots_uri}/{hero}");
    assert_eq!(
        call(&w, Method::DELETE, &slot_uri, &w.lena_s, None).await,
        refused("slot_in_use")
    );
    // Another project's path and a client: the uniform 404.
    let other = format!(
        "/api/projects/{}/milestones/{}/slots/{hero}",
        w.p2, w.review
    );
    assert_eq!(
        call(&w, Method::DELETE, &other, &w.lena_s, None).await,
        not_found()
    );
    assert_eq!(
        call(&w, Method::DELETE, &slot_uri, &w.riya_s, None).await,
        not_found()
    );

    // Held only by a deleted draft version: removable, the draft's history keeps its item.
    let (status, _) = call(
        &w,
        Method::DELETE,
        &format!("/api/projects/{}/versions/{v}", w.p1),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = call(&w, Method::DELETE, &slot_uri, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.version_items").await,
        1
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.audit_events where action = 'slot.deleted'"
        )
        .await,
        1
    );
    let (_, listed) = call(&w, Method::GET, &slots_uri, &w.lena_s, None).await;
    assert_eq!(listed, json!([]));
    assert_eq!(
        call(&w, Method::DELETE, &slot_uri, &w.lena_s, None).await,
        not_found()
    );
    let (status, body) = call(
        &w,
        Method::POST,
        &slots_uri,
        &w.lena_s,
        Some(json!({ "name": "hero" })),
    )
    .await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "the name is free again: {body}"
    );

    // A slot of an ever-shared version stays.
    let still = w.h.studio.slot(w.review, 5, "Still", w.lena).await.unwrap();
    let f2 =
        w.h.studio
            .file(NewFile::ready(w.p1, "review", "b.mp4", w.lena))
            .await
            .unwrap();
    let mut shared = NewVersion::internal(w.review, 9, w.lena);
    let items = [(still, f2)];
    shared.items = &items;
    shared.shared_as = Some(1);
    w.h.studio.version(shared).await.unwrap();
    let uri = format!("{slots_uri}/{still}");
    assert_eq!(
        call(&w, Method::DELETE, &uri, &w.lena_s, None).await,
        refused("slot_in_use")
    );
}

// ---------------------------------------------------------------------------------------------
// P-3: unattached uploads
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unattached_lists_the_callers_own_files_no_live_version_holds(pool: PgPool) {
    let w = world(pool).await;
    let loose =
        w.h.studio
            .file(NewFile::ready(w.p1, "review", "loose.mp4", w.lena))
            .await
            .unwrap();
    let held =
        w.h.studio
            .file(NewFile::ready(w.p1, "review", "held.mp4", w.lena))
            .await
            .unwrap();
    let mut failed = NewFile::ready(w.p1, "review", "failed.mp4", w.lena);
    failed.status = "failed";
    w.h.studio.file(failed).await.unwrap();
    w.h.studio
        .file(NewFile::ready(w.p1, "review", "aruns.mp4", w.arun))
        .await
        .unwrap();
    w.h.studio
        .file(NewFile::ready(w.p1, "final", "master.mov", w.lena))
        .await
        .unwrap();
    let slot = w.h.studio.slot(w.review, 0, "Hero", w.lena).await.unwrap();
    let mut v = NewVersion::internal(w.review, 1, w.lena);
    let items = [(slot, held)];
    v.items = &items;
    w.h.studio.version(v).await.unwrap();

    let uri = format!("/api/projects/{}/files/unattached?purpose=review", w.p1);
    let (status, body) = call(&w, Method::GET, &uri, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let list = body.as_array().unwrap();
    assert_eq!(list.len(), 1, "{body}");
    assert_eq!(list[0]["file_id"], json!(loose));
    assert_eq!(list[0]["status"], json!("ready"));
    assert_eq!(list[0]["media_kind"], json!("video"));
    assert_eq!(list[0]["size_bytes"], json!(1024));
    assert!(list[0]["uploaded_at"].is_string());
    assert!(list[0].get("original_name").is_none());

    let uri_final = format!("/api/projects/{}/files/unattached?purpose=final", w.p1);
    let (_, body) = call(&w, Method::GET, &uri_final, &w.lena_s, None).await;
    assert_eq!(body.as_array().unwrap().len(), 1);
    assert_eq!(
        call(&w, Method::GET, &uri, &w.riya_s, None).await,
        not_found()
    );
    let bad = format!("/api/projects/{}/files/unattached?purpose=brief", w.p1);
    assert_eq!(
        call(&w, Method::GET, &bad, &w.lena_s, None).await.0,
        StatusCode::BAD_REQUEST
    );
}

// ---------------------------------------------------------------------------------------------
// P-5: a new version from another
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn new_version_carries_every_item_of_another(pool: PgPool) {
    let w = world(pool).await;
    let (a, b) = (
        w.h.studio
            .slot(w.review, 0, "Still 01", w.lena)
            .await
            .unwrap(),
        w.h.studio
            .slot(w.review, 1, "Still 02", w.lena)
            .await
            .unwrap(),
    );
    let (fa, fb) = (
        w.h.studio
            .file(NewFile::ready(w.p1, "review", "a.mp4", w.lena))
            .await
            .unwrap(),
        w.h.studio
            .file(NewFile::ready(w.p1, "review", "b.mp4", w.lena))
            .await
            .unwrap(),
    );
    let mut v1 = NewVersion::internal(w.review, 1, w.lena);
    let items = [(a, fa), (b, fb)];
    v1.items = &items;
    v1.shared_as = Some(1);
    let v1 = w.h.studio.version(v1).await.unwrap();

    let uri = format!("/api/projects/{}/versions", w.p1);
    let (status, v2) = call(
        &w,
        Method::POST,
        &uri,
        &w.lena_s,
        Some(json!({ "milestone_id": w.review, "kind": "review", "copy_items_from": v1 })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{v2}");
    let got: Vec<(Value, Value, Value)> = v2["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["slot_id"].clone(),
                i["file"]["id"].clone(),
                i["carried_from_version_id"].clone(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (json!(a), json!(fa), json!(v1)),
            (json!(b), json!(fb), json!(v1))
        ]
    );
    // A version of another milestone, or none at all.
    let other =
        w.h.studio
            .version(NewVersion::internal(w.delivery, 1, w.lena))
            .await
            .unwrap();
    for source in [other, Uuid::now_v7()] {
        let res = call(
            &w,
            Method::POST,
            &uri,
            &w.lena_s,
            Some(json!({ "milestone_id": w.review, "kind": "review", "copy_items_from": source })),
        )
        .await;
        assert_eq!(res, refused("carry_source_missing"));
    }
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.versions").await,
        3,
        "refusals write nothing"
    );
}

// ---------------------------------------------------------------------------------------------
// P-7, P-8/QA3-7, P-11/F-6: created_by_me, exr_view, the client's archived flag
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn versions_say_created_by_me_and_files_their_exr_view(pool: PgPool) {
    let w = world(pool).await;
    let v = new_version(&w, &w.arun_s, w.review, "review").await;
    let slot = w.h.studio.slot(w.review, 0, "Plate", w.lena).await.unwrap();
    let mut exr = NewFile::ready(w.p1, "review", "plate.exr", w.arun);
    exr.media_kind = "image";
    exr.source_format = "exr";
    let file = w.h.studio.file(exr).await.unwrap();
    sqlx::query("update app.files set exr_view = 'aces_sdr' where id = $1")
        .bind(file)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let uri = format!("/api/projects/{}/versions/{v}/items/{slot}", w.p1);
    let (status, body) = call(
        &w,
        Method::PUT,
        &uri,
        &w.arun_s,
        Some(json!({ "file_id": file })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["created_by_me"], json!(true));
    assert_eq!(body["items"][0]["file"]["exr_view"], json!("aces_sdr"));
    let (_, body) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/versions/{v}", w.p1),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(body["created_by_me"], json!(false));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_client_project_says_whether_it_is_archived(pool: PgPool) {
    let w = world(pool).await;
    let uri = format!("/api/projects/{}", w.p1);
    let (status, body) = call(&w, Method::GET, &uri, &w.riya_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["archived"], json!(false));
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let (_, body) = call(&w, Method::GET, &uri, &w.riya_s, None).await;
    assert_eq!(body["archived"], json!(true));
}

// ---------------------------------------------------------------------------------------------
// QA3-1: released finals are not on the client's versions list
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_versions_leave_out_released_finals(pool: PgPool) {
    let w = world(pool).await;
    let slot =
        w.h.studio
            .slot(w.delivery, 0, "Master 1", w.lena)
            .await
            .unwrap();
    let master =
        w.h.studio
            .file(NewFile::ready(w.p1, "final", "m.mov", w.lena))
            .await
            .unwrap();
    let mut fin = NewVersion::internal(w.delivery, 1, w.lena);
    let items = [(slot, master)];
    fin.items = &items;
    fin.kind = "final";
    fin.released = true;
    let fin = w.h.studio.version(fin).await.unwrap();
    sqlx::query("update app.versions set client_number = 1 where id = $1")
        .bind(fin)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let mut review = NewVersion::internal(w.review, 1, w.lena);
    review.shared_as = Some(1);
    let review = w.h.studio.version(review).await.unwrap();

    let (status, list) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/versions", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [review.to_string()]);
    let one = format!("/api/projects/{}/versions/{fin}", w.p1);
    assert_eq!(
        call(&w, Method::GET, &one, &w.riya_s, None).await,
        not_found()
    );
    let (status, delivery) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/delivery", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        delivery["finals"].as_array().map(Vec::len),
        Some(1),
        "{delivery}"
    );
}

// ---------------------------------------------------------------------------------------------
// B-1: one processing run at a time; B-9: the reprocess capability follows the purpose
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reprocess_waits_for_the_running_job_and_follows_the_purpose(pool: PgPool) {
    let w = world(pool).await;
    let file =
        w.h.studio
            .file(NewFile::ready(w.p1, "review", "a.mp4", w.lena))
            .await
            .unwrap();
    let uri = format!("/api/projects/{}/files/{file}/reprocess", w.p1);
    let (status, _) = call(&w, Method::POST, &uri, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(
        call(&w, Method::POST, &uri, &w.lena_s, None).await,
        (StatusCode::CONFLICT, json!({ "error": "file_processing" }))
    );
    sqlx::query("update app.jobs set status = 'running', lease_token = gen_random_uuid(), lease_expires_at = now() + interval '1 hour'")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(
        call(&w, Method::POST, &uri, &w.lena_s, None).await.0,
        StatusCode::CONFLICT
    );
    sqlx::query(
        "update app.jobs set status = 'succeeded', lease_token = null, lease_expires_at = null",
    )
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(
        call(&w, Method::POST, &uri, &w.lena_s, None).await.0,
        StatusCode::ACCEPTED
    );

    // A final master needs final.upload, not version.upload.
    let role =
        w.h.studio
            .role(
                Side::Studio,
                "Finisher",
                Some(ProjectScope::Assigned),
                &[Cap::ProjectView, Cap::FinalUpload],
            )
            .await
            .unwrap();
    let fin =
        w.h.studio
            .staff("Fin", "fin@xperie.nz", role)
            .await
            .unwrap();
    w.h.studio.assign(w.p1, fin).await.unwrap();
    let fin_s = w.h.session_for(fin).await;
    let master =
        w.h.studio
            .file(NewFile::ready(w.p1, "final", "m.mov", w.lena))
            .await
            .unwrap();
    let m_uri = format!("/api/projects/{}/files/{master}/reprocess", w.p1);
    assert_eq!(
        call(&w, Method::POST, &m_uri, &fin_s, None).await.0,
        StatusCode::ACCEPTED
    );
    assert_eq!(
        call(&w, Method::POST, &uri, &fin_s, None).await,
        not_found()
    );
}

// ---------------------------------------------------------------------------------------------
// B-6 / B-5: deleting a file no live version holds; never mid-upload
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_file_no_live_version_holds_can_be_deleted(pool: PgPool) {
    let w = world(pool).await;
    let loose =
        w.h.studio
            .file(NewFile::ready(w.p1, "review", "loose.mp4", w.lena))
            .await
            .unwrap();
    let held =
        w.h.studio
            .file(NewFile::ready(w.p1, "final", "held.mov", w.lena))
            .await
            .unwrap();
    let mut uploading = NewFile::ready(w.p1, "review", "up.mp4", w.lena);
    uploading.status = "uploading";
    let uploading = w.h.studio.file(uploading).await.unwrap();
    let slot =
        w.h.studio
            .slot(w.delivery, 0, "Master 1", w.lena)
            .await
            .unwrap();
    let mut v = NewVersion::internal(w.delivery, 1, w.lena);
    let items = [(slot, held)];
    v.items = &items;
    v.kind = "final";
    w.h.studio.version(v).await.unwrap();
    let uri = |f: Uuid| format!("/api/projects/{}/files/{f}", w.p1);

    assert_eq!(
        call(&w, Method::DELETE, &uri(loose), &w.riya_s, None).await,
        not_found()
    );
    assert_eq!(
        call(&w, Method::DELETE, &uri(held), &w.lena_s, None).await,
        refused("file_in_version")
    );
    assert_eq!(
        call(&w, Method::DELETE, &uri(uploading), &w.lena_s, None).await,
        refused("upload_in_progress")
    );
    let (status, body) = call(&w, Method::DELETE, &uri(loose), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.audit_events where action = 'file.deleted'"
        )
        .await,
        1
    );
    assert_eq!(
        call(&w, Method::DELETE, &uri(loose), &w.lena_s, None).await,
        not_found()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_brief_mid_upload_cannot_be_deleted(pool: PgPool) {
    let w = world(pool).await;
    let (status, body) = begin(
        &w,
        &w.riya_s,
        json!({ "purpose": "brief", "filename": "b.pdf", "size": 10 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let file = body["file_id"].as_str().unwrap();
    let uri = format!("/api/projects/{}/brief/{file}", w.p1);
    assert_eq!(
        call(&w, Method::DELETE, &uri, &w.riya_s, None).await,
        refused("upload_in_progress")
    );
    assert_eq!(
        call(&w, Method::DELETE, &uri, &w.lena_s, None).await,
        refused("upload_in_progress")
    );
}

// ---------------------------------------------------------------------------------------------
// B-8: only uploaded, processing or ready files are attached
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn items_take_only_attachable_files(pool: PgPool) {
    let w = world(pool).await;
    let v = new_version(&w, &w.lena_s, w.review, "review").await;
    let slot = w.h.studio.slot(w.review, 0, "Hero", w.lena).await.unwrap();
    let uri = format!("/api/projects/{}/versions/{v}/items/{slot}", w.p1);
    for status in ["uploading", "failed", "corrupt", "rejected"] {
        let mut f = NewFile::ready(w.p1, "review", "a.mp4", w.lena);
        f.status = status;
        let file = w.h.studio.file(f).await.unwrap();
        let res = call(
            &w,
            Method::PUT,
            &uri,
            &w.lena_s,
            Some(json!({ "file_id": file })),
        )
        .await;
        assert_eq!(res, refused("file_not_attachable"), "{status}");
    }
    for status in ["uploaded", "processing", "ready"] {
        let mut f = NewFile::ready(w.p1, "review", "a.mp4", w.lena);
        f.status = status;
        let file = w.h.studio.file(f).await.unwrap();
        let res = call(
            &w,
            Method::PUT,
            &uri,
            &w.lena_s,
            Some(json!({ "file_id": file })),
        )
        .await;
        assert_eq!(res.0, StatusCode::OK, "{status}: {}", res.1);
    }
}

// ---------------------------------------------------------------------------------------------
// B-9 / S-7: archived projects refuse watermark changes and upload progress
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn archived_projects_refuse_watermark_changes_and_upload_steps(pool: PgPool) {
    let w = world(pool).await;
    let v = new_version(&w, &w.lena_s, w.review, "review").await;
    let (status, body) = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "review", "filename": "a.mp4", "size": 10 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let upload = body["upload_id"].as_str().unwrap().to_string();
    sqlx::query("update app.projects set archived_at = now() where id = $1")
        .bind(w.p1.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let res = call(
        &w,
        Method::PUT,
        &format!("/api/projects/{}/watermark", w.p1),
        &w.lena_s,
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(res, refused("project_archived"));
    let res = call(
        &w,
        Method::PUT,
        &format!("/api/projects/{}/versions/{v}/watermark", w.p1),
        &w.lena_s,
        Some(json!({ "mode": "off" })),
    )
    .await;
    assert_eq!(res, refused("project_archived"));
    let res = call(
        &w,
        Method::POST,
        &format!("/api/uploads/{upload}/parts"),
        &w.lena_s,
        Some(json!({ "parts": [1] })),
    )
    .await;
    assert_eq!(res, refused("project_archived"));
    let res = call(
        &w,
        Method::POST,
        &format!("/api/uploads/{upload}/complete"),
        &w.lena_s,
        Some(json!({})),
    )
    .await;
    assert_eq!(res, refused("project_archived"));
}

// ---------------------------------------------------------------------------------------------
// S-6: the brief byte budget
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn briefs_have_a_byte_budget(pool: PgPool) {
    let w = world(pool).await;
    const GIB: u64 = 1024 * 1024 * 1024;
    let brief = |size: u64| json!({ "purpose": "brief", "filename": "b.pdf", "size": size });
    assert_eq!(
        begin(&w, &w.riya_s, brief(2 * GIB + 1)).await,
        refused("brief_too_large")
    );
    let (status, _) = begin(&w, &w.riya_s, brief(2 * GIB)).await;
    assert_eq!(status, StatusCode::CREATED);
    // 9 more of 2 GiB fill the project's 20 GiB; then even one byte more is refused.
    for _ in 0..9 {
        let mut f = NewFile::ready(w.p1, "brief", "old.pdf", w.lena);
        f.size_bytes = i64::try_from(2 * GIB).unwrap();
        w.h.studio.file(f).await.unwrap();
    }
    assert_eq!(begin(&w, &w.lena_s, brief(1)).await, refused("brief_quota"));
    // Deleted and rejected briefs do not count.
    sqlx::query("update app.files set status = 'rejected' where original_name = 'old.pdf' and id in (select id from app.files where original_name = 'old.pdf' limit 1)")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(begin(&w, &w.lena_s, brief(1)).await.0, StatusCode::CREATED);
    // Review files are not briefs: they have their own 2 GiB limit (small-server S2), and the
    // quota above does not apply to them.
    let (status, _) = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "review", "filename": "a.mp4", "size": 2 * GIB }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        begin(
            &w,
            &w.lena_s,
            json!({ "purpose": "review", "filename": "a.mp4", "size": 3 * GIB })
        )
        .await,
        refused("file_too_large")
    );
}

// ---------------------------------------------------------------------------------------------
// B-3: a refused complete queues the original for collection
// ---------------------------------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_refused_complete_queues_the_original_for_collection(pool: PgPool) {
    let w = world(pool).await;
    let (status, body) = begin(
        &w,
        &w.lena_s,
        json!({ "purpose": "review", "filename": "a.mp4", "size": 1000 }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let upload = body["upload_id"].as_str().unwrap().to_string();
    let (key, s3): (String, String) = sqlx::query_as(
        "select f.object_key, s.s3_upload_id from app.upload_sessions s \
         join app.files f on f.id = s.file_id where s.id = $1::uuid",
    )
    .bind(&upload)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    w.h.storage().accept_part(&key, &s3, 1, &[7u8; 999]);
    let res = call(
        &w,
        Method::POST,
        &format!("/api/uploads/{upload}/complete"),
        &w.lena_s,
        Some(json!({})),
    )
    .await;
    assert_eq!(res, refused("size_mismatch"));
    let queued: Vec<String> = sqlx::query_scalar("select object_key from app.gc_queue")
        .fetch_all(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(queued, [key]);
}
