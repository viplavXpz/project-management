//! The studio's working calendar (`settings.manage`): working weekdays, hours, holidays.
//!
//! - `GET|PUT /api/admin/calendar`. Weekdays are ISO numbers (1 = Monday ... 7 = Sunday), times
//!   are `HH:MM` studio time (IST). A change applies going forward and never moves a date the
//!   client already agreed.
//! - Errors: `422 invalid_weekdays | invalid_hours | invalid_holidays | duplicate_holiday | holiday_in_past`.

use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    routing::get,
};
use chrono::{NaiveDate, NaiveTime, Weekday};
use db::audit::{AuditEntry, record};
use db::calendar::Calendar;
use db::tx::with_user;
use domain::capability::Cap;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{AppState, error::ApiError, extract::Authed, scope::require};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/calendar", get(read).put(replace))
        .route("/api/calendar/days", get(days))
}

/// The studio's working days and holidays, for anyone in the studio (UX 10.10: date pickers mark
/// holidays the way the Schedule does). Clients get the uniform `404`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WorkingDaysView {
    /// ISO weekdays, 1 = Monday ... 7 = Sunday, ascending.
    pub weekdays: Vec<u8>,
    pub holidays: Vec<NaiveDate>,
}

#[utoipa::path(
    get, path = "/api/calendar/days", tag = "settings",
    security(("session" = [])),
    responses((status = 200, body = WorkingDaysView), (status = 404))
)]
async fn days(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<WorkingDaysView>, ApiError> {
    if p.side != domain::principal::Side::Studio {
        return Err(ApiError::NotFound);
    }
    let studio = p.studio_id.as_uuid();
    let (weekdays, holidays) = db::tx::with_user_read_only(&state.db, p.user_id, async |c| {
        db::calendar::working_days(c, studio).await
    })
    .await?;
    Ok(Json(WorkingDaysView {
        weekdays: weekdays
            .iter()
            .map(|d| u8::try_from(d.number_from_monday()).unwrap_or(1))
            .collect(),
        holidays,
    }))
}

const MAX_HOLIDAYS: usize = 400;
const NAME_MAX_CHARS: usize = 80;

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct HolidayView {
    pub date: NaiveDate,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct CalendarView {
    /// ISO weekdays, 1 = Monday ... 7 = Sunday, ascending.
    pub weekdays: Vec<u8>,
    /// `HH:MM`
    pub day_start: String,
    /// `HH:MM`
    pub day_end: String,
    pub holidays: Vec<HolidayView>,
}

fn view(c: Calendar) -> CalendarView {
    CalendarView {
        weekdays: c
            .weekdays
            .iter()
            .map(|d| u8::try_from(d.number_from_monday()).unwrap_or(1))
            .collect(),
        day_start: c.day_start.format("%H:%M").to_string(),
        day_end: c.day_end.format("%H:%M").to_string(),
        holidays: c
            .holidays
            .into_iter()
            .map(|(date, name)| HolidayView { date, name })
            .collect(),
    }
}

fn weekday(n: u8) -> Option<Weekday> {
    match n {
        1 => Some(Weekday::Mon),
        2 => Some(Weekday::Tue),
        3 => Some(Weekday::Wed),
        4 => Some(Weekday::Thu),
        5 => Some(Weekday::Fri),
        6 => Some(Weekday::Sat),
        7 => Some(Weekday::Sun),
        _ => None,
    }
}

fn parse(body: CalendarView) -> Result<Calendar, ApiError> {
    let mut days: Vec<Weekday> = Vec::new();
    for n in &body.weekdays {
        let day = weekday(*n).ok_or(ApiError::Unprocessable("invalid_weekdays"))?;
        if !days.contains(&day) {
            days.push(day);
        }
    }
    if days.is_empty() {
        return Err(ApiError::Unprocessable("invalid_weekdays"));
    }
    days.sort_by_key(|d| d.number_from_monday());
    let start = NaiveTime::parse_from_str(&body.day_start, "%H:%M")
        .map_err(|_| ApiError::Unprocessable("invalid_hours"))?;
    let end = NaiveTime::parse_from_str(&body.day_end, "%H:%M")
        .map_err(|_| ApiError::Unprocessable("invalid_hours"))?;
    if start >= end {
        return Err(ApiError::Unprocessable("invalid_hours"));
    }
    for h in &body.holidays {
        crate::scope::check_date(h.date)?;
    }
    if body.holidays.len() > MAX_HOLIDAYS
        || body.holidays.iter().any(|h| {
            h.name.trim().is_empty()
                || crate::scope::has_control(&h.name)
                || h.name.chars().count() > NAME_MAX_CHARS
        })
    {
        return Err(ApiError::Unprocessable("invalid_holidays"));
    }
    let mut holidays: Vec<(NaiveDate, String)> = body
        .holidays
        .into_iter()
        .map(|h| (h.date, h.name.trim().to_string()))
        .collect();
    holidays.sort();
    // Two entries for one day used to keep the alphabetically first name and drop the other
    // silently (FUZZ-11, STUDIO-12).
    if holidays.windows(2).any(|w| w[0].0 == w[1].0) {
        return Err(ApiError::Unprocessable("duplicate_holiday"));
    }
    Ok(Calendar {
        weekdays: days,
        day_start: start,
        day_end: end,
        holidays,
    })
}

#[utoipa::path(
    get, path = "/api/admin/calendar", tag = "admin",
    security(("session" = [])),
    responses((status = 200, body = CalendarView), (status = 404))
)]
async fn read(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<CalendarView>, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let calendar = with_user(&state.db, p.user_id, db::calendar::get).await?;
    Ok(Json(view(calendar)))
}

#[utoipa::path(
    put, path = "/api/admin/calendar", tag = "admin",
    security(("session" = [])),
    request_body = CalendarView,
    responses((status = 200, body = CalendarView), (status = 404), (status = 422))
)]
async fn replace(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<CalendarView>, JsonRejection>,
) -> Result<Json<CalendarView>, ApiError> {
    require(&p, Cap::SettingsManage)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let wanted = parse(body)?;
    let now = state.clock.now();
    let today = now.with_timezone(&domain::clock::studio_tz()).date_naive();
    let saved = with_user(&state.db, p.user_id, async |c| {
        // A holiday that already passed cannot be added now (one saved earlier stays).
        let stored = db::calendar::get(c).await?;
        if wanted
            .holidays
            .iter()
            .any(|(d, _)| *d < today && !stored.holidays.iter().any(|(s, _)| s == d))
        {
            return Err(ApiError::Unprocessable("holiday_in_past"));
        }
        db::calendar::put(c, &wanted).await?;
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "calendar.updated",
                target_type: "studio",
                target_id: Some(p.studio_id.as_uuid()),
                data: json!({ "weekdays": wanted.weekdays.len(), "holidays": wanted.holidays.len() }),
                at: now,
            },
        )
        .await?;
        db::calendar::get(c).await.map_err(ApiError::from)
    })
    .await?;
    Ok(Json(view(saved)))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(read, replace, days),
    components(schemas(CalendarView, HolidayView, WorkingDaysView))
)]
pub struct Doc;
