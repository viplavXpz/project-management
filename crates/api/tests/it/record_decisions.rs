//! Plan 3B Task 7: recording client decisions on the client's behalf over HTTP (plan
//! confirmations, date-change decisions, agreed changes in one step), who may record, and what
//! each audience reads afterwards. A `FixedClock` at Tue 2026-12-01 09:00 UTC (14:30 IST);
//! the projects were created on 2026-11-01.

use crate::common::*;
use auth::session::{SessionToken, session_ttl};
use axum::body::{Body, Bytes};
use axum::http::{Method, Response, StatusCode};
use chrono::{NaiveDate, TimeZone, Utc};
use db::roles::seed_builtin_roles;
use db::testing::{MemberStatus, NewVersion};
use domain::capability::Cap;
use domain::clock::Clock;
use domain::ids::{ClientCompanyId, MilestoneId, ProjectId, UserId};
use domain::planning::MilestoneKind;
use domain::principal::{ProjectScope, Side};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sqlx::PgPool;

pub(crate) fn d(month: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, month, day).expect("valid date")
}

pub(crate) struct World {
    pub h: Harness,
    pub company: ClientCompanyId,
    pub p1: ProjectId,
    /// A project with no client members at all.
    pub p2: ProjectId,
    pub asha: UserId,
    pub lena: UserId,
    pub arun: UserId,
    pub riya: UserId,
    pub asha_s: String,
    pub lena_s: String,
    pub arun_s: String,
    pub riya_s: String,
    /// P1 also has an internal milestone, Modelling (Dec 1-5).
    pub review: MilestoneId,
    pub delivery: MilestoneId,
    /// P2: review (Dec 6-10), delivery (11-15).
    pub p2_review: MilestoneId,
    pub p2_delivery: MilestoneId,
}

pub(crate) async fn world(pool: PgPool) -> World {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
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
    sqlx::query("update app.projects set created_at = '2026-11-01T00:00:00Z'")
        .execute(&h.db.admin)
        .await
        .unwrap();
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
    let ms = |p, pos, name, kind, a, b| {
        let h = &h;
        async move { h.studio.milestone(p, pos, name, kind, a, b).await.unwrap() }
    };
    ms(
        p1,
        0,
        "Modelling",
        MilestoneKind::Internal,
        d(12, 1),
        d(12, 5),
    )
    .await;
    let review = ms(
        p1,
        1,
        "Layout review",
        MilestoneKind::Review,
        d(12, 6),
        d(12, 10),
    )
    .await;
    let delivery = ms(
        p1,
        2,
        "Final delivery",
        MilestoneKind::Delivery,
        d(12, 11),
        d(12, 15),
    )
    .await;
    let p2_review = ms(
        p2,
        0,
        "Look review",
        MilestoneKind::Review,
        d(12, 6),
        d(12, 10),
    )
    .await;
    let p2_delivery = ms(
        p2,
        1,
        "Delivery",
        MilestoneKind::Delivery,
        d(12, 11),
        d(12, 15),
    )
    .await;
    World {
        asha_s: h.session_for(asha).await,
        lena_s: h.session_for(lena).await,
        arun_s: h.session_for(arun).await,
        riya_s: h.session_for(riya).await,
        h,
        company,
        p1,
        p2,
        asha,
        lena,
        arun,
        riya,
        review,
        delivery,
        p2_review,
        p2_delivery,
    }
}

pub(crate) async fn call(
    w: &World,
    method: Method,
    uri: &str,
    s: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let res = w.h.call(method, uri, Some(s), body).await;
    (res.status(), body_json(res).await)
}

async fn raw(res: Response<Body>) -> (StatusCode, Bytes) {
    let status = res.status();
    (status, res.into_body().collect().await.unwrap().to_bytes())
}

pub(crate) async fn scalar_i64(w: &World, sql: &str) -> i64 {
    sqlx::query_scalar(sql)
        .fetch_one(&w.h.db.admin)
        .await
        .unwrap()
}

pub(crate) fn agreed(note: &str) -> Value {
    json!({ "via": "call", "agreed_on": "2026-11-30", "note": note })
}

pub(crate) fn plan_uri(p: ProjectId, tail: &str) -> String {
    format!("/api/projects/{p}/plan{tail}")
}

/// What the Lead sees on P1: the client-facing dates.
pub(crate) fn p1_dates(w: &World) -> Value {
    json!([
        { "milestone_id": w.review.as_uuid(), "due_date": "2026-12-10" },
        { "milestone_id": w.delivery.as_uuid(), "due_date": "2026-12-15" },
    ])
}

fn p2_dates(w: &World) -> Value {
    json!([
        { "milestone_id": w.p2_review.as_uuid(), "due_date": "2026-12-10" },
        { "milestone_id": w.p2_delivery.as_uuid(), "due_date": "2026-12-15" },
    ])
}

pub(crate) async fn record_confirmation(
    w: &World,
    p: ProjectId,
    s: &str,
    body: Value,
) -> (StatusCode, Value) {
    call(
        w,
        Method::POST,
        &plan_uri(p, "/record-confirmation"),
        s,
        Some(body),
    )
    .await
}

pub(crate) async fn request_move(w: &World, p: ProjectId, m: MilestoneId, to: &str) -> String {
    let (status, body) = call(
        w,
        Method::POST,
        &format!("/api/projects/{p}/date-changes"),
        &w.lena_s,
        Some(
            json!({ "milestone_id": m.as_uuid(), "to_date": to, "reason": "Assets arrived late" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["id"].as_str().unwrap().to_string()
}

pub(crate) async fn record_decision(
    w: &World,
    id: &str,
    s: &str,
    approve: bool,
    agreed: Value,
) -> (StatusCode, Value) {
    call(
        w,
        Method::POST,
        &format!("/api/date-changes/{id}/record-decision"),
        s,
        Some(json!({ "approve": approve, "agreed": agreed })),
    )
    .await
}

async fn record_change(w: &World, p: ProjectId, s: &str, body: Value) -> (StatusCode, Value) {
    call(
        w,
        Method::POST,
        &format!("/api/projects/{p}/date-changes/record"),
        s,
        Some(body),
    )
    .await
}

async fn client_due(w: &World, p: ProjectId, s: &str) -> Vec<(String, Option<String>)> {
    let (_, ms) = call(
        w,
        Method::GET,
        &format!("/api/projects/{p}/milestones"),
        s,
        None,
    )
    .await;
    ms.as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["name"].as_str().unwrap().to_string(),
                m["due_date"].as_str().map(str::to_string),
            )
        })
        .collect()
}

/// A session for `user` of another studio.
async fn foreign_session(w: &World, studio: domain::ids::StudioId, user: UserId) -> String {
    let token = SessionToken::generate().unwrap();
    let now = w.h.clock.now();
    db::sessions::create(
        &w.h.db.app,
        db::sessions::NewSession {
            studio_id: studio,
            user_id: user,
            token_hash: &token.hash(),
            now,
            expires_at: now + session_ttl(),
            user_agent: None,
            preview_target: None,
        },
    )
    .await
    .unwrap();
    token.encode()
}

/// A studio user with a custom role holding exactly `caps` on every project.
async fn custom_staff(w: &World, name: &str, caps: &[Cap]) -> (UserId, String) {
    let role =
        w.h.studio
            .role(Side::Studio, name, Some(ProjectScope::All), caps)
            .await
            .unwrap();
    let user =
        w.h.studio
            .staff(name, &format!("{}@xperie.nz", name.to_lowercase()), role)
            .await
            .unwrap();
    (user, w.h.session_for(user).await)
}

fn has_key(v: &Value, key: &str) -> bool {
    match v {
        Value::Object(map) => map.iter().any(|(k, v)| k == key || has_key(v, key)),
        Value::Array(items) => items.iter().any(|v| has_key(v, key)),
        _ => false,
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn lead_records_a_confirmation_and_the_client_sees_it(pool: PgPool) {
    let w = world(pool).await;
    let (status, sent) = call(&w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(
        (status, sent["version"].as_i64()),
        (StatusCode::OK, Some(1))
    );

    let (status, done) = record_confirmation(
        &w,
        w.p1,
        &w.lena_s,
        json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed("Agreed with Priya on the Monday call") }),
    )
    .await;
    assert_eq!(
        (status, done),
        (StatusCode::OK, json!({ "version": 1, "locked": 2 }))
    );

    let (status, plan) = call(&w, Method::GET, &plan_uri(w.p1, ""), &w.riya_s, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(plan["plan_status"], "confirmed");
    assert_eq!(plan["snapshot"]["status"], "confirmed");
    assert_eq!(
        plan["snapshot"]["on_behalf"],
        json!({ "via": "call", "agreed_on": "2026-11-30", "note": "Agreed with Priya on the Monday call" })
    );
    assert!(!has_key(&plan, "recorded_by") && !has_key(&plan, "confirmed_by"));
    let text = plan.to_string();
    assert!(!text.contains("Lena") && !text.contains(&w.lena.to_string()));

    let (_, plan) = call(&w, Method::GET, &plan_uri(w.p1, ""), &w.lena_s, None).await;
    let ob = &plan["snapshot"]["on_behalf"];
    assert_eq!(
        (
            ob["via"].as_str(),
            ob["note"].as_str(),
            ob["recorded_by"]["name"].as_str(),
            ob["recorded_by"]["user_id"].as_str(),
            ob["recorded_at"].as_str()
        ),
        (
            Some("call"),
            Some("Agreed with Priya on the Monday call"),
            Some("Lena"),
            Some(w.lena.to_string().as_str()),
            Some("2026-12-01T09:00:00Z")
        )
    );
    // The dates are locked, exactly as for the client's own confirmation.
    assert_eq!(
        client_due(&w, w.p1, &w.riya_s).await,
        vec![
            ("Modelling".to_string(), None),
            ("Layout review".to_string(), Some("2026-12-10".to_string())),
            ("Final delivery".to_string(), Some("2026-12-15".to_string())),
        ]
    );
    // Once recorded, neither the client nor a second recording confirms again.
    assert_eq!(
        call(
            &w,
            Method::POST,
            &plan_uri(w.p1, "/confirm"),
            &w.riya_s,
            Some(json!({ "version": 1 }))
        )
        .await,
        (
            StatusCode::CONFLICT,
            json!({ "error": "already_confirmed" })
        )
    );
    assert_eq!(
        record_confirmation(
            &w,
            w.p1,
            &w.asha_s,
            json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed("again") })
        )
        .await,
        (
            StatusCode::CONFLICT,
            json!({ "error": "already_confirmed" })
        )
    );
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.on_behalf_records").await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_needs_the_capability(pool: PgPool) {
    let w = world(pool).await;
    let uri = plan_uri(w.p1, "/record-confirmation");
    let body = json!({ "dates": p1_dates(&w), "agreed": agreed("Agreed on the call") });
    let (_, without) = custom_staff(&w, "Coordinator", &[Cap::ProjectView, Cap::PlanSend]).await;

    let other = w.h.db.studio("Other Studio").await.unwrap();
    let mut conn = w.h.db.admin.acquire().await.unwrap();
    let other_roles = seed_builtin_roles(&mut conn, other.id).await.unwrap();
    drop(conn);
    let other_lead = other
        .staff("Omar", "omar@other.studio", other_roles.lead)
        .await
        .unwrap();
    let other_s = foreign_session(&w, other.id, other_lead).await;

    let unknown = raw(w
        .h
        .call(
            Method::POST,
            &plan_uri(ProjectId::new(), "/record-confirmation"),
            Some(&w.lena_s),
            Some(body.clone()),
        )
        .await)
    .await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);
    for s in [&w.arun_s, &w.riya_s, &without, &other_s] {
        let got = raw(w
            .h
            .call(Method::POST, &uri, Some(s), Some(body.clone()))
            .await)
        .await;
        assert_eq!(got, unknown, "identical 404 bytes");
    }
    // Without the capability the body is not even read: a malformed one is the same 404.
    for s in [&w.arun_s, &w.riya_s, &without] {
        let got = raw(w
            .h
            .call(Method::POST, &uri, Some(s), Some(json!({ "x": 1 })))
            .await)
        .await;
        assert_eq!(got, unknown);
    }
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.on_behalf_records").await,
        0
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.plan_snapshots where status = 'confirmed'"
        )
        .await,
        0
    );

    // A custom studio role holding the capability records (from Draft it sends too, so it
    // also needs plan.send: gate C-2).
    let (_, with) = custom_staff(
        &w,
        "Producer",
        &[Cap::ProjectView, Cap::ClientDecisionRecord, Cap::PlanSend],
    )
    .await;
    let (status, done) = record_confirmation(&w, w.p1, &with, body).await;
    assert_eq!(
        (status, done),
        (StatusCode::OK, json!({ "version": 1, "locked": 2 }))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_cannot_record(pool: PgPool) {
    let w = world(pool).await;
    // A pending request on a confirmed plan, so every record route has a target.
    let (status, _) = call(&w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &w,
        Method::POST,
        &plan_uri(w.p1, "/confirm"),
        &w.riya_s,
        Some(json!({ "version": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let request = request_move(&w, w.p1, w.review, "2026-12-12").await;
    let records = scalar_i64(&w, "select count(*) from app.on_behalf_records").await;
    let audits = scalar_i64(
        &w,
        "select count(*) from app.audit_events where action not like 'preview.%'",
    )
    .await;

    let res =
        w.h.call(
            Method::POST,
            &format!("/api/admin/preview/{}", w.lena),
            Some(&w.asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let preview = cookie_value(&set_cookies(&res), "xp_session").unwrap();
    let read_only = (
        StatusCode::FORBIDDEN,
        json!({ "error": "preview_read_only" }),
    );
    assert_eq!(
        record_confirmation(
            &w,
            w.p1,
            &preview,
            json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed("x") })
        )
        .await,
        read_only
    );
    assert_eq!(
        record_decision(&w, &request, &preview, true, agreed("x")).await,
        read_only
    );
    assert_eq!(
        record_change(
            &w,
            w.p1,
            &preview,
            json!({ "milestone_id": w.delivery.as_uuid(), "kind": "move", "to_date": "2026-12-18", "reason": "r", "agreed": agreed("x") })
        )
        .await,
        read_only
    );
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.on_behalf_records").await,
        records
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.audit_events where action not like 'preview.%'"
        )
        .await,
        audits
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.date_change_requests where status = 'pending'"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn agreement_is_validated(pool: PgPool) {
    let w = world(pool).await;
    let body = |via: &str, on: &str, note: &str| json!({ "dates": p1_dates(&w), "agreed": { "via": via, "agreed_on": on, "note": note } });
    let refused = |code: &str| (StatusCode::UNPROCESSABLE_ENTITY, json!({ "error": code }));
    for (b, code) in [
        (body("phone", "2026-11-30", "ok"), "bad_channel"),
        (body("call", "2026-11-30", "   "), "agreement_note_required"),
        (
            body("call", "2026-11-30", &"x".repeat(301)),
            "agreement_note_too_long",
        ),
        (
            body("call", "2026-11-30", "agreed\u{202e}then"),
            "agreement_bad_characters",
        ),
        (body("call", "2025-10-31", "ok"), "agreed_too_long_ago"),
        (body("call", "2026-12-02", "ok"), "agreed_in_future"),
    ] {
        assert_eq!(
            record_confirmation(&w, w.p1, &w.lena_s, b).await,
            refused(code)
        );
    }
    // A missing or malformed agreement is a bad request.
    assert_eq!(
        record_confirmation(&w, w.p1, &w.lena_s, json!({ "dates": p1_dates(&w) }))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        record_confirmation(&w, w.p1, &w.lena_s, body("call", "not-a-date", "ok"))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    // "Today" is the injected clock in IST: 18:29:59Z is still Dec 1 there, 18:30:00Z is Dec 2.
    w.h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 1, 18, 29, 59).unwrap());
    assert_eq!(
        record_confirmation(&w, w.p1, &w.lena_s, body("call", "2026-12-02", "ok")).await,
        refused("agreed_in_future")
    );
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.on_behalf_records").await,
        0
    );
    w.h.clock
        .set(Utc.with_ymd_and_hms(2026, 12, 1, 18, 30, 0).unwrap());
    let (status, done) =
        record_confirmation(&w, w.p1, &w.lena_s, body("call", "2026-12-02", "ok")).await;
    assert_eq!(
        (status, done),
        (StatusCode::OK, json!({ "version": 1, "locked": 2 }))
    );

    // The other record routes validate the same way.
    let request = request_move(&w, w.p1, w.review, "2026-12-12").await;
    assert_eq!(
        record_decision(
            &w,
            &request,
            &w.lena_s,
            true,
            json!({ "via": "fax", "agreed_on": "2026-11-30", "note": "ok" })
        )
        .await,
        refused("bad_channel")
    );
    assert_eq!(
        record_change(
            &w,
            w.p1,
            &w.lena_s,
            json!({ "milestone_id": w.delivery.as_uuid(), "kind": "move", "to_date": "2026-12-18", "reason": "r",
                    "agreed": { "via": "call", "agreed_on": "2026-11-30", "note": "" } })
        )
        .await,
        refused("agreement_note_required")
    );
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.on_behalf_records").await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_from_draft_with_changed_dates_is_409(pool: PgPool) {
    let w = world(pool).await;
    let changed = (StatusCode::CONFLICT, json!({ "error": "plan_changed" }));
    // Another date than the live one.
    assert_eq!(
        record_confirmation(
            &w,
            w.p1,
            &w.lena_s,
            json!({ "dates": [
                { "milestone_id": w.review.as_uuid(), "due_date": "2026-12-11" },
                { "milestone_id": w.delivery.as_uuid(), "due_date": "2026-12-15" },
            ], "agreed": agreed("ok") })
        )
        .await,
        changed
    );
    // A milestone missing from what the Lead saw.
    assert_eq!(
        record_confirmation(
            &w,
            w.p1,
            &w.lena_s,
            json!({ "dates": [
                { "milestone_id": w.delivery.as_uuid(), "due_date": "2026-12-15" },
            ], "agreed": agreed("ok") })
        )
        .await,
        changed
    );
    // A version on a plan that is a Draft: the Lead saw another state.
    assert_eq!(
        record_confirmation(
            &w,
            w.p1,
            &w.lena_s,
            json!({ "version": 1, "dates": p1_dates(&w), "agreed": agreed("ok") })
        )
        .await,
        changed
    );
    // Sent: a stale version is changed too.
    let (status, _) = call(&w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        record_confirmation(
            &w,
            w.p1,
            &w.lena_s,
            json!({ "version": 2, "dates": p1_dates(&w), "agreed": agreed("ok") })
        )
        .await,
        changed
    );
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.milestones where agreed_date is not null"
        )
        .await,
        0
    );
    assert_eq!(
        scalar_i64(&w, "select count(*) from app.on_behalf_records").await,
        0
    );
    // A Draft that is not ready is refused with the send rules.
    let empty =
        w.h.studio
            .project(w.company, "KES-3", "Empty")
            .await
            .unwrap();
    sqlx::query("update app.projects set created_at = '2026-11-01T00:00:00Z' where id = $1")
        .bind(empty.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    assert_eq!(
        record_confirmation(
            &w,
            empty,
            &w.lena_s,
            json!({ "dates": [], "agreed": agreed("ok") })
        )
        .await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "empty_plan" })
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn record_date_decision_and_one_step_change(pool: PgPool) {
    let w = world(pool).await;
    let (status, _) = call(&w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(
        &w,
        Method::POST,
        &plan_uri(w.p1, "/confirm"),
        &w.riya_s,
        Some(json!({ "version": 1 })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // Approve a pending move on the client's behalf.
    let moved = request_move(&w, w.p1, w.review, "2026-12-12").await;
    let (status, body) = record_decision(
        &w,
        &moved,
        &w.lena_s,
        true,
        agreed("Riya agreed on the call"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{body}");
    let already = (StatusCode::CONFLICT, json!({ "error": "already_decided" }));
    assert_eq!(
        record_decision(&w, &moved, &w.lena_s, false, agreed("again")).await,
        already
    );
    assert_eq!(
        call(
            &w,
            Method::POST,
            &format!("/api/date-changes/{moved}/decide"),
            &w.riya_s,
            Some(json!({ "approve": false }))
        )
        .await,
        already
    );

    // Decline one on the client's behalf: nothing moves.
    let declined = request_move(&w, w.p1, w.delivery, "2026-12-20").await;
    let (status, _) = record_decision(
        &w,
        &declined,
        &w.lena_s,
        false,
        agreed("Riya said no by email"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        client_due(&w, w.p1, &w.riya_s).await,
        vec![
            ("Modelling".to_string(), None),
            ("Layout review".to_string(), Some("2026-12-12".to_string())),
            ("Final delivery".to_string(), Some("2026-12-15".to_string())),
        ]
    );

    // One step: a change agreed before it was ever raised in the portal.
    let changes = format!("/api/projects/{}/date-changes", w.p1);
    let one_step = json!({ "milestone_id": w.delivery.as_uuid(), "kind": "move", "to_date": "2026-12-18",
                           "reason": "Client asked for more time", "agreed": agreed("Agreed in the review meeting") });
    let (status, created) = record_change(&w, w.p1, &w.lena_s, one_step.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let one = created["id"].as_str().unwrap().to_string();
    assert_eq!(
        client_due(&w, w.p1, &w.riya_s).await[2],
        ("Final delivery".to_string(), Some("2026-12-18".to_string()))
    );
    // The same change again is refused by the request's rules and writes nothing.
    assert_eq!(
        record_change(&w, w.p1, &w.lena_s, one_step).await,
        (
            StatusCode::UNPROCESSABLE_ENTITY,
            json!({ "error": "same_date" })
        )
    );
    // A pending request on the milestone refuses the one step, as the request alone would.
    let pending = request_move(&w, w.p1, w.review, "2026-12-13").await;
    assert_eq!(
        record_change(
            &w,
            w.p1,
            &w.lena_s,
            json!({ "milestone_id": w.review.as_uuid(), "kind": "move", "to_date": "2026-12-14", "reason": "r", "agreed": agreed("ok") })
        )
        .await,
        (
            StatusCode::CONFLICT,
            json!({ "error": "request_pending" })
        )
    );

    // The client's list shows how and when each was agreed, never who recorded it.
    let (_, seen) = call(&w, Method::GET, &changes, &w.riya_s, None).await;
    let by_id = |list: &Value, id: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .cloned()
            .unwrap()
    };
    assert_eq!(
        by_id(&seen, &one)["on_behalf"],
        json!({ "via": "call", "agreed_on": "2026-11-30", "note": "Agreed in the review meeting" })
    );
    assert_eq!(by_id(&seen, &one)["status"], "approved");
    assert_eq!(
        by_id(&seen, &declined)["on_behalf"]["note"],
        "Riya said no by email"
    );
    assert!(!has_key(&seen, "recorded_by") && !has_key(&seen, "decided_by"));
    assert!(!seen.to_string().contains(&w.lena.to_string()));
    let (_, studio) = call(&w, Method::GET, &changes, &w.lena_s, None).await;
    assert_eq!(
        by_id(&studio, &moved)["on_behalf"]["recorded_by"]["name"],
        "Lena"
    );
    assert_eq!(by_id(&studio, &moved)["decided_by"]["name"], "Lena");

    // One step needs date_change.request too; recording a decision does not.
    let (_, recorder) = custom_staff(
        &w,
        "Producer",
        &[Cap::ProjectView, Cap::ClientDecisionRecord],
    )
    .await;
    assert_eq!(
        record_change(
            &w,
            w.p1,
            &recorder,
            json!({ "milestone_id": w.delivery.as_uuid(), "kind": "move", "to_date": "2026-12-19", "reason": "r", "agreed": agreed("ok") })
        )
        .await,
        (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
    );
    let (status, _) = record_decision(&w, &pending, &recorder, true, agreed("ok")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn forged_request_ids_are_identical_404s(pool: PgPool) {
    let w = world(pool).await;
    let (status, _) = call(&w, Method::POST, &plan_uri(w.p2, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = record_confirmation(
        &w,
        w.p2,
        &w.lena_s,
        json!({ "version": 1, "dates": p2_dates(&w), "agreed": agreed("ok") }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let p2_request = request_move(&w, w.p2, w.p2_review, "2026-12-12").await;
    // A recorder who may record on P1 only.
    let role =
        w.h.studio
            .role(
                Side::Studio,
                "Assigned recorder",
                Some(ProjectScope::Assigned),
                &[Cap::ProjectView, Cap::ClientDecisionRecord],
            )
            .await
            .unwrap();
    let pia =
        w.h.studio
            .staff("Pia", "pia@xperie.nz", role)
            .await
            .unwrap();
    w.h.studio.assign(w.p1, pia).await.unwrap();
    let pia_s = w.h.session_for(pia).await;

    let attempt = |id: String| {
        let w = &w;
        let pia_s = &pia_s;
        async move {
            raw(w
                .h
                .call(
                    Method::POST,
                    &format!("/api/date-changes/{id}/record-decision"),
                    Some(pia_s),
                    Some(json!({ "approve": true, "agreed": agreed("ok") })),
                )
                .await)
            .await
        }
    };
    let unknown = attempt(uuid::Uuid::now_v7().to_string()).await;
    assert_eq!(unknown.0, StatusCode::NOT_FOUND);
    assert_eq!(attempt(p2_request.clone()).await, unknown);
    assert_eq!(attempt("not-a-uuid".to_string()).await, unknown);
    // The client lead of P1 cannot record either.
    let riya = raw(w
        .h
        .call(
            Method::POST,
            &format!("/api/date-changes/{p2_request}/record-decision"),
            Some(&w.riya_s),
            Some(json!({ "approve": true, "agreed": agreed("ok") })),
        )
        .await)
    .await;
    assert_eq!(riya, unknown);
    assert_eq!(
        scalar_i64(
            &w,
            "select count(*) from app.date_change_requests where status = 'pending'"
        )
        .await,
        1
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn recorded_decisions_are_audited_with_the_record(pool: PgPool) {
    let w = world(pool).await;
    let (status, _) = record_confirmation(
        &w,
        w.p1,
        &w.lena_s,
        json!({ "dates": p1_dates(&w), "agreed": agreed("Confirmed on the call") }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let moved = request_move(&w, w.p1, w.review, "2026-12-12").await;
    let (status, _) =
        record_decision(&w, &moved, &w.lena_s, true, agreed("Approved by email")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, created) = record_change(
        &w,
        w.p1,
        &w.lena_s,
        json!({ "milestone_id": w.delivery.as_uuid(), "kind": "move", "to_date": "2026-12-18", "reason": "More time",
                "agreed": { "via": "whatsapp", "agreed_on": "2026-12-01", "note": "On WhatsApp" } }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let one = created["id"].as_str().unwrap().to_string();

    let audit: Vec<(String, Option<uuid::Uuid>, Value)> = sqlx::query_as(
        "select action, actor_user_id, data from app.audit_events \
         where action in ('plan.confirmed', 'date_change.requested', 'date_change.approved') order by id",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    let records: Vec<(uuid::Uuid, String, uuid::Uuid)> = sqlx::query_as(
        "select id, note, subject_id from app.on_behalf_records order by recorded_at, note",
    )
    .fetch_all(&w.h.db.admin)
    .await
    .unwrap();
    let record_of = |note: &str| records.iter().find(|r| r.1 == note).unwrap().0;
    let actions: Vec<&str> = audit.iter().map(|a| a.0.as_str()).collect();
    assert_eq!(
        actions,
        vec![
            "plan.confirmed",
            "date_change.requested",
            "date_change.approved",
            "date_change.requested",
            "date_change.approved"
        ]
    );
    assert!(audit.iter().all(|a| a.1 == Some(w.lena.as_uuid())));
    assert_eq!(
        audit[0].2["on_behalf"],
        json!({ "id": record_of("Confirmed on the call"), "via": "call", "agreed_on": "2026-11-30", "note": "Confirmed on the call" })
    );
    assert!(
        audit[1].2.get("on_behalf").is_none(),
        "a plain request has no record"
    );
    assert_eq!(
        audit[2].2["on_behalf"]["id"],
        json!(record_of("Approved by email"))
    );
    let one_record = json!({ "id": record_of("On WhatsApp"), "via": "whatsapp", "agreed_on": "2026-12-01", "note": "On WhatsApp" });
    assert_eq!(audit[3].2["on_behalf"], one_record);
    assert_eq!(audit[4].2["on_behalf"], one_record);
    assert_eq!(
        records
            .iter()
            .find(|r| r.1 == "On WhatsApp")
            .unwrap()
            .2
            .to_string(),
        one
    );
    assert_eq!(
        records
            .iter()
            .find(|r| r.1 == "Approved by email")
            .unwrap()
            .2
            .to_string(),
        moved
    );
}

/// P2's stage, turn and health as the studio sees them.
async fn project(w: &World) -> (Option<String>, Option<String>, Option<String>) {
    let (_, p) = call(
        w,
        Method::GET,
        &format!("/api/projects/{}", w.p2),
        &w.lena_s,
        None,
    )
    .await;
    (
        p["stage"].as_str().map(str::to_string),
        p["turn"].as_str().map(str::to_string),
        p["health"].as_str().map(str::to_string),
    )
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn project_without_client_login_runs_end_to_end(pool: PgPool) {
    let w = world(pool).await;
    let s = |x: &str| Some(x.to_string());
    assert_eq!(
        scalar_i64(
            &w,
            &format!(
                "select count(*) from app.project_members m join app.users u on u.id = m.user_id \
                 where m.project_id = '{}' and u.side = 'client'",
                w.p2
            )
        )
        .await,
        0
    );
    // Sending answers with the notice instead of refusing.
    let (status, sent) = call(&w, Method::POST, &plan_uri(w.p2, "/send"), &w.lena_s, None).await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    assert_eq!(sent["notices"], json!(["no_client_confirmer"]));
    assert_eq!(project(&w).await.1, s("client"));
    // A project with a client lead gets no notice.
    let (_, sent_p1) = call(&w, Method::POST, &plan_uri(w.p1, "/send"), &w.lena_s, None).await;
    assert_eq!(sent_p1["notices"], json!([]));

    let (status, done) = record_confirmation(
        &w,
        w.p2,
        &w.lena_s,
        json!({ "version": 1, "dates": p2_dates(&w), "agreed": agreed("Confirmed by email") }),
    )
    .await;
    assert_eq!((status, done["locked"].as_i64()), (StatusCode::OK, Some(2)));
    assert_eq!(
        project(&w).await,
        (s("in_production"), s("studio"), s("on_track"))
    );

    let moved = request_move(&w, w.p2, w.p2_review, "2026-12-12").await;
    assert_eq!(
        project(&w).await,
        (s("with_client"), s("client"), s("at_risk"))
    );
    let (status, _) =
        record_decision(&w, &moved, &w.lena_s, true, agreed("Agreed on the call")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, p) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}", w.p2),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(
        (p["turn"].as_str(), p["health"].as_str()),
        (Some("studio"), Some("on_track"))
    );

    // A removal agreed outside the portal, in one step.
    let (status, created) = record_change(
        &w,
        w.p2,
        &w.lena_s,
        json!({ "milestone_id": w.p2_review.as_uuid(), "kind": "remove", "reason": "Not needed any more",
                "agreed": agreed("Agreed in the meeting") }),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let (_, ms) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/milestones", w.p2),
        &w.lena_s,
        None,
    )
    .await;
    let names: Vec<&str> = ms
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["Delivery"]);
    let (_, p) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}", w.p2),
        &w.lena_s,
        None,
    )
    .await;
    assert_eq!(
        (p["turn"].as_str(), p["health"].as_str()),
        (Some("studio"), Some("on_track"))
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn early_shared_version_names_only_its_milestone(pool: PgPool) {
    let w = world(pool).await;
    let v1 =
        w.h.studio
            .version(NewVersion {
                shared_as: Some(1),
                ..NewVersion::internal(w.review, 1, w.lena)
            })
            .await
            .unwrap();
    let (status, list) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/versions", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(
        (
            list[0]["milestone_name"].as_str(),
            list[0]["milestone_kind"].as_str()
        ),
        (Some("Layout review"), Some("review"))
    );
    let (_, one) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/versions/{v1}", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(one["milestone_name"], "Layout review");
    // Nothing else of the never-sent plan shows.
    let text = format!("{list}{one}");
    assert!(!text.contains("Modelling") && !text.contains("Final delivery"));
    let (_, ms) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/milestones", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(ms, json!([]));
    let (_, plan) = call(&w, Method::GET, &plan_uri(w.p1, ""), &w.riya_s, None).await;
    assert_eq!(plan, json!({ "plan_status": "draft" }));
    // The name is the milestone's as it is now.
    sqlx::query("update app.milestones set name = 'Look review' where id = $1")
        .bind(w.review.as_uuid())
        .execute(&w.h.db.admin)
        .await
        .unwrap();
    let (_, list) = call(
        &w,
        Method::GET,
        &format!("/api/projects/{}/versions", w.p1),
        &w.riya_s,
        None,
    )
    .await;
    assert_eq!(list[0]["milestone_name"], "Look review");
}
