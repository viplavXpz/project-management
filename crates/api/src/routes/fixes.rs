//! The My work feed, GET /api/me/fixes (E2, Plan 5 contract).
//!
//! Plan 4 Slice E fills this module. Foundation F4 created it empty and registered it
//! once (`routes/mod.rs`, the router in `lib.rs`, `openapi::parts`), so no slice edits those
//! files.

use axum::Router;

use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi()]
pub struct Doc;
