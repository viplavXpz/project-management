//! Change cards and Confirm (design 5.3). Empty in Task 0; lane 3 adds the routes.

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
}

/// This module's slice of the OpenAPI contract (merged in `super::Doc`).
#[derive(utoipa::OpenApi)]
#[openapi()]
pub struct Doc;
