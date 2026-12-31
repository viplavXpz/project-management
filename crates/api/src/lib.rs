// The test-only endpoints wipe the database and mint sessions. They exist for the browser tests
// (debug builds) and must never be part of a release build.
#[cfg(all(feature = "test-endpoints", not(debug_assertions)))]
compile_error!("the `test-endpoints` feature must never be enabled in a release build");

// Plan 8 H4: rate limits and the burst alert.
pub mod abuse;
/// The AI helper's chat engine: its instructions, read tools and limits (routes in `routes::assistant`).
pub mod assistant;
pub mod bootstrap;
pub mod config;
pub mod cookies;
pub mod delivery;
// AI helper plan, Phase 1: the project draft.
pub mod draft;
pub mod error;
// Plan 8: H3 decision-history export (rows, CSV, HTML).
pub mod export;
pub mod extract;
pub mod idempotency;
// Plan 7: live updates (S6).
pub mod live;
pub mod openapi;
pub mod ops;
pub mod preview_guard;
pub mod project_gate;
#[cfg(feature = "test-endpoints")]
pub mod review_fixture;
pub mod routes;
// Sales CRM (foundation, contract C5): provider adapters and the job runner.
pub mod sales_deps;
pub mod sales_jobs;
pub mod scope;
pub mod security;
pub mod share_runner;
pub mod state;
#[cfg(feature = "test-endpoints")]
pub mod test_support;
#[cfg(feature = "test-endpoints")]
pub mod test_support_assistant;
#[cfg(feature = "test-endpoints")]
pub mod test_support_client_home;
#[cfg(feature = "test-endpoints")]
pub mod test_support_hooks;
#[cfg(feature = "test-endpoints")]
pub mod test_support_my_work;
#[cfg(feature = "test-endpoints")]
pub mod test_support_notify;
#[cfg(feature = "test-endpoints")]
pub mod test_support_sales;
#[cfg(feature = "test-endpoints")]
pub mod test_support_schedule;
#[cfg(feature = "test-endpoints")]
pub mod test_support_ux_world;
pub mod watchdog;

pub use config::{Config, ConfigError};
pub use state::AppState;

use std::time::Duration;

use tower_http::timeout::TimeoutLayer;

/// The whole API. Layers, outermost first: request log, the cross-site guard and `no-store`
/// (`security::layer`), request timeout (a request running longer is answered `503` and
/// dropped), the JSON control-character check (`security::json_strings`), the session/preview
/// context.
pub fn build_app(state: AppState) -> axum::Router {
    let timeout = Duration::from_secs(state.config.request_timeout_secs);
    let app = routes::health::router()
        .merge(routes::auth::router())
        .merge(routes::me::router())
        .merge(routes::find::router())
        .merge(routes::setup::router())
        .merge(routes::projects::router())
        .merge(routes::project_draft::router())
        .merge(routes::companies::router())
        .merge(routes::templates::router())
        .merge(routes::calendar::router())
        .merge(routes::milestones::router())
        .merge(routes::tasks::router())
        .merge(routes::plan_questions::router())
        .merge(routes::plan_table::router())
        .merge(routes::plans::router())
        .merge(routes::date_changes::router())
        .merge(routes::history::router())
        .merge(routes::delay_flags::router())
        .merge(routes::delays::router())
        .merge(routes::notes::router())
        .merge(routes::project_people::router())
        .merge(routes::invitations::router())
        .merge(routes::admin_roles::router())
        .merge(routes::admin_users::router())
        .merge(routes::preview::router())
        .merge(routes::uploads::router())
        .merge(routes::slots::router())
        .merge(routes::versions::router())
        .merge(routes::media::router())
        .merge(routes::sharing::router())
        .merge(routes::downloads::router())
        .merge(routes::briefs::router())
        .merge(routes::finals::router())
        .merge(routes::admin_jobs::router())
        .merge(routes::audit::router())
        // Plan 4 review (registered once by Foundation F4; the slices fill the modules).
        .merge(routes::comments::router())
        .merge(routes::conflicts::router())
        .merge(routes::rounds::router())
        .merge(routes::record::router())
        .merge(routes::requests::router())
        .merge(routes::addresses::router())
        .merge(routes::verdicts::router())
        .merge(routes::model_view::router())
        .merge(routes::snapshots::router())
        .merge(routes::review_state::router())
        .merge(routes::assignments::router())
        .merge(routes::hand_over::router())
        .merge(routes::qc::router())
        .merge(routes::comment_status::router())
        .merge(routes::feedback::router())
        .merge(routes::fixes::router())
        .merge(routes::schedule::router())
        .merge(routes::my_work::router())
        // Plan 7 (S5)
        .merge(routes::notices::router())
        .merge(routes::notify_prefs::router())
        // Plan 7 (S3): webhooks, one-click unsubscribe, the admin notification page.
        .merge(routes::hooks::router())
        .merge(routes::admin_notify::router())
        .merge(routes::admin_system::router())
        // Plan 8:
        .merge(routes::privacy::router())
        .merge(routes::project_media_admin::router())
        // Plan 8
        .merge(routes::exports::router())
        .merge(routes::contact::router())
        // Plan 6 client home and progress.
        .merge(routes::client_progress::router())
        .merge(routes::client_home::router())
        .merge(routes::studio_home::router())
        // Sales CRM: every lane's routes (contract C5.2).
        .merge(routes::sales::router())
        // AI helper.
        .merge(routes::assistant::router())
        .merge(openapi::router());
    #[cfg(feature = "test-endpoints")]
    let app = app
        .merge(test_support::router())
        .merge(test_support_schedule::router())
        .merge(test_support_my_work::router())
        .merge(test_support_client_home::router())
        .merge(test_support_notify::router())
        .merge(test_support_hooks::router())
        .merge(test_support_sales::router())
        .merge(test_support_assistant::router())
        .merge(test_support_ux_world::router());
    // AI helper: a request replayed for a confirmed card line marks its audit entries "via the
    // helper" (innermost: inside the idempotency layer's own task, around every handler).
    let app = app.layer(axum::middleware::from_fn(
        assistant::apply::via_assistant_scope,
    ));
    // PERM-3, FUZZ-1: a project the caller cannot see is `404`, an archived one is read-only for
    // planning writes, before any handler reads the body. Inside the record limit below, which
    // counts attempts however the request ends.
    let app = app.layer(axum::middleware::from_fn_with_state(
        state.clone(),
        project_gate::layer,
    ));
    // Plan 8 H4: inside the session context (the session is known), before every handler.
    let app = app.layer(axum::middleware::from_fn_with_state(
        state.clone(),
        abuse::record_limit,
    ));
    // RACE-6: `Idempotency-Key` on the create endpoints (needs the session, so inside it).
    let app = app.layer(axum::middleware::from_fn(idempotency::layer));
    let app = app.layer(axum::middleware::from_fn_with_state(
        state.clone(),
        preview_guard::session_context,
    ));
    // Outside the session context (which reads the database): the test seed waits for every
    // request in flight (test_support::SEED_GATE).
    #[cfg(feature = "test-endpoints")]
    let app = app.layer(axum::middleware::from_fn(test_support::seed_gate));
    // Plan 8 H6: control characters in JSON strings are refused before any handler (inside the
    // timeout, which bounds reading the body).
    let app = app.layer(axum::middleware::from_fn(security::json_strings));
    let app = app.layer(TimeoutLayer::with_status_code(ops::TIMEOUT_STATUS, timeout));
    // Plan 7 (S6): the live stream stays open for hours, so it is mounted outside the request
    // timeout (and outside the test seed gate, which waits for every request in flight); it
    // still gets the session context.
    let live = routes::live::router().layer(axum::middleware::from_fn_with_state(
        state.clone(),
        preview_guard::session_context,
    ));
    let assistant = state.assistant.clone();
    let app = app
        .merge(live)
        // Plan 8 H6: the cross-site guard and `no-store`, outermost after the request log.
        .layer(axum::middleware::from_fn(security::json_errors))
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            security::layer,
        ))
        // Inside the request log: a refusal's code goes on its line (30 Dec).
        .layer(axum::middleware::from_fn(ops::log_error_code))
        .layer(ops::trace_layer())
        .with_state(state);
    // AI helper: a confirmed card replays its lines through this very router, every layer
    // included (`assistant::apply`). The state holds the router and the router holds the state:
    // an `Arc` cycle that is never freed, which is right for the one app a process serves (a
    // test harness leaks one per test). Set once; a second `build_app` on the same state keeps
    // the first.
    let _ = assistant.router.set(app.clone());
    app
}
