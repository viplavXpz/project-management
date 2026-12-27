//! The Inbox. Owner: lane D. Path prefix: `/api/sales/inbox`.
//!
//! One place for replies (WhatsApp, email, missed calls). The row is a person; channels are flags
//! on it. Oldest waiting first. A rep sees their own rows and unassigned ones; the sales lead
//! sees all. Unassigned rows need Claim before replying, and only one rep can claim.

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::{DateTime, TimeZone, Utc};
use db::sales::chat::inbox::{self as store, ClaimOutcome, Undone};
use db::tx::with_user;
use domain::capability::Cap;
use domain::sales::chat::InboxFilter;
use domain::sales::ids::SalesPersonId;
use domain::sales::inbox::Channel;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::SalesUser;
use super::whatsapp::{gate, refusal};
use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/sales/inbox", get(list))
        .route("/api/sales/inbox/count", get(count))
        .route("/api/sales/inbox/undo", post(undo))
        .route("/api/sales/inbox/{person_id}/done", post(done))
        .route("/api/sales/inbox/{person_id}/claim", post(claim))
}

/// A channel an Inbox row can wait on. (Its own type: the shared `Channel` shares a schema name
/// with the notification channels.)
#[derive(Debug, Clone, Copy, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum InboxChannelKind {
    Whatsapp,
    Email,
    Call,
}

impl From<InboxChannelKind> for Channel {
    fn from(c: InboxChannelKind) -> Self {
        match c {
            InboxChannelKind::Whatsapp => Channel::WhatsApp,
            InboxChannelKind::Email => Channel::Email,
            InboxChannelKind::Call => Channel::Call,
        }
    }
}

impl From<Channel> for InboxChannelKind {
    fn from(c: Channel) -> Self {
        match c {
            Channel::WhatsApp => InboxChannelKind::Whatsapp,
            Channel::Email => InboxChannelKind::Email,
            Channel::Call => InboxChannelKind::Call,
        }
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct InboxChannelWait {
    pub channel: InboxChannelKind,
    /// Waiting since (the oldest wait on this channel).
    pub at: DateTime<Utc>,
    /// The newest wait on this channel: what Done compares with.
    pub last_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct InboxItem {
    pub person_id: Uuid,
    pub name: String,
    pub company_name: Option<String>,
    pub owner_id: Option<Uuid>,
    /// The owner's name; null when unassigned.
    pub owner_name: Option<String>,
    /// No rep yet: press Claim before replying.
    pub unassigned: bool,
    pub channels: Vec<InboxChannelWait>,
    pub waiting_since: DateTime<Utc>,
    pub preview: Option<String>,
    pub do_not_contact: bool,
    pub whatsapp_opt_out: bool,
    /// The main number (for "Call back"); none when the person has no main number.
    pub main_phone: Option<InboxPhone>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct InboxPhone {
    pub id: Uuid,
    pub e164: String,
    pub valid: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct InboxPage {
    pub items: Vec<InboxItem>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct InboxListQuery {
    /// `mine` | `unassigned` | `all` (needs see-all). Default: mine plus unassigned.
    pub filter: Option<String>,
    /// `whatsapp` | `email` | `call`.
    pub channel: Option<String>,
    pub cursor: Option<String>,
    /// 1 to 100 (default 30).
    pub limit: Option<i64>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct InboxCountQuery {
    pub filter: Option<String>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct InboxCount {
    pub count: i64,
}

fn filter_of(user: &SalesUser, raw: Option<&str>) -> Result<InboxFilter, ApiError> {
    let f = InboxFilter::parse(raw).ok_or_else(|| ApiError::BadBody(Some("filter".into())))?;
    if f == InboxFilter::All {
        user.require(Cap::SalesSeeAll)?;
    }
    Ok(f)
}

fn encode_cursor(at: DateTime<Utc>, id: Uuid) -> String {
    format!("{}.{id}", at.timestamp_micros())
}

fn decode_cursor(s: &str) -> Option<(DateTime<Utc>, Uuid)> {
    let (micros, id) = s.split_once('.')?;
    Some((
        Utc.timestamp_micros(micros.parse().ok()?).single()?,
        id.parse().ok()?,
    ))
}

#[utoipa::path(
    get, path = "/api/sales/inbox", tag = "sales",
    security(("session" = [])),
    params(InboxListQuery),
    responses((status = 200, body = InboxPage), (status = 404), (status = 400))
)]
async fn list(
    State(state): State<AppState>,
    user: SalesUser,
    Query(q): Query<InboxListQuery>,
) -> Result<Json<InboxPage>, ApiError> {
    let filter = filter_of(&user, q.filter.as_deref())?;
    let channel = match q.channel.as_deref().map(str::trim) {
        None | Some("") => None,
        Some("whatsapp") => Some(Channel::WhatsApp),
        Some("email") => Some(Channel::Email),
        Some("call") => Some(Channel::Call),
        Some(_) => return Err(ApiError::BadBody(Some("channel".into()))),
    };
    let after = match q.cursor.as_deref() {
        None | Some("") => None,
        Some(c) => Some(decode_cursor(c).ok_or_else(|| ApiError::BadBody(Some("cursor".into())))?),
    };
    let limit = q.limit.unwrap_or(30).clamp(1, 100);
    let (mut rows, owners) = with_user(&state.db, user.0.user_id, async |c| {
        let rows = store::list(c, filter, channel, after, limit + 1).await?;
        let ids: Vec<Uuid> = rows.iter().filter_map(|r| r.owner_id).collect();
        let names: Vec<(Uuid, String)> = if ids.is_empty() {
            Vec::new()
        } else {
            sqlx::query_as("select id, display_name from app.users where id = any($1)")
                .bind(&ids)
                .fetch_all(&mut *c)
                .await?
        };
        Ok::<_, sqlx::Error>((
            rows,
            names
                .into_iter()
                .collect::<std::collections::HashMap<_, _>>(),
        ))
    })
    .await?;
    let more = rows.len() as i64 > limit;
    rows.truncate(limit as usize);
    let next_cursor = more
        .then(|| {
            rows.last()
                .map(|r| encode_cursor(r.waiting_since, r.person_id))
        })
        .flatten();
    let items = rows
        .into_iter()
        .map(|r| InboxItem {
            unassigned: r.owner_id.is_none(),
            channels: r
                .channels()
                .into_iter()
                .map(|(channel, at, last_at)| InboxChannelWait {
                    channel: channel.into(),
                    at,
                    last_at,
                })
                .collect(),
            person_id: r.person_id,
            name: r.name,
            company_name: r.company_name,
            owner_name: r.owner_id.and_then(|o| owners.get(&o).cloned()),
            owner_id: r.owner_id,
            waiting_since: r.waiting_since,
            preview: r.needs_preview,
            do_not_contact: r.do_not_contact,
            whatsapp_opt_out: r.whatsapp_opt_out,
            main_phone: match (r.main_phone_id, r.main_phone) {
                (Some(id), Some(e164)) => Some(InboxPhone {
                    id,
                    e164,
                    valid: r.main_phone_valid.unwrap_or(true),
                }),
                _ => None,
            },
        })
        .collect();
    Ok(Json(InboxPage { items, next_cursor }))
}

#[utoipa::path(
    get, path = "/api/sales/inbox/count", tag = "sales",
    security(("session" = [])),
    params(InboxCountQuery),
    responses((status = 200, body = InboxCount), (status = 404))
)]
async fn count(
    State(state): State<AppState>,
    user: SalesUser,
    Query(q): Query<InboxCountQuery>,
) -> Result<Json<InboxCount>, ApiError> {
    let filter = filter_of(&user, q.filter.as_deref())?;
    let count = with_user(&state.db, user.0.user_id, async |c| {
        store::count(c, filter).await
    })
    .await?;
    Ok(Json(InboxCount { count }))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct InboxDoneBody {
    /// The newest wait the rep had seen (the `last_at` of the channels on screen). A reply
    /// that came after it keeps the row.
    pub seen_at: DateTime<Utc>,
    /// Only these channels (the lead page names a reply, not a missed call: round 2, 24 Dec).
    /// Left out: every channel, as the Inbox's Done.
    #[serde(default)]
    pub channels: Option<Vec<InboxChannelKind>>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct InboxDone {
    /// The channels cleared.
    pub cleared: Vec<InboxChannelKind>,
    /// Undo for 8 seconds; none when nothing was cleared.
    pub undo_token: Option<Uuid>,
}

#[utoipa::path(
    post, path = "/api/sales/inbox/{person_id}/done", tag = "sales",
    security(("session" = [])),
    params(("person_id" = Uuid, Path)),
    request_body = InboxDoneBody,
    responses(
        (status = 200, body = InboxDone),
        (status = 404),
        (status = 409, description = "claim_first")
    )
)]
async fn done(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
    body: Result<Json<InboxDoneBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let person = SalesPersonId(id);
    let now = state.clock.now();
    let only: Option<Vec<Channel>> = body
        .channels
        .map(|c| c.into_iter().map(Into::into).collect());
    let out = with_user(&state.db, p.user_id, async |c| {
        match store::done(
            c,
            p.studio_id,
            p.user_id,
            person,
            body.seen_at.min(now),
            only.as_deref(),
            now,
        )
        .await?
        {
            Some(d) => Ok::<_, ApiError>(Ok(d)),
            None => Ok(Err(gate(c, person).await?)),
        }
    })
    .await?;
    match out {
        Ok(d) => Ok(Json(InboxDone {
            cleared: d.cleared.into_iter().map(Into::into).collect(),
            undo_token: d.undo_token,
        })
        .into_response()),
        Err(g) => g.into_response(),
    }
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
pub struct InboxUndoBody {
    pub undo_token: Uuid,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct InboxUndo {
    /// The channels waiting again; none when a newer message has raised the row since.
    pub restored: Vec<InboxChannelKind>,
}

#[utoipa::path(
    post, path = "/api/sales/inbox/undo", tag = "sales",
    security(("session" = [])),
    request_body = InboxUndoBody,
    responses(
        (status = 200, body = InboxUndo),
        (status = 409, description = "undo_expired")
    )
)]
async fn undo(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    body: Result<Json<InboxUndoBody>, axum::extract::rejection::JsonRejection>,
) -> Result<Response, ApiError> {
    let Json(body) = body.map_err(ApiError::bad_json)?;
    let now = state.clock.now();
    let out = with_user(&state.db, p.user_id, async |c| {
        store::undo(c, p.studio_id, p.user_id, body.undo_token, now).await
    })
    .await?;
    match out {
        Undone::Restored(restored) => Ok(Json(InboxUndo {
            restored: restored.into_iter().map(Into::into).collect(),
        })
        .into_response()),
        Undone::Expired => Ok(refusal(StatusCode::CONFLICT, "undo_expired", None)),
    }
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct InboxClaim {
    pub person_id: Uuid,
}

#[utoipa::path(
    post, path = "/api/sales/inbox/{person_id}/claim", tag = "sales",
    security(("session" = [])),
    params(("person_id" = Uuid, Path)),
    responses(
        (status = 200, body = InboxClaim),
        (status = 404),
        (status = 409, description = "already_claimed")
    )
)]
async fn claim(
    State(state): State<AppState>,
    SalesUser(p): SalesUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let person = SalesPersonId(id);
    let now = state.clock.now();
    let out = with_user(&state.db, p.user_id, async |c| {
        store::claim(c, p.studio_id, p.user_id, person, now).await
    })
    .await?;
    match out {
        ClaimOutcome::Claimed { .. } | ClaimOutcome::Mine => {
            Ok(Json(InboxClaim { person_id: id }).into_response())
        }
        ClaimOutcome::AlreadyClaimed => Ok(refusal(StatusCode::CONFLICT, "already_claimed", None)),
        ClaimOutcome::NotFound => Err(ApiError::NotFound),
    }
}

/// This module's slice of the OpenAPI contract.
#[derive(utoipa::OpenApi)]
#[openapi(
    paths(list, count, done, undo, claim),
    components(schemas(
        InboxItem,
        InboxPage,
        InboxPhone,
        InboxChannelWait,
        InboxChannelKind,
        InboxCount,
        InboxDoneBody,
        InboxDone,
        InboxUndoBody,
        InboxUndo,
        InboxClaim
    ))
)]
pub struct Doc;
