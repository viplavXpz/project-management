//! Invitations for studio users and client project members.
//!
//! - `POST /api/admin/invitations/studio` (needs `users.manage`)
//! - `POST /api/admin/invitations/sales` (needs `users.manage` and every capability of the sales
//!   role, `app.sales_may_grant`): a person who will only use sales gets a sales grant and no
//!   studio membership; `GET /api/admin/invitations/sales-roles` lists the roles the caller may
//!   give. A sales-area role is never put on a studio invitation (`422 role_area_mismatch`).
//!   One role per person (migration 0089): the invite dialog offers one list, the studio roles
//!   (`GET /api/admin/roles`, `area` = `studio`) then these sales roles, and sends a sales role
//!   to the sales route; accepting it writes nothing more (the grant is written with the
//!   invitation, and no studio membership ever is).
//! - `POST /api/projects/{id}/invitations` (needs `client.invite` on that project)
//! - `DELETE /api/admin/invitations/{id}` (revoke) and `POST .../{id}/resend`
//!
//! Rules:
//! - Anything the caller may not do or see is the uniform `404` (checked before the body is
//!   looked at, so validation errors never reveal what exists).
//! - There is no token. A studio invitation links to `{APP_ORIGIN}/sign-in`. A client invitation
//!   names the inviter, the project and what is wanted first by when, and links straight to that
//!   page (owner answer 3, `domain::notify::invite`); a signed-out visitor is sent to sign in
//!   first and comes back (`return_to`, same origin only). The link signs nobody in: the invitee
//!   proves the identifier by a normal sign-in, which accepts the invitation.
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
//! - Every invitation is by email (30 Dec 2026: sign-in codes go by email only). A phone given
//!   beside it is optional: the email always goes, and when WhatsApp is set up a WhatsApp copy
//!   (`WHATSAPP_INVITE_TEMPLATE`, inviter and link) goes to the invitee's phone too. Each send has
//!   its own delivery record; a failed copy never stops the invitation or the email. Invitations
//!   made by phone alone before keep going by WhatsApp when resent.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use db::invitations::{
    self, Actor, Concealed, Delivery, InviterSide, ProjectInvite, ProjectOutcome, SalesInvite,
    SalesOutcome, SignInKind, StudioInvite, StudioOutcome,
};
use db::tx::{with_user, with_user_read_only};
use domain::can::can;
use domain::capability::Cap;
use domain::clock::studio_tz;
use domain::identifier::{Identifier, normalise_identifier};
use domain::ids::{InvitationId, ProjectId, RoleId};
use domain::needs_you::{NeedDetail, needs, powers_of};
use domain::notify::invite::{First, Invite};
use domain::principal::{Principal, ProjectScope, RoleGrant, Side};
use providers::{EmailMessage, TemplateMessage};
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
        .route("/api/admin/invitations/sales", post(invite_sales))
        .route("/api/admin/invitations/sales-roles", get(sales_roles))
        .route("/api/projects/{id}/invitations", post(invite_to_project))
        .route("/api/admin/invitations/{id}", delete(revoke))
        .route("/api/admin/invitations/{id}/resend", post(resend))
}

#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct StudioBody {
    display_name: String,
    /// What they sign in with: staff, a Workspace address; a freelancer, any email.
    email: String,
    /// Optional: the invitation also goes there as a WhatsApp message.
    phone: Option<String>,
    role_id: RoleId,
    is_freelancer: bool,
    access_ends_on: Option<NaiveDate>,
}

/// A person who will only use sales: a Workspace email (they sign in with Google) and a
/// sales-area role.
#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
struct SalesInviteBody {
    display_name: String,
    email: String,
    role_id: RoleId,
}

/// A sales role the caller may give a new sales-only person.
#[derive(Serialize, utoipa::ToSchema)]
struct SalesInviteRole {
    id: Uuid,
    name: String,
    /// `sales_rep` or `sales_lead` for the built-ins.
    builtin_key: Option<String>,
}

#[derive(Serialize, utoipa::ToSchema)]
struct SalesInviteRoles {
    /// Sales rep, Sales lead, then custom sales roles by name; only those the caller holds every
    /// capability of.
    roles: Vec<SalesInviteRole>,
}

/// `POST /api/projects/{id}/invitations` (also the helper's `invite_client` line).
#[derive(Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectBody {
    pub(crate) display_name: String,
    /// What they sign in with.
    pub(crate) email: String,
    /// Optional: the invitation also goes there as a WhatsApp message.
    pub(crate) phone: Option<String>,
    pub(crate) role_id: RoleId,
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
pub(super) fn display_name(raw: &str) -> Result<String, ApiError> {
    domain::text::clean_display_name(raw).ok_or_else(|| unprocessable("invalid_display_name"))
}

/// The email an invitation is for, normalised (`422 invalid_identifier` when it is not one).
pub(crate) fn invite_email(raw: &str) -> Result<Identifier, ApiError> {
    let invalid = || unprocessable("invalid_identifier");
    if raw.contains('\0') {
        return Err(invalid());
    }
    match normalise_identifier(raw, DEFAULT_PHONE_REGION) {
        Ok(email @ Identifier::Email(_)) => Ok(email),
        _ => Err(invalid()),
    }
}

/// The optional phone beside it, in E.164 (`422 invalid_phone`); blank is none.
pub(crate) fn invite_phone(raw: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(raw) = raw.map(str::trim).filter(|p| !p.is_empty()) else {
        return Ok(None);
    };
    let invalid = || unprocessable("invalid_phone");
    if raw.contains('\0') {
        return Err(invalid());
    }
    match normalise_identifier(raw, DEFAULT_PHONE_REGION) {
        Ok(Identifier::Phone(p)) => Ok(Some(p)),
        _ => Err(invalid()),
    }
}

pub(super) fn actor_of(p: &Principal) -> Actor {
    Actor {
        user: p.user_id,
        preview_of: p.preview_of,
    }
}

/// The domain part of a normalised email is one of the studio's Workspace domains
/// (`GOOGLE_WORKSPACE_DOMAIN` may list several, comma-separated; case-insensitive, exact).
pub(super) fn in_workspace_domain(email: &str, workspace_domain: &str) -> bool {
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

/// The invitation email. Contains only a link to the portal: no token, no query string.
fn invitation_email(state: &AppState, d: &Delivery, invite: Option<&Invite>) -> EmailMessage {
    if let Some(invite) = invite {
        let m = invite.email(&state.config.app_origin);
        return EmailMessage {
            to: d.identifier.clone(),
            subject: m.subject,
            text: m.text,
            html: Some(m.html),
            configuration_set: None,
            ..Default::default()
        };
    }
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
        html: Some(domain::notify::wording::email_html(
            &format!("{inviter} invited you to Xperienz"),
            match d.kind {
                SignInKind::Google => "Sign in with your Google Workspace account.",
                SignInKind::Code => {
                    "Open the sign-in page and enter this email address: we email you a one-time code."
                }
            },
            "Sign in",
            &link,
            "This invitation expires in 7 days.",
        )),
        configuration_set: None,
        ..Default::default()
    }
}

/// The invitation as a WhatsApp template. A client invitation uses the template that names the
/// project when one is configured (Meta must approve it first); otherwise the two-parameter
/// template, with the same direct link.
fn invitation_whatsapp(
    state: &AppState,
    d: &Delivery,
    invite: Option<&Invite>,
) -> (String, Vec<String>, Option<String>) {
    let cfg = &state.config;
    match invite {
        Some(i) if !cfg.whatsapp_project_invite_template.is_empty() => (
            cfg.whatsapp_project_invite_template.clone(),
            i.whatsapp_params(),
            Some(i.suffix()),
        ),
        _ => {
            let link = invite.map_or_else(|| sign_in_link(state), |i| i.link(&cfg.app_origin));
            (
                cfg.whatsapp_invite_template.clone(),
                vec![d.inviter_name.clone(), link],
                None,
            )
        }
    }
}

/// Send the invitation off the request path, with a delivery record (shown to staff as
/// "Delivery failed" when the last email failed) and bounded retries (`crate::delivery`).
/// Failures are logged and recorded without the recipient.
///
/// An invitation by email goes by email, and as a WhatsApp copy to the invitee's phone when
/// there is one and WhatsApp is set up: the same WhatsApp message as an invitation by phone
/// (`invitation_whatsapp`), sent and recorded on its own, so a failed copy changes nothing for the
/// email. An older invitation by phone alone goes by WhatsApp only, as before.
pub(super) fn deliver(
    state: &AppState,
    invitation: InvitationId,
    d: Delivery,
    invite: Option<Invite>,
) {
    let purpose = db::deliveries::Purpose::Invitation(invitation);
    if !d.is_email() {
        let to = d.identifier.clone();
        return send_whatsapp(state, purpose, to, &d, invite.as_ref());
    }
    let email = state.email.clone();
    let message = invitation_email(state, &d, invite.as_ref());
    let send = move || {
        let (email, message) = (email.clone(), message.clone());
        async move { email.send(message).await }
    };
    let plan = crate::delivery::Plan::for_channel(&state.config, "email");
    crate::delivery::spawn(state.db.clone(), purpose, plan, send);
    if let Some(to) = d.phone.clone()
        && state.config.whatsapp_invites()
    {
        send_whatsapp(state, purpose, to, &d, invite.as_ref());
    }
}

/// The invitation's WhatsApp message to `to`, with its own delivery record.
fn send_whatsapp(
    state: &AppState,
    purpose: db::deliveries::Purpose,
    to: String,
    d: &Delivery,
    invite: Option<&Invite>,
) {
    let whatsapp = state.whatsapp.clone();
    let (template, params, suffix) = invitation_whatsapp(state, d, invite);
    let language = state.config.whatsapp_invite_template_language.clone();
    let send = move || {
        let whatsapp = whatsapp.clone();
        let (to, template, params) = (to.clone(), template.clone(), params.clone());
        let (suffix, language) = (suffix.clone(), language.clone());
        async move {
            match suffix {
                None => whatsapp.send_template(&to, &template, params).await,
                suffix => {
                    let m = TemplateMessage {
                        to_e164: to,
                        template,
                        language,
                        body: params,
                        url_suffix: suffix,
                    };
                    whatsapp.send_message(&m).await
                }
            }
        }
    };
    let plan = crate::delivery::Plan::for_channel(&state.config, "whatsapp");
    crate::delivery::spawn(state.db.clone(), purpose, plan, send);
}

/// What waits for someone about to join `project` with a role holding `caps`: the Needs-you rule
/// (`domain::needs_you`) asked for that person. Only what a client may see; read under the
/// caller's own row-level view.
pub(super) struct Waiting {
    project: ProjectId,
    project_name: String,
    first: First,
}

impl Waiting {
    /// The invitation of one person.
    pub(super) fn invite(self, d: &Delivery, typed_name: Option<&str>) -> Invite {
        // A client-side inviter cannot read the invitee's row: the name they typed is used.
        let invitee = if d.invitee_name.is_empty() {
            typed_name.unwrap_or_default().to_string()
        } else {
            d.invitee_name.clone()
        };
        Invite {
            project: self.project,
            project_name: self.project_name,
            inviter: d.inviter_name.clone(),
            invitee,
            first: self.first,
        }
    }
}

pub(super) async fn waiting_for(
    conn: &mut sqlx::PgConnection,
    inviter: &Principal,
    project: ProjectId,
    role: RoleId,
    caps: &[String],
) -> Result<Waiting, sqlx::Error> {
    let facts = db::client_progress::needs_facts(conn, project).await?;
    let Some(facts) = facts else {
        return Err(sqlx::Error::RowNotFound);
    };
    // The person as they will be once they accept.
    let grant = RoleGrant {
        role_id: role,
        caps: caps.iter().filter_map(|k| Cap::from_key(k)).collect(),
        scope: ProjectScope::Assigned,
    };
    let person = Principal {
        user_id: domain::ids::UserId(Uuid::nil()),
        studio_id: inviter.studio_id,
        side: Side::Client,
        studio_role: None,
        memberships: [(project, grant)].into_iter().collect(),
        preview_of: None,
        sales_role: None,
    };
    let items = needs(&facts, powers_of(&person, project, facts.send_mode));
    let first = match items.iter().find(|n| n.can_act && n.can_open) {
        Some(n) => match &n.detail {
            NeedDetail::Plan { .. } => First::Plan {
                can_confirm: true,
                due_on: n.due_on.unwrap_or(n.since_on),
                dates: db::plans::client_dates(conn, project).await?,
            },
            NeedDetail::Change {
                milestone_name, to, ..
            } => First::DateChange {
                request: n.subject,
                milestone: milestone_name.clone(),
                to: *to,
                due_on: n.due_on.unwrap_or(n.since_on),
            },
            NeedDetail::Review {
                milestone_name,
                version,
                client_number,
            } => First::Review {
                version: version.as_uuid(),
                milestone: milestone_name.clone(),
                number: *client_number,
                due_on: n.due_on,
            },
        },
        // Nothing they can act on, but there is a plan to see.
        None => match &facts.plan {
            Some(plan) if !facts.archived => First::Plan {
                can_confirm: false,
                due_on: plan.due_on,
                dates: db::plans::client_dates(conn, project).await?,
            },
            _ => First::Nothing,
        },
    };
    Ok(Waiting {
        project,
        project_name: facts.project_name,
        first,
    })
}

/// Someone the studio sent the plan to who has not signed in yet.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct InvitedWithPlan {
    pub name: String,
    /// The invitation went out again, with the plan in it. `false`: this person already got the
    /// most invitation messages a day allows.
    pub sent: bool,
}

/// An invitation to send once the transaction is committed.
pub(super) type ToDeliver = (InvitationId, Delivery, Invite);

/// The plan was sent: the people invited to the project who never signed in are no notification
/// recipients, so their invitation goes again, now with the plan in it (and runs 7 days from
/// now). The same limits as any resend: the caller holds `client.invite`, and at most
/// `MAX_DELIVERIES_PER_DAY` messages go to one address.
pub(super) async fn renew_for_plan(
    conn: &mut sqlx::PgConnection,
    principal: &Principal,
    project: ProjectId,
    now: DateTime<Utc>,
) -> Result<(Vec<InvitedWithPlan>, Vec<ToDeliver>), sqlx::Error> {
    let (mut told, mut out) = (Vec::new(), Vec::new());
    for (inv, name) in invitations::unaccepted(conn, project).await? {
        let role = inv.role_id;
        let issued = invitations::resend(conn, actor_of(principal), inv, now).await?;
        let sent = invitations::reserve_delivery(conn, &issued.delivery.identifier, now).await?;
        if sent {
            let caps = invitations::role_caps(conn, role).await?;
            let invite = waiting_for(conn, principal, project, role, &caps)
                .await?
                .invite(&issued.delivery, Some(&name));
            out.push((issued.id, issued.delivery, invite));
        }
        told.push(InvitedWithPlan { name, sent });
    }
    Ok((told, out))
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
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    crate::scope::check_dates(&[body.access_ends_on])?;
    let name = display_name(&body.display_name)?;
    let identifier = invite_email(&body.email)?;
    let phone = invite_phone(body.phone.as_deref())?;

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
        // A sales role is a sales grant, never a studio membership: the sales route gives it.
        if role.sales {
            return Ok(StudioResult::Rejected(unprocessable("role_area_mismatch")));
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
        // Nor more than the Freelancer role's list: freelancers do not run projects (9 Dec 2026).
        if body.is_freelancer
            && !db::roles::get_role(conn, body.role_id)
                .await?
                .as_ref()
                .is_some_and(crate::scope::role_fits_freelancer)
        {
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
                phone: phone.as_deref(),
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
                deliver(&state, issued.id, issued.delivery, None);
            }
            Ok((StatusCode::CREATED, Json(body)).into_response())
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Sales-only invitations (sales CRM)
// ---------------------------------------------------------------------------------------------

enum SalesResult {
    Rejected(ApiError),
    /// The outcome, and whether the per-target delivery cap allows sending.
    Done(SalesOutcome, bool),
}

#[utoipa::path(
    post, path = "/api/admin/invitations/sales", tag = "invitations",
    security(("session" = [])),
    request_body = SalesInviteBody,
    responses(
        (status = 201, body = InvitationResponse),
        (status = 404),
        (status = 409, description = "already_exists (an account: change their role in Admin > People), already_invited"),
        (status = 422, description = "invalid_display_name, invalid_identifier, workspace_email_required, unknown_role, role_area_mismatch, role_exceeds_actor"),
        (status = 429)
    )
)]
async fn invite_sales(
    State(state): State<AppState>,
    Authed(principal): Authed,
    body: Result<Json<SalesInviteBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    if !can(&principal, Cap::UsersManage, None) {
        return Err(ApiError::NotFound);
    }
    let now = state.clock.now();
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let name = display_name(&body.display_name)?;
    let identifier = invite_email(&body.email)?;
    // Staff sign in only with Google: a Workspace address is required.
    match &identifier {
        Identifier::Email(e) if in_workspace_domain(e, &state.config.google_workspace_domain) => {}
        _ => return Err(unprocessable("workspace_email_required")),
    }

    let result = with_user(&state.db, principal.user_id, async |conn| {
        if !invitations::reserve_request(conn, now).await? {
            return Ok(SalesResult::Rejected(ApiError::RateLimited));
        }
        match invitations::role_info(conn, body.role_id).await? {
            None => return Ok(SalesResult::Rejected(unprocessable("unknown_role"))),
            Some(r) if !r.sales => {
                return Ok(SalesResult::Rejected(unprocessable("role_area_mismatch")));
            }
            Some(_) => {}
        }
        // The rule of giving a sales role: never more than the inviter holds.
        if !invitations::may_give_sales_role(conn, body.role_id).await? {
            return Ok(SalesResult::Rejected(unprocessable("role_exceeds_actor")));
        }
        let outcome = invitations::create_sales(
            conn,
            actor_of(&principal),
            &SalesInvite {
                display_name: &name,
                identifier: &identifier,
                role_id: body.role_id,
            },
            now,
        )
        .await?;
        let send = match &outcome {
            SalesOutcome::Created(issued) => {
                invitations::reserve_delivery(conn, &issued.delivery.identifier, now).await?
            }
            _ => false,
        };
        Ok::<_, ApiError>(SalesResult::Done(outcome, send))
    })
    .await?;

    match result {
        SalesResult::Rejected(e) => Err(e),
        SalesResult::Done(SalesOutcome::AlreadyExists, _) => {
            Err(ApiError::Conflict("already_exists"))
        }
        SalesResult::Done(SalesOutcome::AlreadyInvited, _) => {
            Err(ApiError::Conflict("already_invited"))
        }
        SalesResult::Done(SalesOutcome::RoleExceedsActor, _) => {
            Err(unprocessable("role_exceeds_actor"))
        }
        SalesResult::Done(SalesOutcome::Created(issued), send) => {
            let body = InvitationResponse::new(issued.id.as_uuid(), issued.expires_at);
            if send {
                deliver(&state, issued.id, issued.delivery, None);
            }
            Ok((StatusCode::CREATED, Json(body)).into_response())
        }
    }
}

#[utoipa::path(
    get, path = "/api/admin/invitations/sales-roles", tag = "invitations",
    security(("session" = [])),
    responses((status = 200, body = SalesInviteRoles), (status = 404))
)]
async fn sales_roles(
    State(state): State<AppState>,
    Authed(principal): Authed,
) -> Result<Json<SalesInviteRoles>, ApiError> {
    if !can(&principal, Cap::UsersManage, None) {
        return Err(ApiError::NotFound);
    }
    let roles = with_user_read_only(&state.db, principal.user_id, async |conn| {
        invitations::sales_roles_to_give(conn).await
    })
    .await?;
    Ok(Json(SalesInviteRoles {
        roles: roles
            .into_iter()
            .map(|r| SalesInviteRole {
                id: r.id.as_uuid(),
                name: r.name,
                builtin_key: r.builtin_key,
            })
            .collect(),
    }))
}

// ---------------------------------------------------------------------------------------------
// Client project invitations
// ---------------------------------------------------------------------------------------------

enum ProjectResult {
    Rejected(ApiError),
    /// The outcome, and what to send when the per-target delivery cap allows it.
    Done(Box<(ProjectOutcome, Option<Invite>)>),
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
pub(super) fn studio_conflict(reason: Concealed) -> Option<&'static str> {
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
            let body = match &body {
                Ok(Json(body)) => body,
                // Names the field at fault (an invitation without an email: `email`).
                Err(e) => {
                    let e = ApiError::from_serde_message(&e.body_text());
                    return Ok(Some(ProjectResult::Rejected(e)));
                }
            };
            let name = match display_name(&body.display_name) {
                Ok(n) => n,
                Err(e) => return Ok(Some(ProjectResult::Rejected(e))),
            };
            let identifier = match invite_email(&body.email) {
                Ok(i) => i,
                Err(e) => return Ok(Some(ProjectResult::Rejected(e))),
            };
            let phone = match invite_phone(body.phone.as_deref()) {
                Ok(p) => p,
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
            // Read whatever the outcome, so a concealed one does the same work.
            let waiting = waiting_for(conn, &principal, project, body.role_id, &caps).await?;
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
                    phone: phone.as_deref(),
                    role_id: body.role_id,
                },
                now,
            )
            .await?;
            let send = match &outcome {
                ProjectOutcome::Created(issued) => {
                    invitations::reserve_delivery(conn, &issued.delivery.identifier, now)
                        .await?
                        .then(|| waiting.invite(&issued.delivery, Some(&name)))
                }
                ProjectOutcome::Concealed(_) => None,
            };
            Ok(Some(ProjectResult::Done(Box::new((outcome, send)))))
        },
    )
    .await?;

    let done = match result {
        ProjectResult::Rejected(e) => return Err(e),
        ProjectResult::Done(done) => *done,
    };
    match done {
        // The studio is told plainly what happened (review S-8); a client-side inviter never is.
        (ProjectOutcome::Concealed(reason), _) if principal.side == Side::Studio => {
            if let Some(code) = studio_conflict(reason) {
                return Err(ApiError::Conflict(code));
            }
        }
        (ProjectOutcome::Created(issued), Some(invite)) => {
            deliver(&state, issued.id, issued.delivery, Some(invite));
        }
        // Over the per-target delivery cap, or nothing was created: no message.
        _ => {}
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
/// withdraw (review S3-9), just as they could not have sent it: `422 role_exceeds_actor`. For a
/// sales-only invitation, the rule of giving that sales role (`app.sales_may_grant`).
async fn within_actor(
    conn: &mut sqlx::PgConnection,
    principal: &domain::principal::Principal,
    inv: &invitations::Managed,
) -> Result<(), ApiError> {
    if inv.side != Side::Studio {
        return Ok(());
    }
    let within = match db::roles::get_role(conn, inv.role_id).await? {
        Some(role) if role.area == db::roles::RoleArea::Sales => {
            invitations::may_give_sales_role(conn, inv.role_id).await?
        }
        Some(role) => crate::scope::role_within_actor(principal, &role),
        None => true,
    };
    if !within {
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
        let invite = match inv.project_id {
            Some(project) => {
                let caps = invitations::role_caps(conn, inv.role_id).await?;
                let waiting = waiting_for(conn, &principal, project, inv.role_id, &caps).await?;
                Some(waiting.invite(&issued.delivery, None))
            }
            None => None,
        };
        // Resends count against the per-target delivery cap; over it the answer is the same
        // and only the send is skipped.
        let send = invitations::reserve_delivery(conn, &issued.delivery.identifier, now).await?;
        Ok(Some((issued, send, invite)))
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    let (issued, send, invite) = issued;
    let body = InvitationResponse::new(issued.id.as_uuid(), issued.expires_at);
    if send {
        deliver(&state, issued.id, issued.delivery, invite);
    }
    Ok((StatusCode::OK, Json(body)).into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(
        invite_studio,
        invite_sales,
        sales_roles,
        invite_to_project,
        revoke,
        resend
    ),
    components(schemas(
        StudioBody,
        SalesInviteBody,
        SalesInviteRole,
        SalesInviteRoles,
        ProjectBody,
        InvitationResponse,
        ProjectInvitedResponse,
        InvitedWithPlan
    ))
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
