//! Saved views of the sales tables (contract section 6): `GET/POST /api/sales/views`,
//! `PATCH/DELETE /api/sales/views/{id}`, `PUT /api/sales/views/last`. A person reads their own
//! views and the team's; the sales lead (`sales.settings`) shares a view with the team and
//! chooses the team's starting view. A view document is checked on write and cleaned on read.

use axum::{
    Json, Router,
    extract::{
        Path, Query, State,
        rejection::{JsonRejection, QueryRejection},
    },
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, put},
};
use chrono::{DateTime, Utc};
use db::sales::table::views::{self as db_views, ViewFail, ViewPatch, ViewRow};
use db::tx::{with_user, with_user_read_only};
use domain::can::can;
use domain::capability::Cap;
use domain::sales::table::Table;
use domain::sales::table::view::{Dropped, Known, ViewDoc, check_view, clean_name, clean_view};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::SalesUser;
use super::people::{Fail, coded_msg, json_body};
use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sales/views", get(list_views).post(create_view))
        .route("/api/sales/views/last", put(put_last))
        .route(
            "/api/sales/views/{id}",
            axum::routing::patch(patch_view).delete(delete_view),
        )
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ViewOut {
    pub id: Uuid,
    /// `people`, `companies` or `today`.
    pub table: String,
    pub name: String,
    /// A view the sales lead shared with the team.
    pub team: bool,
    /// The caller owns it.
    pub mine: bool,
    /// The caller may save over it (the owner of a personal view; settings for a team view).
    pub can_edit: bool,
    /// The team view a person with no saved choice starts on.
    pub starts_here: bool,
    pub position: i32,
    pub view: ViewDoc,
    /// What was left out of the stored document for this read.
    pub dropped: Vec<Dropped>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct ViewsResponse {
    pub views: Vec<ViewOut>,
    pub team: Vec<ViewOut>,
    pub last_view_id: Option<Uuid>,
    pub team_start_id: Option<Uuid>,
}

fn out_of(
    row: ViewRow,
    table: Table,
    me: Uuid,
    sees_all: bool,
    can_settings: bool,
    known: &Known,
) -> ViewOut {
    let doc: ViewDoc = serde_json::from_value(row.view.clone()).unwrap_or_default();
    let (view, dropped) = clean_view(table, sees_all, &doc, known);
    let team = row.owner_id.is_none();
    ViewOut {
        id: row.id,
        table: row.table_name,
        name: row.name,
        team,
        mine: row.owner_id == Some(me),
        can_edit: if team {
            can_settings
        } else {
            row.owner_id == Some(me)
        },
        starts_here: row.starts_here,
        position: row.position,
        view,
        dropped,
        updated_at: row.updated_at,
    }
}

fn view_fail(e: ViewFail) -> Fail {
    match e {
        ViewFail::NotFound => Fail::Api(ApiError::NotFound),
        ViewFail::Forbidden => coded_msg(
            StatusCode::FORBIDDEN,
            "forbidden",
            "You do not have the right to do that.",
        ),
        ViewFail::TooMany { team } => coded_msg(
            StatusCode::UNPROCESSABLE_ENTITY,
            "too_many_views",
            if team {
                "The team already has 30 views here."
            } else {
                "You already have 30 views here. Delete one first."
            },
        ),
        ViewFail::NameTaken => coded_msg(
            StatusCode::CONFLICT,
            "name_taken",
            "You already have a view with that name.",
        ),
        ViewFail::NotTeam => coded_msg(
            StatusCode::UNPROCESSABLE_ENTITY,
            "invalid_view",
            "Only a team view can be where people start.",
        ),
        ViewFail::Db(d) => d.into(),
    }
}

fn invalid_view(message: &str) -> Fail {
    coded_msg(StatusCode::UNPROCESSABLE_ENTITY, "invalid_view", message)
}

fn invalid_name() -> Fail {
    coded_msg(
        StatusCode::UNPROCESSABLE_ENTITY,
        "invalid_name",
        "A view's name is 1 to 60 characters.",
    )
}

fn table_of(raw: &str) -> Result<Table, Fail> {
    Table::parse(raw).ok_or_else(|| invalid_view("That is not a table with views."))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct ViewsQuery {
    /// `people`, `companies` or `today`.
    pub table: String,
}

#[utoipa::path(
    get, path = "/api/sales/views", tag = "sales",
    security(("session" = [])),
    params(ViewsQuery),
    responses((status = 200, body = ViewsResponse), (status = 422, description = "invalid_view"))
)]
async fn list_views(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    query: Result<Query<ViewsQuery>, QueryRejection>,
) -> Result<Json<ViewsResponse>, Fail> {
    let Query(q) = query.map_err(|_| Fail::Api(ApiError::InvalidRequest))?;
    let table = table_of(&q.table)?;
    let sees_all = can(&p, Cap::SalesSeeAll, None);
    let can_settings = can(&p, Cap::SalesSettings, None);
    let me = p.user_id.as_uuid();
    let out = with_user_read_only(&state.db, p.user_id, async |c| {
        let rows = db_views::list(c, table.as_str()).await?;
        let known = db_views::known_values(c, p.studio_id, sees_all).await?;
        let last = db_views::last_view(c, p.user_id, table.as_str()).await?;
        let team_start = rows
            .iter()
            .find(|r| r.owner_id.is_none() && r.starts_here)
            .map(|r| r.id);
        let (mut mine, mut team) = (Vec::new(), Vec::new());
        for r in rows {
            let is_team = r.owner_id.is_none();
            let v = out_of(r, table, me, sees_all, can_settings, &known);
            if is_team {
                team.push(v);
            } else {
                mine.push(v);
            }
        }
        Ok::<_, Fail>(ViewsResponse {
            views: mine,
            team,
            last_view_id: last,
            team_start_id: team_start,
        })
    })
    .await?;
    Ok(Json(out))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateView {
    pub table: String,
    pub name: String,
    pub view: ViewDoc,
    /// Share with the team (needs the sales settings right).
    #[serde(default)]
    pub team: bool,
}

#[utoipa::path(
    post, path = "/api/sales/views", tag = "sales",
    security(("session" = [])),
    request_body = CreateView,
    responses((status = 201, body = ViewOut), (status = 403, description = "forbidden"),
              (status = 409, description = "name_taken"),
              (status = 422, description = "invalid_name, invalid_view or too_many_views"))
)]
async fn create_view(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    body: Result<Json<CreateView>, JsonRejection>,
) -> Result<Response, Fail> {
    let b = json_body(body)?;
    let table = table_of(&b.table)?;
    let name = clean_name(&b.name).ok_or_else(invalid_name)?;
    let sees_all = can(&p, Cap::SalesSeeAll, None);
    let can_settings = can(&p, Cap::SalesSettings, None);
    let doc = check_view(table, sees_all, &b.view).map_err(|e| invalid_view(&e.message))?;
    let json =
        serde_json::to_value(&doc).map_err(|_| invalid_view("That view could not be saved."))?;
    let now = state.clock.now();
    let me = p.user_id.as_uuid();
    let v = with_user(&state.db, p.user_id, async |c| {
        let row = db_views::create(
            c,
            p.studio_id,
            p.user_id,
            table.as_str(),
            &name,
            &json,
            b.team,
            can_settings,
            now,
        )
        .await
        .map_err(view_fail)?;
        let known = db_views::known_values(c, p.studio_id, sees_all).await?;
        Ok::<_, Fail>(out_of(row, table, me, sees_all, can_settings, &known))
    })
    .await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchView {
    pub name: Option<String>,
    pub view: Option<ViewDoc>,
    /// Share a personal view with the team, or take a team view back to a personal one of the
    /// person who saves it (needs the sales settings right).
    pub team: Option<bool>,
    /// Make this team view where people start (needs the sales settings right).
    pub starts_here: Option<bool>,
    pub position: Option<i32>,
}

#[utoipa::path(
    patch, path = "/api/sales/views/{id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    request_body = PatchView,
    responses((status = 200, body = ViewOut), (status = 403, description = "forbidden"),
              (status = 404), (status = 409, description = "name_taken"),
              (status = 422, description = "invalid_name, invalid_view or too_many_views"))
)]
async fn patch_view(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<PatchView>, JsonRejection>,
) -> Result<Json<ViewOut>, Fail> {
    let b = json_body(body)?;
    let sees_all = can(&p, Cap::SalesSeeAll, None);
    let can_settings = can(&p, Cap::SalesSettings, None);
    let name = match &b.name {
        None => None,
        Some(n) => Some(clean_name(n).ok_or_else(invalid_name)?),
    };
    let now = state.clock.now();
    let me = p.user_id.as_uuid();
    let v = with_user(&state.db, p.user_id, async |c| {
        let existing = db_views::get(c, id)
            .await?
            .ok_or(Fail::Api(ApiError::NotFound))?;
        let table = table_of(&existing.table_name)?;
        let view = match &b.view {
            None => None,
            Some(d) => {
                let doc = check_view(table, sees_all, d).map_err(|e| invalid_view(&e.message))?;
                Some(
                    serde_json::to_value(&doc)
                        .map_err(|_| invalid_view("That view could not be saved."))?,
                )
            }
        };
        let patch = ViewPatch {
            name,
            view,
            team: b.team,
            starts_here: b.starts_here,
            position: b.position,
        };
        let row = db_views::update(c, p.user_id, id, &patch, can_settings, now)
            .await
            .map_err(view_fail)?;
        let known = db_views::known_values(c, p.studio_id, sees_all).await?;
        Ok::<_, Fail>(out_of(row, table, me, sees_all, can_settings, &known))
    })
    .await?;
    Ok(Json(v))
}

#[utoipa::path(
    delete, path = "/api/sales/views/{id}", tag = "sales",
    security(("session" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 403, description = "forbidden"), (status = 404))
)]
async fn delete_view(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, Fail> {
    let can_settings = can(&p, Cap::SalesSettings, None);
    with_user(&state.db, p.user_id, async |c| {
        db_views::delete(c, p.user_id, id, can_settings)
            .await
            .map_err(view_fail)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PutLast {
    pub table: String,
    /// The view just picked (the caller's own or a team view of that table); null: the
    /// built-in view.
    pub view_id: Option<Uuid>,
}

#[utoipa::path(
    put, path = "/api/sales/views/last", tag = "sales",
    security(("session" = [])),
    request_body = PutLast,
    responses((status = 204), (status = 404), (status = 422, description = "invalid_view"))
)]
async fn put_last(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    body: Result<Json<PutLast>, JsonRejection>,
) -> Result<StatusCode, Fail> {
    let b = json_body(body)?;
    let table = table_of(&b.table)?;
    let now = state.clock.now();
    with_user(&state.db, p.user_id, async |c| {
        db_views::set_last(c, p.studio_id, p.user_id, table.as_str(), b.view_id, now)
            .await
            .map_err(view_fail)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list_views, create_view, patch_view, delete_view, put_last),
    components(schemas(
        ViewOut,
        ViewsResponse,
        CreateView,
        PatchView,
        PutLast,
        ViewDoc,
        domain::sales::table::view::ViewColumn,
        Dropped
    ))
)]
pub struct Doc;
