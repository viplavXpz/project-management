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
//! - Per-audience responses: the studio route returns `{id, expires_at}`; the project route
//!   returns `{"status":"invited","expires_at"}` for EVERY outcome and never an id (ruling R21a).
//! - Revoke and resend are staff operations (R21b); a client-side caller always gets the 404.
//! - A client-side inviter may grant only roles whose capabilities are a subset of their own on
//!   the project (R21c, `role_exceeds_inviter`).
//! - Throttling (R21d): 30 requests per inviter per hour (429 `rate_limited`), at most 3
//!   deliveries per target identifier per day (over it: same answer, send silently skipped).
//! - Duplicates: the studio route tells an Admin plainly (`409 already_exists` /
//!   `already_invited`). On the project route a studio-side inviter is told plainly too (`409
//!   is_staff`, `belongs_to_other_company`, `user_deactivated`, `already_member`; review S-8),
//!   while a client-side inviter never learns about other users: for an identifier that
//!   already belongs to a studio user, another company's client, a deactivated user, an active
//!   member of the project or someone the studio took off it (S-9) it writes nothing, sends
//!   nothing and answers exactly like a real invitation.
//! - Project invitations refuse an address of the studio's Workspace domains
//!   (`422 workspace_address`): staff sign in with Google and are invited on the studio route.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, post},
};
use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use db::invitations::{
    self, Actor, Concealed, Delivery, InviterSide, ProjectInvite, ProjectOutcome, SignInKind,
    StudioInvite, StudioOutcome,
};
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::clock::studio_tz;
use domain::identifier::{Identifier, normalise_identifier};
use domain::ids::{InvitationId, ProjectId, RoleId};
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

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct StudioBody {
    display_name: String,
    email: Option<String>,
    phone: Option<String>,
    role_id: RoleId,
    is_freelancer: bool,
    access_ends_on: Option<NaiveDate>,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct ProjectBody {
    display_name: String,
    email: Option<String>,
    phone: Option<String>,
    role_id: RoleId,
}

/// `{id, expires_at}`: the same for every audience.
#[derive(Serialize, utoipa::ToSchema)]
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

/// A name other people read, also in emails: one line, no invisible or bidirectional controls,
/// no links (review S-10).
fn display_name(raw: &str) -> Result<String, ApiError> {
    domain::text::clean_display_name(raw).ok_or_else(|| unprocessable("invalid_display_name"))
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

/// The domain part of a normalised email is one of the studio's Workspace domains
/// (`GOOGLE_WORKSPACE_DOMAIN` may list several, comma-separated; case-insensitive, exact).
fn in_workspace_domain(email: &str, workspace_domain: &str) -> bool {
    email
        .rsplit_once('@')
        .is_some_and(|(_, d)| auth::google::domain_listed(workspace_domain, d))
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
        ..Default::default()
    }
}

/// Send the invitation off the request path, with a delivery record (shown to staff as
/// "Delivery failed" when the last one failed) and bounded retries (`crate::delivery`).
/// Failures are logged and recorded without the recipient.
fn deliver(state: &AppState, invitation: InvitationId, d: Delivery) {
    let email = state.email.clone();
    let whatsapp = state.whatsapp.clone();
    let message = d.is_email().then(|| invitation_email(state, &d));
    let template = state.config.whatsapp_invite_template.clone();
    let link = sign_in_link(state);
    let channel = if message.is_some() {
        "email"
    } else {
        "whatsapp"
    };
    let send = move || {
        let (email, whatsapp, message) = (email.clone(), whatsapp.clone(), message.clone());
        let (to, template) = (d.identifier.clone(), template.clone());
        let params = vec![d.inviter_name.clone(), link.clone()];
        async move {
            match message {
                Some(m) => email.send(m).await,
                None => whatsapp.send_template(&to, &template, params).await,
            }
        }
    };
    let purpose = db::deliveries::Purpose::Invitation(invitation);
    let plan = crate::delivery::Plan::for_channel(&state.config, channel);
    crate::delivery::spawn(state.db.clone(), purpose, plan, send);
}

// ---------------------------------------------------------------------------------------------
// Studio invitations
// ---------------------------------------------------------------------------------------------

enum StudioResult {
    Rejected(ApiError),
    /// The outcome, and whether the per-target delivery cap allows sending.
    Done(StudioOutcome, bool),
}

#[utoipa::path(
    post, path = "/api/admin/invitations/studio", tag = "invitations",
    security(("session" = [])),
    request_body = StudioBody,
    responses((status = 201, body = InvitationResponse), (status = 404), (status = 409), (status = 422), (status = 429))
)]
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
    crate::scope::check_dates(&[body.access_ends_on])?;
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
        if !invitations::reserve_request(conn, now).await? {
            return Ok(StudioResult::Rejected(ApiError::RateLimited));
        }
        let role = match invitations::role_info(conn, body.role_id).await? {
            None => return Ok(StudioResult::Rejected(unprocessable("unknown_role"))),
            Some(r) => r,
        };
        if role.side != Side::Studio {
            return Ok(StudioResult::Rejected(unprocessable("role_side_mismatch")));
        }
        // Never invite someone into more than the inviter holds (review C-1).
        if let Some(record) = db::roles::get_role(conn, body.role_id).await?
            && !crate::scope::role_within_actor(&principal, &record)
        {
            return Ok(StudioResult::Rejected(unprocessable("role_exceeds_actor")));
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
        let send = match &outcome {
            StudioOutcome::Created(issued) => {
                invitations::reserve_delivery(conn, &issued.delivery.identifier, now).await?
            }
            _ => false,
        };
        Ok::<_, ApiError>(StudioResult::Done(outcome, send))
    })
    .await?;

    match result {
        StudioResult::Rejected(e) => Err(e),
        StudioResult::Done(StudioOutcome::AlreadyExists, _) => {
            Err(ApiError::Conflict("already_exists"))
        }
        StudioResult::Done(StudioOutcome::AlreadyInvited, _) => {
            Err(ApiError::Conflict("already_invited"))
        }
        StudioResult::Done(StudioOutcome::Created(issued), send) => {
            let body = InvitationResponse::new(issued.id.as_uuid(), issued.expires_at);
            if send {
                deliver(&state, issued.id, issued.delivery);
            }
            Ok((StatusCode::CREATED, Json(body)).into_response())
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Client project invitations
// ---------------------------------------------------------------------------------------------

enum ProjectResult {
    Rejected(ApiError),
    /// The outcome, and whether the per-target delivery cap allows sending.
    Done(ProjectOutcome, bool),
}

/// The same body for every outcome and every inviter: no id of any kind (R21a).
#[derive(Serialize, utoipa::ToSchema)]
struct ProjectInvitedResponse {
    status: &'static str,
    expires_at: String,
}

/// A client-side inviter may grant only roles whose capabilities they hold themselves on the
/// project; a studio-side inviter (who passed `client.invite`) may grant any client role. The
/// answer depends only on the inviter and the role, never on the invitee.
fn role_within_inviter(principal: &Principal, project: ProjectId, role_caps: &[String]) -> bool {
    if principal.side == Side::Studio {
        return true;
    }
    let Some(own) = principal.memberships.get(&project) else {
        return false;
    };
    role_caps
        .iter()
        .all(|key| Cap::from_key(key).is_some_and(|cap| own.caps.contains(cap)))
}

/// The `409` a studio inviter gets when a project invitation wrote nothing. A lost race means
/// a concurrent request created the invitation: that is success.
fn studio_conflict(reason: Concealed) -> Option<&'static str> {
    match reason {
        Concealed::IsStaff => Some("is_staff"),
        Concealed::OtherCompany => Some("belongs_to_other_company"),
        Concealed::Deactivated => Some("user_deactivated"),
        Concealed::AlreadyMember => Some("already_member"),
        // The studio may bring back someone it removed, so this never reaches a studio inviter.
        Concealed::Removed | Concealed::LostRace => None,
    }
}

#[utoipa::path(
    post, path = "/api/projects/{id}/invitations", tag = "invitations",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    request_body = ProjectBody,
    responses((status = 201, body = ProjectInvitedResponse, description = "Identical for every outcome for a client-side inviter"), (status = 404), (status = 409, description = "Studio inviters only: is_staff, belongs_to_other_company, user_deactivated, already_member"), (status = 422), (status = 429))
)]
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
            if !invitations::reserve_request(conn, now).await? {
                return Ok(Some(ProjectResult::Rejected(ApiError::RateLimited)));
            }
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
            // Studio staff sign in with Google and never become a client of a project (S-8).
            // Depends only on the address typed, so it reveals nothing about who exists.
            if let Identifier::Email(e) = &identifier
                && in_workspace_domain(e, &state.config.google_workspace_domain)
            {
                return Ok(Some(ProjectResult::Rejected(unprocessable(
                    "workspace_address",
                ))));
            }
            match invitations::role_info(conn, body.role_id).await? {
                None => return Ok(Some(ProjectResult::Rejected(unprocessable("unknown_role")))),
                Some(r) if r.side != Side::Client => {
                    return Ok(Some(ProjectResult::Rejected(unprocessable(
                        "role_side_mismatch",
                    ))));
                }
                Some(_) => {}
            }
            let caps = invitations::role_caps(conn, body.role_id).await?;
            if !role_within_inviter(&principal, project, &caps) {
                return Ok(Some(ProjectResult::Rejected(unprocessable(
                    "role_exceeds_inviter",
                ))));
            }
            let outcome = invitations::create_project(
                conn,
                actor_of(&principal),
                match principal.side {
                    Side::Studio => InviterSide::Studio,
                    Side::Client => InviterSide::Client,
                },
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
            let send = match &outcome {
                ProjectOutcome::Created(issued) => {
                    invitations::reserve_delivery(conn, &issued.delivery.identifier, now).await?
                }
                ProjectOutcome::Concealed(_) => false,
            };
            Ok(Some(ProjectResult::Done(outcome, send)))
        },
    )
    .await?;

    match result {
        ProjectResult::Rejected(e) => return Err(e),
        // The studio is told plainly what happened (review S-8); a client-side inviter never is.
        ProjectResult::Done(ProjectOutcome::Concealed(reason), _)
            if principal.side == Side::Studio =>
        {
            if let Some(code) = studio_conflict(reason) {
                return Err(ApiError::Conflict(code));
            }
        }
        ProjectResult::Done(ProjectOutcome::Created(issued), true) => {
            deliver(&state, issued.id, issued.delivery);
        }
        // Over the per-target delivery cap, or nothing was created: no message.
        ProjectResult::Done(..) => {}
    }
    // For a client-side inviter: the same status, shape and expiry rule whatever happened
    // (created, attached to an existing colleague, concealed, over the delivery cap).
    let body = ProjectInvitedResponse {
        status: "invited",
        expires_at: (now + invitations::ttl()).to_rfc3339_opts(SecondsFormat::Millis, true),
    };
    Ok((StatusCode::CREATED, Json(body)).into_response())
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
    // Staff operations: a client-side principal can never revoke or resend (R21b).
    if p.side != Side::Studio {
        return false;
    }
    match inv.project_id {
        None => can(p, Cap::UsersManage, None),
        Some(project) => can(p, Cap::ClientInvite, Some(project)),
    }
}

/// A studio invitation into a role holding more than the actor's own is not theirs to resend or
/// withdraw (review S3-9), just as they could not have sent it: `422 role_exceeds_actor`.
async fn within_actor(
    conn: &mut sqlx::PgConnection,
    principal: &domain::principal::Principal,
    inv: &invitations::Managed,
) -> Result<(), ApiError> {
    if inv.side == Side::Studio
        && let Some(role) = db::roles::get_role(conn, inv.role_id).await?
        && !crate::scope::role_within_actor(principal, &role)
    {
        return Err(unprocessable("role_exceeds_actor"));
    }
    Ok(())
}

#[utoipa::path(
    delete, path = "/api/admin/invitations/{id}", tag = "invitations",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    responses((status = 200, body = crate::routes::admin_users::PeopleChangeResult), (status = 404), (status = 422, description = "role_exceeds_actor"))
)]
async fn revoke(
    State(state): State<AppState>,
    Authed(principal): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let id = parse_invitation_id(&raw)?;
    let now = state.clock.now();
    let notices = with_user(&state.db, principal.user_id, async |conn| {
        // A project invitation changes who can act on the project: under its lock, taken
        // before the invitation row (review S3-3).
        let project = invitations::pending_project(conn, id).await?;
        if let Some(project) = project {
            db::project_people::lock(conn, project).await?;
        }
        let inv = match invitations::find_pending(conn, id).await? {
            Some(inv) if may_manage(&principal, &inv) && inv.project_id == project => inv,
            _ => return Ok::<_, ApiError>(None),
        };
        within_actor(conn, &principal, &inv).await?;
        // Allowed even for the last one who could confirm or decide (Plan 3B D8); the answer
        // says which project that leaves to the studio's recording (gate C-1).
        let notices = match (project, invitations::invitee_of(conn, inv.id).await?) {
            (Some(project), Some(user)) => {
                crate::routes::admin_users::decider_notices(conn, user, Some(project), now).await?
            }
            _ => Vec::new(),
        };
        invitations::revoke(conn, actor_of(&principal), inv, now).await?;
        Ok(Some(notices))
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(crate::routes::admin_users::PeopleChangeResult { notices }).into_response())
}

#[utoipa::path(
    post, path = "/api/admin/invitations/{id}/resend", tag = "invitations",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    responses((status = 200, body = InvitationResponse), (status = 404), (status = 422, description = "role_exceeds_actor"), (status = 429))
)]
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
        within_actor(conn, &principal, &inv).await?;
        if !invitations::reserve_request(conn, now).await? {
            return Err(ApiError::RateLimited);
        }
        let issued = invitations::resend(conn, actor_of(&principal), inv, now).await?;
        // Resends count against the per-target delivery cap; over it the answer is the same
        // and only the send is skipped.
        let send = invitations::reserve_delivery(conn, &issued.delivery.identifier, now).await?;
        Ok(Some((issued, send)))
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    let (issued, send) = issued;
    let body = InvitationResponse::new(issued.id.as_uuid(), issued.expires_at);
    if send {
        deliver(&state, issued.id, issued.delivery);
    }
    Ok((StatusCode::OK, Json(body)).into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(invite_studio, invite_to_project, revoke, resend),
    components(schemas(StudioBody, ProjectBody, InvitationResponse, ProjectInvitedResponse))
)]
pub struct Doc;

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
        // The studio may use several domains (xperie.nz is a brand of xplorazzi.com).
        assert!(in_workspace_domain(
            "a@xplorazzi.com",
            "xperie.nz, xplorazzi.com"
        ));
        assert!(in_workspace_domain(
            "a@xperie.nz",
            "xperie.nz, xplorazzi.com"
        ));
        assert!(!in_workspace_domain(
            "a@xplorazzi.com.evil.io",
            "xperie.nz, xplorazzi.com"
        ));
        assert!(!in_workspace_domain(
            "a@gmail.com",
            "xperie.nz, xplorazzi.com"
        ));
    }
}
