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

/// Each route module's slice of the document, by module name. `build` merges them in this
/// order; the contract tests check that no two slices define the same schema name or operation
/// differently, because `OpenApi::merge` silently keeps the first one.
pub fn parts() -> Vec<(&'static str, utoipa::openapi::OpenApi)> {
    vec![
        ("health", routes::health::Doc::openapi()),
        ("auth", routes::auth::Doc::openapi()),
        ("google", routes::google::Doc::openapi()),
        ("me", routes::me::Doc::openapi()),
        // UI redesign: Find.
        ("find", routes::find::Doc::openapi()),
        // UI redesign: the setup checklist.
        ("setup", routes::setup::Doc::openapi()),
        ("projects", routes::projects::Doc::openapi()),
        ("project_draft", routes::project_draft::Doc::openapi()),
        ("companies", routes::companies::Doc::openapi()),
        ("templates", routes::templates::Doc::openapi()),
        ("calendar", routes::calendar::Doc::openapi()),
        ("milestones", routes::milestones::Doc::openapi()),
        ("tasks", routes::tasks::Doc::openapi()),
        ("plan_questions", routes::plan_questions::Doc::openapi()),
        ("plan_table", routes::plan_table::Doc::openapi()),
        ("plans", routes::plans::Doc::openapi()),
        ("date_changes", routes::date_changes::Doc::openapi()),
        ("history", routes::history::Doc::openapi()),
        ("delay_flags", routes::delay_flags::Doc::openapi()),
        ("delays", routes::delays::Doc::openapi()),
        ("notes", routes::notes::Doc::openapi()),
        ("project_people", routes::project_people::Doc::openapi()),
        ("invitations", routes::invitations::Doc::openapi()),
        ("admin_roles", routes::admin_roles::Doc::openapi()),
        ("admin_users", routes::admin_users::Doc::openapi()),
        ("preview", routes::preview::Doc::openapi()),
        ("uploads", routes::uploads::Doc::openapi()),
        ("slots", routes::slots::Doc::openapi()),
        ("versions", routes::versions::Doc::openapi()),
        ("media", routes::media::Doc::openapi()),
        ("sharing", routes::sharing::Doc::openapi()),
        ("downloads", routes::downloads::Doc::openapi()),
        ("briefs", routes::briefs::Doc::openapi()),
        ("finals", routes::finals::Doc::openapi()),
        ("admin_jobs", routes::admin_jobs::Doc::openapi()),
        ("audit", routes::audit::Doc::openapi()),
        // Plan 4 review (registered once by Foundation F4).
        ("comments", routes::comments::Doc::openapi()),
        ("conflicts", routes::conflicts::Doc::openapi()),
        ("rounds", routes::rounds::Doc::openapi()),
        ("record", routes::record::Doc::openapi()),
        ("requests", routes::requests::Doc::openapi()),
        ("addresses", routes::addresses::Doc::openapi()),
        ("verdicts", routes::verdicts::Doc::openapi()),
        ("model_view", routes::model_view::Doc::openapi()),
        ("snapshots", routes::snapshots::Doc::openapi()),
        ("review_state", routes::review_state::Doc::openapi()),
        ("assignments", routes::assignments::Doc::openapi()),
        ("hand_over", routes::hand_over::Doc::openapi()),
        ("qc", routes::qc::Doc::openapi()),
        ("comment_status", routes::comment_status::Doc::openapi()),
        ("feedback", routes::feedback::Doc::openapi()),
        ("fixes", routes::fixes::Doc::openapi()),
        ("schedule", routes::schedule::Doc::openapi()),
        ("my_work", routes::my_work::Doc::openapi()),
        // Plan 7
        ("live", routes::live::Doc::openapi()),
        ("notices", routes::notices::Doc::openapi()),
        ("notify_prefs", routes::notify_prefs::Doc::openapi()),
        ("hooks", routes::hooks::Doc::openapi()),
        ("admin_notify", routes::admin_notify::Doc::openapi()),
        ("admin_system", routes::admin_system::Doc::openapi()),
        // Plan 8:
        ("privacy", routes::privacy::Doc::openapi()),
        (
            "project_media_admin",
            routes::project_media_admin::Doc::openapi(),
        ),
        // Plan 8
        ("exports", routes::exports::Doc::openapi()),
        ("contact", routes::contact::Doc::openapi()),
        // Plan 6 client home and progress.
        ("client_progress", routes::client_progress::Doc::openapi()),
        ("client_home", routes::client_home::Doc::openapi()),
        // UX redesign S2.
        ("studio_home", routes::studio_home::Doc::openapi()),
        // Sales CRM: every lane's slice (contract C5.2).
        ("sales", routes::sales::openapi()),
        ("assistant", routes::assistant::Doc::openapi()),
    ]
}

/// The complete document.
pub fn build() -> utoipa::openapi::OpenApi {
    // The first slice (health) is the base: it carries the derived `openapi` version and info.
    let mut doc = routes::health::Doc::openapi();
    for (name, part) in parts() {
        if name != "health" {
            doc.merge(part);
        }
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
