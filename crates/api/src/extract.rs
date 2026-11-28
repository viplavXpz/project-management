//! Request extractors.

use std::net::{IpAddr, SocketAddr};

use auth::session::{SessionToken, touch_interval};
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use db::principal_loader::load_principal;
use db::tx::with_user;
use domain::ids::UserId;
use domain::principal::Principal;

use crate::{AppState, cookies, error::ApiError};

/// The signed-in caller.
///
/// Reads the session cookie, finds the unexpired session (`app.auth_find_session` at the
/// injected clock's `now`), then loads the principal fresh from the database
/// ([`load_principal`], inside `with_user`, so a capability or membership change applies on
/// the next request). Missing, malformed, unknown or expired sessions, and users who are no
/// longer active (or freelancers past their end date), get `401 {"error":"signed_out"}`.
///
/// For a preview session (ruling R6) the principal is the previewed user's with
/// `preview_of = Some(admin)`, and the Admin must still be active.
///
/// `last_seen_at` is bumped at most once per 5 minutes.
#[derive(Debug, Clone)]
pub struct Authed(pub Principal);

async fn principal_of(state: &AppState, user: UserId) -> Result<Option<Principal>, ApiError> {
    let clock = state.clock.as_ref();
    Ok(with_user(&state.db, user, async |c| {
        load_principal(c, user, clock).await
    })
    .await?)
}

impl FromRequestParts<AppState> for Authed {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let token = cookies::get(&parts.headers, &state.config.session_cookie_name)
            .and_then(|v| SessionToken::decode(&v))
            .ok_or(ApiError::SignedOut)?;
        let now = state.clock.now();
        let session = db::sessions::find(&state.db, &token.hash(), now)
            .await?
            .ok_or(ApiError::SignedOut)?;

        let subject = session.preview_target.unwrap_or(session.user_id);
        let mut principal = principal_of(state, subject)
            .await?
            .ok_or(ApiError::SignedOut)?;
        if principal.studio_id != session.studio_id {
            return Err(ApiError::SignedOut);
        }
        if session.preview_target.is_some() {
            principal_of(state, session.user_id)
                .await?
                .ok_or(ApiError::SignedOut)?;
            principal.preview_of = Some(session.user_id);
        }

        if now - session.last_seen_at >= touch_interval() {
            // Activity tracking only: a failure here must not fail the request.
            if let Err(e) = db::sessions::touch(&state.db, session.session_id, now).await {
                tracing::warn!(error = %e, "could not update session last_seen_at");
            }
        }
        Ok(Authed(principal))
    }
}

/// The TCP peer address, when the server was started with connect info (absent in
/// in-process tests).
#[derive(Debug, Clone, Copy)]
pub struct PeerIp(pub Option<IpAddr>);

impl<S: Send + Sync> FromRequestParts<S> for PeerIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(PeerIp(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|ConnectInfo(addr)| addr.ip()),
        ))
    }
}
