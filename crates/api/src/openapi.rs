//! The OpenAPI contract (`GET /api/openapi.json`).
//!
//! Each route module documents itself (`#[utoipa::path]` on its handlers and a `Doc` struct);
//! this module merges them and adds the session-cookie security scheme. The web app's types are
//! generated from this document (`npm run gen:api`), so the frontend cannot drift from what the
//! server really sends.

use axum::{Json, Router, routing::get};
use utoipa::OpenApi;
use utoipa::openapi::security::{ApiKey, ApiKeyValue, SecurityScheme};

use crate::{AppState, routes};

/// The complete document.
pub fn build() -> utoipa::openapi::OpenApi {
    let mut doc = routes::health::Doc::openapi();
    for part in [
        routes::auth::Doc::openapi(),
        routes::google::Doc::openapi(),
        routes::me::Doc::openapi(),
        routes::projects::Doc::openapi(),
        routes::companies::Doc::openapi(),
        routes::templates::Doc::openapi(),
        routes::calendar::Doc::openapi(),
        routes::milestones::Doc::openapi(),
        routes::tasks::Doc::openapi(),
        routes::plans::Doc::openapi(),
        routes::date_changes::Doc::openapi(),
        routes::delay_flags::Doc::openapi(),
        routes::notes::Doc::openapi(),
        routes::project_people::Doc::openapi(),
        routes::invitations::Doc::openapi(),
        routes::admin_roles::Doc::openapi(),
        routes::admin_users::Doc::openapi(),
        routes::preview::Doc::openapi(),
        routes::uploads::Doc::openapi(),
        routes::slots::Doc::openapi(),
        routes::versions::Doc::openapi(),
        routes::media::Doc::openapi(),
        routes::sharing::Doc::openapi(),
        routes::downloads::Doc::openapi(),
        routes::briefs::Doc::openapi(),
        routes::finals::Doc::openapi(),
        routes::admin_jobs::Doc::openapi(),
    ] {
        doc.merge(part);
    }
    doc.info.title = "Xperienz studio portal API".to_string();
    doc.info.version = env!("CARGO_PKG_VERSION").to_string();
    let components = doc.components.get_or_insert_with(Default::default);
    components.security_schemes.insert(
        "session".to_string(),
        SecurityScheme::ApiKey(ApiKey::Cookie(ApiKeyValue::new("xp_session"))),
    );
    doc
}

pub fn router() -> Router<AppState> {
    Router::new().route("/api/openapi.json", get(|| async { Json(build()) }))
}
