//! Calling: calls, the calling setup and the provider callbacks. Owner: lane C. Path prefixes: `/api/sales/calls`, `/api/sales/calling`, `/api/hooks/calls`, `/api/sales/settings/calling`.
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
