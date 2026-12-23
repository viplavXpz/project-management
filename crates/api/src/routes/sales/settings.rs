//! Sales settings: statuses (`/api/sales/settings/statuses`, owner: lane A) and the follow-ups
//! of Dec 2026 (`/api/sales/settings/follow-ups`).
//!
//! Statuses are written one at a time (needs `sales.settings`; anyone else gets `404`): create,
//! change (name, shown code, flags, lane, place in the list) and remove. The key never changes;
//! the nine the tool relies on are renamed, re-coded and hidden but never removed.
//!
//! The follow-ups: how far ahead "Later today" puts a call-back, the WhatsApp template sent after
//! an email with files (the "Brochure" template's PDF), and who closes deals after a meeting
//! (empty: nobody). Read and written with
//! `sales.settings` only.

use axum::{
    Json, Router,
    body::Bytes,
    extract::Path,
    extract::{State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use db::sales::crm::status::{
    NewStatus, StatusPatch, StatusWriteFail, create_status, remove_status, update_status,
};
use db::tx::{with_user, with_user_read_only};
use domain::capability::Cap;
use domain::sales::chat::templates::is_reminder_template;
use domain::sales::followups::{
    Closer, CloserKey, FollowUpSettingError, LaterToday, LaterTodayKey, WhatsAppFollowUp,
    WhatsAppFollowUpKey, check_later_today,
};
use domain::sales::live::SalesTopic;
use domain::sales::market::TemplateMarket;
use domain::sales::reminders::{
    EMAIL_TEMPLATE_NAME, Reminder, Schedule, ScheduleKey, WA_TEMPLATE, WA_TEMPLATE_NO_LINK, When,
};
use domain::sales::status::{Lane, clean_short_code, messages, suggest_code};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use super::SalesUser;
use super::people::{Fail, StatusView, json_body, status_views, unprocessable};
use crate::AppState;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sales/settings/statuses", post(create_status_route))
        .route(
            "/api/sales/settings/statuses/{key}",
            patch(update_status_route).delete(remove_status_route),
        )
        .route(
            "/api/sales/settings/follow-ups",
            get(get_follow_ups).put(put_follow_ups),
        )
        .route(
            "/api/sales/settings/meeting-reminders",
            get(get_reminders).put(put_reminders),
        )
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
    /// Fixed for the nine the tool relies on (`lane_fixed`).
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
    /// People moved: by a removal, or by a lane change (0 otherwise).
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
        StatusWriteFail::MeetingLaneHasPeople(n) => {
            return Fail::Coded(
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({
                    "error": "meeting_lane_has_people", "code": "meeting_lane_has_people",
                    "people": n, "message": messages::MEETING_LANE_HAS_PEOPLE,
                }),
            );
        }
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

/// Live hints for people a status change moved: their owners' Today and person screens, and the
/// sales lead's.
async fn hint_moved(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
    moved: &[(Uuid, Option<Uuid>)],
) -> Result<(), sqlx::Error> {
    let mut owners: Vec<Uuid> = moved.iter().filter_map(|(_, o)| *o).collect();
    owners.sort();
    owners.dedup();
    for o in owners {
        let o = domain::ids::UserId(o);
        db::sales::live::hint_user(c, studio, o, SalesTopic::Today, None).await?;
        db::sales::live::hint_user(c, studio, o, SalesTopic::Person, None).await?;
    }
    if !moved.is_empty() {
        db::sales::live::hint_all(c, studio, SalesTopic::Person, None).await?;
    }
    Ok(())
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
        (status = 422, description = "invalid_code, code_taken, invalid_status, lane_fixed, too_many_quick_buttons, or meeting_lane_has_people (a new meeting lane while people are on the status; with `people`, the count); each with `message`. A new lane moves the status's people (`moved`: how many), closed clearing their follow-up and next try, with a timeline entry each.")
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
        let moved = update_status(c, p.user_id, &key, &patch, now)
            .await
            .map_err(status_refusal)?;
        hint_moved(c, p.studio_id, &moved).await?;
        Ok::<_, Fail>(StatusesChanged {
            key: key.clone(),
            moved: moved.len() as i64,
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
        hint_moved(c, p.studio_id, &moved).await?;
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
    /// The WhatsApp template sent after an email with files (the brochure): an active template's
    /// name (default `cgi_call_followup`).
    pub whatsapp_template: String,
    /// Who closes India's deals after a meeting: a sales user. `null`: nobody (leads stay with
    /// their SDR).
    pub closer_id: Option<Uuid>,
    /// Who closes International deals (one closer per market, 22 Dec 2026; one person may be
    /// both). Absent: left as it is; `null`: nobody.
    #[serde(
        default,
        deserialize_with = "crate::routes::milestones::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Uuid>)]
    pub international_closer_id: Option<Option<Uuid>>,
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
        international_closer_id: Some(closer.international_id),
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
        (status = 422, description = "later_today_out_of_range, unknown_template, template_must_be_both (the template is for one market only) or closer_not_in_sales")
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
        // A template already chosen is not checked again: saving only a closer never fails on
        // it (it cannot be narrowed to one market while in use, 22 Dec 2026).
        let saved = db::sales::settings::get::<WhatsAppFollowUpKey>(c, p.studio_id).await?;
        if saved.template != template {
            let Some(t) = db::sales::chat::templates::active_by_name(c, &template)
                .await?
                .filter(|t| !is_reminder_template(&t.params))
            else {
                return Err(refuse(FollowUpSettingError::Template));
            };
            // It goes to leads of both markets (22 Dec 2026).
            if TemplateMarket::parse(&t.market).unwrap_or_default() != TemplateMarket::Both {
                return Err(unprocessable("template_must_be_both"));
            }
        }
        let reps = db::sales::access::sales_reps(c, p.studio_id).await?;
        for closer in [b.closer_id, b.international_closer_id.flatten()]
            .into_iter()
            .flatten()
        {
            if !reps.iter().any(|r| r.user_id.as_uuid() == closer) {
                return Err(refuse(FollowUpSettingError::Closer));
            }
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
        let international = match b.international_closer_id {
            None => now.international_closer_id.flatten(),
            Some(v) => v,
        };
        if now.closer_id != b.closer_id || now.international_closer_id.flatten() != international {
            let v = Closer {
                user_id: b.closer_id,
                international_id: international,
            };
            db::sales::settings::put::<CloserKey>(c, studio, p.user_id, &v).await?;
        }
        Ok::<_, Fail>(follow_ups_of(c, studio).await?)
    })
    .await?;
    Ok(Json(out))
}

// ---------------------------------------------------------------------------------------------
// Meeting reminders (22 Dec): the schedule of the reminders a lead gets before a meeting.
// ---------------------------------------------------------------------------------------------

/// An email template a reminder can use.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ReminderEmailChoice {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MeetingReminderSettings {
    pub reminders: Vec<Reminder>,
    /// The switched-on email templates.
    pub email_templates: Vec<ReminderEmailChoice>,
    /// The two WhatsApp reminder templates: `ready` (both switched on), `waiting` (not approved
    /// yet) or `missing`.
    pub whatsapp: String,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MeetingReminderBody {
    pub reminders: Vec<Reminder>,
}

async fn reminders_of(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
) -> Result<MeetingReminderSettings, sqlx::Error> {
    let mut schedule = db::sales::settings::get::<ScheduleKey>(c, studio).await?;
    let templates: Vec<ReminderEmailChoice> = db::sales::google::templates::list(c, true)
        .await?
        .into_iter()
        .map(|t| ReminderEmailChoice {
            id: t.id,
            name: t.name,
        })
        .collect();
    let usual = templates
        .iter()
        .find(|t| t.name == EMAIL_TEMPLATE_NAME)
        .map(|t| t.id);
    for r in &mut schedule.reminders {
        r.email_template_id = r.email_template_id.or(usual);
    }
    let wa = db::sales::chat::templates::list(c, false).await?;
    let both: Vec<_> = [WA_TEMPLATE, WA_TEMPLATE_NO_LINK]
        .iter()
        .map(|n| wa.iter().find(|t| t.name == *n))
        .collect();
    let whatsapp = if both.iter().any(Option::is_none) {
        "missing"
    } else if both.iter().flatten().all(|t| t.active) {
        "ready"
    } else {
        "waiting"
    };
    Ok(MeetingReminderSettings {
        reminders: schedule.reminders,
        email_templates: templates,
        whatsapp: whatsapp.to_string(),
    })
}

#[utoipa::path(
    get, path = "/api/sales/settings/meeting-reminders", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = MeetingReminderSettings), (status = 404))
)]
async fn get_reminders(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<MeetingReminderSettings>, Fail> {
    user.require(Cap::SalesSettings)?;
    let SalesUser(p) = user;
    let out = with_user_read_only(&state.db, p.user_id, async |c| {
        reminders_of(c, p.studio_id).await
    })
    .await?;
    Ok(Json(out))
}

/// Save the schedule (`sales.settings`). The reminders still to go of meetings already booked
/// follow it at once.
#[utoipa::path(
    put, path = "/api/sales/settings/meeting-reminders", tag = "sales",
    security(("session" = [])),
    request_body = MeetingReminderBody,
    responses(
        (status = 200, body = MeetingReminderSettings),
        (status = 404),
        (status = 422, description = "too_many_reminders, bad_reminder_id, bad_days, bad_time, bad_minutes, no_channel, unknown_template or template_must_be_both (an email template for one market only)")
    )
)]
async fn put_reminders(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<MeetingReminderBody>, JsonRejection>,
) -> Result<Json<MeetingReminderSettings>, Fail> {
    user.require(Cap::SalesSettings)?;
    let SalesUser(p) = user;
    let schedule = Schedule {
        reminders: json_body(body)?.reminders,
    };
    schedule.check().map_err(|e| unprocessable(e.code()))?;
    let now = state.clock.now();
    let out = with_user(&state.db, p.user_id, async |c| {
        // Each reminder's template must exist; one that is on and goes by email must be for both
        // markets (22 Dec 2026), its own or, with none chosen, the usual "Meeting reminder". A
        // template the saved schedule already names for such a reminder is not checked again.
        let saved = db::sales::settings::get::<ScheduleKey>(c, p.studio_id).await?;
        let kept: Vec<Uuid> = saved
            .reminders
            .iter()
            .filter(|r| r.on && r.email)
            .filter_map(|r| r.email_template_id)
            .collect();
        let usual = db::sales::google::templates::list(c, false)
            .await?
            .into_iter()
            .find(|t| t.name == EMAIL_TEMPLATE_NAME);
        for r in &schedule.reminders {
            let t = match r.email_template_id {
                Some(id) => match db::sales::google::templates::get(c, id).await? {
                    Some(t) => Some(t),
                    None => return Err(unprocessable("unknown_template")),
                },
                None => usual.clone(),
            };
            let Some(t) = t else { continue };
            if !(r.on && r.email) || kept.contains(&t.id) {
                continue;
            }
            if TemplateMarket::parse(&t.market).unwrap_or_default() != TemplateMarket::Both {
                return Err(unprocessable("template_must_be_both"));
            }
        }
        db::sales::settings::put::<ScheduleKey>(c, p.studio_id, p.user_id, &schedule).await?;
        db::sales::reminders::sync_all(c, p.studio_id, now).await?;
        Ok::<_, Fail>(reminders_of(c, p.studio_id).await?)
    })
    .await?;
    Ok(Json(out))
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        create_status_route,
        update_status_route,
        remove_status_route,
        get_follow_ups,
        put_follow_ups,
        get_reminders,
        put_reminders
    ),
    components(schemas(
        MeetingReminderSettings,
        MeetingReminderBody,
        ReminderEmailChoice,
        Reminder,
        When,
        FollowUpSettings,
        NewStatusBody,
        StatusMove,
        StatusPatchBody,
        RemoveStatusBody,
        StatusesChanged
    ))
)]
pub struct Doc;
