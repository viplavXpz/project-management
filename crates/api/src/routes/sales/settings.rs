//! Sales settings: statuses (`/api/sales/settings/statuses`, owner: lane A) and the follow-ups
//! of Dec 2026 (`/api/sales/settings/follow-ups`).
//!
//! `PUT` replaces the studio's status list (needs `sales.settings`; anyone else gets `404`). The
//! array order is the display order. Built-in statuses are renamed, hidden and re-flagged but never
//! deleted; a custom status can be added, and removed again while nobody is on it.
//!
//! The follow-ups: how far ahead "Later today" puts a call-back, the WhatsApp template sent after
//! the brochure, and who closes deals after a meeting (empty: nobody). Read and written with
//! `sales.settings` only.

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    routing::{get, put},
};
use db::sales::crm::status::{StatusInput, StatusesFail, put_statuses};
use db::tx::{with_user, with_user_read_only};
use domain::capability::Cap;
use domain::sales::followups::{
    Closer, CloserKey, FollowUpSettingError, LaterToday, LaterTodayKey, WhatsAppFollowUp,
    WhatsAppFollowUpKey, check_later_today,
};
use domain::sales::status::Lane;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::SalesUser;
use super::people::{Fail, StatusesResponse, json_body, statuses_of, unprocessable};
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sales/settings/statuses", put(put_statuses_route))
        .route(
            "/api/sales/settings/follow-ups",
            get(get_follow_ups).put(put_follow_ups),
        )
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

// ---------------------------------------------------------------------------------------------
// Follow-ups
// ---------------------------------------------------------------------------------------------

/// The follow-up settings, read and written together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FollowUpSettings {
    /// How many hours "Later today" puts a call-back ahead: 1 to 8 (default 3).
    pub later_today_hours: u8,
    /// The WhatsApp template sent after the brochure: an active template's name (default
    /// `cgi_call_followup`).
    pub whatsapp_template: String,
    /// Who closes deals after a meeting: a sales user. `null`: nobody (leads stay with their rep).
    pub closer_id: Option<Uuid>,
}

async fn follow_ups_of(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
) -> Result<FollowUpSettings, sqlx::Error> {
    let later = db::sales::settings::get::<LaterTodayKey>(c, studio).await?;
    let wa = db::sales::settings::get::<WhatsAppFollowUpKey>(c, studio).await?;
    let closer = db::sales::settings::get::<CloserKey>(c, studio).await?;
    Ok(FollowUpSettings {
        later_today_hours: later.hours,
        whatsapp_template: wa.template,
        closer_id: closer.user_id,
    })
}

#[utoipa::path(
    get, path = "/api/sales/settings/follow-ups", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = FollowUpSettings), (status = 404))
)]
async fn get_follow_ups(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<FollowUpSettings>, Fail> {
    user.require(Cap::SalesSettings)?;
    let SalesUser(p) = user;
    let out = with_user_read_only(&state.db, p.user_id, async |c| {
        follow_ups_of(c, p.studio_id).await
    })
    .await?;
    Ok(Json(out))
}

#[utoipa::path(
    put, path = "/api/sales/settings/follow-ups", tag = "sales",
    security(("session" = [])),
    request_body = FollowUpSettings,
    responses(
        (status = 200, body = FollowUpSettings),
        (status = 404),
        (status = 422, description = "later_today_out_of_range, unknown_template or closer_not_in_sales")
    )
)]
async fn put_follow_ups(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<FollowUpSettings>, JsonRejection>,
) -> Result<Json<FollowUpSettings>, Fail> {
    user.require(Cap::SalesSettings)?;
    let SalesUser(p) = user;
    let b = json_body(body)?;
    let refuse = |e: FollowUpSettingError| unprocessable(e.code());
    let later = LaterToday {
        hours: b.later_today_hours,
    };
    check_later_today(&later).map_err(refuse)?;
    let template = b.whatsapp_template.trim().to_string();
    let out = with_user(&state.db, p.user_id, async |c| {
        if db::sales::chat::templates::active_by_name(c, &template)
            .await?
            .is_none()
        {
            return Err(refuse(FollowUpSettingError::Template));
        }
        if let Some(closer) = b.closer_id
            && !db::sales::access::sales_reps(c, p.studio_id)
                .await?
                .iter()
                .any(|r| r.user_id.as_uuid() == closer)
        {
            return Err(refuse(FollowUpSettingError::Closer));
        }
        let studio = p.studio_id;
        let now = follow_ups_of(c, studio).await?;
        if now.later_today_hours != later.hours {
            db::sales::settings::put::<LaterTodayKey>(c, studio, p.user_id, &later).await?;
        }
        if now.whatsapp_template != template {
            let v = WhatsAppFollowUp {
                template: template.clone(),
            };
            db::sales::settings::put::<WhatsAppFollowUpKey>(c, studio, p.user_id, &v).await?;
        }
        if now.closer_id != b.closer_id {
            let v = Closer {
                user_id: b.closer_id,
            };
            db::sales::settings::put::<CloserKey>(c, studio, p.user_id, &v).await?;
        }
        Ok::<_, Fail>(follow_ups_of(c, studio).await?)
    })
    .await?;
    Ok(Json(out))
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(put_statuses_route, get_follow_ups, put_follow_ups),
    components(schemas(SalesStatusBody, PutStatuses, FollowUpSettings))
)]
pub struct Doc;
