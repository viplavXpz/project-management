//! Connect Google, email, meetings (lane E; design §8.5, §8.8). Path prefixes
//! `/api/sales/google`, `/api/sales/email`, `/api/sales/meetings`.
//!
//! Connect Google is a consent of its own, separate from the portal's Google sign-in: offline
//! access to sending mail, reading mail and calendar events, for the signed-in rep's own Google
//! account (the same address as their portal account; anything else is refused and nothing is
//! kept). Tokens are sealed at once and never leave the server.

use axum::{
    Json, Router,
    extract::{
        DefaultBodyLimit, Path, Query, State, rejection::JsonRejection, rejection::QueryRejection,
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{delete, get, patch, post},
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use db::sales::access::RepRef;
use db::sales::attachments::{self, AttachmentKind};
use db::sales::google::connections::{self, ConnectionRow, NewConnection};
use db::sales::google::meetings::{self, MeetingRow};
use db::sales::google::templates;
use db::sales::google::threads::{self, Reservation};
use db::sales::people::{self, CompanyRow, PersonRow, SetStatusError};
use db::sales::reminders::{self, ReminderRow};
use db::sales::{inbox, timeline};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{StudioId, UserId};
use domain::sales::google::files::{
    FILE_MAX_BYTES, MESSAGE_MAX_BYTES, TEMPLATE_MAX_BYTES, TEMPLATE_MAX_FILES, clean_name,
    content_type_of,
};
use domain::sales::google::links;
use domain::sales::google::meetings::{copy_text, when_label};
use domain::sales::google::profile::{
    RepProfile, RepProfileKey, clean_job_title, clean_phone, shown_phone,
};
use domain::sales::google::templates::{
    TemplateVars, day_label, empty_message, field, first_name, full_name, last_name, meeting_parts,
    render,
};
use domain::sales::ids::{SalesCompanyId, SalesPersonId};
use domain::sales::inbox::Channel;
use domain::sales::reminders::{Channel as ReminderChannel, lead_zone, meeting_when};
use domain::sales::settings::RepDayKey;
use domain::sales::status::SetStatus;
use domain::sales::timeline::{EntryKind, NewEntry};
use hmac::{Hmac, Mac};
use providers::gcal::{CalError, NewEvent};
use providers::gmail::{MailError, OutAttachment, OutMail};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use storage::Disposition;
use uuid::Uuid;

mod guests;

use self::guests::{Invited, clean_extras, invite_title};
use super::SalesUser;
use crate::sales_deps::google::{
    Ctx, GoogleAuthError, TokenKey, access_token, in_ctx, redirect_uri, refreshed_token, seal,
};
use crate::{AppState, cookies, error::ApiError};

pub fn router() -> Router<AppState> {
    let r = Router::new()
        .route("/api/sales/google", get(status).delete(disconnect))
        .route("/api/sales/google/connect", get(connect))
        .route("/api/sales/google/callback", get(callback))
        .route(
            "/api/sales/email/templates",
            get(list_templates).put(save_templates),
        )
        .route(
            "/api/sales/email/templates/{id}/files",
            post(upload_file).layer(DefaultBodyLimit::max(FILE_MAX_BYTES + 1024)),
        )
        .route(
            "/api/sales/email/templates/{id}/files/{file_id}",
            get(open_file).delete(remove_file),
        )
        .route(
            "/api/sales/email/profile",
            get(get_profile).put(put_profile),
        )
        .route("/api/sales/email/{person_id}", get(email_view))
        .route("/api/sales/email/{person_id}/send", post(send_email))
        .route("/api/sales/meetings", get(list_meetings).post(book_meeting))
        .route(
            "/api/sales/meetings/{id}",
            patch(move_meeting).delete(cancel_meeting),
        )
        .route(
            "/api/sales/meetings/{id}/from-google",
            post(take_from_google),
        )
        .route(
            "/api/sales/meetings/{id}/reminders/{reminder_id}",
            delete(cancel_reminder),
        );
    #[cfg(feature = "test-endpoints")]
    let r = r.merge(crate::sales_deps::google::dev_routes());
    r
}

// ---------------------------------------------------------------------------------------------
// Connect Google
// ---------------------------------------------------------------------------------------------

/// The consent attempt's cookie, only sent to these routes.
pub const STATE_COOKIE: &str = "xp_sales_google";
const STATE_COOKIE_PATH: &str = "/api/sales/google";
const STATE_MAX_AGE_SECS: i64 = 600;
const STATE_MAC_LABEL: &[u8] = b"xp-sales-google-v1";
const MAX_AUTH_CODE_CHARS: usize = 2048;
/// Where the browser lands after the consent, with `?google=<outcome>`.
const SETTINGS_PAGE: &str = "/settings/email";

/// The connection as the rep sees it. Never a token.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct GoogleStatus {
    /// `not_set_up` (no token key or Google client on this server), `not_connected`,
    /// `connected` or `needs_reconnect`.
    pub state: String,
    /// The connected Google address.
    pub email: Option<String>,
    /// When the mailbox was last checked successfully (round 2, 5.3); none yet just after
    /// Connect. More than an hour ago means replies are not reaching the portal.
    pub checked_at: Option<DateTime<Utc>>,
}

/// One consent attempt: its `state`, the rep who started it, when it dies, and the sales page
/// to come back to.
#[derive(Serialize, Deserialize)]
struct Attempt {
    s: String,
    u: uuid::Uuid,
    e: i64,
    r: String,
}

/// A same-origin page to come back to: a page of the sales area (a lead's page, or the retired
/// `/sales/settings/email` of a person who left for Google before the release, which the web
/// sends on), or the Email settings page itself; anything else is the Email settings page.
fn sales_return_to(raw: Option<&str>) -> String {
    let path = auth::google::sanitize_return_to(raw);
    let bare = path.split(['?', '#']).next().unwrap_or("");
    if path.starts_with("/sales/") || path == "/sales" || bare == SETTINGS_PAGE {
        path
    } else {
        SETTINGS_PAGE.to_string()
    }
}

/// `return_to` with `google=<outcome>` added to its query (before any `#fragment`).
fn with_outcome(return_to: &str, outcome: &str) -> String {
    let (path, frag) = match return_to.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (return_to, None),
    };
    let sep = if path.contains('?') { '&' } else { '?' };
    match frag {
        Some(f) => format!("{path}{sep}google={outcome}#{f}"),
        None => format!("{path}{sep}google={outcome}"),
    }
}

fn attempt_mac(key: &[u8], payload: &str) -> Result<Hmac<Sha256>, ApiError> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key)
        .map_err(|_| ApiError::Internal("otp hmac key unusable"))?;
    mac.update(STATE_MAC_LABEL);
    mac.update(&[0]);
    mac.update(payload.as_bytes());
    Ok(mac)
}

fn seal_attempt(a: &Attempt, key: &[u8]) -> Result<String, ApiError> {
    let json = serde_json::to_vec(a).map_err(|_| ApiError::Internal("attempt"))?;
    let payload = URL_SAFE_NO_PAD.encode(json);
    let tag = attempt_mac(key, &payload)?.finalize().into_bytes();
    Ok(format!("{payload}.{}", URL_SAFE_NO_PAD.encode(tag)))
}

fn open_attempt(cookie: &str, key: &[u8], now: DateTime<Utc>) -> Option<Attempt> {
    let (payload, tag) = cookie.split_once('.')?;
    let tag = URL_SAFE_NO_PAD.decode(tag).ok()?;
    attempt_mac(key, payload).ok()?.verify_slice(&tag).ok()?;
    let a: Attempt = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
    (a.e > now.timestamp()).then_some(a)
}

fn ct_eq(a: &str, b: &str) -> bool {
    use subtle::ConstantTimeEq;
    a.len() == b.len() && bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

/// `302` to `location`, with cookies; never cached.
fn found(location: &str, set_cookies: Vec<HeaderValue>) -> Result<Response, ApiError> {
    let location = HeaderValue::from_str(location)
        .map_err(|_| ApiError::Internal("invalid redirect location"))?;
    let mut res = StatusCode::FOUND.into_response();
    let headers = res.headers_mut();
    headers.insert(header::LOCATION, location);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    for c in set_cookies {
        headers.append(header::SET_COOKIE, c);
    }
    Ok(res)
}

fn back_to_settings(outcome: &str, set_cookies: Vec<HeaderValue>) -> Result<Response, ApiError> {
    found(&with_outcome(SETTINGS_PAGE, outcome), set_cookies)
}

fn clear_state_cookie(state: &AppState) -> Result<HeaderValue, ApiError> {
    cookies::set(
        STATE_COOKIE,
        "",
        STATE_COOKIE_PATH,
        0,
        state.config.cookie_secure(),
    )
}

/// The context's studio.
async fn my_studio(state: &AppState, me: UserId) -> Result<StudioId, ApiError> {
    with_user(&state.db, me, async |c| {
        sqlx::query_scalar::<_, Option<uuid::Uuid>>("select app.sales_studio_id()")
            .fetch_one(c)
            .await
    })
    .await?
    .map(StudioId)
    .ok_or(ApiError::NotFound)
}

/// `GET /api/sales/google`: the signed-in rep's connection.
#[utoipa::path(
    get, path = "/api/sales/google", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = GoogleStatus), (status = 404))
)]
async fn status(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<axum::Json<GoogleStatus>, ApiError> {
    if !state.sales.google.is_set_up(&state.config) {
        return Ok(axum::Json(GoogleStatus {
            state: "not_set_up".into(),
            email: None,
            checked_at: None,
        }));
    }
    let me = user.0.user_id;
    let row = with_user(&state.db, me, async |c| connections::get(c, me).await).await?;
    Ok(axum::Json(match row {
        None => GoogleStatus {
            state: "not_connected".into(),
            email: None,
            checked_at: None,
        },
        Some(r) => GoogleStatus {
            state: r.state.clone(),
            email: Some(r.email),
            checked_at: r.checked_at,
        },
    }))
}

#[derive(Deserialize)]
struct ConnectQuery {
    return_to: Option<String>,
}

/// `GET /api/sales/google/connect?return_to=/sales/…` (or `/settings/email`): `302` to Google's consent page (offline
/// access, a fresh consent, exactly the three scopes, the rep's own address as the hint), with a
/// signed state cookie bound to the rep. The rep comes back to `return_to` (a sales page or
/// `/settings/email`; default `/settings/email`, the Email settings page) with `?google=<outcome>`. Without email set up: straight
/// back with `google=not_set_up`.
#[utoipa::path(
    get, path = "/api/sales/google/connect", tag = "sales",
    security(("session" = [])),
    params(("return_to" = Option<String>, Query, description = "A sales page, or /settings/email, to come back to")),
    responses((status = 302, description = "To Google, or back to the page"), (status = 404))
)]
async fn connect(
    State(state): State<AppState>,
    user: SalesUser,
    query: Result<Query<ConnectQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let return_to = sales_return_to(query.ok().and_then(|Query(q)| q.return_to).as_deref());
    let p = &user.0;
    if p.preview_of.is_some() {
        return Err(ApiError::NotFound);
    }
    let Some(oauth) = state
        .sales
        .google
        .oauth_client(&state.config)
        .filter(|_| state.sales.google.key.is_some())
    else {
        return found(&with_outcome(&return_to, "not_set_up"), Vec::new());
    };
    let me = p.user_id;
    let (email, _) = with_user(&state.db, me, async |c| connections::me(c, me).await).await?;
    let now = state.clock.now();
    let attempt = Attempt {
        s: auth::google::random_token().map_err(|_| ApiError::Internal("random"))?,
        u: me.as_uuid(),
        e: now.timestamp() + STATE_MAX_AGE_SECS,
        r: return_to,
    };
    let sealed = seal_attempt(&attempt, state.config.otp_hmac_secret.as_bytes())?;
    let url = oauth.consent_url(&attempt.s, &email, &redirect_uri(&state.config));
    let cookie = cookies::set(
        STATE_COOKIE,
        &sealed,
        STATE_COOKIE_PATH,
        STATE_MAX_AGE_SECS,
        state.config.cookie_secure(),
    )?;
    found(&url, vec![cookie])
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

/// `GET /api/sales/google/callback`: Google sends the rep back here. On success the tokens are
/// sealed and stored, the first mailbox check is queued, and the browser goes to
/// `/settings/email?google=connected`. Otherwise nothing is stored and the outcome is one
/// of `declined`, `wrong_account`, `missing_access`, `not_set_up`, `failed`.
#[utoipa::path(
    get, path = "/api/sales/google/callback", tag = "sales",
    security(("session" = [])),
    params(("code" = Option<String>, Query), ("state" = Option<String>, Query), ("error" = Option<String>, Query)),
    responses((status = 302, description = "Back to settings with the outcome"), (status = 404))
)]
async fn callback(
    State(state): State<AppState>,
    user: SalesUser,
    headers: HeaderMap,
    query: Result<Query<CallbackQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let clear = clear_state_cookie(&state)?;
    let p = &user.0;
    if p.preview_of.is_some() {
        return Err(ApiError::NotFound);
    }
    let started = cookies::get(&headers, STATE_COOKIE).and_then(|c| {
        open_attempt(
            &c,
            state.config.otp_hmac_secret.as_bytes(),
            state.clock.now(),
        )
    });
    let back = started
        .as_ref()
        .filter(|a| a.u == p.user_id.as_uuid())
        .map(|a| sales_return_to(Some(&a.r)));
    let outcome = consent(&state, p.user_id, started, query.ok().map(|Query(q)| q)).await?;
    match back {
        Some(to) => found(&with_outcome(&to, outcome), vec![clear]),
        None => back_to_settings(outcome, vec![clear]),
    }
}

/// Everything between "back from Google" and "stored". Returns the outcome word.
async fn consent(
    state: &AppState,
    me: UserId,
    started: Option<Attempt>,
    q: Option<CallbackQuery>,
) -> Result<&'static str, ApiError> {
    let deps = &state.sales.google;
    let (Some(TokenKey(key)), Some(oauth)) = (deps.key, deps.oauth_client(&state.config)) else {
        return Ok("not_set_up");
    };
    let now = state.clock.now();
    let Some(q) = q else { return Ok("failed") };
    let Some(started) = started else {
        return Ok("failed");
    };
    if started.u != me.as_uuid() || !q.state.as_deref().is_some_and(|s| ct_eq(&started.s, s)) {
        return Ok("failed");
    }
    if q.error.is_some() {
        return Ok("declined");
    }
    let Some(code) = q
        .code
        .filter(|c| !c.is_empty() && c.len() <= MAX_AUTH_CODE_CHARS)
    else {
        return Ok("failed");
    };
    let tokens = match oauth.exchange(&code, &redirect_uri(&state.config)).await {
        Ok(t) => t,
        Err(e) => {
            tracing::warn!(reason = %e, "connect google: exchange refused");
            return Ok("failed");
        }
    };
    // From here on, a refusal gives the grant back to Google.
    let give_back = async |t: &providers::google_oauth::Tokens| {
        let token = t.refresh_token.as_deref().unwrap_or(&t.access_token);
        let _ = oauth.revoke(token).await;
    };
    if !tokens.has_all_scopes() {
        give_back(&tokens).await;
        return Ok("missing_access");
    }
    let Some(refresh) = tokens.refresh_token.clone() else {
        give_back(&tokens).await;
        return Ok("failed");
    };
    let profile = match deps.mail.profile(&tokens.access_token).await {
        Ok(p) => p,
        Err(e) => {
            tracing::warn!(reason = %e, "connect google: mailbox profile unavailable");
            give_back(&tokens).await;
            return Ok("failed");
        }
    };
    let (portal_email, _) =
        with_user(&state.db, me, async |c| connections::me(c, me).await).await?;
    if !profile.email.eq_ignore_ascii_case(portal_email.trim()) {
        give_back(&tokens).await;
        return Ok("wrong_account");
    }
    let refresh_enc = seal(&key, refresh.as_bytes());
    let access_enc = seal(&key, tokens.access_token.as_bytes());
    let expires = now + Duration::seconds(tokens.expires_in.max(60));
    let studio = my_studio(state, me).await?;
    with_user(&state.db, me, async |c| {
        connections::upsert(
            c,
            &NewConnection {
                studio,
                user: me,
                email: &profile.email,
                scopes: &tokens.scopes,
                refresh_token_enc: &refresh_enc,
                access_token_enc: &access_enc,
                access_expires_at: expires,
                // No marker yet: the first check reads the last 14 days with known people.
                history_id: None,
                now,
            },
        )
        .await?;
        db::sales::jobs::enqueue(
            c,
            studio,
            crate::sales_jobs::google::MAILBOX_CHECK,
            &json!({ "user_id": me }),
            &format!("connect:{me}:{}", now.timestamp()),
            now,
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok("connected")
}

/// `DELETE /api/sales/google`: revoke the grant at Google (best effort) and forget it. `204`.
#[utoipa::path(
    delete, path = "/api/sales/google", tag = "sales",
    security(("session" = [])),
    responses((status = 204), (status = 404))
)]
async fn disconnect(State(state): State<AppState>, user: SalesUser) -> Result<Response, ApiError> {
    let p = &user.0;
    if p.preview_of.is_some() {
        return Err(ApiError::NotFound);
    }
    let me = p.user_id;
    let row = with_user(&state.db, me, async |c| connections::get(c, me).await).await?;
    if let Some(row) = row {
        let deps = &state.sales.google;
        if let (Some(TokenKey(key)), Some(oauth)) = (deps.key, deps.oauth_client(&state.config))
            && let Ok(plain) = crate::sales_deps::google::open(&key, &row.refresh_token_enc)
            && let Ok(token) = String::from_utf8(plain)
            && let Err(e) = oauth.revoke(&token).await
        {
            tracing::warn!(reason = %e, "disconnect google: revoke failed");
        }
        with_user(&state.db, me, async |c| connections::delete(c, me).await).await?;
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

// ---------------------------------------------------------------------------------------------
// Email
// ---------------------------------------------------------------------------------------------

const SUBJECT_MAX_CHARS: usize = 300;
const BODY_MAX_CHARS: usize = 20_000;
const IDEMPOTENCY_KEY_MAX: usize = 200;
const THREADS_SHOWN: i64 = 50;
const MESSAGES_PER_THREAD: i64 = 100;

/// `409 {"error": code, "code": code}`: why the email or meeting cannot go.
pub(crate) fn refused(code: &str) -> Response {
    (
        StatusCode::CONFLICT,
        Json(json!({ "error": code, "code": code })),
    )
        .into_response()
}

/// A save that failed after Google made the event: cancel the event (its failure is logged) and
/// give the save's error back. A save that worked is returned as it is.
async fn cancel_if_failed<T>(
    saved: Result<T, ApiError>,
    cal: &dyn providers::gcal::Calendar,
    token: &str,
    event_id: &str,
) -> Result<T, ApiError> {
    if saved.is_err()
        && let Err(e) = cal.cancel(token, event_id).await
    {
        tracing::warn!(reason = %e, "could not cancel the event of a meeting that was not saved");
    }
    saved
}

fn unavailable() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "error": "google_unavailable" })),
    )
        .into_response()
}

/// Google Calendar said "too many requests" (a 429, or a 403 for a rate limit): nothing was made,
/// so the booking was taken back; try again in a few minutes (round 4, 5.5).
fn calendar_busy() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "error": "calendar_busy" })),
    )
        .into_response()
}

/// Google Calendar's daily limit for the project is reached (`dailyLimitExceeded`): nothing was
/// made, and trying again in a few minutes will not help (round 5, 3.8). An Admin is told too
/// ([`calendar_limit_alert`]).
fn calendar_limit() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({ "error": "calendar_limit", "code": "calendar_limit" })),
    )
        .into_response()
}

/// What the rep reads when their own Google account hit Calendar's usage limits (round 6, 3.4).
pub const CALENDAR_ACCOUNT_LIMIT: &str = "Your Google account hit Google Calendar's usage limits \
     (often too many invitations to outside guests), so nothing was booked. It lifts by itself \
     within a day; a colleague can book this one meanwhile";

/// This rep's own Google account hit Calendar's usage limits (`quotaExceeded`: Google's
/// "Calendar usage limits exceeded", often too many invitations to outside guests): nothing was
/// made; it lifts by itself within a day, and other reps can still book (round 6, 3.4). An Admin
/// is told, naming the rep ([`calendar_account_limit_alert`]).
fn calendar_account_limit() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "error": "calendar_account_limit",
            "code": "calendar_account_limit",
            "message": format!("{CALENDAR_ACCOUNT_LIMIT}."),
        })),
    )
        .into_response()
}

/// The Admin alert for one rep's Google account hitting Calendar's usage limits (round 6, 3.4).
/// It names the rep (a colleague, never a lead); one per rep every 6 hours, so a second rep
/// hitting their own limits is told too. No project quota changes these limits.
pub fn calendar_account_limit_alert(
    rep: UserId,
    rep_name: &str,
    app_origin: &str,
) -> notify::alerts::AdminAlert {
    let name = if rep_name.trim().is_empty() {
        "One rep"
    } else {
        rep_name.trim()
    };
    notify::alerts::AdminAlert {
        kind: notify::alerts::AlertKind::QueueStuck,
        dedupe_key: format!("calendar_limit:{rep}"),
        title: "A rep's Google account hit Google Calendar's limits".into(),
        detail: format!(
            "{name}'s Google account hit Google Calendar's usage limits (often too many \
             invitations to outside guests), so Google refused their meeting booking. It lifts by \
             itself within a day; other reps can still book, and a colleague can book this one \
             meanwhile. Nothing in the Google Cloud project changes it. The person: \
             {}/settings/people/{rep}/data",
            app_origin.trim_end_matches('/')
        ),
    }
}

/// Raise [`calendar_account_limit_alert`] in the rep's own context (best effort).
async fn alert_calendar_account_limit(
    state: &AppState,
    me: UserId,
    my_name: &str,
    studio: StudioId,
) {
    let now = state.clock.now();
    let a = calendar_account_limit_alert(me, my_name, &state.config.app_origin);
    let raised = with_user(&state.db, me, async |c| {
        notify::alerts::raise_in(c, Some(studio), &a, now).await
    })
    .await;
    if let Err(e) = raised {
        tracing::warn!("the calendar account limit alert was not raised: {e}");
    }
}

/// What the rep reads when Gmail's daily sending limit for their account is reached (round 6,
/// 3.5); the meeting reminder that could not go says it too.
pub const MAIL_LIMIT: &str = "Gmail's daily sending limit for your account is reached; it resets \
     within 24 hours";

/// Gmail's daily or sending limit for the rep's account is reached: nothing went, and trying
/// again in a few minutes will not help (round 6, 3.5: it read as "Gmail did not answer").
fn mail_limit() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "error": "mail_limit",
            "code": "mail_limit",
            "message": format!("{MAIL_LIMIT}."),
        })),
    )
        .into_response()
}

/// The Admin alert for Google Calendar's daily limit (round 5, 3.8): bookings fail until Google
/// resets it. One every 6 hours at most (the alert's own dedupe); no name in it. Only the
/// project's daily limit (`dailyLimitExceeded`): one account's usage limits are their own alert
/// (round 6, 3.4).
pub fn calendar_limit_alert() -> notify::alerts::AdminAlert {
    notify::alerts::AdminAlert {
        kind: notify::alerts::AlertKind::QueueStuck,
        dedupe_key: "calendar_limit".into(),
        title: "Google Calendar's daily limit is reached".into(),
        detail: "Google refused a meeting booking because the portal's Google Calendar limit for \
                 the day is used up, so reps cannot book meetings until Google resets it \
                 (usually by the next day). If this happens often, raise the Calendar API quota \
                 in the Google Cloud project the portal uses."
            .into(),
    }
}

/// Raise [`calendar_limit_alert`] in the rep's own context (best effort: the booking already
/// failed). Raising an alert is the narrow definer function `app.notify_raise_alert`.
async fn alert_calendar_limit(state: &AppState, me: UserId, studio: StudioId) {
    let now = state.clock.now();
    let a = calendar_limit_alert();
    let raised = with_user(&state.db, me, async |c| {
        notify::alerts::raise_in(c, Some(studio), &a, now).await
    })
    .await;
    if let Err(e) = raised {
        tracing::warn!("the calendar limit alert was not raised: {e}");
    }
}

/// Google refused the rep's access token (a `401`: Google dropped it before its time): refresh
/// it once, so the call can be asked again (round 5, 3.7; a 401 means Google did nothing). Only
/// Google refusing the refresh itself (`invalid_grant`) marks the connection "needs reconnect";
/// `Ok(Err(answer))` is the answer to give then, or when Google did not answer.
pub(crate) async fn refresh_after_401(
    state: &AppState,
    ctx: Ctx,
    user: UserId,
) -> Result<Result<String, Response>, ApiError> {
    match refreshed_token(state, ctx, user).await {
        Ok(t) => Ok(Ok(t)),
        Err(GoogleAuthError::Db(e)) => Err(e.into()),
        Err(GoogleAuthError::Unavailable(e)) => {
            tracing::warn!(reason = %e, "google token refresh after a 401 failed");
            Ok(Err(unavailable()))
        }
        Err(e) => Ok(Err(refused(e.code()))),
    }
}

/// How long the portal waits for the Message-ID of a message it just sent.
const SENT_ID_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The `Message-ID` Gmail gave a message just sent (it sets its own), so a bounce that quotes it
/// is known as a bounce of the portal's mail (round 5, 3.6). Best effort: `None` when Gmail does
/// not answer within [`SENT_ID_WAIT`].
pub(crate) async fn sent_message_id(state: &AppState, token: &str, id: &str) -> Option<String> {
    let asked = state.sales.google.mail.message_headers(token, id);
    match tokio::time::timeout(SENT_ID_WAIT, asked).await {
        Ok(Ok(m)) => m
            .rfc_message_id
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty()),
        Ok(Err(e)) => {
            tracing::warn!(reason = %e, "the sent message's Message-ID was not read");
            None
        }
        Err(_) => None,
    }
}

/// Gmail did not answer a send it may have done (round 4, 5.4): the key stays held, so neither a
/// retry nor a second Send mails the lead again before the mailbox check has looked.
const MAY_HAVE_SENT: &str =
    "Gmail didn't answer, so it may have gone. Check the conversation before sending again";

fn may_have_sent() -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(json!({
            "error": "may_have_sent",
            "code": "may_have_sent",
            "message": format!("{MAY_HAVE_SENT}."),
        })),
    )
        .into_response()
}

/// A path id; anything else is `404`.
fn path_id(raw: &str) -> Result<Uuid, ApiError> {
    raw.parse().map_err(|_| ApiError::NotFound)
}

/// Why this person cannot be emailed at all (whoever sends).
pub(crate) fn person_block(p: &PersonRow) -> Option<&'static str> {
    if p.email.as_deref().map(str::trim).unwrap_or("").is_empty() {
        Some("no_email")
    } else if p.do_not_contact || p.email_opt_out {
        Some("opted_out")
    } else if p.email_bounced {
        Some("bounced")
    } else {
        None
    }
}

/// Why the caller's own Google connection cannot send.
fn connection_block(state: &AppState, row: Option<&ConnectionRow>) -> Option<&'static str> {
    if !state.sales.google.is_set_up(&state.config) {
        return Some("not_set_up");
    }
    match row {
        None => Some("not_connected"),
        Some(r) if !r.is_connected() => Some("needs_reconnect"),
        Some(_) => None,
    }
}

/// The rep's side of a merge: who sends, from which address, and their own job title and phone.
pub(crate) struct Sender<'a> {
    pub(crate) name: &'a str,
    /// The connected Google address, else the portal address.
    pub(crate) email: &'a str,
    pub(crate) profile: &'a RepProfile,
}

/// What a template is filled with for `person`: their facts and the sender's. Dates read like
/// "Fri 18 Dec". `zone` is the rep's; the meeting codes are in the lead's zone (their own, else
/// their country's, else the rep's), as the automatic reminder fills them, and outside India the
/// time names its zone ("4:30 am EST").
pub(crate) fn vars_for(
    person: &PersonRow,
    company: Option<&CompanyRow>,
    sender: &Sender<'_>,
    status_label: &str,
    zone: &str,
) -> TemplateVars {
    let theirs = lead_zone(person.time_zone.as_deref(), person.country.as_deref(), zone);
    let meeting = person.meeting_at.map(|at| meeting_parts(at, theirs.name()));
    let some = |s: &Option<String>| {
        s.as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
    };
    TemplateVars {
        first_name: first_name(&person.name),
        last_name: last_name(&person.name),
        full_name: full_name(&person.name),
        designation: some(&person.job_title),
        company: company.map(|c| c.name.clone()),
        company_website: company.and_then(|c| some(&c.website)),
        // The person's own place, else their company's.
        location: some(&person.location).or_else(|| company.and_then(|c| some(&c.location))),
        status: Some(status_label.to_string()),
        follow_up_date: person.follow_up_on.map(day_label),
        meeting_date: meeting.as_ref().map(|m| m.0.clone()),
        meeting_time: meeting.map(|m| m.1),
        meeting_day: person.meeting_at.map(|at| long_day(at, theirs.name())),
        // Filled by the caller, which knows the clock and the booked meeting.
        meeting_when: None,
        meet_link: None,
        rep_name: Some(sender.name.to_string()),
        rep_job_title: sender.profile.job_title.clone(),
        rep_email: Some(sender.email.to_string()).filter(|e| !e.trim().is_empty()),
        rep_phone: sender.profile.phone.as_deref().map(shown_phone),
    }
}

/// "Tuesday, 29 December" in `zone`.
pub(crate) fn long_day(at: DateTime<Utc>, zone: &str) -> String {
    let tz: chrono_tz::Tz = zone.parse().unwrap_or(chrono_tz::Asia::Kolkata);
    at.with_timezone(&tz).format("%A, %-d %B").to_string()
}

/// The merge values of `person` for the rep `me`: reads the status names, the rep's zone, their
/// profile, their name and the address they send from.
async fn merge_vars(
    c: &mut sqlx::PgConnection,
    me: UserId,
    person: &PersonRow,
    company: Option<&CompanyRow>,
    google: Option<&ConnectionRow>,
    now: DateTime<Utc>,
) -> Result<TemplateVars, ApiError> {
    let (portal_email, my_name) = connections::me(c, me).await?;
    let profile = db::sales::settings::rep_get::<RepProfileKey>(c, me).await?;
    let zone = rep_zone(c, me).await?;
    let status = people::status_names(c).await?.label(&person.status);
    let email = google.map_or(portal_email, |g| g.email.clone());
    let mut vars = vars_for(
        person,
        company,
        &Sender {
            name: &my_name,
            email: &email,
            profile: &profile,
        },
        &status,
        &zone,
    );
    let theirs = lead_zone(
        person.time_zone.as_deref(),
        person.country.as_deref(),
        &zone,
    );
    // The booked meeting's time for a lead at a meeting status (round 7, 1.2: the lead's own
    // time could differ from its booking, and the client read the wrong one), else the lead's.
    let booked = meetings::next_booked(c, SalesPersonId(person.id), now).await?;
    if let Some(m) = booked
        .as_ref()
        .filter(|_| person.lane == domain::sales::status::Lane::Meeting.as_str())
    {
        let (date, time) = meeting_parts(m.at, theirs.name());
        vars.meeting_date = Some(date);
        vars.meeting_time = Some(time);
        vars.meeting_day = Some(long_day(m.at, theirs.name()));
    }
    let at = booked
        .as_ref()
        .filter(|_| person.lane == domain::sales::status::Lane::Meeting.as_str())
        .map(|m| m.at)
        .or(person.meeting_at);
    vars.meeting_when = at.map(|at| meeting_when(at, now, theirs));
    vars.meet_link = booked.and_then(|m| m.meet_url);
    Ok(vars)
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailMessageOut {
    pub id: Uuid,
    /// `in` (from the person) or `out`.
    pub direction: String,
    pub from: String,
    pub to: Vec<String>,
    pub at: DateTime<Utc>,
    pub snippet: String,
    pub body_text: String,
    pub has_attachments: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailThreadOut {
    pub id: Uuid,
    pub subject: String,
    pub last_at: DateTime<Utc>,
    /// The thread is in the caller's own mailbox (a reply can go into it).
    pub mine: bool,
    pub messages: Vec<EmailMessageOut>,
}

/// A template filled in for one person.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailTemplateChoice {
    pub id: Uuid,
    pub name: String,
    pub subject: String,
    pub body: String,
    /// Tokens the template uses that the tool does not know (left as written).
    pub unknown_tokens: Vec<String>,
    /// Tokens of the template with no value for this person and no fallback (left as written, so
    /// the rep sees them; the email cannot go until they are filled or given a fallback).
    pub empty_tokens: Vec<String>,
    /// The template an Email next action opens with.
    pub for_follow_ups: bool,
    /// The files that go with it (the brochure PDF on "Brochure"); the rep can take one off
    /// for one email.
    pub files: Vec<EmailTemplateFile>,
    /// Which leads it is for (22 Dec 2026); only the lead's market's and both are offered.
    pub market: domain::sales::market::TemplateMarket,
}

/// A merge code that has no value for this person (or for the rep), in the portal's words.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmptyField {
    /// The code, such as `company`.
    pub code: String,
    /// Its short plain name ("Company").
    pub label: String,
    /// The sentence that says what is empty and how to go on.
    pub message: String,
}

/// The Email tab of a person.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailView {
    pub can_send: bool,
    /// `not_set_up`, `not_connected`, `needs_reconnect`, `no_email`, `opted_out` or `bounced`.
    pub why_not: Option<String>,
    /// The person's name.
    pub name: String,
    /// The person's address.
    pub address: Option<String>,
    pub google: GoogleStatus,
    /// Merge codes with no value for this person: a code in the email that is on this list and
    /// has no fallback stops the send.
    pub empty_fields: Vec<EmptyField>,
    pub threads: Vec<EmailThreadOut>,
    pub templates: Vec<EmailTemplateChoice>,
}

/// `GET /api/sales/email/{person_id}`: the conversation with the person, whether the caller can
/// email them, and the templates filled in for them.
#[utoipa::path(
    get, path = "/api/sales/email/{person_id}", tag = "sales",
    security(("session" = [])),
    params(("person_id" = Uuid, Path)),
    responses((status = 200, body = EmailView), (status = 404))
)]
async fn email_view(
    State(state): State<AppState>,
    user: SalesUser,
    Path(raw): Path<String>,
) -> Result<Json<EmailView>, ApiError> {
    let id = SalesPersonId(path_id(&raw)?);
    let me = user.0.user_id;
    let now = state.clock.now();
    let set_up = state.sales.google.is_set_up(&state.config);
    let view = with_user(&state.db, me, async |c| {
        let Some(person) = people::person(c, id).await? else {
            return Err(ApiError::NotFound);
        };
        let company = match person.company_id {
            Some(co) => people::company(c, SalesCompanyId(co)).await?,
            None => None,
        };
        let row = connections::get(c, me).await?;
        let threads = threads::threads_for(c, id, THREADS_SHOWN).await?;
        let ids: Vec<Uuid> = threads.iter().map(|t| t.id).collect();
        let mut messages = threads::messages_of(c, &ids, MESSAGES_PER_THREAD).await?;
        // Only the lead's market's templates and those for both (22 Dec 2026).
        let lead_market = domain::sales::market::Market::parse(&person.market)
            .unwrap_or(domain::sales::market::Market::India);
        let templates: Vec<_> = templates::list(c, true)
            .await?
            .into_iter()
            .filter(|t| {
                domain::sales::market::TemplateMarket::parse(&t.market)
                    .unwrap_or_default()
                    .offers(lead_market)
            })
            .collect();
        let ids: Vec<Uuid> = templates.iter().map(|t| t.id).collect();
        let mut files = templates::files_of(c, &ids).await?;
        let vars = merge_vars(c, me, &person, company.as_ref(), row.as_ref(), now).await?;
        let why_not = person_block(&person).or_else(|| connection_block(&state, row.as_ref()));
        let google = GoogleStatus {
            state: match &row {
                _ if !set_up => "not_set_up".into(),
                None => "not_connected".into(),
                Some(r) => r.state.clone(),
            },
            email: row.as_ref().map(|r| r.email.clone()),
            checked_at: row.as_ref().and_then(|r| r.checked_at),
        };
        Ok::<_, ApiError>(EmailView {
            can_send: why_not.is_none(),
            why_not: why_not.map(str::to_string),
            name: person.name.clone(),
            address: person.email.clone(),
            google,
            empty_fields: vars
                .empty_codes()
                .into_iter()
                .map(|code| EmptyField {
                    code: code.to_string(),
                    label: field(code).map_or(code, |f| f.label).to_string(),
                    message: empty_message(code),
                })
                .collect(),
            threads: threads
                .into_iter()
                .map(|t| EmailThreadOut {
                    id: t.id,
                    subject: t.subject,
                    last_at: t.last_at,
                    mine: t.rep_id == me.as_uuid(),
                    messages: messages
                        .extract_if(.., |m| m.thread_id == t.id)
                        .map(|m| EmailMessageOut {
                            id: m.id,
                            direction: m.direction,
                            from: m.from_addr,
                            to: m.to_addrs,
                            at: m.at,
                            snippet: m.snippet,
                            body_text: m.body_text,
                            has_attachments: m.has_attachments,
                        })
                        .collect(),
                })
                .collect(),
            templates: templates
                .into_iter()
                .map(|t| {
                    let r = render(&t.subject, &t.body, &vars);
                    EmailTemplateChoice {
                        id: t.id,
                        name: t.name,
                        subject: r.subject,
                        body: r.body,
                        unknown_tokens: r.unknown,
                        empty_tokens: r.empty,
                        for_follow_ups: t.for_follow_ups,
                        files: files
                            .extract_if(.., |f| f.template_id == t.id)
                            .map(EmailTemplateFile::from)
                            .collect(),
                        market: domain::sales::market::TemplateMarket::parse(&t.market)
                            .unwrap_or_default(),
                    }
                })
                .collect(),
        })
    })
    .await?;
    Ok(Json(view))
}

/// The rep's own details for their emails (`{{rep_job_title}}`, `{{rep_phone}}`).
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailProfile {
    /// "Sales lead"; empty or absent clears it.
    #[serde(default)]
    pub job_title: Option<String>,
    /// Any valid number; a number without `+` is read as an Indian one. Answered as "+91 98765
    /// 43210". Empty or absent clears it.
    #[serde(default)]
    pub phone: Option<String>,
}

fn profile_out(p: &RepProfile) -> EmailProfile {
    EmailProfile {
        job_title: p.job_title.clone(),
        phone: p.phone.as_deref().map(shown_phone),
    }
}

/// `GET /api/sales/email/profile`: the signed-in rep's own job title and phone.
#[utoipa::path(
    get, path = "/api/sales/email/profile", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = EmailProfile), (status = 404))
)]
async fn get_profile(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<EmailProfile>, ApiError> {
    let me = user.0.user_id;
    let p = with_user(&state.db, me, async |c| {
        Ok::<_, ApiError>(db::sales::settings::rep_get::<RepProfileKey>(c, me).await?)
    })
    .await?;
    Ok(Json(profile_out(&p)))
}

/// `PUT /api/sales/email/profile`: set the signed-in rep's own job title and phone (never anyone
/// else's). `422`: `invalid_job_title` (one line, up to 100 characters), `invalid_phone` (not a
/// valid phone number).
#[utoipa::path(
    put, path = "/api/sales/email/profile", tag = "sales",
    security(("session" = [])),
    request_body = EmailProfile,
    responses((status = 200, body = EmailProfile), (status = 404), (status = 422))
)]
async fn put_profile(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<EmailProfile>, JsonRejection>,
) -> Result<Json<EmailProfile>, ApiError> {
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let profile = RepProfile {
        job_title: clean_job_title(body.job_title.as_deref())
            .map_err(|e| ApiError::Unprocessable(e.code()))?,
        phone: clean_phone(body.phone.as_deref()).map_err(|e| ApiError::Unprocessable(e.code()))?,
    };
    let me = user.0.user_id;
    let studio = user.0.studio_id;
    with_user(&state.db, me, async |c| {
        db::sales::settings::rep_put::<RepProfileKey>(c, studio, me, &profile).await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(Json(profile_out(&profile)))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailSendBody {
    pub subject: String,
    pub body: String,
    /// A thread of the caller's own (reply in it).
    #[serde(default)]
    pub thread_id: Option<Uuid>,
    /// The template it started from: its files go with the email.
    #[serde(default)]
    pub template_id: Option<Uuid>,
    /// Which of the template's files go (the rep took the others off for this email). Absent:
    /// all of them. Each must be a file of `template_id` (`422 unknown_attachment`).
    #[serde(default)]
    pub attachment_ids: Option<Vec<Uuid>>,
}

/// A sent email.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SentEmail {
    pub id: Uuid,
    pub thread_id: Uuid,
    /// The address it went to.
    pub to: String,
    /// It did the lead's Email next action that was due, which now comes back in two working
    /// days waiting for the reply (audit 23 Dec): the page asks "What next?" (CRM feedback, 14
    /// Dec).
    pub next_action_cleared: bool,
}

/// The `Idempotency-Key` header: `Ok(None)` when absent; a malformed one is `400`.
fn idempotency_key(headers: &HeaderMap) -> Result<Option<String>, ApiError> {
    let Some(v) = headers.get("idempotency-key") else {
        return Ok(None);
    };
    let k = v
        .to_str()
        .map_err(|_| ApiError::BadBody(Some("idempotency_key".into())))?;
    let k = k.trim();
    if k.is_empty() || k.len() > IDEMPOTENCY_KEY_MAX || !k.chars().all(|c| c.is_ascii_graphic()) {
        return Err(ApiError::BadBody(Some("idempotency_key".into())));
    }
    Ok(Some(k.to_string()))
}

/// The answer while Gmail is still taking a large email: `202 {state: "sending", to}`. The send
/// goes on and is recorded (on the timeline, in its thread) once Gmail has it; a failure is
/// written on the timeline too. Another Send to the person meanwhile is `409
/// request_in_progress`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailSending {
    /// `sending`.
    pub state: String,
    /// The address it goes to.
    pub to: String,
}

/// What one send carries.
struct Outgoing {
    subject: String,
    body: String,
    thread: Option<Uuid>,
    /// The template whose files go with it, and which of them (`None`: all).
    template: Option<Uuid>,
    chosen: Option<Vec<Uuid>>,
    /// The timeline line.
    summary: String,
    data: serde_json::Value,
}

/// Checked and reserved: everything a send needs.
struct Ready {
    studio: StudioId,
    to: String,
    from_addr: String,
    from_name: String,
    gmail_thread: Option<String>,
    in_reply_to: Option<String>,
}

enum Before {
    Refuse(&'static str),
    Replay(serde_json::Value),
    InProgress,
    Go(Ready),
}

fn created(answer: serde_json::Value, replay: bool) -> Response {
    let mut res = (StatusCode::CREATED, Json(answer)).into_response();
    if replay {
        res.headers_mut()
            .insert("idempotent-replay", HeaderValue::from_static("true"));
    }
    res
}

/// A send of the rep to the person that began this long ago and never finished (the process
/// stopped mid-send) no longer holds back the next one. Longer than Gmail's upload time.
const SENDING_HOLDS_MINUTES: i64 = 5;
/// The send answers this long before the request's own time limit: `202 sending` then, while
/// the work goes on (review of 17 Dec, item 1).
const SEND_ANSWER_MARGIN_SECS: u64 = 3;

/// How long a send waits for Gmail before answering `202 sending`: the request time limit less a
/// margin, at least a second. The global limit (`REQUEST_TIMEOUT_SECS`) stays the one limit: it
/// and the shutdown grace share the container's 45 s stop budget, which Gmail's 180 s upload
/// could never fit, so the send runs in a tracked task instead (drained on shutdown like the
/// other background sends) and the request only waits for it within its own time.
fn send_deadline(request_timeout_secs: u64) -> std::time::Duration {
    std::time::Duration::from_secs(
        request_timeout_secs
            .saturating_sub(SEND_ANSWER_MARGIN_SECS)
            .max(1),
    )
}

/// The template's files for one email, by their rows: all of them, or the ones `chosen`. `422
/// unknown_attachment` for a chosen file that is not the template's; `files_too_large` past the
/// template's limit. Reads the database only (the bytes come later).
async fn files_of_send(
    c: &mut sqlx::PgConnection,
    template: Option<Uuid>,
    chosen: Option<&[Uuid]>,
) -> Result<Vec<templates::TemplateFileRow>, ApiError> {
    let Some(template) = template else {
        if chosen.is_some_and(|c| !c.is_empty()) {
            return Err(ApiError::Unprocessable("unknown_attachment"));
        }
        return Ok(Vec::new());
    };
    let mut files = templates::files_of(c, &[template]).await?;
    if let Some(chosen) = chosen {
        if chosen.iter().any(|id| !files.iter().any(|f| f.id == *id)) {
            return Err(ApiError::Unprocessable("unknown_attachment"));
        }
        files.retain(|f| chosen.contains(&f.id));
    }
    if files.iter().map(|f| f.bytes).sum::<i64>() > TEMPLATE_MAX_BYTES {
        return Err(ApiError::Unprocessable("files_too_large"));
    }
    Ok(files)
}

/// Send `out` to `person` from the caller's own mailbox, and record it: the message in its
/// thread, a timeline entry, the email Inbox flag cleared. `Idempotency-Key`: the same key
/// sends once and answers the first answer again.
///
/// Order (review of 17 Dec): the person, the connection, a replay and a send still going are
/// checked first; then the files are chosen (the database only); then Gmail is called and the
/// email recorded in a task of its own, so a request that runs out of time never cuts a send in
/// half. Past [`send_deadline`] the answer is `202 sending`.
async fn deliver(
    state: &AppState,
    me: UserId,
    person: SalesPersonId,
    key: Option<String>,
    out: Outgoing,
) -> Result<Response, ApiError> {
    let now = state.clock.now();
    // Without a key, one of our own: a second Send still sees this one going.
    let key = key.unwrap_or_else(|| format!("auto-{}", Uuid::now_v7()));
    let before = with_user(&state.db, me, async |c| {
        let Some(p) = people::person(c, person).await? else {
            return Err(ApiError::NotFound);
        };
        if let Some(code) = person_block(&p) {
            return Ok(Before::Refuse(code));
        }
        // A template for the other market is not this lead's to send (22 Dec 2026), as on
        // WhatsApp.
        if let Some(t) = out.template {
            let lead = domain::sales::market::Market::parse(&p.market)
                .unwrap_or(domain::sales::market::Market::India);
            if templates::get(c, t).await?.is_some_and(|t| {
                !domain::sales::market::TemplateMarket::parse(&t.market)
                    .unwrap_or_default()
                    .offers(lead)
            }) {
                return Err(ApiError::Unprocessable("template_not_for_market"));
            }
        }
        let row = connections::get(c, me).await?;
        if let Some(code) = connection_block(state, row.as_ref()) {
            return Ok(Before::Refuse(code));
        }
        let row = row.expect("checked");
        let (gmail_thread, in_reply_to) = match out.thread {
            Some(t) => {
                let th = threads::thread(c, t).await?.ok_or(ApiError::NotFound)?;
                if th.person_id != person.as_uuid() || th.rep_id != me.as_uuid() {
                    return Err(ApiError::NotFound);
                }
                (Some(th.gmail_thread_id), threads::last_rfc_id(c, t).await?)
            }
            None => (None, None),
        };
        let studio = StudioId(p.studio_id);
        // One send of the rep to the person at a time: two at once wait for each other here.
        threads::lock_sends(c, me, person).await?;
        match threads::reserve_send(c, studio, me, &key, person, now).await? {
            Reservation::New => {}
            Reservation::InProgress => return Ok(Before::InProgress),
            Reservation::Done(a) => return Ok(Before::Replay(a)),
        }
        let since = now - Duration::minutes(SENDING_HOLDS_MINUTES);
        if threads::sending_to(c, me, person, &key, since).await? {
            threads::drop_send(c, me, &key).await?;
            return Ok(Before::InProgress);
        }
        let (_, from_name) = connections::me(c, me).await?;
        Ok(Before::Go(Ready {
            studio,
            to: p.email.clone().unwrap_or_default(),
            from_addr: row.email.clone(),
            from_name,
            gmail_thread,
            in_reply_to,
        }))
    })
    .await?;
    let ready = match before {
        Before::Refuse(code) => return Ok(refused(code)),
        Before::Replay(a) => return Ok(created(a, true)),
        Before::InProgress => return Ok(refused("request_in_progress")),
        Before::Go(r) => r,
    };
    // The files, chosen in the database before a byte is read.
    let files = with_user(&state.db, me, async |c| {
        files_of_send(c, out.template, out.chosen.as_deref()).await
    })
    .await;
    let files = match files {
        Ok(f) => f,
        Err(e) => {
            let _ = with_user(&state.db, me, async |c| {
                threads::drop_send(c, me, &key).await
            })
            .await;
            return Err(e);
        }
    };
    let mut out = out;
    if !files.is_empty() {
        let names: Vec<&str> = files.iter().map(|f| f.file_name.as_str()).collect();
        out.data["files"] = json!(names);
    }
    let to = ready.to.clone();
    let (tx, rx) = tokio::sync::oneshot::channel::<Result<Response, ApiError>>();
    let task = state.clone();
    crate::ops::background().spawn(async move {
        let subject = out.subject.clone();
        let studio = ready.studio;
        let (answer, failed) = send_and_record(&task, me, person, &key, ready, out, files).await;
        // Gmail may have sent it: said on the timeline before the answer, whether or not the rep
        // still waits, so the history never reads "not sent" (round 4, 5.4).
        if failed == Some(Failed::Maybe) {
            note_not_sent(&task, me, person, studio, &subject, None).await;
        }
        if tx.send(answer).is_err()
            && let Some(Failed::Not(why)) = failed
        {
            // Nobody waits for the answer any more (it said "sending"): the rep reads it here.
            note_not_sent(&task, me, person, studio, &subject, Some(why)).await;
        }
    });
    match tokio::time::timeout(send_deadline(state.config.request_timeout_secs), rx).await {
        Ok(Ok(answer)) => answer,
        // The task ended without an answer (it panicked): the key stays held until it ages out.
        Ok(Err(_)) => Ok(unavailable()),
        Err(_) => Ok((
            StatusCode::ACCEPTED,
            Json(EmailSending {
                state: "sending".into(),
                to,
            }),
        )
            .into_response()),
    }
}

/// Why a send did not surely go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failed {
    /// Not sent, for this reason: the key is freed, so the rep can try again.
    Not(&'static str),
    /// Gmail did not answer after the message went to it: it may have gone. The key stays held.
    Maybe,
}

/// Read the files, call Gmail and record the email: the answer, and why it did not surely go.
/// The key is freed on every failure that surely sent nothing, so the rep can try again; a send
/// Gmail may have done keeps it (round 4, 5.4).
async fn send_and_record(
    state: &AppState,
    me: UserId,
    person: SalesPersonId,
    key: &str,
    ready: Ready,
    out: Outgoing,
    files: Vec<templates::TemplateFileRow>,
) -> (Result<Response, ApiError>, Option<Failed>) {
    let release = async || {
        let _ = with_user(&state.db, me, async |c| {
            threads::drop_send(c, me, key).await
        })
        .await;
    };
    let mut attachments = Vec::with_capacity(files.len());
    for f in files {
        let data = if f.bytes > 0 {
            match state
                .storage
                .get_range(&f.object_key, 0, (f.bytes - 1) as u64)
                .await
            {
                Ok(d) => d.to_vec(),
                Err(e) => {
                    release().await;
                    return (Err(e.into()), Some(Failed::Not("a file could not be read")));
                }
            }
        } else {
            Vec::new()
        };
        attachments.push(OutAttachment {
            file_name: f.file_name,
            content_type: f.content_type,
            data,
        });
    }
    let mail = OutMail {
        from_name: ready.from_name.clone(),
        from_addr: ready.from_addr.clone(),
        to: vec![ready.to.clone()],
        subject: out.subject.clone(),
        body_text: out.body.clone(),
        thread_id: ready.gmail_thread.clone(),
        in_reply_to: ready.in_reply_to.clone(),
        attachments,
    };
    // Gmail takes 25 MB in one email, the encoded files included.
    if !mail.attachments.is_empty()
        && providers::gmail::build_rfc822(&mail).len() > MESSAGE_MAX_BYTES
    {
        release().await;
        return (
            Err(ApiError::Unprocessable("files_too_large")),
            Some(Failed::Not(
                "the files are more than Gmail sends in one email",
            )),
        );
    }
    let mut token = match access_token(state, Ctx::User(me), me).await {
        Ok(t) => t,
        Err(GoogleAuthError::Db(e)) => {
            release().await;
            return (
                Err(e.into()),
                Some(Failed::Not("something went wrong on our side")),
            );
        }
        Err(GoogleAuthError::Unavailable(_)) => {
            release().await;
            return (
                Ok(unavailable()),
                Some(Failed::Not("Google did not answer")),
            );
        }
        Err(e) => {
            release().await;
            return (
                Ok(refused(e.code())),
                Some(Failed::Not("Google needs connecting again")),
            );
        }
    };
    let mut sending = state.sales.google.mail.send(&token, &mail).await;
    // A 401: Gmail sent nothing. The token is refreshed once and the mail sent with the new one;
    // only Google refusing the refresh marks the connection (round 5, 3.7).
    if matches!(sending, Err(MailError::Unauthorized)) {
        match refresh_after_401(state, Ctx::User(me), me).await {
            Ok(Ok(t)) => {
                token = t;
                sending = state.sales.google.mail.send(&token, &mail).await;
            }
            Ok(Err(answer)) => {
                release().await;
                return (
                    Ok(answer),
                    Some(Failed::Not("Google needs connecting again")),
                );
            }
            Err(e) => {
                release().await;
                return (
                    Err(e),
                    Some(Failed::Not("something went wrong on our side")),
                );
            }
        }
    }
    let sent = match sending {
        Ok(s) => s,
        // Refused even with a token just refreshed: nothing went, and the connection is left as
        // it is (Google still refreshes it).
        Err(MailError::Unauthorized) => {
            tracing::warn!("gmail refused a newly refreshed token on send");
            release().await;
            return (
                Ok(unavailable()),
                Some(Failed::Not("Gmail refused the account's token")),
            );
        }
        Err(MailError::TooLarge) => {
            release().await;
            return (
                Err(ApiError::Unprocessable("files_too_large")),
                Some(Failed::Not("Gmail refused it as too large")),
            );
        }
        // The account's daily or sending limit: nothing went, and a few minutes will not help
        // (round 6, 3.5). The key is freed.
        Err(e) if e.limit_reached() => {
            tracing::warn!(reason = %e, "email send hit gmail's sending limit");
            release().await;
            return (
                Ok(mail_limit()),
                Some(Failed::Not("Gmail's daily sending limit is reached")),
            );
        }
        // Gmail surely did nothing (no connection, or "too many requests"): free the key.
        Err(e) if e.surely_not_done() => {
            tracing::warn!(reason = %e, "email send failed");
            release().await;
            return (Ok(unavailable()), Some(Failed::Not("Gmail did not answer")));
        }
        // No answer after the message went to Gmail (a timeout, a dropped connection, an
        // outage's 5xx): it may have gone. The key stays held, so neither a retry nor a second
        // Send mails the lead again; the mailbox check finds the Sent copy if it went, and the
        // hold ages out after a few minutes if it did not (round 4, 5.4).
        Err(e @ MailError::Unavailable(_)) => {
            tracing::warn!(reason = %e, "email send got no answer");
            return (Ok(may_have_sent()), Some(Failed::Maybe));
        }
        Err(e) => {
            tracing::warn!(reason = %e, "email send failed");
            release().await;
            return (Ok(unavailable()), Some(Failed::Not("Gmail refused it")));
        }
    };
    // Gmail's own Message-ID for it, so a bounce quoting it counts (round 5, 3.6).
    let rfc_id = sent_message_id(state, &token, &sent.id).await;
    let now = state.clock.now();
    let studio = ready.studio;
    let answer = with_user(&state.db, me, async |c| {
        let thread =
            threads::upsert_thread(c, studio, person, me, &sent.thread_id, &out.subject, now)
                .await?;
        let snippet: String = links::plain_text(&out.body).chars().take(200).collect();
        let inserted = threads::insert_message(
            c,
            studio,
            thread,
            &threads::NewMessage {
                direction: "out",
                gmail_message_id: &sent.id,
                rfc_message_id: rfc_id.as_deref(),
                from_addr: &ready.from_addr,
                to_addrs: std::slice::from_ref(&ready.to),
                at: now,
                snippet: &snippet,
                body_text: &out.body,
                has_attachments: !mail.attachments.is_empty(),
            },
        )
        .await?;
        let mut data = out.data.clone();
        data["thread_id"] = json!(thread);
        let msg = match inserted {
            Some(msg) => {
                timeline::add(
                    c,
                    studio,
                    &NewEntry {
                        person,
                        at: now,
                        actor: Some(me),
                        kind: EntryKind::Email,
                        summary: out.summary.clone(),
                        data,
                        ref_id: Some(msg),
                    },
                )
                .await?;
                msg
            }
            // The mailbox check kept it first (round 2, 5.7): it was sent, so this is a
            // success. Its entry becomes the portal's (who sent it, and the template); the
            // other writes go on.
            None => {
                let msg: Uuid = sqlx::query_scalar(
                    "select id from app.sales_email_messages \
                     where thread_id = $1 and gmail_message_id = $2",
                )
                .bind(thread)
                .bind(&sent.id)
                .fetch_optional(&mut *c)
                .await?
                .ok_or(ApiError::Internal("sent message kept elsewhere"))?;
                let n = sqlx::query(
                    "update app.sales_timeline set actor_id = $2, summary = $3, data = $4 \
                     where ref_id = $1 and kind = 'email'",
                )
                .bind(msg)
                .bind(me.as_uuid())
                .bind(&out.summary)
                .bind(&data)
                .execute(&mut *c)
                .await?
                .rows_affected();
                if n == 0 {
                    timeline::add(
                        c,
                        studio,
                        &NewEntry {
                            person,
                            at: now,
                            actor: Some(me),
                            kind: EntryKind::Email,
                            summary: out.summary.clone(),
                            data,
                            ref_id: Some(msg),
                        },
                    )
                    .await?;
                }
                msg
            }
        };
        inbox::clear(c, person, Channel::Email, now).await?;
        let zone = rep_zone(c, me).await?;
        let today = now
            .with_timezone(
                &zone
                    .parse::<chrono_tz::Tz>()
                    .unwrap_or(chrono_tz::Asia::Kolkata),
            )
            .date_naive();
        // The due Email next action is done: the lead comes back in two working days, waiting
        // for the reply (audit 23 Dec: clearing it lost the lead).
        let cleared = people::move_due_action(
            c,
            studio,
            me,
            person,
            domain::sales::status::FollowUpAction::Email,
            today,
            now,
        )
        .await?;
        let owner = people::person(c, person).await?.and_then(|p| p.owner());
        people::hint_person(c, studio, owner, person).await?;
        let answer = serde_json::to_value(SentEmail {
            id: msg,
            thread_id: thread,
            to: ready.to.clone(),
            next_action_cleared: cleared,
        })
        .map_err(|_| ApiError::Internal("answer"))?;
        threads::finish_send(c, me, key, &answer).await?;
        Ok::<_, ApiError>(answer)
    })
    .await;
    match answer {
        Ok(a) => (Ok(created(a, false)), None),
        // Gmail has it but it was not recorded: the key stays held (a retry must not send it
        // again) until it ages out.
        Err(e) => (Err(e), None),
    }
}

/// A send that did not surely go, said on the timeline, where the rep looks: one they were told
/// is still going that did not go (`why`), or one Gmail may have sent without answering (`None`;
/// round 4, 5.4: it read "Email not sent", and the rep sent it again).
async fn note_not_sent(
    state: &AppState,
    me: UserId,
    person: SalesPersonId,
    studio: StudioId,
    subject: &str,
    why: Option<&'static str>,
) {
    let now = state.clock.now();
    let (summary, data) = match why {
        Some(why) => (
            format!("Email not sent: {subject} ({why})"),
            json!({ "failed": true }),
        ),
        None => (
            format!("Email may not have been sent: {subject} ({MAY_HAVE_SENT})"),
            json!({ "failed": true, "may_have_sent": true }),
        ),
    };
    let noted = with_user(&state.db, me, async |c| {
        timeline::add(
            c,
            studio,
            &NewEntry {
                person,
                at: now,
                actor: Some(me),
                kind: EntryKind::Email,
                summary,
                data,
                ref_id: None,
            },
        )
        .await?;
        let owner = people::person(c, person).await?.and_then(|p| p.owner());
        people::hint_person(c, studio, owner, person).await?;
        Ok::<_, ApiError>(())
    })
    .await;
    if let Err(e) = noted {
        tracing::warn!(reason = %e, "could not note an email that was not sent");
    }
}

/// `422 {"error":"empty_merge_field","field":"company","label":"Company","message":…}`: a code of
/// the email has no value for this person and no fallback. Names the first such code and lists
/// them all in `fields`.
fn empty_merge_field(codes: &[String]) -> Response {
    let first = codes.first().map(String::as_str).unwrap_or("");
    let label = field(first).map_or(first, |f| f.label);
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({
            "error": "empty_merge_field",
            "code": "empty_merge_field",
            "field": first,
            "fields": codes,
            "label": label,
            "message": empty_message(first),
        })),
    )
        .into_response()
}

/// `422 {"error":"invalid_link","message":…}`: a `[words](address)` of the message has no words,
/// no address, or one that is not `http` or `https`.
fn invalid_link(message: String) -> Response {
    (
        StatusCode::UNPROCESSABLE_ENTITY,
        Json(json!({ "error": "invalid_link", "code": "invalid_link", "message": message })),
    )
        .into_response()
}

/// The subject and message filled for `person` as the rep `me` would send them, or the `422` that
/// names the first code with nothing to fill it. A code the tool does not know stays as written
/// (the composer warns about it); only a known code with no value and no fallback stops the send.
async fn fill_for_send(
    state: &AppState,
    me: UserId,
    person: SalesPersonId,
    subject: &str,
    body: &str,
) -> Result<Result<(String, String), Response>, ApiError> {
    let now = state.clock.now();
    let rendered = with_user(&state.db, me, async |c| {
        let Some(p) = people::person(c, person).await? else {
            return Err(ApiError::NotFound);
        };
        let company = match p.company_id {
            Some(co) => people::company(c, SalesCompanyId(co)).await?,
            None => None,
        };
        let row = connections::get(c, me).await?;
        let vars = merge_vars(c, me, &p, company.as_ref(), row.as_ref(), now).await?;
        Ok::<_, ApiError>(render(subject, body, &vars))
    })
    .await?;
    if !rendered.empty.is_empty() {
        return Ok(Err(empty_merge_field(&rendered.empty)));
    }
    Ok(Ok((rendered.subject.trim().to_string(), rendered.body)))
}

/// `POST /api/sales/email/{person_id}/send`: send from the caller's own Google mailbox, with the
/// files of the template it started from (all, or the `attachment_ids` kept). `202 {state:
/// "sending"}` when Gmail is still taking it as the request's time runs out (it is recorded
/// once Gmail has it).
/// `409 {code}`: `not_set_up`, `not_connected`, `needs_reconnect`, `no_email`, `opted_out`,
/// `bounced`, `request_in_progress` (this key, or another send to the person, still going).
/// `422`: `invalid_subject`, `invalid_body`, `unknown_attachment`, `files_too_large`,
/// `empty_merge_field` (a code with no value for this person and no fallback; `field`, `label`
/// and `message` say which), `invalid_link` (a `[words](address)` of the message without words
/// or without a full `http`/`https` address; `message` says which), `template_not_for_market`
/// (`template_id` is a template for the other market than the lead's).
#[utoipa::path(
    post, path = "/api/sales/email/{person_id}/send", tag = "sales",
    security(("session" = [])),
    params(("person_id" = Uuid, Path), ("Idempotency-Key" = Option<String>, Header)),
    request_body = EmailSendBody,
    responses(
        (status = 201, body = SentEmail),
        (status = 202, body = EmailSending),
        (status = 404), (status = 409), (status = 422), (status = 503)
    )
)]
async fn send_email(
    State(state): State<AppState>,
    user: SalesUser,
    Path(raw): Path<String>,
    headers: HeaderMap,
    body: Result<Json<EmailSendBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let person = SalesPersonId(path_id(&raw)?);
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let key = idempotency_key(&headers)?;
    let subject = body.subject.trim().to_string();
    if subject.is_empty() || subject.chars().count() > SUBJECT_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_subject"));
    }
    if body.body.trim().is_empty() || body.body.chars().count() > BODY_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_body"));
    }
    // The codes are filled again for the person at the moment of sending, so a code typed by hand
    // works, and a code with nothing to fill it (no value, no fallback) stops the send, whatever
    // the screen said. Any failure of this check is a failure to send: nothing goes out.
    let me = user.0.user_id;
    let (subject, text) = match fill_for_send(&state, me, person, &subject, &body.body).await? {
        Ok(filled) => filled,
        Err(refusal) => return Ok(refusal),
    };
    if subject.is_empty() || subject.chars().count() > SUBJECT_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_subject"));
    }
    if text.trim().is_empty() || text.chars().count() > BODY_MAX_CHARS {
        return Err(ApiError::Unprocessable("invalid_body"));
    }
    // The links are checked as they will go out, merge codes in their addresses filled.
    if let Some(message) = links::problem(&text) {
        return Ok(invalid_link(message));
    }
    let summary = format!("Email sent: {subject}");
    deliver(
        &state,
        me,
        person,
        key,
        Outgoing {
            subject,
            body: text,
            thread: body.thread_id,
            template: body.template_id,
            chosen: body.attachment_ids,
            summary,
            data: json!({ "direction": "out", "template_id": body.template_id }),
        },
    )
    .await
}

// ---------------------------------------------------------------------------------------------
// Templates (sales.settings)
// ---------------------------------------------------------------------------------------------

/// One file of a template.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailTemplateFile {
    pub id: Uuid,
    pub file_name: String,
    pub content_type: String,
    pub bytes: i64,
}

impl From<templates::TemplateFileRow> for EmailTemplateFile {
    fn from(f: templates::TemplateFileRow) -> Self {
        EmailTemplateFile {
            id: f.id,
            file_name: f.file_name,
            content_type: f.content_type,
            bytes: f.bytes,
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailTemplateOut {
    pub id: Uuid,
    pub name: String,
    pub subject: String,
    pub body: String,
    /// The template an Email next action opens with (CRM feedback, 14 Dec).
    pub for_follow_ups: bool,
    pub active: bool,
    /// Its files, in the order they were added (17 Dec: the brochure is the "Brochure"
    /// template's PDF).
    pub files: Vec<EmailTemplateFile>,
    /// India, International or both (22 Dec 2026).
    pub market: domain::sales::market::TemplateMarket,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailTemplateIn {
    /// Absent: a new template.
    #[serde(default)]
    pub id: Option<Uuid>,
    pub name: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub body: String,
    #[serde(default = "yes")]
    pub active: bool,
    /// Ticking it unticks any other.
    #[serde(default)]
    pub for_follow_ups: bool,
    /// India, International or both (the default).
    #[serde(default)]
    pub market: domain::sales::market::TemplateMarket,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailTemplatesBody {
    pub templates: Vec<EmailTemplateIn>,
}

async fn templates_out(c: &mut sqlx::PgConnection) -> Result<Vec<EmailTemplateOut>, ApiError> {
    let rows = templates::list(c, false).await?;
    let ids: Vec<Uuid> = rows.iter().map(|t| t.id).collect();
    let mut files = templates::files_of(c, &ids).await?;
    Ok(rows
        .into_iter()
        .map(|t| EmailTemplateOut {
            files: files
                .extract_if(.., |f| f.template_id == t.id)
                .map(EmailTemplateFile::from)
                .collect(),
            id: t.id,
            name: t.name,
            subject: t.subject,
            body: t.body,
            for_follow_ups: t.for_follow_ups,
            active: t.active,
            market: domain::sales::market::TemplateMarket::parse(&t.market).unwrap_or_default(),
        })
        .collect())
}

/// One template as [`templates_out`] gives it.
async fn template_out(c: &mut sqlx::PgConnection, id: Uuid) -> Result<EmailTemplateOut, ApiError> {
    templates_out(c)
        .await?
        .into_iter()
        .find(|t| t.id == id)
        .ok_or(ApiError::NotFound)
}

/// `GET /api/sales/email/templates` (`sales.settings`): every template, active or not.
#[utoipa::path(
    get, path = "/api/sales/email/templates", tag = "sales",
    security(("session" = [])),
    responses((status = 200, body = Vec<EmailTemplateOut>), (status = 404))
)]
async fn list_templates(
    State(state): State<AppState>,
    user: SalesUser,
) -> Result<Json<Vec<EmailTemplateOut>>, ApiError> {
    user.require(Cap::SalesSettings)?;
    let me = user.0.user_id;
    Ok(Json(
        with_user(&state.db, me, async |c| templates_out(c).await).await?,
    ))
}

/// `PUT /api/sales/email/templates {templates}` (`sales.settings`): create (no `id`) or change
/// each template; answers every template. A template is never deleted, only made inactive.
/// Its files are added and removed on their own (`/files`).
#[utoipa::path(
    put, path = "/api/sales/email/templates", tag = "sales",
    security(("session" = [])),
    request_body = EmailTemplatesBody,
    responses(
        (status = 200, body = Vec<EmailTemplateOut>),
        (status = 404),
        (status = 409),
        (status = 422, description = "too_many_templates | invalid_template | template_in_use (a meeting reminders' template narrowed to one market; `setting` says which)")
    )
)]
async fn save_templates(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<EmailTemplatesBody>, JsonRejection>,
) -> Result<Json<Vec<EmailTemplateOut>>, super::people::Fail> {
    user.require(Cap::SalesSettings)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.templates.len() > 50 {
        return Err(ApiError::Unprocessable("too_many_templates").into());
    }
    for t in &body.templates {
        let name = t.name.trim();
        if name.is_empty()
            || name.chars().count() > 120
            || t.subject.chars().count() > SUBJECT_MAX_CHARS
            || t.body.chars().count() > BODY_MAX_CHARS
        {
            return Err(ApiError::Unprocessable("invalid_template").into());
        }
    }
    let me = user.0.user_id;
    let now = state.clock.now();
    let studio = user.0.studio_id;
    let out = with_user(&state.db, me, async |c| {
        // The meeting reminders' email templates go to every lead: they stay for both markets
        // (22 Dec 2026).
        let schedule =
            db::sales::settings::get::<domain::sales::reminders::ScheduleKey>(c, studio).await?;
        let all = templates::list(c, false).await?;
        let usual = all
            .iter()
            .find(|t| t.name == domain::sales::reminders::EMAIL_TEMPLATE_NAME)
            .map(|t| t.id);
        // In use: a reminder that is on and goes by email.
        let in_use: Vec<Uuid> = schedule
            .reminders
            .iter()
            .filter(|r| r.on && r.email)
            .filter_map(|r| r.email_template_id.or(usual))
            .collect();
        for t in &body.templates {
            let Some(id) = t.id else { continue };
            if t.market == domain::sales::market::TemplateMarket::Both || !in_use.contains(&id) {
                continue;
            }
            if all
                .iter()
                .find(|x| x.id == id)
                .is_some_and(|x| x.market != t.market.as_str())
            {
                return Err(super::markets::template_in_use("meeting_reminders"));
            }
        }
        for t in &body.templates {
            let saved = templates::save(
                c,
                studio,
                &templates::TemplateInput {
                    id: t.id,
                    name: t.name.trim(),
                    subject: t.subject.trim(),
                    body: &t.body,
                    active: t.active,
                    for_follow_ups: t.for_follow_ups,
                    market: t.market.as_str(),
                },
                now,
            )
            .await;
            match saved {
                Ok(Some(_)) => {}
                Ok(None) => return Err(ApiError::NotFound.into()),
                Err(e) if is_unique(&e) => return Err(ApiError::Conflict("name_taken").into()),
                Err(e) => return Err(e.into()),
            }
        }
        Ok(templates_out(c).await?)
    })
    .await?;
    Ok(Json(out))
}

fn is_unique(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("23505"))
}

#[derive(Deserialize)]
struct FileQuery {
    file_name: Option<String>,
}

fn too_large(code: &str) -> Response {
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        Json(json!({ "error": code, "code": code })),
    )
        .into_response()
}

/// `POST /api/sales/email/templates/{id}/files?file_name=…` (`sales.settings`): the body is the
/// file. Added to the template's files; answers the template. A PDF, an office document (Word,
/// Excel, PowerPoint) or a picture, known by its name and its first bytes (`422
/// unsupported_file`); at most 15 MB (`413 too_large`), 10 files (`422 too_many_files`) and
/// 17 MB together (`413 files_too_large`): Gmail sends 25 MB at most, a third more once encoded.
#[utoipa::path(
    post, path = "/api/sales/email/templates/{id}/files", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path), ("file_name" = Option<String>, Query)),
    request_body(content = Vec<u8>, content_type = "application/octet-stream"),
    responses((status = 200, body = EmailTemplateOut), (status = 404), (status = 413), (status = 422))
)]
async fn upload_file(
    State(state): State<AppState>,
    user: SalesUser,
    Path(raw): Path<String>,
    Query(q): Query<FileQuery>,
    body: Result<axum::body::Bytes, axum::extract::rejection::BytesRejection>,
) -> Result<Response, ApiError> {
    user.require(Cap::SalesSettings)?;
    let id = path_id(&raw)?;
    let me = user.0.user_id;
    let exists = with_user(&state.db, me, async |c| templates::get(c, id).await).await?;
    if exists.is_none() {
        return Err(ApiError::NotFound);
    }
    let Ok(bytes) = body else {
        return Ok(too_large("too_large"));
    };
    if bytes.len() > FILE_MAX_BYTES {
        return Ok(too_large("too_large"));
    }
    let name = clean_name(q.file_name.as_deref().unwrap_or(""));
    let Some(content_type) = content_type_of(&name, &bytes) else {
        return Err(ApiError::Unprocessable("unsupported_file"));
    };
    let now = state.clock.now();
    let studio = user.0.studio_id;
    enum Added {
        Template(Box<EmailTemplateOut>),
        TooMany,
        TooLarge,
    }
    let out = with_user(&state.db, me, async |c| {
        // The limits are checked with the template held: two uploads at once take turns
        // (review of 17 Dec).
        if !templates::lock(c, id).await? {
            return Err(ApiError::NotFound);
        }
        let existing = templates::files_of(c, &[id]).await?;
        if existing.len() >= TEMPLATE_MAX_FILES {
            return Ok(Added::TooMany);
        }
        if existing.iter().map(|f| f.bytes).sum::<i64>() + bytes.len() as i64 > TEMPLATE_MAX_BYTES {
            return Ok(Added::TooLarge);
        }
        let row = attachments::create(
            c,
            &attachments::NewAttachment {
                studio,
                kind: AttachmentKind::TemplateFile,
                file_name: name.clone(),
                content_type: content_type.into(),
                bytes: bytes.len() as i64,
                person: None,
                ref_id: Some(id),
                created_by: Some(me),
            },
        )
        .await?;
        put_bytes(&state, &row.object_key, &bytes, content_type).await?;
        templates::add_file(c, studio, id, row.id, now).await?;
        templates::touch(c, id, now).await?;
        Ok(Added::Template(Box::new(template_out(c, id).await?)))
    })
    .await?;
    match out {
        Added::Template(t) => Ok(Json(*t).into_response()),
        Added::TooMany => Err(ApiError::Unprocessable("too_many_files")),
        Added::TooLarge => Ok(too_large("files_too_large")),
    }
}

/// `DELETE /api/sales/email/templates/{id}/files/{file_id}` (`sales.settings`): take a file off
/// the template (and delete it, unless another template still has it); answers the template.
#[utoipa::path(
    delete, path = "/api/sales/email/templates/{id}/files/{file_id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path), ("file_id" = Uuid, Path)),
    responses((status = 200, body = EmailTemplateOut), (status = 404))
)]
async fn remove_file(
    State(state): State<AppState>,
    user: SalesUser,
    Path((raw, raw_file)): Path<(String, String)>,
) -> Result<Json<EmailTemplateOut>, ApiError> {
    user.require(Cap::SalesSettings)?;
    let id = path_id(&raw)?;
    let file = path_id(&raw_file)?;
    let me = user.0.user_id;
    let now = state.clock.now();
    let (out, gone) = with_user(&state.db, me, async |c| {
        if !templates::remove_file(c, id, file).await? {
            return Err(ApiError::NotFound);
        }
        let gone = if templates::file_in_use(c, file).await? {
            None
        } else {
            attachments::delete(c, file).await?.map(|a| a.object_key)
        };
        templates::touch(c, id, now).await?;
        Ok::<_, ApiError>((template_out(c, id).await?, gone))
    })
    .await?;
    if let Some(key) = gone
        && let Err(e) = state.storage.delete(&key).await
    {
        tracing::warn!(reason = %e, "a removed template file stays in storage");
    }
    Ok(Json(out))
}

/// `GET /api/sales/email/templates/{id}/files/{file_id}`: open one file of a template (any sales
/// user: the composer shows what will go). A short-lived link to the file.
#[utoipa::path(
    get, path = "/api/sales/email/templates/{id}/files/{file_id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path), ("file_id" = Uuid, Path)),
    responses((status = 307, description = "To the file"), (status = 404))
)]
async fn open_file(
    State(state): State<AppState>,
    user: SalesUser,
    Path((raw, raw_file)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let id = path_id(&raw)?;
    let file = path_id(&raw_file)?;
    let me = user.0.user_id;
    let f = with_user(&state.db, me, async |c| templates::files_of(c, &[id]).await)
        .await?
        .into_iter()
        .find(|f| f.id == file)
        .ok_or(ApiError::NotFound)?;
    let inline = f.content_type == "application/pdf" || f.content_type.starts_with("image/");
    let disposition = if inline {
        Disposition::Inline
    } else {
        Disposition::Attachment {
            ascii: f.file_name.clone(),
            utf8: f.file_name.clone(),
        }
    };
    let signed = state
        .storage
        .presign_get(
            &f.object_key,
            std::time::Duration::from_secs(300),
            state.clock.now(),
            &f.content_type,
            disposition,
        )
        .await?;
    Ok(Redirect::temporary(&signed.url).into_response())
}

/// Write `bytes` to `key` through a private temporary file (the store uploads files).
async fn put_bytes(
    state: &AppState,
    key: &str,
    bytes: &[u8],
    content_type: &str,
) -> Result<(), ApiError> {
    let path = std::env::temp_dir().join(format!("xp-sales-{}.bin", Uuid::now_v7()));
    tokio::fs::write(&path, bytes)
        .await
        .map_err(|_| ApiError::Internal("template file temp file"))?;
    let put = state.storage.put_file(key, &path, content_type).await;
    let _ = tokio::fs::remove_file(&path).await;
    put.map_err(ApiError::from)
}

// ---------------------------------------------------------------------------------------------
// Meetings
// ---------------------------------------------------------------------------------------------

const MEETING_MIN_MINUTES: i32 = 5;
const MEETING_MAX_MINUTES: i32 = 480;
const TEAM_MAX: usize = 10;
const REMARKS_MAX_CHARS: usize = 1000;

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MeetingBookBody {
    pub person_id: Uuid,
    /// The instant it starts.
    pub at: DateTime<Utc>,
    /// Length in minutes (the screen offers 30, 45 and 60).
    pub minutes: i32,
    /// Sales colleagues who join.
    #[serde(default)]
    pub team_user_ids: Vec<Uuid>,
    /// Kept for older screens: the person is always invited (23 Dec), so only `true` is
    /// accepted; `false` is refused (422 `client_must_be_invited`).
    #[serde(default)]
    pub invite_person: Option<bool>,
    /// The client's email, when the lead has none (or it bounced), or the rep's correction of the
    /// one on file (with `update_email`): checked, saved to the lead as an edit of its email (a
    /// history entry says so), and invited, in the same request.
    #[serde(default)]
    pub email: Option<String>,
    /// `email` replaces the lead's own address (the rep corrected it in the booking window).
    /// Without it, an `email` that differs from the one on file is refused (`409 has_email`).
    #[serde(default)]
    pub update_email: bool,
    /// Extra guests by address (anyone, not only the client and the team): checked, each once,
    /// never the organizer; at most 20 (`422 invalid_guest`, `422 too_many_guests`).
    #[serde(default)]
    pub guests: Vec<String>,
    #[serde(default)]
    pub remarks: Option<String>,
}

/// Move a meeting, change who is invited, or both. A field left out keeps what the meeting has.
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MeetingMoveBody {
    #[serde(default)]
    pub at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub minutes: Option<i32>,
    /// The sales colleagues invited, in place of those on it now.
    #[serde(default)]
    pub team_user_ids: Option<Vec<Uuid>>,
    /// The extra guests' addresses, in place of those on it now (`[]` removes them all).
    #[serde(default)]
    pub guests: Option<Vec<String>>,
    /// The client's address, corrected: invited in place of the old one and saved to the lead
    /// (as Book's `email`; `update_email` when the lead has another address on file).
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub update_email: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MeetingOut {
    pub id: Uuid,
    pub person_id: Uuid,
    pub rep_id: Uuid,
    pub at: DateTime<Utc>,
    pub minutes: i32,
    pub meet_url: Option<String>,
    /// `booked` or `cancelled`.
    pub state: String,
    /// Google confirmed the booking. A booked meeting that is not confirmed is a reservation
    /// whose answer from Google never came: no reminders, no Move; Book again or cancel it
    /// (round 3, 5.2).
    pub confirmed: bool,
    /// After a move only: whether Google sent the guests the new time (`false`: the event was
    /// gone from the calendar, so nobody was told). Absent otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitation_sent: Option<bool>,
    /// The invited addresses, as sent to Google.
    pub attendees: Vec<String>,
    /// Who the invitation went to, named: the client, the rep (organizer) and the colleagues.
    pub guests: Vec<MeetingGuest>,
    /// The caller can move or cancel it: it is on their calendar, or they booked it for that rep.
    pub mine: bool,
    /// On the caller's own calendar (they are its organizer).
    pub on_my_calendar: bool,
    /// After a booking only: the lead's rep, when their Google is not connected, so the event was
    /// made on the caller's calendar instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner_not_connected: Option<String>,
    /// The rep's zone, in which the copy text is written.
    pub rep_time_zone: String,
    /// Ready to paste into WhatsApp.
    pub copy_text: String,
    /// The reminders the lead will get, soonest first (those still to go).
    pub reminders: Vec<MeetingReminderOut>,
    /// In the list only: the event was changed or cancelled in Google Calendar itself, so Google
    /// and the portal disagree (30 Dec: two meetings moved there from 2 AM to 2 PM still read
    /// 2 AM here). Absent when they agree, or when Google could not be asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub google_change: Option<MeetingGoogleChange>,
}

/// What Google Calendar has for a meeting, when it is not what the portal has.
#[derive(Debug, Serialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct MeetingGoogleChange {
    /// Cancelled or deleted in Google (`at` and `minutes` are then absent).
    pub cancelled: bool,
    /// When it starts in Google.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<DateTime<Utc>>,
    /// Its length in Google, in minutes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minutes: Option<i32>,
}

/// Take what Google Calendar has for a meeting (`POST /api/sales/meetings/{id}/from-google`).
#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MeetingFromGoogleBody {
    /// `time`: the time and length Google has; `cancelled`: it was cancelled there.
    pub take: FromGoogleTake,
}

#[derive(Debug, Clone, Copy, Deserialize, utoipa::ToSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FromGoogleTake {
    Time,
    Cancelled,
}

/// One guest of a meeting.
#[derive(Debug, Serialize, utoipa::ToSchema, PartialEq, Eq)]
pub struct MeetingGuest {
    pub name: String,
    pub email: Option<String>,
    /// `client`, `organizer` (the rep whose calendar holds it), `team` (a sales colleague) or
    /// `guest` (an extra address the rep added; its name is the address).
    pub role: String,
}

/// The sales rep with this address, if any.
fn rep_with<'a>(reps: &'a [RepRef], address: &str) -> Option<&'a RepRef> {
    reps.iter().find(|r| {
        r.email
            .as_deref()
            .is_some_and(|x| x.eq_ignore_ascii_case(address))
    })
}

/// A meeting's kept addresses, by who they are ([`Invited::split`]).
fn invited_of(attendees: &[String], reps: &[RepRef]) -> Invited {
    Invited::split(attendees, |a| rep_with(reps, a).is_some())
}

/// The guests of a meeting: the organizer first (29 Dec), then the client, the colleagues and the
/// extra guests. The first address is the client's unless it is a colleague's; any other address that
/// is not a sales colleague's is an extra guest (never shown as the client).
fn guests_of(
    attendees: &[String],
    person: &PersonRow,
    reps: &[RepRef],
    organizer: Uuid,
) -> Vec<MeetingGuest> {
    let inv = invited_of(attendees, reps);
    let client = inv.client.map(|a| MeetingGuest {
        name: person.name.clone(),
        email: Some(a),
        role: "client".into(),
    });
    let organizer_guest = reps
        .iter()
        .find(|r| r.user_id.as_uuid() == organizer)
        .map(|r| MeetingGuest {
            name: r.name.clone(),
            email: r.email.clone(),
            role: "organizer".into(),
        });
    let team = inv
        .team
        .into_iter()
        .filter_map(|a| match rep_with(reps, &a) {
            Some(r) if r.user_id.as_uuid() == organizer => None,
            Some(r) => Some(MeetingGuest {
                name: r.name.clone(),
                email: Some(a),
                role: "team".into(),
            }),
            None => None,
        });
    let extras = inv.extras.into_iter().map(|a| MeetingGuest {
        name: a.clone(),
        email: Some(a),
        role: "guest".into(),
    });
    organizer_guest
        .into_iter()
        .chain(client)
        .chain(team)
        .chain(extras)
        .collect()
}

/// The guests of a moved (or re-invited) meeting: the client's address as it is now (`client`)
/// in place of the old one (changed, or bounced and replaced), first; the colleagues and the
/// extra guests as they were, unless new ones are given. With no client address to invite now,
/// the old one stays.
fn guests_after_move(
    before: &[String],
    client: Option<&str>,
    reps: &[RepRef],
    team: Option<Vec<String>>,
    extras: Option<Vec<String>>,
    organizer: &[String],
) -> Vec<String> {
    let mut inv = invited_of(before, reps);
    if let Some(c) = client {
        inv.client = Some(c.to_string());
    }
    if let Some(t) = team {
        inv.team = t;
    }
    if let Some(x) = extras {
        inv.extras = x;
    }
    inv.addresses(organizer)
}

/// The colleagues' addresses for these ids: sales reps of the studio, without the organizer; `422 unknown_team_member` for anyone else, or for more than [`TEAM_MAX`].
fn team_addresses(ids: &[Uuid], reps: &[RepRef], me: UserId) -> Result<Vec<String>, ApiError> {
    if ids.len() > TEAM_MAX {
        return Err(ApiError::Unprocessable("unknown_team_member"));
    }
    let mut out: Vec<String> = Vec::new();
    for id in ids {
        if *id == me.as_uuid() {
            continue;
        }
        let Some(rep) = reps.iter().find(|r| r.user_id.as_uuid() == *id) else {
            return Err(ApiError::Unprocessable("unknown_team_member"));
        };
        if let Some(e) = &rep.email
            && !out.iter().any(|a| a.eq_ignore_ascii_case(e))
        {
            out.push(e.clone());
        }
    }
    Ok(out)
}

/// The organizer's own addresses (their portal address and the Google account the calendar is
/// on): never sent an invitation of their own.
fn organizer_addresses(reps: &[RepRef], me: UserId, google: Option<&str>) -> Vec<String> {
    reps.iter()
        .filter(|r| r.user_id == me)
        .filter_map(|r| r.email.clone())
        .chain(google.map(str::to_string))
        .collect()
}

/// The extra guests of a request, checked (`422 invalid_guest`, `422 too_many_guests`).
fn extras_of(raw: &[String]) -> Result<Vec<String>, ApiError> {
    clean_extras(raw).map_err(|e| ApiError::Unprocessable(e.code()))
}

/// The client's address typed in a request, checked (`422 invalid_email`).
fn typed_email(raw: Option<&str>) -> Result<Option<String>, ApiError> {
    match raw {
        None => Ok(None),
        Some(raw) => match domain::sales::crm::record::clean_email(raw) {
            Ok(Some(e)) => Ok(Some(e)),
            _ => Err(ApiError::Unprocessable("invalid_email")),
        },
    }
}

/// The address typed in the booking window (or Edit guests) saved as the lead's email: the same
/// edit as the lead page's (it counts as typed by hand, and a new address is no longer bounced),
/// and an entry on the lead's history when the address changed (the owner, 27 Dec).
async fn save_client_email(
    c: &mut sqlx::PgConnection,
    user: &SalesUser,
    person_id: SalesPersonId,
    email: &str,
    meeting: Uuid,
    now: DateTime<Utc>,
) -> Result<(), ApiError> {
    let before = people::person(c, person_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    db::sales::crm::write::patch_person(
        c,
        &super::people::actor_of(&user.0),
        person_id,
        before.updated_at,
        &db::sales::crm::write::PersonPatch {
            email: Some(Some(email.to_string())),
            ..Default::default()
        },
        now,
    )
    .await
    .map_err(|e| match e {
        db::sales::crm::write::PatchError::NotFound => ApiError::NotFound,
        db::sales::crm::write::PatchError::Db(e) => e.into(),
        other => {
            tracing::warn!(reason = %other, "saving the meeting's client email failed");
            ApiError::Unprocessable("invalid_email")
        }
    })?;
    let old = before
        .email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty());
    if old.is_some_and(|o| o.eq_ignore_ascii_case(email)) {
        return Ok(());
    }
    let summary = match old {
        Some(o) => format!("Email changed from {o} to {email} for the meeting invite"),
        None => format!("Email added for the meeting invite: {email}"),
    };
    timeline::add(
        c,
        StudioId(before.studio_id),
        &NewEntry {
            person: person_id,
            at: now,
            actor: Some(user.0.user_id),
            kind: EntryKind::Change,
            summary,
            data: json!({ "field": "email", "from": old, "to": email, "meeting_id": meeting }),
            ref_id: Some(meeting),
        },
    )
    .await?;
    Ok(())
}

/// The lead's address to invite: none when it is blank or has bounced (D, 23 Dec: missing).
fn invitable_email(p: &PersonRow) -> Option<String> {
    p.email
        .as_deref()
        .map(str::trim)
        .filter(|e| !e.is_empty() && !p.email_bounced)
        .map(str::to_lowercase)
}

/// One reminder still to go.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MeetingReminderOut {
    pub id: Uuid,
    pub at: DateTime<Utc>,
    /// `whatsapp` or `email`.
    pub channel: String,
    /// "3 days before, at 10:00".
    pub label: String,
}

/// The reminders still to go, of one meeting.
fn to_go(rows: &[ReminderRow], meeting: Uuid) -> Vec<MeetingReminderOut> {
    rows.iter()
        .filter(|r| r.meeting_id == meeting && r.state == "pending")
        .map(|r| MeetingReminderOut {
            id: r.id,
            at: r.due_at,
            channel: r.channel.clone(),
            label: r.label.clone(),
        })
        .collect()
}

/// A sales colleague who can join a meeting.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MeetingTeamMember {
    pub id: Uuid,
    pub name: String,
    /// The address their invitation goes to (none: they cannot be invited).
    pub email: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MeetingList {
    /// The lead's own zone (IANA), by Today's rule: the stored zone, else the area code of a US,
    /// Canadian or Australian number, else the country's (the lead's or its number's) main zone.
    pub person_time_zone: Option<String>,
    /// The lead's name, for the booking window's guest list.
    pub person_name: String,
    /// The lead's address the invitation goes to; none when it is missing or bounced (the
    /// booking window then asks for it).
    pub person_email: Option<String>,
    /// The lead asked not to be contacted, or not to be emailed: no invitation can go, so the
    /// booking window says so before Book (and booking is refused, `409 opted_out`).
    pub person_opted_out: bool,
    pub meetings: Vec<MeetingOut>,
    /// Colleagues who can be invited (the sales team, without the caller).
    pub team: Vec<MeetingTeamMember>,
    /// Who organizes what the caller books: the caller, or the lead's rep when the caller sees
    /// everyone's leads and that rep's Google is connected. Their name, and the address the
    /// calendar is on (their connected Google account, else their portal address).
    pub organizer: MeetingTeamMember,
    /// What the caller books goes on the organizer's calendar, not their own (so they need no
    /// Google connection of their own).
    pub for_rep: bool,
}

#[derive(Deserialize)]
struct MeetingQuery {
    person_id: Option<String>,
    /// `1` (or `true`): read the coming meetings back from Google ([`list_meetings`]).
    recheck: Option<String>,
}

/// The rep's own zone ("day.rep" setting).
async fn rep_zone(c: &mut sqlx::PgConnection, rep: UserId) -> Result<String, sqlx::Error> {
    Ok(db::sales::settings::rep_get::<RepDayKey>(c, rep)
        .await?
        .time_zone)
}

#[allow(clippy::too_many_arguments)]
fn meeting_out(
    m: MeetingRow,
    me: UserId,
    person: &PersonRow,
    rep_name: &str,
    rep_tz: &str,
    reminders: &[ReminderRow],
    reps: &[RepRef],
    see_all: bool,
) -> MeetingOut {
    let mine = may_change(&m, me, see_all);
    let copy_text = copy_text(
        first_name(&person.name).as_deref(),
        m.at,
        rep_tz,
        person.time_zone.as_deref(),
        m.meet_url.as_deref(),
        rep_name,
    );
    let attendees: Vec<String> = serde_json::from_value(m.attendees).unwrap_or_default();
    MeetingOut {
        id: m.id,
        person_id: m.person_id,
        rep_id: m.rep_id,
        at: m.at,
        minutes: m.minutes,
        meet_url: m.meet_url,
        state: m.state,
        confirmed: m.confirmed_at.is_some(),
        invitation_sent: None,
        guests: guests_of(&attendees, person, reps, m.rep_id),
        attendees,
        mine,
        on_my_calendar: m.rep_id == me.as_uuid(),
        owner_not_connected: None,
        rep_time_zone: rep_tz.to_string(),
        copy_text,
        reminders: to_go(reminders, m.id),
        google_change: None,
    }
}

/// The event as Google Calendar has it now.
#[derive(Debug, Clone, PartialEq, Eq)]
enum GoogleSide {
    Live {
        start: Option<DateTime<Utc>>,
        end: Option<DateTime<Utc>>,
    },
    /// Google holds it as cancelled (deleted there): the event is on this calendar.
    Cancelled,
    /// Not on the holder's calendar now (`404`, `410`): deleted there, or the holder has since
    /// connected another Google account, whose calendar never had it.
    Missing,
}

/// What Google has that the portal has not.
#[derive(Debug, Clone, PartialEq, Eq)]
enum GoogleSays {
    Moved { at: DateTime<Utc>, minutes: i32 },
    Cancelled,
}

impl GoogleSays {
    fn out(&self) -> MeetingGoogleChange {
        match self {
            GoogleSays::Moved { at, minutes } => MeetingGoogleChange {
                cancelled: false,
                at: Some(*at),
                minutes: Some(*minutes),
            },
            GoogleSays::Cancelled => MeetingGoogleChange {
                cancelled: true,
                at: None,
                minutes: None,
            },
        }
    }
}

/// Google's event against the portal's meeting (`at`, `minutes`): `None` when they agree (to the
/// second), or when Google's answer has no time to compare (an all-day event). A missing event
/// is cancelled only when `same_calendar` ([`same_calendar`]); else nothing is known.
fn google_says(
    side: &GoogleSide,
    at: DateTime<Utc>,
    minutes: i32,
    same_calendar: bool,
) -> Option<GoogleSays> {
    match side {
        GoogleSide::Cancelled => Some(GoogleSays::Cancelled),
        GoogleSide::Missing => same_calendar.then_some(GoogleSays::Cancelled),
        GoogleSide::Live {
            start: Some(s),
            end: Some(e),
        } => {
            let len = i32::try_from((*e - *s).num_minutes()).ok()?;
            (s.timestamp() != at.timestamp() || len != minutes).then_some(GoogleSays::Moved {
                at: *s,
                minutes: len,
            })
        }
        GoogleSide::Live { .. } => None,
    }
}

/// Whether the Google account the holder has connected now (`now_email`, connected at
/// `connected_at`) is the one the meeting was booked on: the organizer recorded at booking
/// (`organizer`); for a meeting booked before that was recorded, a connection no newer than the
/// booking (`booked_at`). A rep who connected another account since would otherwise see every
/// meeting as cancelled, since that account's calendar never had them (review, 30 Dec).
fn same_calendar(
    now_email: &str,
    connected_at: DateTime<Utc>,
    organizer: Option<&str>,
    booked_at: DateTime<Utc>,
) -> bool {
    match organizer {
        Some(o) => o.trim().eq_ignore_ascii_case(now_email.trim()),
        None => connected_at <= booked_at,
    }
}

/// The Google address the meeting's event was booked on, as Book recorded it on the lead's
/// history (30 Dec); none for older bookings.
async fn booked_organizer(
    c: &mut sqlx::PgConnection,
    meeting: Uuid,
) -> Result<Option<String>, sqlx::Error> {
    sqlx::query_scalar(
        "select data ->> 'organizer' from app.sales_timeline \
         where ref_id = $1 and data ->> 'organizer' is not null order by at desc limit 1",
    )
    .bind(meeting)
    .fetch_optional(c)
    .await
}

/// The holder's Google connection as it is now: its address and when it was made.
async fn holder_account(
    state: &AppState,
    ctx: Ctx,
    holder: UserId,
) -> Result<Option<(String, DateTime<Utc>)>, sqlx::Error> {
    in_ctx(state, ctx, async |c| {
        Ok(connections::get(c, holder)
            .await?
            .map(|r| (r.email, r.connected_at)))
    })
    .await
}

/// The context a holder's connection is read in: the caller's own, else the studio's.
fn holder_ctx(me: UserId, holder: UserId, studio: StudioId) -> Ctx {
    if holder == me {
        Ctx::User(me)
    } else {
        Ctx::System(studio)
    }
}

/// The holder's token for a read, as Move takes it (a refusal says why).
async fn holder_token(
    state: &AppState,
    me: UserId,
    holder: UserId,
    ctx: Ctx,
) -> Result<Result<String, Response>, ApiError> {
    Ok(match access_token(state, ctx, holder).await {
        Ok(t) => Ok(t),
        Err(GoogleAuthError::Db(e)) => return Err(e.into()),
        Err(GoogleAuthError::Unavailable(_)) => Err(unavailable()),
        Err(e) if holder == me => Err(refused(e.code())),
        Err(_) => Err(refused("calendar_not_connected")),
    })
}

/// What one read of an event says.
fn side_of(read: Result<providers::gcal::CreatedEvent, CalError>) -> Result<GoogleSide, CalError> {
    match read {
        Ok(ev) if ev.cancelled => Ok(GoogleSide::Cancelled),
        Ok(ev) => Ok(GoogleSide::Live {
            start: ev.start,
            end: ev.end,
        }),
        Err(CalError::NotFound) => Ok(GoogleSide::Missing),
        Err(e) => Err(e),
    }
}

/// Read one meeting's event from the calendar of `holder` (the rep whose calendar holds it, as
/// Move and Cancel use it): refreshed once after a 401, as they do. Sends nothing to anyone.
async fn read_event(
    state: &AppState,
    me: UserId,
    holder: UserId,
    ctx: Ctx,
    event: &str,
) -> Result<Result<GoogleSide, Response>, ApiError> {
    let token = match holder_token(state, me, holder, ctx).await? {
        Ok(t) => t,
        Err(answer) => return Ok(Err(answer)),
    };
    let cal = &state.sales.google.calendar;
    let mut read = cal.get(&token, event).await;
    if matches!(read, Err(CalError::Unauthorized)) {
        match refresh_holder(state, ctx, holder, me).await? {
            Ok(t) => read = cal.get(&t, event).await,
            Err(answer) => return Ok(Err(answer)),
        }
    }
    Ok(side_of(read).map_err(|e| {
        tracing::warn!(reason = %e, "reading a meeting back from google failed");
        unavailable()
    }))
}

/// At most this many coming meetings of a lead are read back from Google per list (a lead has
/// one booked meeting ahead as a rule).
const RECHECK_MAX: usize = 3;
/// How long the list waits for Google (the holder's token, or one read); past it, no flag.
const RECHECK_WAIT: std::time::Duration = std::time::Duration::from_secs(4);
/// How long a read-back is kept for the next list (review, 30 Dec).
const RECHECK_KEEP_SECS: i64 = 60;

/// A coming meeting of the list to read back from Google.
struct Recheck {
    meeting: Uuid,
    studio: StudioId,
    holder: UserId,
    event: String,
    at: DateTime<Utc>,
    minutes: i32,
    /// The Google address it was booked on ([`booked_organizer`]), and when it was booked.
    organizer: Option<String>,
    booked_at: DateTime<Utc>,
}

/// One read-back kept: for the meeting at this time and length, read at `read_at`.
struct Seen {
    at: DateTime<Utc>,
    minutes: i32,
    read_at: DateTime<Utc>,
    says: Option<GoogleSays>,
}

/// Read-backs kept for [`RECHECK_KEEP_SECS`], by meeting: a list loaded again soon after asks
/// Google nothing. A meeting moved or cancelled here is forgotten ([`forget_recheck`]); its time
/// and length are part of the key besides.
static RECHECKED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<Uuid, Seen>>> =
    std::sync::LazyLock::new(Default::default);

fn recalled(
    id: Uuid,
    at: DateTime<Utc>,
    minutes: i32,
    now: DateTime<Utc>,
) -> Option<Option<GoogleSays>> {
    let kept = RECHECKED.lock().unwrap_or_else(|e| e.into_inner());
    kept.get(&id)
        .filter(|s| {
            s.at == at
                && s.minutes == minutes
                && s.read_at <= now
                && now - s.read_at < Duration::seconds(RECHECK_KEEP_SECS)
        })
        .map(|s| s.says.clone())
}

fn remember(id: Uuid, seen: Seen) {
    let mut kept = RECHECKED.lock().unwrap_or_else(|e| e.into_inner());
    if kept.len() >= 2048 {
        let now = seen.read_at;
        kept.retain(|_, s| now - s.read_at < Duration::seconds(RECHECK_KEEP_SECS));
    }
    kept.insert(id, seen);
}

/// The meeting changed here: the next list reads it back afresh.
fn forget_recheck(id: Uuid) {
    RECHECKED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id);
}

/// A holder's calendar, ready to read: their token, fetched once per list, and the account.
struct HolderReady {
    holder: UserId,
    token: String,
    email: String,
    connected_at: DateTime<Utc>,
}

/// The holder's token and account for the list's reads; none when Google cannot be used for
/// them now (not connected, refused, slow).
async fn holder_ready(state: &AppState, me: UserId, r: &Recheck) -> Option<HolderReady> {
    let ctx = holder_ctx(me, r.holder, r.studio);
    let ready = async {
        let token = holder_token(state, me, r.holder, ctx).await.ok()?.ok()?;
        let (email, connected_at) = holder_account(state, ctx, r.holder).await.ok()??;
        Some(HolderReady {
            holder: r.holder,
            token,
            email,
            connected_at,
        })
    };
    match tokio::time::timeout(RECHECK_WAIT, ready).await {
        Ok(ready) => ready,
        Err(_) => {
            tracing::warn!("the calendar token for a meeting read-back timed out");
            None
        }
    }
}

/// The list's read-back of one meeting: best effort, so any refusal, outage or delay of Google's
/// is no flag, never a failed list. What it found, to keep; `None` when there was nothing to do.
async fn recheck(
    state: &AppState,
    ready: &[HolderReady],
    r: Option<&Recheck>,
) -> Option<(Uuid, Option<GoogleSays>)> {
    let r = r?;
    let Some(h) = ready.iter().find(|h| h.holder == r.holder) else {
        return Some((r.meeting, None));
    };
    let read = tokio::time::timeout(
        RECHECK_WAIT,
        state.sales.google.calendar.get(&h.token, &r.event),
    )
    .await;
    let side = match read.map(side_of) {
        Ok(Ok(side)) => side,
        Ok(Err(e)) => {
            tracing::warn!(reason = %e, "reading a meeting back from google failed");
            return Some((r.meeting, None));
        }
        Err(_) => {
            tracing::warn!("reading a meeting back from google timed out");
            return Some((r.meeting, None));
        }
    };
    let same = same_calendar(
        &h.email,
        h.connected_at,
        r.organizer.as_deref(),
        r.booked_at,
    );
    Some((r.meeting, google_says(&side, r.at, r.minutes, same)))
}

/// What Google says of the list's coming meetings, kept or read now ([`RECHECK_KEEP_SECS`]):
/// each holder's token fetched once, the reads side by side.
async fn rechecked(
    state: &AppState,
    me: UserId,
    checks: &[Recheck],
) -> Vec<(Uuid, MeetingGoogleChange)> {
    let now = state.clock.now();
    let mut found: Vec<(Uuid, Option<GoogleSays>)> = Vec::new();
    let mut todo: Vec<&Recheck> = Vec::new();
    for r in checks {
        match recalled(r.meeting, r.at, r.minutes, now) {
            Some(says) => found.push((r.meeting, says)),
            None => todo.push(r),
        }
    }
    if !todo.is_empty() {
        let mut ready: Vec<HolderReady> = Vec::new();
        for r in &todo {
            if ready.iter().all(|h| h.holder != r.holder)
                && let Some(h) = holder_ready(state, me, r).await
            {
                ready.push(h);
            }
        }
        let read = tokio::join!(
            recheck(state, &ready, todo.first().copied()),
            recheck(state, &ready, todo.get(1).copied()),
            recheck(state, &ready, todo.get(2).copied()),
        );
        for (id, says) in [read.0, read.1, read.2].into_iter().flatten() {
            if let Some(r) = todo.iter().find(|r| r.meeting == id) {
                remember(
                    id,
                    Seen {
                        at: r.at,
                        minutes: r.minutes,
                        read_at: now,
                        says: says.clone(),
                    },
                );
            }
            found.push((id, says));
        }
    }
    found
        .into_iter()
        .filter_map(|(id, says)| says.map(|s| (id, s.out())))
        .collect()
}

/// Who may move or cancel a meeting: the rep whose calendar holds it, and whoever booked it for
/// that rep while they still see everyone's leads.
fn may_change(m: &MeetingRow, me: UserId, see_all: bool) -> bool {
    m.rep_id == me.as_uuid() || (see_all && m.booked_by == Some(me.as_uuid()))
}

/// The invitation's "Booked by" line: the person who pressed Book.
fn booked_by_line(name: &str, email: &str) -> String {
    match email.trim() {
        "" => format!("Booked by {name}"),
        e => format!("Booked by {name} ({e})"),
    }
}

/// Whose Google calendar a new booking goes on (29 Dec).
struct Holder {
    user: UserId,
    /// The holder's token, when it is not the caller: already refreshed, so a dead grant shows
    /// before anything is reserved.
    token: Option<String>,
    /// The holder's Google address, when they are not the caller.
    google: Option<String>,
    /// The lead's rep, when their Google cannot be used and the caller's calendar is instead.
    owner_not_connected: Option<String>,
    /// The lead's rep, when the caller books for them: their coming meeting counts too.
    owner: Option<UserId>,
}

/// The caller's calendar; or the lead owner's when the caller sees everyone's leads and the owner
/// is someone else with a working Google connection. A booking whose answer never came is tried
/// again on the calendar it was first sent to (the event id is kept there).
async fn calendar_holder(
    state: &AppState,
    user: &SalesUser,
    person_id: SalesPersonId,
) -> Result<Result<Holder, Response>, ApiError> {
    let me = user.0.user_id;
    let now = state.clock.now();
    let mut mine = Holder {
        user: me,
        token: None,
        google: None,
        owner_not_connected: None,
        owner: None,
    };
    if !can(&user.0, Cap::SalesSeeAll, None) {
        return Ok(Ok(mine));
    }
    let found = with_user(&state.db, me, async |c| {
        let person = people::person(c, person_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let Some(owner) = person.owner().filter(|o| *o != me) else {
            return Ok(None);
        };
        let earlier: Option<Uuid> = sqlx::query_scalar(
            "select rep_id from app.sales_meetings \
             where person_id = $1 and rep_id = any($2) and state = 'booked' \
               and confirmed_at is null and calendar_event_id is not null and at > $3 \
             order by at, id limit 1",
        )
        .bind(person_id.as_uuid())
        .bind(vec![me.as_uuid(), owner.as_uuid()])
        .bind(now)
        .fetch_optional(&mut *c)
        .await?;
        let (_, name) = connections::me(c, owner).await?;
        Ok::<_, ApiError>(Some((StudioId(person.studio_id), owner, name, earlier)))
    })
    .await?;
    let Some((studio, owner, name, earlier)) = found else {
        return Ok(Ok(mine));
    };
    mine.owner = Some(owner);
    if earlier == Some(me.as_uuid()) {
        return Ok(Ok(mine));
    }
    let ctx = Ctx::System(studio);
    match refreshed_token(state, ctx, owner).await {
        Ok(token) => {
            let google = google_address(state, ctx, owner).await?;
            Ok(Ok(Holder {
                user: owner,
                token: Some(token),
                google,
                owner_not_connected: None,
                owner: Some(owner),
            }))
        }
        Err(GoogleAuthError::Db(e)) => Err(e.into()),
        Err(GoogleAuthError::Unavailable(_)) => Ok(Err(unavailable())),
        // The event may be on the owner's calendar already: never a second one on the caller's.
        Err(_) if earlier.is_some() => Ok(Err(refused("calendar_not_connected"))),
        Err(_) => {
            mine.owner_not_connected = Some(name);
            Ok(Ok(mine))
        }
    }
}

/// The address of `user`'s Google connection.
async fn google_address(
    state: &AppState,
    ctx: Ctx,
    user: UserId,
) -> Result<Option<String>, sqlx::Error> {
    in_ctx(state, ctx, async |c| {
        Ok(connections::get(c, user).await?.map(|r| r.email))
    })
    .await
}

/// [`refresh_after_401`] for the calendar `holder`: a refusal for someone else's calendar says
/// so, never "connect your Google".
async fn refresh_holder(
    state: &AppState,
    ctx: Ctx,
    holder: UserId,
    me: UserId,
) -> Result<Result<String, Response>, ApiError> {
    Ok(match refresh_after_401(state, ctx, holder).await? {
        Err(answer) if holder != me && answer.status() == StatusCode::CONFLICT => {
            Err(refused("calendar_not_connected"))
        }
        other => other,
    })
}

#[allow(clippy::too_many_arguments)]
fn event_for(
    person: &PersonRow,
    company: Option<&CompanyRow>,
    at: DateTime<Utc>,
    minutes: i32,
    zone: &str,
    attendees: Vec<String>,
    remarks: Option<&str>,
    organizer: Option<String>,
    booked_by: Option<&str>,
) -> NewEvent {
    let mut description = format!("Call with {}", person.name);
    if let Some(c) = company {
        description.push_str(&format!(", {}", c.name));
    }
    description.push('.');
    if let Some(line) = booked_by {
        description.push('\n');
        description.push_str(line);
    }
    if let Some(r) = remarks.filter(|r| !r.trim().is_empty()) {
        description.push_str("\n\n");
        description.push_str(r.trim());
    }
    NewEvent {
        // The owner's title (27 Dec), on create, Book again and every move alike.
        summary: invite_title(
            company.map(|c| c.name.as_str()),
            &person.name,
            person.job_title.as_deref(),
        ),
        description: Some(description),
        start: at,
        end: at + Duration::minutes(minutes as i64),
        time_zone: zone.to_string(),
        attendees,
        organizer,
        request_id: Uuid::now_v7().to_string(),
        id: None,
    }
}

/// A new event id of our own: lower-case hex, within Google's alphabet (`a`-`v`, `0`-`9`).
fn own_event_id() -> String {
    Uuid::now_v7().simple().to_string()
}

/// A booked meeting of the rep with the lead still ahead, as Book reads it: its id, its event id,
/// whether Google confirmed it, when a press took it to ask Google (round 4, 5.3), and whose
/// calendar it is on.
type ComingRow = (Uuid, Option<String>, bool, Option<DateTime<Utc>>, Uuid);

/// How long a press of Book holds its reservation against another press (round 4, 5.3): longer
/// than a request may run (`REQUEST_TIMEOUT_SECS`), so a hold this old belongs to a press that is
/// gone.
const BOOKING_HOLD_SECS: i64 = 60;

/// The booking reserved before Google is asked (round 2, 5.9): the meeting row with our own
/// event id, so an answer that never came cannot leave an event the portal does not know. What
/// this press wrote on it, so it takes back only a reservation it still holds (round 4, 5.3).
struct Reserved {
    meeting: Uuid,
    event_id: String,
    /// Left by an earlier try whose answer never came: kept when this try fails too.
    earlier: bool,
    at: DateTime<Utc>,
    minutes: i32,
    attendees: Vec<String>,
    /// `held_at` as this press wrote it.
    held_at: DateTime<Utc>,
}

/// This press is done with a reservation that surely made nothing at Google (logged on failure):
/// its own is taken back; an earlier press's stays, for Book again or Cancel, and is let go of.
/// Only while this press still holds it, as it wrote it, unconfirmed: never a reservation another
/// press took up meanwhile (round 4, 5.3: a press's 429 deleted the row a second press was
/// booking, which left a live event and no meeting).
async fn drop_reservation(state: &AppState, me: UserId, r: &Reserved) {
    if r.earlier {
        return let_go(state, me, r).await;
    }
    let gone = with_user(&state.db, me, async |c| {
        sqlx::query(
            "delete from app.sales_meetings \
             where id = $1 and state = 'booked' and confirmed_at is null \
               and held_at = $2 and at = $3 and minutes = $4 and attendees = $5",
        )
        .bind(r.meeting)
        .bind(r.held_at)
        .bind(r.at)
        .bind(r.minutes)
        .bind(json!(r.attendees))
        .execute(&mut *c)
        .await
        .map(|_| ())
    })
    .await;
    if let Err(e) = gone {
        tracing::warn!(reason = %e, "could not take back a meeting that was not booked");
    }
}

/// This press ended without Google's answer: the reservation stays (Google may have made the
/// event), and Book again may take it up at once (round 4, 5.3). Only while this press holds it.
async fn let_go(state: &AppState, me: UserId, r: &Reserved) {
    let done = with_user(&state.db, me, async |c| {
        sqlx::query(
            "update app.sales_meetings set held_at = null \
             where id = $1 and held_at = $2 and confirmed_at is null",
        )
        .bind(r.meeting)
        .bind(r.held_at)
        .execute(&mut *c)
        .await
        .map(|_| ())
    })
    .await;
    if let Err(e) = done {
        tracing::warn!(reason = %e, "could not let go of a meeting reservation");
    }
}

/// Hold the lead's row until the transaction ends: Book's steps, and Move, take the lead before
/// its meeting, one press at a time (round 3, 5.3). `for no key update`: a meeting's own write
/// checks its lead with a key-share lock, which this does not block, so Book and Cancel never
/// deadlock (round 4, 5.3).
async fn lock_person(c: &mut sqlx::PgConnection, person: SalesPersonId) -> Result<(), sqlx::Error> {
    sqlx::query("select 1 from app.sales_people where id = $1 for no key update")
        .bind(person.as_uuid())
        .fetch_optional(c)
        .await
        .map(|_| ())
}

/// `POST /api/sales/meetings`: an event with a Google Meet link on the caller's own calendar (on
/// the lead owner's when the caller holds `sales.see_all` and that rep's Google is connected),
/// invitations to the person and the chosen colleagues, status MS with the meeting time (a lead
/// already in a meeting status keeps it, with the new time), a timeline entry, and the ready
/// text to copy. The client is always invited (23 Dec): `409 {code}` as for email (nothing
/// changes), `no_email` when the lead's address is missing or bounced and none is sent as
/// `email`, `has_email` when `email` differs from the lead's own, and `already_booked` when the
/// rep already has a meeting with the person coming (move it instead). `422
/// client_must_be_invited` for `invite_person: false`; `422 invalid_email` for a bad `email`.
#[utoipa::path(
    post, path = "/api/sales/meetings", tag = "sales",
    security(("session" = [])),
    request_body = MeetingBookBody,
    responses((status = 201, body = MeetingOut), (status = 404), (status = 409), (status = 422), (status = 503))
)]
async fn book_meeting(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<MeetingBookBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let me = user.0.user_id;
    let now = state.clock.now();
    if !(MEETING_MIN_MINUTES..=MEETING_MAX_MINUTES).contains(&body.minutes) {
        return Err(ApiError::Unprocessable("invalid_length"));
    }
    if body.at <= now {
        return Err(ApiError::Unprocessable("in_the_past"));
    }
    if body.team_user_ids.len() > TEAM_MAX {
        return Err(ApiError::Unprocessable("unknown_team_member"));
    }
    // An older screen's "book without inviting them": no booking without the client (23 Dec).
    if body.invite_person == Some(false) {
        return Err(ApiError::Unprocessable("client_must_be_invited"));
    }
    let given_email = typed_email(body.email.as_deref())?;
    let extras = extras_of(&body.guests)?;
    let remarks = body
        .remarks
        .as_deref()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map(str::to_string);
    if remarks
        .as_deref()
        .is_some_and(|r| r.chars().count() > REMARKS_MAX_CHARS)
    {
        return Err(ApiError::Unprocessable("invalid_remarks"));
    }
    let person_id = SalesPersonId(body.person_id);
    struct Booking {
        person: PersonRow,
        company: Option<CompanyRow>,
        attendees: Vec<String>,
        /// The calendar holder's name and zone.
        holder_name: String,
        zone: String,
        holder_google: Option<String>,
        booked_by: String,
        reps: Vec<RepRef>,
        /// The address sent with the booking, to save to the lead once Google has the event.
        save_email: Option<String>,
        reserved: Reserved,
    }
    enum Pre {
        Refuse(&'static str),
        Go(Box<Booking>),
    }
    let see_all = can(&user.0, Cap::SalesSeeAll, None);
    let held = match calendar_holder(&state, &user, person_id).await? {
        Ok(h) => h,
        Err(answer) => return Ok(answer),
    };
    let holder = held.user;
    let pre = with_user(&state.db, me, async |c| {
        // One press of Book at a time for this lead (round 3, 5.3): two presses read the same
        // meetings and made two events, or recorded one booking twice. The second waits here,
        // then finds the first's reservation: held, it waits for that press (`409
        // request_in_progress`); let go of, it takes it up (round 4, 5.3).
        lock_person(c, person_id).await?;
        let Some(person) = people::person(c, person_id).await? else {
            return Err(ApiError::NotFound);
        };
        let company = match person.company_id {
            Some(co) => people::company(c, SalesCompanyId(co)).await?,
            None => None,
        };
        // No invitation can go to a client who opted out, whatever address is typed.
        if person.do_not_contact || person.email_opt_out {
            return Ok(Pre::Refuse("opted_out"));
        }
        // The client's address: the lead's own, else the one sent with the booking (saved to
        // the lead below). A bounced address counts as missing; typed again, it is confirmed. A
        // different address replaces the lead's own only when the rep said so (`update_email`,
        // the owner, 27 Dec); else the window is out of date (`has_email`).
        let (client, save_email) = match (invitable_email(&person), &given_email) {
            (Some(own), Some(given)) if own != *given && !body.update_email => {
                return Ok(Pre::Refuse("has_email"));
            }
            (Some(own), Some(given)) if own != *given => (given.clone(), Some(given.clone())),
            (Some(own), _) => (own, None),
            (None, Some(given)) => (given.clone(), Some(given.clone())),
            (None, None) => return Ok(Pre::Refuse("no_email")),
        };
        let holder_google = if holder == me {
            let row = connections::get(c, me).await?;
            if let Some(code) = connection_block(&state, row.as_ref()) {
                return Ok(Pre::Refuse(code));
            }
            row.map(|r| r.email)
        } else {
            held.google.clone()
        };
        let reps = db::sales::access::sales_reps(c, StudioId(person.studio_id)).await?;
        let team = team_addresses(&body.team_user_ids, &reps, holder)?;
        let organizer = organizer_addresses(&reps, holder, holder_google.as_deref());
        let attendees = Invited {
            client: Some(client),
            team,
            extras: extras.clone(),
        }
        .addresses(&organizer);
        // One meeting coming with this rep at a time: a second is moved, not booked (review of
        // 17 Dec: Book meeting made a second Google event). A booking whose answer from Google
        // never came (not confirmed) is this one, tried again: its own event id goes again, so
        // Google refuses a second event (round 2, 5.9). Confirmed means Google answered: a
        // reminder's entry on the lead's history no longer reads as a booking (round 3, 5.2).
        let mut reps_counted = vec![me.as_uuid()];
        reps_counted.extend(held.owner.map(|o| o.as_uuid()));
        let coming: Vec<ComingRow> = sqlx::query_as(
            "select m.id, m.calendar_event_id, m.confirmed_at is not null, m.held_at, m.rep_id \
             from app.sales_meetings m \
             where m.person_id = $1 and m.rep_id = any($2) and m.state = 'booked' and m.at > $3 \
             order by m.at, m.id",
        )
        .bind(person_id.as_uuid())
        .bind(reps_counted)
        .bind(now)
        .fetch_all(&mut *c)
        .await?;
        let earlier = coming
            .iter()
            .find_map(|(id, ev, done, held, rep)| match ev {
                Some(ev) if !done => Some((*id, ev.clone(), *held, *rep)),
                _ => None,
            });
        if coming.iter().any(|(_, ev, done, ..)| *done || ev.is_none()) {
            return Ok(Pre::Refuse("already_booked"));
        }
        // Another press is asking Google for this booking right now: taking it up would send
        // the same event again, and the client an "Updated invitation" (round 4, 5.3).
        if earlier.as_ref().is_some_and(|(_, _, held, rep)| {
            *rep != holder.as_uuid()
                || held.is_some_and(|h| h > now - Duration::seconds(BOOKING_HOLD_SECS))
        }) {
            return Ok(Pre::Refuse("request_in_progress"));
        }
        let (my_email, my_name) = connections::me(c, me).await?;
        let line = booked_by_line(&my_name, &my_email);
        let (holder_name, zone) = if holder == me {
            (my_name, rep_zone(c, me).await?)
        } else {
            match reps.iter().find(|r| r.user_id == holder) {
                Some(r) => (r.name.clone(), r.time_zone.clone()),
                None => (connections::me(c, holder).await?.1, "Asia/Kolkata".into()),
            }
        };
        let reserved = match earlier {
            Some((meeting, event_id, ..)) => {
                meetings::move_to(c, meeting, body.at, body.minutes, &attendees)
                    .await?
                    .ok_or(ApiError::NotFound)?;
                Reserved {
                    meeting,
                    event_id,
                    earlier: true,
                    at: body.at,
                    minutes: body.minutes,
                    attendees: attendees.clone(),
                    held_at: now,
                }
            }
            None => {
                let event_id = own_event_id();
                let m = meetings::create(
                    c,
                    &meetings::NewMeeting {
                        studio: StudioId(person.studio_id),
                        person: person_id,
                        rep: holder,
                        booked_by: me,
                        at: body.at,
                        minutes: body.minutes,
                        attendees: &attendees,
                        meet_url: None,
                        calendar_event_id: Some(&event_id),
                        now,
                    },
                )
                .await?;
                Reserved {
                    meeting: m.id,
                    event_id,
                    earlier: false,
                    at: body.at,
                    minutes: body.minutes,
                    attendees: attendees.clone(),
                    held_at: now,
                }
            }
        };
        // This press holds it until Google answers (round 4, 5.3).
        sqlx::query("update app.sales_meetings set held_at = $2, booked_by = $3 where id = $1")
            .bind(reserved.meeting)
            .bind(reserved.held_at)
            .bind(me.as_uuid())
            .execute(&mut *c)
            .await?;
        Ok::<_, ApiError>(Pre::Go(Box::new(Booking {
            person,
            company,
            attendees,
            holder_name,
            zone,
            holder_google,
            booked_by: line,
            reps,
            save_email,
            reserved,
        })))
    })
    .await?;
    let Booking {
        person,
        company,
        attendees,
        holder_name,
        zone,
        holder_google,
        booked_by,
        reps,
        save_email,
        reserved,
    } = match pre {
        Pre::Refuse(code) => return Ok(refused(code)),
        Pre::Go(x) => *x,
    };
    // A lead already in a meeting status keeps it: the booking only sets the meeting's time, so
    // the status and the calendar never disagree. Anyone else becomes MS (17 Dec).
    let in_meeting = person.lane == "meeting";
    let code = if in_meeting {
        person.status.clone()
    } else {
        "MS".to_string()
    };
    // The invitation carries only the remarks typed for it in this booking. The lead's stored
    // "Meeting remarks" are the studio's own notes (an imported sheet's "budget tight"): they
    // never go to the client, and a booking without remarks keeps them on the lead as they are
    // (round 4, 5.1).
    let stored_remarks = remarks.clone().or_else(|| person.meeting_remarks.clone());
    let holder_ctx = if holder == me {
        Ctx::User(me)
    } else {
        Ctx::System(StudioId(person.studio_id))
    };
    let got = match held.token {
        Some(t) => Ok(t),
        None => access_token(&state, holder_ctx, holder).await,
    };
    let mut token = match got {
        Ok(t) => t,
        Err(GoogleAuthError::Db(e)) => {
            drop_reservation(&state, me, &reserved).await;
            return Err(e.into());
        }
        Err(GoogleAuthError::Unavailable(_)) => {
            drop_reservation(&state, me, &reserved).await;
            return Ok(unavailable());
        }
        Err(e) => {
            drop_reservation(&state, me, &reserved).await;
            return Ok(refused(e.code()));
        }
    };
    // The Google address the event goes on, recorded with the booking (30 Dec): a read-back
    // that finds no event knows whether the holder has connected another account since.
    let organizer_google = holder_google.clone();
    let mut ev = event_for(
        &person,
        company.as_ref(),
        body.at,
        body.minutes,
        &zone,
        attendees.clone(),
        remarks.as_deref(),
        holder_google,
        Some(&booked_by),
    );
    // Our own id, and one Meet link however often it is tried.
    ev.id = Some(reserved.event_id.clone());
    ev.request_id = reserved.event_id.clone();
    let cal = &state.sales.google.calendar;
    let mut creating = cal.create(&token, &ev).await;
    // A 401: Google made nothing. The token is refreshed once and the event asked for again
    // (our own id makes a repeat a 409, never a second event); only Google refusing the refresh
    // marks the connection (round 5, 3.7).
    let mut refreshed = false;
    if matches!(creating, Err(CalError::Unauthorized)) {
        refreshed = true;
        match refresh_holder(&state, holder_ctx, holder, me).await {
            Ok(Ok(t)) => {
                token = t;
                creating = cal.create(&token, &ev).await;
            }
            Ok(Err(answer)) => {
                drop_reservation(&state, me, &reserved).await;
                return Ok(answer);
            }
            Err(e) => {
                drop_reservation(&state, me, &reserved).await;
                return Err(e);
            }
        }
    }
    let made = match creating {
        Ok(m) => m,
        // An earlier try made it and its answer was lost: read the event, and bring it to this
        // booking. Only a new time, length or guest list is news to the guests; the same booking
        // pressed again changes quietly, so the client never gets an "Updated invitation" for
        // nothing (round 4, 5.3).
        Err(CalError::Rejected {
            status: providers::gcal::DUPLICATE_ID,
            ..
        }) => {
            let take_up = async |token: &str| match cal.get(token, &reserved.event_id).await {
                Ok(got) => {
                    let news = !got.same_booking(&ev);
                    cal.update(token, &reserved.event_id, &ev, news)
                        .await
                        .map(|()| got)
                }
                Err(e) => Err(e),
            };
            let mut again = take_up(&token).await;
            if matches!(again, Err(CalError::Unauthorized)) && !refreshed {
                match refresh_holder(&state, holder_ctx, holder, me).await {
                    Ok(Ok(t)) => {
                        token = t;
                        again = take_up(&token).await;
                    }
                    Ok(Err(answer)) => {
                        let_go(&state, me, &reserved).await;
                        return Ok(answer);
                    }
                    Err(e) => {
                        let_go(&state, me, &reserved).await;
                        return Err(e);
                    }
                }
            }
            match again {
                Ok(m) => m,
                Err(CalError::Unauthorized) => {
                    tracing::warn!("google calendar refused a newly refreshed token");
                    let_go(&state, me, &reserved).await;
                    return Ok(unavailable());
                }
                Err(e) => {
                    tracing::warn!(reason = %e, "meeting booking failed");
                    let_go(&state, me, &reserved).await;
                    return Ok(unavailable());
                }
            }
        }
        // Refused even with a token just refreshed: Google made nothing, and the connection is
        // left as it is (Google still refreshes it).
        Err(CalError::Unauthorized) => {
            tracing::warn!("google calendar refused a newly refreshed token");
            drop_reservation(&state, me, &reserved).await;
            return Ok(unavailable());
        }
        // Google said no (403: the Calendar API is off for the project, or a Workspace policy):
        // its own words, not "something went wrong" (CRM feedback, 14 Dec).
        Err(e @ CalError::Rejected { status: 403, .. }) => {
            tracing::warn!(reason = %e, "meeting booking failed");
            drop_reservation(&state, me, &reserved).await;
            return Ok(refused("calendar_refused"));
        }
        // No answer after sending: Google may have made it. The reservation stays (on the lead's
        // meetings, so it can be cancelled), and Book again takes it up with the same id.
        Err(e @ CalError::Unavailable(_)) if !e.surely_not_done() => {
            tracing::warn!(reason = %e, "meeting booking got no answer");
            let_go(&state, me, &reserved).await;
            return Ok(unavailable());
        }
        // The project's daily limit: Google made nothing, and a few minutes will not help. The
        // booking is taken back and an Admin is told (round 5, 3.8).
        Err(e) if e.quota_reached() => {
            tracing::warn!(reason = %e, "meeting booking hit google calendar's limit");
            drop_reservation(&state, me, &reserved).await;
            alert_calendar_limit(&state, me, StudioId(person.studio_id)).await;
            return Ok(calendar_limit());
        }
        // This rep's own account's usage limits: Google made nothing; other reps can still book.
        // The booking is taken back and an Admin is told, naming the rep (round 6, 3.4).
        Err(e) if e.user_limit_reached() => {
            tracing::warn!(reason = %e, "meeting booking hit the rep's calendar usage limits");
            drop_reservation(&state, me, &reserved).await;
            alert_calendar_account_limit(&state, holder, &holder_name, StudioId(person.studio_id))
                .await;
            return Ok(calendar_account_limit());
        }
        // Too many requests (a 429, or a 403 for a rate limit): Google made nothing. The
        // booking is taken back; try again in a few minutes (round 4, 5.5).
        Err(e) if e.rate_limited() => {
            tracing::warn!(reason = %e, "meeting booking was rate limited");
            drop_reservation(&state, me, &reserved).await;
            return Ok(calendar_busy());
        }
        Err(e) => {
            tracing::warn!(reason = %e, "meeting booking failed");
            drop_reservation(&state, me, &reserved).await;
            return Ok(unavailable());
        }
    };
    let studio = StudioId(person.studio_id);
    let saved = with_user(&state.db, me, async |c| {
        // The lead first, then the meeting: the order Book's first step takes them in, so two
        // presses wait for each other instead of deadlocking.
        lock_person(c, person_id).await?;
        // The reserved booking, now with Google's Meet link, confirmed once: the row is locked,
        // and a booking another press confirmed meanwhile is given back as it is, with nothing
        // written twice (round 3, 5.3).
        let m = match meetings::confirm(
            c,
            reserved.meeting,
            made.meet_url.as_deref(),
            body.at,
            body.minutes,
            &attendees,
            now,
        )
        .await?
        .ok_or(ApiError::NotFound)?
        {
            meetings::Confirmed::Already(m) => {
                let due = reminders::of_meetings(c, &[m.id]).await?;
                return Ok::<_, ApiError>((m, due));
            }
            meetings::Confirmed::Now(m) => m,
        };
        // The address typed in the booking window: saved as the lead's email.
        if let Some(email) = &save_email {
            save_client_email(c, &user, person_id, email, m.id, now).await?;
        }
        // A call-back due today or earlier was this call: spent with the booking, or the booked
        // lead sat at the top of Priority as late (round 6, 3.8). Also the closer's "call today"
        // from the hand-off. A day still ahead, or an email or WhatsApp to send, stays. Round 7,
        // 1.1: a lead coming into the meeting lane gets the call after the meeting instead
        // (`people::settle_meeting`); this still spends a due call on a lead already there.
        let cur = people::person(c, person_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let lead_today = domain::sales::day::local_day(
            now,
            domain::sales::day::zone_or_default(cur.time_zone.as_deref(), cur.country.as_deref()),
        );
        let spent = domain::sales::status::spends_due_call(
            cur.follow_up_on,
            cur.follow_up_action.as_deref(),
            lead_today,
        );
        let change = people::set_status(
            c,
            me,
            person_id,
            &SetStatus {
                code: code.clone(),
                follow_up_on: None,
                follow_up_time: None,
                meeting_at: Some(body.at),
                meeting_remarks: stored_remarks.clone(),
                lost_reason: None,
                keep_next_action: spent.then_some(false),
                ..Default::default()
            },
            now,
        )
        .await
        .map_err(|e| match e {
            SetStatusError::NotFound => ApiError::NotFound,
            SetStatusError::Status(_) => ApiError::Unprocessable("invalid_status"),
            SetStatusError::Db(e) => e.into(),
        })?;
        // A booking with no call behind it in the last 30 minutes is no answered call: My
        // numbers must not count its status entry as one logged by hand (round 7, 1.7). An MS
        // logged after the booking is that call, and records it.
        if db::sales::crm::wrapup::recent_call(c, person_id, me, now)
            .await?
            .is_none()
        {
            people::mark_no_call(c, change.timeline_id).await?;
        }
        timeline::add(
            c,
            studio,
            &NewEntry {
                person: person_id,
                at: now,
                actor: Some(me),
                kind: EntryKind::Meeting,
                summary: format!("Meeting booked: {}", when_label(body.at, &zone)),
                data: json!({
                    "meeting_id": m.id,
                    "at": body.at,
                    "minutes": body.minutes,
                    "meet_url": made.meet_url,
                    "organizer": organizer_google,
                }),
                ref_id: Some(m.id),
            },
        )
        .await?;
        reminders::sync(c, studio, &m, now).await?;
        let due = reminders::of_meetings(c, &[m.id]).await?;
        Ok::<_, ApiError>((m, due))
    })
    .await;
    // Google made the event but the portal could not keep the meeting: take the event back, so
    // "not booked" is true, and the reservation with it. Only this press's own: an earlier
    // press's reservation and event stay, for Book again or Cancel (round 3, 5.3: a failed
    // second press deleted the first's booking and cancelled the shared event).
    let (row, due) = if reserved.earlier {
        if saved.is_err() {
            let_go(&state, me, &reserved).await;
        }
        saved?
    } else {
        if saved.is_err() {
            drop_reservation(&state, me, &reserved).await;
        }
        cancel_if_failed(saved, &*state.sales.google.calendar, &token, &made.id).await?
    };
    let mut out = meeting_out(row, me, &person, &holder_name, &zone, &due, &reps, see_all);
    out.owner_not_connected = held.owner_not_connected;
    Ok((StatusCode::CREATED, Json(out)).into_response())
}

/// `GET /api/sales/meetings?person_id=&recheck=1`: the person's meetings, newest first. With
/// `recheck=1` (the meeting line asks; other screens do not), the caller's coming booked meetings
/// (those they may move, [`RECHECK_MAX`] at most) are read back from Google Calendar, a read kept
/// for a minute: one changed or cancelled there carries `google_change` (30 Dec). Best effort:
/// when Google cannot be asked, or is slow, the meeting simply has no flag.
#[utoipa::path(
    get, path = "/api/sales/meetings", tag = "sales",
    security(("session" = [])),
    params(
        ("person_id" = Uuid, Query),
        ("recheck" = Option<bool>, Query, description = "Read the coming meetings back from Google Calendar (`1`)")
    ),
    responses((status = 200, body = MeetingList), (status = 404))
)]
async fn list_meetings(
    State(state): State<AppState>,
    user: SalesUser,
    Query(q): Query<MeetingQuery>,
) -> Result<Json<MeetingList>, ApiError> {
    let person_id = SalesPersonId(path_id(q.person_id.as_deref().unwrap_or_default())?);
    let me = user.0.user_id;
    let see_all = can(&user.0, Cap::SalesSeeAll, None);
    let now = state.clock.now();
    let recheck_asked = matches!(q.recheck.as_deref(), Some("1" | "true"));
    let (mut out, owner, studio, checks) = with_user(&state.db, me, async |c| {
        let person = people::person(c, person_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let rows = meetings::for_person(c, person_id, 50).await?;
        // The coming booked meetings the caller may move, soonest first, to read back.
        let mut checks: Vec<Recheck> = rows
            .iter()
            .filter(|m| recheck_asked && m.is_booked() && m.at > now && may_change(m, me, see_all))
            .filter_map(|m| {
                Some(Recheck {
                    meeting: m.id,
                    studio: StudioId(m.studio_id),
                    holder: UserId(m.rep_id),
                    event: m.calendar_event_id.clone()?,
                    at: m.at,
                    minutes: m.minutes,
                    organizer: None,
                    booked_at: m.created_at,
                })
            })
            .collect();
        checks.sort_by_key(|r| r.at);
        checks.truncate(RECHECK_MAX);
        for r in &mut checks {
            r.organizer = booked_organizer(c, r.meeting).await?;
        }
        let ids: Vec<Uuid> = rows.iter().map(|m| m.id).collect();
        let due = reminders::of_meetings(c, &ids).await?;
        let reps = db::sales::access::sales_reps(c, StudioId(person.studio_id)).await?;
        let mut out = Vec::new();
        for m in rows {
            let rep = UserId(m.rep_id);
            let name = match reps.iter().find(|r| r.user_id == rep) {
                Some(r) => r.name.clone(),
                None => connections::me(c, me).await?.1,
            };
            let zone = reps
                .iter()
                .find(|r| r.user_id == rep)
                .map(|r| r.time_zone.clone())
                .unwrap_or_else(|| "Asia/Kolkata".into());
            out.push(meeting_out(
                m, me, &person, &name, &zone, &due, &reps, see_all,
            ));
        }
        // The lead's own zone by Today's rule (the area code of a US number settles it), for
        // the warning outside 08:00 to 20:00 their time.
        let main = people::phones(c, person_id)
            .await?
            .into_iter()
            .find(|ph| ph.is_main)
            .map(|ph| ph.e164);
        let theirs = domain::sales::day::lead_zone(
            person.time_zone.as_deref(),
            person.country.as_deref(),
            main.as_deref(),
        );
        // The organizer: the caller, on the calendar of their connected Google account (or the
        // lead's rep, filled in below).
        let (my_email, my_name) = connections::me(c, me).await?;
        let google = connections::get(c, me)
            .await?
            .filter(|r| r.is_connected())
            .map(|r| r.email);
        let organizer = MeetingTeamMember {
            id: me.as_uuid(),
            name: my_name,
            email: google.or_else(|| Some(my_email).filter(|e| !e.is_empty())),
        };
        let owner = person
            .owner()
            .filter(|o| see_all && *o != me)
            .and_then(|o| reps.iter().find(|r| r.user_id == o))
            .map(|r| MeetingTeamMember {
                id: r.user_id.as_uuid(),
                name: r.name.clone(),
                email: r.email.clone(),
            });
        let list = MeetingList {
            person_time_zone: Some(theirs.name().to_string()),
            person_name: person.name.clone(),
            person_email: invitable_email(&person),
            person_opted_out: person.do_not_contact || person.email_opt_out,
            meetings: out,
            team: reps
                .iter()
                .map(|r| MeetingTeamMember {
                    id: r.user_id.as_uuid(),
                    name: r.name.clone(),
                    email: r.email.clone(),
                })
                .collect(),
            organizer,
            for_rep: false,
        };
        Ok::<_, ApiError>((list, owner, StudioId(person.studio_id), checks))
    })
    .await?;
    for (id, change) in rechecked(&state, me, &checks).await {
        if let Some(m) = out.meetings.iter_mut().find(|m| m.id == id) {
            m.google_change = Some(change);
        }
    }
    if let Some(owner) = owner {
        let id = UserId(owner.id);
        let ctx = Ctx::System(studio);
        let row = in_ctx(&state, ctx, async |c| connections::get(c, id).await).await?;
        if let Some(row) = row
            && connection_block(&state, Some(&row)).is_none()
        {
            out.organizer = MeetingTeamMember {
                email: Some(row.email),
                ..owner
            };
            out.for_rep = true;
        }
    }
    let organizer = out.organizer.id;
    out.team.retain(|m| m.id != organizer);
    Ok(Json(out))
}

/// A booked meeting the caller may change ([`may_change`]), its person, and the name and zone of
/// the rep whose calendar holds it.
async fn my_meeting(
    state: &AppState,
    me: UserId,
    see_all: bool,
    id: Uuid,
) -> Result<Result<(MeetingRow, PersonRow, String, String), &'static str>, ApiError> {
    with_user(&state.db, me, async |c| {
        let m = meetings::get(c, id).await?.ok_or(ApiError::NotFound)?;
        let person = people::person(c, SalesPersonId(m.person_id))
            .await?
            .ok_or(ApiError::NotFound)?;
        if !may_change(&m, me, see_all) {
            return Ok(Err("not_your_calendar"));
        }
        if m.state != "booked" {
            return Ok(Err("cancelled"));
        }
        let rep = UserId(m.rep_id);
        let (name, zone) = if rep == me {
            (connections::me(c, me).await?.1, rep_zone(c, me).await?)
        } else {
            let reps = db::sales::access::sales_reps(c, StudioId(m.studio_id)).await?;
            match reps.into_iter().find(|r| r.user_id == rep) {
                Some(r) => (r.name, r.time_zone),
                None => (connections::me(c, rep).await?.1, "Asia/Kolkata".into()),
            }
        };
        Ok::<_, ApiError>(Ok((m, person, name, zone)))
    })
    .await
}

/// `PATCH /api/sales/meetings/{id} {at?, minutes?, team_user_ids?, guests?, email?,
/// update_email?}`: move the caller's own meeting, or change who is invited (Edit guests, the
/// owner, 27 Dec), or both; the calendar event (and its invitations, with the agenda sent at
/// booking) and the person's meeting time follow, and Google tells every guest
/// (`sendUpdates=all`); `invitation_sent` says whether it did. The client stays invited; extra
/// guests stay unless `guests` is sent. `409 opted_out` when the lead asked not to be contacted
/// or emailed (Google would email them); `409 not_confirmed` for a booking Google never
/// confirmed (Book again, or cancel it); `409 has_email` for an `email` other than the lead's
/// own without `update_email`; 422 as for Book.
#[utoipa::path(
    patch, path = "/api/sales/meetings/{id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = MeetingMoveBody,
    responses((status = 200, body = MeetingOut), (status = 404), (status = 409), (status = 422), (status = 503))
)]
async fn move_meeting(
    State(state): State<AppState>,
    user: SalesUser,
    Path(raw): Path<String>,
    body: Result<Json<MeetingMoveBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let id = path_id(&raw)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let me = user.0.user_id;
    let now = state.clock.now();
    let see_all = can(&user.0, Cap::SalesSeeAll, None);
    let (m, person, name, zone) = match my_meeting(&state, me, see_all, id).await? {
        Ok(x) => x,
        Err(code) => return Ok(refused(code)),
    };
    let at = body.at.unwrap_or(m.at);
    let minutes = body.minutes.unwrap_or(m.minutes);
    if !(MEETING_MIN_MINUTES..=MEETING_MAX_MINUTES).contains(&minutes) {
        return Err(ApiError::Unprocessable("invalid_length"));
    }
    if at <= now {
        return Err(ApiError::Unprocessable("in_the_past"));
    }
    if body
        .team_user_ids
        .as_ref()
        .is_some_and(|t| t.len() > TEAM_MAX)
    {
        return Err(ApiError::Unprocessable("unknown_team_member"));
    }
    let given_email = typed_email(body.email.as_deref())?;
    let new_extras = body.guests.as_deref().map(extras_of).transpose()?;
    // Moving sends Google's update to every guest, the client too: a lead who asked not to be
    // contacted, or not to be emailed, gets nothing (round 2, 5.5). Cancelling stays allowed.
    if person.do_not_contact || person.email_opt_out {
        return Ok(refused("opted_out"));
    }
    // A booking Google never confirmed is not a meeting to move: Book again, or cancel it
    // (round 3, 5.2: Move claimed an invitation went).
    if m.confirmed_at.is_none() {
        return Ok(refused("not_confirmed"));
    }
    // The lead's address now, and the one typed: another address replaces it only when the rep
    // said so (`update_email`); else the window is out of date.
    let own = invitable_email(&person);
    if let (Some(own), Some(given)) = (&own, &given_email)
        && own != given
        && !body.update_email
    {
        return Ok(refused("has_email"));
    }
    let save_email = given_email.clone().filter(|g| own.as_ref() != Some(g));
    // The calendar holding the event, and its token.
    let holder = UserId(m.rep_id);
    let holder_ctx = if holder == me {
        Ctx::User(me)
    } else {
        Ctx::System(StudioId(m.studio_id))
    };
    let mut token = match access_token(&state, holder_ctx, holder).await {
        Ok(t) => t,
        Err(GoogleAuthError::Db(e)) => return Err(e.into()),
        Err(GoogleAuthError::Unavailable(_)) => return Ok(unavailable()),
        Err(e) if holder == me => return Ok(refused(e.code())),
        Err(_) => return Ok(refused("calendar_not_connected")),
    };
    let google = google_address(&state, holder_ctx, holder).await?;
    let (company, reps) = with_user(&state.db, me, async |c| {
        let company = match person.company_id {
            Some(co) => people::company(c, SalesCompanyId(co)).await?,
            None => None,
        };
        let reps = db::sales::access::sales_reps(c, StudioId(person.studio_id)).await?;
        Ok::<_, sqlx::Error>((company, reps))
    })
    .await?;
    let new_team = match &body.team_user_ids {
        Some(ids) => Some(team_addresses(ids, &reps, holder)?),
        None => None,
    };
    let organizer = organizer_addresses(&reps, holder, google.as_deref());
    let before: Vec<String> = serde_json::from_value(m.attendees.clone()).unwrap_or_default();
    // The client's address as it is now (23 Dec): the one the rep just typed, else the lead's;
    // added when they were missing, and in place of an old one (changed, or bounced and typed
    // anew). The move sends them the invitation.
    let client = match &given_email {
        Some(g) => Some(g.clone()),
        None if person_block(&person).is_none() => own.clone(),
        None => None,
    };
    let wanted = guests_after_move(
        &before,
        client.as_deref(),
        &reps,
        new_team,
        new_extras,
        &organizer,
    );
    let guests_changed = {
        let norm = |v: &[String]| {
            let mut v: Vec<String> = v.iter().map(|a| a.to_lowercase()).collect();
            v.sort();
            v
        };
        norm(&wanted) != norm(&before)
    };
    let guests_asked =
        body.team_user_ids.is_some() || body.guests.is_some() || body.email.is_some();
    let time_asked = body.at.is_some() || body.minutes.is_some();
    // Google's copy of the event decides: the guests are kept as they are when there is no event
    // to update (none, or deleted there), so the meeting never claims an invitation not sent.
    let mut sent = false;
    if let Some(event) = &m.calendar_event_id {
        // The agenda sent at booking stays on the invitation (round 2, 5.6: a move erased it):
        // it is left out of the change, so Google keeps it. The lead's remarks as they are now
        // are the studio's own notes and never go to the client (round 3, 5.4).
        let ev = NewEvent {
            description: None,
            ..event_for(
                &person,
                company.as_ref(),
                at,
                minutes,
                &zone,
                wanted.clone(),
                None,
                google.clone(),
                None,
            )
        };
        let cal = &state.sales.google.calendar;
        let mut moving = cal.update(&token, event, &ev, true).await;
        // A 401: Google changed nothing. Refreshed once and asked again; only Google refusing
        // the refresh marks the connection (round 5, 3.7).
        if matches!(moving, Err(CalError::Unauthorized)) {
            match refresh_holder(&state, holder_ctx, holder, me).await? {
                Ok(t) => {
                    token = t;
                    moving = cal.update(&token, event, &ev, true).await;
                }
                Err(answer) => return Ok(answer),
            }
        }
        match moving {
            Ok(()) => sent = true,
            // Gone from the calendar (deleted there): the tool keeps its own time.
            Err(CalError::NotFound) => {}
            Err(CalError::Unauthorized) => {
                tracing::warn!("google calendar refused a newly refreshed token on a move");
                return Ok(unavailable());
            }
            Err(e) => {
                tracing::warn!(reason = %e, "meeting move failed");
                return Ok(unavailable());
            }
        }
    }
    // Who was added and who taken off, for the history (only what Google was told).
    let (added, removed): (Vec<String>, Vec<String>) = if sent && guests_changed {
        let has = |list: &[String], a: &str| list.iter().any(|x| x.eq_ignore_ascii_case(a));
        (
            wanted
                .iter()
                .filter(|a| !has(&before, a))
                .cloned()
                .collect(),
            before
                .iter()
                .filter(|a| !has(&wanted, a))
                .cloned()
                .collect(),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let attendees = if sent { wanted } else { before };
    let person_id = SalesPersonId(m.person_id);
    let studio = StudioId(m.studio_id);
    let row = with_user(&state.db, me, async |c| {
        // The lead, then the meeting, as Book takes them.
        lock_person(c, person_id).await?;
        let moved = meetings::move_to(c, id, at, minutes, &attendees)
            .await?
            .ok_or(ApiError::NotFound)?;
        meetings::follow_move(c, person_id, id, m.at, at, now).await?;
        // The client's corrected address, saved to the lead with an entry on its history.
        if let Some(email) = &save_email {
            save_client_email(c, &user, person_id, email, id, now).await?;
        }
        // A move says so; Edit guests alone says who was added and taken off.
        if time_asked || !guests_asked {
            timeline::add(
                c,
                studio,
                &NewEntry {
                    person: person_id,
                    at: now,
                    actor: Some(me),
                    kind: EntryKind::Meeting,
                    summary: format!("Meeting moved to {}", when_label(at, &zone)),
                    data: json!({ "meeting_id": id, "from": m.at, "at": at, "minutes": minutes }),
                    ref_id: Some(id),
                },
            )
            .await?;
        }
        if !added.is_empty() || !removed.is_empty() {
            let mut parts = Vec::new();
            if !added.is_empty() {
                parts.push(format!("added {}", added.join(", ")));
            }
            if !removed.is_empty() {
                parts.push(format!("removed {}", removed.join(", ")));
            }
            timeline::add(
                c,
                studio,
                &NewEntry {
                    person: person_id,
                    at: now,
                    actor: Some(me),
                    kind: EntryKind::Meeting,
                    summary: format!("Meeting guests changed: {}", parts.join("; ")),
                    data: json!({ "meeting_id": id, "added": added, "removed": removed }),
                    ref_id: Some(id),
                },
            )
            .await?;
        }
        reminders::sync(c, studio, &moved, now).await?;
        people::hint_person(c, studio, person.owner(), person_id).await?;
        let due = reminders::of_meetings(c, &[id]).await?;
        Ok::<_, ApiError>((moved, due))
    })
    .await?;
    let (row, due) = row;
    forget_recheck(id);
    let mut out = meeting_out(row, me, &person, &name, &zone, &due, &reps, see_all);
    out.invitation_sent = Some(sent);
    Ok(Json(out).into_response())
}

/// `DELETE /api/sales/meetings/{id}`: cancel the caller's own meeting; the calendar event is
/// cancelled (Google tells the guests). The person's status is left for the rep to change.
#[utoipa::path(
    delete, path = "/api/sales/meetings/{id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404), (status = 409), (status = 503))
)]
async fn cancel_meeting(
    State(state): State<AppState>,
    user: SalesUser,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let id = path_id(&raw)?;
    let me = user.0.user_id;
    let now = state.clock.now();
    let see_all = can(&user.0, Cap::SalesSeeAll, None);
    let (m, person, _, zone) = match my_meeting(&state, me, see_all, id).await? {
        Ok(x) => x,
        Err(code) => return Ok(refused(code)),
    };
    let holder = UserId(m.rep_id);
    let holder_ctx = if holder == me {
        Ctx::User(me)
    } else {
        Ctx::System(StudioId(m.studio_id))
    };
    let mut token = match access_token(&state, holder_ctx, holder).await {
        Ok(t) => t,
        Err(GoogleAuthError::Db(e)) => return Err(e.into()),
        Err(GoogleAuthError::Unavailable(_)) => return Ok(unavailable()),
        Err(e) if holder == me => return Ok(refused(e.code())),
        Err(_) => return Ok(refused("calendar_not_connected")),
    };
    if let Some(event) = &m.calendar_event_id {
        let cal = &state.sales.google.calendar;
        let mut cancelling = cal.cancel(&token, event).await;
        // A 401: refreshed once and asked again (round 5, 3.7).
        if matches!(cancelling, Err(CalError::Unauthorized)) {
            match refresh_holder(&state, holder_ctx, holder, me).await? {
                Ok(t) => {
                    token = t;
                    cancelling = cal.cancel(&token, event).await;
                }
                Err(answer) => return Ok(answer),
            }
        }
        match cancelling {
            Ok(()) => {}
            Err(CalError::Unauthorized) => {
                tracing::warn!("google calendar refused a newly refreshed token on a cancel");
                return Ok(unavailable());
            }
            Err(e) => {
                tracing::warn!(reason = %e, "meeting cancel failed");
                return Ok(unavailable());
            }
        }
    }
    record_cancel(&state, me, &m, &person, &zone, now, false).await?;
    forget_recheck(id);
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// The portal's side of a cancel: the meeting, its reminders, an entry on the lead's history.
/// `in_google`: it was cancelled in Google Calendar itself, and the entry says so.
async fn record_cancel(
    state: &AppState,
    me: UserId,
    m: &MeetingRow,
    person: &PersonRow,
    zone: &str,
    now: DateTime<Utc>,
    in_google: bool,
) -> Result<(), ApiError> {
    let id = m.id;
    let person_id = SalesPersonId(m.person_id);
    let studio = StudioId(m.studio_id);
    let when = when_label(m.at, zone);
    let (summary, data) = if in_google {
        (
            format!("Meeting cancelled in Google ({when})"),
            json!({ "meeting_id": id, "cancelled": true, "in_google": true }),
        )
    } else {
        (
            format!("Meeting cancelled ({when})"),
            json!({ "meeting_id": id, "cancelled": true }),
        )
    };
    with_user(&state.db, me, async |c| {
        meetings::cancel(c, id).await?.ok_or(ApiError::NotFound)?;
        reminders::cancel_meeting(c, id, now).await?;
        timeline::add(
            c,
            studio,
            &NewEntry {
                person: person_id,
                at: now,
                actor: Some(me),
                kind: EntryKind::Meeting,
                summary,
                data,
                ref_id: Some(id),
            },
        )
        .await?;
        people::hint_person(c, studio, person.owner(), person_id).await?;
        Ok::<_, ApiError>(())
    })
    .await
}

/// `POST /api/sales/meetings/{id}/from-google {take}`: the portal takes what Google Calendar
/// has for a meeting changed there (30 Dec), read again here (never the screen's copy). `time`:
/// the meeting moves to Google's time and length as a move does (the lead's meeting time, the
/// reminders, an entry on its history), but nothing is sent to Google, which has it already, and
/// nobody is told. `cancelled`: the meeting is cancelled as Cancel does, without asking Google
/// to delete what is gone. Only who may move it (`409 not_your_calendar`). `409 google_unchanged`
/// when Google and the portal agree; `409 google_cancelled` for `time` when it was cancelled
/// there; `409 google_not_cancelled` for `cancelled` when it is still on; `409
/// google_account_changed` when the event is not on the holder's calendar and that calendar is
/// another Google account's than the one it was booked on; `409 meeting_changed` when it was
/// moved or its guests changed here meanwhile; `422 in_the_past` when
/// Google's time has passed; `422 invalid_length` for a length the portal does not book; `503`
/// when Google cannot be asked.
#[utoipa::path(
    post, path = "/api/sales/meetings/{id}/from-google", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = MeetingFromGoogleBody,
    responses((status = 200, body = MeetingOut), (status = 204), (status = 404), (status = 409), (status = 422), (status = 503))
)]
async fn take_from_google(
    State(state): State<AppState>,
    user: SalesUser,
    Path(raw): Path<String>,
    body: Result<Json<MeetingFromGoogleBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let id = path_id(&raw)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let me = user.0.user_id;
    let now = state.clock.now();
    let see_all = can(&user.0, Cap::SalesSeeAll, None);
    let (m, person, name, zone) = match my_meeting(&state, me, see_all, id).await? {
        Ok(x) => x,
        Err(code) => return Ok(refused(code)),
    };
    if m.confirmed_at.is_none() {
        return Ok(refused("not_confirmed"));
    }
    let Some(event) = m.calendar_event_id.clone() else {
        return Ok(refused("google_unchanged"));
    };
    let studio = StudioId(m.studio_id);
    let holder = UserId(m.rep_id);
    let ctx = holder_ctx(me, holder, studio);
    let side = match read_event(&state, me, holder, ctx, &event).await? {
        Ok(side) => side,
        Err(answer) => return Ok(answer),
    };
    // No event on the holder's calendar: gone, unless that calendar is another Google account's
    // than the one the meeting was booked on (review, 30 Dec: the client's invitation would stay
    // live while the portal stopped its reminders).
    let mut same = true;
    if side == GoogleSide::Missing {
        let organizer = with_user(&state.db, me, async |c| booked_organizer(c, id).await).await?;
        same = holder_account(&state, ctx, holder)
            .await?
            .is_some_and(|(email, connected_at)| {
                same_calendar(&email, connected_at, organizer.as_deref(), m.created_at)
            });
        if !same {
            return Ok(refused("google_account_changed"));
        }
    }
    let (at, minutes) = match (body.take, google_says(&side, m.at, m.minutes, same)) {
        (_, None) => return Ok(refused("google_unchanged")),
        (FromGoogleTake::Cancelled, Some(GoogleSays::Cancelled)) => {
            record_cancel(&state, me, &m, &person, &zone, now, true).await?;
            forget_recheck(id);
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
        (FromGoogleTake::Cancelled, Some(GoogleSays::Moved { .. })) => {
            return Ok(refused("google_not_cancelled"));
        }
        (FromGoogleTake::Time, Some(GoogleSays::Cancelled)) => {
            return Ok(refused("google_cancelled"));
        }
        (FromGoogleTake::Time, Some(GoogleSays::Moved { at, minutes })) => (at, minutes),
    };
    if !(MEETING_MIN_MINUTES..=MEETING_MAX_MINUTES).contains(&minutes) {
        return Err(ApiError::Unprocessable("invalid_length"));
    }
    if at <= now {
        return Err(ApiError::Unprocessable("in_the_past"));
    }
    let person_id = SalesPersonId(m.person_id);
    // The guests stay as they are: Google's list is not read into the portal.
    let attendees: Vec<String> = serde_json::from_value(m.attendees.clone()).unwrap_or_default();
    let (row, due, reps) = with_user(&state.db, me, async |c| {
        // The lead, then the meeting, as Book and Move take them; a Move or Edit guests made since
        // the meeting was read is never overwritten (review, 30 Dec).
        lock_person(c, person_id).await?;
        let now_row = meetings::get(c, id).await?.ok_or(ApiError::NotFound)?;
        if now_row.state != m.state
            || now_row.at != m.at
            || now_row.minutes != m.minutes
            || now_row.attendees != m.attendees
        {
            return Err(ApiError::Conflict("meeting_changed"));
        }
        let moved = meetings::move_to(c, id, at, minutes, &attendees)
            .await?
            .ok_or(ApiError::NotFound)?;
        meetings::follow_move(c, person_id, id, m.at, at, now).await?;
        timeline::add(
            c,
            studio,
            &NewEntry {
                person: person_id,
                at: now,
                actor: Some(me),
                kind: EntryKind::Meeting,
                summary: format!(
                    "Meeting moved to {} (changed in Google)",
                    when_label(at, &zone)
                ),
                data: json!({
                    "meeting_id": id, "from": m.at, "at": at, "minutes": minutes,
                    "from_google": true
                }),
                ref_id: Some(id),
            },
        )
        .await?;
        reminders::sync(c, studio, &moved, now).await?;
        people::hint_person(c, studio, person.owner(), person_id).await?;
        let due = reminders::of_meetings(c, &[id]).await?;
        let reps = db::sales::access::sales_reps(c, StudioId(person.studio_id)).await?;
        Ok::<_, ApiError>((moved, due, reps))
    })
    .await?;
    forget_recheck(id);
    let out = meeting_out(row, me, &person, &name, &zone, &due, &reps, see_all);
    Ok(Json(out).into_response())
}

/// `DELETE /api/sales/meetings/{id}/reminders/{reminder_id}` (`sales.settings`: the schedule
/// is the sales manager's, not the rep's): this reminder of this meeting does not go. `404`
/// when it is not one still to go.
#[utoipa::path(
    delete, path = "/api/sales/meetings/{id}/reminders/{reminder_id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path), ("reminder_id" = Uuid, Path)),
    responses((status = 204), (status = 404))
)]
async fn cancel_reminder(
    State(state): State<AppState>,
    user: SalesUser,
    Path((raw, raw_reminder)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    user.require(Cap::SalesSettings)?;
    let id = path_id(&raw)?;
    let reminder = path_id(&raw_reminder)?;
    let me = user.0.user_id;
    let studio = user.0.studio_id;
    let now = state.clock.now();
    with_user(&state.db, me, async |c| {
        let m = meetings::get(c, id).await?.ok_or(ApiError::NotFound)?;
        let row = reminders::cancel_one(c, id, reminder, now)
            .await?
            .ok_or(ApiError::NotFound)?;
        let channel = ReminderChannel::parse(&row.channel).map_or("", ReminderChannel::words);
        let person = SalesPersonId(m.person_id);
        timeline::add(
            c,
            studio,
            &NewEntry {
                person,
                at: now,
                actor: Some(me),
                kind: EntryKind::Meeting,
                summary: format!("Meeting reminder {channel} cancelled ({})", row.label),
                data: json!({ "meeting_id": id, "reminder": true }),
                ref_id: Some(id),
            },
        )
        .await?;
        let owner = people::person(c, person).await?.and_then(|p| p.owner());
        people::hint_person(c, studio, owner, person).await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        status,
        connect,
        callback,
        disconnect,
        email_view,
        get_profile,
        put_profile,
        send_email,
        list_templates,
        save_templates,
        upload_file,
        remove_file,
        open_file,
        book_meeting,
        list_meetings,
        move_meeting,
        cancel_meeting,
        take_from_google,
        cancel_reminder
    ),
    components(schemas(
        GoogleStatus,
        EmailView,
        EmptyField,
        EmailProfile,
        EmailThreadOut,
        EmailMessageOut,
        EmailTemplateChoice,
        EmailSendBody,
        SentEmail,
        EmailSending,
        EmailTemplateOut,
        EmailTemplateFile,
        EmailTemplateIn,
        EmailTemplatesBody,
        MeetingBookBody,
        MeetingMoveBody,
        MeetingOut,
        MeetingReminderOut,
        MeetingGuest,
        MeetingList,
        MeetingTeamMember,
        MeetingGoogleChange,
        MeetingFromGoogleBody,
        FromGoogleTake
    ))
)]
pub struct Doc;

#[cfg(test)]
mod tests {
    use super::*;
    use providers::gcal::{Calendar, FakeCalendar};

    fn ev() -> NewEvent {
        let start = chrono::Utc::now();
        NewEvent {
            summary: "Xperienz and Brightleaf".into(),
            description: Some("Call".into()),
            start,
            end: start + chrono::Duration::minutes(30),
            time_zone: "Asia/Kolkata".into(),
            attendees: vec![],
            organizer: None,
            request_id: "r1".into(),
            id: None,
        }
    }

    #[tokio::test]
    async fn a_failed_save_cancels_the_event_google_made() {
        let cal = FakeCalendar::new();
        let token = "fake-access.ravi@xperie.nz.1";
        let made = cal.create(token, &ev()).await.unwrap();
        let r: Result<(), ApiError> =
            cancel_if_failed(Err(ApiError::NotFound), &cal, token, &made.id).await;
        assert!(r.is_err());
        assert!(cal.events()[0].cancelled);

        let kept = cal.create(token, &ev()).await.unwrap();
        let r = cancel_if_failed(Ok(7), &cal, token, &kept.id).await;
        assert_eq!(r.ok(), Some(7));
        assert!(!cal.events()[1].cancelled);
    }

    /// Round 6 (3.4): one rep's Calendar limits are their own alert, naming them, one per rep.
    #[test]
    fn an_accounts_calendar_limits_name_the_rep() {
        let rep = UserId(uuid::Uuid::nil());
        let a = calendar_account_limit_alert(rep, "Ravi Rep", "https://studio.example/");
        assert_eq!(a.dedupe_key, format!("calendar_limit:{rep}"));
        assert!(a.detail.contains("Ravi Rep"), "{}", a.detail);
        assert!(a.detail.contains("within a day"), "{}", a.detail);
        assert!(!a.detail.contains("quota"), "{}", a.detail);
        assert!(
            a.detail.ends_with(&format!(
                "https://studio.example/settings/people/{rep}/data"
            )),
            "{}",
            a.detail
        );
        assert!(
            calendar_account_limit_alert(rep, " ", "x")
                .detail
                .starts_with("One rep")
        );
    }

    /// 30 Dec: Google's event against the portal's meeting. The same time and length (to the
    /// second) is no change; another time or length is, with Google's; deleted there is
    /// cancelled; an answer without a time (an all-day event) says nothing.
    #[test]
    fn google_and_the_portal_are_compared_to_the_second() {
        use chrono::TimeZone;
        let at = Utc.with_ymd_and_hms(2026, 12, 31, 8, 30, 0).unwrap();
        let live = |start: DateTime<Utc>, minutes: i64| GoogleSide::Live {
            start: Some(start),
            end: Some(start + Duration::minutes(minutes)),
        };
        assert_eq!(google_says(&live(at, 30), at, 30, true), None);
        assert_eq!(
            google_says(&live(at, 30), at + Duration::milliseconds(400), 30, true),
            None
        );
        let pm = at + Duration::hours(12);
        assert_eq!(
            google_says(&live(pm, 30), at, 30, true),
            Some(GoogleSays::Moved {
                at: pm,
                minutes: 30
            })
        );
        assert_eq!(
            google_says(&live(at, 45), at, 30, true),
            Some(GoogleSays::Moved { at, minutes: 45 })
        );
        assert_eq!(
            google_says(&GoogleSide::Cancelled, at, 30, false),
            Some(GoogleSays::Cancelled)
        );
        // Not on the calendar: cancelled only on the calendar it was booked on.
        assert_eq!(
            google_says(&GoogleSide::Missing, at, 30, true),
            Some(GoogleSays::Cancelled)
        );
        assert_eq!(google_says(&GoogleSide::Missing, at, 30, false), None);
        let no_time = GoogleSide::Live {
            start: None,
            end: None,
        };
        assert_eq!(google_says(&no_time, at, 30, true), None);
        assert_eq!(
            GoogleSays::Cancelled.out(),
            MeetingGoogleChange {
                cancelled: true,
                at: None,
                minutes: None
            }
        );
    }

    /// Review, 30 Dec: the calendar read now is the meeting's own when its address is the
    /// organizer recorded at booking (any case); for an older booking, when the connection is no
    /// newer than the booking.
    #[test]
    fn a_calendar_is_the_meetings_own_by_its_organizer_or_its_age() {
        use chrono::TimeZone;
        let booked = Utc.with_ymd_and_hms(2026, 12, 20, 8, 0, 0).unwrap();
        let before = booked - Duration::days(3);
        let after = booked + Duration::days(3);
        assert!(same_calendar(
            "Ravi@xperie.nz",
            after,
            Some("ravi@xperie.nz"),
            booked
        ));
        assert!(!same_calendar(
            "ravi.k@gmail.example",
            before,
            Some("ravi@xperie.nz"),
            booked
        ));
        assert!(same_calendar("ravi@xperie.nz", before, None, booked));
        assert!(same_calendar("ravi@xperie.nz", booked, None, booked));
        assert!(!same_calendar("ravi@xperie.nz", after, None, booked));
    }

    /// A read-back is kept a minute for the same time and length, and forgotten on a change.
    #[test]
    fn a_read_back_is_kept_a_minute_for_the_same_time() {
        use chrono::TimeZone;
        let id = Uuid::now_v7();
        let at = Utc.with_ymd_and_hms(2027, 1, 4, 20, 30, 0).unwrap();
        let now = Utc.with_ymd_and_hms(2026, 12, 30, 4, 30, 0).unwrap();
        assert_eq!(recalled(id, at, 30, now), None);
        remember(
            id,
            Seen {
                at,
                minutes: 30,
                read_at: now,
                says: Some(GoogleSays::Cancelled),
            },
        );
        let soon = now + Duration::seconds(59);
        assert_eq!(
            recalled(id, at, 30, soon),
            Some(Some(GoogleSays::Cancelled))
        );
        assert_eq!(recalled(id, at, 45, soon), None);
        assert_eq!(recalled(id, at + Duration::hours(1), 30, soon), None);
        assert_eq!(recalled(id, at, 30, now + Duration::seconds(60)), None);
        forget_recheck(id);
        assert_eq!(recalled(id, at, 30, soon), None);
    }
}
