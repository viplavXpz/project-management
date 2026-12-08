//! Connect Google, email, meetings (lane E; design §8.5, §8.8). Path prefixes
//! `/api/sales/google`, `/api/sales/email`, `/api/sales/meetings`.
//!
//! Connect Google is a consent of its own, separate from the portal's Google sign-in: offline
//! access to sending mail, reading mail and calendar events, for the signed-in rep's own Google
//! account (the same address as their portal account; anything else is refused and nothing is
//! kept). Tokens are sealed at once and never leave the server.

use axum::{
    Router,
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use db::sales::google::connections::{self, NewConnection};
use db::tx::with_user;
use domain::ids::{StudioId, UserId};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;

use super::SalesUser;
use crate::sales_deps::google::{TokenKey, redirect_uri, seal};
use crate::{AppState, cookies, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sales/google", get(status).delete(disconnect))
        .route("/api/sales/google/connect", get(connect))
        .route("/api/sales/google/callback", get(callback))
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
const SETTINGS_PAGE: &str = "/sales/settings";

/// The connection as the rep sees it. Never a token.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct GoogleStatus {
    /// `not_set_up` (no token key or Google client on this server), `not_connected`,
    /// `connected` or `needs_reconnect`.
    pub state: String,
    /// The connected Google address.
    pub email: Option<String>,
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

/// A same-origin page of the sales area to come back to; anything else is the settings page.
fn sales_return_to(raw: Option<&str>) -> String {
    let path = auth::google::sanitize_return_to(raw);
    if path.starts_with("/sales/") || path == "/sales" {
        path
    } else {
        format!("{SETTINGS_PAGE}#email")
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
    found(&with_outcome(&format!("{SETTINGS_PAGE}#email"), outcome), set_cookies)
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
        }));
    }
    let me = user.0.user_id;
    let row = with_user(&state.db, me, async |c| connections::get(c, me).await).await?;
    Ok(axum::Json(match row {
        None => GoogleStatus {
            state: "not_connected".into(),
            email: None,
        },
        Some(r) => GoogleStatus {
            state: r.state.clone(),
            email: Some(r.email),
        },
    }))
}

#[derive(Deserialize)]
struct ConnectQuery {
    return_to: Option<String>,
}

/// `GET /api/sales/google/connect?return_to=/sales/…`: `302` to Google's consent page (offline
/// access, a fresh consent, exactly the three scopes, the rep's own address as the hint), with a
/// signed state cookie bound to the rep. The rep comes back to `return_to` (a sales page; default
/// the settings page's Email section) with `?google=<outcome>`. Without email set up: straight
/// back with `google=not_set_up`.
#[utoipa::path(
    get, path = "/api/sales/google/connect", tag = "sales",
    security(("session" = [])),
    params(("return_to" = Option<String>, Query, description = "A sales page to come back to")),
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
/// `/sales/settings?google=connected#email`. Otherwise nothing is stored and the outcome is one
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
        open_attempt(&c, state.config.otp_hmac_secret.as_bytes(), state.clock.now())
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
    let (portal_email, _) = with_user(&state.db, me, async |c| connections::me(c, me).await).await?;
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

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(status, connect, callback, disconnect),
    components(schemas(GoogleStatus))
)]
pub struct Doc;
