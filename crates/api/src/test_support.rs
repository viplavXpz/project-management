//! Test-only endpoints for the browser tests (ruling R11). Compiled only with the
//! `test-endpoints` cargo feature: never in a default or release build.
//!
//! - `GET  /api/test/last-email?to=`   the newest captured email to an address (the sign-in code)
//! - `POST /api/test/seed`             wipe the database and create a small demo studio
//! - `POST /api/test/sign-in-as`       start a session for a seeded user (replaces Google sign-in,
//!   which a browser test cannot perform)

use std::sync::OnceLock;

use auth::session::{SESSION_MAX_AGE_SECS, SessionToken, session_ttl};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use db::roles::seed_builtin_roles;
use db::sessions::NewSession;
use db::testing::{MemberStatus, StudioFixture};
use domain::ids::{StudioId, UserId};
use providers::CaptureEmail;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::postgres::PgPoolOptions;
use uuid::Uuid;

use crate::{AppState, cookies, error::ApiError};

static CAPTURE: OnceLock<CaptureEmail> = OnceLock::new();

/// Called at startup with the capture mailbox the API sends through.
pub fn install(capture: &CaptureEmail) {
    let _ = CAPTURE.set(capture.clone());
}

/// Whether `origin` is a local development address. The destructive endpoints below (they wipe
/// the database and mint sessions) refuse to run anywhere else, even if this feature were ever
/// compiled into a deployed build by mistake.
pub fn allowed_origin(origin: &str) -> bool {
    ["http://localhost", "http://127.0.0.1"]
        .iter()
        .any(|local| {
            origin
                .strip_prefix(local)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
        })
}

/// A pool as the schema owner, only for a local origin and only when the owner URL is set.
async fn owner_pool(state: &AppState, max_connections: u32) -> Result<sqlx::PgPool, ApiError> {
    if !allowed_origin(&state.config.app_origin) || state.config.migrator_database_url.is_empty() {
        return Err(ApiError::NotFound);
    }
    Ok(PgPoolOptions::new()
        .max_connections(max_connections)
        .connect(&state.config.migrator_database_url)
        .await?)
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/test/last-email", get(last_email))
        .route("/api/test/seed", post(seed))
        .route("/api/test/sign-in-as", post(sign_in_as))
}

#[derive(Deserialize)]
struct ToQuery {
    to: String,
}

async fn last_email(Query(q): Query<ToQuery>) -> Result<Json<Value>, ApiError> {
    let capture = CAPTURE.get().ok_or(ApiError::NotFound)?;
    let wanted = q.to.trim().to_lowercase();
    capture
        .sent()
        .into_iter()
        .rev()
        .find(|m| m.to.to_lowercase() == wanted)
        .map(|m| Json(json!({ "to": m.to, "subject": m.subject, "text": m.text })))
        .ok_or(ApiError::NotFound)
}

/// A fresh studio "Xperienz": Admin Asha (asha@xperie.nz), a client company with client lead
/// Riya (riya@kestrel.com) who is on project KES-1 only, and project KES-2 she cannot see.
async fn seed(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let admin = owner_pool(&state, 2).await?;
    // The send logs are not tied to a studio by a foreign key: clear them too, or repeated test
    // runs exhaust the per-address sign-in limits.
    sqlx::query("truncate app.studios, app.otp_send_log, app.otp_challenges, app.invite_throttle_log cascade")
        .execute(&admin)
        .await?;
    let studio_id: Uuid =
        sqlx::query_scalar("insert into app.studios (name) values ('Xperienz') returning id")
            .fetch_one(&admin)
            .await?;
    let studio = StudioFixture {
        admin: admin.clone(),
        id: StudioId(studio_id),
    };
    let mut conn = admin.acquire().await?;
    let roles = seed_builtin_roles(&mut conn, studio.id).await?;
    drop(conn);

    let asha = studio.staff("Asha", "asha@xperie.nz", roles.admin).await?;
    let company = studio.client_company("Kestrel Films").await?;
    let riya = studio.client(company, "Riya", "riya@kestrel.com").await?;
    let p1 = studio.project(company, "KES-1", "Alpha").await?;
    let p2 = studio.project(company, "KES-2", "Beta").await?;
    studio
        .member(p1, riya, Some(roles.client_lead), MemberStatus::Active)
        .await?;
    Ok(Json(json!({
        "admin_user_id": asha,
        "admin_email": "asha@xperie.nz",
        "client_user_id": riya,
        "client_email": "riya@kestrel.com",
        "project_visible": p1,
        "project_hidden": p2,
    })))
}

#[derive(Deserialize)]
struct SignInAs {
    email: String,
}

async fn sign_in_as(
    State(state): State<AppState>,
    Json(body): Json<SignInAs>,
) -> Result<Response, ApiError> {
    let admin = owner_pool(&state, 1).await?;
    let row: Option<(Uuid, Uuid)> = sqlx::query_as(
        "select id, studio_id from app.users where email = $1::citext and status = 'active'",
    )
    .bind(body.email.trim())
    .fetch_optional(&admin)
    .await?;
    let (user, studio) = row.ok_or(ApiError::NotFound)?;
    let token = SessionToken::generate().map_err(|_| ApiError::Internal("random"))?;
    let now = state.clock.now();
    db::sessions::create(
        &state.db,
        NewSession {
            studio_id: StudioId(studio),
            user_id: UserId(user),
            token_hash: &token.hash(),
            now,
            expires_at: now + session_ttl(),
            user_agent: None,
            preview_target: None,
        },
    )
    .await?;
    let cookie = cookies::set(
        &state.config.session_cookie_name,
        &token.encode(),
        "/",
        SESSION_MAX_AGE_SECS,
        state.config.cookie_secure(),
    )?;
    Ok((StatusCode::NO_CONTENT, [(header::SET_COOKIE, cookie)]).into_response())
}

#[cfg(test)]
mod tests {
    use super::allowed_origin;

    #[test]
    fn only_a_local_origin_may_use_the_destructive_endpoints() {
        for ok in [
            "http://localhost:5173",
            "http://127.0.0.1:3000",
            "http://localhost",
        ] {
            assert!(allowed_origin(ok), "{ok}");
        }
        for bad in [
            "https://portal.xperie.nz",
            "http://localhost.evil.example",
            "http://127.0.0.1.evil.example",
            "https://localhost:5173",
            "",
        ] {
            assert!(!allowed_origin(bad), "{bad}");
        }
    }
}
