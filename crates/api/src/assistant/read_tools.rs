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
    ASSIGNABLE_PEOPLE, CLIENT_ROLES, FIND_COMPANY, LIST_PROJECTS, LIST_TEMPLATES, MY_WORK,
    PICK_GUIDE, PROJECT_COMMENTS, PROJECT_OVERVIEW, SCHEDULE, ToolSpec,
};
use domain::capability::Cap;
use domain::ids::ProjectId;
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
        // Draft only (the owner, 17 Dec 2026): a new project is never made on a card. The model
        // is told so, and what to call instead; nothing runs.
        if name == domain::assistant::tools::CREATE_PROJECT {
            return data(json!({
                "error": "not_offered",
                "why": crate::assistant::cards::DRAFT_ONLY,
                "next": "Call draft_project with what the person said.",
            }));
        }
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
            LIST_TEMPLATES => list_templates(state, p).await,
            FIND_COMPANY => find_company(state, p, args).await,
            ASSIGNABLE_PEOPLE => assignable_people(state, p, args).await,
            CLIENT_ROLES => client_roles(state, p).await,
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
    let mut rows =
        json_of(routes::projects::list(State(state.clone()), me(p), Query(q)).await).await?;
    // The brief's words stay in the studio: they are not sent to the model.
    for row in rows.as_array_mut().into_iter().flatten() {
        if let Some(o) = row.as_object_mut() {
            o.remove("brief_note");
        }
    }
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
    let mut project =
        json_of(routes::projects::detail(State(state.clone()), me(p), path()).await).await?;
    // The brief's words stay in the studio: they are not sent to the model.
    if let Some(o) = project.as_object_mut() {
        o.remove("brief_note");
    }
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

/// The studio's templates, the usual one (the last used, else the first, as the New project form
/// picks) marked.
async fn list_templates(state: &AppState, p: &Principal) -> Result<Value, ApiError> {
    let rows = json_of(routes::templates::list(State(state.clone()), me(p)).await).await?;
    let rows = rows.as_array().cloned().unwrap_or_default();
    let usual = usual_template(&rows);
    let templates: Vec<Value> = rows
        .iter()
        .map(|t| {
            let milestones: Vec<Value> = t["items"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|i| json!({ "name": i["name"], "kind": i["kind"], "working_days": i["length_days"] }))
                .collect();
            json!({
                "id": t["id"],
                "name": t["name"],
                "milestones": milestones,
                "usual": usual.as_deref() == t["id"].as_str(),
            })
        })
        .collect();
    Ok(json!({ "templates": first(Value::Array(templates), MAX_ROWS) }))
}

/// The id of the template a new project gets when none is named: the last used, else the first
/// (the list is by name), as the New project form picks it.
pub fn usual_template(rows: &[Value]) -> Option<String> {
    rows.iter()
        .filter(|t| t["last_used_at"].is_string())
        .max_by(|a, b| {
            let at = |t: &Value| t["last_used_at"].as_str().unwrap_or_default().to_string();
            at(a).cmp(&at(b))
        })
        .or_else(|| rows.first())
        .and_then(|t| t["id"].as_str().map(str::to_string))
}

/// The most companies one search answers with.
const MAX_COMPANIES: i64 = 8;

/// Companies the person sees by part of their name: id, name and stage only (no people, no
/// contacts: what sales keeps about them stays out of the model).
async fn find_company(state: &AppState, p: &Principal, args: &Value) -> Result<Value, ApiError> {
    let name = text_arg(args, "name")?.trim().to_string();
    if name.is_empty() || name.chars().count() > 120 {
        return Err(ApiError::InvalidRequest);
    }
    let q = routes::companies::ListQuery {
        stage: None,
        q: Some(name),
        cursor: None,
        limit: Some(MAX_COMPANIES),
    };
    let page =
        json_of(routes::companies::list(State(state.clone()), me(p), Query(q)).await).await?;
    let companies: Vec<Value> = page["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|c| {
            let stage = if c["client_since"].is_null() {
                "prospect"
            } else {
                "client"
            };
            json!({ "id": c["id"], "name": c["name"], "stage": stage })
        })
        .collect();
    let note = if companies.is_empty() {
        "No company by that name: a new project's draft makes a new client company of it."
    } else {
        "A prospect becomes a client when a project is made for it. If two could be meant, ask which."
    };
    Ok(json!({ "companies": companies, "note": note }))
}

/// The most people one answer lists.
const MAX_PEOPLE: usize = 50;

/// Whether `wanted` names the person called `name`: every word of it (two letters or more) is a
/// whole word of the name, any letter case. A name with no such word names nobody.
pub(crate) fn names_person(name: &str, wanted: &str) -> bool {
    let want: Vec<String> = crate::draft::resolve::words(wanted)
        .into_iter()
        .filter(|w| w.chars().count() >= 2)
        .collect();
    let have = crate::draft::resolve::words(name);
    !want.is_empty() && want.iter().all(|w| have.contains(w))
}

/// Who work can be given to, with their role and how busy they are: the project's own people
/// picker (`GET /api/projects/{id}/assignable-people`) for a project that exists; for a new one,
/// the same rows and busy days, read as the person. Staff only unless `name` is
/// given (the owner's rule: freelancers only when the person names one).
async fn assignable_people(
    state: &AppState,
    p: &Principal,
    args: &Value,
) -> Result<Value, ApiError> {
    let wanted = match args.get("name") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_str()
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .ok_or(ApiError::InvalidRequest)?,
        ),
    };
    let rows = match args.get("project_id").and_then(Value::as_str) {
        Some(id) => {
            json_of(
                routes::milestones::assignable(State(state.clone()), me(p), Path(id.to_string()))
                    .await,
            )
            .await?
        }
        // Offered only with the role's own `task.assign`; the card's lines are checked again.
        None => Value::Array(studio_people(state, p).await?),
    };
    let freelancers: Vec<uuid::Uuid> =
        db::tx::with_user_read_only(&state.db, p.user_id, async |c| {
            sqlx::query_scalar("select user_id from app.studio_memberships where is_freelancer")
                .fetch_all(c)
                .await
        })
        .await?;
    let mut people: Vec<Value> = rows
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let id: uuid::Uuid = r["user_id"].as_str()?.parse().ok()?;
            let freelancer = freelancers.contains(&id);
            let name = r["name"].as_str().unwrap_or_default();
            // Whole words of two letters or more, as the draft finds people: "a" names nobody.
            let named = wanted.as_deref().is_some_and(|w| names_person(name, w));
            if wanted.is_some() && !named {
                return None;
            }
            // Staff only, unless the person named someone.
            if freelancer && wanted.is_none() {
                return None;
            }
            let mut out = json!({
                "user_id": id,
                "name": name,
                "role": r["role_name"],
                "freelancer": freelancer,
            });
            for key in ["access_ends_on", "busy_days", "free_from"] {
                if !r[key].is_null() {
                    out[key] = r[key].clone();
                }
            }
            Some(out)
        })
        .collect();
    // Staff first; then the least busy.
    people.sort_by_key(|x| {
        (
            x["freelancer"].as_bool().unwrap_or(false),
            x["busy_days"].as_u64().unwrap_or(0),
        )
    });
    people.truncate(MAX_PEOPLE);
    let note = if wanted.is_none() {
        "Staff only. Freelancers are listed when the person names one."
    } else {
        "Everyone matching the name, freelancers included."
    };
    Ok(json!({ "people": people, "note": note }))
}

/// The people picker's rows for a project that does not exist yet: everyone work can be given to
/// (`db::tasks::assignable_people`) and how busy each is over the next working days, the same
/// count the picker shows (`db::hand_over::colleagues`, which reads the studio's bookings through
/// any project the person sees). Read as the person.
async fn studio_people(state: &AppState, p: &Principal) -> Result<Vec<Value>, ApiError> {
    let today = domain::planning::today_ist(state.clock.now());
    let rows = db::tx::with_user_read_only(&state.db, p.user_id, async |c| {
        let people = db::tasks::assignable_people(c, today).await?;
        let anchor: Option<uuid::Uuid> = sqlx::query_scalar(
            "select id from app.projects where archived_at is null order by created_at desc, id limit 1",
        )
        .fetch_optional(&mut *c)
        .await?;
        let busy = match anchor {
            Some(id) => db::hand_over::colleagues(c, ProjectId(id), today).await?,
            None => Vec::new(),
        };
        Ok::<_, ApiError>((people, busy))
    })
    .await?;
    let (people, busy) = rows;
    Ok(people
        .into_iter()
        .map(|(user_id, name, role_name, access_ends_on)| {
            let b = busy.iter().find(|c| c.user_id.as_uuid() == user_id);
            json!({
                "user_id": user_id,
                "name": name,
                "role_name": role_name,
                "access_ends_on": access_ends_on,
                "busy_days": b.map(|c| c.busy_days),
                "free_from": b.and_then(|c| c.free_from),
            })
        })
        .collect())
}

/// The client roles, with what each may do in words.
async fn client_roles(state: &AppState, p: &Principal) -> Result<Value, ApiError> {
    let rows = db::tx::with_user_read_only(&state.db, p.user_id, async |c| {
        db::project_people::client_roles(c).await
    })
    .await?;
    let roles: Vec<Value> = rows
        .into_iter()
        .map(|(id, name, caps)| {
            let can: Vec<&str> = caps
                .iter()
                .filter_map(|k| Cap::from_key(k).map(|c| c.meta().label))
                .collect();
            json!({ "id": id.as_uuid(), "name": name, "can": can })
        })
        .collect();
    Ok(json!({ "roles": roles }))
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
