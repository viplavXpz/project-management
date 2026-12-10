//! Custom role administration (all need `roles.manage`, a studio-global capability).
//!
//! - `GET /api/admin/capabilities`: the catalogue the role editor may offer, per side.
//! - `GET|POST /api/admin/roles`, `PATCH|DELETE /api/admin/roles/{id}`.
//!
//! Rules:
//! - Anything the caller may not do is the uniform `404` (the capability is checked in code
//!   before the body or the path are looked at; forced RLS is the second lock).
//! - Guardrails are distinct `422 {"error": <code>}` answers: `locked_cap_for_client_role`,
//!   `locked_cap_for_studio_role`, `unknown_capability`, `builtin_role_not_deletable`,
//!   `role_in_use`, `last_admin`, `admin_role_fixed`, `builtin_scope_fixed`,
//!   `freelancer_requires_assigned_scope`, `role_not_allowed_for_freelancer` (a freelancer holds
//!   it and the change goes beyond the Freelancer role's list), `side_mismatch`, `invalid_project_scope`,
//!   `invalid_name`, `sales_role_fixed`, `role_area_mismatch`; a duplicate name is
//!   `409 name_taken`. They are answered before the database guards (migration 0003) are
//!   reached, which stay as the second lock.
//! - One role per person (migration 0089): the list also has the two sales roles (`area` =
//!   `sales`; Sales rep, Sales lead), given in Admin > People like any other role. Their
//!   capability sets are read-only here (`caps_fixed`; a change is `422 sales_role_fixed`) and
//!   no studio role is copied from one (`422 role_area_mismatch`).
//! - Every change and its audit entry (`role.created|updated|deleted`, with the before/after
//!   capability lists) commit in one transaction. Changes that can alter who the active Admins
//!   are first take a per-studio advisory lock, then re-check the last-admin rule after
//!   applying the change; a violation rolls the whole transaction back.
//! - Capabilities are read fresh on every request (`load_principal`), so a removal applies to
//!   every holder on their next request.

use std::collections::BTreeSet;

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use db::audit::{AuditEntry, record};
use db::roles::{self, RoleArea, RoleRecord};
use db::tx::with_user;
use domain::can::can;
use domain::capability::{Cap, Sides, client_offerable_caps, studio_offerable_caps};
use domain::ids::RoleId;
use domain::principal::{Principal, ProjectScope, Side};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{AppState, error::ApiError, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/capabilities", get(capabilities))
        .route("/api/admin/roles", get(list).post(create))
        .route(
            "/api/admin/roles/{id}",
            axum::routing::patch(update).delete(remove),
        )
}

const NAME_MAX_CHARS: usize = 80;
const MAX_CAP_KEYS: usize = 100;

fn unprocessable(code: &'static str) -> ApiError {
    ApiError::Unprocessable(code)
}

/// The studio-global gate of every route here.
fn require_roles_manage(p: &Principal) -> Result<(), ApiError> {
    if can(p, Cap::RolesManage, None) {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

fn parse_role_id(raw: &str) -> Result<RoleId, ApiError> {
    raw.parse::<Uuid>()
        .map(RoleId)
        .map_err(|_| ApiError::NotFound)
}

// ---------------------------------------------------------------------------------------------
// Capabilities
// ---------------------------------------------------------------------------------------------

#[derive(Serialize, utoipa::ToSchema)]
struct CapEntry {
    key: &'static str,
    label: &'static str,
}

#[derive(Serialize, utoipa::ToSchema)]
struct CapGroup {
    group: &'static str,
    caps: Vec<CapEntry>,
}

#[derive(Serialize, utoipa::ToSchema)]
struct CapabilitiesResponse {
    studio: Vec<CapGroup>,
    client: Vec<CapGroup>,
}

/// Group in catalogue order (groups appear in the order of their first capability).
fn grouped(caps: Vec<Cap>) -> Vec<CapGroup> {
    let mut groups: Vec<CapGroup> = Vec::new();
    for cap in caps {
        let meta = cap.meta();
        let entry = CapEntry {
            key: cap.key(),
            label: meta.label,
        };
        match groups.iter_mut().find(|g| g.group == meta.group) {
            Some(g) => g.caps.push(entry),
            None => groups.push(CapGroup {
                group: meta.group,
                caps: vec![entry],
            }),
        }
    }
    groups
}

#[utoipa::path(
    get, path = "/api/admin/capabilities", tag = "admin",
    security(("session" = [])),
    responses((status = 200, body = CapabilitiesResponse), (status = 404))
)]
async fn capabilities(Authed(p): Authed) -> Result<Json<CapabilitiesResponse>, ApiError> {
    require_roles_manage(&p)?;
    Ok(Json(CapabilitiesResponse {
        studio: grouped(studio_offerable_caps()),
        client: grouped(client_offerable_caps()),
    }))
}

// ---------------------------------------------------------------------------------------------
// Views and validation
// ---------------------------------------------------------------------------------------------

fn side_name(side: Side) -> &'static str {
    match side {
        Side::Studio => "studio",
        Side::Client => "client",
    }
}

fn scope_name(scope: ProjectScope) -> &'static str {
    match scope {
        ProjectScope::All => "all",
        ProjectScope::Assigned => "assigned",
    }
}

#[derive(Serialize, utoipa::ToSchema)]
struct RoleView {
    id: Uuid,
    side: &'static str,
    /// `studio` (held as a studio role) or `sales` (a sales role: the person uses Sales and
    /// nothing of the studio).
    area: &'static str,
    name: String,
    /// Studio roles only: client roles always act per project.
    #[serde(skip_serializing_if = "Option::is_none")]
    project_scope: Option<&'static str>,
    is_builtin: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    builtin_key: Option<String>,
    /// The Admin role's and the sales roles' capability sets are fixed here.
    caps_fixed: bool,
    /// A built-in role's project scope is fixed.
    scope_fixed: bool,
    caps: Vec<String>,
    member_count: i64,
    /// A custom role nobody references can be deleted.
    deletable: bool,
}

impl From<&RoleRecord> for RoleView {
    fn from(r: &RoleRecord) -> Self {
        Self {
            id: r.id.as_uuid(),
            side: side_name(r.side),
            area: r.area.as_str(),
            name: r.name.clone(),
            project_scope: r.scope.map(scope_name),
            is_builtin: r.is_builtin,
            builtin_key: r.builtin_key.clone(),
            caps_fixed: r.builtin_key.as_deref() == Some("admin") || r.area == RoleArea::Sales,
            scope_fixed: r.is_builtin,
            caps: r.caps.clone(),
            member_count: r.member_count,
            deletable: !r.is_builtin && r.references == 0,
        }
    }
}

/// `{name?, project_scope?}` as stored, for the audit trail.
fn snapshot(r: &RoleRecord) -> serde_json::Value {
    json!({
        "name": r.name,
        "project_scope": r.scope.map(scope_name),
        "caps": r.caps,
    })
}

fn role_name(raw: &str) -> Result<String, ApiError> {
    let name = domain::text::nfkc(raw.trim());
    let name = name.as_str();
    if name.is_empty() || name.chars().count() > NAME_MAX_CHARS || crate::scope::has_control(name) {
        return Err(unprocessable("invalid_name"));
    }
    Ok(name.to_string())
}

/// Validate requested capability keys for a role of `side`: every key must be in the catalogue
/// (`unknown_capability`), studio-only capabilities never go to a client role
/// (`locked_cap_for_client_role`) and client-only ones never to a studio role
/// (`locked_cap_for_studio_role`, ruling R14). Returns the sorted, de-duplicated keys.
/// A studio role may never be given capabilities, or a reach, beyond the editor's own (C-1).
fn studio_caps_within(p: &Principal, caps: &[&'static str], scope: Option<ProjectScope>) -> bool {
    let caps: Option<Vec<Cap>> = caps.iter().map(|k| Cap::from_key(k)).collect();
    caps.is_some_and(|caps| domain::can::grant_within(p, caps, scope))
}

fn validate_caps(side: Side, keys: &[String]) -> Result<Vec<&'static str>, ApiError> {
    if keys.len() > MAX_CAP_KEYS {
        return Err(ApiError::InvalidRequest);
    }
    let mut caps = BTreeSet::new();
    for key in keys {
        caps.insert(Cap::from_key(key).ok_or_else(|| unprocessable("unknown_capability"))?);
    }
    for cap in &caps {
        match (side, cap.meta().sides) {
            (Side::Client, Sides::StudioOnly) => {
                return Err(unprocessable("locked_cap_for_client_role"));
            }
            (Side::Studio, Sides::ClientOnly) => {
                return Err(unprocessable("locked_cap_for_studio_role"));
            }
            _ => {}
        }
    }
    let mut out: Vec<&'static str> = caps.into_iter().map(Cap::key).collect();
    out.sort_unstable();
    Ok(out)
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
enum SideIn {
    Studio,
    Client,
}

impl From<SideIn> for Side {
    fn from(s: SideIn) -> Self {
        match s {
            SideIn::Studio => Side::Studio,
            SideIn::Client => Side::Client,
        }
    }
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
enum ScopeIn {
    All,
    Assigned,
}

impl From<ScopeIn> for ProjectScope {
    fn from(s: ScopeIn) -> Self {
        match s {
            ScopeIn::All => ProjectScope::All,
            ScopeIn::Assigned => ProjectScope::Assigned,
        }
    }
}

/// The last-admin rule: a change must not take the studio from at least one active Admin (a
/// user holding both `users.manage` and `roles.manage`) to none. Call after applying the
/// change, in the same transaction and after [`roles::lock_admin_set`]; the `Err` rolls it back.
async fn guard_last_admin(conn: &mut PgConnection, admins_before: i64) -> Result<(), ApiError> {
    if admins_before > 0 && roles::count_effective_admins(conn, None).await? == 0 {
        return Err(unprocessable("last_admin"));
    }
    Ok(())
}

fn is_unique_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("23505"))
}

fn is_fk_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.code().as_deref() == Some("23503"))
}

// ---------------------------------------------------------------------------------------------
// Handlers
// ---------------------------------------------------------------------------------------------

#[utoipa::path(
    get, path = "/api/admin/roles", tag = "admin",
    security(("session" = [])),
    responses((status = 200, body = Vec<RoleView>), (status = 404))
)]
async fn list(State(state): State<AppState>, Authed(p): Authed) -> Result<Response, ApiError> {
    require_roles_manage(&p)?;
    let records = with_user(&state.db, p.user_id, roles::list_roles).await?;
    let out: Vec<RoleView> = records.iter().map(RoleView::from).collect();
    Ok(Json(out).into_response())
}

#[derive(Deserialize, utoipa::ToSchema)]
#[schema(as = RoleCreateBody)]
#[serde(deny_unknown_fields)]
struct CreateBody {
    side: SideIn,
    name: String,
    project_scope: Option<ScopeIn>,
    /// Required unless `copy_from` is given (then the source's capabilities are the default).
    caps: Option<Vec<String>>,
    copy_from: Option<RoleId>,
}

#[utoipa::path(
    post, path = "/api/admin/roles", tag = "admin",
    security(("session" = [])),
    request_body = CreateBody,
    responses((status = 201, body = RoleView), (status = 404), (status = 409), (status = 422))
)]
async fn create(
    State(state): State<AppState>,
    Authed(p): Authed,
    body: Result<Json<CreateBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    require_roles_manage(&p)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let side: Side = body.side.into();
    let name = role_name(&body.name)?;
    if body.caps.is_none() && body.copy_from.is_none() {
        return Err(ApiError::InvalidRequest);
    }
    let requested_caps = body
        .caps
        .as_deref()
        .map(|keys| validate_caps(side, keys))
        .transpose()?;
    let now = state.clock.now();

    let view = with_user(&state.db, p.user_id, async |conn| {
        let source = match body.copy_from {
            None => None,
            Some(id) => Some(roles::get_role(conn, id).await?.ok_or(ApiError::NotFound)?),
        };
        if source.as_ref().is_some_and(|s| s.side != side) {
            return Err(unprocessable("side_mismatch"));
        }
        if source.as_ref().is_some_and(|s| s.area == RoleArea::Sales) {
            return Err(unprocessable("role_area_mismatch"));
        }
        let caps = match (requested_caps, &source) {
            (Some(caps), _) => caps,
            (None, Some(src)) => validate_caps(side, &src.caps)?,
            (None, None) => return Err(ApiError::InvalidRequest),
        };
        let scope = match side {
            Side::Client => {
                if body.project_scope.is_some() {
                    return Err(unprocessable("invalid_project_scope"));
                }
                None
            }
            // Least privilege by default: a studio role reaches assigned projects only.
            Side::Studio => Some(
                body.project_scope
                    .map(ProjectScope::from)
                    .or(source.as_ref().and_then(|s| s.scope))
                    .unwrap_or(ProjectScope::Assigned),
            ),
        };
        if side == Side::Studio && !studio_caps_within(&p, &caps, scope) {
            return Err(unprocessable("role_exceeds_actor"));
        }
        if roles::name_taken(conn, side, &name, None).await? {
            return Err(ApiError::Conflict("name_taken"));
        }
        let id = roles::create_role(conn, side, &name, scope, &caps)
            .await
            .map_err(|e| {
                if is_unique_violation(&e) {
                    ApiError::Conflict("name_taken")
                } else {
                    ApiError::Db(e)
                }
            })?;
        let created = roles::get_role(conn, id)
            .await?
            .ok_or(ApiError::Internal("created role not readable"))?;
        record(
            conn,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "role.created",
                target_type: "role",
                target_id: Some(id.as_uuid()),
                data: json!({
                    "side": side_name(side),
                    "after": snapshot(&created),
                    "copied_from": source.as_ref().map(|s| s.id.as_uuid()),
                }),
                at: now,
            },
        )
        .await?;
        Ok::<_, ApiError>(RoleView::from(&created))
    })
    .await?;
    Ok((StatusCode::CREATED, Json(view)).into_response())
}

#[derive(Deserialize, utoipa::ToSchema)]
#[schema(as = RoleUpdateBody)]
#[serde(deny_unknown_fields)]
struct UpdateBody {
    name: Option<String>,
    project_scope: Option<ScopeIn>,
    caps: Option<Vec<String>>,
}

#[utoipa::path(
    patch, path = "/api/admin/roles/{id}", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    request_body = UpdateBody,
    responses((status = 200, body = RoleView), (status = 404), (status = 409), (status = 422))
)]
async fn update(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<UpdateBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    require_roles_manage(&p)?;
    let id = parse_role_id(&raw)?;
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if body.name.is_none() && body.project_scope.is_none() && body.caps.is_none() {
        return Err(ApiError::InvalidRequest);
    }
    let name = body.name.as_deref().map(role_name).transpose()?;
    let now = state.clock.now();

    let view = with_user(&state.db, p.user_id, async |conn| {
        roles::lock_admin_set(conn).await?;
        let admins_before = roles::count_effective_admins(conn, None).await?;
        let before = roles::get_role(conn, id).await?.ok_or(ApiError::NotFound)?;
        let is_admin_role = before.builtin_key.as_deref() == Some("admin");
        if before.area == RoleArea::Sales {
            return Err(unprocessable("sales_role_fixed"));
        }

        let caps = body
            .caps
            .as_deref()
            .map(|keys| validate_caps(before.side, keys))
            .transpose()?;
        if body.project_scope.is_some() && before.side == Side::Client {
            return Err(unprocessable("invalid_project_scope"));
        }
        let scope_change = body
            .project_scope
            .map(ProjectScope::from)
            .filter(|s| Some(*s) != before.scope);
        // Compared as sets: the database's text ordering need not match byte order.
        let caps_change = caps.filter(|c| {
            c.iter().copied().collect::<BTreeSet<&str>>()
                != before
                    .caps
                    .iter()
                    .map(String::as_str)
                    .collect::<BTreeSet<&str>>()
        });

        if before.side == Side::Studio && (scope_change.is_some() || caps_change.is_some()) {
            let after_caps: Vec<&'static str> = match &caps_change {
                Some(c) => c.clone(),
                None => before
                    .caps
                    .iter()
                    .filter_map(|k| Cap::from_key(k))
                    .map(Cap::key)
                    .collect(),
            };
            if !studio_caps_within(&p, &after_caps, scope_change.or(before.scope)) {
                return Err(unprocessable("role_exceeds_actor"));
            }
        }
        if is_admin_role
            && (scope_change.is_some()
                || caps_change.is_some()
                || name.as_deref().is_some_and(|n| n != before.name))
        {
            return Err(unprocessable("admin_role_fixed"));
        }
        if before.is_builtin && scope_change.is_some() {
            return Err(unprocessable("builtin_scope_fixed"));
        }
        if scope_change == Some(ProjectScope::All) && roles::freelancer_holds(conn, id).await? {
            return Err(unprocessable("freelancer_requires_assigned_scope"));
        }
        // A role a freelancer holds stays within the Freelancer role's list (9 Dec 2026).
        if let Some(c) = &caps_change
            && !c
                .iter()
                .all(|k| Cap::from_key(k).is_some_and(|cap| roles::FREELANCER_CAPS.contains(&cap)))
            && roles::freelancer_holds(conn, id).await?
        {
            return Err(unprocessable("role_not_allowed_for_freelancer"));
        }
        let name_change = name.as_deref().filter(|n| *n != before.name);
        if let Some(n) = name_change
            && roles::name_taken(conn, before.side, n, Some(id)).await?
        {
            return Err(ApiError::Conflict("name_taken"));
        }

        if name_change.is_some() || scope_change.is_some() {
            roles::update_role(conn, id, name_change, scope_change)
                .await
                .map_err(|e| {
                    if is_unique_violation(&e) {
                        ApiError::Conflict("name_taken")
                    } else {
                        ApiError::Db(e)
                    }
                })?;
        }
        if let Some(caps) = &caps_change {
            roles::replace_caps(conn, id, caps).await?;
        }
        guard_last_admin(conn, admins_before).await?;

        let after = roles::get_role(conn, id)
            .await?
            .ok_or(ApiError::Internal("updated role not readable"))?;
        if snapshot(&before) != snapshot(&after) {
            record(
                conn,
                AuditEntry {
                    actor: Some(p.user_id),
                    preview_of: p.preview_of,
                    action: "role.updated",
                    target_type: "role",
                    target_id: Some(id.as_uuid()),
                    data: json!({ "before": snapshot(&before), "after": snapshot(&after) }),
                    at: now,
                },
            )
            .await?;
        }
        Ok::<_, ApiError>(RoleView::from(&after))
    })
    .await?;
    Ok(Json(view).into_response())
}

#[utoipa::path(
    delete, path = "/api/admin/roles/{id}", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    responses((status = 204), (status = 404), (status = 422))
)]
async fn remove(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    require_roles_manage(&p)?;
    let id = parse_role_id(&raw)?;
    let now = state.clock.now();

    with_user(&state.db, p.user_id, async |conn| {
        roles::lock_admin_set(conn).await?;
        let admins_before = roles::count_effective_admins(conn, None).await?;
        let before = roles::get_role(conn, id).await?.ok_or(ApiError::NotFound)?;
        if before.is_builtin {
            return Err(unprocessable("builtin_role_not_deletable"));
        }
        if before.references > 0 {
            return Err(unprocessable("role_in_use"));
        }
        let deleted = roles::delete_role(conn, id).await.map_err(|e| {
            // A reference the Admin's RLS view cannot count still blocks the delete.
            if is_fk_violation(&e) {
                unprocessable("role_in_use")
            } else {
                ApiError::Db(e)
            }
        })?;
        if !deleted {
            return Err(ApiError::NotFound);
        }
        guard_last_admin(conn, admins_before).await?;
        record(
            conn,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "role.deleted",
                target_type: "role",
                target_id: Some(id.as_uuid()),
                data: json!({ "side": side_name(before.side), "before": snapshot(&before) }),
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
    paths(capabilities, list, create, update, remove),
    components(schemas(
        CapEntry,
        CapGroup,
        CapabilitiesResponse,
        RoleView,
        SideIn,
        ScopeIn,
        CreateBody,
        UpdateBody
    ))
)]
pub struct Doc;
