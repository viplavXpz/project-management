//! The project's client contact, studio side (Plan 6 S2). Clients read it inside the project
//! progress (name and email only); this is where the studio sees and sets it.
//!
//! - `GET /api/projects/{id}/contact` (`project.view`): the current contact, whether the caller may
//!   set it, who can be chosen, how many client logins the project has and whether the note's
//!   "Also send to the client" is on.
//! - `PUT /api/projects/{id}/contact {user_id: uuid | null}` (`project.edit`, and [`lead_ok`];
//!   choosing a person also needs `people.view_artist_names`, since the picker lists names):
//!   `204`, `404`, `403 preview_read_only` (the preview guard), `422 contact_not_eligible`.
//!
//! Only a Lead sets it (audit 23 Dec, round 2, 3.1): the contact leads the project (D1), so whoever
//! could set it could make themselves the Lead. `version.share` on the project is the Lead's: its
//! creator, its contact, an Admin or a Lead Artist (`db::principal_loader::project_grant`).
//! Whoever manages people (`users.manage`) may too. Migration 0145 refuses the same in the
//! database; taking the creator or contact off the project uses the same rule (round 3, 3.4).
//!
//! Eligible: an active studio user, not a freelancer, whose role holds `studio_note.post` and who
//! reaches the project ([`may_be_contact`]). The role is asked, not the project grant: since B19
//! (owner, 27 Dec 2026) `studio_note.post` on a project is the Lead's, which a person becomes by
//! being made the contact.
//! An unknown id gives the same `422` as an ineligible one, so nothing is learned from it.
//! Owner override (1 Dec 2026): no WhatsApp number; the client sees a name and an email.

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use db::audit::{AuditEntry, record};
use db::contact::SetOutcome;
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::UserId;
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    routes::history::StudioNames,
    scope::{parse_project_id, require_in},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/projects/{id}/contact", get(read).put(replace))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ContactPerson {
    /// Absent when the caller may not see studio names (then `name` is "Studio").
    pub user_id: Option<Uuid>,
    pub name: String,
    /// The account is active.
    pub active: bool,
    /// Still allowed to be the contact (active, not a freelancer, can post notes).
    pub eligible: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct Candidate {
    pub user_id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ContactView {
    pub contact: Option<ContactPerson>,
    pub can_set: bool,
    /// Only with `can_set` and `people.view_artist_names`.
    pub candidates: Option<Vec<Candidate>>,
    /// Active client members with an active account; "Also send to the client" needs one.
    pub client_logins: i64,
    /// `CLIENT_NOTIFICATIONS`: whether "Also send to the client" is offered.
    pub note_sending: bool,
    /// The studio person the client sees: the contact, else whoever started the project, else
    /// an Admin (UX review 11.1). None when nobody could be it, or when the caller may not see
    /// studio names (`people.view_artist_names`).
    pub client_sees: Option<String>,
}

#[utoipa::path(
    get, path = "/api/projects/{id}/contact", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    responses((status = 200, body = ContactView), (status = 404))
)]
async fn read(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<ContactView>, ApiError> {
    let project = parse_project_id(&raw)?;
    require_in(&p, Cap::ProjectView, project)?;
    // Clients hold project.view too, but this is the studio's view: they read the contact in
    // their project progress (name and email only).
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    let can_set = may_set(&p, project);
    let names_ok = can(&p, Cap::PeopleViewArtistNames, Some(project));
    let view = with_user(&state.db, p.user_id, async |c| {
        if db::projects::get_studio(c, project).await?.is_none() {
            return Err(ApiError::NotFound);
        }
        let current = db::contact::current(c, project).await?;
        let names = StudioNames::load(c, &p, project, current.iter().map(|x| x.user_id)).await?;
        let contact = current.map(|x| {
            let who = names.person(x.user_id);
            ContactPerson {
                user_id: who.user_id,
                name: who.name,
                active: x.active,
                eligible: x.eligible,
            }
        });
        let candidates = if can_set && names_ok {
            Some(
                db::contact::candidates(c)
                    .await?
                    .into_iter()
                    .map(|(id, name)| Candidate {
                        user_id: id.as_uuid(),
                        name,
                    })
                    .collect(),
            )
        } else {
            None
        };
        Ok::<_, ApiError>(ContactView {
            contact,
            can_set,
            candidates,
            client_logins: db::contact::client_logins(c, project).await?,
            note_sending: state.config.client_notifications,
            client_sees: if names_ok {
                db::contact::for_client(c, project).await?.map(|k| k.name)
            } else {
                None
            },
        })
    })
    .await?;
    Ok(Json(view))
}

/// Whether `p` may change who leads the project: set its contact, or take its creator or contact
/// off it. The project's `version.share` (its Lead: creator, contact, an Admin or a Lead Artist)
/// or `users.manage`, as migration 0145's trigger decides (audit 23 Dec, round 3, 3.4).
pub(crate) fn lead_ok(p: &domain::principal::Principal, project: domain::ids::ProjectId) -> bool {
    can(p, Cap::VersionShare, Some(project)) || can(p, Cap::UsersManage, None)
}

/// Whether `who` may be made the contact of `project`: their role holds `studio_note.post` and
/// reaches the project (it reaches every project, or they are on it). Asked of the role, not of
/// the project grant (round 6, 6.2): since B19 the note is one of the Lead's powers
/// (`db::roles::LEAD_CAPS`), which someone who is not yet the creator or the contact lacks there,
/// so asking the grant would make nobody new eligible. `app.contact_eligible` decides the rest.
pub(crate) fn may_be_contact(
    who: &domain::principal::Principal,
    project: domain::ids::ProjectId,
) -> bool {
    who.side == domain::principal::Side::Studio
        && who.studio_role.as_ref().is_some_and(|role| {
            role.caps.contains(Cap::StudioNotePost)
                && (role.scope == domain::principal::ProjectScope::All
                    || who.memberships.contains_key(&project))
        })
}

/// Whether `p` may change the project's contact: its Lead only (`replace` checks the same).
fn may_set(p: &domain::principal::Principal, project: domain::ids::ProjectId) -> bool {
    can(p, Cap::ProjectEdit, Some(project)) && lead_ok(p, project)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetContact {
    /// The new contact, or null to clear it. The key is required: `{}` no longer clears.
    #[serde(deserialize_with = "crate::routes::milestones::nullable")]
    #[schema(required = true)]
    pub user_id: Option<Uuid>,
}

#[utoipa::path(
    put, path = "/api/projects/{id}/contact", tag = "planning",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Project id")),
    request_body = SetContact,
    responses((status = 204), (status = 403), (status = 404), (status = 422))
)]
async fn replace(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<SetContact>, JsonRejection>,
) -> Result<Response, ApiError> {
    let project = parse_project_id(&raw)?;
    if !may_set(&p, project) {
        return Err(ApiError::NotFound);
    }
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.user_id.is_some() {
        require_in(&p, Cap::PeopleViewArtistNames, project)?;
    }
    let to = body.user_id.map(UserId);
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        let outcome = db::contact::set(c, project, to, state.clock.as_ref(), |who| {
            may_be_contact(who, project)
        })
        .await?;
        let before = match outcome {
            SetOutcome::NotFound => return Err(ApiError::NotFound),
            SetOutcome::NotEligible => return Err(ApiError::Unprocessable("contact_not_eligible")),
            SetOutcome::Set { before } => before,
        };
        record(
            c,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "project.contact_set",
                target_type: "project",
                target_id: Some(project.as_uuid()),
                data: json!({
                    "from": before.map(|u| u.as_uuid()),
                    "to": to.map(|u| u.as_uuid()),
                }),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(read, replace),
    components(schemas(ContactPerson, Candidate, ContactView, SetContact))
)]
pub struct Doc;
