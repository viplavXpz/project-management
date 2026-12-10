//! Preview as: an Admin views the app as another person, read-only and audited (Task 10).
//!
//! `POST /api/admin/preview/{user_id}` starts a one-hour preview session owned by the Admin
//! (ruling R6: `sessions.user_id` = the Admin, `preview_target_id` = the previewed user) and
//! `POST /api/admin/preview/exit` restores the Admin's own session. The Admin's real session
//! token moves into the `xp_session_admin` cookie for the duration. Read-only enforcement lives
//! in `preview_guard` (middleware + database) and `domain::can`.

use auth::session::{SESSION_MAX_AGE_SECS, SessionToken, preview_ttl};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use db::audit::{self, AuditEntry};
use db::sessions::NewSession;
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::UserId;
use serde_json::json;

use super::auth::{bad_random, user_agent};
use crate::{AppState, cookies, error::ApiError, extract::Authed};

// The cookie holding the Admin's real session token while a preview is active is
// `Config::admin_cookie_name()` (the session cookie's name plus `_admin`; `__Host-` prefixed on
// https origins, Plan 8 H6).

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/preview/exit", post(exit))
        .route("/api/admin/preview/role/{role_id}", post(start_role))
        .route("/api/admin/preview/{user_id}", post(start))
}

fn append(res: &mut Response, cookie: HeaderValue) {
    res.headers_mut().append(header::SET_COOKIE, cookie);
}

enum Started {
    Yes,
    No,
    Stronger,
    AccessEnded,
    ClientRole,
}

#[utoipa::path(
    post, path = "/api/admin/preview/{user_id}", tag = "admin",
    security(("session" = [])),
    params(("user_id" = uuid::Uuid, Path, description = "The person to view the app as")),
    responses((status = 204, description = "Preview session started (cookies set)"), (status = 403, description = "preview_read_only"), (status = 404), (status = 422, description = "preview_needs_all_projects, preview_target_stronger, preview_access_ended"))
)]
async fn start(
    State(state): State<AppState>,
    Authed(p): Authed,
    headers: HeaderMap,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    // A preview cannot start another preview, and only holders of the capability may preview.
    if p.preview_of.is_some() || !can(&p, Cap::PreviewAsUse, None) {
        return Err(ApiError::NotFound);
    }
    let target = raw
        .parse::<uuid::Uuid>()
        .map(UserId)
        .map_err(|_| ApiError::NotFound)?;
    if target == p.user_id {
        return Err(ApiError::NotFound);
    }
    // A preview shows the target's projects, whoever they are (a client's, an artist's): only
    // someone whose own role reaches every project may see them that way (review S3-2).
    if p.studio_role.as_ref().map(|r| r.scope) != Some(domain::principal::ProjectScope::All) {
        return Err(ApiError::Unprocessable("preview_needs_all_projects"));
    }
    let name = state.config.session_cookie_name.as_str();
    let admin_cookie = cookies::get(&headers, name).ok_or(ApiError::SignedOut)?;

    let now = state.clock.now();
    let expires_at = now + preview_ttl();
    let token = SessionToken::generate().map_err(bad_random)?;
    let ua = user_agent(&headers);
    let started = with_user(&state.db, p.user_id, async |c| {
        // RLS keeps this to the Admin's own studio; only an active person can be previewed.
        let active: Option<bool> =
            sqlx::query_scalar("select status = 'active' from app.users where id = $1")
                .bind(target.as_uuid())
                .fetch_optional(&mut *c)
                .await?;
        if active != Some(true) {
            return Ok::<Started, sqlx::Error>(Started::No);
        }
        // A freelancer whose access ended cannot sign in, so there is nothing to preview
        // (review P-3 v2): the preview would only sign the previewer out.
        let ends: Option<chrono::NaiveDate> = sqlx::query_scalar(
            "select access_ends_on from app.studio_memberships where user_id = $1 and is_freelancer",
        )
        .bind(target.as_uuid())
        .fetch_optional(&mut *c)
        .await?
        .flatten();
        if ends.is_some_and(|day| now > domain::clock::end_of_day_ist(day)) {
            return Ok(Started::AccessEnded);
        }
        // Never preview someone whose studio role holds more than the previewer's (C-3).
        let target_role: Option<uuid::Uuid> = sqlx::query_scalar(
            "select role_id from app.studio_memberships where user_id = $1",
        )
        .bind(target.as_uuid())
        .fetch_optional(&mut *c)
        .await?;
        if let Some(role) = target_role
            && let Some(role) = db::roles::get_role(&mut *c, domain::ids::RoleId(role)).await?
            && !crate::scope::role_within_actor(&p, &role)
        {
            return Ok(Started::Stronger);
        }
        db::sessions::create(
            &mut *c,
            NewSession {
                studio_id: p.studio_id,
                user_id: p.user_id,
                token_hash: &token.hash(),
                now,
                expires_at,
                user_agent: ua.as_deref(),
                preview_target: Some(target),
            },
        )
        .await?;
        audit::record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: Some(p.user_id),
                action: "preview.started",
                target_type: "user",
                target_id: Some(target.as_uuid()),
                data: json!({ "expires_at": expires_at }),
                at: now,
            },
        )
        .await?;
        Ok(Started::Yes)
    })
    .await?;
    match started {
        Started::Yes => {}
        Started::No => return Err(ApiError::NotFound),
        Started::Stronger => {
            return Err(ApiError::Unprocessable("preview_target_stronger"));
        }
        Started::AccessEnded => {
            return Err(ApiError::Unprocessable("preview_access_ended"));
        }
        Started::ClientRole => unreachable!("a person preview never meets a client role"),
    }

    let secure = state.config.cookie_secure();
    let mut res = StatusCode::NO_CONTENT.into_response();
    append(
        &mut res,
        cookies::set(
            name,
            &token.encode(),
            "/",
            preview_ttl().num_seconds(),
            secure,
        )?,
    );
    append(
        &mut res,
        cookies::set(
            &state.config.admin_cookie_name(),
            &admin_cookie,
            "/",
            SESSION_MAX_AGE_SECS,
            secure,
        )?,
    );
    Ok(res)
}

#[utoipa::path(
    post, path = "/api/admin/preview/role/{role_id}", tag = "admin",
    security(("session" = [])),
    params(("role_id" = uuid::Uuid, Path, description = "The studio role to view the app as")),
    responses((status = 204, description = "Role preview started (cookies set)"), (status = 403, description = "preview_read_only"), (status = 404), (status = 422, description = "preview_needs_all_projects, preview_target_stronger, preview_role_studio_only"))
)]
async fn start_role(
    State(state): State<AppState>,
    Authed(p): Authed,
    headers: HeaderMap,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    // SPEC-6: the app as a studio role (its capabilities, across every project), read-only.
    if p.preview_of.is_some() || !can(&p, Cap::PreviewAsUse, None) {
        return Err(ApiError::NotFound);
    }
    let role_id = raw
        .parse::<uuid::Uuid>()
        .map(domain::ids::RoleId)
        .map_err(|_| ApiError::NotFound)?;
    if p.studio_role.as_ref().map(|r| r.scope) != Some(domain::principal::ProjectScope::All) {
        return Err(ApiError::Unprocessable("preview_needs_all_projects"));
    }
    let name = state.config.session_cookie_name.as_str();
    let admin_cookie = cookies::get(&headers, name).ok_or(ApiError::SignedOut)?;

    let now = state.clock.now();
    let expires_at = now + preview_ttl();
    let token = SessionToken::generate().map_err(bad_random)?;
    let ua = user_agent(&headers);
    let started = with_user(&state.db, p.user_id, async |c| {
        let Some(role) = db::roles::get_role(&mut *c, role_id).await? else {
            return Ok::<Started, sqlx::Error>(Started::No);
        };
        // Client roles act per project, so they have nothing to show without a person; a sales
        // role is not a studio role either.
        if role.side != domain::principal::Side::Studio || role.area != db::roles::RoleArea::Studio
        {
            return Ok(Started::ClientRole);
        }
        if !crate::scope::role_within_actor(&p, &role) {
            return Ok(Started::Stronger);
        }
        db::sessions::create_with_role(
            &mut *c,
            NewSession {
                studio_id: p.studio_id,
                user_id: p.user_id,
                token_hash: &token.hash(),
                now,
                expires_at,
                user_agent: ua.as_deref(),
                preview_target: Some(p.user_id),
            },
            Some(role_id),
        )
        .await?;
        audit::record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: Some(p.user_id),
                action: "preview.started",
                target_type: "role",
                target_id: Some(role_id.as_uuid()),
                data: json!({ "expires_at": expires_at, "role": role.name }),
                at: now,
            },
        )
        .await?;
        Ok(Started::Yes)
    })
    .await?;
    match started {
        Started::Yes => {}
        Started::No => return Err(ApiError::NotFound),
        Started::Stronger => return Err(ApiError::Unprocessable("preview_target_stronger")),
        Started::ClientRole => return Err(ApiError::Unprocessable("preview_role_studio_only")),
        Started::AccessEnded => return Err(ApiError::Unprocessable("preview_access_ended")),
    }
    let secure = state.config.cookie_secure();
    let mut res = StatusCode::NO_CONTENT.into_response();
    append(
        &mut res,
        cookies::set(
            name,
            &token.encode(),
            "/",
            preview_ttl().num_seconds(),
            secure,
        )?,
    );
    append(
        &mut res,
        cookies::set(
            &state.config.admin_cookie_name(),
            &admin_cookie,
            "/",
            SESSION_MAX_AGE_SECS,
            secure,
        )?,
    );
    Ok(res)
}

/// Both cookies cleared and `401 signed_out`: never leave a half-state.
fn signed_out(state: &AppState) -> Result<Response, ApiError> {
    let secure = state.config.cookie_secure();
    let mut res = (
        StatusCode::UNAUTHORIZED,
        Json(json!({ "error": "signed_out" })),
    )
        .into_response();
    append(
        &mut res,
        cookies::set(&state.config.session_cookie_name, "", "/", 0, secure)?,
    );
    append(
        &mut res,
        cookies::set(&state.config.admin_cookie_name(), "", "/", 0, secure)?,
    );
    Ok(res)
}

#[utoipa::path(
    post, path = "/api/admin/preview/exit", tag = "admin",
    responses((status = 204, description = "Admin session restored"), (status = 401, description = "signed_out; both cookies cleared"))
)]
async fn exit(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    let name = state.config.session_cookie_name.as_str();
    let now = state.clock.now();
    let admin_raw = cookies::get(&headers, &state.config.admin_cookie_name());
    let Some(admin_token) = admin_raw.as_deref().and_then(SessionToken::decode) else {
        // No preview to leave (it ended in another tab): an ordinary, live session is left as it
        // is, so a stale "Exit preview" button never signs anyone out.
        let current = cookies::get(&headers, name).and_then(|v| SessionToken::decode(&v));
        if let Some(t) = current
            && db::sessions::find(&state.db, &t.hash(), now)
                .await?
                .is_some_and(|s| s.preview_target.is_none())
        {
            return Ok(StatusCode::NO_CONTENT.into_response());
        }
        return signed_out(&state);
    };
    // The saved cookie must be a live, non-preview session.
    let Some(admin) = db::sessions::find(&state.db, &admin_token.hash(), now)
        .await?
        .filter(|s| s.preview_target.is_none())
    else {
        return signed_out(&state);
    };

    // End the current preview session. If the browser's current session belongs to anyone other
    // than the saved Admin (a different person's preview OR ordinary session, e.g. on a shared
    // browser profile), the state is inconsistent: refuse, touching nobody's session. An expired
    // or unknown current session is fine: the Admin is simply restored.
    let current = cookies::get(&headers, name).and_then(|v| SessionToken::decode(&v));
    let current_row = match &current {
        Some(t) => db::sessions::find(&state.db, &t.hash(), now).await?,
        None => None,
    };
    if current_row
        .as_ref()
        .is_some_and(|s| s.user_id != admin.user_id)
    {
        return signed_out(&state);
    }
    let preview = current_row.filter(|s| s.preview_target.is_some());
    if let (Some(current), Some(preview)) = (current, preview)
        && let Some(target) = preview.preview_target
    {
        let role = preview.preview_role.map(|r| r.as_uuid());
        with_user(&state.db, admin.user_id, async |c| {
            db::sessions::delete(&mut *c, &current.hash()).await?;
            audit::record(
                c,
                AuditEntry {
                    actor: Some(admin.user_id),
                    preview_of: Some(admin.user_id),
                    action: "preview.ended",
                    target_type: if role.is_some() { "role" } else { "user" },
                    target_id: Some(role.unwrap_or(target.as_uuid())),
                    data: json!({}),
                    at: now,
                },
            )
            .await
        })
        .await?;
    }

    let secure = state.config.cookie_secure();
    let mut res = StatusCode::NO_CONTENT.into_response();
    let restored = admin_raw.unwrap_or_default();
    append(
        &mut res,
        cookies::set(name, &restored, "/", SESSION_MAX_AGE_SECS, secure)?,
    );
    append(
        &mut res,
        cookies::set(&state.config.admin_cookie_name(), "", "/", 0, secure)?,
    );
    Ok(res)
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(start, start_role, exit))]
pub struct Doc;
