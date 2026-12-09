//! Who reaches the helper's chat (design 5.5): a studio person whose role holds `assistant.use`,
//! who is not marked as a freelancer, outside a preview. Everyone else gets the uniform `404`
//! (a preview the guard's `403 preview_read_only`). Past the checks a switched-off helper (the
//! default) answers `200` with the sentence that says so. `GET /api/assistant/status` runs the
//! same checks and says why in a `200`, for the web's Ask button.

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use domain::capability::Cap;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;

use super::kit::{CHAT, OFF, STATUS, switch_on};
use crate::common::*;

fn ask() -> Value {
    super::kit::ask("How do I share a version with the client?")
}

async fn chat(h: &Harness, session: Option<&str>) -> (StatusCode, Value) {
    let res = h.call(Method::POST, CHAT, session, Some(ask())).await;
    (res.status(), body_json(res).await)
}

/// Past every check, the switched-off helper's answer.
fn past_the_checks() -> (StatusCode, Value) {
    (StatusCode::OK, json!({ "reply": OFF, "history": [] }))
}

async fn status(h: &Harness, session: Option<&str>) -> (StatusCode, Value) {
    let res = h.call(Method::GET, STATUS, session, None).await;
    (res.status(), body_json(res).await)
}

fn ends_on() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 31).unwrap()
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn a_freelancer_is_refused_whatever_the_role(pool: PgPool) {
    let h = harness(pool).await;
    // The control: a full-time artist passes every check.
    let ari = h
        .studio
        .staff("Ari Artist", "ari@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let ari_s = h.session_for(ari).await;
    assert_eq!(chat(&h, Some(&ari_s)).await, past_the_checks());
    // A freelancer with the Artist role (which holds assistant.use), and one with the Lead role.
    for (name, email, role) in [
        ("Fay Freelance", "fay@example.com", h.roles.artist),
        ("Lee Freelance", "lee@example.com", h.roles.lead),
    ] {
        let who = h
            .studio
            .freelancer(name, email, role, ends_on())
            .await
            .unwrap();
        let s = h.session_for(who).await;
        assert_eq!(
            chat(&h, Some(&s)).await,
            (StatusCode::NOT_FOUND, json!({ "error": "not_found" })),
            "{name}"
        );
    }
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn preview_is_refused(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let asha_s = h.session_for(asha).await;
    let ari = h
        .studio
        .staff("Ari Artist", "ari@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let res = h
        .call(
            Method::POST,
            &format!("/api/admin/preview/{ari}"),
            Some(&asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "the preview starts");
    let preview = cookie_value(&set_cookies(&res), "xp_session").unwrap();
    assert_eq!(
        chat(&h, Some(&preview)).await,
        (
            StatusCode::FORBIDDEN,
            json!({ "error": "preview_read_only" })
        )
    );
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn only_studio_holders_of_assistant_use_get_past_the_checks(pool: PgPool) {
    let h = harness(pool).await;
    // Signed out.
    assert_eq!(chat(&h, None).await.0, StatusCode::UNAUTHORIZED);

    // Admin (every capability) and Lead pass.
    let asha = h.admin_user().await;
    let lena = h
        .studio
        .staff("Lena Lead", "lena@xperie.nz", h.roles.lead)
        .await
        .unwrap();
    for who in [asha, lena] {
        let s = h.session_for(who).await;
        assert_eq!(chat(&h, Some(&s)).await, past_the_checks());
    }

    // A studio role without the capability, and a client: the uniform 404.
    let plain = h
        .studio
        .role(
            Side::Studio,
            "No helper",
            Some(ProjectScope::All),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let nora = h
        .studio
        .staff("Nora", "nora@xperie.nz", plain)
        .await
        .unwrap();
    let kestrel = h.studio.client_company("Kestrel").await.unwrap();
    let riya = h
        .studio
        .client(kestrel, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    for who in [nora, riya] {
        let s = h.session_for(who).await;
        assert_eq!(
            chat(&h, Some(&s)).await,
            (StatusCode::NOT_FOUND, json!({ "error": "not_found" }))
        );
    }

    // Taking the capability away from Lead closes the door on the next request.
    h.studio
        .set_role_caps(h.roles.lead, &[Cap::ProjectView])
        .await
        .unwrap();
    let s = h.session_for(lena).await;
    assert_eq!(chat(&h, Some(&s)).await.0, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "db::MIGRATOR")]
async fn status_says_why_in_a_200(pool: PgPool) {
    let h = harness(pool).await;
    let asha = h.admin_user().await;
    let asha_s = h.session_for(asha).await;
    let ari = h
        .studio
        .staff("Ari Artist", "ari@xperie.nz", h.roles.artist)
        .await
        .unwrap();
    let ari_s = h.session_for(ari).await;
    let fay = h
        .studio
        .freelancer(
            "Fay Freelance",
            "fay@example.com",
            h.roles.artist,
            ends_on(),
        )
        .await
        .unwrap();
    let fay_s = h.session_for(fay).await;
    let plain = h
        .studio
        .role(
            Side::Studio,
            "No helper",
            Some(ProjectScope::All),
            &[Cap::ProjectView],
        )
        .await
        .unwrap();
    let nora = h
        .studio
        .staff("Nora", "nora@xperie.nz", plain)
        .await
        .unwrap();
    let nora_s = h.session_for(nora).await;
    let kestrel = h.studio.client_company("Kestrel").await.unwrap();
    let riya = h
        .studio
        .client(kestrel, "Riya", "riya@kestrel.com")
        .await
        .unwrap();
    let riya_s = h.session_for(riya).await;

    assert_eq!(status(&h, None).await.0, StatusCode::UNAUTHORIZED);
    let off = (
        StatusCode::OK,
        json!({ "available": false, "reason": "off" }),
    );
    assert_eq!(status(&h, Some(&ari_s)).await, off);
    assert_eq!(status(&h, Some(&asha_s)).await, off);
    for s in [&nora_s, &riya_s] {
        assert_eq!(
            status(&h, Some(s)).await,
            (
                StatusCode::OK,
                json!({ "available": false, "reason": "not_allowed" })
            )
        );
    }
    // The built-in Freelancer role holds the capability; the mark on the person refuses them.
    assert_eq!(
        status(&h, Some(&fay_s)).await,
        (
            StatusCode::OK,
            json!({ "available": false, "reason": "freelancer" })
        )
    );

    switch_on(&h, 100, 20_000_000).await;
    assert_eq!(
        status(&h, Some(&ari_s)).await,
        (StatusCode::OK, json!({ "available": true }))
    );

    // A preview: off, whoever is previewed.
    let res = h
        .call(
            Method::POST,
            &format!("/api/admin/preview/{ari}"),
            Some(&asha_s),
            None,
        )
        .await;
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    let preview = cookie_value(&set_cookies(&res), "xp_session").unwrap();
    assert_eq!(
        status(&h, Some(&preview)).await,
        (
            StatusCode::OK,
            json!({ "available": false, "reason": "preview" })
        )
    );

    // No Gemini key: the same app without a model.
    let mut state = h.state.clone();
    state.assistant = api::state::AssistantDeps::not_configured();
    let app = api::build_app(state);
    let req = axum::http::Request::get(STATUS)
        .header(axum::http::header::COOKIE, format!("xp_session={ari_s}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let res = tower::ServiceExt::oneshot(app.clone(), req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        body_json(res).await,
        json!({ "available": false, "reason": "not_configured" })
    );
    // The chat says so too, without asking anything.
    let req = axum::http::Request::post(CHAT)
        .header(axum::http::header::COOKIE, format!("xp_session={ari_s}"))
        .header(axum::http::header::CONTENT_TYPE, "application/json")
        .body(axum::body::Body::from(ask().to_string()))
        .unwrap();
    let res = tower::ServiceExt::oneshot(app, req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        body_json(res).await["reply"],
        "The helper isn't set up yet. An admin needs to add the Gemini key."
    );
}
