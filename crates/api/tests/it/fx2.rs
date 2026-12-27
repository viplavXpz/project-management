//! E2E fix round FX2: API consistency and input checks. One test per finding family; the
//! permission matrix itself is `perm_matrix.rs`, the archived matrix `archived_read_only.rs`.

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use db::testing::{MemberStatus, NewComment, NewFile, NewVersion};
use domain::ids::{ProjectId, UserId};
use domain::planning::MilestoneKind;
use serde_json::{Value, json};
use sqlx::PgPool;
use uuid::Uuid;

use crate::common::*;

fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

struct W {
    h: Harness,
    asha: UserId,
    asha_s: String,
    company: domain::ids::ClientCompanyId,
    project: ProjectId,
}

async fn world(pool: PgPool) -> W {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let asha_s = h.session_for(asha).await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let project = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    W {
        h,
        asha,
        asha_s,
        company,
        project,
    }
}

async fn call(w: &W, m: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let res = w.h.call(m, uri, Some(&w.asha_s), body).await;
    let s = res.status();
    (s, body_json(res).await)
}

fn err(code: &str) -> Value {
    json!({ "error": code })
}

// ---- PERM-1: items of an internal version that carries comments ---------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn items_with_comments_are_kept_or_refused_never_a_500(pool: PgPool) {
    let w = world(pool).await;
    let pid = w.project.as_uuid();
    let ms =
        w.h.studio
            .milestone(
                w.project,
                0,
                "Layout",
                MilestoneKind::Review,
                d(12, 6),
                d(12, 10),
            )
            .await
            .unwrap();
    let slot1 = w.h.studio.slot(ms, 0, "video 1", w.asha).await.unwrap();
    let slot2 = w.h.studio.slot(ms, 1, "video 2", w.asha).await.unwrap();
    let f1 =
        w.h.studio
            .file(NewFile::ready(w.project, "review", "a.mp4", w.asha))
            .await
            .unwrap();
    let f2 =
        w.h.studio
            .file(NewFile::ready(w.project, "review", "b.mp4", w.asha))
            .await
            .unwrap();
    let f3 =
        w.h.studio
            .file(NewFile::ready(w.project, "review", "c.mp4", w.asha))
            .await
            .unwrap();
    let v =
        w.h.studio
            .version(NewVersion {
                items: &[(slot1, f1), (slot2, f2)],
                ..NewVersion::internal(ms, 1, w.asha)
            })
            .await
            .unwrap();
    let item1: Uuid = sqlx::query_scalar(
        "select id from app.version_items where version_id = $1 and slot_id = $2",
    )
    .bind(v)
    .bind(slot1)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    w.h.studio
        .comment(NewComment::studio(item1, w.asha))
        .await
        .unwrap();

    let items_uri = format!("/api/projects/{pid}/versions/{v}/items");
    // Replacing the list with the same commented item and a changed second one: fine.
    let (s, b) = call(
        &w,
        Method::PUT,
        &items_uri,
        Some(json!({ "items": [
            { "slot_id": slot1, "file_id": f1 },
            { "slot_id": slot2, "file_id": f3 },
        ] })),
    )
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let kept: Uuid = sqlx::query_scalar(
        "select id from app.version_items where version_id = $1 and slot_id = $2",
    )
    .bind(v)
    .bind(slot1)
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    assert_eq!(kept, item1, "the commented item keeps its row");

    // Removing the commented item is refused with a code, not a 500 (A10: a new file for it is
    // fine, see `uploads::a_qc_note_never_locks_a_file_in_the_draft`).
    let (s, b) = call(
        &w,
        Method::PUT,
        &items_uri,
        Some(json!({ "items": [{ "slot_id": slot2, "file_id": f3 }] })),
    )
    .await;
    assert_eq!(
        (s, b),
        (StatusCode::UNPROCESSABLE_ENTITY, err("item_has_comments"))
    );
    let (s, b) = call(&w, Method::DELETE, &format!("{items_uri}/{slot1}"), None).await;
    assert_eq!(
        (s, b),
        (StatusCode::UNPROCESSABLE_ENTITY, err("item_has_comments"))
    );
    // An uncommented item is removed normally.
    let (s, _) = call(&w, Method::DELETE, &format!("{items_uri}/{slot2}"), None).await;
    assert!(s.is_success(), "{s}");
    // PERM-4: a slot that is not this milestone's is "not found", not a quiet success.
    let (s, b) = call(
        &w,
        Method::DELETE,
        &format!("{items_uri}/{}", Uuid::now_v7()),
        None,
    )
    .await;
    assert_eq!((s, b), (StatusCode::NOT_FOUND, err("not_found")));
}

// ---- PERM-4 / PERM-5 / PERM-6 ---------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn unknown_ids_are_not_found(pool: PgPool) {
    let w = world(pool).await;
    let pid = w.project.as_uuid();
    w.h.studio
        .milestone(
            w.project,
            0,
            "Layout",
            MilestoneKind::Internal,
            d(12, 6),
            d(12, 10),
        )
        .await
        .unwrap();
    // A template that does not exist, on a project that is not empty.
    let (s, b) = call(
        &w,
        Method::POST,
        &format!("/api/projects/{pid}/templates/{}/apply", Uuid::now_v7()),
        Some(json!({})),
    )
    .await;
    assert_eq!((s, b), (StatusCode::NOT_FOUND, err("not_found")));
    // Redacting a note that does not exist.
    let (s, b) = call(
        &w,
        Method::POST,
        &format!(
            "/api/admin/people/{}/notes/{}/redact",
            w.asha.as_uuid(),
            Uuid::now_v7()
        ),
        Some(json!({ "reason": "removing it" })),
    )
    .await;
    assert_eq!((s, b), (StatusCode::NOT_FOUND, err("not_found")));
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn error_bodies_are_json_and_name_the_field(pool: PgPool) {
    let w = world(pool).await;
    // PERM-6 / FUZZ-6: a bad query string and a bad body on /api/me/* are JSON, not plain text.
    for (m, uri, body) in [
        (Method::GET, "/api/me/notices?limit=abc", None),
        (
            Method::PUT,
            "/api/me/notify/prefs",
            Some(json!({ "category": 1 })),
        ),
        (Method::PUT, "/api/me/time-zone", Some(json!({}))),
    ] {
        let res = w.h.call(m.clone(), uri, Some(&w.asha_s), body).await;
        let ct = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string();
        let status = res.status();
        let b = body_json(res).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{m} {uri}");
        assert!(ct.starts_with("application/json"), "{m} {uri}: {ct}");
        assert_eq!(b["error"], "invalid_request", "{m} {uri}");
    }
    // FUZZ-7: the field at fault is named.
    let (s, b) = call(
        &w,
        Method::POST,
        &format!("/api/projects/{}/milestones", w.project.as_uuid()),
        Some(json!({ "kind": "internal", "planned_start": "2026-12-01", "planned_end": "2026-12-02" })),
    )
    .await;
    assert_eq!(
        (s, b),
        (
            StatusCode::BAD_REQUEST,
            json!({ "error": "invalid_request", "field": "name" })
        )
    );
    let (s, b) = call(
        &w,
        Method::POST,
        &format!("/api/projects/{}/milestones", w.project.as_uuid()),
        Some(json!({ "name": "x", "kind": "internal", "planned_start": "nope", "planned_end": "2026-12-02" })),
    )
    .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert_eq!(b["field"], "planned_start");
}

// ---- FUZZ-13: null, unknown fields and an empty PUT ----------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn null_and_unknown_fields_are_refused(pool: PgPool) {
    let w = world(pool).await;
    let pid = w.project.as_uuid();
    let ms =
        w.h.studio
            .milestone(
                w.project,
                0,
                "Layout",
                MilestoneKind::Internal,
                d(12, 6),
                d(12, 10),
            )
            .await
            .unwrap();
    let mid = ms.as_uuid();
    for (m, uri, body) in [
        (
            Method::PATCH,
            format!("/api/projects/{pid}/milestones/{mid}"),
            json!({ "name": null }),
        ),
        (
            Method::PATCH,
            format!("/api/projects/{pid}/milestones/{mid}"),
            json!({ "nmae": "x" }),
        ),
        (
            Method::PATCH,
            format!("/api/projects/{pid}"),
            json!({ "name": null }),
        ),
        (
            Method::PATCH,
            format!("/api/projects/{pid}"),
            json!({ "colour": "red" }),
        ),
        (
            Method::PUT,
            format!("/api/projects/{pid}/contact"),
            json!({}),
        ),
    ] {
        let (s, b) = call(&w, m.clone(), &uri, Some(body.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{m} {uri} {body}: {b}");
    }
    // A real change still works, and `user_id: null` still clears the contact.
    let (s, _) = call(
        &w,
        Method::PATCH,
        &format!("/api/projects/{pid}/milestones/{mid}"),
        Some(json!({ "name": "Layout 2" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(
        &w,
        Method::PUT,
        &format!("/api/projects/{pid}/contact"),
        Some(json!({ "user_id": null })),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}

// ---- FUZZ-8/9: right codes for too many ------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn too_many_gets_its_own_code(pool: PgPool) {
    let w = world(pool).await;
    let items: Vec<Value> = (0..51)
        .map(|i| json!({ "name": format!("M{i}"), "kind": "internal" }))
        .collect();
    let (s, b) = call(
        &w,
        Method::POST,
        "/api/templates",
        Some(json!({ "name": "Big", "items": items })),
    )
    .await;
    assert_eq!(
        (s, b),
        (StatusCode::UNPROCESSABLE_ENTITY, err("too_many_items"))
    );

    let pid = w.project.as_uuid();
    let ms =
        w.h.studio
            .milestone(
                w.project,
                0,
                "Layout",
                MilestoneKind::Internal,
                d(12, 6),
                d(12, 10),
            )
            .await
            .unwrap();
    let user = w.asha.as_uuid();
    // The same person 21 times is one person: not too many.
    let same: Vec<Uuid> = vec![user; 21];
    let (s, _) = call(
        &w,
        Method::PUT,
        &format!("/api/projects/{pid}/milestones/{}/assignees", ms.as_uuid()),
        Some(json!({ "user_ids": same })),
    )
    .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let many: Vec<Uuid> = (0..21).map(|_| Uuid::now_v7()).collect();
    let (s, b) = call(
        &w,
        Method::PUT,
        &format!("/api/projects/{pid}/milestones/{}/assignees", ms.as_uuid()),
        Some(json!({ "user_ids": many })),
    )
    .await;
    assert_eq!(
        (s, b),
        (StatusCode::UNPROCESSABLE_ENTITY, err("too_many_assignees"))
    );
}

// ---- FUZZ-11 / STUDIO-12: holidays -------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn holidays_refuse_duplicates_and_past_days(pool: PgPool) {
    let w = world(pool).await;
    let put = |holidays: Value| json!({ "weekdays": [1, 2, 3, 4, 5], "day_start": "09:00", "day_end": "18:00", "holidays": holidays });
    // The harness clock is at t0 (2026-12-01 or so): a day well in the past, and one far ahead.
    let (s, b) = call(
        &w,
        Method::PUT,
        "/api/admin/calendar",
        Some(put(
            json!([{ "date": "2027-03-01", "name": "A" }, { "date": "2027-03-01", "name": "B" }]),
        )),
    )
    .await;
    assert_eq!(
        (s, b),
        (StatusCode::UNPROCESSABLE_ENTITY, err("duplicate_holiday"))
    );
    let (s, b) = call(
        &w,
        Method::PUT,
        "/api/admin/calendar",
        Some(put(json!([{ "date": "2026-01-26", "name": "Past" }]))),
    )
    .await;
    assert_eq!(
        (s, b),
        (StatusCode::UNPROCESSABLE_ENTITY, err("holiday_in_past"))
    );
    let (s, _) = call(
        &w,
        Method::PUT,
        "/api/admin/calendar",
        Some(put(json!([{ "date": "2027-03-01", "name": "Holi" }]))),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
}

// ---- FUZZ-12: freelancer end date ----------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancers_end_date_cannot_be_cleared(pool: PgPool) {
    let w = world(pool).await;
    let fay =
        w.h.studio
            .freelancer("Fay", "fay@example.com", w.h.roles.artist, d(12, 31))
            .await
            .unwrap();
    let (s, b) = call(
        &w,
        Method::PATCH,
        &format!("/api/admin/users/{}", fay.as_uuid()),
        Some(json!({ "access_ends_on": null })),
    )
    .await;
    assert_eq!(
        (s, b),
        (StatusCode::UNPROCESSABLE_ENTITY, err("end_date_required"))
    );
    let (s, _) = call(
        &w,
        Method::PATCH,
        &format!("/api/admin/users/{}", fay.as_uuid()),
        Some(json!({ "access_ends_on": "2027-01-15" })),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
}

// ---- FUZZ-14/15: schedule window ------------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn schedule_window_dates_are_exact(pool: PgPool) {
    let w = world(pool).await;
    let (s, b) = call(
        &w,
        Method::GET,
        "/api/schedule?from=2026-12-01%20&to=2026-12-14",
        None,
    )
    .await;
    assert_eq!(
        (s, b),
        (StatusCode::UNPROCESSABLE_ENTITY, err("bad_window"))
    );
    let (s, _) = call(
        &w,
        Method::GET,
        "/api/schedule?from=2026-12-01&to=2026-12-14",
        None,
    )
    .await;
    assert_eq!(s, StatusCode::OK);
}

// ---- FUZZ-2 on the wire: invitations and sign-in -----------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn loose_email_addresses_are_refused_everywhere(pool: PgPool) {
    let w = world(pool).await;
    let pid = w.project.as_uuid();
    for bad in [
        "<a@kestrel.co>",
        "a@kestrel.co;",
        "a@[127.0.0.1]",
        "a\u{200b}@kestrel.co",
        "a..b@kestrel.co",
    ] {
        let (s, _) = call(
            &w,
            Method::POST,
            &format!("/api/projects/{pid}/invitations"),
            Some(json!({ "display_name": "Newbie", "email": bad, "role_id": w.h.roles.client_reviewer.as_uuid() })),
        )
        .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad:?}");
        // The same normaliser on sign-in: no code is requested for it.
        let res =
            w.h.call(
                Method::POST,
                "/api/auth/code/request",
                None,
                Some(json!({ "channel": "email", "identifier": bad })),
            )
            .await;
        assert!(
            res.status().is_success(),
            "sign-in {bad:?}: {}",
            res.status()
        );
        assert!(w.h.email.sent().is_empty(), "a code was sent to {bad:?}");
    }
    let _ = w.company;
}

// ---- CLIENT-4: a withdrawn request has its own answer ------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn deciding_a_withdrawn_request_says_withdrawn(pool: PgPool) {
    let w = world(pool).await;
    let riya =
        w.h.studio
            .client(w.company, "Riya", "riya@kestrel.com")
            .await
            .unwrap();
    w.h.studio
        .member(
            w.project,
            riya,
            Some(w.h.roles.client_lead),
            MemberStatus::Active,
        )
        .await
        .unwrap();
    let riya_s = w.h.session_for(riya).await;
    let ms =
        w.h.studio
            .milestone(
                w.project,
                0,
                "Review",
                MilestoneKind::Review,
                d(12, 10),
                d(12, 12),
            )
            .await
            .unwrap();
    w.h.studio.agree(ms, d(12, 12)).await.unwrap();
    let req: Uuid = sqlx::query_scalar(
        "insert into app.date_change_requests (studio_id, project_id, milestone_id, milestone_name, kind, \
         from_date, to_date, reason, requested_by, requested_at, status, decided_at) \
         select p.studio_id, p.id, $2, 'Review', 'move', $3, $4, 'Late footage', $5, now(), 'withdrawn', now() \
         from app.projects p where p.id = $1 returning id",
    )
    .bind(w.project.as_uuid())
    .bind(ms.as_uuid())
    .bind(d(12, 12))
    .bind(d(12, 15))
    .bind(w.asha.as_uuid())
    .fetch_one(&w.h.db.admin)
    .await
    .unwrap();
    let res =
        w.h.call(
            Method::POST,
            &format!("/api/date-changes/{req}/decide"),
            Some(&riya_s),
            Some(json!({ "approve": true })),
        )
        .await;
    let s = res.status();
    assert_eq!(
        (s, body_json(res).await),
        (StatusCode::CONFLICT, err("request_withdrawn"))
    );
}

// ---- FUZZ-3/4: multi-line text -----------------------------------------------------------------

#[test]
fn multiline_text_rules_are_shared() {
    use domain::review::validate_body;
    assert_eq!(validate_body("a\r\nb\rc\td").unwrap(), "a\nb\nc\td");
    for bad in ["x\u{202e}gpj", "x\u{2066}y", "x\u{0}y", "x\u{1b}y"] {
        assert_eq!(validate_body(bad), Err("bad_characters"), "{bad:?}");
    }
}

// ---- FUZZ-5: the empty body no longer marks everything read --------------------------------------
// (covered in notices.rs)

// ---- FUZZ-16: odd file names ----------------------------------------------------------------------
// (the rule is unit-tested in db::uploads::filename_tests; here, over the wire)

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn odd_upload_names_are_refused(pool: PgPool) {
    let w = world(pool).await;
    let pid = w.project.as_uuid();
    for name in [".pdf", "../../a.pdf", "=cmd.pdf", "<b>x</b>.pdf"] {
        let (s, b) = call(
            &w,
            Method::POST,
            &format!("/api/projects/{pid}/uploads"),
            Some(json!({ "purpose": "brief", "filename": name, "size": 1000 })),
        )
        .await;
        assert_eq!(
            (s, b),
            (StatusCode::UNPROCESSABLE_ENTITY, err("bad_filename")),
            "{name}"
        );
    }
}

// ---- FUZZ-17: template item names are trimmed -----------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn template_names_are_trimmed(pool: PgPool) {
    let w = world(pool).await;
    let (s, b) = call(
        &w,
        Method::POST,
        "/api/templates",
        Some(json!({ "name": "  Spot  ", "items": [{ "name": "  Layout  ", "kind": "internal" }, { "name": "Delivery", "kind": "delivery" }] })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    let (_, list) = call(&w, Method::GET, "/api/templates", None).await;
    let t = &list.as_array().unwrap()[0];
    assert_eq!(t["name"], "Spot");
    assert_eq!(t["items"][0]["name"], "Layout");
}

// ---- FUZZ-10: role names compare in one form -----------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn role_names_that_look_alike_are_one_name(pool: PgPool) {
    let w = world(pool).await;
    let make = |name: &str| json!({ "name": name, "side": "studio", "caps": ["project.view"], "project_scope": "assigned" });
    let (s, _) = call(
        &w,
        Method::POST,
        "/api/admin/roles",
        Some(make("Café Lead")),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    // NFD spelling of the same name, and a full-width spelling of an ASCII one.
    let (s, b) = call(
        &w,
        Method::POST,
        "/api/admin/roles",
        Some(make("Cafe\u{301} Lead")),
    )
    .await;
    assert_eq!((s, b), (StatusCode::CONFLICT, err("name_taken")));
    let (s, _) = call(&w, Method::POST, "/api/admin/roles", Some(make("Editor"))).await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, b) = call(
        &w,
        Method::POST,
        "/api/admin/roles",
        Some(make("\u{ff25}ditor")),
    )
    .await;
    assert_eq!((s, b), (StatusCode::CONFLICT, err("name_taken")));
}

// ---- FUZZ-10: project codes are plain --------------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn project_codes_are_ascii(pool: PgPool) {
    let w = world(pool).await;
    for bad in [
        "KES\u{1f600}",
        "K\u{435}S-2",
        "\u{ff2b}ES-3",
        "KES\u{202e}4",
    ] {
        let (s, b) = call(
            &w,
            Method::POST,
            "/api/projects",
            Some(json!({ "code": bad, "name": "x", "company_id": w.company.as_uuid() })),
        )
        .await;
        assert_eq!(
            (s, b),
            (StatusCode::UNPROCESSABLE_ENTITY, err("invalid_code")),
            "{bad:?}"
        );
    }
}

// ---- FUZZ-19: a pasted code with spaces (the sign-in tests cover the flow) ---------------------

#[test]
fn pasted_codes_lose_their_spaces() {
    assert_eq!(api::routes::auth::tidy_code(" 123 456 "), "123456");
    assert_eq!(api::routes::auth::tidy_code("123-456"), "123456");
    assert_eq!(api::routes::auth::tidy_code("12345"), "12345");
}

// ---- FUZZ-22: the Admin role keeps its name ---------------------------------------------------------

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn the_admin_role_cannot_be_renamed(pool: PgPool) {
    let w = world(pool).await;
    let (s, b) = call(
        &w,
        Method::PATCH,
        &format!("/api/admin/roles/{}", w.h.roles.admin.as_uuid()),
        Some(json!({ "name": "Boss" })),
    )
    .await;
    assert_eq!(
        (s, b),
        (StatusCode::UNPROCESSABLE_ENTITY, err("admin_role_fixed"))
    );
}
