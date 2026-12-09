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

/// The studio-global gate: the capability must hold with no project, otherwise the uniform
/// `NotFound` (checked before the body or the path are looked at).
pub fn require(principal: &Principal, cap: Cap) -> Result<(), ApiError> {
    if can(principal, cap, None) {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

/// The project-scoped gate, same uniform `NotFound`.
pub fn require_in(principal: &Principal, cap: Cap, project: ProjectId) -> Result<(), ApiError> {
    if can(principal, cap, Some(project)) {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

/// Parse any path id; anything that is not a UUID is `NotFound`, like an unknown id.
pub fn parse_id<T: From<uuid::Uuid>>(raw: &str) -> Result<T, ApiError> {
    raw.parse::<uuid::Uuid>()
        .map(T::from)
        .map_err(|_| ApiError::NotFound)
}

/// Every date the API accepts lies in 2000..=2100: anything else is a typo, and dates far
/// outside it used to reach PostgreSQL ("date out of range", a 500) or overflow date
/// arithmetic. `422 invalid_date` otherwise.
pub fn check_date(date: chrono::NaiveDate) -> Result<chrono::NaiveDate, ApiError> {
    use chrono::Datelike;
    if (2000..=2100).contains(&date.year()) {
        Ok(date)
    } else {
        Err(ApiError::Unprocessable("invalid_date"))
    }
}

/// [`check_date`] for an optional date.
pub fn check_dates<'a>(
    dates: impl IntoIterator<Item = &'a Option<chrono::NaiveDate>>,
) -> Result<(), ApiError> {
    for date in dates.into_iter().flatten() {
        check_date(*date)?;
    }
    Ok(())
}

/// An instant as RFC 3339 UTC, the way the API returns every instant.
pub fn instant(t: chrono::DateTime<chrono::Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Load one project-scoped resource for `principal`.
///
/// 1. `can(principal, cap, Some(project))` must hold, otherwise `NotFound` (no query runs).
/// 2. `load` runs inside `with_user(principal.user_id)`, so forced RLS also filters; `None`
///    (no visible row) is `NotFound`.
///
/// Both failures yield the same error value, hence byte-identical responses.
/// Whether the caller's own row-level view contains the project (it exists and is theirs).
pub async fn project_visible(
    c: &mut PgConnection,
    project: ProjectId,
) -> Result<bool, sqlx::Error> {
    sqlx::query_scalar("select exists (select 1 from app.projects where id = $1)")
        .bind(project.as_uuid())
        .fetch_one(c)
        .await
}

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
    with_user(&state.db, principal.user_id, async |c| {
        // A project that does not exist (or the caller cannot see) is `NotFound` even for a
        // role that holds the capability everywhere: a list used to answer `200 []` (PERM-2).
        if !project_visible(c, project).await? {
            return Ok(None);
        }
        load(c).await
    })
    .await?
    .ok_or(ApiError::NotFound)
}

/// Whether user text contains control characters (newlines, tabs, NUL...), line or paragraph
/// separators, or invisible and bidirectional controls (review S3-7). Names, codes and one-line
/// notes never need them, and PostgreSQL refuses NUL outright (which used to surface as a 500).
pub fn has_control(text: &str) -> bool {
    domain::text::has_hidden_or_control(text)
}

/// Whether multi-line text (a note, a reason) holds something it may not: any control character
/// except newline and tab, or a bidirectional override. The same rule as a comment's
/// (`domain::text::multiline_char_ok`; FUZZ-4), so a pasted paragraph is as good in a note.
pub fn bad_multiline(text: &str) -> bool {
    !domain::text::normalise_newlines(text)
        .chars()
        .all(domain::text::multiline_char_ok)
}

/// Whether someone marked as a freelancer may hold `role`: nothing beyond the built-in Freelancer
/// role's list (owner decision, 9 Dec 2026: freelancers do not run projects).
pub fn role_fits_freelancer(role: &db::roles::RoleRecord) -> bool {
    use domain::capability::Cap;
    let caps: Option<Vec<Cap>> = role.caps.iter().map(|k| Cap::from_key(k)).collect();
    caps.is_some_and(|caps| db::roles::within_freelancer_limit(&caps))
}

/// Whether `actor` may hand out this role (assign it, invite into it, or preview someone holding
/// it): a studio role must not hold any capability, or reach, beyond the actor's own. Client roles
/// carry only client capabilities and are governed by the project-invitation rules instead.
pub fn role_within_actor(
    actor: &domain::principal::Principal,
    role: &db::roles::RoleRecord,
) -> bool {
    use domain::capability::Cap;
    if role.side != domain::principal::Side::Studio {
        return true;
    }
    let caps: Option<Vec<Cap>> = role.caps.iter().map(|k| Cap::from_key(k)).collect();
    caps.is_some_and(|caps| domain::can::grant_within(actor, caps, role.scope))
}
