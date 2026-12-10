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
    body::Bytes,
    extract::Path,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch, put},
};
use db::sales::crm::status::{
    NewStatus, StatusInput, StatusPatch, StatusWriteFail, StatusesFail, create_status,
    put_statuses, remove_status, update_status,
};
use db::tx::{with_user, with_user_read_only};
use domain::capability::Cap;
use domain::sales::followups::{
    Closer, CloserKey, FollowUpSettingError, LaterToday, LaterTodayKey, WhatsAppFollowUp,
    WhatsAppFollowUpKey, check_later_today,
};
use domain::sales::live::SalesTopic;
use domain::sales::status::{Lane, clean_short_code, messages, suggest_code};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::SalesUser;
use super::people::{
    Fail, StatusView, StatusesResponse, json_body, status_views, statuses_of, unprocessable,
};
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/sales/settings/statuses",
            put(put_statuses_route).post(create_status_route),
        )
        .route(
            "/api/sales/settings/statuses/{key}",
            patch(update_status_route).delete(remove_status_route),
        )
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
// One status at a time (sales redesign Part 2): rows saved in place. The key (`code`) never
// changes; the shown code (`short_code`) and the name are edited.
// ---------------------------------------------------------------------------------------------

/// A new status.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewStatusBody {
    /// The name, 1 to 40 characters.
    pub label: String,
    /// 1 to 12 of A-Z, 0-9 and _ (sent in small letters it is taken in capitals), unique in the
    /// studio. Left out: suggested from the name (initials, `HP` for "Hot prospect").
    pub short_code: Option<String>,
    pub lane: Lane,
    pub colour: Option<String>,
    pub needs_follow_up: bool,
    pub quick_button: bool,
    pub hidden: bool,
}

/// Move one place up or down the list.
#[derive(Debug, Clone, Copy, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusMove {
    Up,
    Down,
}

/// Changes to a status; a field left out stays as it is.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct StatusPatchBody {
    pub label: Option<String>,
    pub short_code: Option<String>,
    /// Fixed for the six the tool sets itself (`lane_fixed`).
    pub lane: Option<Lane>,
    pub colour: Option<String>,
    pub needs_follow_up: Option<bool>,
    pub quick_button: Option<bool>,
    pub hidden: Option<bool>,
    #[serde(rename = "move")]
    pub move_to: Option<StatusMove>,
}

/// Removing a status: where its people go (required when people are on it).
#[derive(Debug, Default, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveStatusBody {
    /// Another status's key, not hidden.
    pub move_to: Option<String>,
}

/// What a status write answers: the key written and the whole list, in order.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct StatusesChanged {
    /// The status created, changed or removed.
    pub key: String,
    /// People moved by a removal (0 otherwise).
    pub moved: i64,
    pub statuses: Vec<StatusView>,
}

/// A refusal of a status write: its code and its plain sentence.
fn status_refusal(e: StatusWriteFail) -> Fail {
    let (code, message): (&'static str, String) = match e {
        StatusWriteFail::NotFound => return Fail::Api(crate::error::ApiError::NotFound),
        StatusWriteFail::Db(d) => return Fail::from(d),
        StatusWriteFail::InvalidCode => ("invalid_code", messages::INVALID_CODE.into()),
        StatusWriteFail::CodeTaken => ("code_taken", messages::CODE_TAKEN.into()),
        StatusWriteFail::Invalid => ("invalid_status", messages::INVALID_STATUS.into()),
        StatusWriteFail::TooManyQuickButtons => {
            ("too_many_quick_buttons", messages::TOO_MANY_QUICK.into())
        }
        StatusWriteFail::LaneFixed => ("lane_fixed", messages::LANE_FIXED.into()),
        StatusWriteFail::SystemStatus => ("system_status", messages::SYSTEM_STATUS.into()),
        StatusWriteFail::InvalidMoveTo => ("invalid_move_to", messages::INVALID_MOVE_TO.into()),
        StatusWriteFail::MoveToRequired(n) => {
            return Fail::Coded(
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({
                    "error": "move_to_required", "code": "move_to_required", "people": n,
                    "message": messages::move_to_required(n),
                }),
            );
        }
    };
    Fail::Coded(
        StatusCode::UNPROCESSABLE_ENTITY,
        json!({ "error": code, "code": code, "message": message }),
    )
}

/// A name with its spaces tidied, 1 to 40 characters.
fn clean_label(raw: &str) -> Result<String, StatusWriteFail> {
    let label = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if label.is_empty() || label.chars().count() > 40 {
        Err(StatusWriteFail::Invalid)
    } else {
        Ok(label)
    }
}

fn check_colour(c: &Option<String>) -> Result<(), StatusWriteFail> {
    if c.as_deref().is_some_and(|c| !COLOURS.contains(&c)) {
        Err(StatusWriteFail::Invalid)
    } else {
        Ok(())
    }
}

#[utoipa::path(
    post, path = "/api/sales/settings/statuses", tag = "sales",
    security(("session" = [])),
    request_body = NewStatusBody,
    responses(
        (status = 201, body = StatusesChanged),
        (status = 404),
        (status = 422, description = "invalid_code, code_taken, invalid_status or too_many_quick_buttons; each with `message`, a plain sentence")
    )
)]
async fn create_status_route(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<NewStatusBody>, JsonRejection>,
) -> Result<Response, Fail> {
    user.require(Cap::SalesSettings)?;
    let SalesUser(p) = user;
    let b = json_body(body)?;
    let now = state.clock.now();
    let out = with_user(&state.db, p.user_id, async |c| {
        let label = clean_label(&b.label).map_err(status_refusal)?;
        check_colour(&b.colour).map_err(status_refusal)?;
        let short_code = match b.short_code.as_deref().map(clean_short_code) {
            Some(code) => code,
            None => {
                let rows = status_views(c).await?;
                let taken: Vec<&str> = rows.iter().map(|r| r.short_code.as_str()).collect();
                suggest_code(&label, &taken)
            }
        };
        let key = create_status(
            c,
            p.studio_id,
            p.user_id,
            &NewStatus {
                short_code,
                label,
                lane: b.lane,
                colour: b.colour.clone(),
                needs_follow_up: b.needs_follow_up,
                quick_button: b.quick_button,
                hidden: b.hidden,
            },
            now,
        )
        .await
        .map_err(status_refusal)?;
        Ok::<_, Fail>(StatusesChanged {
            key,
            moved: 0,
            statuses: status_views(c).await?,
        })
    })
    .await?;
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

#[utoipa::path(
    patch, path = "/api/sales/settings/statuses/{key}", tag = "sales",
    security(("session" = [])),
    params(("key" = String, Path, description = "The status's key (`code`)")),
    request_body = StatusPatchBody,
    responses(
        (status = 200, body = StatusesChanged),
        (status = 404),
        (status = 422, description = "invalid_code, code_taken, invalid_status, lane_fixed or too_many_quick_buttons; each with `message`")
    )
)]
async fn update_status_route(
    State(state): State<AppState>,
    user: SalesUser,
    Path(key): Path<String>,
    body: Result<Json<StatusPatchBody>, JsonRejection>,
) -> Result<Json<StatusesChanged>, Fail> {
    user.require(Cap::SalesSettings)?;
    let SalesUser(p) = user;
    let b = json_body(body)?;
    let now = state.clock.now();
    let out = with_user(&state.db, p.user_id, async |c| {
        let label = b
            .label
            .as_deref()
            .map(clean_label)
            .transpose()
            .map_err(status_refusal)?;
        check_colour(&b.colour).map_err(status_refusal)?;
        let patch = StatusPatch {
            short_code: b.short_code.as_deref().map(clean_short_code),
            label,
            lane: b.lane,
            colour: b.colour.clone(),
            needs_follow_up: b.needs_follow_up,
            quick_button: b.quick_button,
            hidden: b.hidden,
            move_by: b.move_to.map(|m| match m {
                StatusMove::Up => -1,
                StatusMove::Down => 1,
            }),
        };
        update_status(c, p.user_id, &key, &patch, now)
            .await
            .map_err(status_refusal)?;
        Ok::<_, Fail>(StatusesChanged {
            key: key.clone(),
            moved: 0,
            statuses: status_views(c).await?,
        })
    })
    .await?;
    Ok(Json(out))
}

#[utoipa::path(
    delete, path = "/api/sales/settings/statuses/{key}", tag = "sales",
    security(("session" = [])),
    params(("key" = String, Path, description = "The status's key (`code`)")),
    request_body(content = RemoveStatusBody, description = "Optional: needed when people are on the status"),
    responses(
        (status = 200, body = StatusesChanged),
        (status = 404),
        (status = 422, description = "system_status, move_to_required (with `people`, the count) or invalid_move_to; each with `message`")
    )
)]
async fn remove_status_route(
    State(state): State<AppState>,
    user: SalesUser,
    Path(key): Path<String>,
    body: Bytes,
) -> Result<Json<StatusesChanged>, Fail> {
    user.require(Cap::SalesSettings)?;
    let SalesUser(p) = user;
    let b: RemoveStatusBody = if body.iter().all(u8::is_ascii_whitespace) {
        RemoveStatusBody::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| Fail::Api(crate::error::ApiError::from_serde_message(&e.to_string())))?
    };
    let now = state.clock.now();
    let out = with_user(&state.db, p.user_id, async |c| {
        let moved = remove_status(c, p.user_id, &key, b.move_to.as_deref(), now)
            .await
            .map_err(status_refusal)?;
        // The moved people's owners see them change at once; the sales lead too.
        let mut owners: Vec<Uuid> = moved.iter().filter_map(|(_, o)| *o).collect();
        owners.sort();
        owners.dedup();
        for o in owners {
            db::sales::live::hint_user(
                c,
                p.studio_id,
                domain::ids::UserId(o),
                SalesTopic::Today,
                None,
            )
            .await?;
            db::sales::live::hint_user(
                c,
                p.studio_id,
                domain::ids::UserId(o),
                SalesTopic::Person,
                None,
            )
            .await?;
        }
        if !moved.is_empty() {
            db::sales::live::hint_all(c, p.studio_id, SalesTopic::Person, None).await?;
        }
        Ok::<_, Fail>(StatusesChanged {
            key: key.clone(),
            moved: moved.len() as i64,
            statuses: status_views(c).await?,
        })
    })
    .await?;
    Ok(Json(out))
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
    paths(
        put_statuses_route,
        create_status_route,
        update_status_route,
        remove_status_route,
        get_follow_ups,
        put_follow_ups
    ),
    components(schemas(
        SalesStatusBody,
        PutStatuses,
        FollowUpSettings,
        NewStatusBody,
        StatusMove,
        StatusPatchBody,
        RemoveStatusBody,
        StatusesChanged
    ))
)]
pub struct Doc;
