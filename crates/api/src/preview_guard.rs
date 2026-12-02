//! Session context and the read-only guard for preview sessions (Task 10, layers 2 and 3).
//!
//! Every request passes through [`session_context`]: it looks the session cookie up once and
//! stores the row for the [`crate::extract::Authed`] extractor (so the session is read a single
//! time per request). When the session is a preview (`preview_target` set):
//!
//! - **layer 2**: any method other than GET/HEAD/OPTIONS is answered `403 preview_read_only`,
//!   except the two exempt routes ([`is_exempt`]) that leave the preview;
//! - **layer 3**: the rest of the request runs inside [`db::tx::run_read_only`], so every
//!   database transaction it opens is `READ ONLY` and Postgres itself refuses a write;
//! - every GET is audited as `preview.viewed` (route template and status only, never a query
//!   string, an id or a body), written after the response, outside the read-only scope.
//!
//! Layer 1 is `domain::can`, which already denies every mutating capability in a preview.

use auth::session::SessionToken;
use axum::extract::{MatchedPath, Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use db::audit::{self, AuditEntry};
use db::sessions::SessionRow;
use db::tx::{run_read_only, with_user};
use serde_json::json;

use crate::{AppState, cookies, error::ApiError};

/// The session found for this request, if any; set by [`session_context`] for `Authed`.
#[derive(Debug, Clone)]
pub struct SessionCtx(pub SessionRow);

/// The only writes a preview session may make: leaving the preview, and signing out.
pub fn is_exempt(method: &Method, path: &str) -> bool {
    method == Method::POST && matches!(path, "/api/admin/preview/exit" | "/api/auth/sign-out")
}

fn is_safe(method: &Method) -> bool {
    matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS)
}

pub async fn session_context(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let Some(token) = cookies::get(req.headers(), &state.config.session_cookie_name)
        .and_then(|v| SessionToken::decode(&v))
    else {
        return next.run(req).await;
    };
    let session = match db::sessions::find(&state.db, &token.hash(), state.clock.now()).await {
        Ok(Some(s)) => s,
        // Unknown or expired: `Authed` answers 401 where authentication is required.
        Ok(None) => return next.run(req).await,
        Err(e) => return ApiError::Db(e).into_response(),
    };
    let Some(target) = session.preview_target else {
        req.extensions_mut().insert(SessionCtx(session));
        return next.run(req).await;
    };

    let method = req.method().clone();
    if is_exempt(&method, req.uri().path()) {
        req.extensions_mut().insert(SessionCtx(session));
        return next.run(req).await;
    }
    if !is_safe(&method) {
        return ApiError::PreviewReadOnly.into_response();
    }

    let admin = session.user_id;
    let role = session.preview_role.map(|r| r.as_uuid());
    let template = req
        .extensions()
        .get::<MatchedPath>()
        .map_or_else(|| "unmatched".to_string(), |m| m.as_str().to_string());
    req.extensions_mut().insert(SessionCtx(session));
    let res = run_read_only(next.run(req)).await;

    if method == Method::GET {
        let status = res.status().as_u16();
        let now = state.clock.now();
        let logged = with_user(&state.db, admin, async |c| {
            audit::record(
                c,
                AuditEntry {
                    actor: Some(admin),
                    preview_of: Some(admin),
                    action: "preview.viewed",
                    // A role preview is about the role, as its start is (XSEC-7).
                    target_type: if role.is_some() { "role" } else { "user" },
                    target_id: Some(role.unwrap_or(target.as_uuid())),
                    data: json!({ "path": template, "status": status }),
                    at: now,
                },
            )
            .await
        })
        .await;
        if let Err(e) = logged {
            tracing::warn!(error = %e, "could not audit a previewed request");
        }
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_exit_and_sign_out_posts_are_exempt() {
        assert!(is_exempt(&Method::POST, "/api/admin/preview/exit"));
        assert!(is_exempt(&Method::POST, "/api/auth/sign-out"));
        assert!(!is_exempt(&Method::GET, "/api/admin/preview/exit"));
        assert!(!is_exempt(&Method::POST, "/api/admin/preview/exit/"));
        assert!(!is_exempt(&Method::POST, "/api/admin/preview/123"));
        assert!(!is_exempt(&Method::DELETE, "/api/auth/sign-out"));
    }
}
