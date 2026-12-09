//! The helper's read tools (design 5.2). Each runs at once, as the signed-in person, through the
//! very handler behind the page that shows the same thing, so the same `db::` reads, row-level
//! security and `can()` checks apply. Every call runs inside [`db::tx::run_read_only`]: each
//! transaction it opens is `READ ONLY`, so Postgres itself refuses any write.
//!
//! A tool answers JSON. A project the person cannot see is `{"error":"not_found"}`, the same as
//! one that does not exist. A tool the person is not offered is `{"error":"unknown_tool"}`.

use axum::{
    extract::{Path, Query, State},
    response::IntoResponse,
};
use domain::assistant::tools::{
    LIST_PROJECTS, MY_WORK, PICK_GUIDE, PROJECT_COMMENTS, PROJECT_OVERVIEW, SCHEDULE, ToolSpec,
};
use domain::principal::Principal;
use serde_json::{Value, json};

use crate::routes;
use crate::{AppState, error::ApiError, extract::Authed};

/// The largest answer passed to the model, in characters of JSON. A bigger one is refused with a
/// hint, so one read cannot eat the month's allowance.
const MAX_RESULT_CHARS: usize = 60_000;
/// The most projects or comments listed in one answer.
const MAX_ROWS: usize = 100;

/// A walk-through the page offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guide {
    pub id: String,
    pub title: String,
}

/// What one tool call gave: the result for the model, and the walk-through it picked.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub result: Value,
    pub guide: Option<Guide>,
}

fn data(result: Value) -> Outcome {
    Outcome {
        result,
        guide: None,
    }
}

fn error(code: &str) -> Value {
    json!({ "error": code })
}

/// Run tool `name` with `args` as `p`. `offered` is the person's catalogue; `guides` the
/// walk-throughs their page offers.
pub async fn run(
    state: &AppState,
    p: &Principal,
    offered: &[ToolSpec],
    guides: &[Guide],
    name: &str,
    args: &Value,
) -> Outcome {
    if !offered.iter().any(|t| t.name == name) {
        return data(error("unknown_tool"));
    }
    if name == PICK_GUIDE {
        return pick_guide(guides, args);
    }
    let read = db::tx::run_read_only(async {
        match name {
            LIST_PROJECTS => list_projects(state, p).await,
            PROJECT_OVERVIEW => project_overview(state, p, args).await,
            MY_WORK => my_work(state, p).await,
            SCHEDULE => schedule(state, p, args).await,
            PROJECT_COMMENTS => project_comments(state, p, args).await,
            _ => Ok(error("unknown_tool")),
        }
    })
    .await;
    let result = match read {
        Ok(v) => v,
        Err(e) => refusal(name, e),
    };
    if result.to_string().chars().count() > MAX_RESULT_CHARS {
        return data(json!({
            "error": "too_large",
            "hint": "Too much to read at once. Ask about one project, or a shorter period."
        }));
    }
    data(result)
}

/// A handler's refusal as the model reads it.
fn refusal(tool: &str, e: ApiError) -> Value {
    match e {
        ApiError::NotFound | ApiError::PreviewReadOnly => error("not_found"),
        ApiError::Unprocessable(code) => error(code),
        ApiError::InvalidRequest | ApiError::BadBody(_) | ApiError::OutOfRange(_) => {
            error("invalid_arguments")
        }
        other => {
            tracing::error!(tool, error = %other, "assistant read tool failed");
            error("failed")
        }
    }
}

/// A handler's answer as JSON (a non-success status is a failure).
async fn json_of(r: Result<impl IntoResponse, ApiError>) -> Result<Value, ApiError> {
    let res = r?.into_response();
    if !res.status().is_success() {
        return Err(ApiError::Internal("assistant read: unexpected status"));
    }
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .map_err(|_| ApiError::Internal("assistant read: unreadable body"))?;
    serde_json::from_slice(&bytes).map_err(|_| ApiError::Internal("assistant read: not JSON"))
}

/// A text argument; a missing or non-text one is invalid.
fn text_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, ApiError> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or(ApiError::InvalidRequest)
}

fn me(p: &Principal) -> Authed {
    Authed(p.clone())
}

fn first(v: Value, n: usize) -> Value {
    match v {
        Value::Array(mut rows) => {
            rows.truncate(n);
            Value::Array(rows)
        }
        other => other,
    }
}

fn pick_guide(guides: &[Guide], args: &Value) -> Outcome {
    let Some(id) = args.get("id").and_then(Value::as_str) else {
        return data(error("invalid_arguments"));
    };
    match guides.iter().find(|g| g.id == id) {
        Some(g) => Outcome {
            result: json!({ "id": g.id, "title": g.title }),
            guide: Some(g.clone()),
        },
        None => data(error("not_found")),
    }
}

async fn list_projects(state: &AppState, p: &Principal) -> Result<Value, ApiError> {
    let q = routes::projects::ListQuery {
        include_archived: None,
    };
    let rows = json_of(routes::projects::list(State(state.clone()), me(p), Query(q)).await).await?;
    Ok(json!({ "projects": first(rows, MAX_ROWS) }))
}

async fn project_overview(
    state: &AppState,
    p: &Principal,
    args: &Value,
) -> Result<Value, ApiError> {
    let id = text_arg(args, "project_id")?.to_string();
    let path = || Path(id.clone());
    // The project itself decides: one the person cannot see is not found, whatever else.
    let project =
        json_of(routes::projects::detail(State(state.clone()), me(p), path()).await).await?;
    let milestones =
        json_of(routes::milestones::list(State(state.clone()), me(p), path()).await).await;
    let people = json_of(
        routes::project_people::list_studio_people(State(state.clone()), me(p), path()).await,
    )
    .await;
    // Client people without their contact details: names, roles and where they stand.
    let client_people =
        json_of(routes::project_people::list(State(state.clone()), me(p), path()).await)
            .await
            .map(|v| {
                let rows = v["people"].as_array().cloned().unwrap_or_default();
                Value::Array(
            rows.into_iter()
                .map(
                    |r| json!({ "name": r["name"], "role": r["role_name"], "status": r["status"] }),
                )
                .collect(),
        )
            });
    let versions = json_of(
        routes::versions::list(
            State(state.clone()),
            me(p),
            path(),
            Ok(Query(routes::versions::ListQuery { milestone: None })),
        )
        .await,
    )
    .await
    .map(|v| {
        // What each version is, without its files.
        let rows = v.as_array().cloned().unwrap_or_default();
        Value::Array(
            rows.into_iter()
                .map(|mut r| {
                    if let Some(o) = r.as_object_mut() {
                        o.remove("items");
                    }
                    r
                })
                .collect(),
        )
    });
    // A part the person may not read is left out (null), never an error for the whole.
    Ok(json!({
        "project": project,
        "milestones": milestones.ok(),
        "people": people.ok(),
        "client_people": client_people.ok(),
        "versions": versions.ok(),
    }))
}

async fn my_work(state: &AppState, p: &Principal) -> Result<Value, ApiError> {
    json_of(routes::my_work::read(State(state.clone()), me(p)).await).await
}

async fn schedule(state: &AppState, p: &Principal, args: &Value) -> Result<Value, ApiError> {
    let q = routes::schedule::ScheduleQuery {
        from: Some(text_arg(args, "from")?.to_string()),
        to: Some(text_arg(args, "to")?.to_string()),
    };
    json_of(routes::schedule::read(State(state.clone()), me(p), Query(q)).await).await
}

async fn project_comments(
    state: &AppState,
    p: &Principal,
    args: &Value,
) -> Result<Value, ApiError> {
    let project = text_arg(args, "project_id")?.to_string();
    let version = match args.get("version_id").and_then(Value::as_str) {
        Some(v) => v.to_string(),
        None => {
            // The latest version the person can see.
            let versions = json_of(
                routes::versions::list(
                    State(state.clone()),
                    me(p),
                    Path(project.clone()),
                    Ok(Query(routes::versions::ListQuery { milestone: None })),
                )
                .await,
            )
            .await?;
            let latest = versions
                .as_array()
                .into_iter()
                .flatten()
                .max_by(|a, b| {
                    let at = |v: &Value| v["created_at"].as_str().unwrap_or_default().to_string();
                    at(a).cmp(&at(b))
                })
                .and_then(|v| v["id"].as_str().map(str::to_string));
            match latest {
                Some(id) => id,
                None => {
                    return Ok(
                        json!({ "comments": [], "note": "The project has no versions yet." }),
                    );
                }
            }
        }
    };
    let read = json_of(
        routes::comments::list(
            State(state.clone()),
            me(p),
            Path((project, version.clone())),
            Ok(Query(routes::comments::ListQuery { since: None })),
        )
        .await,
    )
    .await?;
    Ok(json!({
        "version_id": version,
        "comments": first(read["comments"].clone(), MAX_ROWS),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_guide_takes_only_what_the_page_offers() {
        let guides = [Guide {
            id: "add-files".into(),
            title: "Add files for client review".into(),
        }];
        let o = pick_guide(&guides, &json!({ "id": "add-files" }));
        assert_eq!(o.guide.as_ref().map(|g| g.id.as_str()), Some("add-files"));
        assert_eq!(
            o.result,
            json!({ "id": "add-files", "title": "Add files for client review" })
        );
        let o = pick_guide(&guides, &json!({ "id": "nope" }));
        assert_eq!((o.guide, o.result), (None, error("not_found")));
        let o = pick_guide(&guides, &json!({}));
        assert_eq!(o.result, error("invalid_arguments"));
    }

    #[test]
    fn long_lists_are_cut() {
        let v = Value::Array((0..150).map(|i| json!(i)).collect());
        assert_eq!(first(v, MAX_ROWS).as_array().unwrap().len(), 100);
    }
}
