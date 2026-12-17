//! One gate in front of every write on a project (PERM-3, FUZZ-1).
//!
//! - **A project the caller cannot see is `404` before anything else.** Handlers read the body
//!   and check what the caller may do, and only then find out the project is not there, so a
//!   malformed body answered `400` (or a missing field `422`) for a project that does not exist
//!   or is not the caller's. The gate looks the project up under the caller's own row-level
//!   view first: not visible means the uniform `404`, whatever was sent.
//! - **An archived project is read-only for planning writes**: `422 project_archived`, before
//!   any other rule can answer something else (a plan with no delivery milestone said
//!   `delivery_required` on an archived project). The database refuses the same writes with
//!   a trigger (migration 0037), which also catches any path this list does not name.
//!
//! - **Access can always be taken away**, archived or not: removing a person passes the gate.
//!
//! Reads are not gated (their handlers answer `404` through `load_in_project`). Un-archiving,
//! the history export and downloads are not planning writes and pass.

use axum::{
    extract::{Request, State},
    http::Method,
    middleware::Next,
    response::{IntoResponse, Response},
};
use db::tx::with_user_read_only;
use uuid::Uuid;

use crate::{AppState, error::ApiError, preview_guard::SessionCtx};

/// The parts of a project's path that are planning writes (everything the database trigger of
/// migration 0037 guards): the project edit itself and these sub-paths.
const PLANNING: &[&str] = &[
    "/milestones",
    "/plan",
    "/invitations",
    "/contact",
    "/note",
    "/delay-flags",
    "/people",
    "/media-settings",
    "/date-changes",
    "/schedule",
    "/templates",
    "/requests",
    "/record",
    // 0126-0128: moving dates for a delay, pausing and resuming.
    "/delays",
    "/pause",
    "/resume",
];

/// `/api/projects/{uuid}` and what follows it.
fn split(path: &str) -> Option<(Uuid, &str)> {
    let rest = path.strip_prefix("/api/projects/")?;
    let (id, tail) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let id: Uuid = id.parse().ok()?;
    Some((id, tail.trim_end_matches('/')))
}

fn is_planning_write(tail: &str, method: &Method) -> bool {
    if tail.is_empty() {
        return method == Method::PATCH;
    }
    // Taking a person off the project is always allowed (XSEC-2); the trigger lets exactly that
    // through too.
    if method == Method::DELETE && tail.starts_with("/people/") {
        return false;
    }
    PLANNING
        .iter()
        .any(|p| tail == *p || tail.starts_with(&format!("{p}/")))
}

pub async fn layer(State(state): State<AppState>, req: Request, next: Next) -> Response {
    if matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        return next.run(req).await;
    }
    let Some((project, tail)) = split(req.uri().path()) else {
        return next.run(req).await;
    };
    let Some(SessionCtx(session)) = req.extensions().get::<SessionCtx>() else {
        return next.run(req).await;
    };
    let session = session.clone();
    let user = session.user_id;
    let planning = is_planning_write(tail, req.method());
    let archived = with_user_read_only(&state.db, user, async |c| {
        sqlx::query_scalar::<_, bool>(
            "select archived_at is not null from app.projects where id = $1",
        )
        .bind(project)
        .fetch_optional(c)
        .await
    })
    .await;
    match archived {
        // The database failed: let the handler meet (and report) it.
        Err(_) => next.run(req).await,
        Ok(None) => {
            // Only a person who can still get in is told "not found"; a session that no
            // longer works gets the handler's `signed_out`.
            match crate::extract::principal_for_session(&state, &session).await {
                Ok(crate::extract::SessionPrincipal::Ok(_)) => ApiError::NotFound.into_response(),
                _ => next.run(req).await,
            }
        }
        Ok(Some(true)) if planning => ApiError::Unprocessable("project_archived").into_response(),
        Ok(Some(_)) => next.run(req).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_split_into_project_and_tail() {
        let id = "01a234f0-8427-735d-be99-7582a7edab40";
        assert_eq!(split(&format!("/api/projects/{id}")).map(|x| x.1), Some(""));
        assert_eq!(
            split(&format!("/api/projects/{id}/milestones/x/tasks")).map(|x| x.1),
            Some("/milestones/x/tasks")
        );
        assert_eq!(split("/api/projects/counters"), None);
        assert_eq!(split("/api/projects"), None);
        assert_eq!(split("/api/other"), None);
    }

    #[test]
    fn planning_writes_are_named() {
        assert!(is_planning_write("", &Method::PATCH));
        assert!(!is_planning_write("", &Method::DELETE));
        assert!(is_planning_write("/milestones", &Method::POST));
        assert!(is_planning_write(
            "/milestones/abc/tasks/x/status",
            &Method::PUT
        ));
        assert!(is_planning_write("/plan/send", &Method::POST));
        assert!(!is_planning_write("/versions/x/comments", &Method::POST));
        assert!(!is_planning_write("/history/export", &Method::POST));
        assert!(!is_planning_write("/unarchive", &Method::POST));
        assert!(!is_planning_write("/notes", &Method::POST));
        // Access can always be taken away, and never given or changed.
        assert!(!is_planning_write("/people/x", &Method::DELETE));
        assert!(is_planning_write("/people/x", &Method::PATCH));
        assert!(is_planning_write("/invitations", &Method::POST));
    }
}
