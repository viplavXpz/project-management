//! One-time code sign-in for clients and freelancers, and sign-out. (Google sign-in for staff
//! is in `google.rs`, merged into this router.)
//!
//! Pre-login rules:
//! - Every pre-login database operation goes through the narrow SECURITY DEFINER functions
//!   (`db::users`, `db::otp`, `db::sessions`) with bound parameters; `app.user_id` is never set
//!   here (only `db::tx::with_user` sets it, in the session extractor).
//! - `POST /api/auth/code/request` answers every well-formed request identically
//!   (`202 {"challenge_id"}` plus a fresh `xp_otp_bind` cookie) whether the identifier is
//!   unknown, staff, deactivated, rate-limited or eligible. The send limits are reserved for
//!   every well-formed identifier, so ineligible identifiers do the same database work and are
//!   throttled alike, and delivery runs off the request path so provider latency does not
//!   reveal eligibility.
//! - `POST /api/auth/code/verify` gives one failure (`400 {"error":"invalid_code"}`) for every
//!   reason, except the wrong-code throttles, which apply to unknown identifiers alike: the
//!   daily ceiling per identifier and browser, and (for a browser that is not a known device)
//!   the stop across browsers (`422 too_many_attempts`) and the slowdown before it
//!   (`429 {"error":"rate_limited","limit":"signin","retry_after":<s>}` with `Retry-After`).
//! - Over the send limits a code request stores and sends nothing (Plan 8 H6). The limits count
//!   per identifier and browser under a looser per-identifier ceiling (SEC-2).
//! - A successful code sign-in sets the known-device cookie (`auth::known_device`, 90 days),
//!   which lets that browser skip the cross-browser throttles later (SEC-1/SEC-2 ruling).
//! - Codes, bind tokens and session tokens are never logged.
//! - WhatsApp codes need an approved authentication template (`WHATSAPP_OTP_TEMPLATE`). Without
//!   one (30 Dec 2026: Meta would not allow it on the studio's account) a phone number gets the
//!   same answer and a decoy challenge, and nothing is sent; the sign-in page then asks for an
//!   email only (`GET /api/auth/sign-in-options`, `whatsapp`).

use auth::known_device;
use auth::otp::{
    BIND_COOKIE, BIND_COOKIE_MAX_AGE_SECS, BindToken, MAX_VERIFY_ATTEMPTS, OtpCode, code_hash,
    code_ttl, decoy_code_hash, generate_code, is_well_formed,
};
use auth::rate_limit;
use auth::session::{SESSION_MAX_AGE_SECS, SessionToken, session_ttl};
use axum::{
    Json, Router,
    extract::{State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use chrono::{DateTime, Utc};
use db::otp::{Channel, KnownDevice, SendLimits};
use db::users::{AccountStatus, PendingInvitation, UserLookup};
use domain::clock::end_of_day_ist;
use domain::identifier::{Identifier, normalise_identifier};
use domain::ids::{StudioId, UserId};
use domain::principal::Side;
use providers::EmailMessage;
use serde::Deserialize;
use serde_json::json;
use sqlx::PgPool;
use uuid::Uuid;

use crate::{AppState, cookies, error::ApiError, extract::PeerIp};

/// Phone numbers without a country code are read as Indian numbers.
pub(super) const DEFAULT_PHONE_REGION: &str = "IN";
/// The bind cookie is only needed by the code endpoints.
const BIND_COOKIE_PATH: &str = "/api/auth";
const USER_AGENT_MAX_CHARS: usize = 512;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/auth/code/request", post(request_code))
        .route("/api/auth/code/verify", post(verify_code))
        .route("/api/auth/sign-out", post(sign_out))
        .merge(super::google::router())
}

fn send_limits() -> SendLimits {
    SendLimits {
        browser_window: rate_limit::browser_window(),
        browser_max: rate_limit::PER_BROWSER_MAX,
        global_window: rate_limit::global_window(),
        global_max: rate_limit::PER_IDENTIFIER_MAX,
        ip_window: rate_limit::ip_window(),
        ip_max: rate_limit::PER_IP_MAX,
    }
}

/// What this browser's known-device cookie names, when it checks out at `now`.
fn known_device(state: &AppState, headers: &HeaderMap, now: DateTime<Utc>) -> Option<KnownDevice> {
    let value = cookies::get(headers, known_device::COOKIE)?;
    let d = known_device::verify(state.config.otp_hmac_secret.as_bytes(), &value, now)?;
    Some(KnownDevice {
        user: UserId(d.user.parse().ok()?),
        device: d.device.parse().ok()?,
        generation: d.generation,
    })
}

/// Raise the Admin alert for a person who stays limited at sign-in, off the request path
/// (XSEC-12): waiting for it made the answer for a real person measurably slower than for an
/// unknown identifier. When the alert cannot be raised, its key and count reach the log.
fn raise_sign_in_alert(state: &AppState, alert: crate::abuse::AdminAlertDraft) {
    use crate::abuse::RaiseAlert as _;
    let now = state.clock.now();
    let db = state.db.clone();
    tokio::spawn(async move {
        match db.acquire().await {
            Ok(mut conn) => {
                if let Err(e) = crate::abuse::Plan7Alerts
                    .raise(&mut conn, &alert, now)
                    .await
                {
                    tracing::warn!(error = %e, "sign-in alert not raised");
                    let _ = crate::abuse::LogOnly.raise(&mut conn, &alert, now).await;
                }
            }
            Err(e) => tracing::warn!(error = %e, "sign-in alert not raised: no connection"),
        }
    });
}

#[derive(Debug, Clone, Copy, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
enum ChannelIn {
    Email,
    Whatsapp,
}

#[derive(Deserialize, utoipa::ToSchema)]
struct CodeRequest {
    /// An email address or a phone number, as typed.
    identifier: String,
    /// Optional: without it an email address gets an email and a phone number a WhatsApp message.
    /// When given it must match what was typed (otherwise no code is sent, with the same answer).
    channel: Option<ChannelIn>,
}

impl CodeRequest {
    /// The channel of this request: the one asked for, else by what was typed. Worked out from
    /// the text alone, before any lookup, so it says nothing about who exists.
    fn channel(&self) -> ChannelIn {
        self.channel.unwrap_or(if self.identifier.contains('@') {
            ChannelIn::Email
        } else {
            ChannelIn::Whatsapp
        })
    }
}

/// A user who may sign in with a code now, with the pending invitations a successful sign-in
/// accepts.
struct Eligible {
    user: UserLookup,
    invitations: Vec<PendingInvitation>,
}

/// Who may receive (and use) a code: an active client or freelancer (within their access
/// period), or an invited client/freelancer with a pending invitation. Never staff (Google
/// only), never deactivated users. Both lookups always run, so the work does not depend on
/// which case applies.
async fn eligible(
    db: &PgPool,
    studio: StudioId,
    identifier: &str,
    now: DateTime<Utc>,
) -> Result<Option<Eligible>, sqlx::Error> {
    let user = db::users::find_by_identifier(db, studio, identifier).await?;
    let invitations = db::users::find_pending_invitations(db, studio, identifier, now).await?;
    let Some(user) = user else {
        return Ok(None);
    };
    let code_user = user.side == Side::Client || user.is_freelancer;
    if !code_user {
        return Ok(None);
    }
    if user.is_freelancer {
        match user.access_ends_on {
            Some(day) if now <= end_of_day_ist(day) => {}
            _ => return Ok(None),
        }
    }
    let invitations: Vec<PendingInvitation> = invitations
        .into_iter()
        .filter(|i| i.user_id == user.user_id && i.side == user.side)
        .collect();
    let ok = match user.status {
        AccountStatus::Active => true,
        AccountStatus::Invited => !invitations.is_empty(),
        AccountStatus::Deactivated => false,
    };
    Ok(ok.then_some(Eligible { user, invitations }))
}

/// A code to deliver after the response.
struct Delivery {
    studio: StudioId,
    channel: Channel,
    to: String,
    code: OtpCode,
}

pub(super) fn bad_random<E>(_: E) -> ApiError {
    ApiError::Internal("random generator unavailable")
}

pub(super) fn bad_key<E>(_: E) -> ApiError {
    ApiError::Internal("otp hmac key unusable")
}

/// Stored as the `identifier` of a decoy challenge for input that is not a valid identifier of
/// the requested channel, so no attacker-supplied text reaches the table.
const MALFORMED_IDENTIFIER: &str = "<malformed>";

/// Within the send limits, store exactly one challenge for `req` and say what to deliver, if
/// anything. The row is created through the same definer function (and so the same Postgres id
/// generator) whether the identifier is eligible, unknown, staff, deactivated or malformed; only
/// an eligible one gets a real code hash and a delivery. The others get a random hash that no
/// code can match, so a decoy id is indistinguishable from a real one. Over the limits (which
/// every outcome counts toward) nothing is stored and the id is a fresh `uuidv7()`.
async fn plan_send(
    state: &AppState,
    req: &CodeRequest,
    ip: Option<&str>,
    now: DateTime<Utc>,
    bind: &BindToken,
    known: Option<KnownDevice>,
) -> Result<(Uuid, Option<Delivery>), ApiError> {
    let studio = db::users::single_studio_id(&state.db).await?;
    let binding = bind.binding_hash();
    let expires_at = now + code_ttl();

    // Normalise before any lookup (the pending-invitation match is exact text).
    // NUL cannot be stored in Postgres text, so it makes the input malformed.
    let normalised = (!req.identifier.contains('\0'))
        .then(|| normalise_identifier(&req.identifier, DEFAULT_PHONE_REGION))
        .and_then(Result::ok)
        .and_then(|identifier| match (identifier, req.channel()) {
            (Identifier::Email(e), ChannelIn::Email) => Some((e, Channel::Email)),
            (Identifier::Phone(p), ChannelIn::Whatsapp) => Some((p, Channel::WhatsApp)),
            _ => None,
        });
    let channel = match req.channel() {
        ChannelIn::Email => Channel::Email,
        ChannelIn::Whatsapp => Channel::WhatsApp,
    };

    // Every outcome counts toward the send limits (Plan 8 H6, README launch blocker): a
    // malformed identifier is counted under one shared placeholder (it never gets a code), so it
    // spends the same per-IP allowance as any other request.
    let (identifier, channel_ok) = match normalised {
        Some((identifier, channel)) => (identifier, Some(channel)),
        None => (MALFORMED_IDENTIFIER.to_string(), None),
    };
    let reservation = db::otp::reserve_send(
        &state.db,
        studio,
        &identifier,
        ip,
        &binding,
        known,
        now,
        send_limits(),
    )
    .await?;
    if let Some(user) = reservation.alert {
        // The per-identifier ceiling refused a real person (SEC-2): tell the Admins, once a day.
        let alert = crate::abuse::sign_in_send_alert(
            user,
            i64::from(rate_limit::PER_IDENTIFIER_MAX),
            &state.config.app_origin,
            now,
        );
        raise_sign_in_alert(state, alert);
    }
    if !reservation.allowed {
        // Over the limits nothing is stored or sent, so a flood cannot grow the tables; the id
        // comes from the same generator as a stored one and matches nothing.
        let id = db::otp::unstored_challenge_id(&state.db).await?;
        return Ok((id, None));
    }
    let mut plan = None;
    // Without an approved WhatsApp sign-in template codes go by email only: a phone number is
    // looked up all the same (the same work for everyone) and gets a decoy, never a code.
    let channel_on = |c: Channel| c == Channel::Email || state.config.whatsapp_sign_in();
    if let Some(channel) = channel_ok
        && eligible(&state.db, studio, &identifier, now)
            .await?
            .is_some()
        && channel_on(channel)
    {
        plan = Some(channel);
    }

    let (hash, delivery_code) = if plan.is_some() {
        let code = generate_code().map_err(bad_random)?;
        let hash = code_hash(
            state.config.otp_hmac_secret.as_bytes(),
            &binding,
            code.expose(),
        )
        .map_err(bad_key)?;
        (hash, Some(code))
    } else {
        (decoy_code_hash().map_err(bad_random)?, None)
    };
    let id = db::otp::create_challenge(
        &state.db,
        studio,
        &identifier,
        channel,
        &hash,
        &binding,
        expires_at,
    )
    .await?;
    let delivery = delivery_code.map(|code| Delivery {
        studio,
        channel,
        to: identifier,
        code,
    });
    Ok((id, delivery))
}

fn otp_email(to: String, code: &str, configuration_set: &str, origin: &str) -> EmailMessage {
    EmailMessage {
        to,
        subject: "Your Xperienz sign-in code".into(),
        text: format!(
            "Your Xperienz sign-in code is {code}.\n\n\
             It expires in 10 minutes. If you did not ask for it, you can ignore this email."
        ),
        html: Some(domain::notify::wording::sign_in_code_html(origin, code)),
        configuration_set: (!configuration_set.is_empty()).then(|| configuration_set.to_string()),
        ..Default::default()
    }
}

/// Deliver the code off the request path, with a delivery record and bounded retries
/// (`crate::delivery`). Failures are logged and recorded without the code or recipient.
fn deliver(state: &AppState, d: Delivery) {
    let email = state.email.clone();
    let whatsapp = state.whatsapp.clone();
    let config = state.config.clone();
    let plan = crate::delivery::Plan::for_channel(&config, d.channel.as_str());
    let purpose = db::deliveries::Purpose::SignInCode(d.studio);
    let channel = d.channel;
    let Delivery { to, code, .. } = d;
    let send = move || {
        let (email, whatsapp, config, to) =
            (email.clone(), whatsapp.clone(), config.clone(), to.clone());
        let code = code.expose().to_string();
        async move {
            match channel {
                Channel::Email => {
                    let msg = otp_email(
                        to,
                        &code,
                        &config.ses_otp_configuration_set,
                        &config.app_origin,
                    );
                    email.send(msg).await
                }
                Channel::WhatsApp => {
                    whatsapp
                        .send_template(&to, &config.whatsapp_otp_template, vec![code])
                        .await
                }
            }
        }
    };
    crate::delivery::spawn(state.db.clone(), purpose, plan, send);
}

#[utoipa::path(
    post, path = "/api/auth/code/request", tag = "auth",
    request_body = CodeRequest,
    responses((status = 202, body = ChallengeResponse, description = "Always, whatever the identifier"))
)]
async fn request_code(
    State(state): State<AppState>,
    PeerIp(peer): PeerIp,
    headers: HeaderMap,
    body: Result<Json<CodeRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let now = state.clock.now();
    // A browser keeps its binding cookie across requests, whatever the outcome of this one (sent,
    // rate-limited, unknown identifier): rotating it would strand codes the person already holds
    // when a resend is refused, and rotating only sometimes would reveal who is eligible.
    let bind = match cookies::get(&headers, BIND_COOKIE).and_then(|v| BindToken::decode(&v)) {
        Some(existing) => existing,
        None => BindToken::generate().map_err(bad_random)?,
    };
    let forwarded = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok());
    let ip = rate_limit::client_ip(forwarded, peer, state.config.trust_proxy)
        .map(|ip| rate_limit::limit_key(ip).to_string());

    // Every request gets a database-generated challenge id; only eligible ones are delivered.
    let Json(req) = body.map_err(ApiError::bad_json)?;
    let known = known_device(&state, &headers, now);
    let (challenge_id, delivery) =
        plan_send(&state, &req, ip.as_deref(), now, &bind, known).await?;
    if let Some(delivery) = delivery {
        deliver(&state, delivery);
    }

    let cookie = cookies::set(
        BIND_COOKIE,
        &bind.encode(),
        BIND_COOKIE_PATH,
        BIND_COOKIE_MAX_AGE_SECS,
        state.config.cookie_secure(),
    )?;
    Ok((
        StatusCode::ACCEPTED,
        [(header::SET_COOKIE, cookie)],
        Json(json!({ "challenge_id": challenge_id })),
    )
        .into_response())
}

#[derive(Deserialize, utoipa::ToSchema)]
struct VerifyRequest {
    challenge_id: Uuid,
    code: String,
}

/// The code as typed or pasted, without spaces and dashes ("123 456" is the code 123456).
pub fn tidy_code(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect()
}

pub(super) fn user_agent(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .map(|ua| ua.chars().take(USER_AGENT_MAX_CHARS).collect())
}

#[utoipa::path(
    post, path = "/api/auth/code/verify", tag = "auth",
    request_body = VerifyRequest,
    responses(
        (status = 204, description = "Signed in; session cookie set"),
        (status = 400, description = "invalid_code"),
        (status = 422, description = "too_many_attempts: 20 wrong codes for this identifier from this browser within 24 hours, or (a browser that never signed in) 30 from every browser"),
        (status = 429, description = "rate_limited (limit signin): past 10 wrong codes for this identifier from every browser, a browser that never signed in waits retry_after seconds")
    )
)]
async fn verify_code(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Result<Json<VerifyRequest>, JsonRejection>,
) -> Result<Response, ApiError> {
    let Ok(Json(req)) = body else {
        return Err(ApiError::InvalidCode);
    };
    // Without this browser's bind cookie the code is useless: no attempt is recorded.
    let bind = cookies::get(&headers, BIND_COOKIE)
        .and_then(|v| BindToken::decode(&v))
        .ok_or(ApiError::InvalidCode)?;
    // A code pasted from a message often carries spaces or a dash ("123 456"): the same code
    // (FUZZ-19).
    let code = tidy_code(&req.code);
    if !is_well_formed(&code) {
        return Err(ApiError::InvalidCode);
    }
    let now = state.clock.now();
    let binding = bind.binding_hash();
    let hash =
        code_hash(state.config.otp_hmac_secret.as_bytes(), &binding, &code).map_err(bad_key)?;

    // Autocommit on the pool: the attempt count must persist even when verification fails.
    let known = known_device(&state, &headers, now);
    let verified = match db::otp::verify(
        &state.db,
        req.challenge_id,
        &hash,
        &binding,
        known,
        now,
        MAX_VERIFY_ATTEMPTS,
        db::auth_hygiene::failure_cap(),
    )
    .await?
    {
        db::otp::VerifyOutcome::Verified(v) => v,
        db::otp::VerifyOutcome::Failed => return Err(ApiError::InvalidCode),
        // The person's identifier reached the number of wrong codes across browsers that stops
        // new browsers for the day: tell the Admins (once per person and day), answer as for any
        // wrong code.
        db::otp::VerifyOutcome::FailedAlert { user, failures } => {
            let alert = crate::abuse::sign_in_alert(user, failures, &state.config.app_origin, now);
            raise_sign_in_alert(&state, alert);
            return Err(ApiError::InvalidCode);
        }
        // The ceilings (H6, SEC-1): the same answer for any identifier, known or not.
        db::otp::VerifyOutcome::TooManyAttempts => {
            return Err(ApiError::Unprocessable("too_many_attempts"));
        }
        // The slowdown across browsers (SEC-1): wait, then try again.
        db::otp::VerifyOutcome::Wait { retry_after_secs } => {
            return Ok(slow_down(retry_after_secs));
        }
    };

    // Re-check eligibility: the user may have been deactivated since the code was sent.
    let Eligible { user, invitations } =
        eligible(&state.db, verified.studio_id, &verified.identifier, now)
            .await?
            .ok_or(ApiError::InvalidCode)?;
    let mut accepted = false;
    for inv in &invitations {
        accepted |= db::users::accept_invitation(&state.db, inv.invitation_id, now).await?;
    }
    if user.status == AccountStatus::Invited && !accepted {
        return Err(ApiError::InvalidCode);
    }

    let token = SessionToken::generate().map_err(bad_random)?;
    let ua = user_agent(&headers);
    db::sessions::create(
        &state.db,
        db::sessions::NewSession {
            studio_id: verified.studio_id,
            user_id: user.user_id,
            token_hash: &token.hash(),
            now,
            expires_at: now + session_ttl(),
            user_agent: ua.as_deref(),
            preview_target: None,
        },
    )
    .await?;

    let secure = state.config.cookie_secure();
    let session_cookie = cookies::set(
        &state.config.session_cookie_name,
        &token.encode(),
        "/",
        SESSION_MAX_AGE_SECS,
        secure,
    )?;
    let clear_bind = cookies::set(BIND_COOKIE, "", BIND_COOKIE_PATH, 0, secure)?;
    // This browser is now a known device for the person (SEC-1/SEC-2 ruling).
    let device = known_device::issue(
        state.config.otp_hmac_secret.as_bytes(),
        &known_device::KnownDevice {
            user: user.user_id.as_uuid().to_string(),
            device: Uuid::now_v7().to_string(),
            generation: db::otp::known_device_generation(&state.db, user.user_id).await?,
        },
        now,
    )
    .map_err(bad_key)?;
    let device_cookie = cookies::set(
        known_device::COOKIE,
        &device,
        BIND_COOKIE_PATH,
        known_device::MAX_AGE_SECS,
        secure,
    )?;
    let mut res = StatusCode::NO_CONTENT.into_response();
    res.headers_mut().append(header::SET_COOKIE, session_cookie);
    res.headers_mut().append(header::SET_COOKIE, clear_bind);
    res.headers_mut().append(header::SET_COOKIE, device_cookie);
    Ok(res)
}

/// `429 {"error":"rate_limited","limit":"signin","retry_after":<s>}` with `Retry-After`.
fn slow_down(retry_after_secs: i64) -> Response {
    let secs = retry_after_secs.max(1);
    (
        StatusCode::TOO_MANY_REQUESTS,
        [(header::RETRY_AFTER, secs.to_string())],
        Json(json!({ "error": "rate_limited", "limit": "signin", "retry_after": secs })),
    )
        .into_response()
}

/// Delete the session (if any) and clear the cookie. Always `204`.
///
/// During a preview the Admin's own session (saved in `xp_session_admin`) is deleted too and
/// both cookies are cleared: signing out signs the person out, not just the preview. The browser
/// also stops being a known device (XSEC-5: the next person on it is a stranger).
#[utoipa::path(
    post, path = "/api/auth/sign-out", tag = "auth",
    responses((status = 204, description = "Always"))
)]
async fn sign_out(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    let secure = state.config.cookie_secure();
    let name = state.config.session_cookie_name.as_str();
    if let Some(token) = cookies::get(&headers, name).and_then(|v| SessionToken::decode(&v)) {
        db::sessions::delete(&state.db, &token.hash()).await?;
    }
    let mut res = StatusCode::NO_CONTENT.into_response();
    res.headers_mut()
        .append(header::SET_COOKIE, cookies::set(name, "", "/", 0, secure)?);
    if let Some(saved) = cookies::get(&headers, &state.config.admin_cookie_name()) {
        if let Some(token) = SessionToken::decode(&saved) {
            db::sessions::delete(&state.db, &token.hash()).await?;
        }
        res.headers_mut().append(
            header::SET_COOKIE,
            cookies::set(&state.config.admin_cookie_name(), "", "/", 0, secure)?,
        );
    }
    res.headers_mut().append(
        header::SET_COOKIE,
        cookies::set(known_device::COOKIE, "", BIND_COOKIE_PATH, 0, secure)?,
    );
    Ok(res)
}

/// Documentation-only: the body of `202` for `POST /api/auth/code/request`.
#[derive(serde::Serialize, utoipa::ToSchema)]
#[allow(dead_code)]
struct ChallengeResponse {
    challenge_id: Uuid,
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(request_code, verify_code, sign_out),
    components(schemas(CodeRequest, VerifyRequest, ChannelIn, ChallengeResponse))
)]
pub struct Doc;
