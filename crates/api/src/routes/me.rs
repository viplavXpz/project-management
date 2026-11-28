//! `GET /api/me`: the smallest authenticated endpoint (Task 6 extends the response).

use axum::{Json, Router, routing::get};
use serde_json::{Value, json};

use crate::{AppState, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/me", get(me))
}

async fn me(Authed(p): Authed) -> Json<Value> {
    Json(json!({ "user_id": p.user_id }))
}
