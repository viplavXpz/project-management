//! `GET /api/me`: who the caller is and what they can do, as capability keys (the UI decides by
//! them, never by a role's name). `role_name` is the person's own role, for the account button
//! only (UI redesign, ruling R6).
//!
//! `GET /api/me/nav-counts`: the sidebar's counts (UI redesign A1). A count is there only when the
//! person has the sidebar item, and each is read by the function the item's page reads its own
//! number with, in one read-only transaction of the caller's own: Home's "needs you"
//! (`db::studio_home::load`), My work's list (`my_work::load`), Today's "N of M called"
//! (`db::sales::day::today::progress`), the Inbox's waiting count (`inbox::count`, usual view)
//! and the Parked list (`db::sales::day::retry::parked_count`). One failing read fails the
//! request, as for every other page read; the web then shows no counts.

use std::collections::BTreeMap;

use axum::{Json, Router, extract::State, routing::get};
use db::tx::{with_user, with_user_read_only};
use domain::can::can;
use domain::capability::{Cap, CapSet};
use domain::ids::{ProjectId, UserId};
use domain::principal::{Principal, Side};
use domain::sales::market::Market;
use serde::Serialize;
use strum::IntoEnumIterator;

use crate::{AppState, error::ApiError, extract::Authed, preview_guard::SessionCtx};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/me", get(me))
        .route("/api/me/nav-counts", get(nav_counts))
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
    /// The markets whose leads the caller takes (`india`, `international`): both for someone who
    /// sees everyone's, a rep's own one. Absent when there is none.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sales_markets: Vec<String>,
    pub preview_of: Option<PreviewInfo>,
    /// Freelancers: the last day (IST) they can sign in and work. Absent for everyone else.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_ends_on: Option<chrono::NaiveDate>,
    /// Browser calling is on for the caller (the server is set up and their calling is switched
    /// on): only then may the web ask `/api/sales/calling/config`.
    pub calling_on: bool,
    /// The name of the person's own role (one role each since migration 0089), for the account
    /// button; in a role preview, the previewed role's. `null` for a client (a role per project).
    pub role_name: Option<String>,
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
        sales_markets: Vec::new(),
        preview_of: p.preview_of.map(|admin_user_id| PreviewInfo {
            admin_user_id,
            role_name: None,
        }),
        access_ends_on: None,
        calling_on: false,
        role_name: None,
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
    // A role preview's principal holds the previewed role (`extract::principal_for_session`).
    let role = match p.side {
        Side::Studio => p
            .studio_role
            .as_ref()
            .or(p.sales_role.as_ref())
            .map(|r| r.role_id),
        Side::Client => None,
    };
    // As `app.sales_takes_market`: everyone's means every market, else the rep's own.
    let sees_all = can(&p, Cap::SalesSeeAll, None);
    let own_market = !sees_all && can(&p, Cap::SalesUse, None);
    let (name, access_ends_on, role_name, market) = with_user(&state.db, p.user_id, async |c| {
        let name = db::users::display_name(c, p.user_id).await?;
        let ends = match p.side {
            Side::Studio => db::users::access_ends_on(c, p.user_id).await?,
            Side::Client => None,
        };
        let role_name = match role {
            Some(id) => db::roles::name_of(c, id).await?,
            None => None,
        };
        let market = if own_market {
            db::sales::markets::rep_market(c, p.user_id).await?
        } else {
            None
        };
        Ok::<_, sqlx::Error>((name, ends, role_name, market))
    })
    .await?;
    let mut me = build_me(&p, name.ok_or(ApiError::SignedOut)?);
    me.access_ends_on = access_ends_on;
    me.role_name = role_name;
    let markets = if sees_all {
        Market::ALL.to_vec()
    } else {
        market.into_iter().collect()
    };
    me.sales_markets = markets.iter().map(|m| m.as_str().to_string()).collect();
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

/// Today's progress in the sidebar: "18/50".
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct TodayCount {
    /// Counted calls the caller made in their day (Today's `dials_today`), the same number as the meter.
    pub called: i64,
    /// The caller's day target (Today's `target`).
    pub target: u32,
    /// Follow-ups due now on the caller's Today (the `due` section and timed call-backs whose
    /// time has come). The menu shows a number only when this is above 0 (rule 9, 13 Dec 2026).
    pub due: i64,
}

/// The sidebar's counts. A field is present only when the person has that sidebar item.
#[derive(Debug, Default, Serialize, utoipa::ToSchema)]
pub struct NavCounts {
    /// Home: the things that need the person (`GET /api/home/studio`'s `needs_you`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home: Option<i64>,
    /// My work: everything the page lists (`GET /api/me/work`: items, fixes, checks, drafts).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub my_work: Option<i64>,
    /// Today: called of target (`GET /api/sales/today`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub today: Option<TodayCount>,
    /// Inbox: rows waiting for a reply, the usual view (`GET /api/sales/inbox/count`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inbox: Option<i64>,
    /// Parked: leads waiting (the length of `GET /api/sales/parked`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parked: Option<i64>,
}

/// The person lands on Home: mirrors `landing(me) === 'home'` in web/src/lib/nav.ts, with
/// `adminAccess` and `firstAdminPage` of web/src/lib/admin/access.ts (a studio person who may
/// create projects, see the whole schedule, or open a Settings page: people, roles, clients,
/// calendar, health, audit). Keep the two in step.
fn lands_home(p: &Principal) -> bool {
    p.side == Side::Studio
        && p.studio_role.as_ref().is_some_and(|r| {
            [
                Cap::ProjectCreate,
                Cap::ScheduleViewAll,
                Cap::UsersManage,
                Cap::RolesManage,
                Cap::SettingsManage,
                Cap::AuditView,
            ]
            .into_iter()
            .any(|c| r.caps.contains(c))
        })
}

/// The person lands on My work: mirrors `landing(me) === 'work'` in web/src/lib/nav.ts (studio,
/// not Home, and not a sales-only person).
fn lands_on_my_work(p: &Principal) -> bool {
    let no_studio_caps = p.studio_role.as_ref().is_none_or(|r| r.caps.is_empty());
    p.side == Side::Studio && !lands_home(p) && !(no_studio_caps && can(p, Cap::SalesUse, None))
}

#[utoipa::path(
    get, path = "/api/me/nav-counts", tag = "session",
    security(("session" = [])),
    responses((status = 200, body = NavCounts), (status = 401, description = "signed_out"))
)]
async fn nav_counts(
    State(state): State<AppState>,
    Authed(p): Authed,
) -> Result<Json<NavCounts>, ApiError> {
    if p.side != Side::Studio {
        return Ok(Json(NavCounts::default()));
    }
    let now = state.clock.now();
    let home = lands_home(&p);
    // My work's menu rule (`mainLinks` in web/src/lib/nav.ts): always for someone who lands on
    // it; on Home, with `work.status_own` or work assigned now (`hasWork` of the layout).
    let work_menu = home || lands_on_my_work(&p);
    let status_own = p
        .studio_role
        .as_ref()
        .is_some_and(|r| r.caps.contains(Cap::WorkStatusOwn));
    let sales = can(&p, Cap::SalesUse, None);
    let parked = sales && can(&p, Cap::SalesAssign, None);
    let counts = with_user_read_only(&state.db, p.user_id, async |c| {
        let mut n = NavCounts::default();
        if work_menu {
            let work = crate::routes::my_work::load(c, &p, now).await?;
            if !home || status_own || work.has_work() {
                n.my_work = Some(work.total());
            }
        }
        if sales {
            let day = db::sales::day::today::progress(c, p.studio_id, p.user_id, now).await?;
            let due = db::sales::day::today::due_now(c, p.studio_id, p.user_id, &day, now).await?;
            n.today = Some(TodayCount {
                called: day.dials_today,
                target: day.rep_day.target,
                due,
            });
            n.inbox = Some(
                db::sales::chat::inbox::count(c, domain::sales::chat::InboxFilter::Usual).await?,
            );
        }
        if parked {
            n.parked = Some(db::sales::day::retry::parked_count(c).await?);
        }
        if home {
            // Last: the home's own statement timeout then holds for its read alone.
            crate::routes::client_progress::read_timeout(c).await?;
            let h = db::studio_home::load(c, &p, None, now).await?;
            n.home = Some(i64::try_from(h.needs_you.len()).unwrap_or(i64::MAX));
        }
        Ok::<_, ApiError>(n)
    })
    .await?;
    Ok(Json(counts))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(me, nav_counts),
    components(schemas(MeResponse, PreviewInfo, NavCounts, TodayCount))
)]
pub struct Doc;
