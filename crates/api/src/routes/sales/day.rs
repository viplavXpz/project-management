//! The rep's day: Today, parked, reps, cover. Owner: lane B. Path prefixes: `/api/sales/today`, `/api/sales/parked`, `/api/sales/reps`, `/api/sales/cover`, `/api/sales/settings/day`.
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
