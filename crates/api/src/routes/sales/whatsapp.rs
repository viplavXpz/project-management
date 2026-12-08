//! WhatsApp threads and templates. Owner: lane D. Path prefixes: `/api/sales/whatsapp`.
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
