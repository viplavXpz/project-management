//! Who reaches the helper's chat (design 5.5): a studio person whose role holds `assistant.use`,
//! who is not marked as a freelancer, outside a preview. Everyone else gets the uniform `404`
//! (a preview the guard's `403 preview_read_only`). Task 0's route answers `501 not_built`
//! past the checks; lane 2 builds the chat behind them.

use axum::http::{Method, StatusCode};
use chrono::NaiveDate;
use domain::capability::Cap;
use domain::principal::{ProjectScope, Side};
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::common::*;

const CHAT: &str = "/api/assistant/chat";

fn ask() -> Value {
    json!({ "message": "How do I share a version with the client?" })
}

async fn chat(h: &Harness, session: Option<&str>) -> (StatusCode, Value) {
    let res = h.call(Method::POST, CHAT, session, Some(ask())).await;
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
    assert_eq!(
        chat(&h, Some(&ari_s)).await,
        (StatusCode::NOT_IMPLEMENTED, json!({ "error": "not_built" }))
    );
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
        assert_eq!(chat(&h, Some(&s)).await.0, StatusCode::NOT_IMPLEMENTED);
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
