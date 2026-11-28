//! The pattern for every project-scoped read: one helper that checks the capability in code,
//! loads through `with_user` (so forced RLS also filters), and turns "missing" and
//! "forbidden" into the same `ApiError::NotFound`.

use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::ProjectId;
use domain::principal::Principal;
use sqlx::PgConnection;

use crate::{AppState, error::ApiError};

/// Parse a path id. Anything that is not a UUID is `NotFound`, identical to an unknown id.
pub fn parse_project_id(raw: &str) -> Result<ProjectId, ApiError> {
    raw.parse::<uuid::Uuid>()
        .map(ProjectId)
        .map_err(|_| ApiError::NotFound)
}

/// Load one project-scoped resource for `principal`.
///
/// 1. `can(principal, cap, Some(project))` must hold, otherwise `NotFound` (no query runs).
/// 2. `load` runs inside `with_user(principal.user_id)`, so forced RLS also filters; `None`
///    (no visible row) is `NotFound`.
///
/// Both failures yield the same error value, hence byte-identical responses.
pub async fn load_in_project<T>(
    state: &AppState,
    principal: &Principal,
    project: ProjectId,
    cap: Cap,
    load: impl AsyncFnOnce(&mut PgConnection) -> Result<Option<T>, sqlx::Error>,
) -> Result<T, ApiError> {
    if !can(principal, cap, Some(project)) {
        return Err(ApiError::NotFound);
    }
    with_user(&state.db, principal.user_id, load)
        .await?
        .ok_or(ApiError::NotFound)
}
