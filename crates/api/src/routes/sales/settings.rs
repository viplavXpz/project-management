//! Sales settings: statuses (`/api/sales/settings/statuses`). Owner: lane A.
//!
//! `PUT` replaces the studio's status list (needs `sales.settings`; anyone else gets `404`). The
//! array order is the display order. Built-in statuses are renamed, hidden and re-flagged but never
//! deleted; a custom status can be added, and removed again while nobody is on it.

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    routing::put,
};
use db::sales::crm::status::{StatusInput, StatusesFail, put_statuses};
use db::tx::with_user;
use domain::capability::Cap;
use domain::sales::status::Lane;
use serde::Deserialize;

use super::SalesUser;
use super::people::{Fail, StatusesResponse, json_body, statuses_of, unprocessable};
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/sales/settings/statuses", put(put_statuses_route))
}

/// One status of the list.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SalesStatusBody {
    /// Capital letters, digits and `_`, starting with a letter, up to 20.
    pub code: String,
    pub label: String,
    /// Needed for a new status; ignored for a built-in one.
    pub lane: Option<Lane>,
    pub colour: Option<String>,
    pub needs_follow_up: bool,
    pub quick_button: bool,
    pub hidden: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PutStatuses {
    pub statuses: Vec<SalesStatusBody>,
}

const COLOURS: [&str; 10] = [
    "gray",
    "blue",
    "yellow",
    "orange",
    "turquoise",
    "green",
    "red",
    "pink",
    "purple",
    "sky",
];

fn valid_code(code: &str) -> bool {
    let mut chars = code.chars();
    code.len() <= 20
        && chars.next().is_some_and(|c| c.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

#[utoipa::path(
    put, path = "/api/sales/settings/statuses", tag = "sales",
    security(("session" = [])),
    request_body = PutStatuses,
    responses((status = 200, body = StatusesResponse), (status = 404),
              (status = 422, description = "too_many_quick_buttons, builtin_cannot_be_deleted, status_in_use or invalid_status"))
)]
async fn put_statuses_route(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<PutStatuses>, JsonRejection>,
) -> Result<Json<StatusesResponse>, Fail> {
    user.require(Cap::SalesSettings)?;
    let SalesUser(p) = user;
    let b = json_body(body)?;
    let mut input = Vec::with_capacity(b.statuses.len());
    for s in &b.statuses {
        let label = s.label.split_whitespace().collect::<Vec<_>>().join(" ");
        if !valid_code(&s.code) || label.is_empty() || label.chars().count() > 40 {
            return Err(unprocessable("invalid_status"));
        }
        if s.colour.as_deref().is_some_and(|c| !COLOURS.contains(&c)) {
            return Err(unprocessable("invalid_status"));
        }
        input.push(StatusInput {
            code: s.code.clone(),
            label,
            lane: s.lane,
            colour: s.colour.clone(),
            needs_follow_up: s.needs_follow_up,
            quick_button: s.quick_button,
            hidden: s.hidden,
        });
    }
    let now = state.clock.now();
    let r = with_user(&state.db, p.user_id, async |c| {
        put_statuses(c, p.studio_id, p.user_id, &input, now)
            .await
            .map_err(|e| match e {
                StatusesFail::BuiltinMissing => unprocessable("builtin_cannot_be_deleted"),
                StatusesFail::InUse => unprocessable("status_in_use"),
                StatusesFail::TooManyQuickButtons => unprocessable("too_many_quick_buttons"),
                StatusesFail::Invalid => unprocessable("invalid_status"),
                StatusesFail::Db(d) => d.into(),
            })?;
        Ok::<_, Fail>(statuses_of(c, p.studio_id).await?)
    })
    .await?;
    Ok(Json(r))
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(put_statuses_route),
    components(schemas(SalesStatusBody, PutStatuses))
)]
pub struct Doc;
