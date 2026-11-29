pub mod bootstrap;
pub mod config;
pub mod cookies;
pub mod error;
pub mod extract;
pub mod openapi;
pub mod preview_guard;
pub mod routes;
pub mod scope;
pub mod state;
#[cfg(feature = "test-endpoints")]
pub mod test_support;

pub use config::{Config, ConfigError};
pub use state::AppState;

use tower_http::trace::TraceLayer;

pub fn build_app(state: AppState) -> axum::Router {
    let app = routes::health::router()
        .merge(routes::auth::router())
        .merge(routes::me::router())
        .merge(routes::projects::router())
        .merge(routes::invitations::router())
        .merge(routes::admin_roles::router())
        .merge(routes::admin_users::router())
        .merge(routes::preview::router())
        .merge(openapi::router());
    #[cfg(feature = "test-endpoints")]
    let app = app.merge(test_support::router());
    app.layer(axum::middleware::from_fn_with_state(
        state.clone(),
        preview_guard::session_context,
    ))
    .layer(TraceLayer::new_for_http())
    .with_state(state)
}
