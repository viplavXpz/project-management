//! Invitations for studio users and client project members.
//!
//! - `POST /api/admin/invitations/studio` (needs `users.manage`)
//! - `POST /api/projects/{id}/invitations` (needs `client.invite` on that project)
//! - `DELETE /api/admin/invitations/{id}` (revoke) and `POST .../{id}/resend`
//!
//! Rules:
//! - Anything the caller may not do or see is the uniform `404` (checked before the body is
//!   looked at, so validation errors never reveal what exists).
//! - There is no token: the message links to `{APP_ORIGIN}/sign-in` and nothing else. The
//!   invitee proves the identifier by a normal sign-in, which accepts the invitation.
//! - Delivery runs off the request path (like sign-in codes), after the transaction commits.
//! - Per-audience responses: `{id, expires_at}` only.
//! - Duplicates: the studio route tells an Admin plainly (`409 already_exists` /
//!   `already_invited`). The project route never reveals other users: for an identifier that
//!   already belongs to a studio user, another company's client, a deactivated user or an
//!   active member of the project it writes nothing, sends nothing and answers `201` with a
//!   fresh random `id` (which no endpoint will accept) exactly like a real invitation.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, post},
};
use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use db::invitations::{
    self, Actor, Delivery, Issued, ProjectInvite, ProjectOutcome, SignInKind, StudioInvite,
    StudioOutcome,
};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::clock::studio_tz;
use domain::identifier::{Identifier, normalise_identifier};
use domain::ids::{InvitationId, RoleId};
use domain::principal::{Principal, ProjectScope, Side};
use providers::EmailMessage;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::auth::DEFAULT_PHONE_REGION,
    scope::{load_in_project, parse_project_id},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/invitations/studio", post(invite_studio))
        .route("/api/projects/{id}/invitations", post(invite_to_project))
        .route("/api/admin/invitations/{id}", delete(revoke))
        .route("/api/admin/invitations/{id}/resend", post(resend))
}

const DISPLAY_NAME_MAX_CHARS: usize = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StudioBody {
    display_name: String,
    email: Option<String>,
    phone: Option<String>,
    role_id: RoleId,
    is_freelancer: bool,
    access_ends_on: Option<NaiveDate>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectBody {
    display_name: String,
    email: Option<String>,
    phone: Option<String>,
    role_id: RoleId,
}

/// `{id, expires_at}`: the same for every audience.
#[derive(Serialize)]
struct InvitationResponse {
    id: Uuid,
    expires_at: String,
}

impl InvitationResponse {
    fn new(id: Uuid, expires_at: DateTime<Utc>) -> Self {
        Self {
            id,
            expires_at: expires_at.to_rfc3339_opts(SecondsFormat::Millis, true),
        }
    }
}

fn unprocessable(code: &'static str) -> ApiError {
    ApiError::Unprocessable(code)
}

fn display_name(raw: &str) -> Result<String, ApiError> {
    let name = raw.trim();
    if name.is_empty() || name.chars().count() > DISPLAY_NAME_MAX_CHARS || name.contains('\0') {
        return Err(unprocessable("invalid_display_name"));
    }
    Ok(name.to_string())
}

/// Exactly one of email / phone, normalised.
fn identifier(email: Option<&str>, phone: Option<&str>) -> Result<Identifier, ApiError> {
    let invalid = || unprocessable("invalid_identifier");
    let (raw, want_email) = match (email, phone) {
        (Some(e), None) => (e, true),
        (None, Some(p)) => (p, false),
        _ => return Err(invalid()),
    };
    if raw.contains('\0') {
        return Err(invalid());
    }
    let parsed = normalise_identifier(raw, DEFAULT_PHONE_REGION).map_err(|_| invalid())?;
    match (&parsed, want_email) {
        (Identifier::Email(_), true) | (Identifier::Phone(_), false) => Ok(parsed),
        _ => Err(invalid()),
    }
}

fn actor_of(p: &Principal) -> Actor {
    Actor {
        user: p.user_id,
        preview_of: p.preview_of,
    }
}

/// The domain part of a normalised email equals the Workspace domain (case-insensitive).
fn in_workspace_domain(email: &str, workspace_domain: &str) -> bool {
    let want = workspace_domain
        .trim()
        .trim_start_matches('@')
        .to_lowercase();
    !want.is_empty()
        && email
            .rsplit_once('@')
            .is_some_and(|(_, d)| d.to_lowercase() == want)
}

// ---------------------------------------------------------------------------------------------
// Delivery
// ---------------------------------------------------------------------------------------------

fn sign_in_link(state: &AppState) -> String {
    format!("{}/sign-in", state.config.app_origin.trim_end_matches('/'))
}

/// The invitation email. Contains only a link to the sign-in page: no token, no query string.
fn invitation_email(state: &AppState, d: &Delivery) -> EmailMessage {
    let link = sign_in_link(state);
    let inviter = &d.inviter_name;
    let how = match d.kind {
        SignInKind::Google => format!("Sign in with your Google Workspace account:\n{link}\n"),
        SignInKind::Code => format!(
            "Open the sign-in page, enter this email address and request a one-time code. \
             We will email you the code.\n{link}\n"
        ),
    };
    EmailMessage {
        to: d.identifier.clone(),
        subject: "You are invited to Xperienz".into(),
        text: format!(
            "{inviter} has invited you to Xperienz.\n\n{how}\nThis invitation expires in 7 days."
        ),
        html: None,
        configuration_set: None,
    }
}

/// Send the invitation off the request path. Failures are logged without the recipient.
fn deliver(state: &AppState, d: Delivery) {
    let email = state.email.clone();
    let whatsapp = state.whatsapp.clone();
    let message = d.is_email().then(|| invitation_email(state, &d));
    let template = state.config.whatsapp_invite_template.clone();
    let link = sign_in_link(state);
    tokio::spawn(async move {
        let (channel, result) = match message {
            Some(m) => ("email", email.send(m).await),
            None => (
                "whatsapp",
                whatsapp
                    .send_template(&d.identifier, &template, vec![d.inviter_name, link])
                    .await,
            ),
        };
        if let Err(e) = result {
            tracing::warn!(channel, error = %e, "invitation delivery failed");
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Studio invitations
// ---------------------------------------------------------------------------------------------

enum StudioResult {
    Rejected(ApiError),
    Done(StudioOutcome),
}

async fn invite_studio(
    State(state): State<AppState>,
    Authed(principal): Authed,
    body: Result<Json<StudioBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    if !can(&principal, Cap::UsersManage, None) {
        return Err(ApiError::NotFound);
    }
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    let now = state.clock.now();
    let name = display_name(&body.display_name)?;
    let identifier = identifier(body.email.as_deref(), body.phone.as_deref())?;

    if body.is_freelancer {
        let today = now.with_timezone(&studio_tz()).date_naive();
        match body.access_ends_on {
            Some(end) if end >= today => {}
            _ => return Err(unprocessable("access_end_invalid")),
        }
    } else {
        if body.access_ends_on.is_some() {
            return Err(unprocessable("access_end_invalid"));
        }
        // Staff sign in only with Google: a Workspace address is required.
        match &identifier {
            Identifier::Email(e)
                if in_workspace_domain(e, &state.config.google_workspace_domain) => {}
            _ => return Err(unprocessable("workspace_email_required")),
        }
    }

    let result = with_user(&state.db, principal.user_id, async |conn| {
        let role = match invitations::role_info(conn, body.role_id).await? {
            None => return Ok(StudioResult::Rejected(unprocessable("unknown_role"))),
            Some(r) => r,
        };
        if role.side != Side::Studio {
            return Ok(StudioResult::Rejected(unprocessable("role_side_mismatch")));
        }
        // A freelancer signs in with a code, so they must not hold a role that reaches every
        // project (never Admin/Lead-like access without Google).
        if body.is_freelancer && role.scope != Some(ProjectScope::Assigned) {
            return Ok(StudioResult::Rejected(unprocessable(
                "role_not_allowed_for_freelancer",
            )));
        }
        let outcome = invitations::create_studio(
            conn,
            actor_of(&principal),
            &StudioInvite {
                display_name: &name,
                identifier: &identifier,
                role_id: body.role_id,
                is_freelancer: body.is_freelancer,
                access_ends_on: body.access_ends_on,
            },
            now,
        )
        .await?;
        Ok::<_, ApiError>(StudioResult::Done(outcome))
    })
    .await?;

    match result {
        StudioResult::Rejected(e) => Err(e),
        StudioResult::Done(StudioOutcome::AlreadyExists) => {
            Err(ApiError::Conflict("already_exists"))
        }
        StudioResult::Done(StudioOutcome::AlreadyInvited) => {
            Err(ApiError::Conflict("already_invited"))
        }
        StudioResult::Done(StudioOutcome::Created(issued)) => Ok(created(&state, issued)),
    }
}

fn created(state: &AppState, issued: Issued) -> Response {
    let body = InvitationResponse::new(issued.id.as_uuid(), issued.expires_at);
    deliver(state, issued.delivery);
    (StatusCode::CREATED, Json(body)).into_response()
}

// ---------------------------------------------------------------------------------------------
// Client project invitations
// ---------------------------------------------------------------------------------------------

enum ProjectResult {
    Rejected(ApiError),
    Done(ProjectOutcome),
}

async fn invite_to_project(
    State(state): State<AppState>,
    Authed(principal): Authed,
    Path(raw_project): Path<String>,
    body: Result<Json<ProjectBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    let now = state.clock.now();

    // `can(client.invite, project)` then the RLS-scoped load: 404 for both denials. The whole
    // invitation is written inside the same transaction as the project lookup.
    let result = load_in_project(
        &state,
        &principal,
        project,
        Cap::ClientInvite,
        async |conn| {
            let Some(company) = invitations::project_company(conn, project).await? else {
                return Ok(None);
            };
            let Ok(Json(body)) = &body else {
                return Ok(Some(ProjectResult::Rejected(ApiError::InvalidRequest)));
            };
            let name = match display_name(&body.display_name) {
                Ok(n) => n,
                Err(e) => return Ok(Some(ProjectResult::Rejected(e))),
            };
            let identifier = match identifier(body.email.as_deref(), body.phone.as_deref()) {
                Ok(i) => i,
                Err(e) => return Ok(Some(ProjectResult::Rejected(e))),
            };
            match invitations::role_info(conn, body.role_id).await? {
                None => return Ok(Some(ProjectResult::Rejected(unprocessable("unknown_role")))),
                Some(r) if r.side != Side::Client => {
                    return Ok(Some(ProjectResult::Rejected(unprocessable(
                        "role_side_mismatch",
                    ))));
                }
                Some(_) => {}
            }
            let outcome = invitations::create_project(
                conn,
                actor_of(&principal),
                project,
                company,
                &ProjectInvite {
                    display_name: &name,
                    identifier: &identifier,
                    role_id: body.role_id,
                },
                now,
            )
            .await?;
            Ok(Some(ProjectResult::Done(outcome)))
        },
    )
    .await?;

    match result {
        ProjectResult::Rejected(e) => Err(e),
        ProjectResult::Done(ProjectOutcome::Created(issued)) => Ok(created(&state, issued)),
        ProjectResult::Done(ProjectOutcome::Concealed) => {
            // Same status, same shape, same expiry rule as a real invitation; the id is
            // unusable. Nothing was written and nothing is sent.
            let body = InvitationResponse::new(Uuid::now_v7(), now + invitations::ttl());
            Ok((StatusCode::CREATED, Json(body)).into_response())
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Revoke and resend
// ---------------------------------------------------------------------------------------------

fn parse_invitation_id(raw: &str) -> Result<InvitationId, ApiError> {
    raw.parse::<Uuid>()
        .map(InvitationId)
        .map_err(|_| ApiError::NotFound)
}

/// Studio invitations need `users.manage`; client invitations need `client.invite` on their
/// project (so a client lead manages exactly the invitations of projects they belong to).
fn may_manage(p: &Principal, inv: &invitations::Managed) -> bool {
    match inv.project_id {
        None => can(p, Cap::UsersManage, None),
        Some(project) => can(p, Cap::ClientInvite, Some(project)),
    }
}

async fn revoke(
    State(state): State<AppState>,
    Authed(principal): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let id = parse_invitation_id(&raw)?;
    let now = state.clock.now();
    with_user(&state.db, principal.user_id, async |conn| {
        let inv = match invitations::find_pending(conn, id).await? {
            Some(inv) if may_manage(&principal, &inv) => inv,
            _ => return Ok::<_, ApiError>(None),
        };
        invitations::revoke(conn, actor_of(&principal), inv, now).await?;
        Ok(Some(()))
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn resend(
    State(state): State<AppState>,
    Authed(principal): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let id = parse_invitation_id(&raw)?;
    let now = state.clock.now();
    let issued = with_user(&state.db, principal.user_id, async |conn| {
        let inv = match invitations::find_pending(conn, id).await? {
            Some(inv) if may_manage(&principal, &inv) => inv,
            _ => return Ok::<_, ApiError>(None),
        };
        Ok(Some(
            invitations::resend(conn, actor_of(&principal), inv, now).await?,
        ))
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    let body = InvitationResponse::new(issued.id.as_uuid(), issued.expires_at);
    deliver(&state, issued.delivery);
    Ok((StatusCode::OK, Json(body)).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_domain_match_is_exact_and_case_insensitive() {
        assert!(in_workspace_domain("a@xperie.nz", "xperie.nz"));
        assert!(in_workspace_domain("a@xperie.nz", "Xperie.NZ"));
        assert!(!in_workspace_domain("a@sub.xperie.nz", "xperie.nz"));
        assert!(!in_workspace_domain("a@xperie.nz.evil.com", "xperie.nz"));
        assert!(!in_workspace_domain("a@gmail.com", ""));
    }
}
