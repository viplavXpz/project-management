//! User administration (both need `users.manage`, a studio-global capability).
//!
//! - `GET /api/admin/users`: every user of the studio (an Admin-only view: client-side callers
//!   never reach it).
//! - `PATCH /api/admin/users/{id} {role_id?, status?, access_ends_on?}`.
//!
//! Rules:
//! - Anything the caller may not do is the uniform `404`; the capability is checked in code
//!   first, forced RLS is the second lock (another studio's user is simply not found).
//! - `role_id` is for studio-side users only (a client user's roles live on project
//!   memberships): a client user is `422 side_mismatch`, as is a role of the wrong side. A
//!   freelancer cannot hold a role that reaches every project
//!   (`freelancer_requires_assigned_scope`), nor a sales role (`role_not_allowed_for_freelancer`).
//! - One role per person (migration 0089): `role_id` may be a studio role or a sales role (Sales
//!   rep, Sales lead). Studio -> sales takes the studio role away with what hung off it (as a
//!   deactivation does: assignments, places on assigned projects) and writes the sales grant;
//!   sales -> studio takes the grant away (and queues the Google "forget" job) and writes the
//!   membership. Giving a sales role also needs every capability of it (`role_exceeds_actor`).
//!   Nobody changes their own studio role for a sales role (`own_role_to_sales`: the change
//!   takes the rights that write it; another Admin makes it).
//! - A role change that would leave the person owning open sales leads they can no longer hold
//!   is `422 move_leads_first` (move them on Sales > Team first). Someone who owns open leads
//!   and becomes Admin takes leads (Sales settings > Team) with it.
//! - `status` is `deactivated` (through `db::users::deactivate`, which also ends the user's
//!   sessions) or `active` (reactivation, only for users who were active before:
//!   `never_accepted` otherwise).
//! - `access_ends_on` is for freelancers only and must be today (IST) or later
//!   (`access_end_invalid`).
//! - A change that would leave no active Admin is `422 last_admin`: the lock, the change and the
//!   re-check share one transaction, so two concurrent downgrades cannot both succeed.
//! - Each change is audited in the same transaction: `user.role_changed`,
//!   `user.deactivated`, `user.reactivated`, `user.access_end_changed`.
//! - A role change or a new access end date also ends the user's sessions (review S-12), so it
//!   applies from a fresh sign-in.
//! - Deactivating someone removes their milestone and task assignments (review F-11). A client
//!   user who is the last one able to confirm a sent plan or decide a pending date change may
//!   still be deactivated (Plan 3B D8): the studio records the client's decision instead. The
//!   list says so beforehand: `projects_left_without_decider` names the projects that would be
//!   left with nobody at the client able to act (gate C-1), so the screen can warn before a
//!   deactivation, a withdrawn invitation or a deleted invitee; and each of those answers with
//!   `notices: [{code: "no_client_confirmer", projects: [names]}]` when it did leave some.
//! - Every row says `access_ended` for a freelancer whose end date has passed.
//! - `POST /api/admin/users/{id}/make-staff {role_id}`: a freelancer becomes a staff member (Part
//!   A of the one-company plan): the freelancer marks go, the role is given, a pending studio
//!   invitation for their email lets them link Google at the first staff sign-in, their sessions
//!   end. `422 not_a_freelancer`, `email_required`, `unknown_role`, `role_exceeds_actor`; `404`.
//! - `POST /api/admin/users/{id}/make-freelancer {role_id, access_ends_on}`: the other way.
//!   `422 already_a_freelancer`, `role_not_allowed_for_freelancer`,
//!   `freelancer_requires_assigned_scope`, `end_date_required`, `access_end_invalid`,
//!   `move_leads_first`, `own_role`; `404`.
//! - `DELETE /api/admin/users/{id}` deletes an invitee who never got in (`422 has_signed_in`
//!   for anyone else), audited `user.deleted` (review S-8, P3-11): `200 {notices}`. An invited
//!   client lead a project still waits on may go too (Plan 3B D8; the list's
//!   `projects_left_without_decider` warns, the answer's `notices` says what happened).

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    response::{IntoResponse, Response},
    routing::get,
};
use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};
use db::audit::{AuditEntry, record};
use db::roles;
use db::roles::RoleArea;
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
        .route(
            "/api/admin/users/{id}",
            axum::routing::patch(update).delete(delete_invitee),
        )
        .route(
            "/api/admin/users/{id}/make-staff",
            axum::routing::post(make_staff),
        )
        .route(
            "/api/admin/users/{id}/make-freelancer",
            axum::routing::post(make_freelancer),
        )
        .route("/api/admin/users/{id}/leads", get(leads))
}

/// A running project someone leads (UX 12.3).
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct LedProject {
    pub id: Uuid,
    pub name: String,
}

#[utoipa::path(
    get, path = "/api/admin/users/{id}/leads", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    responses((status = 200, body = Vec<LedProject>), (status = 404))
)]
async fn leads(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<Vec<LedProject>>, ApiError> {
    require_users_manage(&p)?;
    let target = UserId(raw.parse::<Uuid>().map_err(|_| ApiError::NotFound)?);
    let rows = db::tx::with_user_read_only(&state.db, p.user_id, async |c| {
        db::project_people::led_by(c, target).await
    })
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, name)| LedProject {
                id: id.as_uuid(),
                name,
            })
            .collect(),
    ))
}

#[utoipa::path(
    delete, path = "/api/admin/users/{id}", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    responses((status = 200, body = PeopleChangeResult), (status = 404), (status = 422, description = "has_signed_in, role_exceeds_actor"))
)]
/// Delete someone who was invited but never got in (review S-8): for example an address a
/// client lead invited by mistake, which would otherwise block inviting that person properly.
/// Anyone who ever signed in or accepted an invitation is `422 has_signed_in` (deactivate them
/// instead). Audited as `user.deleted`.
async fn delete_invitee(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    require_users_manage(&p)?;
    let target = UserId(raw.parse::<Uuid>().map_err(|_| ApiError::NotFound)?);
    let now = state.clock.now();
    let notices = with_user(&state.db, p.user_id, async |conn| {
        let before = users::get_admin(conn, target)
            .await?
            .ok_or(ApiError::NotFound)?;
        if let Some(role) = before.role_id
            && let Some(role) = roles::get_role(conn, role).await?
            && !crate::scope::role_within_actor(&p, &role)
        {
            return Err(unprocessable("role_exceeds_actor"));
        }
        if before.status != AccountStatus::Invited || users::ever_active(conn, target).await? {
            return Err(unprocessable("has_signed_in"));
        }
        // What the deletion leaves behind, while the invitee is still there (under the
        // projects' locks, taken first like every change of who is on a project).
        db::project_people::projects_left_without_decider(conn, target, now).await?;
        let notices = decider_notices(conn, target, None, now).await?;
        // Written first: the row it describes is gone afterwards.
        record(
            conn,
            AuditEntry {
                actor: Some(p.user_id),
                preview_of: p.preview_of,
                action: "user.deleted",
                target_type: "user",
                target_id: Some(target.as_uuid()),
                data: json!({
                    "display_name": before.display_name,
                    "side": AdminUserView::from(&before).side,
                    "reason": "never_accepted",
                }),
                at: now,
            },
        )
        .await?;
        match users::delete_invitee_checked(conn, target, now).await? {
            users::InviteeDeletion::Deleted => {}
            users::InviteeDeletion::NotDeletable => return Err(unprocessable("has_signed_in")),
        }
        Ok::<_, ApiError>(notices)
    })
    .await?;
    Ok(Json(PeopleChangeResult { notices }).into_response())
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
    /// Studio-side users only: their one role, a studio role or a sales role.
    #[serde(skip_serializing_if = "Option::is_none")]
    role_id: Option<Uuid>,
    /// Studio-side users only: a client user's roles are per project.
    #[serde(skip_serializing_if = "Option::is_none")]
    role_name: Option<String>,
    /// Where the role is held: `studio` (a studio role) or `sales` (a sales role: the person uses
    /// Sales and nothing of the studio).
    #[serde(skip_serializing_if = "Option::is_none")]
    role_area: Option<&'static str>,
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
    /// A freelancer whose access end date has passed (studio-local date): they cannot sign
    /// in, be assigned work or be previewed.
    access_ended: bool,
    /// Client users only: the projects (by name) where they are the last one at the client
    /// able to act on what waits (a sent plan, a pending date change). Deactivating them,
    /// withdrawing their invitation or deleting them leaves those projects to the studio's
    /// recording (Plan 3B D8): the screen warns first (gate C-1). Absent when none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    projects_left_without_decider: Vec<String>,
    /// After a change only: what it left behind (`no_client_confirmer` with the projects).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notices: Vec<PeopleNotice>,
}

/// Information a people change answers with, never a refusal (Plan 3B D8, gate C-1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, utoipa::ToSchema)]
pub struct PeopleNotice {
    /// `no_client_confirmer`: nobody at the client can act on what waits on these projects
    /// any more; the studio records the client's decisions there.
    pub code: &'static str,
    /// Project names.
    pub projects: Vec<String>,
}

/// The answer of a people change that has nothing else to say.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PeopleChangeResult {
    pub notices: Vec<PeopleNotice>,
}

/// The `no_client_confirmer` notice for a change that takes `user` away (from every project,
/// or from `project`), computed before the change: the projects where they are the last one
/// at the client able to act on what waits.
pub async fn decider_notices(
    conn: &mut sqlx::PgConnection,
    user: UserId,
    project: Option<domain::ids::ProjectId>,
    now: DateTime<Utc>,
) -> Result<Vec<PeopleNotice>, sqlx::Error> {
    let projects: Vec<String> = db::project_people::last_deciders(conn, project, now)
        .await?
        .into_iter()
        .filter(|l| l.user == user)
        .map(|l| l.project_name)
        .collect();
    Ok(if projects.is_empty() {
        Vec::new()
    } else {
        vec![PeopleNotice {
            code: "no_client_confirmer",
            projects,
        }]
    })
}

impl AdminUserView {
    fn at(u: &AdminUserRow, today: NaiveDate) -> Self {
        let mut v = Self::from(u);
        v.access_ended = u.is_freelancer && u.access_ends_on.is_some_and(|d| d < today);
        v
    }
}

impl From<&AdminUserRow> for AdminUserView {
    fn from(u: &AdminUserRow) -> Self {
        Self {
            access_ended: false,
            projects_left_without_decider: Vec::new(),
            notices: Vec::new(),
            id: u.id.as_uuid(),
            display_name: u.display_name.clone(),
            side: match u.side {
                Side::Studio => "studio",
                Side::Client => "client",
            },
            role_id: u.role_id.map(|r| r.as_uuid()),
            role_name: u.role_name.clone(),
            role_area: u.role_area.map(roles::RoleArea::as_str),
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
    let now = state.clock.now();
    let today = now.with_timezone(&studio_tz()).date_naive();
    let (rows, failed, last) = with_user(&state.db, p.user_id, async |c| {
        let rows = users::list_admin(&mut *c).await?;
        let pending: Vec<_> = rows
            .iter()
            .filter_map(|u| u.pending_invitation_id)
            .collect();
        let failed = db::deliveries::failed_invitations(&mut *c, &pending).await?;
        let last = db::project_people::last_deciders(&mut *c, None, now).await?;
        Ok::<_, sqlx::Error>((rows, failed, last))
    })
    .await?;
    let out: Vec<AdminUserView> = rows
        .iter()
        .map(|u| AdminUserView {
            invitation_delivery_failed: u
                .pending_invitation_id
                .is_some_and(|i| failed.contains(&i)),
            projects_left_without_decider: last
                .iter()
                .filter(|l| l.user == u.id)
                .map(|l| l.project_name.clone())
                .collect(),
            ..AdminUserView::at(u, today)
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
    /// A date; `null` is refused (`end_date_required`): a freelancer's access always has an end.
    #[serde(default, deserialize_with = "crate::routes::milestones::present")]
    #[schema(value_type = Option<NaiveDate>)]
    access_ends_on: Option<Option<NaiveDate>>,
}

#[allow(clippy::too_many_lines)]
#[utoipa::path(
    patch, path = "/api/admin/users/{id}", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    request_body = UpdateBody,
    responses((status = 200, body = AdminUserView), (status = 404), (status = 409), (status = 422, description = "side_mismatch, unknown_role, role_exceeds_actor, freelancer_requires_assigned_scope, role_not_allowed_for_freelancer, move_leads_first, own_role_to_sales, last_admin, access_end_invalid, never_accepted, person_erased, end_date_required"))
)]
async fn update(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<UpdateBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    require_users_manage(&p)?;
    let target = UserId(raw.parse::<Uuid>().map_err(|_| ApiError::NotFound)?);
    let Json(body) = body.map_err(ApiError::bad_json)?;
    if matches!(body.access_ends_on, Some(None)) {
        return Err(ApiError::Unprocessable("end_date_required"));
    }
    let ends_on_in: Option<NaiveDate> = body.access_ends_on.flatten();
    if body.role_id.is_none() && body.status.is_none() && ends_on_in.is_none() {
        return Err(ApiError::InvalidRequest);
    }
    crate::scope::check_dates(&[ends_on_in])?;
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
                // Freelancers are never in sales (they sign in with a code, not Google).
                if before.is_freelancer && role.area == RoleArea::Sales {
                    return Err(unprocessable("role_not_allowed_for_freelancer"));
                }
                if before.is_freelancer && role.scope != Some(ProjectScope::Assigned) {
                    return Err(unprocessable("freelancer_requires_assigned_scope"));
                }
                if before.is_freelancer && !crate::scope::role_fits_freelancer(&role) {
                    return Err(unprocessable("role_not_allowed_for_freelancer"));
                }
                // The rule of giving a sales role (the sales grants' policies): every capability
                // of it held by the giver.
                if role.area == RoleArea::Sales
                    && !db::invitations::may_give_sales_role(conn, role.id).await?
                {
                    return Err(unprocessable("role_exceeds_actor"));
                }
                if role.area == RoleArea::Sales && before.role_area == Some(RoleArea::Studio) {
                    // Leaving the studio side: they stop counting as an Admin at once.
                    if admins_before > 0
                        && roles::count_effective_admins(conn, Some(target)).await? == 0
                    {
                        return Err(unprocessable("last_admin"));
                    }
                    // The change takes the very rights that write it: another Admin makes it.
                    if target == p.user_id {
                        return Err(unprocessable("own_role_to_sales"));
                    }
                }
                Some(role)
            }
        };
        if let Some(ends_on) = ends_on_in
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
        // Plan 8 H5: an erased person has no name or contact left and never comes back.
        if body.status == Some(StatusIn::Active) && before.status != AccountStatus::Active {
            let erased: bool =
                sqlx::query_scalar("select erased_at is not null from app.users where id = $1")
                    .bind(target.as_uuid())
                    .fetch_one(&mut *conn)
                    .await?;
            if erased {
                return Err(unprocessable("person_erased"));
            }
        }

        // Apply.
        if let Some(role) = new_role
            && before.role_id != Some(role.id)
        {
            let old = match before.role_id {
                Some(id) => roles::get_role(conn, id).await?,
                None => None,
            };
            let left_sales = match users::set_role(conn, target, role.id, role.area, now).await? {
                users::RoleSwap::NotFound => return Err(ApiError::NotFound),
                users::RoleSwap::Changed { left_sales } => left_sales,
            };
            // Someone with open leads who becomes Admin takes leads with them (as the 0089
            // migration did for the Admins who sold), and keeps their Google connection.
            let takes_leads = role.builtin_key.as_deref() == Some("admin")
                && db::sales::access::strands_leads(conn, target).await?;
            if takes_leads {
                db::sales::day::team::set_takes_leads(conn, p.user_id, target.as_uuid(), true, now)
                    .await?;
            }
            // Out of sales: their mailbox consent was for sales work.
            if left_sales && !takes_leads {
                users::forget_google(conn, target, now).await?;
            }
            if db::sales::access::strands_leads(conn, target).await? {
                return Err(unprocessable("move_leads_first"));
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
        if let Some(ends_on) = ends_on_in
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
        // A client person may go even when they are the last one able to confirm a sent plan
        // or decide a pending date change (Plan 3B D8): the studio records the decision. Their
        // projects are still locked first, like every change of who is on a project (S3-3).
        let notices = if deactivating && before.side == Side::Client {
            db::project_people::projects_left_without_decider(conn, target, now).await?;
            decider_notices(conn, target, None, now).await?
        } else {
            Vec::new()
        };
        // A changed role or access end applies from a fresh sign-in (review S-12).
        let role_changed = body.role_id.is_some_and(|r| before.role_id != Some(r));
        let end_changed = ends_on_in.is_some_and(|d| before.access_ends_on != Some(d));
        // (Not the actor's own session: the person making the change stays signed in.)
        if (role_changed || end_changed) && !deactivating && target != p.user_id {
            db::sessions::revoke_for_user(&mut *conn, target).await?;
        }
        let mut after = users::get_admin(conn, target)
            .await?
            .ok_or(ApiError::Internal("updated user not readable"))?;
        if deactivating {
            // Writes its own `user.deactivated` audit entry, ends the user's sessions and
            // removes their assignments.
            // `false`: the database refused it, because this same request took `users.manage`
            // from the actor (FX1, DATA-2). Roll everything back rather than claim success.
            if !users::deactivate(conn, target, now).await? {
                return Err(unprocessable("change_role_and_status_separately"));
            }
            after.status = AccountStatus::Deactivated;
        }
        Ok::<_, ApiError>(AdminUserView {
            notices,
            ..AdminUserView::at(&after, today)
        })
    })
    .await?;
    Ok(Json(view).into_response())
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MakeStaffBody {
    pub role_id: RoleId,
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MakeFreelancerBody {
    pub role_id: RoleId,
    /// Required: the last day they can sign in (today, IST, or later).
    pub access_ends_on: Option<NaiveDate>,
    /// UX 12.3: who takes over the projects the person leads (`GET …/leads`): freelancers do not
    /// run projects. Required when they lead any (`422 leads_projects`).
    #[serde(default)]
    pub hand_over_to: Option<UserId>,
}

fn staff_change_fail(c: users::StaffChange) -> ApiError {
    match c {
        users::StaffChange::Done => ApiError::Internal("not a failure"),
        users::StaffChange::NotFound => ApiError::NotFound,
        users::StaffChange::NotAFreelancer => unprocessable("not_a_freelancer"),
        users::StaffChange::AlreadyAFreelancer => unprocessable("already_a_freelancer"),
        users::StaffChange::EmailRequired => unprocessable("email_required"),
        users::StaffChange::MoveLeadsFirst => unprocessable("move_leads_first"),
    }
}

/// The target's current role must be within the actor's own (as for a role change).
async fn target_within_actor(
    conn: &mut sqlx::PgConnection,
    p: &Principal,
    before: &AdminUserRow,
) -> Result<(), ApiError> {
    if let Some(current) = before.role_id
        && let Some(current) = roles::get_role(conn, current).await?
        && !crate::scope::role_within_actor(p, &current)
    {
        return Err(unprocessable("role_exceeds_actor"));
    }
    Ok(())
}

#[utoipa::path(
    post, path = "/api/admin/users/{id}/make-staff", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    request_body = MakeStaffBody,
    responses((status = 200, body = AdminUserView), (status = 404), (status = 422, description = "not_a_freelancer, email_required, unknown_role, role_exceeds_actor, side_mismatch"))
)]
async fn make_staff(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<MakeStaffBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    require_users_manage(&p)?;
    let target = UserId(raw.parse::<Uuid>().map_err(|_| ApiError::NotFound)?);
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    let today = now.with_timezone(&studio_tz()).date_naive();
    let view = with_user(&state.db, p.user_id, async |conn| {
        roles::lock_admin_set(conn).await?;
        let before = users::get_admin(conn, target)
            .await?
            .ok_or(ApiError::NotFound)?;
        if before.side != Side::Studio {
            return Err(ApiError::NotFound);
        }
        if !before.is_freelancer {
            return Err(unprocessable("not_a_freelancer"));
        }
        target_within_actor(conn, &p, &before).await?;
        let role = roles::get_role(conn, body.role_id)
            .await?
            .ok_or_else(|| unprocessable("unknown_role"))?;
        if role.side != Side::Studio {
            return Err(unprocessable("side_mismatch"));
        }
        if !crate::scope::role_within_actor(&p, &role) {
            return Err(unprocessable("role_exceeds_actor"));
        }
        if role.area == RoleArea::Sales
            && !db::invitations::may_give_sales_role(conn, role.id).await?
        {
            return Err(unprocessable("role_exceeds_actor"));
        }
        match users::make_staff(conn, p.user_id, target, role.id, role.area, now).await? {
            users::StaffChange::Done => {}
            other => return Err(staff_change_fail(other)),
        }
        let after = users::get_admin(conn, target)
            .await?
            .ok_or(ApiError::Internal("updated user not readable"))?;
        Ok::<_, ApiError>(AdminUserView::at(&after, today))
    })
    .await?;
    Ok(Json(view).into_response())
}

#[utoipa::path(
    post, path = "/api/admin/users/{id}/make-freelancer", tag = "admin",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Resource id")),
    request_body = MakeFreelancerBody,
    responses((status = 200, body = AdminUserView), (status = 404), (status = 422, description = "leads_projects, hand_over_not_eligible, already_a_freelancer, role_not_allowed_for_freelancer, freelancer_requires_assigned_scope, end_date_required, access_end_invalid, move_leads_first, own_role, unknown_role, role_exceeds_actor, last_admin"))
)]
async fn make_freelancer(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
    body: Result<Json<MakeFreelancerBody>, JsonRejection>,
) -> Result<Response, ApiError> {
    require_users_manage(&p)?;
    let target = UserId(raw.parse::<Uuid>().map_err(|_| ApiError::NotFound)?);
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let Some(ends_on) = body.access_ends_on else {
        return Err(unprocessable("end_date_required"));
    };
    crate::scope::check_dates(&[Some(ends_on)])?;
    let now = state.clock.now();
    let today = now.with_timezone(&studio_tz()).date_naive();
    if ends_on < today {
        return Err(unprocessable("access_end_invalid"));
    }
    if target == p.user_id {
        return Err(unprocessable("own_role"));
    }
    let view = with_user(&state.db, p.user_id, async |conn| {
        roles::lock_admin_set(conn).await?;
        let admins_before = roles::count_effective_admins(conn, None).await?;
        let before = users::get_admin(conn, target)
            .await?
            .ok_or(ApiError::NotFound)?;
        if before.side != Side::Studio {
            return Err(ApiError::NotFound);
        }
        if before.is_freelancer {
            return Err(unprocessable("already_a_freelancer"));
        }
        target_within_actor(conn, &p, &before).await?;
        let role = roles::get_role(conn, body.role_id)
            .await?
            .ok_or_else(|| unprocessable("unknown_role"))?;
        if role.side != Side::Studio || role.area == RoleArea::Sales {
            return Err(unprocessable("role_not_allowed_for_freelancer"));
        }
        if role.scope != Some(ProjectScope::Assigned) {
            return Err(unprocessable("freelancer_requires_assigned_scope"));
        }
        if !crate::scope::role_fits_freelancer(&role) {
            return Err(unprocessable("role_not_allowed_for_freelancer"));
        }
        if !crate::scope::role_within_actor(&p, &role) {
            return Err(unprocessable("role_exceeds_actor"));
        }
        // UX 12.3: freelancers do not run projects: the ones this person leads go to someone
        // first, in the same transaction (the client's contact changes to them).
        let led = db::project_people::led_by(conn, target).await?;
        if !led.is_empty() {
            let Some(to) = body.hand_over_to.filter(|to| *to != target) else {
                return Err(unprocessable("leads_projects"));
            };
            for (project, _) in &led {
                match db::contact::set(conn, *project, Some(to), state.clock.as_ref(), |who| {
                    crate::routes::contact::may_be_contact(who, *project)
                })
                .await?
                {
                    db::contact::SetOutcome::Set { before } => {
                        record(
                            conn,
                            AuditEntry {
                                actor: Some(p.user_id),
                                preview_of: p.preview_of,
                                action: "project.contact_set",
                                target_type: "project",
                                target_id: Some(project.as_uuid()),
                                data: json!({
                                    "before": before.map(|b| b.as_uuid()),
                                    "after": to.as_uuid(),
                                    "reason": "made_freelancer",
                                }),
                                at: now,
                            },
                        )
                        .await?;
                    }
                    db::contact::SetOutcome::NotEligible => {
                        return Err(unprocessable("hand_over_not_eligible"));
                    }
                    db::contact::SetOutcome::NotFound => return Err(ApiError::NotFound),
                }
            }
        }
        match users::make_freelancer(conn, p.user_id, target, role.id, ends_on, now).await? {
            users::StaffChange::Done => {}
            other => return Err(staff_change_fail(other)),
        }
        if admins_before > 0 && roles::count_effective_admins(conn, None).await? == 0 {
            return Err(unprocessable("last_admin"));
        }
        let after = users::get_admin(conn, target)
            .await?
            .ok_or(ApiError::Internal("updated user not readable"))?;
        Ok::<_, ApiError>(AdminUserView::at(&after, today))
    })
    .await?;
    Ok(Json(view).into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, update, delete_invitee, make_staff, make_freelancer, leads),
    components(schemas(
        LedProject,
        AdminUserView,
        StatusIn,
        UpdateBody,
        PeopleNotice,
        PeopleChangeResult,
        MakeStaffBody,
        MakeFreelancerBody
    ))
)]
pub struct Doc;
