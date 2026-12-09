//! The Admin audit viewer (Plan 8, H2), `audit.view` only.
//!
//! `GET /api/admin/audit?from&to&actor&project&group=a,b&recorded=1&source&before=<at>,<id>`
//!
//! * `from` / `to` are IST days, inclusive (default: the last 30 days); at most one year per
//!   query (`422 bad_audit_range`). Any other malformed filter is `422 invalid_filter`.
//! * Pages of 50 rows, newest first, by keyset `(at, id)`: `next` is the cursor for the page
//!   after this one and is absent on the last page.
//! * Studio names are always shown: `audit.view` is Admin-class. Everyone without the
//!   capability (Leads, artists, clients) gets the plain `404`.

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use chrono::{DateTime, Duration, NaiveDate, SecondsFormat, Utc};
use db::audit_read::{ActionGroup, AuditFilter, AuditRow, page, range_ok};
use db::tx::with_user_read_only;
use domain::capability::Cap;
use domain::ids::{ProjectId, UserId};
use domain::planning::today_ist;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use crate::{
    AppState,
    error::ApiError,
    extract::Authed,
    scope::{instant, require},
};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/admin/audit", get(list))
}

const PAGE: i64 = 50;
const DEFAULT_DAYS: i64 = 30;

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct AuditQuery {
    /// First IST day, `YYYY-MM-DD` (default: 30 days ago).
    pub from: Option<String>,
    /// Last IST day, `YYYY-MM-DD` (default: today).
    pub to: Option<String>,
    /// Acting user id.
    pub actor: Option<String>,
    /// Project id.
    pub project: Option<String>,
    /// Comma-separated action groups: `plans, dates, review, files, people, preview,
    /// notifications, privacy, ops, schedule, other`.
    pub group: Option<String>,
    /// `1` shows only decisions recorded for the client.
    pub recorded: Option<String>,
    /// `data.source`, for example `schedule` or `my_work`.
    pub source: Option<String>,
    /// Cursor `<at>,<id>` from the previous page's `next`.
    pub before: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct NamedUser {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AuditProject {
    pub id: Uuid,
    pub code: String,
    pub name: String,
}

/// A decision recorded for the client (Plan 3B). The recorder is the row's `actor`.
#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AuditOnBehalf {
    pub record_id: Uuid,
    /// `call | meeting | email | whatsapp | other`.
    pub via: String,
    pub agreed_on: NaiveDate,
    pub note: String,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AuditRowView {
    pub id: i64,
    pub at: String,
    pub actor: Option<NamedUser>,
    /// The real Admin behind a preview session.
    pub preview_of: Option<NamedUser>,
    pub action: String,
    /// The action's viewer group key (`plans`, `schedule`, ...).
    pub group: String,
    pub target_type: String,
    pub target_id: Option<Uuid>,
    pub project: Option<AuditProject>,
    pub on_behalf: Option<AuditOnBehalf>,
    #[schema(value_type = Object)]
    pub data: Value,
    /// Done by confirming a change card of the AI helper, not by a click in the page.
    pub via_assistant: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct AuditPage {
    pub rows: Vec<AuditRowView>,
    pub next: Option<String>,
}

fn view(r: AuditRow) -> AuditRowView {
    let named = |(id, name): (UserId, String)| NamedUser {
        id: id.as_uuid(),
        name,
    };
    AuditRowView {
        id: r.id,
        at: instant(r.at),
        actor: r.actor.map(named),
        preview_of: r.preview_of.map(named),
        group: db::audit_read::group_of(&r.action).as_str().to_owned(),
        action: r.action,
        target_type: r.target_type,
        target_id: r.target_id,
        project: r.project.map(|(id, code, name)| AuditProject {
            id: id.as_uuid(),
            code,
            name,
        }),
        on_behalf: r.on_behalf.map(|o| AuditOnBehalf {
            record_id: o.record.as_uuid(),
            via: o.via.as_str().to_owned(),
            agreed_on: o.agreed_on,
            note: o.note,
        }),
        data: r.data,
        via_assistant: r.via_assistant,
    }
}

fn cursor(r: &AuditRow) -> String {
    format!(
        "{},{}",
        r.at.to_rfc3339_opts(SecondsFormat::Micros, true),
        r.id
    )
}

fn parse_cursor(raw: &str) -> Option<(DateTime<Utc>, i64)> {
    let (at, id) = raw.split_once(',')?;
    let at = DateTime::parse_from_rfc3339(at).ok()?.with_timezone(&Utc);
    Some((at, id.parse().ok()?))
}

fn non_empty(s: &Option<String>) -> Option<&str> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty())
}

fn uuid_of(s: &Option<String>) -> Result<Option<Uuid>, ApiError> {
    non_empty(s)
        .map(|v| {
            v.parse::<Uuid>()
                .map_err(|_| ApiError::Unprocessable("invalid_filter"))
        })
        .transpose()
}

#[utoipa::path(
    get, path = "/api/admin/audit", tag = "admin",
    security(("session" = [])),
    params(AuditQuery),
    responses(
        (status = 200, body = AuditPage),
        (status = 404),
        (status = 422, description = "bad_audit_range | invalid_filter")
    )
)]
async fn list(
    State(state): State<AppState>,
    Authed(p): Authed,
    Query(q): Query<AuditQuery>,
) -> Result<Json<AuditPage>, ApiError> {
    require(&p, Cap::AuditView)?;
    let today = today_ist(state.clock.now());
    let day = |s: &Option<String>, default: NaiveDate| -> Result<NaiveDate, ApiError> {
        match non_empty(s) {
            None => Ok(default),
            Some(v) => v
                .parse::<NaiveDate>()
                .map_err(|_| ApiError::Unprocessable("bad_audit_range")),
        }
    };
    let to = day(&q.to, today)?;
    let from = day(&q.from, to - Duration::days(DEFAULT_DAYS))?;
    if !range_ok(from, to) {
        return Err(ApiError::Unprocessable("bad_audit_range"));
    }
    let mut groups = Vec::new();
    for g in non_empty(&q.group).into_iter().flat_map(|s| s.split(',')) {
        let g = g.trim();
        if g.is_empty() {
            continue;
        }
        groups.push(ActionGroup::parse(g).ok_or(ApiError::Unprocessable("invalid_filter"))?);
    }
    let before = match non_empty(&q.before) {
        None => None,
        Some(raw) => Some(parse_cursor(raw).ok_or(ApiError::Unprocessable("invalid_filter"))?),
    };
    // `recorded` is on or off; anything else is a malformed filter, not "off" (QA-4).
    let recorded_only = match non_empty(&q.recorded) {
        None | Some("0" | "false") => false,
        Some("1" | "true") => true,
        Some(_) => return Err(ApiError::Unprocessable("invalid_filter")),
    };
    let filter = AuditFilter {
        from,
        to,
        actor: uuid_of(&q.actor)?.map(UserId::from),
        project: uuid_of(&q.project)?.map(ProjectId::from),
        groups,
        recorded_only,
        source: non_empty(&q.source).map(str::to_owned),
        before,
    };

    let mut rows = with_user_read_only(&state.db, p.user_id, async |c| {
        page(c, &filter, PAGE + 1).await
    })
    .await?;
    let next = if rows.len() as i64 > PAGE {
        rows.truncate(PAGE as usize);
        rows.last().map(cursor)
    } else {
        None
    };
    Ok(Json(AuditPage {
        rows: rows.into_iter().map(view).collect(),
        next,
    }))
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list),
    components(schemas(AuditPage, AuditRowView, NamedUser, AuditProject, AuditOnBehalf))
)]
pub struct Doc;
