//! Notification settings (Plan 7 S5, D5, D6, D9): which categories reach the caller by email
//! and WhatsApp, the WhatsApp switch and consent, the time zone and the test message.
//!
//! - `GET  /api/me/notify`: everything the settings page shows. Only the caller's side's
//!   categories; the digest only with `notify.digest`; admin alerts (only with
//!   `alerts.receive`) are listed without switches because they cannot be muted. Every message
//!   category is on for both channels until the person turns it off.
//! - `PUT  /api/me/notify/prefs {category, channel, on}`: `204`; `422 unknown_category |
//!   channel_not_offered | last_channel` (the last working channel of a category that keeps one
//!   cannot be turned off).
//! - `PUT  /api/me/notify/whatsapp {on}`: the master switch, appends consent. `422 no_phone |
//!   last_channel` (off is refused while it would leave "recorded for you" with no other way).
//! - `POST /api/me/notify/informed {whatsapp_on}`: the first-sign-in notice was seen; off also
//!   opts out (`422 last_channel` when that would leave "recorded for you" with no way; the
//!   notice still counts as answered).
//! - `PUT  /api/me/time-zone {tz, source}`: `422 invalid_time_zone`. A browser-detected zone
//!   never replaces one the person chose by hand.
//! - `POST /api/me/notify/test`: `202`; three per hour, then `429 too_many_tests`.
//!
//! Quiet hours are fixed at 21:00 to 09:00 in the person's own zone (IST when unknown).

use axum::{
    Json, Router,
    extract::State,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post, put},
};
use chrono::{DateTime, Duration, Utc};
use db::notices::{ConsentSource, TimeZoneSource};
use db::tx::{with_user, with_user_read_only};
use domain::can::can;
use domain::capability::Cap;
use domain::notify::catalogue::{Category, Channel};
use domain::notify::quiet::{is_valid_time_zone, time_zone};
use domain::principal::{Principal, Side};
use serde::{Deserialize, Serialize};
use serde_json::json;
use strum::IntoEnumIterator;

use crate::{AppState, error::ApiError, extract::Authed, scope::instant};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/me/notify", get(read))
        .route("/api/me/notify/prefs", put(set_pref))
        .route("/api/me/notify/whatsapp", put(set_whatsapp))
        .route("/api/me/notify/informed", post(informed))
        .route("/api/me/time-zone", put(set_time_zone))
        .route("/api/me/notify/test", post(test_message))
}

/// How long a "number not on WhatsApp" answer from Meta keeps WhatsApp off (D16).
const UNREACHABLE_DAYS: i64 = 30;
const QUIET_HOURS: &str = "21:00-09:00";

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Channels {
    /// Whether email is on for the category; absent when the category has no email.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<bool>,
    /// Whether WhatsApp is on for the category; absent when the category has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub whatsapp: Option<bool>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct CategoryRow {
    pub key: Category,
    /// `client` or `studio`.
    pub side: &'static str,
    /// The switches shown. Empty for admin alerts (they are always sent).
    pub channels: Channels,
    /// At least one channel must stay on (the last switch cannot be turned off).
    pub keeps_one: bool,
    /// Admin alerts: always sent, no switches.
    pub always_on: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct WhatsAppState {
    /// The person has a phone number on file.
    pub available: bool,
    /// WhatsApp messages may be sent (a phone, and not opted out).
    pub on: bool,
    /// The first-sign-in notice has been shown.
    pub informed: bool,
    /// Meta said the number is not on WhatsApp; WhatsApp is skipped for now.
    pub unreachable: bool,
    /// The phone, for display (E.164).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    /// WhatsApp is off because the person replied STOP on WhatsApp (P-8).
    pub opted_out_by_reply: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Suppressed {
    /// `bounce` or `complaint`.
    pub reason: String,
    pub at: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailState {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// Email to this address is stopped after a bounce or a complaint.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suppressed: Option<Suppressed>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct TimeZoneState {
    /// The IANA name in use (IST, `Asia/Kolkata`, when none is stored).
    pub tz: String,
    /// `browser`, `manual` or `default`.
    pub source: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NotifySettings {
    pub categories: Vec<CategoryRow>,
    pub whatsapp: WhatsAppState,
    pub email: EmailState,
    pub time_zone: TimeZoneState,
    /// Always "21:00-09:00", in the person's own time zone.
    pub quiet_hours: String,
    /// At least one channel can reach the person now.
    pub reachable: bool,
    /// Notification email really goes out (`NOTIFY_EMAIL=on`, P-3). Off: messages are only
    /// recorded, and the page must not promise them.
    pub email_live: bool,
    /// WhatsApp notifications really go out (`NOTIFY_WHATSAPP=on`, P-3).
    pub whatsapp_live: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct PrefBody {
    pub category: String,
    pub channel: String,
    pub on: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct OnBody {
    pub on: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct InformedBody {
    /// The person's answer on the notice: leave WhatsApp on, or turn it off.
    pub whatsapp_on: bool,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct TimeZoneBody {
    pub tz: String,
    /// `browser` (detected) or `manual` (chosen on the settings page).
    pub source: String,
}

/// Whether this person's side and capabilities show `category` on their settings page.
fn offered(p: &Principal, category: Category) -> bool {
    if category.side() != p.side {
        return false;
    }
    match category {
        Category::Digest => can(p, Cap::NotifyDigest, None),
        Category::AdminAlerts => can(p, Cap::AlertsReceive, None),
        _ => true,
    }
}

fn is_on(prefs: &[(Category, Channel, bool)], c: Category, ch: Channel) -> bool {
    prefs
        .iter()
        .find(|(pc, pch, _)| *pc == c && *pch == ch)
        .is_none_or(|(_, _, on)| *on)
}

fn whatsapp_usable(phone: &Option<String>, profile: &db::notices::Profile) -> bool {
    phone.is_some() && profile.whatsapp_opted_out_at.is_none()
}

fn unreachable_now(
    phone: &Option<String>,
    profile: &db::notices::Profile,
    now: DateTime<Utc>,
) -> bool {
    match (
        profile.whatsapp_unreachable_at,
        &profile.whatsapp_unreachable_phone,
    ) {
        (Some(at), Some(was)) => {
            phone.as_ref() == Some(was) && at > now - Duration::days(UNREACHABLE_DAYS)
        }
        _ => false,
    }
}

fn email_usable(email: &Option<String>, profile: &db::notices::Profile) -> bool {
    match (email, &profile.email_suppressed_address) {
        (None, _) => false,
        (Some(_), None) => profile.email_suppressed_at.is_none(),
        (Some(e), Some(bounced)) => {
            profile.email_suppressed_at.is_none() || !e.eq_ignore_ascii_case(bounced)
        }
    }
}

/// Whether, with WhatsApp off, every category the person is offered that keeps one channel
/// still has email on and working (SPEC-2): the settings page's rule, applied to the WhatsApp
/// switch too.
fn email_keeps_every_last_channel(
    p: &Principal,
    prefs: &[(Category, Channel, bool)],
    email: &Option<String>,
    profile: &db::notices::Profile,
) -> bool {
    Category::iter()
        .filter(|c| offered(p, *c) && c.keeps_one_channel())
        .filter(|c| c.channels().contains(&Channel::Email))
        .all(|c| is_on(prefs, c, Channel::Email) && email_usable(email, profile))
}

/// The caller's notification settings.
#[utoipa::path(
    get, path = "/api/me/notify", tag = "notify", security(("session" = [])),
    responses((status = 200, body = NotifySettings))
)]
async fn read(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<NotifySettings>, ApiError> {
    let now = state.clock.now();
    let (prefs, profile, (email, phone)) = with_user_read_only(&state.db, p.user_id, async |c| {
        Ok::<_, sqlx::Error>((
            db::notices::prefs(c).await?,
            db::notices::profile(c).await?,
            db::notices::contact(c).await?,
        ))
    })
    .await?;

    let categories = Category::iter()
        .filter(|c| offered(&p, *c))
        .filter(|c| !c.channels().is_empty() || *c == Category::AdminAlerts)
        .map(|c| {
            let offers = c.channels();
            let switch = |ch: Channel| offers.contains(&ch).then(|| is_on(&prefs, c, ch));
            CategoryRow {
                key: c,
                side: match c.side() {
                    Side::Client => "client",
                    Side::Studio => "studio",
                },
                channels: Channels {
                    email: switch(Channel::Email),
                    whatsapp: switch(Channel::WhatsApp),
                },
                keeps_one: c.keeps_one_channel(),
                always_on: c == Category::AdminAlerts,
            }
        })
        .collect();

    let wa_usable = whatsapp_usable(&phone, &profile);
    let unreachable = unreachable_now(&phone, &profile, now);
    let suppressed = match (
        profile.email_suppressed_at,
        &profile.email_suppressed_reason,
    ) {
        (Some(at), Some(reason))
            if email.as_ref().is_some_and(|e| {
                profile
                    .email_suppressed_address
                    .as_ref()
                    .is_none_or(|b| e.eq_ignore_ascii_case(b))
            }) =>
        {
            Some(Suppressed {
                reason: reason.clone(),
                at: instant(at),
            })
        }
        _ => None,
    };
    let reachable = email_usable(&email, &profile) || (wa_usable && !unreachable);
    let tz = time_zone(profile.time_zone.as_deref());
    let tz_source = match (&profile.time_zone, profile.time_zone_source) {
        (Some(_), Some(s)) => s.as_str().to_string(),
        _ => "default".to_string(),
    };
    Ok(Json(NotifySettings {
        categories,
        whatsapp: WhatsAppState {
            available: phone.is_some(),
            on: wa_usable,
            informed: profile.whatsapp_informed_at.is_some(),
            unreachable,
            phone,
            opted_out_by_reply: profile.whatsapp_opted_out_at.is_some()
                && profile.whatsapp_opt_out_source == Some(ConsentSource::WhatsAppReply),
        },
        email: EmailState {
            address: email,
            suppressed,
        },
        time_zone: TimeZoneState {
            tz: tz.name().to_string(),
            source: tz_source,
        },
        quiet_hours: QUIET_HOURS.to_string(),
        reachable,
        email_live: state.config.notify_email_on,
        whatsapp_live: state.config.notify_whatsapp_on,
    }))
}

/// Turn one category and channel on or off.
#[utoipa::path(
    put, path = "/api/me/notify/prefs", tag = "notify", security(("session" = [])),
    request_body = PrefBody,
    responses((status = 204), (status = 403, description = "preview_read_only"),
              (status = 422, description = "unknown_category | channel_not_offered | last_channel"))
)]
async fn set_pref(
    State(state): State<AppState>,
    Authed(p): Authed,
    Json(body): Json<PrefBody>,
) -> Result<StatusCode, ApiError> {
    let category = Category::parse(&body.category)
        .filter(|c| offered(&p, *c))
        .ok_or(ApiError::Unprocessable("unknown_category"))?;
    let channel = Channel::parse(&body.channel)
        .filter(|ch| category.channels().contains(ch))
        .ok_or(ApiError::Unprocessable("channel_not_offered"))?;
    let on = body.on;
    with_user(&state.db, p.user_id, async |c| {
        if !on && category.keeps_one_channel() {
            let prefs = db::notices::prefs(c).await?;
            let profile = db::notices::profile(c).await?;
            let (email, phone) = db::notices::contact(c).await?;
            let other = if channel == Channel::Email {
                Channel::WhatsApp
            } else {
                Channel::Email
            };
            let other_works = category.channels().contains(&other)
                && is_on(&prefs, category, other)
                && match other {
                    Channel::Email => email_usable(&email, &profile),
                    _ => whatsapp_usable(&phone, &profile),
                };
            if !other_works {
                return Ok(Err(ApiError::Unprocessable("last_channel")));
            }
        }
        db::notices::set_pref(c, category, channel, on).await?;
        Ok::<_, sqlx::Error>(Ok(()))
    })
    .await??;
    Ok(StatusCode::NO_CONTENT)
}

/// Turn WhatsApp on or off for everything.
#[utoipa::path(
    put, path = "/api/me/notify/whatsapp", tag = "notify", security(("session" = [])),
    request_body = OnBody,
    responses((status = 204), (status = 403, description = "preview_read_only"),
              (status = 422, description = "no_phone | last_channel"))
)]
async fn set_whatsapp(
    State(state): State<AppState>,
    Authed(p): Authed,
    Json(body): Json<OnBody>,
) -> Result<StatusCode, ApiError> {
    let now = state.clock.now();
    let outcome = with_user(&state.db, p.user_id, async |c| {
        let (email, phone) = db::notices::contact(c).await?;
        if phone.is_none() {
            return Ok(Err("no_phone"));
        }
        if !body.on {
            let prefs = db::notices::prefs(c).await?;
            let profile = db::notices::profile(c).await?;
            if !email_keeps_every_last_channel(&p, &prefs, &email, &profile) {
                return Ok(Err("last_channel"));
            }
        }
        db::notices::set_whatsapp(c, body.on, ConsentSource::Portal, now).await?;
        Ok::<_, sqlx::Error>(Ok(()))
    })
    .await?;
    match outcome {
        Ok(()) => Ok(StatusCode::NO_CONTENT),
        Err(code) => Err(ApiError::Unprocessable(code)),
    }
}

/// The first-sign-in WhatsApp notice was shown and answered.
#[utoipa::path(
    post, path = "/api/me/notify/informed", tag = "notify", security(("session" = [])),
    request_body = InformedBody,
    responses((status = 204), (status = 403, description = "preview_read_only"),
              (status = 422, description = "last_channel"))
)]
async fn informed(
    State(state): State<AppState>,
    Authed(p): Authed,
    Json(body): Json<InformedBody>,
) -> Result<StatusCode, ApiError> {
    let now = state.clock.now();
    let kept = with_user(&state.db, p.user_id, async |c| {
        let first = db::notices::mark_informed(c, now).await?;
        // Only the answer to the notice itself turns WhatsApp off; a repeat call never does.
        if first && !body.whatsapp_on {
            let (email, phone) = db::notices::contact(c).await?;
            if phone.is_some() {
                // Not when it would leave a decision recorded for the person with no way to
                // reach them (SPEC-2): the notice is answered, WhatsApp stays on.
                let prefs = db::notices::prefs(c).await?;
                let profile = db::notices::profile(c).await?;
                if !email_keeps_every_last_channel(&p, &prefs, &email, &profile) {
                    return Ok(false);
                }
                db::notices::set_whatsapp(c, false, ConsentSource::Portal, now).await?;
            }
        }
        Ok::<_, sqlx::Error>(true)
    })
    .await?;
    if kept {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::Unprocessable("last_channel"))
    }
}

/// Store the person's time zone.
#[utoipa::path(
    put, path = "/api/me/time-zone", tag = "notify", security(("session" = [])),
    request_body = TimeZoneBody,
    responses((status = 204), (status = 403, description = "preview_read_only"),
              (status = 422, description = "invalid_time_zone"))
)]
async fn set_time_zone(
    State(state): State<AppState>,
    Authed(p): Authed,
    Json(body): Json<TimeZoneBody>,
) -> Result<StatusCode, ApiError> {
    if !is_valid_time_zone(&body.tz) {
        return Err(ApiError::Unprocessable("invalid_time_zone"));
    }
    let source = TimeZoneSource::parse(&body.source).ok_or(ApiError::InvalidRequest)?;
    with_user(&state.db, p.user_id, async |c| {
        // What the person chose by hand is never replaced by what the browser reports.
        if source == TimeZoneSource::Browser {
            let profile = db::notices::profile(c).await?;
            if profile.time_zone_source == Some(TimeZoneSource::Manual) {
                return Ok(());
            }
        }
        db::notices::set_time_zone(c, &body.tz, source).await
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Queue a test message to the caller's own channels.
#[utoipa::path(
    post, path = "/api/me/notify/test", tag = "notify", security(("session" = [])),
    responses((status = 202), (status = 403, description = "preview_read_only"),
              (status = 429, description = "too_many_tests"))
)]
async fn test_message(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Response, ApiError> {
    let now = state.clock.now();
    let queued = with_user(&state.db, p.user_id, async |c| {
        db::notices::enqueue_test(c, now).await
    })
    .await?;
    if queued {
        Ok(StatusCode::ACCEPTED.into_response())
    } else {
        Ok((
            StatusCode::TOO_MANY_REQUESTS,
            Json(json!({ "error": "too_many_tests" })),
        )
            .into_response())
    }
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(read, set_pref, set_whatsapp, informed, set_time_zone, test_message),
    components(schemas(
        Channels,
        CategoryRow,
        WhatsAppState,
        Suppressed,
        EmailState,
        TimeZoneState,
        NotifySettings,
        PrefBody,
        OnBody,
        InformedBody,
        TimeZoneBody
    ))
)]
pub struct Doc;
