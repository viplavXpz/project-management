pub mod config;
pub mod error;
pub mod routes;
pub mod state;

pub use config::{Config, ConfigError};
pub use state::AppState;

use tower_http::trace::TraceLayer;

pub fn build_app(state: AppState) -> axum::Router {
    routes::health::router()
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}
