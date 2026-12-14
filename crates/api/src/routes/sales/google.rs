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
    response::{IntoResponse, Response},
    routing::{get, patch, post},
};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Duration, Utc};
use db::sales::attachments::{self, AttachmentKind};
use db::sales::google::connections::{self, ConnectionRow, NewConnection};
use db::sales::google::meetings::{self, MeetingRow};
use db::sales::google::templates;
use db::sales::google::threads::{self, Reservation};
use db::sales::people::{self, CompanyRow, PersonRow, SetStatusError};
use db::sales::{inbox, timeline};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::{StudioId, UserId};
use domain::sales::google::meetings::{copy_text, when_label};
use domain::sales::google::templates::{TemplateVars, first_name, render};
use domain::sales::ids::{SalesCompanyId, SalesPersonId};
use domain::sales::inbox::Channel;
use domain::sales::settings::RepDayKey;
use domain::sales::status::SetStatus;
use domain::sales::timeline::{EntryKind, NewEntry};
use hmac::{Hmac, Mac};
use providers::gcal::{CalError, NewEvent};
use providers::gmail::{MailError, OutAttachment, OutMail};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use uuid::Uuid;

use super::SalesUser;
use crate::sales_deps::google::{
    Ctx, GoogleAuthError, TokenKey, access_token, mark_needs_reconnect, redirect_uri, seal,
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
            "/api/sales/email/templates/{id}/attachment",
            post(upload_brochure).layer(DefaultBodyLimit::max(BROCHURE_MAX_BYTES + 1024)),
        )
        .route("/api/sales/email/{person_id}", get(email_view))
        .route("/api/sales/email/{person_id}/send", post(send_email))
        .route("/api/sales/email/{person_id}/brochure", post(send_brochure))
        .route("/api/sales/meetings", get(list_meetings).post(book_meeting))
        .route(
            "/api/sales/meetings/{id}",
            patch(move_meeting).delete(cancel_meeting),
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

/// Largest brochure file (PDF).
pub const BROCHURE_MAX_BYTES: usize = 15 * 1024 * 1024;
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

fn vars_for(person: &PersonRow, company: Option<&CompanyRow>, rep_name: &str) -> TemplateVars {
    TemplateVars {
        first_name: first_name(&person.name),
        company: company.map(|c| c.name.clone()),
        rep_name: Some(rep_name.to_string()),
    }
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
    /// `email` or `brochure`.
    pub kind: String,
    pub name: String,
    pub subject: String,
    pub body: String,
    /// Tokens the template uses that the tool does not know (left as written).
    pub unknown_tokens: Vec<String>,
    pub has_attachment: bool,
    /// The template an Email next action opens with.
    pub for_follow_ups: bool,
    pub link: Option<String>,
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
        let (_, my_name) = connections::me(c, me).await?;
        let threads = threads::threads_for(c, id, THREADS_SHOWN).await?;
        let ids: Vec<Uuid> = threads.iter().map(|t| t.id).collect();
        let mut messages = threads::messages_of(c, &ids, MESSAGES_PER_THREAD).await?;
        let templates = templates::list(c, true).await?;
        let vars = vars_for(&person, company.as_ref(), &my_name);
        let why_not = person_block(&person).or_else(|| connection_block(&state, row.as_ref()));
        let google = GoogleStatus {
            state: match &row {
                _ if !set_up => "not_set_up".into(),
                None => "not_connected".into(),
                Some(r) => r.state.clone(),
            },
            email: row.as_ref().map(|r| r.email.clone()),
        };
        Ok::<_, ApiError>(EmailView {
            can_send: why_not.is_none(),
            why_not: why_not.map(str::to_string),
            name: person.name.clone(),
            address: person.email.clone(),
            google,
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
                        kind: t.kind,
                        name: t.name,
                        subject: r.subject,
                        body: r.body,
                        unknown_tokens: r.unknown,
                        has_attachment: t.attachment_id.is_some(),
                        for_follow_ups: t.for_follow_ups,
                        link: t.link,
                    }
                })
                .collect(),
        })
    })
    .await?;
    Ok(Json(view))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailSendBody {
    pub subject: String,
    pub body: String,
    /// A thread of the caller's own (reply in it).
    #[serde(default)]
    pub thread_id: Option<Uuid>,
    /// The template it started from (recorded only).
    #[serde(default)]
    pub template_id: Option<Uuid>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailBrochureBody {
    pub template_id: Uuid,
}

/// A sent email.
#[derive(Debug, Serialize, Deserialize, utoipa::ToSchema)]
pub struct SentEmail {
    pub id: Uuid,
    pub thread_id: Uuid,
    /// The address it went to.
    pub to: String,
    /// It did the lead's Email next action that was due, which is now cleared: the page asks
    /// "What next?" (CRM feedback, 14 Dec).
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

/// What one send carries.
struct Outgoing {
    subject: String,
    body: String,
    thread: Option<Uuid>,
    attachments: Vec<OutAttachment>,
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

/// Send `out` to `person` from the caller's own mailbox, and record it: the message in its
/// thread, a timeline entry, the email Inbox flag cleared. `Idempotency-Key`: the same key
/// sends once and answers the first answer again.
async fn deliver(
    state: &AppState,
    me: UserId,
    person: SalesPersonId,
    key: Option<String>,
    out: Outgoing,
) -> Result<Response, ApiError> {
    let now = state.clock.now();
    let before = with_user(&state.db, me, async |c| {
        let Some(p) = people::person(c, person).await? else {
            return Err(ApiError::NotFound);
        };
        if let Some(code) = person_block(&p) {
            return Ok(Before::Refuse(code));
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
        if let Some(k) = &key {
            match threads::reserve_send(c, studio, me, k, person, now).await? {
                Reservation::New => {}
                Reservation::InProgress => return Ok(Before::InProgress),
                Reservation::Done(a) => return Ok(Before::Replay(a)),
            }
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
    let release = async || {
        if let Some(k) = &key {
            let _ = with_user(&state.db, me, async |c| threads::drop_send(c, me, k).await).await;
        }
    };
    let token = match access_token(state, Ctx::User(me), me).await {
        Ok(t) => t,
        Err(GoogleAuthError::Db(e)) => {
            release().await;
            return Err(e.into());
        }
        Err(GoogleAuthError::Unavailable(_)) => {
            release().await;
            return Ok(unavailable());
        }
        Err(e) => {
            release().await;
            return Ok(refused(e.code()));
        }
    };
    let mail = OutMail {
        from_name: ready.from_name.clone(),
        from_addr: ready.from_addr.clone(),
        to: vec![ready.to.clone()],
        subject: out.subject.clone(),
        body_text: out.body.clone(),
        thread_id: ready.gmail_thread.clone(),
        in_reply_to: ready.in_reply_to.clone(),
        attachments: out.attachments,
    };
    let sent = match state.sales.google.mail.send(&token, &mail).await {
        Ok(s) => s,
        Err(MailError::Unauthorized) => {
            mark_needs_reconnect(state, Ctx::User(me), me, "revoked").await?;
            release().await;
            return Ok(refused("needs_reconnect"));
        }
        Err(e) => {
            tracing::warn!(reason = %e, "email send failed");
            release().await;
            return Ok(unavailable());
        }
    };
    let studio = ready.studio;
    let answer = with_user(&state.db, me, async |c| {
        let thread =
            threads::upsert_thread(c, studio, person, me, &sent.thread_id, &out.subject, now)
                .await?;
        let snippet: String = out.body.chars().take(200).collect();
        let msg = threads::insert_message(
            c,
            studio,
            thread,
            &threads::NewMessage {
                direction: "out",
                gmail_message_id: &sent.id,
                rfc_message_id: None,
                from_addr: &ready.from_addr,
                to_addrs: std::slice::from_ref(&ready.to),
                at: now,
                snippet: &snippet,
                body_text: &out.body,
                has_attachments: !mail.attachments.is_empty(),
            },
        )
        .await?
        .ok_or(ApiError::Internal("sent message already stored"))?;
        let mut data = out.data.clone();
        data["thread_id"] = json!(thread);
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
        inbox::clear(c, person, Channel::Email, now).await?;
        let zone = rep_zone(c, me).await?;
        let today = now
            .with_timezone(
                &zone
                    .parse::<chrono_tz::Tz>()
                    .unwrap_or(chrono_tz::Asia::Kolkata),
            )
            .date_naive();
        let cleared = people::clear_due_action(
            c,
            person,
            domain::sales::status::FollowUpAction::Email,
            today,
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
        if let Some(k) = &key {
            threads::finish_send(c, me, k, &answer).await?;
        }
        Ok::<_, ApiError>(answer)
    })
    .await?;
    Ok(created(answer, false))
}

/// `POST /api/sales/email/{person_id}/send`: send from the caller's own Google mailbox.
/// `409 {code}`: `not_set_up`, `not_connected`, `needs_reconnect`, `no_email`, `opted_out`,
/// `bounced`, `request_in_progress`.
#[utoipa::path(
    post, path = "/api/sales/email/{person_id}/send", tag = "sales",
    security(("session" = [])),
    params(("person_id" = Uuid, Path), ("Idempotency-Key" = Option<String>, Header)),
    request_body = EmailSendBody,
    responses((status = 201, body = SentEmail), (status = 404), (status = 409), (status = 422), (status = 503))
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
    let summary = format!("Email sent: {subject}");
    deliver(
        &state,
        user.0.user_id,
        person,
        key,
        Outgoing {
            subject,
            body: body.body,
            thread: body.thread_id,
            attachments: Vec::new(),
            summary,
            data: json!({ "direction": "out", "template_id": body.template_id }),
        },
    )
    .await
}

/// `POST /api/sales/email/{person_id}/brochure {template_id}`: send a brochure template, filled
/// in, with its file or link. `422 brochure_has_no_file` until one is uploaded or linked.
#[utoipa::path(
    post, path = "/api/sales/email/{person_id}/brochure", tag = "sales",
    security(("session" = [])),
    params(("person_id" = Uuid, Path), ("Idempotency-Key" = Option<String>, Header)),
    request_body = EmailBrochureBody,
    responses((status = 201, body = SentEmail), (status = 404), (status = 409), (status = 422), (status = 503))
)]
async fn send_brochure(
    State(state): State<AppState>,
    user: SalesUser,
    Path(raw): Path<String>,
    headers: HeaderMap,
    body: Result<Json<EmailBrochureBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let person = SalesPersonId(path_id(&raw)?);
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let key = idempotency_key(&headers)?;
    let me = user.0.user_id;
    let (template, rendered, file) = with_user(&state.db, me, async |c| {
        let t = templates::get(c, body.template_id)
            .await?
            .filter(|t| t.kind == "brochure" && t.active)
            .ok_or(ApiError::NotFound)?;
        let p = people::person(c, person).await?.ok_or(ApiError::NotFound)?;
        let company = match p.company_id {
            Some(co) => people::company(c, SalesCompanyId(co)).await?,
            None => None,
        };
        let (_, my_name) = connections::me(c, me).await?;
        let rendered = render(
            &t.subject,
            &t.body,
            &vars_for(&p, company.as_ref(), &my_name),
        );
        let file = match t.attachment_id {
            Some(a) => attachments::get(c, a).await?,
            None => None,
        };
        Ok::<_, ApiError>((t, rendered, file))
    })
    .await?;
    if file.is_none() && template.link.is_none() {
        return Err(ApiError::Unprocessable("brochure_has_no_file"));
    }
    let mut files = Vec::new();
    if let Some(f) = &file
        && f.bytes > 0
    {
        let data = state
            .storage
            .get_range(&f.object_key, 0, (f.bytes - 1) as u64)
            .await?;
        files.push(OutAttachment {
            file_name: f.file_name.clone(),
            content_type: f.content_type.clone(),
            data: data.to_vec(),
        });
    }
    let mut text = rendered.body;
    if let Some(link) = &template.link
        && !text.contains(link.as_str())
    {
        text.push_str("\n\n");
        text.push_str(link);
    }
    let subject = if rendered.subject.trim().is_empty() {
        template.name.clone()
    } else {
        rendered.subject.trim().to_string()
    };
    deliver(
        &state,
        me,
        person,
        key,
        Outgoing {
            subject,
            body: text,
            thread: None,
            attachments: files,
            summary: format!("Brochure sent: {}", template.name),
            data: json!({ "direction": "out", "template_id": template.id, "brochure": true }),
        },
    )
    .await
}

// ---------------------------------------------------------------------------------------------
// Templates (sales.settings)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailTemplateFile {
    pub id: Uuid,
    pub file_name: String,
    pub bytes: i64,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct EmailTemplateOut {
    pub id: Uuid,
    /// `email` or `brochure`.
    pub kind: String,
    pub name: String,
    pub subject: String,
    pub body: String,
    pub link: Option<String>,
    /// The template an Email next action opens with (CRM feedback, 14 Dec).
    pub for_follow_ups: bool,
    pub active: bool,
    pub file: Option<EmailTemplateFile>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailTemplateIn {
    /// Absent: a new template.
    #[serde(default)]
    pub id: Option<Uuid>,
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default = "yes")]
    /// Ticking it unticks any other.
    #[serde(default)]
    pub for_follow_ups: bool,
    pub active: bool,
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
    let mut out = Vec::new();
    for t in templates::list(c, false).await? {
        let file = match t.attachment_id {
            Some(a) => attachments::get(c, a).await?.map(|f| EmailTemplateFile {
                id: f.id,
                file_name: f.file_name,
                bytes: f.bytes,
            }),
            None => None,
        };
        out.push(EmailTemplateOut {
            id: t.id,
            kind: t.kind,
            name: t.name,
            subject: t.subject,
            body: t.body,
            link: t.link,
            for_follow_ups: t.for_follow_ups,
            active: t.active,
            file,
        });
    }
    Ok(out)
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

fn valid_link(link: &str) -> bool {
    (link.starts_with("https://") || link.starts_with("http://"))
        && link.len() <= 2000
        && !link.chars().any(char::is_whitespace)
}

/// `PUT /api/sales/email/templates {templates}` (`sales.settings`): create (no `id`) or change
/// each template; answers every template. A template is never deleted, only made inactive.
#[utoipa::path(
    put, path = "/api/sales/email/templates", tag = "sales",
    security(("session" = [])),
    request_body = EmailTemplatesBody,
    responses((status = 200, body = Vec<EmailTemplateOut>), (status = 404), (status = 409), (status = 422))
)]
async fn save_templates(
    State(state): State<AppState>,
    user: SalesUser,
    body: Result<Json<EmailTemplatesBody>, JsonRejection>,
) -> Result<Json<Vec<EmailTemplateOut>>, ApiError> {
    user.require(Cap::SalesSettings)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.templates.len() > 50 {
        return Err(ApiError::Unprocessable("too_many_templates"));
    }
    for t in &body.templates {
        let name = t.name.trim();
        if !matches!(t.kind.as_str(), "email" | "brochure")
            || name.is_empty()
            || name.chars().count() > 120
            || t.subject.chars().count() > SUBJECT_MAX_CHARS
            || t.body.chars().count() > BODY_MAX_CHARS
            || t.link.as_deref().is_some_and(|l| !valid_link(l.trim()))
        {
            return Err(ApiError::Unprocessable("invalid_template"));
        }
    }
    let me = user.0.user_id;
    let now = state.clock.now();
    let studio = user.0.studio_id;
    let out = with_user(&state.db, me, async |c| {
        for t in &body.templates {
            let link = t.link.as_deref().map(str::trim).filter(|l| !l.is_empty());
            let saved = templates::save(
                c,
                studio,
                &templates::TemplateInput {
                    id: t.id,
                    kind: &t.kind,
                    name: t.name.trim(),
                    subject: t.subject.trim(),
                    body: &t.body,
                    link,
                    active: t.active,
                    for_follow_ups: t.for_follow_ups,
                },
                now,
            )
            .await;
            match saved {
                Ok(Some(_)) => {}
                Ok(None) => return Err(ApiError::NotFound),
                Err(e) if is_unique(&e) => return Err(ApiError::Conflict("name_taken")),
                Err(e) => return Err(e.into()),
            }
        }
        templates_out(c).await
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

/// `POST /api/sales/email/templates/{id}/attachment?file_name=…` (`sales.settings`): the body is
/// the brochure PDF (`Content-Type: application/pdf`, at most 15 MB). Replaces the template's
/// file. `422 not_a_pdf`, `413 too_large`.
#[utoipa::path(
    post, path = "/api/sales/email/templates/{id}/attachment", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path), ("file_name" = Option<String>, Query)),
    request_body(content = Vec<u8>, content_type = "application/pdf"),
    responses((status = 200, body = EmailTemplateOut), (status = 404), (status = 413), (status = 422))
)]
async fn upload_brochure(
    State(state): State<AppState>,
    user: SalesUser,
    Path(raw): Path<String>,
    Query(q): Query<FileQuery>,
    headers: HeaderMap,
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
        return Ok((
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({ "error": "too_large" })),
        )
            .into_response());
    };
    let is_pdf_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/pdf"));
    if !is_pdf_type || !bytes.starts_with(b"%PDF-") {
        return Err(ApiError::Unprocessable("not_a_pdf"));
    }
    if bytes.len() > BROCHURE_MAX_BYTES {
        return Ok((
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({ "error": "too_large" })),
        )
            .into_response());
    }
    let mut name: String = q
        .file_name
        .as_deref()
        .unwrap_or("brochure.pdf")
        .chars()
        .filter(|c| !c.is_control() && !"/\\\"".contains(*c))
        .take(120)
        .collect();
    if name.trim().is_empty() {
        name = "brochure.pdf".into();
    }
    if !name.to_lowercase().ends_with(".pdf") {
        name.push_str(".pdf");
    }
    let now = state.clock.now();
    let studio = user.0.studio_id;
    let out = with_user(&state.db, me, async |c| {
        let row = attachments::create(
            c,
            &attachments::NewAttachment {
                studio,
                kind: AttachmentKind::Brochure,
                file_name: name.clone(),
                content_type: "application/pdf".into(),
                bytes: bytes.len() as i64,
                person: None,
                ref_id: Some(id),
                created_by: Some(me),
            },
        )
        .await?;
        put_bytes(&state, &row.object_key, &bytes, "application/pdf").await?;
        templates::set_attachment(c, id, row.id, now)
            .await?
            .ok_or(ApiError::NotFound)?;
        let all = templates_out(c).await?;
        Ok::<_, ApiError>(all.into_iter().find(|t| t.id == id))
    })
    .await?;
    Ok(Json(out.ok_or(ApiError::NotFound)?).into_response())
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
        .map_err(|_| ApiError::Internal("brochure temp file"))?;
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
    /// Send the person a calendar invitation (default true). With `false` a person with no
    /// address can still have a meeting.
    #[serde(default = "yes")]
    pub invite_person: bool,
    #[serde(default)]
    pub remarks: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MeetingMoveBody {
    #[serde(default)]
    pub at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub minutes: Option<i32>,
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
    pub attendees: Vec<String>,
    /// On the caller's own calendar (they can move or cancel it).
    pub mine: bool,
    /// The rep's zone, in which the copy text is written.
    pub rep_time_zone: String,
    /// Ready to paste into WhatsApp.
    pub copy_text: String,
}

/// A sales colleague who can join a meeting.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MeetingTeamMember {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MeetingList {
    pub person_time_zone: Option<String>,
    pub meetings: Vec<MeetingOut>,
    /// Colleagues who can be invited (the sales team, without the caller).
    pub team: Vec<MeetingTeamMember>,
}

#[derive(Deserialize)]
struct MeetingQuery {
    person_id: Option<String>,
}

/// The rep's own zone ("day.rep" setting).
async fn rep_zone(c: &mut sqlx::PgConnection, rep: UserId) -> Result<String, sqlx::Error> {
    Ok(db::sales::settings::rep_get::<RepDayKey>(c, rep)
        .await?
        .time_zone)
}

fn meeting_out(
    m: MeetingRow,
    me: UserId,
    person: &PersonRow,
    rep_name: &str,
    rep_tz: &str,
) -> MeetingOut {
    let copy_text = copy_text(
        first_name(&person.name).as_deref(),
        m.at,
        rep_tz,
        person.time_zone.as_deref(),
        m.meet_url.as_deref(),
        rep_name,
    );
    MeetingOut {
        id: m.id,
        person_id: m.person_id,
        rep_id: m.rep_id,
        at: m.at,
        minutes: m.minutes,
        meet_url: m.meet_url,
        state: m.state,
        attendees: serde_json::from_value(m.attendees).unwrap_or_default(),
        mine: m.rep_id == me.as_uuid(),
        rep_time_zone: rep_tz.to_string(),
        copy_text,
    }
}

fn event_for(
    person: &PersonRow,
    company: Option<&CompanyRow>,
    at: DateTime<Utc>,
    minutes: i32,
    zone: &str,
    attendees: Vec<String>,
    remarks: Option<&str>,
) -> NewEvent {
    let who = company.map(|c| c.name.as_str()).unwrap_or(&person.name);
    let mut description = format!("Call with {}", person.name);
    if let Some(c) = company {
        description.push_str(&format!(", {}", c.name));
    }
    description.push('.');
    if let Some(r) = remarks.filter(|r| !r.trim().is_empty()) {
        description.push_str("\n\n");
        description.push_str(r.trim());
    }
    NewEvent {
        summary: format!("Xperienz and {who}"),
        description,
        start: at,
        end: at + Duration::minutes(minutes as i64),
        time_zone: zone.to_string(),
        attendees,
        request_id: Uuid::now_v7().to_string(),
    }
}

/// `POST /api/sales/meetings`: an event with a Google Meet link on the caller's own calendar,
/// invitations to the person and the chosen colleagues, status MS with the meeting time, a
/// timeline entry, and the ready text to copy. `409 {code}` as for email (nothing changes),
/// and `no_email` when the person has no address (book with `invite_person: false` instead).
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
        my_name: String,
        zone: String,
    }
    enum Pre {
        Refuse(&'static str),
        Go(Box<Booking>),
    }
    let pre = with_user(&state.db, me, async |c| {
        let Some(person) = people::person(c, person_id).await? else {
            return Err(ApiError::NotFound);
        };
        let company = match person.company_id {
            Some(co) => people::company(c, SalesCompanyId(co)).await?,
            None => None,
        };
        if body.invite_person
            && let Some(code) = person_block(&person)
        {
            return Ok(Pre::Refuse(code));
        }
        let row = connections::get(c, me).await?;
        if let Some(code) = connection_block(&state, row.as_ref()) {
            return Ok(Pre::Refuse(code));
        }
        let reps = db::sales::access::sales_reps(c, StudioId(person.studio_id)).await?;
        let mut attendees = Vec::new();
        if body.invite_person
            && let Some(e) = &person.email
        {
            attendees.push(e.to_lowercase());
        }
        for id in &body.team_user_ids {
            if *id == me.as_uuid() {
                continue;
            }
            let Some(rep) = reps.iter().find(|r| r.user_id.as_uuid() == *id) else {
                return Err(ApiError::Unprocessable("unknown_team_member"));
            };
            if let Some(e) = &rep.email
                && !attendees.contains(e)
            {
                attendees.push(e.clone());
            }
        }
        let (_, my_name) = connections::me(c, me).await?;
        let zone = rep_zone(c, me).await?;
        Ok::<_, ApiError>(Pre::Go(Box::new(Booking {
            person,
            company,
            attendees,
            my_name,
            zone,
        })))
    })
    .await?;
    let Booking {
        person,
        company,
        attendees,
        my_name,
        zone,
    } = match pre {
        Pre::Refuse(code) => return Ok(refused(code)),
        Pre::Go(x) => *x,
    };
    let token = match access_token(&state, Ctx::User(me), me).await {
        Ok(t) => t,
        Err(GoogleAuthError::Db(e)) => return Err(e.into()),
        Err(GoogleAuthError::Unavailable(_)) => return Ok(unavailable()),
        Err(e) => return Ok(refused(e.code())),
    };
    let ev = event_for(
        &person,
        company.as_ref(),
        body.at,
        body.minutes,
        &zone,
        attendees.clone(),
        remarks.as_deref(),
    );
    let made = match state.sales.google.calendar.create(&token, &ev).await {
        Ok(m) => m,
        Err(CalError::Unauthorized) => {
            mark_needs_reconnect(&state, Ctx::User(me), me, "revoked").await?;
            return Ok(refused("needs_reconnect"));
        }
        // Google said no (403: the Calendar API is off for the project, or a Workspace policy):
        // its own words, not "something went wrong" (CRM feedback, 14 Dec).
        Err(e @ CalError::Rejected { status: 403, .. }) => {
            tracing::warn!(reason = %e, "meeting booking failed");
            return Ok(refused("calendar_refused"));
        }
        Err(e) => {
            tracing::warn!(reason = %e, "meeting booking failed");
            return Ok(unavailable());
        }
    };
    let studio = StudioId(person.studio_id);
    let saved = with_user(&state.db, me, async |c| {
        let m = meetings::create(
            c,
            &meetings::NewMeeting {
                studio,
                person: person_id,
                rep: me,
                at: body.at,
                minutes: body.minutes,
                attendees: &attendees,
                meet_url: made.meet_url.as_deref(),
                calendar_event_id: Some(&made.id),
                now,
            },
        )
        .await?;
        people::set_status(
            c,
            me,
            person_id,
            &SetStatus {
                code: "MS".into(),
                follow_up_on: None,
                follow_up_time: None,
                meeting_at: Some(body.at),
                meeting_remarks: remarks.clone(),
                lost_reason: None,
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
                }),
                ref_id: Some(m.id),
            },
        )
        .await?;
        Ok::<_, ApiError>(m)
    })
    .await;
    // Google made the event but the portal could not keep the meeting: take the event back, so
    // "not booked" is true.
    let row = cancel_if_failed(saved, &*state.sales.google.calendar, &token, &made.id).await?;
    Ok((
        StatusCode::CREATED,
        Json(meeting_out(row, me, &person, &my_name, &zone)),
    )
        .into_response())
}

/// `GET /api/sales/meetings?person_id=`: the person's meetings, newest first. The tool keeps its
/// own time: a change made in Google Calendar itself is not read back.
#[utoipa::path(
    get, path = "/api/sales/meetings", tag = "sales",
    security(("session" = [])),
    params(("person_id" = Uuid, Query)),
    responses((status = 200, body = MeetingList), (status = 404))
)]
async fn list_meetings(
    State(state): State<AppState>,
    user: SalesUser,
    Query(q): Query<MeetingQuery>,
) -> Result<Json<MeetingList>, ApiError> {
    let person_id = SalesPersonId(path_id(q.person_id.as_deref().unwrap_or_default())?);
    let me = user.0.user_id;
    let out = with_user(&state.db, me, async |c| {
        let person = people::person(c, person_id)
            .await?
            .ok_or(ApiError::NotFound)?;
        let rows = meetings::for_person(c, person_id, 50).await?;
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
            out.push(meeting_out(m, me, &person, &name, &zone));
        }
        Ok::<_, ApiError>(MeetingList {
            person_time_zone: person.time_zone.clone(),
            meetings: out,
            team: reps
                .iter()
                .filter(|r| r.user_id != me)
                .map(|r| MeetingTeamMember {
                    id: r.user_id.as_uuid(),
                    name: r.name.clone(),
                })
                .collect(),
        })
    })
    .await?;
    Ok(Json(out))
}

/// The caller's own booked meeting, its person, and the rep's name and zone.
async fn my_meeting(
    state: &AppState,
    me: UserId,
    id: Uuid,
) -> Result<Result<(MeetingRow, PersonRow, String, String), &'static str>, ApiError> {
    with_user(&state.db, me, async |c| {
        let m = meetings::get(c, id).await?.ok_or(ApiError::NotFound)?;
        let person = people::person(c, SalesPersonId(m.person_id))
            .await?
            .ok_or(ApiError::NotFound)?;
        if m.rep_id != me.as_uuid() {
            return Ok(Err("not_your_calendar"));
        }
        if m.state != "booked" {
            return Ok(Err("cancelled"));
        }
        let (_, name) = connections::me(c, me).await?;
        let zone = rep_zone(c, me).await?;
        Ok::<_, ApiError>(Ok((m, person, name, zone)))
    })
    .await
}

/// `PATCH /api/sales/meetings/{id} {at?, minutes?}`: move the caller's own meeting; the
/// calendar event (and its invitations) and the person's meeting time follow.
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
    let (m, person, name, zone) = match my_meeting(&state, me, id).await? {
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
    let token = match access_token(&state, Ctx::User(me), me).await {
        Ok(t) => t,
        Err(GoogleAuthError::Db(e)) => return Err(e.into()),
        Err(GoogleAuthError::Unavailable(_)) => return Ok(unavailable()),
        Err(e) => return Ok(refused(e.code())),
    };
    let company = with_user(&state.db, me, async |c| match person.company_id {
        Some(co) => people::company(c, SalesCompanyId(co)).await,
        None => Ok(None),
    })
    .await?;
    let attendees: Vec<String> = serde_json::from_value(m.attendees.clone()).unwrap_or_default();
    let ev = event_for(
        &person,
        company.as_ref(),
        at,
        minutes,
        &zone,
        attendees,
        None,
    );
    if let Some(event) = &m.calendar_event_id {
        match state.sales.google.calendar.update(&token, event, &ev).await {
            // Gone from the calendar (deleted there): the tool keeps its own time.
            Ok(()) | Err(CalError::NotFound) => {}
            Err(CalError::Unauthorized) => {
                mark_needs_reconnect(&state, Ctx::User(me), me, "revoked").await?;
                return Ok(refused("needs_reconnect"));
            }
            Err(e) => {
                tracing::warn!(reason = %e, "meeting move failed");
                return Ok(unavailable());
            }
        }
    }
    let person_id = SalesPersonId(m.person_id);
    let studio = StudioId(m.studio_id);
    let row = with_user(&state.db, me, async |c| {
        let moved = meetings::move_to(c, id, at, minutes)
            .await?
            .ok_or(ApiError::NotFound)?;
        meetings::follow_move(c, person_id, m.at, at, now).await?;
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
        people::hint_person(c, studio, person.owner(), person_id).await?;
        Ok::<_, ApiError>(moved)
    })
    .await?;
    Ok(Json(meeting_out(row, me, &person, &name, &zone)).into_response())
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
    let (m, person, _, zone) = match my_meeting(&state, me, id).await? {
        Ok(x) => x,
        Err(code) => return Ok(refused(code)),
    };
    let token = match access_token(&state, Ctx::User(me), me).await {
        Ok(t) => t,
        Err(GoogleAuthError::Db(e)) => return Err(e.into()),
        Err(GoogleAuthError::Unavailable(_)) => return Ok(unavailable()),
        Err(e) => return Ok(refused(e.code())),
    };
    if let Some(event) = &m.calendar_event_id {
        match state.sales.google.calendar.cancel(&token, event).await {
            Ok(()) => {}
            Err(CalError::Unauthorized) => {
                mark_needs_reconnect(&state, Ctx::User(me), me, "revoked").await?;
                return Ok(refused("needs_reconnect"));
            }
            Err(e) => {
                tracing::warn!(reason = %e, "meeting cancel failed");
                return Ok(unavailable());
            }
        }
    }
    let person_id = SalesPersonId(m.person_id);
    let studio = StudioId(m.studio_id);
    with_user(&state.db, me, async |c| {
        meetings::cancel(c, id).await?.ok_or(ApiError::NotFound)?;
        timeline::add(
            c,
            studio,
            &NewEntry {
                person: person_id,
                at: now,
                actor: Some(me),
                kind: EntryKind::Meeting,
                summary: format!("Meeting cancelled ({})", when_label(m.at, &zone)),
                data: json!({ "meeting_id": id, "cancelled": true }),
                ref_id: Some(id),
            },
        )
        .await?;
        people::hint_person(c, studio, person.owner(), person_id).await?;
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
        send_email,
        send_brochure,
        list_templates,
        save_templates,
        upload_brochure,
        book_meeting,
        list_meetings,
        move_meeting,
        cancel_meeting
    ),
    components(schemas(
        GoogleStatus,
        EmailView,
        EmailThreadOut,
        EmailMessageOut,
        EmailTemplateChoice,
        EmailSendBody,
        EmailBrochureBody,
        SentEmail,
        EmailTemplateOut,
        EmailTemplateFile,
        EmailTemplateIn,
        EmailTemplatesBody,
        MeetingBookBody,
        MeetingMoveBody,
        MeetingOut,
        MeetingList,
        MeetingTeamMember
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
            description: "Call".into(),
            start,
            end: start + chrono::Duration::minutes(30),
            time_zone: "Asia/Kolkata".into(),
            attendees: vec![],
            request_id: "r1".into(),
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
}
