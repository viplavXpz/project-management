//! The people of a project.
//!
//! Client side (studio users and client leads with `client.invite`; other client people read the
//! list, UX review 11.8):
//! - `GET /api/projects/{id}/people`: who is on the project, the client roles the caller may
//!   hand out, and whether anyone can confirm (`has_confirmer`, and `can_confirm` per person
//!   and per role: the role holds `plan.confirm`). Studio callers see the live invitation (to
//!   resend or withdraw it with the existing invitation routes) and, with
//!   `people.view_client_contacts`, contact details (review S-6); client callers see names,
//!   roles and status only, never ids (ruling R21), and not the people whose pending invitation
//!   they sent themselves (review S-2: a concealed invitation must look like a real one).
//! - `PATCH /api/projects/{id}/people/{user_id} {role_id}` (studio, `client.invite`): change a
//!   client person's project role (review P-7), audited `project_member.role_changed`.
//! - `DELETE /api/projects/{id}/people/{user_id}` (studio, `client.invite`): take a client person
//!   off the project; their access ends at once.
//! - Removing, or changing the role of, the last person who can act on a sent plan
//!   (`plan.confirm`) or a pending date change (`date_change.decide`) is allowed (Plan 3B D8):
//!   `has_confirmer` turns false, the People screen warns before it happens, and the studio
//!   records the client's decision instead.
//!
//! Studio side (review P-4):
//! - `GET /api/projects/{id}/studio-people` (`task.assign` and `people.view_artist_names`):
//!   studio people whose access to the project comes from being assigned work.
//! - `DELETE /api/projects/{id}/studio-people/{user_id}` (`task.assign`): take them off the
//!   project; their milestone and task assignments on it go too. The project's creator or its
//!   contact (its Lead, D1) is taken off only by someone who holds `version.share` there or whose
//!   role reaches every project (audit 23 Dec, round 2, 3.2): else `404`, as for any right.
//!
//! Inviting someone is `POST /api/projects/{id}/invitations` (routes/invitations.rs).

use std::collections::HashMap;

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get},
};
use db::project_people::PersonChange;
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::{RoleId, UserId};
use domain::notify::quiet;
use domain::principal::{ProjectScope, Side};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, load_in_project, parse_id, parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/projects/{id}/people", get(list))
        .route(
            "/api/projects/{id}/people/{user_id}",
            delete(remove).patch(change_role),
        )
        .route("/api/projects/{id}/studio-people", get(list_studio_people))
        .route(
            "/api/projects/{id}/studio-people/{user_id}",
            delete(remove_studio_person),
        )
}

const CONFIRM_CAP: &str = "plan.confirm";

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RoleChoice {
    pub id: Uuid,
    pub name: String,
    /// The role holds `plan.confirm`.
    pub can_confirm: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectPersonStudio {
    pub user_id: Uuid,
    pub name: String,
    /// Only for callers with `people.view_client_contacts`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// Only for callers with `people.view_client_contacts`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    pub role_id: Uuid,
    pub role_name: String,
    /// `active`, `invited`, `expired` or `withdrawn`.
    pub status: String,
    /// Their role holds `plan.confirm`.
    pub can_confirm: bool,
    /// They are the last one at the client who can act on what waits here: the sent plan
    /// (`plan.confirm`) or a pending date change (`date_change.decide`). Removing them, or
    /// changing their role, is allowed (Plan 3B D8); the screen warns first (gate C-11).
    pub last_decider: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitation_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitation_expires_at: Option<String>,
    /// The last delivery of the live invitation failed (offer "Resend").
    pub invitation_delivery_failed: bool,
    /// Active people only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub told: Option<PersonTold>,
}

/// How an active person is told about things on the project now.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PersonTold {
    /// They can get email (the studio's own sending switches aside).
    pub email: bool,
    /// They can get WhatsApp messages.
    pub whatsapp: bool,
    /// It is between 21:00 and 09:00 where they are: messages wait until 9:00 their time.
    pub quiet: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectPeopleStudio {
    pub people: Vec<ProjectPersonStudio>,
    pub roles: Vec<RoleChoice>,
    /// Someone at the client can confirm the plan: an active member, or an invited one with an
    /// unexpired invitation, whose role holds `plan.confirm`. Information only (Plan 3B D8):
    /// when false, the studio records the client's confirmation; nothing is refused.
    pub has_confirmer: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectPersonClient {
    pub name: String,
    pub role_name: String,
    /// `active`, `invited` or `expired`.
    pub status: String,
    pub can_confirm: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectPeopleClient {
    pub people: Vec<ProjectPersonClient>,
    /// Empty unless the caller may invite (`client.invite`): the page is read-only then.
    pub roles: Vec<RoleChoice>,
    /// The project lets every member send their own comments ("Anyone at the client"), so the
    /// page can say what a colleague who only comments may do (UX review 12.2).
    pub members_send: bool,
}

/// Documentation-only: the studio or the client shape, by audience.
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum ProjectPeopleDoc {
    Studio(ProjectPeopleStudio),
    Client(ProjectPeopleClient),
}

fn role_choices(
    roles: Vec<(RoleId, String, Vec<String>)>,
    offerable: impl Fn(&[String]) -> bool,
) -> Vec<RoleChoice> {
    roles
        .into_iter()
        .filter(|(_, _, caps)| offerable(caps))
        .map(|(id, name, caps)| RoleChoice {
            id: id.as_uuid(),
            name,
            can_confirm: caps.iter().any(|c| c == CONFIRM_CAP),
        })
        .collect()
}

#[utoipa::path(
    get, path = "/api/projects/{id}/people", tag = "invitations",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = ProjectPeopleDoc), (status = 404))
)]
pub(crate) async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    let now = state.clock.now();
    // A client inviter may hand out only roles whose permissions they hold on this project.
    let own_caps = p.memberships.get(&project).map(|g| g.caps.clone());
    let offerable = |caps: &[String]| match (p.side, &own_caps) {
        (Side::Studio, _) => true,
        (Side::Client, Some(own)) => caps
            .iter()
            .all(|k| Cap::from_key(k).is_some_and(|c| own.contains(c))),
        (Side::Client, None) => false,
    };
    match p.side {
        Side::Studio => {
            let contacts = can(&p, Cap::PeopleViewClientContacts, Some(project));
            let (rows, roles, failed, has_confirmer, last, told) =
                load_in_project(&state, &p, project, Cap::ClientInvite, async |c| {
                    if db::projects::get_studio(&mut *c, project).await?.is_none() {
                        return Ok(None);
                    }
                    let rows = db::project_people::list_studio(&mut *c, project, now).await?;
                    let roles = db::project_people::client_roles(&mut *c).await?;
                    let live: Vec<_> = rows
                        .iter()
                        .filter_map(|r| r.invitation.map(|i| i.0))
                        .collect();
                    let failed = db::deliveries::failed_invitations(&mut *c, &live).await?;
                    let has = db::project_people::has_confirmer(&mut *c, project, now).await?;
                    let last: Vec<UserId> =
                        db::project_people::last_deciders(&mut *c, Some(project), now)
                            .await?
                            .into_iter()
                            .map(|l| l.user)
                            .collect();
                    let told: HashMap<Uuid, PersonTold> =
                        db::project_people::client_channels(&mut *c, project, now)
                            .await?
                            .into_iter()
                            .map(|t| {
                                let tz = quiet::time_zone(t.time_zone.as_deref());
                                let told = PersonTold {
                                    email: t.email,
                                    whatsapp: t.whatsapp,
                                    quiet: quiet::release_at(now, tz) > now,
                                };
                                (t.user_id, told)
                            })
                            .collect();
                    Ok(Some((rows, roles, failed, has, last, told)))
                })
                .await?;
            let mut told = told;
            let body = ProjectPeopleStudio {
                people: rows
                    .into_iter()
                    .map(|r| ProjectPersonStudio {
                        told: told.remove(&r.user_id.as_uuid()),
                        user_id: r.user_id.as_uuid(),
                        name: r.name,
                        email: r.email.filter(|_| contacts),
                        phone: r.phone.filter(|_| contacts),
                        role_id: r.role_id.as_uuid(),
                        role_name: r.role_name,
                        status: r.status.as_str().to_string(),
                        can_confirm: r.can_confirm,
                        last_decider: last.contains(&r.user_id),
                        invitation_id: r.invitation.map(|(id, _)| id.as_uuid()),
                        invitation_expires_at: r.invitation.map(|(_, at)| instant(at)),
                        invitation_delivery_failed: r
                            .invitation
                            .is_some_and(|(id, _)| failed.contains(&id)),
                    })
                    .collect(),
                roles: role_choices(roles, offerable),
                has_confirmer,
            };
            Ok(Json(body).into_response())
        }
        Side::Client => {
            // UX review 11.8: every client person sees who is on the project (read-only); only
            // those who may invite get the roles to hand out.
            let invites = can(&p, Cap::ClientInvite, Some(project));
            let (rows, roles, mode) =
                load_in_project(&state, &p, project, Cap::ProjectView, async |c| {
                    if db::projects::get_client(c, project).await?.is_none() {
                        return Ok(None);
                    }
                    let rows = db::project_people::list_client(c, project, p.user_id, now).await?;
                    let roles = if invites {
                        db::project_people::client_roles(c).await?
                    } else {
                        Vec::new()
                    };
                    let mode = db::rounds::send_mode(c, project).await?;
                    Ok(Some((rows, roles, mode)))
                })
                .await?;
            let body = ProjectPeopleClient {
                people: rows
                    .into_iter()
                    .map(|r| ProjectPersonClient {
                        name: r.name,
                        role_name: r.role_name,
                        status: r.status.as_str().to_string(),
                        can_confirm: r.can_confirm,
                    })
                    .collect(),
                roles: role_choices(roles, offerable),
                members_send: mode == Some(domain::review::SendMode::AnyMember),
            };
            Ok(Json(body).into_response())
        }
    }
}

fn person_change(out: PersonChange) -> Result<(), ApiError> {
    match out {
        PersonChange::Applied => Ok(()),
        PersonChange::NotFound => Err(ApiError::NotFound),
    }
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/people/{user_id}", tag = "invitations",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("user_id" = uuid::Uuid, Path, description = "Client person")),
    responses((status = 204), (status = 404))
)]
async fn remove(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_user)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    // Staff operation: a client can never take someone off a project.
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::ClientInvite, project)?;
    let user: UserId = parse_id(&raw_user)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        if db::projects::get_studio(c, project).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        person_change(db::project_people::remove(c, project, user, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChangeRoleBody {
    pub role_id: Uuid,
}

#[utoipa::path(
    patch, path = "/api/projects/{id}/people/{user_id}", tag = "invitations",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("user_id" = uuid::Uuid, Path, description = "Client person")),
    request_body = ChangeRoleBody,
    responses((status = 204), (status = 404), (status = 422, description = "unknown_role, role_side_mismatch"))
)]
async fn change_role(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_user)): Path<(String, String)>,
    body: Result<Json<ChangeRoleBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    // Staff operation (P-7): a client lead invites, the studio changes roles.
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    require_in(&p, Cap::ClientInvite, project)?;
    let user: UserId = parse_id(&raw_user)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let role = RoleId(body.role_id);
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        if db::projects::get_studio(c, project).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        match db::invitations::role_info(c, role).await? {
            None => return Err(ApiError::Unprocessable("unknown_role")),
            Some(r) if r.side != Side::Client => {
                return Err(ApiError::Unprocessable("role_side_mismatch"));
            }
            Some(_) => {}
        }
        person_change(db::project_people::set_role(c, project, user, role, p.user_id, now).await?)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct StudioProjectPerson {
    pub user_id: Uuid,
    pub name: String,
    pub is_freelancer: bool,
    /// UX 10.7: their role's name ("Lead Artist").
    pub role_name: String,
    /// They made the project.
    pub creator: bool,
    /// The client's contact at the studio.
    pub contact: bool,
    /// Their role reaches every project (a Lead): nothing to take them off; they stay on it.
    pub reaches_all: bool,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/studio-people", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = Vec<StudioProjectPerson>), (status = 404))
)]
pub(crate) async fn list_studio_people(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<Vec<StudioProjectPerson>>, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::PeopleViewArtistNames, project)?;
    let rows = load_in_project(&state, &p, project, Cap::TaskAssign, async |c| {
        if db::projects::get_studio(c, project).await?.is_none() {
            return Ok(None);
        }
        db::project_people::list_studio_members(c, project)
            .await
            .map(Some)
    })
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| StudioProjectPerson {
                user_id: r.user_id.as_uuid(),
                name: r.name,
                is_freelancer: r.is_freelancer,
                role_name: r.role_name,
                creator: r.creator,
                contact: r.contact,
                reaches_all: r.reaches_all,
            })
            .collect(),
    ))
}

#[utoipa::path(
    delete, path = "/api/projects/{id}/studio-people/{user_id}", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id"), ("user_id" = uuid::Uuid, Path, description = "Studio person")),
    responses((status = 204), (status = 404))
)]
async fn remove_studio_person(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path((raw_project, raw_user)): Path<(String, String)>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw_project)?;
    require_in(&p, Cap::TaskAssign, project)?;
    let user: UserId = parse_id(&raw_user)?;
    let now = state.clock.now();
    // Under D1 the creator and the contact are the project's Lead: taking them off takes it over.
    let lead_ok = can(&p, Cap::VersionShare, Some(project))
        || p.studio_role
            .as_ref()
            .is_some_and(|r| r.scope == ProjectScope::All);
    with_user(&state.db, p.user_id, async |c| {
        if db::projects::get_studio(c, project).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        if !lead_ok && db::project_people::leads_project(c, project, user).await? {
            return Err(ApiError::NotFound);
        }
        if !db::project_people::remove_studio_member(c, project, user, p.user_id, now).await? {
            return Err(ApiError::NotFound);
        }
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, remove, change_role, list_studio_people, remove_studio_person),
    components(schemas(
        RoleChoice,
        ProjectPersonStudio,
        PersonTold,
        ProjectPeopleStudio,
        ProjectPersonClient,
        ProjectPeopleClient,
        ProjectPeopleDoc,
        ChangeRoleBody,
        StudioProjectPerson
    ))
)]
pub struct Doc;
