//! The client-side people of a project (studio users and client leads with `client.invite`).
//!
//! - `GET /api/projects/{id}/people`: who is on the project and the client roles the caller may
//!   hand out. Studio callers see contact details and the live invitation (to resend or
//!   withdraw it with the existing invitation routes); client callers see names, roles and
//!   status only, never ids (ruling R21).
//! - `DELETE /api/projects/{id}/people/{user_id}` (studio, `client.invite`): take a client person
//!   off the project; their access ends at once.
//!
//! Inviting someone is `POST /api/projects/{id}/invitations` (routes/invitations.rs).

use axum::{
    Json, Router,
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get},
};
use db::tx::with_user;
use domain::capability::Cap;
use domain::ids::UserId;
use domain::principal::Side;
use serde::Serialize;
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
        .route("/api/projects/{id}/people/{user_id}", delete(remove))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct RoleChoice {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectPersonStudio {
    pub user_id: Uuid,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
    pub role_id: Uuid,
    pub role_name: String,
    /// `active`, `invited`, `expired` or `withdrawn`.
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitation_id: Option<Uuid>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invitation_expires_at: Option<String>,
    /// The last delivery of the live invitation failed (offer "Resend").
    pub invitation_delivery_failed: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectPeopleStudio {
    pub people: Vec<ProjectPersonStudio>,
    pub roles: Vec<RoleChoice>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectPersonClient {
    pub name: String,
    pub role_name: String,
    /// `active`, `invited` or `expired`.
    pub status: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ProjectPeopleClient {
    pub people: Vec<ProjectPersonClient>,
    pub roles: Vec<RoleChoice>,
}

/// Documentation-only: the studio or the client shape, by audience.
#[derive(serde::Serialize, utoipa::ToSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum ProjectPeopleDoc {
    Studio(ProjectPeopleStudio),
    Client(ProjectPeopleClient),
}

#[utoipa::path(
    get, path = "/api/projects/{id}/people", tag = "invitations",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = ProjectPeopleDoc), (status = 404))
)]
async fn list(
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
            let (rows, roles, failed) =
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
                    Ok(Some((rows, roles, failed)))
                })
                .await?;
            let body = ProjectPeopleStudio {
                people: rows
                    .into_iter()
                    .map(|r| ProjectPersonStudio {
                        user_id: r.user_id.as_uuid(),
                        name: r.name,
                        email: r.email,
                        phone: r.phone,
                        role_id: r.role_id.as_uuid(),
                        role_name: r.role_name,
                        status: r.status.as_str().to_string(),
                        invitation_id: r.invitation.map(|(id, _)| id.as_uuid()),
                        invitation_expires_at: r.invitation.map(|(_, at)| instant(at)),
                        invitation_delivery_failed: r
                            .invitation
                            .is_some_and(|(id, _)| failed.contains(&id)),
                    })
                    .collect(),
                roles: roles
                    .into_iter()
                    .filter(|(_, _, caps)| offerable(caps))
                    .map(|(id, name, _)| RoleChoice { id: id.as_uuid(), name })
                    .collect(),
            };
            Ok(Json(body).into_response())
        }
        Side::Client => {
            let (rows, roles) = load_in_project(&state, &p, project, Cap::ClientInvite, async |c| {
                if db::projects::get_client(c, project).await?.is_none() {
                    return Ok(None);
                }
                let rows = db::project_people::list_client(c, project, now).await?;
                let roles = db::project_people::client_roles(c).await?;
                Ok(Some((rows, roles)))
            })
            .await?;
            let body = ProjectPeopleClient {
                people: rows
                    .into_iter()
                    .map(|r| ProjectPersonClient {
                        name: r.name,
                        role_name: r.role_name,
                        status: r.status.as_str().to_string(),
                    })
                    .collect(),
                roles: roles
                    .into_iter()
                    .filter(|(_, _, caps)| offerable(caps))
                    .map(|(id, name, _)| RoleChoice { id: id.as_uuid(), name })
                    .collect(),
            };
            Ok(Json(body).into_response())
        }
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
        if !db::project_people::remove(c, project, user, p.user_id, now).await? {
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
    paths(list, remove),
    components(schemas(
        RoleChoice,
        ProjectPersonStudio,
        ProjectPeopleStudio,
        ProjectPersonClient,
        ProjectPeopleClient,
        ProjectPeopleDoc
    ))
)]
pub struct Doc;
