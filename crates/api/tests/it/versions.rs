//! Versions, slots and items over HTTP (Plan 3 Task 12): per-audience shapes, the uniform 404,
//! freezing after the first share, history-preserving deletes, artist names and re-processing.

use axum::body::Body;
use axum::http::{Method, Response, StatusCode};
use chrono::NaiveDate;
use db::testing::{MemberStatus, NewFile, NewVersion};
use domain::capability::Cap;
use domain::ids::{MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use http_body_util::BodyExt;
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
    other: MilestoneId,
    lena: UserId,
    arun: UserId,
    lena_s: String,
    arun_s: String,
    bea_s: String,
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
    let bea = h
        .studio
        .staff("Bea", "bea@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let p1 = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let p2 = h.studio.project(company, "KES-2", "Beta").await.unwrap();
    h.studio.assign(p1, arun).await.unwrap();
    h.studio.assign(p2, bea).await.unwrap();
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
    let other = h
        .studio
        .milestone(
            p2,
            0,
            "Other review",
            MilestoneKind::Review,
            d(12, 1),
            d(12, 5),
        )
        .await
        .unwrap();
    World {
        lena_s: h.session_for(lena).await,
        arun_s: h.session_for(arun).await,
        bea_s: h.session_for(bea).await,
        riya_s: h.session_for(riya).await,
        h,
        p1,
        p2,
        review,
        delivery,
        other,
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

fn versions_uri(project: ProjectId) -> String {
    format!("/api/projects/{project}/versions")
}

async fn ready_file(w: &World, project: ProjectId, name: &str) -> Uuid {
    w.h.studio
        .file(NewFile::ready(project, "review", name, w.lena))
        .await
        .unwrap()
}

async fn create_version(w: &World, s: &str, milestone: MilestoneId, kind: &str) -> Value {
    let (status, body) = call(
        w,
        Method::POST,
        &versions_uri(w.p1),
        s,
        Some(json!({ "milestone_id": milestone, "kind": kind })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body
}

/// Every object key anywhere in `v`.
fn keys_of(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(map) => {
            for (k, inner) in map {
                out.push(k.clone());
                keys_of(inner, out);
            }
        }
        Value::Array(items) => items.iter().for_each(|i| keys_of(i, out)),
        _ => {}
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lead_creates_version_and_items_with_carry_over(pool: PgPool) {
    let w = world(pool).await;
    let slots_uri = format!("/api/projects/{}/milestones/{}/slots", w.p1, w.review);
    let (status, hero) = call(
        &w,
        Method::POST,
        &slots_uri,
        &w.lena_s,
        Some(json!({ "name": "Hero 16:9" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{hero}");
    let (_, still) = call(
        &w,
        Method::POST,
        &slots_uri,
        &w.lena_s,
        Some(json!({ "name": "Still 07" })),
    )
    .await;
    let dup = call(
        &w,
        Method::POST,
        &slots_uri,
        &w.lena_s,
        Some(json!({ "name": "hero 16:9" })),
    )
    .await;
    assert_eq!(dup, refused("slot_name_taken"));
    let (s1, s2) = (hero["id"].clone(), still["id"].clone());
    let rename = call(
        &w,
        Method::PATCH,
        &format!("{slots_uri}/{}", s2.as_str().unwrap()),
        &w.lena_s,
        Some(json!({ "name": "Still 7" })),
    )
    .await;
    assert_eq!(rename.0, StatusCode::NO_CONTENT, "{}", rename.1);
    let (status, slots) = call(&w, Method::GET, &slots_uri, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        slots,
        json!([
            { "id": s1, "name": "Hero 16:9", "position": 0 },
            { "id": s2, "name": "Still 7", "position": 1 },
        ])
    );

    let v1 = create_version(&w, &w.lena_s, w.review, "review").await;
    assert_eq!(v1["number"], json!(1));
    assert_eq!(v1["visibility"], json!("internal"));
    assert_eq!(v1["items"], json!([]));
    let v1_id = v1["id"].as_str().unwrap().to_string();
    let (f1, f2, f3) = (
        ready_file(&w, w.p1, "hero_v1.mp4").await,
        ready_file(&w, w.p1, "still_v1.mp4").await,
        ready_file(&w, w.p1, "hero_v2.mp4").await,
    );
    let (status, v1) = call(
        &w,
        Method::PUT,
        &format!("{}/{v1_id}/items", versions_uri(w.p1)),
        &w.lena_s,
        Some(json!({ "items": [{ "slot_id": s1, "file_id": f1 }, { "slot_id": s2, "file_id": f2 }] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v1}");
    assert_eq!(v1["items"].as_array().unwrap().len(), 2);
    assert_eq!(v1["items"][0]["slot_name"], json!("Hero 16:9"));
    assert_eq!(
        v1["items"][0]["file"]["original_name"],
        json!("hero_v1.mp4")
    );
    assert_eq!(v1["items"][0]["file"]["status"], json!("ready"));

    let v2 = create_version(&w, &w.lena_s, w.review, "review").await;
    assert_eq!(v2["number"], json!(2));
    let v2_id = v2["id"].as_str().unwrap().to_string();
    let (status, v2) = call(
        &w,
        Method::PUT,
        &format!("{}/{v2_id}/items", versions_uri(w.p1)),
        &w.lena_s,
        Some(json!({ "items": [
            { "slot_id": s1, "file_id": f3 },
            { "slot_id": s2, "carry_from_version_id": v1_id },
        ] })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{v2}");
    assert_eq!(v2["items"][1]["file"]["id"], json!(f2));
    assert_eq!(v2["items"][1]["carried_from_version_id"], json!(v1_id));
    assert!(v2["items"][0].get("carried_from_version_id").is_none());

    // Exactly one source per item.
    for item in [
        json!({ "slot_id": s1 }),
        json!({ "slot_id": s1, "file_id": f1, "carry_from_version_id": v1_id }),
    ] {
        let res = call(
            &w,
            Method::PUT,
            &format!("{}/{v2_id}/items", versions_uri(w.p1)),
            &w.lena_s,
            Some(json!({ "items": [item] })),
        )
        .await;
        assert_eq!(res.0, StatusCode::BAD_REQUEST, "{}", res.1);
    }

    let (status, patched) = call(
        &w,
        Method::PATCH,
        &format!("{}/{v2_id}", versions_uri(w.p1)),
        &w.lena_s,
        Some(json!({ "label": "Second pass", "note": "Colour fixed" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{patched}");
    assert_eq!(patched["label"], json!("Second pass"));
    assert_eq!(patched["note"], json!("Colour fixed"));
    let (_, cleared) = call(
        &w,
        Method::PATCH,
        &format!("{}/{v2_id}", versions_uri(w.p1)),
        &w.lena_s,
        Some(json!({ "note": null })),
    )
    .await;
    assert_eq!(cleared["label"], json!("Second pass"));
    assert!(cleared.get("note").is_none());

    let (status, list) = call(
        &w,
        Method::GET,
        &format!("{}?milestone={}", versions_uri(w.p1), w.review),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let numbers: Vec<i64> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["number"].as_i64().unwrap())
        .collect();
    assert_eq!(numbers, vec![1, 2]);
    let (_, none) = call(
        &w,
        Method::GET,
        &format!("{}?milestone={}", versions_uri(w.p1), w.delivery),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(none, json!([]));

    // A final only on the Delivery milestone.
    let res = call(
        &w,
        Method::POST,
        &versions_uri(w.p1),
        &w.lena_s,
        Some(json!({ "milestone_id": w.review, "kind": "final" })),
    )
    .await;
    assert_eq!(res, refused("not_delivery_milestone"));
    let fin = create_version(&w, &w.lena_s, w.delivery, "final").await;
    assert_eq!(fin["kind"], json!("final"));
    // A review file is not a master.
    let delivery_slot =
        w.h.studio
            .slot(w.delivery, 0, "Master", w.lena)
            .await
            .unwrap();
    let res = call(
        &w,
        Method::PUT,
        &format!(
            "{}/{}/items",
            versions_uri(w.p1),
            fin["id"].as_str().unwrap()
        ),
        &w.lena_s,
        Some(json!({ "items": [{ "slot_id": delivery_slot, "file_id": f1 }] })),
    )
    .await;
    assert_eq!(res, refused("file_purpose_mismatch"));
    assert!(
        sqlx::query_scalar::<_, i64>(
            "select count(*) from app.audit_events where action like 'version.%'"
        )
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
            >= 6
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_on_unassigned_project_gets_404(pool: PgPool) {
    let w = world(pool).await;
    // Bea is assigned to P2 only.
    let slots_uri = format!("/api/projects/{}/milestones/{}/slots", w.p1, w.review);
    assert_eq!(
        call(&w, Method::GET, &versions_uri(w.p1), &w.bea_s, None).await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::POST,
            &versions_uri(w.p1),
            &w.bea_s,
            Some(json!({ "milestone_id": w.review, "kind": "review" }))
        )
        .await,
        not_found()
    );
    assert_eq!(
        call(&w, Method::GET, &slots_uri, &w.bea_s, None).await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::POST,
            &slots_uri,
            &w.bea_s,
            Some(json!({ "name": "X" }))
        )
        .await,
        not_found()
    );
    // Arun is assigned to P1.
    let (status, _) = call(&w, Method::GET, &versions_uri(w.p1), &w.arun_s, None).await;
    assert_eq!(status, StatusCode::OK);
    create_version(&w, &w.arun_s, w.review, "review").await;
    // Artists upload finals too (Plan 3B D13: final.upload is a built-in Artist default).
    let (status, _) = call(
        &w,
        Method::POST,
        &versions_uri(w.p1),
        &w.arun_s,
        Some(json!({ "milestone_id": w.delivery, "kind": "final" })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

/// A shared version (client number 1) with one ready item, and an internal one.
async fn shared_and_internal(w: &World) -> (Uuid, Uuid, Uuid) {
    let slot =
        w.h.studio
            .slot(w.review, 0, "Hero 16:9", w.lena)
            .await
            .unwrap();
    let file = ready_file(w, w.p1, "hero_by_arun.mp4").await;
    let items = [(slot, file)];
    let internal =
        w.h.studio
            .version(NewVersion {
                items: &items,
                ..NewVersion::internal(w.review, 1, w.lena)
            })
            .await
            .unwrap();
    let shared =
        w.h.studio
            .version(NewVersion {
                items: &items,
                shared_as: Some(1),
                ..NewVersion::internal(w.review, 2, w.arun)
            })
            .await
            .unwrap();
    (shared, internal, slot)
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_list_has_only_shared_and_client_shape(pool: PgPool) {
    let w = world(pool).await;
    let (shared, _, slot) = shared_and_internal(&w).await;
    let (status, list) = call(&w, Method::GET, &versions_uri(w.p1), &w.riya_s, None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["id"], json!(shared));
    assert_eq!(list[0]["client_number"], json!(1));
    assert_eq!(list[0]["items"][0]["slot_name"], json!("Hero 16:9"));
    assert_eq!(list[0]["items"][0]["slot_id"], json!(slot));
    let (status, one) = call(
        &w,
        Method::GET,
        &format!("{}/{shared}", versions_uri(w.p1)),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for v in [&json!(list), &one] {
        let mut keys = Vec::new();
        keys_of(v, &mut keys);
        for banned in [
            "number",
            "created_by",
            "created_at",
            "original_name",
            "status",
            "failure_code",
            "flags",
            "note",
            "visibility",
            "ever_shared",
            "size_bytes",
            "purpose",
            "carried_from_version_id",
            "watermark_mode",
        ] {
            assert!(
                !keys.iter().any(|k| k == banned),
                "client JSON has {banned}: {v}"
            );
        }
    }
    assert!(!one.to_string().contains("hero_by_arun"), "{one}");
    assert!(!one.to_string().contains("Arun"), "{one}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn client_gets_identical_404_for_internal_version(pool: PgPool) {
    let w = world(pool).await;
    let (_, internal, _) = shared_and_internal(&w).await;
    let mut bodies = Vec::new();
    for id in [
        internal.to_string(),
        Uuid::now_v7().to_string(),
        "nope".to_string(),
    ] {
        let res =
            w.h.call(
                Method::GET,
                &format!("{}/{id}", versions_uri(w.p1)),
                Some(&w.riya_s),
                None,
            )
            .await;
        let (status, bytes) = raw(res).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        bodies.push(bytes);
    }
    assert!(bodies.windows(2).all(|b| b[0] == b[1]));
    // Clients have no slot list and write nothing.
    let slots_uri = format!("/api/projects/{}/milestones/{}/slots", w.p1, w.review);
    assert_eq!(
        call(&w, Method::GET, &slots_uri, &w.riya_s, None).await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::POST,
            &versions_uri(w.p1),
            &w.riya_s,
            Some(json!({ "milestone_id": w.review, "kind": "review" }))
        )
        .await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::DELETE,
            &format!("{}/{internal}", versions_uri(w.p1)),
            &w.riya_s,
            None
        )
        .await,
        not_found()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn forged_version_from_other_project_is_404(pool: PgPool) {
    let w = world(pool).await;
    let foreign =
        w.h.studio
            .version(NewVersion::internal(w.other, 1, w.lena))
            .await
            .unwrap();
    let slot = w.h.studio.slot(w.review, 0, "Hero", w.lena).await.unwrap();
    let base = format!("{}/{foreign}", versions_uri(w.p1));
    assert_eq!(
        call(&w, Method::GET, &base, &w.lena_s, None).await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::PATCH,
            &base,
            &w.lena_s,
            Some(json!({ "label": "x" }))
        )
        .await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::PUT,
            &format!("{base}/items"),
            &w.lena_s,
            Some(json!({ "items": [] }))
        )
        .await,
        not_found()
    );
    assert_eq!(
        call(&w, Method::DELETE, &base, &w.lena_s, None).await,
        not_found()
    );
    // A milestone of P2 through P1's path.
    assert_eq!(
        call(
            &w,
            Method::POST,
            &versions_uri(w.p1),
            &w.lena_s,
            Some(json!({ "milestone_id": w.other, "kind": "review" }))
        )
        .await,
        not_found()
    );
    assert_eq!(
        call(
            &w,
            Method::GET,
            &format!("/api/projects/{}/milestones/{}/slots", w.p1, w.other),
            &w.lena_s,
            None
        )
        .await,
        not_found()
    );
    // A file of P2 in a P1 version.
    let mine = create_version(&w, &w.lena_s, w.review, "review").await;
    let theirs = ready_file(&w, w.p2, "p2.mp4").await;
    let res = call(
        &w,
        Method::PUT,
        &format!(
            "{}/{}/items",
            versions_uri(w.p1),
            mine["id"].as_str().unwrap()
        ),
        &w.lena_s,
        Some(json!({ "items": [{ "slot_id": slot, "file_id": theirs }] })),
    )
    .await;
    assert_eq!(res, refused("file_not_found"));
    // And re-processing P2's file through P1's path.
    assert_eq!(
        call(
            &w,
            Method::POST,
            &format!("/api/projects/{}/files/{theirs}/reprocess", w.p1),
            &w.lena_s,
            Some(json!({}))
        )
        .await,
        not_found()
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn frozen_after_share(pool: PgPool) {
    let w = world(pool).await;
    let (shared, _, slot) = shared_and_internal(&w).await;
    let file = ready_file(&w, w.p1, "new.mp4").await;
    let res = call(
        &w,
        Method::PUT,
        &format!("{}/{shared}/items", versions_uri(w.p1)),
        &w.lena_s,
        Some(json!({ "items": [{ "slot_id": slot, "file_id": file }] })),
    )
    .await;
    assert_eq!(res, refused("version_frozen"));
    // Unsharing does not thaw it.
    sqlx::query("update app.versions set visibility = 'internal' where id = $1")
        .bind(shared)
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let res = call(
        &w,
        Method::PUT,
        &format!("{}/{shared}/items", versions_uri(w.p1)),
        &w.lena_s,
        Some(json!({ "items": [] })),
    )
    .await;
    assert_eq!(res, refused("version_frozen"));
    // An upload aimed at the frozen version is refused before any byte is sent.
    let res = call(
        &w,
        Method::POST,
        &format!("/api/projects/{}/uploads", w.p1),
        &w.lena_s,
        Some(json!({ "purpose": "review", "filename": "a.mp4", "size": 10, "version_id": shared, "slot_id": slot })),
    )
    .await;
    assert_eq!(res, refused("version_frozen"));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn delete_shared_is_version_shared(pool: PgPool) {
    let w = world(pool).await;
    let (shared, internal, _) = shared_and_internal(&w).await;
    let res = call(
        &w,
        Method::DELETE,
        &format!("{}/{shared}", versions_uri(w.p1)),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(res, refused("version_shared"));
    // Arun is neither the creator of Lena's version nor a sharer.
    let res = call(
        &w,
        Method::DELETE,
        &format!("{}/{internal}", versions_uri(w.p1)),
        &w.arun_s,
        None,
    )
    .await;
    assert_eq!(res, not_found());
    let res =
        w.h.call(
            Method::DELETE,
            &format!("{}/{internal}", versions_uri(w.p1)),
            Some(&w.lena_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        call(
            &w,
            Method::GET,
            &format!("{}/{internal}", versions_uri(w.p1)),
            &w.lena_s,
            None
        )
        .await,
        not_found()
    );
    // Arun deletes his own unshared version.
    let own = create_version(&w, &w.arun_s, w.review, "review").await;
    let res =
        w.h.call(
            Method::DELETE,
            &format!("{}/{}", versions_uri(w.p1), own["id"].as_str().unwrap()),
            Some(&w.arun_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let deleted: i64 =
        sqlx::query_scalar("select count(*) from app.versions where deleted_at is not null")
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(deleted, 2, "soft-deleted, not removed");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn artist_names_hidden_without_capability(pool: PgPool) {
    let w = world(pool).await;
    let (shared, internal, _) = shared_and_internal(&w).await;
    let quiet =
        w.h.studio
            .role(
                Side::Studio,
                "Coordinator",
                Some(ProjectScope::All),
                &[Cap::ProjectView, Cap::VersionViewInternal],
            )
            .await
            .unwrap();
    let cleo =
        w.h.studio
            .staff("Cleo", "cleo@xperie.nz", quiet)
            .await
            .unwrap();
    let cleo_s = w.h.session_for(cleo).await;
    let (status, list) = call(&w, Method::GET, &versions_uri(w.p1), &cleo_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let by: Vec<&Value> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|v| &v["created_by"])
        .collect();
    assert_eq!(by, vec![&json!("Studio"), &json!("Studio")]);
    assert!(!list.to_string().contains("Arun") && !list.to_string().contains("Lena"));
    let (_, list) = call(&w, Method::GET, &versions_uri(w.p1), &w.lena_s, None).await;
    let by: Vec<&Value> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|v| &v["created_by"])
        .collect();
    assert_eq!(by, vec![&json!("Lena"), &json!("Arun")]);

    // Someone with version.view_shared only sees shared versions (studio shape).
    let viewer =
        w.h.studio
            .role(
                Side::Studio,
                "Viewer",
                Some(ProjectScope::All),
                &[Cap::ProjectView, Cap::VersionViewShared],
            )
            .await
            .unwrap();
    let vic =
        w.h.studio
            .staff("Vic", "vic@xperie.nz", viewer)
            .await
            .unwrap();
    let vic_s = w.h.session_for(vic).await;
    let (_, list) = call(&w, Method::GET, &versions_uri(w.p1), &vic_s, None).await;
    let ids: Vec<&Value> = list.as_array().unwrap().iter().map(|v| &v["id"]).collect();
    assert_eq!(ids, vec![&json!(shared)]);
    assert_eq!(
        call(
            &w,
            Method::GET,
            &format!("{}/{internal}", versions_uri(w.p1)),
            &vic_s,
            None
        )
        .await,
        not_found()
    );
    let (status, _) = call(
        &w,
        Method::GET,
        &format!("{}/{shared}", versions_uri(w.p1)),
        &vic_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn reprocess_enqueues(pool: PgPool) {
    let w = world(pool).await;
    let file = ready_file(&w, w.p1, "hero.mp4").await;
    let uri = format!("/api/projects/{}/files/{file}/reprocess", w.p1);
    let (status, body) = call(&w, Method::POST, &uri, &w.lena_s, Some(json!({}))).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let job = body["job_id"].as_str().unwrap();
    let key: String =
        sqlx::query_scalar("select idempotency_key from app.jobs where id = $1::uuid")
            .bind(job)
            .fetch_one(&w.h.db.admin)
            .await
            .unwrap();
    assert_eq!(key, format!("process:{file}:2"));
    // One run at a time (gate 3, B-1): refused while that job waits.
    let res = w.h.call(Method::POST, &uri, Some(&w.lena_s), None).await;
    assert_eq!(res.status(), StatusCode::CONFLICT);
    sqlx::query("update app.jobs set status = 'succeeded'")
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    // No body at all is fine too; the next run gets the next key.
    let res = w.h.call(Method::POST, &uri, Some(&w.lena_s), None).await;
    assert_eq!(res.status(), StatusCode::ACCEPTED);
    // An EXR view on a video is refused; clients get the uniform 404.
    let res = call(
        &w,
        Method::POST,
        &uri,
        &w.lena_s,
        Some(json!({ "exr_view": "aces_sdr" })),
    )
    .await;
    assert_eq!(res, refused("exr_view_not_applicable"));
    assert_eq!(
        call(&w, Method::POST, &uri, &w.riya_s, Some(json!({}))).await,
        not_found()
    );
    let jobs: i64 = sqlx::query_scalar("select count(*) from app.jobs")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(jobs, 2);
}

/// The slots of a version's items, in order, with their file ids.
fn item_slots(v: &Value) -> Vec<(String, String)> {
    v["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["slot_id"].as_str().unwrap().to_string(),
                i["file"]["id"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

/// The uploader attaches a file to one slot without sending the whole item list, so two
/// uploads into different slots of the same version never overwrite each other (the T16 risk:
/// a GET + full-list PUT drops the item another upload added in between).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn put_one_item_keeps_the_other_items(pool: PgPool) {
    let w = world(pool).await;
    let hero =
        w.h.studio
            .slot(w.review, 0, "Hero 16:9", w.lena)
            .await
            .unwrap();
    let still =
        w.h.studio
            .slot(w.review, 1, "Still 07", w.lena)
            .await
            .unwrap();
    let extra = w.h.studio.slot(w.review, 2, "Extra", w.lena).await.unwrap();
    let a = ready_file(&w, w.p1, "a.mp4").await;
    let b = ready_file(&w, w.p1, "b.mp4").await;
    let c = ready_file(&w, w.p1, "c.mp4").await;
    let v1 = create_version(&w, &w.lena_s, w.review, "review").await;
    let v1 = v1["id"].as_str().unwrap().to_string();
    let item = |slot: &Uuid| format!("{}/{v1}/items/{slot}", versions_uri(w.p1));

    // Two uploads land one after the other, each knowing only its own slot.
    let (status, body) = call(
        &w,
        Method::PUT,
        &item(&hero),
        &w.lena_s,
        Some(json!({ "file_id": a })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(
        &w,
        Method::PUT,
        &item(&still),
        &w.arun_s,
        Some(json!({ "file_id": b })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        item_slots(&body),
        vec![
            (hero.to_string(), a.to_string()),
            (still.to_string(), b.to_string())
        ]
    );

    // Replacing a slot keeps its place; a new slot goes last.
    let (_, body) = call(
        &w,
        Method::PUT,
        &item(&hero),
        &w.lena_s,
        Some(json!({ "file_id": c })),
    )
    .await;
    assert_eq!(
        item_slots(&body),
        vec![
            (hero.to_string(), c.to_string()),
            (still.to_string(), b.to_string())
        ]
    );

    // Carry one slot over from the earlier version into a new one.
    let v2 = create_version(&w, &w.lena_s, w.review, "review").await;
    let v2 = v2["id"].as_str().unwrap().to_string();
    let (status, body) = call(
        &w,
        Method::PUT,
        &format!("{}/{v2}/items/{still}", versions_uri(w.p1)),
        &w.lena_s,
        Some(json!({ "carry_from_version_id": v1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["items"][0]["carried_from_version_id"], json!(v1));
    assert_eq!(body["items"][0]["file"]["id"], json!(b));

    // The same refusals as the full list.
    let res = call(
        &w,
        Method::PUT,
        &item(&extra),
        &w.lena_s,
        Some(json!({ "carry_from_version_id": v2 })),
    )
    .await;
    assert_eq!(res, refused("carry_source_missing"));
    let other_slot =
        w.h.studio
            .slot(w.other, 0, "Elsewhere", w.lena)
            .await
            .unwrap();
    let res = call(
        &w,
        Method::PUT,
        &item(&other_slot),
        &w.lena_s,
        Some(json!({ "file_id": a })),
    )
    .await;
    assert_eq!(res, refused("slot_not_found"));
    let (status, _) = call(
        &w,
        Method::PUT,
        &item(&extra),
        &w.lena_s,
        Some(json!({ "file_id": a, "carry_from_version_id": v2 })),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let other_file = ready_file(&w, w.p2, "other.mp4").await;
    let res = call(
        &w,
        Method::PUT,
        &item(&extra),
        &w.lena_s,
        Some(json!({ "file_id": other_file })),
    )
    .await;
    assert_eq!(res, refused("file_not_found"));

    // Removing one item keeps the rest; removing it again changes nothing.
    let (status, body) = call(&w, Method::DELETE, &item(&hero), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(item_slots(&body), vec![(still.to_string(), b.to_string())]);
    let (status, body) = call(&w, Method::DELETE, &item(&hero), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(item_slots(&body).len(), 1);

    // Each change is audited (before and after); refusals and no-ops are not.
    let audits: i64 = sqlx::query_scalar(
        "select count(*) from app.audit_events where action = 'version.updated' and target_id = $1",
    )
    .bind(Uuid::parse_str(&v1).unwrap())
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(audits, 4);

    // Not for clients, people off the project, or through another project's path.
    let res = call(
        &w,
        Method::PUT,
        &item(&hero),
        &w.riya_s,
        Some(json!({ "file_id": a })),
    )
    .await;
    assert_eq!(res, not_found());
    let res = call(
        &w,
        Method::PUT,
        &item(&hero),
        &w.bea_s,
        Some(json!({ "file_id": a })),
    )
    .await;
    assert_eq!(res, not_found());
    let res = call(
        &w,
        Method::PUT,
        &format!("{}/{v1}/items/{hero}", versions_uri(w.p2)),
        &w.bea_s,
        Some(json!({ "file_id": a })),
    )
    .await;
    assert_eq!(res, not_found());
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn put_one_item_is_frozen_after_share(pool: PgPool) {
    let w = world(pool).await;
    let (shared, _, slot) = shared_and_internal(&w).await;
    let file = ready_file(&w, w.p1, "new.mp4").await;
    let uri = format!("{}/{shared}/items/{slot}", versions_uri(w.p1));
    let res = call(
        &w,
        Method::PUT,
        &uri,
        &w.lena_s,
        Some(json!({ "file_id": file })),
    )
    .await;
    assert_eq!(res, refused("version_frozen"));
    let res = call(&w, Method::DELETE, &uri, &w.lena_s, None).await;
    assert_eq!(res, refused("version_frozen"));
}

/// The versions page shows the project's watermark and 4K proxy settings.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn media_settings_are_readable_by_the_studio_only(pool: PgPool) {
    let w = world(pool).await;
    let uri = format!("/api/projects/{}/media-settings", w.p1);
    let (status, body) = call(&w, Method::GET, &uri, &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body,
        json!({ "watermark_enabled": true, "proxy_4k": false })
    );
    let (status, _) = call(
        &w,
        Method::PUT,
        &format!("/api/projects/{}/watermark", w.p1),
        &w.lena_s,
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, body) = call(&w, Method::GET, &uri, &w.arun_s, None).await;
    assert_eq!(
        body,
        json!({ "watermark_enabled": false, "proxy_4k": false })
    );
    assert_eq!(
        call(&w, Method::GET, &uri, &w.riya_s, None).await,
        not_found()
    );
    assert_eq!(
        call(&w, Method::GET, &uri, &w.bea_s, None).await,
        not_found()
    );
}

/// Review of the lead page (minor 5): re-processing and deleting a file follow a freelancer's
/// own-job rule (UX 12.1) for the milestone the file is known on: the version holding it, or the
/// version its upload was for. Not her milestone: `422 not_your_job`, nothing queued or deleted.
/// Staff are not affected; once she works on the milestone she may.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_reprocesses_and_deletes_files_of_her_own_jobs_only(pool: PgPool) {
    let w = world(pool).await;
    let fay =
        w.h.studio
            .freelancer("Fay", "fay@example.com", w.h.roles.freelancer, d(12, 31))
            .await
            .unwrap();
    w.h.studio.assign(w.p1, fay).await.unwrap();
    let fay_s = w.h.session_for(fay).await;
    // A file held by a version of the review milestone.
    let held = ready_file(&w, w.p1, "hero.mp4").await;
    let slot = w.h.studio.slot(w.review, 0, "Hero", w.lena).await.unwrap();
    let version =
        w.h.studio
            .version(NewVersion {
                items: &[(slot, held)],
                ..NewVersion::internal(w.review, 1, w.lena)
            })
            .await
            .unwrap();
    // A finished upload meant for that version, not attached yet.
    let loose = ready_file(&w, w.p1, "hero_v2.mp4").await;
    sqlx::query(
        "insert into app.upload_sessions (studio_id, project_id, file_id, s3_upload_id, part_bytes, \
         parts, created_by, expires_at, version_id, status, completed_at) \
         values ($1, $2, $3, 'u-1', 16777216, 1, $4, now() + interval '7 days', $5, 'completed', now())",
    )
    .bind(w.h.studio.id.as_uuid())
    .bind(w.p1.as_uuid())
    .bind(loose)
    .bind(w.lena.as_uuid())
    .bind(version)
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let reprocess = format!("/api/projects/{}/files/{held}/reprocess", w.p1);
    let delete = format!("/api/projects/{}/files/{loose}", w.p1);
    assert_eq!(
        call(&w, Method::POST, &reprocess, &fay_s, Some(json!({}))).await,
        refused("not_your_job")
    );
    assert_eq!(
        call(&w, Method::DELETE, &delete, &fay_s, None).await,
        refused("not_your_job")
    );
    let (jobs, deleted): (i64, bool) = sqlx::query_as(
        "select (select count(*) from app.jobs), \
                (select deleted_at is not null from app.files where id = $1)",
    )
    .bind(loose)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!((jobs, deleted), (0, false));
    // Her milestone now: she may.
    sqlx::query(
        "insert into app.milestone_assignees (milestone_id, user_id, studio_id, project_id) \
         values ($1, $2, $3, $4)",
    )
    .bind(w.review.as_uuid())
    .bind(fay.as_uuid())
    .bind(w.h.studio.id.as_uuid())
    .bind(w.p1.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let (status, body) = call(&w, Method::POST, &reprocess, &fay_s, Some(json!({}))).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let res = w.h.call(Method::DELETE, &delete, Some(&fay_s), None).await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

/// Audit 23 Dec, round 5, 6.1 (D2): a staff artist on a project only as a guest (to QC a draft, or
/// for a comment passed on to them) is held to a freelancer's rules there: no brief files and
/// drafts only on a milestone they work on (`not_your_job`). Since round 6 (6.6) a guest does not
/// hold `brief.upload` on the project at all (`db::roles::GUEST_CAPS`), so the page never offers it
/// and a brief upload is the plain `404`. The same person as a full member of the project is not
/// held. The database's rule is the same function.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_staff_guest_is_held_to_the_freelancers_rules(pool: PgPool) {
    let w = world(pool).await;
    let gita =
        w.h.studio
            .staff("Gita", "gita@xperie.nz", w.h.roles.artist)
            .await
            .unwrap();
    sqlx::query(
        "insert into app.project_members (project_id, user_id, studio_id, role_id, status, guest) \
         values ($1, $2, $3, null, 'active', true)",
    )
    .bind(w.p1.as_uuid())
    .bind(gita.as_uuid())
    .bind(w.h.studio.id.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    let gita_s = w.h.session_for(gita).await;
    let uploads = format!("/api/projects/{}/uploads", w.p1);
    let brief = json!({ "purpose": "brief", "filename": "brand-guide.pdf", "size": 1000 });
    let draft = json!({ "milestone_id": w.review, "kind": "review" });
    let limited = async || -> bool {
        db::tx::with_user(&w.h.db.app, gita, async |c| {
            sqlx::query_scalar("select app.current_user_limited_on($1)")
                .bind(w.p1.as_uuid())
                .fetch_one(c)
                .await
        })
        .await
        .unwrap()
    };
    assert!(limited().await);
    assert_eq!(
        call(&w, Method::POST, &uploads, &gita_s, Some(brief.clone())).await,
        (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
    );
    assert_eq!(
        call(
            &w,
            Method::POST,
            &versions_uri(w.p1),
            &gita_s,
            Some(draft.clone())
        )
        .await,
        refused("not_your_job")
    );
    let made: i64 = sqlx::query_scalar("select count(*) from app.versions")
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(made, 0);

    // A full member of the project: a staff artist's rights.
    sqlx::query(
        "update app.project_members set guest = false where project_id = $1 and user_id = $2",
    )
    .bind(w.p1.as_uuid())
    .bind(gita.as_uuid())
    .execute(&w.h.db.admin)
    .await
    .unwrap();
    assert!(!limited().await);
    let (status, body) = call(&w, Method::POST, &uploads, &gita_s, Some(brief)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let (status, body) = call(&w, Method::POST, &versions_uri(w.p1), &gita_s, Some(draft)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
}
