//! User administration (both need `users.manage`, a studio-global capability).
//!
//! - `GET /api/admin/users`: every user of the studio (an Admin-only view: client-side callers
//!   never reach it).
//! - `PATCH /api/admin/users/{id} {role_id?, status?, access_ends_on?}`.
//!
//! Rules:
//! - Anything the caller may not do is the uniform `404`; the capability is checked in code
//!   first, forced RLS is the second lock (another studio's user is simply not found).
//! - `role_id` is for studio users only (a client user's roles live on project memberships):
//!   a client user is `422 side_mismatch`, as is a role of the wrong side. A freelancer cannot
//!   hold a role that reaches every project (`freelancer_requires_assigned_scope`).
//! - `status` is `deactivated` (through `db::users::deactivate`, which also ends the user's
//!   sessions) or `active` (reactivation, only for users who were active before:
//!   `never_accepted` otherwise).
//! - `access_ends_on` is for freelancers only and must be today (IST) or later
//!   (`access_end_invalid`).
//! - A change that would leave no active Admin is `422 last_admin`: the lock, the change and the
//!   re-check share one transaction, so two concurrent downgrades cannot both succeed.
//! - Each change is audited in the same transaction: `user.role_changed`,
//!   `user.deactivated`, `user.reactivated`, `user.access_end_changed`.
//! - A role change takes effect on the user's next request (the principal is loaded fresh).

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use db::audit::{AuditEntry, record};
use db::roles;
use db::tx::with_user;
use db::users::{self, AccountStatus, AdminUserRow};
use domain::can::can;
use domain::capability::Cap;
use domain::clock::studio_tz;
use domain::ids::{RoleId, UserId};
use domain::principal::{Principal, ProjectScope, Side};
use serde::{Deserialize, Serialize};
use serde_json::json;
use uuid::Uuid;

use crate::{AppState, error::ApiError, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/admin/users", get(list))
        .route("/api/admin/users/{id}", axum::routing::patch(update))
}

fn unprocessable(code: &'static str) -> ApiError {
    ApiError::Unprocessable(code)
}

fn require_users_manage(p: &Principal) -> Result<(), ApiError> {
    if can(p, Cap::UsersManage, None) {
        Ok(())
    } else {
        Err(ApiError::NotFound)
    }
}

fn status_name(s: AccountStatus) -> &'static str {
    match s {
        AccountStatus::Invited => "invited",
        AccountStatus::Active => "active",
        AccountStatus::Deactivated => "deactivated",
    }
}

fn instant(t: DateTime<Utc>) -> String {
    t.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// One user for the Admin. Absent (not null) when it does not apply.
#[derive(Serialize, utoipa::ToSchema)]
struct AdminUserView {
    id: Uuid,
    display_name: String,
    side: &'static str,
    /// Studio users only.
    #[serde(skip_serializing_if = "Option::is_none")]
    role_id: Option<Uuid>,
    /// Studio users only: a client user's roles are per project.
    #[serde(skip_serializing_if = "Option::is_none")]
    role_name: Option<String>,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_active_at: Option<String>,
    is_freelancer: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    access_ends_on: Option<NaiveDate>,
    /// The newest invitation that is neither accepted nor revoked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pending_invitation_id: Option<Uuid>,
    /// The last delivery of the pending invitation failed (offer "Resend").
    invitation_delivery_failed: bool,
    /// How to tell two people with the same name apart.
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    phone: Option<String>,
}

impl From<&AdminUserRow> for AdminUserView {
    fn from(u: &AdminUserRow) -> Self {
        Self {
            id: u.id.as_uuid(),
            display_name: u.display_name.clone(),
            side: match u.side {
                Side::Studio => "studio",
                Side::Client => "client",
            },
            role_id: u.role_id.map(|r| r.as_uuid()),
            role_name: u.role_name.clone(),
            status: status_name(u.status),
            last_active_at: u.last_active_at.map(instant),
            is_freelancer: u.is_freelancer,
            access_ends_on: u.access_ends_on,
            pending_invitation_id: u.pending_invitation_id.map(|i| i.as_uuid()),
            invitation_delivery_failed: false,
            email: u.email.clone(),
            phone: u.phone.clone(),
        }
    }
}

#[utoipa::path(
    get, path = "/api/admin/users", tag = "admin",
    security(("session" = [])),
    responses((status = 200, body = Vec<AdminUserView>), (status = 404))
)]
async fn list(State(state): State<AppState>, Authed(p): Authed) -> Result<Response, ApiError> {
    require_users_manage(&p)?;
    let (rows, failed) = with_user(&state.db, p.user_id, async |c| {
        let rows = users::list_admin(&mut *c).await?;
        let pending: Vec<_> = rows
            .iter()
            .filter_map(|u| u.pending_invitation_id)
            .collect();
        let failed = db::deliveries::failed_invitations(&mut *c, &pending).await?;
        Ok::<_, sqlx::Error>((rows, failed))
    })
    .await?;
    let out: Vec<AdminUserView> = rows
        .iter()
        .map(|u| AdminUserView {
            invitation_delivery_failed: u
                .pending_invitation_id
                .is_some_and(|i| failed.contains(&i)),
            ..AdminUserView::from(u)
        })
        .collect();
    Ok(Json(out).into_response())
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, utoipa::ToSchema)]
#[serde(rename_all = "lowercase")]
enum StatusIn {
    Active,
    Deactivated,
}

#[derive(Deserialize, utoipa::ToSchema)]
#[schema(as = UserUpdateBody)]
#[serde(deny_unknown_fields)]
struct UpdateBody {
    role_id: Option<RoleId>,
    status: Option<StatusIn>,
    access_ends_on: Option<NaiveDate>,
}

#[allow(clippy::too_many_lines)]
#[utoipa::path(
    patch, path = "/api/admin/users/{id}", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    request_body = UpdateBody,
    responses((status = 200, body = AdminUserView), (status = 404), (status = 409), (status = 422))
)]
async fn update(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<UpdateBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    require_users_manage(&p)?;
    let target = UserId(raw.parse::<Uuid>().map_err(|_| ApiError::NotFound)?);
    let Ok(Json(body)) = body else {
        return Err(ApiError::InvalidRequest);
    };
    if body.role_id.is_none() && body.status.is_none() && body.access_ends_on.is_none() {
        return Err(ApiError::InvalidRequest);
    }
    crate::scope::check_dates(&[body.access_ends_on])?;
    let now = state.clock.now();
    let today = now.with_timezone(&studio_tz()).date_naive();

    let view = with_user(&state.db, p.user_id, async |conn| {
        roles::lock_admin_set(conn).await?;
        let admins_before = roles::count_effective_admins(conn, None).await?;
        let before = users::get_admin(conn, target)
            .await?
            .ok_or(ApiError::NotFound)?;
        let audit = |action: &'static str, data: serde_json::Value| AuditEntry {
            actor: Some(p.user_id),
            preview_of: p.preview_of,
            action,
            target_type: "user",
            target_id: Some(target.as_uuid()),
            data,
            at: now,
        };

        // Validate everything the request asks for before changing anything.
        // Nobody manages someone whose role holds more than their own, nor grants a role beyond
        // their own (review C-1): `users.manage` alone must never reach Admin.
        if target != p.user_id
            && let Some(current) = before.role_id
            && let Some(current) = roles::get_role(conn, current).await?
            && !crate::scope::role_within_actor(&p, &current)
        {
            return Err(unprocessable("role_exceeds_actor"));
        }
        let new_role = match body.role_id {
            None => None,
            Some(role_id) => {
                if before.side != Side::Studio {
                    return Err(unprocessable("side_mismatch"));
                }
                let role = roles::get_role(conn, role_id)
                    .await?
                    .ok_or_else(|| unprocessable("unknown_role"))?;
                if role.side != Side::Studio {
                    return Err(unprocessable("side_mismatch"));
                }
                if !crate::scope::role_within_actor(&p, &role) {
                    return Err(unprocessable("role_exceeds_actor"));
                }
                if before.is_freelancer && role.scope != Some(ProjectScope::Assigned) {
                    return Err(unprocessable("freelancer_requires_assigned_scope"));
                }
                Some(role)
            }
        };
        if let Some(ends_on) = body.access_ends_on
            && (!before.is_freelancer || ends_on < today)
        {
            return Err(unprocessable("access_end_invalid"));
        }
        if body.status == Some(StatusIn::Active)
            && before.status != AccountStatus::Active
            && (before.status == AccountStatus::Invited
                || !users::ever_active(conn, target).await?)
        {
            return Err(unprocessable("never_accepted"));
        }

        // Apply.
        if let Some(role) = new_role
            && before.role_id != Some(role.id)
        {
            let old = match before.role_id {
                Some(id) => roles::get_role(conn, id).await?,
                None => None,
            };
            if !users::set_studio_role(conn, target, role.id).await? {
                return Err(ApiError::NotFound);
            }
            record(
                conn,
                audit(
                    "user.role_changed",
                    json!({
                        "before": {
                            "role_id": old.as_ref().map(|r| r.id.as_uuid()),
                            "role_name": old.as_ref().map(|r| r.name.clone()),
                            "caps": old.as_ref().map(|r| r.caps.clone()),
                        },
                        "after": {
                            "role_id": role.id.as_uuid(),
                            "role_name": role.name,
                            "caps": role.caps,
                        },
                    }),
                ),
            )
            .await?;
        }
        if let Some(ends_on) = body.access_ends_on
            && before.access_ends_on != Some(ends_on)
        {
            if !users::set_access_end(conn, target, ends_on).await? {
                return Err(ApiError::NotFound);
            }
            record(
                conn,
                audit(
                    "user.access_end_changed",
                    json!({
                        "before": { "access_ends_on": before.access_ends_on },
                        "after": { "access_ends_on": ends_on },
                    }),
                ),
            )
            .await?;
        }
        if body.status == Some(StatusIn::Active) && before.status == AccountStatus::Deactivated {
            users::reactivate(conn, target).await?;
            record(
                conn,
                audit(
                    "user.reactivated",
                    json!({
                        "before": { "status": "deactivated" },
                        "after": { "status": "active" },
                    }),
                ),
            )
            .await?;
        }

        // The last-admin rule, checked before a deactivation is applied: an Admin who
        // deactivates themselves loses their own view of the studio (RLS) the moment the
        // status changes, so the deactivation itself is the very last write.
        let deactivating = body.status == Some(StatusIn::Deactivated)
            && before.status != AccountStatus::Deactivated;
        let remaining = roles::count_effective_admins(conn, deactivating.then_some(target)).await?;
        if admins_before > 0 && remaining == 0 {
            return Err(unprocessable("last_admin"));
        }
        let mut after = users::get_admin(conn, target)
            .await?
            .ok_or(ApiError::Internal("updated user not readable"))?;
        if deactivating {
            // Writes its own `user.deactivated` audit entry and ends the user's sessions.
            users::deactivate(conn, target, now).await?;
            after.status = AccountStatus::Deactivated;
        }
        Ok::<_, ApiError>(AdminUserView::from(&after))
    })
    .await?;
    Ok(Json(view).into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, update),
    components(schemas(AdminUserView, StatusIn, UpdateBody))
)]
pub struct Doc;
