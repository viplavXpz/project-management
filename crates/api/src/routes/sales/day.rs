//! The rep's day: Today, parked, reps, cover. Owner: lane B. Path prefixes: `/api/sales/today`,
//! `/api/sales/parked`, `/api/sales/reps`, `/api/sales/cover`, `/api/sales/settings/day`.
//!
//! Every rule of the day lives in `domain::sales::day` and takes "now" from the clock; the
//! handlers here check the caller's capability (anything they may not use answers `404`), read
//! and write in the caller's own context (never the system context), and shape the answers.

use axum::{
    Json, Router,
    extract::{Path, Query, RawQuery, State, rejection::JsonRejection, rejection::QueryRejection},
    routing::{get, post, put},
};
use chrono::{DateTime, Utc};
use db::sales::day::retry as dbretry;
use db::sales::{access, people, settings};
use db::tx::{with_user, with_user_read_only};
use domain::capability::Cap;
use domain::ids::StudioId;
use domain::sales::day::settings::{
    Away, AwayKey, Hours, HoursKey, RetryRule, RetryRuleKey, Takes, TakesKey, check_away,
    check_hours, check_rep_day, check_retry, check_takes,
};
use domain::sales::ids::SalesPersonId;
use domain::sales::market::{Market, MarketEmptyKey, allows_country, none_left_text};
use domain::sales::settings::{RepDay, RepDayKey};
use domain::sales::status::{Lane, SetStatus};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use super::SalesUser;
use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/api/sales/settings/day",
            get(get_day_settings).put(put_day_settings),
        )
        .route("/api/sales/reps", get(list_reps))
        .route("/api/sales/reps/{id}/day", put(put_rep_day))
        .route("/api/sales/parked", get(list_parked))
        .route("/api/sales/parked/bring-back", post(bring_back))
        .route("/api/sales/parked/close", post(close_parked))
        .route("/api/sales/today", get(today))
        .route("/api/sales/today/top-up", post(ask_top_up))
        .route("/api/sales/cover", get(list_covers).post(create_cover))
        .route("/api/sales/cover/{id}", axum::routing::delete(end_cover))
        .route("/api/sales/reps/{id}/hand-over", post(hand_over))
        .route("/api/sales/reps/team", get(team))
        .route(
            "/api/sales/team/{user_id}/takes-leads",
            put(put_takes_leads),
        )
}

fn json_body<T>(body: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    body.map(|Json(b)| b).map_err(ApiError::bad_json)
}

fn rule(r: Result<(), domain::sales::day::settings::SettingError>) -> Result<(), ApiError> {
    r.map_err(|e| ApiError::Unprocessable(e.code()))
}

/// `404` unless `user` is a sales rep of the studio.
async fn require_rep(
    conn: &mut PgConnection,
    studio: StudioId,
    user: Uuid,
) -> Result<access::RepRef, ApiError> {
    access::sales_reps(conn, studio)
        .await?
        .into_iter()
        .find(|r| r.user_id.as_uuid() == user)
        .ok_or(ApiError::NotFound)
}

// ---------------------------------------------------------------------------------------
// Day settings
// ---------------------------------------------------------------------------------------

/// The studio's day settings: the retry rule and working hours (in each person's zone).
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct DaySettingsBody {
    pub retry: RetryRule,
    pub hours: Hours,
}

#[utoipa::path(
    get, path = "/api/sales/settings/day", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = DaySettingsBody), (status = 404, description = "not_found"))
)]
async fn get_day_settings(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<DaySettingsBody>, ApiError> {
    user.require(Cap::SalesSettings)?;
    let p = user.0;
    let (retry, hours) = with_user_read_only(&state.db, p.user_id, async |c| {
        dbretry::rule_and_hours(c, p.studio_id).await
    })
    .await?;
    Ok(Json(DaySettingsBody { retry, hours }))
}

#[utoipa::path(
    put, path = "/api/sales/settings/day", tag = "sales",
    security(("session" = [])),
    request_body = DaySettingsBody,
    responses(
        (status = 200, body = DaySettingsBody),
        (status = 404, description = "not_found"),
        (status = 422, description = "max_tries_out_of_range | gap_out_of_range | hours_invalid")
    )
)]
async fn put_day_settings(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<DaySettingsBody>, JsonRejection>,
) -> Result<Json<DaySettingsBody>, ApiError> {
    user.require(Cap::SalesSettings)?;
    let p = user.0;
    let body = json_body(body)?;
    rule(check_retry(&body.retry))?;
    rule(check_hours(&body.hours))?;
    with_user(&state.db, p.user_id, async |c| {
        settings::put::<RetryRuleKey>(c, p.studio_id, p.user_id, &body.retry).await?;
        settings::put::<HoursKey>(c, p.studio_id, p.user_id, &body.hours).await
    })
    .await?;
    Ok(Json(body))
}

// ---------------------------------------------------------------------------------------
// Reps
// ---------------------------------------------------------------------------------------

/// A rep and their day: target, working days, time zone, what leads they take, away dates.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SalesRepView {
    pub user_id: Uuid,
    pub name: String,
    pub email: Option<String>,
    /// The sales lead (holds `sales.see_all`).
    pub is_lead: bool,
    /// The market they work (22 Dec 2026). None: no hand-out (an SDR's market is required; the
    /// sales manager and Admins have none unless given one with a target).
    pub market: Option<Market>,
    pub day: RepDay,
    pub takes: Takes,
    pub away: Vec<Away>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SalesRepsResponse {
    pub reps: Vec<SalesRepView>,
}

#[utoipa::path(
    get, path = "/api/sales/reps", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = SalesRepsResponse), (status = 404, description = "not_found"))
)]
async fn list_reps(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<SalesRepsResponse>, ApiError> {
    user.require(Cap::SalesSeeAll)?;
    let p = user.0;
    let reps = with_user_read_only(&state.db, p.user_id, async |c| {
        let mut out = Vec::new();
        let markets = db::sales::markets::rep_markets(c, p.studio_id).await?;
        for r in access::sales_reps(c, p.studio_id).await? {
            out.push(SalesRepView {
                market: markets.get(&r.user_id.as_uuid()).copied(),
                user_id: r.user_id.as_uuid(),
                day: settings::rep_get::<RepDayKey>(c, r.user_id).await?,
                takes: settings::rep_get::<TakesKey>(c, r.user_id).await?,
                away: settings::rep_get::<AwayKey>(c, r.user_id).await?,
                name: r.name,
                email: r.email,
                is_lead: r.is_lead,
            });
        }
        Ok::<_, ApiError>(out)
    })
    .await?;
    Ok(Json(SalesRepsResponse { reps }))
}

/// A rep's day settings, written together.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
pub struct RepDayBody {
    pub day: RepDay,
    /// Lead preferences: they only narrow within the rep's market.
    #[serde(default)]
    pub takes: Takes,
    #[serde(default)]
    pub away: Vec<Away>,
    /// The market they work: absent leaves it as it is. Required for an SDR; null takes it off
    /// the sales manager or an Admin (no hand-out).
    #[serde(
        default,
        deserialize_with = "crate::routes::milestones::present",
        skip_serializing_if = "Option::is_none"
    )]
    #[schema(value_type = Option<Market>)]
    pub market: Option<Option<Market>>,
}

/// A rep's day as saved.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct RepDaySaved {
    pub day: RepDay,
    pub takes: Takes,
    pub away: Vec<Away>,
    pub market: Option<Market>,
    /// Fresh leads not yet called that went back to the old market's pool when the market
    /// changed.
    pub returned_to_pool: usize,
    /// Lead preferences taken out because they are outside the new market (a change of market
    /// only; `takes` is what was saved).
    pub preferences_dropped: PreferencesDropped,
}

/// Lead preferences outside the SDR's new market, taken out when the market changed.
#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct PreferencesDropped {
    pub countries: Vec<String>,
    pub list_ids: Vec<Uuid>,
}

#[utoipa::path(
    put, path = "/api/sales/reps/{id}/day", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = RepDayBody,
    responses(
        (status = 200, body = RepDaySaved),
        (status = 404, description = "not_found"),
        (status = 422, description = "target_out_of_range | working_days_invalid | time_zone_invalid | away_dates_invalid | country_invalid | market_required | country_not_in_market | list_not_in_market")
    )
)]
async fn put_rep_day(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<RepDayBody>, JsonRejection>,
) -> Result<Json<RepDaySaved>, ApiError> {
    user.require(Cap::SalesSettings)?;
    let p = user.0;
    let body = json_body(body)?;
    rule(check_rep_day(&body.day))?;
    rule(check_takes(&body.takes))?;
    rule(check_away(&body.away))?;
    let now = state.clock.now();
    let saved = with_user(&state.db, p.user_id, async |c| {
        let r = require_rep(c, p.studio_id, id).await?;
        let rep = r.user_id;
        // Before the market is read: a hand-out running now waits, or is waited for.
        db::sales::markets::lock_rep_hand_out(c, rep).await?;
        let before = db::sales::markets::rep_market(c, rep).await?;
        let market = match body.market {
            None => before,
            Some(m) => m,
        };
        // An SDR must work a market; the sales manager and Admins may have none (no hand-out).
        if market.is_none() && !r.is_lead {
            return Err(ApiError::Unprocessable("market_required"));
        }
        // Lead preferences narrow only within the market (decision 17).
        // - A change of market takes out those of the old one (they would match no lead of the
        //   new market), and says so.
        // - The same market: those saved before markets may lie outside it (kept as they were,
        //   never widened to "any") and stay until the sales manager changes them; only a newly
        //   added one is refused.
        let mut takes = body.takes.clone();
        let mut dropped = PreferencesDropped::default();
        if let Some(m) = market
            && before != Some(m)
        {
            let (keep, out): (Vec<String>, Vec<String>) = takes
                .countries
                .iter()
                .cloned()
                .partition(|ct| allows_country(m, ct));
            takes.countries = keep;
            dropped.countries = out;
            let mut lists = Vec::new();
            for l in &takes.list_ids {
                if db::sales::markets::list_market(c, *l)
                    .await?
                    .is_some_and(|lm| lm != m)
                {
                    dropped.list_ids.push(*l);
                } else {
                    lists.push(*l);
                }
            }
            takes.list_ids = lists;
        } else if let Some(m) = market {
            let saved = settings::rep_get::<TakesKey>(c, rep).await?;
            let had = |ct: &str| {
                saved
                    .countries
                    .iter()
                    .any(|s| s.trim().eq_ignore_ascii_case(ct.trim()))
            };
            if body
                .takes
                .countries
                .iter()
                .any(|ct| !allows_country(m, ct) && !had(ct))
            {
                return Err(ApiError::Unprocessable("country_not_in_market"));
            }
            for l in body
                .takes
                .list_ids
                .iter()
                .filter(|l| !saved.list_ids.contains(l))
            {
                if db::sales::markets::list_market(c, *l)
                    .await?
                    .is_some_and(|lm| lm != m)
                {
                    return Err(ApiError::Unprocessable("list_not_in_market"));
                }
            }
        }
        settings::rep_put::<RepDayKey>(c, p.studio_id, rep, &body.day).await?;
        settings::rep_put::<TakesKey>(c, p.studio_id, rep, &takes).await?;
        settings::rep_put::<AwayKey>(c, p.studio_id, rep, &body.away).await?;
        let mut returned = 0;
        match market {
            Some(m) => {
                returned =
                    db::sales::markets::set_rep_market(c, p.studio_id, p.user_id, rep, m, now)
                        .await?
                        .returned;
                // A new market mid-day: their day is topped up from it now, not tomorrow.
                if before.is_some_and(|b| b != m) {
                    let key = format!(
                        "{}:{}:{}",
                        crate::sales_jobs::day::TOP_UP,
                        rep,
                        now.timestamp_micros()
                    );
                    db::sales::jobs::enqueue(
                        c,
                        p.studio_id,
                        crate::sales_jobs::day::TOP_UP,
                        &serde_json::json!({ "rep_id": rep }),
                        &key,
                        now,
                    )
                    .await?;
                }
            }
            None if before.is_some() => {
                sqlx::query("delete from app.sales_rep_markets where user_id = $1")
                    .bind(rep.as_uuid())
                    .execute(&mut *c)
                    .await?;
            }
            None => {}
        }
        Ok::<_, ApiError>(RepDaySaved {
            day: body.day.clone(),
            takes,
            away: body.away.clone(),
            market,
            returned_to_pool: returned,
            preferences_dropped: dropped,
        })
    })
    .await?;
    Ok(Json(saved))
}

// ---------------------------------------------------------------------------------------
// Parked
// ---------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ParkedQuery {
    /// From `next_cursor` of the page before.
    pub cursor: Option<String>,
    /// 1–200, default 50.
    pub limit: Option<i64>,
}

/// A lead whose tries ran out, waiting for the sales lead.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ParkedItem {
    pub person_id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    /// The status's key.
    pub status: String,
    /// The status's shown code.
    pub status_code: String,
    /// The status's name.
    pub status_label: String,
    pub owner_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub tries: i32,
    pub parked_at: DateTime<Utc>,
    pub last_try_at: Option<DateTime<Utc>>,
    /// The first line of the newest note or wrap-up remark; null when none.
    pub last_note: Option<String>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ParkedPage {
    pub items: Vec<ParkedItem>,
    pub next_cursor: Option<String>,
}

fn cursor_of(at: DateTime<Utc>, id: Uuid) -> String {
    format!("{}_{id}", at.timestamp_micros())
}

fn parse_cursor(raw: &str) -> Option<(DateTime<Utc>, Uuid)> {
    let (micros, id) = raw.split_once('_')?;
    let at = DateTime::<Utc>::from_timestamp_micros(micros.parse().ok()?)?;
    Some((at, id.parse().ok()?))
}

#[utoipa::path(
    get, path = "/api/sales/parked", tag = "sales",
    security(("session" = [])),
    params(ParkedQuery),
    responses((status = 200, body = ParkedPage), (status = 400), (status = 404, description = "not_found"))
)]
async fn list_parked(
    State(state): State<AppState>,
    user: SalesUser,
    query: Result<Query<ParkedQuery>, QueryRejection>,
) -> Result<Json<ParkedPage>, ApiError> {
    user.require(Cap::SalesAssign)?;
    let p = user.0;
    let Ok(Query(q)) = query else {
        return Err(ApiError::InvalidRequest);
    };
    let limit = q.limit.unwrap_or(50);
    if !(1..=200).contains(&limit) {
        return Err(ApiError::OutOfRange(Some("limit".into())));
    }
    let after = match q.cursor.as_deref() {
        None | Some("") => None,
        Some(raw) => Some(parse_cursor(raw).ok_or(ApiError::InvalidRequest)?),
    };
    let (mut rows, names, notes) = with_user_read_only(&state.db, p.user_id, async |c| {
        let rows = dbretry::parked(c, after, limit + 1).await?;
        let ids: Vec<Uuid> = rows.iter().map(|r| r.person_id).collect();
        let notes = db::sales::crm::list::last_notes(c, &ids).await?;
        Ok::<_, sqlx::Error>((rows, people::status_names(c).await?, notes))
    })
    .await?;
    let keep = usize::try_from(limit).unwrap_or(0);
    let more = rows.len() > keep;
    rows.truncate(keep);
    let next_cursor = if more {
        rows.last().map(|r| cursor_of(r.parked_at, r.person_id))
    } else {
        None
    };
    Ok(Json(ParkedPage {
        items: rows
            .into_iter()
            .map(|r| ParkedItem {
                person_id: r.person_id,
                name: r.name,
                company_name: r.company_name,
                status_code: names.code(&r.status),
                status_label: names.label(&r.status),
                status: r.status,
                owner_id: r.owner_id,
                owner_name: r.owner_name,
                tries: r.tries,
                parked_at: r.parked_at,
                last_try_at: r.last_try_at,
                last_note: notes
                    .get(&r.person_id)
                    .map(|n| one_line(&n.text))
                    .filter(|t| !t.is_empty()),
            })
            .collect(),
        next_cursor,
    }))
}

/// Parked leads to bring back, to their owner or to another rep.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct ParkedBringBackBody {
    pub person_ids: Vec<Uuid>,
    /// Another rep to give them to (with their whole company).
    #[serde(default)]
    pub to: Option<Uuid>,
    /// Giving them to an SDR of the other market (or one with no market yet) needs this (the
    /// confirm "This lead is International. Give it to Simran (India)?"); without it the answer
    /// is `409 other_market`.
    #[serde(default)]
    pub other_market_ok: bool,
}

/// Parked leads to close with a closed-lane status.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct ParkedCloseBody {
    pub person_ids: Vec<Uuid>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct ParkedCount {
    pub count: usize,
}

const MAX_BULK: usize = 500;

#[utoipa::path(
    post, path = "/api/sales/parked/bring-back", tag = "sales",
    security(("session" = [])),
    request_body = ParkedBringBackBody,
    responses(
        (status = 200, body = ParkedCount),
        (status = 404, description = "not_found"),
        (status = 409, description = "other_market: some leads are of the other market than the SDR (`count`, `lead_market`, `rep_market`, `message`); send again with `other_market_ok`"),
        (status = 422, description = "too_many")
    )
)]
async fn bring_back(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<ParkedBringBackBody>, JsonRejection>,
) -> Result<Json<ParkedCount>, super::people::Fail> {
    user.require(Cap::SalesAssign)?;
    let p = user.0;
    let body = json_body(body)?;
    if body.person_ids.len() > MAX_BULK {
        return Err(ApiError::Unprocessable("too_many").into());
    }
    let now = state.clock.now();
    let count = with_user(&state.db, p.user_id, async |c| {
        let to = match body.to {
            Some(to) => Some(require_rep(c, p.studio_id, to).await?.user_id),
            None => None,
        };
        // A lead stays in its market unless the manager confirms (22 Dec 2026).
        if let Some(to) = to
            && !body.other_market_ok
        {
            let ids = dbretry::parked_ids(c, &body.person_ids).await?;
            if let Some(o) =
                super::markets::other_market(c, p.studio_id, to.as_uuid(), &ids).await?
            {
                return Err(o.fail(ids.len()));
            }
        }
        let back =
            dbretry::bring_back(c, p.studio_id, p.user_id, &body.person_ids, to, now).await?;
        Ok::<_, super::people::Fail>(back.len())
    })
    .await?;
    Ok(Json(ParkedCount { count }))
}

#[utoipa::path(
    post, path = "/api/sales/parked/close", tag = "sales",
    security(("session" = [])),
    request_body = ParkedCloseBody,
    responses(
        (status = 200, body = ParkedCount),
        (status = 404, description = "not_found"),
        (status = 422, description = "status_gone (with `message`: the status was removed) | not_a_closed_status | onboard_instead | too_many")
    )
)]
async fn close_parked(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<ParkedCloseBody>, JsonRejection>,
) -> Result<Json<ParkedCount>, super::people::Fail> {
    user.require(Cap::SalesAssign)?;
    let p = user.0;
    let body = json_body(body)?;
    if body.person_ids.len() > MAX_BULK {
        return Err(ApiError::Unprocessable("too_many").into());
    }
    let now = state.clock.now();
    let count = with_user(&state.db, p.user_id, async |c| {
        let Some(def) = people::status_def(c, &body.status).await? else {
            return Err(super::people::status_gone());
        };
        if def.lane != Lane::Closed {
            return Err(ApiError::Unprocessable("not_a_closed_status").into());
        }
        let ids = dbretry::parked_ids(c, &body.person_ids).await?;
        let req = SetStatus {
            code: body.status.clone(),
            ..SetStatus::default()
        };
        for id in &ids {
            // Company onboarded only by onboarding: the whole close is refused, nothing saved.
            let from = db::sales::crm::status::current_status(c, SalesPersonId(*id))
                .await?
                .ok_or(ApiError::NotFound)?;
            domain::sales::status::plain_change(&from, &body.status)
                .map_err(|e| ApiError::Unprocessable(e.code()))?;
            let change = people::set_status(c, p.user_id, SalesPersonId(*id), &req, now)
                .await
                .map_err(|e| match e {
                    people::SetStatusError::NotFound => ApiError::NotFound.into(),
                    people::SetStatusError::Status(
                        domain::sales::status::StatusError::UnknownStatus,
                    ) => super::people::status_gone(),
                    people::SetStatusError::Status(_) => {
                        ApiError::Unprocessable("not_a_closed_status").into()
                    }
                    people::SetStatusError::Db(e) => ApiError::from(e).into(),
                })?;
            // Closing parked leads is no call with them (My numbers).
            people::mark_no_call(c, change.timeline_id).await?;
        }
        Ok::<_, super::people::Fail>(ids.len())
    })
    .await?;
    Ok(Json(ParkedCount { count }))
}

// ---------------------------------------------------------------------------------------
// Today
// ---------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[allow(dead_code)]
pub struct TodayQuery {
    /// Another rep's day (needs `sales.see_all`); the caller's own by default.
    pub rep_id: Option<Uuid>,
    /// Table filters, `<column>:<condition>[:<values>]`, repeated; applied inside each section
    /// and to `done_today`, which keep their order. Today takes no `sort`.
    #[param(style = Form, explode = true)]
    pub f: Option<Vec<String>>,
}

/// What the table's columns add to a person on Today (all optional).
#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
pub struct TodayMore {
    pub company_id: Option<Uuid>,
    /// `working`, `meeting` or `closed`.
    pub lane: Option<String>,
    pub last_note_at: Option<DateTime<Utc>>,
    pub tries: Option<i32>,
    pub last_activity_at: Option<DateTime<Utc>>,
    pub last_call_at: Option<DateTime<Utc>>,
    /// Only for callers who hold `sales.see_all`.
    pub owner_id: Option<Uuid>,
    pub owner_name: Option<String>,
    pub sdr_id: Option<Uuid>,
    pub sdr_name: Option<String>,
    pub country: Option<String>,
    pub time_zone: Option<String>,
    pub email: Option<String>,
    pub linkedin_url: Option<String>,
    pub location: Option<String>,
    pub list_id: Option<Uuid>,
    pub list_name: Option<String>,
    pub data_source: Option<String>,
    pub added_at: Option<DateTime<Utc>>,
    pub parked: Option<bool>,
    pub parked_at: Option<DateTime<Utc>>,
    pub do_not_contact: Option<bool>,
    pub whatsapp_opt_out: Option<bool>,
    pub email_opt_out: Option<bool>,
    /// India or International (22 Dec 2026).
    pub market: Option<Market>,
    /// Send back with a save of the person.
    pub updated_at: Option<DateTime<Utc>>,
}

/// One person on Today.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TodayItem {
    pub person_id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    /// The person's job title.
    pub job_title: Option<String>,
    /// The status's key.
    pub status: String,
    /// The status's shown code.
    pub status_code: String,
    /// The status's name.
    pub status_label: String,
    /// The first line of the newest note or wrap-up remark.
    pub last_note: Option<String>,
    /// "2 days late", "today", "3:30 pm", "attempt 3 of 4", "new"; " · covering for <name>"
    /// when the person belongs to a colleague the rep covers for.
    pub reason: String,
    /// The person's own clock now, "11:20" (24-hour).
    pub local_time: String,
    /// Inside working hours in the person's zone.
    pub inside_hours: bool,
    pub main_phone: Option<String>,
    /// A timed call-back's moment (its time on the rep's clock), for the 5-minute reminder.
    pub due_at: Option<DateTime<Utc>>,
    pub follow_up_on: Option<chrono::NaiveDate>,
    pub follow_up_time: Option<chrono::NaiveTime>,
    /// The next action (`call`, `email`, `whatsapp`; none is a call) and what we are waiting for
    /// (CRM feedback, 14 Dec): the row's main button follows it.
    pub follow_up_action: Option<String>,
    pub waiting_for: Option<String>,
    /// A row of `replied` (D1): `whatsapp` or `email`, the channel of the newest reply.
    pub replied_on: Option<String>,
    /// Outside calling hours (9:00 to 19:00 in the lead's time, 22 Dec 2026): when the lead can
    /// next be called. The row is held back (listed last, skipped by Start calling); the Call
    /// button still works, with a warning. Null inside calling hours.
    pub calls_from: Option<DateTime<Utc>>,
    /// When the lead came into this section: a timed call-back at its time, a reply when it came,
    /// else the start of the rep's day (audit 23 Dec).
    pub listed_since: DateTime<Utc>,
    /// Worked for now: the rep called (or tried) the lead after `listed_since`. The calling queue
    /// ticks it and Save and next passes it by; a call-back promised this morning for later today
    /// is not worked by the morning's call.
    pub worked: bool,
    #[serde(flatten)]
    pub more: TodayMore,
}

/// One section of Today: `replied`, `due`, `timed`, `retry` or `fresh`, at most 100 items and
/// the true total.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TodaySection {
    pub key: String,
    pub label: String,
    pub total: i64,
    pub items: Vec<TodayItem>,
    /// People in the section before the filters (only with `f`).
    pub all: Option<i64>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TodayResponse {
    pub rep_id: Uuid,
    pub rep_name: String,
    /// Different people the rep had a call with today (the rep's day; outgoing or incoming,
    /// the same calls `done_today` lists): words only, beside the meter.
    pub called_today: i64,
    /// Calls counted today (outgoing; a miss logged by hand again in the same half-day is not,
    /// D11): the header's "Goal: 50 calls · 18 called" and its meter, the same number as the team
    /// board's `dials_today` and My numbers' `today_calls` (round 6, 2.2).
    pub dials_today: i64,
    pub target: u32,
    /// The rep's own day zone (IANA; their `day.rep` setting, the studio's by default): the
    /// zone their day, follow-up dates and call-back times are read in.
    pub time_zone: String,
    pub sections: Vec<TodaySection>,
    /// Of Priority's total, the leads with no next step (listed last, "No next step", so they
    /// are never lost; audit 23 Dec). They are not the day's work: whether the rep is short of
    /// their target leaves them out.
    pub no_next_step: i64,
    /// The people the rep had a call with today in the rep's day (outgoing or incoming, wrapped
    /// up or not: the calls `called_today` counts), newest first, at most 100, as they are now.
    /// People moved to another rep since are left out, so the list can be shorter than the count.
    pub done_today: Vec<DoneTodayItem>,
    /// True when any `f` was sent.
    pub filtered: Option<bool>,
    /// The studio's try limit, for "2 of 5".
    pub tries_max: Option<u8>,
    /// The rep's market (22 Dec 2026); Today holds only its leads.
    pub market: Option<Market>,
    /// "No fresh International leads left": the hand-out found the rep's market empty (the
    /// sales manager has been told). Null while there are fresh leads.
    pub none_left: Option<String>,
}

/// A person the rep called today, to go back to.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct DoneTodayItem {
    pub person_id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    /// The status's key.
    pub status: String,
    /// The status's shown code.
    pub status_code: String,
    /// The status's name.
    pub status_label: String,
    pub follow_up_on: Option<chrono::NaiveDate>,
    pub follow_up_time: Option<chrono::NaiveTime>,
    /// The next action and what we are waiting for (CRM feedback, 14 Dec).
    pub follow_up_action: Option<String>,
    pub waiting_for: Option<String>,
    /// The last call (or its wrap-up).
    pub at: DateTime<Utc>,
    pub job_title: Option<String>,
    pub last_note: Option<String>,
    pub local_time: Option<String>,
    pub inside_hours: Option<bool>,
    pub main_phone: Option<String>,
    /// "Called 2:10 pm".
    pub reason: Option<String>,
    #[serde(flatten)]
    pub more: TodayMore,
}

/// The first line of a note, for a one-line row.
fn one_line(text: &str) -> String {
    super::tables::one_line(text)
}

/// What the rows of Today show beside the day itself.
struct TodayExtras {
    names: domain::sales::status::StatusNames,
    notes: std::collections::HashMap<Uuid, db::sales::crm::list::LastNote>,
    done: Vec<db::sales::day::today::DoneRow>,
    /// The table's own fields of each listed person.
    full: std::collections::HashMap<Uuid, db::sales::table::query::TablePerson>,
    owners: std::collections::HashMap<Uuid, String>,
    sdrs: std::collections::HashMap<Uuid, String>,
    see_all: bool,
    filtered: bool,
    market: Option<Market>,
    none_left: Option<String>,
}

fn more_of(id: Uuid, x: &TodayExtras) -> TodayMore {
    let Some(r) = x.full.get(&id) else {
        return TodayMore::default();
    };
    TodayMore {
        company_id: r.company_id,
        lane: Some(r.lane.clone()),
        last_note_at: x.notes.get(&id).map(|n| n.at),
        tries: Some(r.tries),
        last_activity_at: r.last_activity_at,
        last_call_at: r.last_call_at,
        owner_id: x.see_all.then_some(r.owner_id).flatten(),
        owner_name: x
            .see_all
            .then(|| r.owner_id.and_then(|o| x.owners.get(&o).cloned()))
            .flatten(),
        sdr_id: x.see_all.then_some(r.sdr_id).flatten(),
        sdr_name: x
            .see_all
            .then(|| r.sdr_id.and_then(|o| x.sdrs.get(&o).cloned()))
            .flatten(),
        country: r.country.clone(),
        time_zone: r.time_zone.clone(),
        email: r.email.clone(),
        linkedin_url: r.linkedin_url.clone(),
        location: r.location.clone(),
        list_id: r.list_id,
        list_name: r.list_name.clone(),
        data_source: r.data_source.clone(),
        added_at: Some(r.added_at),
        parked: Some(r.parked),
        parked_at: r.parked_at,
        do_not_contact: Some(r.do_not_contact),
        whatsapp_opt_out: Some(r.whatsapp_opt_out),
        email_opt_out: Some(r.email_opt_out),
        market: Market::parse(&r.market),
        updated_at: Some(r.updated_at),
    }
}

fn shape_today(
    data: &db::sales::day::today::TodayData,
    extras: &TodayExtras,
    rep_name: String,
    now: DateTime<Utc>,
) -> TodayResponse {
    use domain::sales::day::today::{SectionKey, reason_for, replied_text, time_text};
    let rep_zone = domain::sales::day::zone_or_default(Some(&data.rep_day.time_zone), None);
    let sections = data
        .ordered(now)
        .into_iter()
        .map(|(key, total, rows)| TodaySection {
            key: key.as_str().into(),
            label: key.label().into(),
            total,
            all: data
                .all_totals
                .as_ref()
                .map(|m| m.get(key.as_str()).copied().unwrap_or(0)),
            items: rows
                .into_iter()
                .map(|r| {
                    let replied = match (key, r.replied_at) {
                        (SectionKey::Replied, Some(at)) => {
                            Some((r.replied_whatsapp.unwrap_or(true), at))
                        }
                        _ => None,
                    };
                    let mut reason = match replied {
                        Some((wa, at)) => replied_text(wa, at, now),
                        None => reason_for(
                            key,
                            r.follow_up_on,
                            r.follow_up_time,
                            r.tries,
                            data.rule.max_tries,
                            data.today,
                        )
                        .text(),
                    };
                    if r.covered {
                        let who = r.owner_name.as_deref().unwrap_or("a colleague");
                        reason.push_str(&format!(" · covering for {who}"));
                    }
                    let lead_zone = db::sales::day::today::row_zone(r);
                    let calls_from = data.calls_from(key, r, now);
                    if let Some(at) = calls_from {
                        reason.push_str(&format!(
                            " · {}",
                            domain::sales::day::today::calls_from_text(at, now, rep_zone)
                        ));
                    }
                    TodayItem {
                        person_id: r.person_id,
                        name: r.name.clone(),
                        company_name: r.company_name.clone(),
                        job_title: r.job_title.clone(),
                        status: r.status.clone(),
                        status_code: extras.names.code(&r.status),
                        status_label: extras.names.label(&r.status),
                        // A reply's own words are its last note (D1).
                        last_note: r
                            .reply_preview
                            .as_deref()
                            .filter(|_| replied.is_some())
                            .map(one_line)
                            .filter(|t| !t.is_empty())
                            .or_else(|| {
                                extras
                                    .notes
                                    .get(&r.person_id)
                                    .map(|n| one_line(&n.text))
                                    .filter(|t| !t.is_empty())
                            }),
                        reason,
                        local_time: time_text(now.with_timezone(&lead_zone).time()),
                        inside_hours: db::sales::day::today::row_inside_hours(r, now, &data.hours),
                        main_phone: r.main_phone.clone(),
                        due_at: data.due_at(key, r),
                        follow_up_on: r.follow_up_on,
                        follow_up_time: r.follow_up_time,
                        follow_up_action: r.follow_up_action.clone(),
                        waiting_for: r.waiting_for.clone(),
                        replied_on: replied
                            .map(|(wa, _)| if wa { "whatsapp" } else { "email" }.to_string()),
                        calls_from,
                        listed_since: data.listed_since(key, r),
                        worked: data.worked(key, r),
                        more: more_of(r.person_id, extras),
                    }
                })
                .collect(),
        })
        .collect();
    TodayResponse {
        rep_id: data.rep.as_uuid(),
        rep_name,
        called_today: data.called_today,
        dials_today: data.dials_today,
        target: data.rep_day.target,
        time_zone: rep_zone.name().to_string(),
        sections,
        no_next_step: data.no_step(),
        done_today: extras
            .done
            .iter()
            .map(|d| DoneTodayItem {
                person_id: d.person_id,
                name: d.name.clone(),
                company_name: d.company_name.clone(),
                status: d.status.clone(),
                status_code: extras.names.code(&d.status),
                status_label: extras.names.label(&d.status),
                follow_up_on: d.follow_up_on,
                follow_up_time: d.follow_up_time,
                follow_up_action: extras
                    .full
                    .get(&d.person_id)
                    .and_then(|f| f.follow_up_action.clone()),
                waiting_for: extras
                    .full
                    .get(&d.person_id)
                    .and_then(|f| f.waiting_for.clone()),
                at: d.at,
                job_title: extras
                    .full
                    .get(&d.person_id)
                    .and_then(|f| f.job_title.clone()),
                last_note: extras
                    .notes
                    .get(&d.person_id)
                    .map(|n| one_line(&n.text))
                    .filter(|t| !t.is_empty()),
                local_time: extras.full.get(&d.person_id).map(|f| {
                    let zone = domain::sales::day::lead_zone(
                        f.time_zone.as_deref(),
                        f.country.as_deref(),
                        f.main_phone.as_deref(),
                    );
                    time_text(now.with_timezone(&zone).time())
                }),
                inside_hours: extras.full.get(&d.person_id).map(|f| {
                    let zone = domain::sales::day::lead_zone(
                        f.time_zone.as_deref(),
                        f.country.as_deref(),
                        f.main_phone.as_deref(),
                    );
                    domain::sales::day::today::inside_hours(now, zone, &data.hours)
                }),
                main_phone: extras
                    .full
                    .get(&d.person_id)
                    .and_then(|f| f.main_phone.clone()),
                reason: Some(format!(
                    "Called {}",
                    time_text(d.at.with_timezone(&rep_zone).time())
                )),
                more: more_of(d.person_id, extras),
            })
            .collect(),
        filtered: Some(extras.filtered),
        tries_max: Some(data.rule.max_tries),
        market: extras.market,
        none_left: extras.none_left.clone(),
    }
}

#[utoipa::path(
    get, path = "/api/sales/today", tag = "sales",
    security(("session" = [])),
    params(TodayQuery),
    responses((status = 200, body = TodayResponse), (status = 400), (status = 404, description = "not_found"))
)]
async fn today(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    RawQuery(raw): RawQuery,
) -> Result<Json<TodayResponse>, super::people::Fail> {
    // The raw query string: `f` repeats, which `Query<T>` cannot read. A malformed `rep_id` is
    // still `400 invalid_request`.
    let params = super::tables::params(raw)?;
    let q = TodayQuery {
        rep_id: params.rep_id,
        f: None,
    };
    // The table's filters and the refusal of a sort: Today keeps its own order.
    let see_all = domain::can::can(&p, Cap::SalesSeeAll, None);
    if params.sort.as_deref().is_some_and(|s| !s.is_empty()) {
        domain::sales::table::parse_sort(domain::sales::table::Table::Today, see_all, "name:asc")
            .map_err(super::tables::sort_fail)?;
    }
    let filters =
        domain::sales::table::parse_filters(domain::sales::table::Table::Today, see_all, &params.f)
            .map_err(super::tables::filter_fail)?;
    let other = q.rep_id.filter(|r| *r != p.user_id.as_uuid());
    if other.is_some() && !domain::can::can(&p, Cap::SalesSeeAll, None) {
        return Err(ApiError::NotFound.into());
    }
    let now = state.clock.now();
    let body = with_user_read_only(&state.db, p.user_id, async |c| {
        let (rep, name) = match other {
            Some(id) => {
                let r = require_rep(c, p.studio_id, id).await?;
                (r.user_id, r.name)
            }
            None => {
                let name: Option<String> =
                    sqlx::query_scalar("select display_name from app.users where id = $1")
                        .bind(p.user_id.as_uuid())
                        .fetch_optional(&mut *c)
                        .await?;
                (p.user_id, name.unwrap_or_default())
            }
        };
        let data = db::sales::day::today::build_with(
            c,
            p.studio_id,
            rep,
            now,
            db::sales::day::today::SECTION_CAP,
            &filters,
        )
        .await?;
        let zone = domain::sales::day::zone_or_default(Some(&data.rep_day.time_zone), None);
        let (_, day_end) = domain::sales::day::day_bounds(data.today, zone);
        let names = people::status_names(c).await?;
        let ctx = db::sales::table::Ctx {
            today: data.today,
            zone: zone.name(),
            statuses: &names,
        };
        let done = db::sales::day::today::done_today_filtered(
            c,
            p.studio_id,
            rep,
            data.day_start,
            day_end,
            db::sales::day::today::DONE_CAP,
            &filters,
            &ctx,
        )
        .await?;
        let mut listed: Vec<Uuid> = data
            .sections
            .iter()
            .flat_map(|s| s.rows.iter().map(|r| r.person_id))
            .collect();
        listed.extend(done.iter().map(|d| d.person_id));
        let full: std::collections::HashMap<Uuid, _> =
            db::sales::table::query::people_by_ids(c, &listed)
                .await?
                .into_iter()
                .map(|r| (r.id, r))
                .collect();
        let sdr_ids: Vec<Uuid> = if see_all {
            full.values().filter_map(|r| r.sdr_id).collect()
        } else {
            Vec::new()
        };
        // "No fresh International leads left" while the hand-out finds the market empty and the
        // rep is still short of their target.
        let market = db::sales::markets::rep_market(c, rep).await?;
        let listed_now: i64 = data.sections.iter().map(|s| s.total).sum::<i64>() - data.no_step();
        let short = short_of_target(listed_now, data.dials_today, data.rep_day.target);
        let none_left = match market {
            Some(m) if short => settings::get::<MarketEmptyKey>(c, p.studio_id)
                .await?
                .get(m)
                .map(|_| none_left_text(m)),
            _ => None,
        };
        let extras = TodayExtras {
            market,
            none_left,
            notes: db::sales::crm::list::last_notes(c, &listed).await?,
            names,
            done,
            full,
            owners: super::people::owner_names(c, &p).await?,
            sdrs: super::people::actor_names(c, &sdr_ids).await?,
            see_all,
            filtered: !filters.is_empty(),
        };
        Ok::<_, super::people::Fail>(shape_today(&data, &extras, name, now))
    })
    .await?;
    Ok(Json(body))
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct TopUpQueued {
    /// True: the top-up is on its way (202); Today refreshes when it lands. False: asked less than
    /// ten minutes ago, not now (200).
    pub queued: bool,
}

#[utoipa::path(
    post, path = "/api/sales/today/top-up", tag = "sales",
    security(("session" = [])),
    responses(
        (status = 202, body = TopUpQueued),
        (status = 200, body = TopUpQueued, description = "Not now: asked less than ten minutes ago (`queued: false`). A plain success, so the browser logs no error on every visit (review 13.4)."),
        (status = 404, description = "not_found")
    )
)]
async fn ask_top_up(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
) -> Result<(axum::http::StatusCode, Json<TopUpQueued>), ApiError> {
    let now = state.clock.now();
    let queued = with_user(&state.db, p.user_id, async |c| {
        let rep = require_rep(c, p.studio_id, p.user_id.as_uuid()).await?;
        // Fresh leads are for SDRs with a market; the sales manager assigns herself by hand
        // unless she has been given a market and a target (22 Dec 2026).
        let market = db::sales::markets::rep_market(c, rep.user_id).await?;
        if market.is_none() {
            if rep.is_lead {
                return Err(ApiError::NotFound);
            }
            return Ok::<_, ApiError>(false);
        }
        let zone = domain::sales::day::zone_or_default(Some(&rep.time_zone), None);
        let day = domain::sales::day::local_day(now, zone);
        let asked: bool = sqlx::query_scalar("select app.sales_day_ask_top_up($1, $2)")
            .bind(day)
            .bind(now)
            .fetch_one(&mut *c)
            .await?;
        // Asked less than ten minutes ago: "not now", as a plain answer (review 13.4).
        if !asked {
            return Ok::<_, ApiError>(false);
        }
        let key = format!(
            "{}:{}:{}",
            crate::sales_jobs::day::TOP_UP,
            p.user_id,
            now.timestamp_micros()
        );
        db::sales::jobs::enqueue(
            c,
            p.studio_id,
            crate::sales_jobs::day::TOP_UP,
            &serde_json::json!({ "rep_id": p.user_id }),
            &key,
            now,
        )
        .await?;
        Ok::<_, ApiError>(true)
    })
    .await?;
    let status = if queued {
        axum::http::StatusCode::ACCEPTED
    } else {
        axum::http::StatusCode::OK
    };
    Ok((status, Json(TopUpQueued { queued })))
}

// ---------------------------------------------------------------------------------------
// Cover and hand-over
// ---------------------------------------------------------------------------------------

/// A rep covering an away colleague's due people for some dates.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SalesCoverView {
    pub id: Uuid,
    pub covered_rep: Uuid,
    pub covered_name: String,
    pub covering_rep: Uuid,
    pub covering_name: String,
    pub from_on: chrono::NaiveDate,
    pub to_on: chrono::NaiveDate,
    /// The cover runs today.
    pub active: bool,
}

impl From<db::sales::day::cover::CoverRow> for SalesCoverView {
    fn from(r: db::sales::day::cover::CoverRow) -> Self {
        SalesCoverView {
            id: r.id,
            covered_rep: r.covered_rep,
            covered_name: r.covered_name,
            covering_rep: r.covering_rep,
            covering_name: r.covering_name,
            from_on: r.from_on,
            to_on: r.to_on,
            active: r.active,
        }
    }
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SalesCoversResponse {
    pub covers: Vec<SalesCoverView>,
}

#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct NewSalesCoverBody {
    pub covered_rep: Uuid,
    pub covering_rep: Uuid,
    pub from_on: chrono::NaiveDate,
    pub to_on: chrono::NaiveDate,
}

#[utoipa::path(
    get, path = "/api/sales/cover", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = SalesCoversResponse), (status = 404, description = "not_found"))
)]
async fn list_covers(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<SalesCoversResponse>, ApiError> {
    user.require(Cap::SalesAssign)?;
    let p = user.0;
    let since = domain::sales::day::local_day(state.clock.now(), domain::clock::studio_tz())
        - chrono::Duration::days(1);
    let covers = with_user_read_only(&state.db, p.user_id, async |c| {
        db::sales::day::cover::list(c, since).await
    })
    .await?;
    Ok(Json(SalesCoversResponse {
        covers: covers.into_iter().map(SalesCoverView::from).collect(),
    }))
}

#[utoipa::path(
    post, path = "/api/sales/cover", tag = "sales",
    security(("session" = [])),
    request_body = NewSalesCoverBody,
    responses(
        (status = 201, body = SalesCoverView),
        (status = 404, description = "not_found"),
        (status = 422, description = "same_rep | dates_invalid | other_market")
    )
)]
async fn create_cover(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<NewSalesCoverBody>, JsonRejection>,
) -> Result<(axum::http::StatusCode, Json<SalesCoverView>), ApiError> {
    user.require(Cap::SalesAssign)?;
    let p = user.0;
    let body = json_body(body)?;
    if body.covered_rep == body.covering_rep {
        return Err(ApiError::Unprocessable("same_rep"));
    }
    if body.from_on > body.to_on || (body.to_on - body.from_on).num_days() > 366 {
        return Err(ApiError::Unprocessable("dates_invalid"));
    }
    let now = state.clock.now();
    let view = with_user(&state.db, p.user_id, async |c| {
        let covered = require_rep(c, p.studio_id, body.covered_rep).await?.user_id;
        let covering = require_rep(c, p.studio_id, body.covering_rep).await?;
        // Cover for leave stays in the market (22 Dec 2026): an SDR of the other market may not
        // cover. The sales manager or an Admin with no market may cover anyone.
        // An SDR with no market yet covers nobody.
        let covered_market = db::sales::markets::rep_market(c, covered).await?;
        let covers = db::sales::markets::takes_of(c, &covering).await?;
        let fits = match (covers, covered_market) {
            (db::sales::markets::Taker::Any, _) => true,
            (db::sales::markets::Taker::Nothing, _) => false,
            (db::sales::markets::Taker::Only(m), Some(cm)) => m == cm,
            (db::sales::markets::Taker::Only(_), None) => true,
        };
        if !fits {
            return Err(ApiError::Unprocessable("other_market"));
        }
        let covering = covering.user_id;
        let id = db::sales::day::cover::create(
            c,
            p.studio_id,
            p.user_id,
            db::sales::day::cover::NewCover {
                covered,
                covering,
                from: body.from_on,
                to: body.to_on,
            },
            now,
        )
        .await?;
        let row = db::sales::day::cover::get(c, id)
            .await?
            .ok_or(ApiError::NotFound)?;
        Ok::<_, ApiError>(SalesCoverView::from(row))
    })
    .await?;
    Ok((axum::http::StatusCode::CREATED, Json(view)))
}

#[utoipa::path(
    delete, path = "/api/sales/cover/{id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, description = "not_found"))
)]
async fn end_cover(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<Uuid>,
) -> Result<axum::http::StatusCode, ApiError> {
    user.require(Cap::SalesAssign)?;
    let p = user.0;
    let now = state.clock.now();
    let ended = with_user(&state.db, p.user_id, async |c| {
        db::sales::day::cover::end(c, p.studio_id, p.user_id, id, now).await
    })
    .await?;
    if ended {
        Ok(axum::http::StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::NotFound)
    }
}

/// Who takes a leaver's book (22 Dec 2026). Each lead goes only to a taker of its market.
///
/// - `by_market`: the takers chosen for each market; that market's leads are shared evenly among
///   them alone. An SDR must work that market (`422 not_in_market`); the sales manager or an
///   Admin may be in either group, or both.
/// - `to` (the older form, still taken): takers of any market; each lead goes to those who work
///   its market, the sales manager or an Admin taking any. Not with `by_market` (`422 invalid`).
///
/// An SDR with no market yet takes none. Leads whose market nobody chosen takes stay with the
/// leaver (`kept`).
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
pub struct BookHandOverBody {
    /// Takers of any market (at most 20 in all).
    #[serde(default)]
    pub to: Vec<Uuid>,
    /// The takers chosen for each market.
    #[serde(default)]
    pub by_market: Option<HandOverByMarket>,
    /// Nothing is moved: the answer says who would get how many, and what would stay. With
    /// nobody chosen, `kept` lists every market the leaver holds leads in, with how many (what
    /// the dialog asks a taker for).
    #[serde(default)]
    pub dry_run: bool,
}

/// The takers chosen for each market.
#[derive(Debug, Clone, Default, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HandOverByMarket {
    #[serde(default)]
    pub india: Vec<Uuid>,
    #[serde(default)]
    pub international: Vec<Uuid>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct BookHandedTo {
    pub rep_id: Uuid,
    pub people: u32,
}

/// Leads that stayed with the leaver: nobody chosen works their market.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct BookKept {
    pub market: Market,
    pub people: u32,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct BookHandOverResponse {
    pub moved: Vec<BookHandedTo>,
    /// Same market only (22 Dec 2026): leads whose market nobody chosen works stay.
    pub kept: Vec<BookKept>,
}

#[utoipa::path(
    post, path = "/api/sales/reps/{id}/hand-over", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = BookHandOverBody,
    responses(
        (status = 200, body = BookHandOverResponse),
        (status = 404, description = "not_found"),
        (status = 422, description = "no_one_to_take_it | same_rep | not_in_market (an SDR chosen for a market they do not work) | invalid (`to` and `by_market` together)")
    )
)]
async fn hand_over(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<BookHandOverBody>, JsonRejection>,
) -> Result<Json<BookHandOverResponse>, ApiError> {
    user.require(Cap::SalesAssign)?;
    let p = user.0;
    let body = json_body(body)?;
    // Each taker once per group, in the order given (the first gets the larger share): (taker,
    // the market chosen for, or `None` for `to`).
    // One form or the other, not both.
    if body.by_market.is_some() && !body.to.is_empty() {
        return Err(ApiError::Unprocessable("invalid"));
    }
    let mut chosen: Vec<(Uuid, Option<Market>)> = Vec::new();
    let by = body.by_market.clone().unwrap_or_default();
    for (ids, m) in [
        (&body.to, None),
        (&by.india, Some(Market::India)),
        (&by.international, Some(Market::International)),
    ] {
        for t in ids {
            if !chosen.contains(&(*t, m)) {
                chosen.push((*t, m));
            }
        }
    }
    if (chosen.is_empty() && !body.dry_run) || chosen.len() > 20 {
        return Err(ApiError::Unprocessable("no_one_to_take_it"));
    }
    if chosen.iter().any(|(t, _)| *t == id) {
        return Err(ApiError::Unprocessable("same_rep"));
    }
    let now = state.clock.now();
    let moved = with_user(&state.db, p.user_id, async |c| {
        let from = require_rep(c, p.studio_id, id).await?.user_id;
        let mut to = Vec::new();
        for (t, m) in &chosen {
            let r = require_rep(c, p.studio_id, *t).await?;
            // The sales manager or an Admin takes any market; an SDR only their own, and an
            // SDR with no market yet none.
            let takes = db::sales::markets::takes_of(c, &r).await?;
            let takes = match m {
                None => takes,
                Some(m) if takes.takes(*m) => db::sales::markets::Taker::Only(*m),
                Some(_) => return Err(ApiError::Unprocessable("not_in_market")),
            };
            to.push((r.user_id, takes));
        }
        let got =
            db::sales::day::cover::hand_over(c, p.user_id, from, &to, body.dry_run, now).await?;
        Ok::<_, ApiError>(got)
    })
    .await?;
    // One line per taker, whatever groups they were in.
    let mut lines: Vec<BookHandedTo> = Vec::new();
    for (r, n) in moved.got {
        match lines.iter_mut().find(|l| l.rep_id == r.as_uuid()) {
            Some(l) => l.people += n,
            None => lines.push(BookHandedTo {
                rep_id: r.as_uuid(),
                people: n,
            }),
        }
    }
    Ok(Json(BookHandOverResponse {
        moved: lines,
        kept: moved
            .kept
            .into_iter()
            .map(|(market, people)| BookKept { market, people })
            .collect(),
    }))
}

// ---------------------------------------------------------------------------------------
// Sales team (Sales settings > Team): everyone's one role, and "Takes leads" for Admins
// (migration 0089). Roles are changed in Admin > People.
// ---------------------------------------------------------------------------------------

/// An active studio-side person (not a freelancer) and their one role.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SalesTeamMember {
    pub user_id: Uuid,
    pub name: String,
    pub email: Option<String>,
    pub role_id: Option<Uuid>,
    pub role_name: Option<String>,
    /// The built-in key (`admin`, `lead`, `artist`, `sales_rep`, `sales_lead`, ...); null for a
    /// custom role.
    pub role_key: Option<String>,
    /// `studio` or `sales`.
    pub role_area: Option<String>,
    /// Admins only (absent for anyone else): whether they take leads, that is appear among the
    /// reps, get a Today list and can be given leads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub takes_leads: Option<bool>,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
pub struct SalesTeamResponse {
    pub people: Vec<SalesTeamMember>,
}

/// "Takes leads", on or off.
#[derive(Debug, Clone, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TakesLeadsBody {
    pub on: bool,
}

#[utoipa::path(
    get, path = "/api/sales/reps/team", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = SalesTeamResponse), (status = 404, description = "not_found"))
)]
async fn team(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<SalesTeamResponse>, ApiError> {
    user.require(Cap::SalesSettings)?;
    let p = user.0;
    let rows = with_user_read_only(&state.db, p.user_id, async |c| {
        db::sales::day::team::team(c).await
    })
    .await?;
    Ok(Json(SalesTeamResponse {
        people: rows
            .into_iter()
            .map(|r| SalesTeamMember {
                user_id: r.user_id,
                name: r.name,
                email: r.email,
                role_id: r.role_id,
                role_name: r.role_name,
                role_key: r.role_key,
                role_area: r.role_area,
                takes_leads: r.takes_leads,
            })
            .collect(),
    }))
}

#[utoipa::path(
    put, path = "/api/sales/team/{user_id}/takes-leads", tag = "sales",
    security(("session" = [])),
    params(("user_id" = Uuid, Path)),
    request_body = TakesLeadsBody,
    responses(
        (status = 200, body = TakesLeadsBody),
        (status = 404, description = "not_found: no sales.settings, or not an active Admin"),
        (status = 422, description = "move_leads_first: turning it off would leave them owning open leads")
    )
)]
async fn put_takes_leads(
    State(state): State<AppState>,
    user: SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<TakesLeadsBody>, JsonRejection>,
) -> Result<Json<TakesLeadsBody>, ApiError> {
    user.require(Cap::SalesSettings)?;
    let p = user.0;
    let body = json_body(body)?;
    let now = state.clock.now();
    with_user(
        &state.db,
        p.user_id,
        async |c| match db::sales::day::team::set_takes_leads(c, p.user_id, id, body.on, now)
            .await?
        {
            db::sales::day::team::TakesLeads::NotFound => Err(ApiError::NotFound),
            db::sales::day::team::TakesLeads::MoveLeadsFirst => {
                Err(ApiError::Unprocessable("move_leads_first"))
            }
            db::sales::day::team::TakesLeads::Set { on } => Ok(Json(TakesLeadsBody { on })),
        },
    )
    .await
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        get_day_settings,
        put_day_settings,
        list_reps,
        put_rep_day,
        list_parked,
        bring_back,
        close_parked,
        today,
        ask_top_up,
        list_covers,
        create_cover,
        end_cover,
        hand_over,
        team,
        put_takes_leads
    ),
    components(schemas(
        DaySettingsBody,
        RetryRule,
        Hours,
        SalesRepView,
        SalesRepsResponse,
        RepDayBody,
        RepDaySaved,
        PreferencesDropped,
        Market,
        BookKept,
        RepDay,
        Takes,
        Away,
        ParkedItem,
        ParkedPage,
        ParkedBringBackBody,
        ParkedCloseBody,
        ParkedCount,
        TodayItem,
        TodaySection,
        TodayResponse,
        DoneTodayItem,
        TopUpQueued,
        SalesCoverView,
        SalesCoversResponse,
        NewSalesCoverBody,
        BookHandOverBody,
        HandOverByMarket,
        BookHandedTo,
        BookHandOverResponse,
        SalesTeamMember,
        SalesTeamResponse,
        TakesLeadsBody
    ))
)]
pub struct Doc;

/// Fewer people still listed plus calls made today than the day's target of calls: the rep is
/// short. The calls, as the meter counts them, not the people called (round 6, 2.2: 30 calls to
/// 12 people read "12 of 50" here and "30 of 50" in My numbers).
fn short_of_target(listed_now: i64, dials_today: i64, target: u32) -> bool {
    listed_now + dials_today < i64::from(target)
}

#[cfg(test)]
mod tests {
    use super::short_of_target;

    #[test]
    fn short_counts_the_calls_made_as_the_meter_does() {
        // 25 listed, 30 calls made (to 12 people): the day of 50 calls is full.
        assert!(!short_of_target(25, 30, 50));
        assert!(short_of_target(25, 24, 50));
        assert!(!short_of_target(0, 50, 50));
        assert!(short_of_target(0, 0, 1));
    }
}
