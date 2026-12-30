//! Google Workspace sign-in for staff: `GET /api/auth/google/start` and
//! `GET /api/auth/google/callback`.
//!
//! - Pre-login rules as in `auth.rs`: every database operation is a narrow SECURITY DEFINER
//!   function with bound parameters; `app.user_id` is never set here.
//! - Every failure of the callback (bad or missing state, provider error, token rejected, wrong
//!   `hd`, unverified email, unknown or not-invited user, client-side or freelancer account,
//!   deactivated user) is the same response: `302 /sign-in?error=not_invited` plus the cleared
//!   state cookie. The reason is only logged (as a fixed category, never an email, sub, code or
//!   token), never shown to the browser.
//! - Codes, tokens and the OAuth state are never logged.

use auth::google::{
    Expected, OAuthState, Pkce, STATE_COOKIE, STATE_COOKIE_PATH, STATE_MAX_AGE_SECS,
    authorization_url, sanitize_return_to, validate_claims,
};
use auth::session::{SESSION_MAX_AGE_SECS, SessionToken, session_ttl};
use axum::{
    Router,
    extract::{Query, State, rejection::QueryRejection},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, Utc};
use db::users::{AccountStatus, UserLookup};
use domain::identifier::{Identifier, normalise_identifier};
use domain::ids::{StudioId, UserId};
use domain::principal::Side;
use serde::Deserialize;

use super::auth::{DEFAULT_PHONE_REGION, bad_key, bad_random, user_agent};
use crate::{AppState, cookies, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/auth/google/start", get(start))
        .route("/api/auth/google/callback", get(callback))
        .route("/api/auth/sign-in-options", get(sign_in_options))
}

/// What the sign-in page needs to know before anyone is signed in.
#[derive(serde::Serialize, utoipa::ToSchema)]
struct SignInOptions {
    /// Google sign-in is set up on this deployment.
    google: bool,
    /// The Workspace domains whose members sign in with Google (lower case).
    team_domains: Vec<String>,
    /// Sign-in codes may go by WhatsApp too. `false`: by email only, so the page asks for an
    /// email address.
    whatsapp: bool,
}

/// The comma-separated `GOOGLE_WORKSPACE_DOMAIN` setting as a list: trimmed, lower case,
/// empty entries dropped.
fn team_domains(config: &str) -> Vec<String> {
    config
        .split(',')
        .map(|d| d.trim().to_lowercase())
        .filter(|d| !d.is_empty())
        .collect()
}

/// `GET /api/auth/sign-in-options`: public, no session. The domains are already visible on the
/// Google button's hint; no account is looked up.
#[utoipa::path(
    get, path = "/api/auth/sign-in-options", tag = "auth",
    responses((status = 200, description = "What the sign-in page offers", body = SignInOptions))
)]
async fn sign_in_options(State(state): State<AppState>) -> Response {
    let mut res = axum::Json(SignInOptions {
        google: state.config.google_configured(),
        team_domains: team_domains(&state.config.google_workspace_domain),
        whatsapp: state.config.whatsapp_sign_in(),
    })
    .into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// Where every sign-in failure goes. One value for every reason.
const NOT_INVITED_REDIRECT: &str = "/sign-in?error=not_invited";
/// Google sign-in is not configured on this deployment (an operator problem, not a user one).
const UNAVAILABLE_REDIRECT: &str = "/sign-in?error=google_unavailable";
/// Longest authorization code accepted from the query string (Google's are far shorter).
const MAX_AUTH_CODE_CHARS: usize = 2048;

/// `302 Location: <location>` with `Set-Cookie`s. `Cache-Control: no-store` keeps the redirect
/// (and its cookies) out of caches.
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

fn clear_state_cookie(state: &AppState) -> Result<HeaderValue, ApiError> {
    cookies::set(
        STATE_COOKIE,
        "",
        STATE_COOKIE_PATH,
        0,
        state.config.cookie_secure(),
    )
}

#[derive(Deserialize)]
struct StartQuery {
    return_to: Option<String>,
}

/// `GET /api/auth/google/start?return_to=/path`: 302 to Google with PKCE (S256), `state`,
/// `nonce` and `hd`. The attempt's secrets live in a short-lived, signed, HttpOnly cookie.
#[utoipa::path(
    get, path = "/api/auth/google/start", tag = "auth",
    params(("return_to" = Option<String>, Query, description = "Same-origin relative path to return to")),
    responses((status = 302, description = "Redirect to Google"))
)]
async fn start(
    State(state): State<AppState>,
    query: Result<Query<StartQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    if !state.config.google_configured() {
        return found(UNAVAILABLE_REDIRECT, Vec::new());
    }
    let return_to = sanitize_return_to(query.ok().and_then(|Query(q)| q.return_to).as_deref());
    let pkce = Pkce::generate().map_err(bad_random)?;
    let attempt =
        OAuthState::new(return_to, pkce.verifier, state.clock.now()).map_err(bad_random)?;
    let sealed = attempt
        .seal(state.config.otp_hmac_secret.as_bytes())
        .map_err(bad_key)?;
    let url = authorization_url(
        &state.config.google_client_id,
        &state.config.google_redirect_uri(),
        state.config.google_workspace_domain.trim(),
        &attempt.state,
        &attempt.nonce,
        &pkce.challenge,
    )
    .map_err(|_| ApiError::Internal("authorization url"))?;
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
    /// Present when Google (or the user) aborted the attempt.
    error: Option<String>,
}

/// A staff member who proved a Workspace identity and may sign in.
struct Accepted {
    studio: StudioId,
    user: UserId,
    return_to: String,
}

fn is_unique_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("23505"))
}

/// Who a verified Workspace identity is: the user bound to its `sub`, or (first sign-in) the
/// invited staff member whose pending invitation matches its verified email, in which case the
/// `sub` is bound, the user activated and the invitation consumed in one transaction.
/// `None` for everyone else (including client users, freelancers and deactivated users).
async fn resolve_staff(
    state: &AppState,
    sub: &str,
    email: &str,
    now: DateTime<Utc>,
) -> Result<Option<(StudioId, UserId)>, ApiError> {
    let studio = db::users::single_studio_id(&state.db).await?;
    let may_use_google = |u: &UserLookup| u.side == Side::Studio && !u.is_freelancer;

    // Identity is the `sub`: a changed email changes nothing.
    if let Some(user) = db::users::find_by_google_sub(&state.db, studio, sub).await? {
        let ok = may_use_google(&user) && user.status == AccountStatus::Active;
        return Ok(ok.then_some((studio, user.user_id)));
    }

    // First sign-in: a pending studio invitation for exactly this verified email.
    let Ok(Identifier::Email(email)) = normalise_identifier(email, DEFAULT_PHONE_REGION) else {
        return Ok(None);
    };
    let Some(user) = db::users::find_by_identifier(&state.db, studio, &email).await? else {
        return Ok(None);
    };
    if !may_use_google(&user) || user.status == AccountStatus::Deactivated {
        return Ok(None);
    }
    let pending = db::users::find_pending_invitations(&state.db, studio, &email, now).await?;
    let Some(invitation) = pending
        .iter()
        .find(|i| i.side == Side::Studio && i.user_id == user.user_id)
    else {
        return Ok(None);
    };

    // Bind and consume together: if either refuses (the user already has another Google
    // account, the invitation was consumed concurrently) nothing changes.
    let mut tx = state.db.begin().await?;
    let bound = match db::users::bind_google_sub(&mut *tx, user.user_id, sub).await {
        Ok(bound) => bound,
        Err(e) if is_unique_violation(&e) => false,
        Err(e) => return Err(e.into()),
    };
    if !bound || !db::users::accept_invitation(&mut *tx, invitation.invitation_id, now).await? {
        // Dropping the transaction rolls it back.
        return Ok(None);
    }
    tx.commit().await?;
    Ok(Some((studio, user.user_id)))
}

/// Everything between "the browser came back from Google" and "this is a signed-in staff
/// member". `Ok(None)` means rejected, for any reason.
async fn attempt(
    state: &AppState,
    headers: &HeaderMap,
    q: CallbackQuery,
) -> Result<Option<Accepted>, ApiError> {
    let now = state.clock.now();
    let key = state.config.otp_hmac_secret.as_bytes();

    // The attempt must come back to the browser that started it, with its own state.
    let Some(started) =
        cookies::get(headers, STATE_COOKIE).and_then(|c| OAuthState::open(&c, key, now))
    else {
        return Ok(None);
    };
    if !q.state.as_deref().is_some_and(|s| started.matches_state(s)) || q.error.is_some() {
        return Ok(None);
    }
    let Some(code) = q
        .code
        .filter(|c| !c.is_empty() && c.len() <= MAX_AUTH_CODE_CHARS)
    else {
        return Ok(None);
    };

    // Single-use code + PKCE verifier -> signature-checked ID-token claims.
    let claims = match state
        .google
        .verify_code(&code, &started.pkce_verifier)
        .await
    {
        Ok(claims) => claims,
        Err(e) => {
            tracing::warn!(reason = %e, "google sign-in rejected");
            return Ok(None);
        }
    };
    let identity = match validate_claims(
        &claims,
        &Expected {
            client_id: &state.config.google_client_id,
            workspace_domain: &state.config.google_workspace_domain,
            nonce: &started.nonce,
        },
        now,
    ) {
        Ok(identity) => identity,
        Err(e) => {
            tracing::warn!(reason = %e, "google sign-in rejected");
            return Ok(None);
        }
    };

    Ok(resolve_staff(state, &identity.sub, &identity.email, now)
        .await?
        .map(|(studio, user)| Accepted {
            studio,
            user,
            return_to: started.return_to,
        }))
}

/// `GET /api/auth/google/callback`: success sets `xp_session` (same properties as code
/// sign-in) and redirects to `return_to`; every failure is the same `not_invited` redirect.
#[utoipa::path(
    get, path = "/api/auth/google/callback", tag = "auth",
    params(("code" = Option<String>, Query), ("state" = Option<String>, Query), ("error" = Option<String>, Query)),
    responses((status = 302, description = "Signed in, or /sign-in?error=not_invited"))
)]
async fn callback(
    State(state): State<AppState>,
    headers: HeaderMap,
    query: Result<Query<CallbackQuery>, QueryRejection>,
) -> Result<Response, ApiError> {
    let clear = clear_state_cookie(&state)?;
    let Ok(Query(q)) = query else {
        return found(NOT_INVITED_REDIRECT, vec![clear]);
    };
    let Some(ok) = attempt(&state, &headers, q).await? else {
        return found(NOT_INVITED_REDIRECT, vec![clear]);
    };

    let now = state.clock.now();
    let token = SessionToken::generate().map_err(bad_random)?;
    let ua = user_agent(&headers);
    db::sessions::create(
        &state.db,
        db::sessions::NewSession {
            studio_id: ok.studio,
            user_id: ok.user,
            token_hash: &token.hash(),
            now,
            expires_at: now + session_ttl(),
            user_agent: ua.as_deref(),
            preview_target: None,
        },
    )
    .await?;
    let session_cookie = cookies::set(
        &state.config.session_cookie_name,
        &token.encode(),
        "/",
        SESSION_MAX_AGE_SECS,
        state.config.cookie_secure(),
    )?;
    found(&ok.return_to, vec![session_cookie, clear])
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(start, callback, sign_in_options),
    components(schemas(SignInOptions))
)]
pub struct Doc;

#[cfg(test)]
mod tests {
    use super::team_domains;

    #[test]
    fn team_domains_are_trimmed_lower_case_and_without_empties() {
        assert_eq!(
            team_domains("Xperie.nz, xplorazzi.com ,"),
            vec!["xperie.nz".to_string(), "xplorazzi.com".to_string()]
        );
    }

    #[test]
    fn team_domains_of_an_empty_setting_is_empty() {
        assert!(team_domains("").is_empty());
        assert!(team_domains(" , ").is_empty());
    }
}
