//! Request extractors.

use std::net::{IpAddr, SocketAddr};

use auth::session::{SessionToken, touch_interval};
use axum::extract::{ConnectInfo, FromRequestParts};
use axum::http::request::Parts;
use db::principal_loader::load_principal;
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::UserId;
use domain::principal::{Principal, ProjectScope, Side};

use crate::{AppState, cookies, error::ApiError, preview_guard::SessionCtx};

/// Delete the request's session (best effort): a preview whose Admin lost the right to
/// preview, or a session whose person can no longer get in.
async fn end_preview(
    state: &AppState,
    headers: &axum::http::HeaderMap,
    known_hash: Option<[u8; 32]>,
) {
    let hash = known_hash.or_else(|| {
        cookies::get(headers, &state.config.session_cookie_name)
            .and_then(|v| SessionToken::decode(&v))
            .map(|t| t.hash())
    });
    if let Some(hash) = hash
        && let Err(e) = db::sessions::delete(&state.db, &hash).await
    {
        tracing::warn!(error = %e, "could not delete a preview session");
    }
}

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

/// What a session resolves to now.
pub(crate) enum SessionPrincipal {
    Ok(Principal),
    /// The person (or, for a preview, the Admin behind it) can no longer get in.
    Gone,
    /// The principal belongs to another studio than the session.
    WrongStudio,
}

/// The principal of an unexpired session, loaded fresh: the previewed person's (with
/// `preview_of` set) for a preview, whose Admin must still be active and hold
/// `preview_as.use`. The one rule behind [`Authed`] and the live stream's re-authorisation.
pub(crate) async fn principal_for_session(
    state: &AppState,
    session: &db::sessions::SessionRow,
) -> Result<SessionPrincipal, ApiError> {
    let subject = session.preview_target.unwrap_or(session.user_id);
    let Some(mut principal) = principal_of(state, subject).await? else {
        return Ok(SessionPrincipal::Gone);
    };
    if principal.studio_id != session.studio_id {
        return Ok(SessionPrincipal::WrongStudio);
    }
    if session.preview_target.is_some() {
        // The Admin must still be active and still hold the capability, on every request.
        let admin = principal_of(state, session.user_id).await?;
        let Some(previewer) = admin.filter(|a| can(a, Cap::PreviewAsUse, None)) else {
            return Ok(SessionPrincipal::Gone);
        };
        principal.preview_of = Some(session.user_id);
        // Preview as a role: the Admin's own identity, reading the app with that studio role's
        // capabilities across every project (read-only like any preview). A role that was
        // deleted or turned stronger than the Admin ends the preview. A role that reaches only the
        // projects its people are on is previewed as on every project, as someone who neither
        // created it nor is its contact: with the rights such a person holds on a colleague's
        // project (D1: no `version.share`; audit 23 Dec, round 2, 3.6).
        if let Some(role_id) = session.preview_role {
            let admin = session.user_id;
            let role = with_user(&state.db, admin, async |c| {
                db::roles::get_role(&mut *c, role_id).await
            })
            .await?;
            // The start's check again (XSEC-7): the role may have gained capabilities, or the
            // Admin lost some, since.
            let Some(role) = role.filter(|r| {
                r.side == Side::Studio
                    && r.area == db::roles::RoleArea::Studio
                    && crate::scope::role_within_actor(&previewer, r)
            }) else {
                return Ok(SessionPrincipal::Gone);
            };
            let caps: domain::capability::CapSet =
                role.caps.iter().filter_map(|k| Cap::from_key(k)).collect();
            let assigned = role.scope == Some(ProjectScope::Assigned);
            let grant = domain::principal::RoleGrant {
                role_id,
                caps,
                scope: if assigned {
                    ProjectScope::Assigned
                } else {
                    ProjectScope::All
                },
            };
            principal.memberships.clear();
            if assigned {
                let projects: Vec<uuid::Uuid> = with_user(&state.db, admin, async |c| {
                    sqlx::query_scalar(
                        "select id from app.projects where studio_id = app.current_studio_id()",
                    )
                    .fetch_all(&mut *c)
                    .await
                })
                .await?;
                let on = db::principal_loader::project_grant(&grant, false, false);
                principal.memberships = projects
                    .into_iter()
                    .map(|id| (domain::ids::ProjectId(id), on.clone()))
                    .collect();
            }
            principal.studio_role = Some(grant);
            // A role preview shows that studio role alone.
            principal.sales_role = None;
        }
    }
    Ok(SessionPrincipal::Ok(principal))
}

impl FromRequestParts<AppState> for Authed {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let now = state.clock.now();
        // The middleware looked the session up already; fall back to doing it here.
        let (session, token_hash) = match parts.extensions.get::<SessionCtx>() {
            Some(SessionCtx(s)) => (s.clone(), None),
            None => {
                let token = cookies::get(&parts.headers, &state.config.session_cookie_name)
                    .and_then(|v| SessionToken::decode(&v))
                    .ok_or(ApiError::SignedOut)?;
                let hash = token.hash();
                let s = db::sessions::find(&state.db, &hash, now)
                    .await?
                    .ok_or(ApiError::SignedOut)?;
                (s, Some(hash))
            }
        };

        let principal = match principal_for_session(state, &session).await? {
            SessionPrincipal::Ok(p) => p,
            SessionPrincipal::Gone => {
                // The person can no longer get in (deactivated, or a freelancer whose access
                // ended), or the Admin behind a preview lost the right to preview: the session
                // ends here, so a later change (a new end date) does not bring the old session
                // back (review S-12).
                end_preview(state, &parts.headers, token_hash).await;
                return Err(ApiError::SignedOut);
            }
            SessionPrincipal::WrongStudio => return Err(ApiError::SignedOut),
        };
        // Who is really asking: in a preview, the Admin.
        crate::ops::log_user(session.user_id.as_uuid());
        if session.preview_target.is_some() {
            // A preview only ever expires; it is never touched or extended.
            return Ok(Authed(principal));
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
