//! `GET /api/me`: who the caller is and what they can do, as capability keys only (the UI
//! never needs role names).

use std::collections::BTreeMap;

use axum::{Json, Router, extract::State, routing::get};
use db::tx::with_user;
use domain::can::can;
use domain::capability::{Cap, CapSet};
use domain::ids::{ProjectId, UserId};
use domain::principal::{Principal, Side};
use serde::Serialize;
use strum::IntoEnumIterator;

use crate::{AppState, error::ApiError, extract::Authed, preview_guard::SessionCtx};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/me", get(me))
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct PreviewInfo {
    /// The real Admin behind this preview session.
    pub admin_user_id: UserId,
    /// Set when the Admin previews a role rather than a person: the role's name.
    pub role_name: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct MeResponse {
    pub user_id: UserId,
    pub display_name: String,
    pub side: &'static str,
    /// Dotted capability keys of the studio role; always empty for client users.
    pub studio_caps: Vec<String>,
    /// Dotted capability keys held on each project the caller is an active member of.
    pub project_caps: BTreeMap<ProjectId, Vec<String>>,
    /// Sales capability keys the caller holds through either grant (sales CRM); empty when none.
    pub sales_caps: Vec<String>,
    pub preview_of: Option<PreviewInfo>,
    /// Freelancers: the last day (IST) they can sign in and work. Absent for everyone else.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_ends_on: Option<chrono::NaiveDate>,
    /// Browser calling is on for the caller (the server is set up and their calling is switched
    /// on): only then may the web ask `/api/sales/calling/config`.
    pub calling_on: bool,
}

fn keys(caps: &CapSet) -> Vec<String> {
    let mut keys: Vec<String> = caps.iter().map(|c| c.key().to_string()).collect();
    keys.sort();
    keys
}

pub fn build_me(p: &Principal, display_name: String) -> MeResponse {
    MeResponse {
        user_id: p.user_id,
        display_name,
        side: match p.side {
            Side::Studio => "studio",
            Side::Client => "client",
        },
        studio_caps: p
            .studio_role
            .as_ref()
            .map(|r| keys(&r.caps))
            .unwrap_or_default(),
        project_caps: p
            .memberships
            .iter()
            .map(|(id, grant)| (*id, keys(&grant.caps)))
            .collect(),
        sales_caps: {
            let mut keys: Vec<String> = Cap::iter()
                .filter(|c| c.is_sales() && can(p, *c, None))
                .map(|c| c.key().to_string())
                .collect();
            keys.sort();
            keys
        },
        preview_of: p.preview_of.map(|admin_user_id| PreviewInfo {
            admin_user_id,
            role_name: None,
        }),
        access_ends_on: None,
        calling_on: false,
    }
}

#[utoipa::path(
    get, path = "/api/me", tag = "session",
    security(("session" = [])),
    responses((status = 200, body = MeResponse), (status = 401, description = "signed_out"))
)]
async fn me(
    State(state): State<AppState>,
    Authed(p): Authed,
    session: Option<axum::Extension<SessionCtx>>,
) -> Result<Json<MeResponse>, ApiError> {
    let (name, access_ends_on) = with_user(&state.db, p.user_id, async |c| {
        let name = db::users::display_name(c, p.user_id).await?;
        let ends = match p.side {
            Side::Studio => db::users::access_ends_on(c, p.user_id).await?,
            Side::Client => None,
        };
        Ok::<_, sqlx::Error>((name, ends))
    })
    .await?;
    let mut me = build_me(&p, name.ok_or(ApiError::SignedOut)?);
    me.access_ends_on = access_ends_on;
    me.calling_on = crate::routes::sales::calls::calling_on(&state, &p).await?;
    // A role preview names the role (the person shown is the Admin themself).
    if let (Some(info), Some(role)) = (
        me.preview_of.as_mut(),
        session.and_then(|s| s.0.0.preview_role),
    ) {
        info.role_name = with_user(&state.db, p.user_id, async |c| {
            db::roles::get_role(&mut *c, role).await
        })
        .await?
        .map(|r| r.name);
    }
    Ok(Json(me))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(me), components(schemas(MeResponse, PreviewInfo)))]
pub struct Doc;
