//! Team board, numbers, onboarding. Owner: lane H. Path prefixes: `/api/sales/board`, `/api/sales/numbers`, `/api/sales/onboard`, `/api/sales/settings/lead`.
//! Laid empty by the foundation (contract C5.2); the lane fills the router and the doc.

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi()]
pub struct Doc;
