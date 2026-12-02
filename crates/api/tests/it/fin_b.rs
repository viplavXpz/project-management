//! Finishing round FIN-B: the leftovers of FUZZ-4 (one text rule for multi-line fields) and
//! FUZZ-7 (one code family for numbers outside their range).

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

async fn put_note(pool: PgPool, body: &str) -> (StatusCode, Value) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let project = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let res = h
        .call(
            Method::PUT,
            &format!("/api/projects/{}/note", project.as_uuid()),
            Some(&s),
            Some(json!({ "body": body })),
        )
        .await;
    let status = res.status();
    (status, body_json(res).await)
}

/// FUZZ-4: a studio note takes a pasted paragraph (newlines, a tab) like a comment does; a bidi
/// override is still refused with a sentence the web has (`invalid_note`).
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_note_takes_line_breaks_and_tabs_like_a_comment(pool: PgPool) {
    let (status, body) = put_note(pool, "first line\r\nsecond\tline\n\nthird").await;
    assert!(status.is_success(), "{status} {body}");
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_note_still_refuses_bidi_overrides(pool: PgPool) {
    let (status, body) = put_note(pool, "gpj\u{202E}exe").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"], "invalid_note");
}

/// FUZZ-7: a whole number a field cannot hold is `422 out_of_range` naming the field; a wrong
/// kind of value (a fraction, text) is `400 invalid_request`.
#[sqlx::test(migrator = "db::MIGRATOR")]
async fn numbers_outside_their_range_have_one_code(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let s = h.session_for(asha).await;
    let company = h.studio.client_company("Kestrel").await.unwrap();
    let project = h.studio.project(company, "KES-1", "Alpha").await.unwrap();
    let uri = format!("/api/projects/{}/milestones", project.as_uuid());
    let base = json!({ "name": "x", "kind": "internal", "planned_start": "2026-12-01", "planned_end": "2026-12-02" });
    let mut results = Vec::new();
    for position in [json!(-1), json!(2147483648_i64), json!(1.5), json!("3")] {
        let mut b = base.clone();
        b["position"] = position.clone();
        let res = h.call(Method::POST, &uri, Some(&s), Some(b)).await;
        let status = res.status();
        results.push((position, status, body_json(res).await));
    }
    assert_eq!(
        results[0].1,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{results:?}"
    );
    assert_eq!(results[0].2, json!({ "error": "out_of_range", "field": "position" }));
    assert_eq!(results[1].1, StatusCode::UNPROCESSABLE_ENTITY, "{results:?}");
    assert_eq!(results[1].2, json!({ "error": "out_of_range", "field": "position" }));
    for r in &results[2..] {
        assert_eq!(r.1, StatusCode::BAD_REQUEST, "{r:?}");
        assert_eq!(r.2, json!({ "error": "invalid_request", "field": "position" }));
    }
}
