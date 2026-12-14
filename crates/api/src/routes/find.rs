//! `GET /api/find?q=`: Find (UI redesign, Part 3). A way to jump, not a filter: up to five of
//! each group, a name that starts with the text before one that contains it.
//!
//! One read-only transaction of the caller's own (`with_user_read_only`): every row is one the
//! person could open on the page that lists it, by the database's row rules, and each group is
//! also gated here by that page's capability (a role preview reads with the Admin's own row
//! context, so the gate is what keeps it to the role; a preview is read-only, so a write right
//! such as `project.create` does not count in one, as for the pages' own requests):
//! - `projects`: the Projects list (active projects; each row checked with `project.view` as
//!   the list does).
//! - `companies`: client companies for holders of `project.create`, who open Clients (ruling
//!   R13: the table's policy lets every studio person read them); sales companies for holders
//!   of `sales.use`, by the sales row rules.
//! - `people`: people in sales by name, company name, email or a number's digits, by the sales
//!   row rules (`sales.use`), each with their status's name.
//! - `staff`: studio people by name or email with their role (`users.manage`).
//!
//! `q` is trimmed and its control characters are not counted (they are not searched either);
//! under 2 characters every group is empty, over 80 is `422 query_too_long`.
//! Clients get `404`.

use axum::{
    Json, Router,
    extract::{Query, State, rejection::QueryRejection},
    routing::get,
};
use db::find::{self, CompanyHit, Pattern};
use db::tx::with_user_read_only;
use domain::can::can;
use domain::capability::Cap;
use domain::ids::ProjectId;
use domain::principal::Side;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::{AppState, error::ApiError, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/find", get(find_all))
}

/// Most rows of a group.
const PER_GROUP: i64 = 5;
/// Projects read before the per-row `project.view` check narrows them to [`PER_GROUP`].
const PROJECT_CANDIDATES: i64 = 50;
/// Fewest characters searched.
const MIN_CHARS: usize = 2;
/// Most characters of the text.
const MAX_CHARS: usize = 80;

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct FindQuery {
    /// The text: 2 to 80 characters once trimmed (fewer answers every group empty).
    pub q: Option<String>,
}

/// A project of the person's Projects list.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FindProject {
    pub id: Uuid,
    pub name: String,
    pub code: String,
    /// The client company's name.
    pub company: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FindCompanyKind {
    /// A client company (Settings > Clients).
    Client,
    /// A sales company (Sales > Companies).
    Sales,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FindCompany {
    pub id: Uuid,
    pub name: String,
    pub kind: FindCompanyKind,
}

/// A person in sales.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FindPerson {
    pub id: Uuid,
    pub name: String,
    /// Their company's name, when they have one the person may see.
    pub company: Option<String>,
    /// Their status's name (never its code).
    pub status_label: String,
}

/// A studio person.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct FindStaff {
    pub id: Uuid,
    pub name: String,
    /// Their role's name.
    pub role: Option<String>,
}

/// Up to five of each group, best match first. A group the person may not open is empty.
#[derive(Debug, Default, Serialize, utoipa::ToSchema)]
pub struct FindResults {
    pub projects: Vec<FindProject>,
    pub companies: Vec<FindCompany>,
    pub people: Vec<FindPerson>,
    pub staff: Vec<FindStaff>,
}

/// Client and sales companies in one list: starts-with first, then by name.
fn merge_companies(client: Vec<CompanyHit>, sales: Vec<CompanyHit>) -> Vec<FindCompany> {
    let mut all: Vec<(CompanyHit, FindCompanyKind)> = client
        .into_iter()
        .map(|c| (c, FindCompanyKind::Client))
        .chain(sales.into_iter().map(|c| (c, FindCompanyKind::Sales)))
        .collect();
    all.sort_by(|(a, ak), (b, bk)| {
        b.starts
            .cmp(&a.starts)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| ak.cmp(bk))
            .then_with(|| a.id.cmp(&b.id))
    });
    all.into_iter()
        .take(PER_GROUP as usize)
        .map(|(c, kind)| FindCompany {
            id: c.id,
            name: c.name,
            kind,
        })
        .collect()
}

#[utoipa::path(
    get, path = "/api/find", tag = "session",
    security(("session" = [])),
    params(FindQuery),
    responses(
        (status = 200, body = FindResults),
        (status = 400, description = "invalid_request"),
        (status = 401, description = "signed_out"),
        (status = 404, description = "a client"),
        (status = 422, description = "query_too_long")
    )
)]
async fn find_all(
    State(state): State<AppState>,
    Authed(p): Authed,
    query: Result<Query<FindQuery>, QueryRejection>,
) -> Result<Json<FindResults>, ApiError> {
    if p.side != Side::Studio {
        return Err(ApiError::NotFound);
    }
    let Query(q) = query.map_err(|_| ApiError::InvalidRequest)?;
    let text = q.q.as_deref().unwrap_or("").trim();
    let chars = find::searched_chars(text);
    if chars > MAX_CHARS {
        return Err(ApiError::Unprocessable("query_too_long"));
    }
    if chars < MIN_CHARS {
        return Ok(Json(FindResults::default()));
    }
    let pat = Pattern::new(text);
    let clients = can(&p, Cap::ProjectCreate, None);
    let sales = can(&p, Cap::SalesUse, None);
    let staff = can(&p, Cap::UsersManage, None);
    let out = with_user_read_only(&state.db, p.user_id, async |c| {
        // As the Projects list: row-level security, and `project.view` per row again. The two
        // can differ (a role preview reads with the Admin's rows; a membership the rows allow
        // but the principal does not carry), so read more than a group holds, filter, then take
        // the five: a group is never short while more of the person's projects match.
        let projects = find::projects(c, &pat, PROJECT_CANDIDATES)
            .await?
            .into_iter()
            .filter(|r| can(&p, Cap::ProjectView, Some(ProjectId(r.id))))
            .take(PER_GROUP as usize)
            .map(|r| FindProject {
                id: r.id,
                name: r.name,
                code: r.code,
                company: r.company,
            })
            .collect();
        let client_hits = if clients {
            find::client_companies(c, &pat, PER_GROUP).await?
        } else {
            Vec::new()
        };
        let sales_hits = if sales {
            find::sales_companies(c, &pat, PER_GROUP).await?
        } else {
            Vec::new()
        };
        let mut out = FindResults {
            projects,
            companies: merge_companies(client_hits, sales_hits),
            ..FindResults::default()
        };
        if sales {
            let statuses = db::sales::people::status_names(c).await?;
            out.people = find::people(c, &pat, PER_GROUP)
                .await?
                .into_iter()
                .map(|r| FindPerson {
                    id: r.id,
                    name: r.name,
                    company: r.company,
                    status_label: statuses.label(&r.status),
                })
                .collect();
        }
        if staff {
            out.staff = find::staff(c, &pat, PER_GROUP)
                .await?
                .into_iter()
                .map(|r| FindStaff {
                    id: r.id,
                    name: r.name,
                    role: r.role,
                })
                .collect();
        }
        Ok::<_, ApiError>(out)
    })
    .await?;
    Ok(Json(out))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(find_all),
    components(schemas(
        FindResults,
        FindProject,
        FindCompany,
        FindCompanyKind,
        FindPerson,
        FindStaff
    ))
)]
pub struct Doc;

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(name: &str, starts: bool) -> CompanyHit {
        CompanyHit {
            id: Uuid::now_v7(),
            name: name.into(),
            starts,
        }
    }

    #[test]
    fn companies_merge_best_match_first_and_keep_five() {
        let client = vec![hit("Kestrel Films", true), hit("Blue Kestrel", false)];
        let sales = vec![
            hit("Kestrel Films", true),
            hit("Kestrel Ads", true),
            hit("A Kestrel", false),
            hit("Z Kestrel", false),
        ];
        let got: Vec<(String, FindCompanyKind)> = merge_companies(client, sales)
            .into_iter()
            .map(|c| (c.name, c.kind))
            .collect();
        assert_eq!(
            got,
            [
                ("Kestrel Ads".to_string(), FindCompanyKind::Sales),
                ("Kestrel Films".to_string(), FindCompanyKind::Client),
                ("Kestrel Films".to_string(), FindCompanyKind::Sales),
                ("A Kestrel".to_string(), FindCompanyKind::Sales),
                ("Blue Kestrel".to_string(), FindCompanyKind::Client),
            ]
        );
    }
}
