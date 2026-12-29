//! "Sent emails" (29 Dec 2026): every email the reps sent, for the sales lead and Admin
//! (`sales.see_all`). A rep's own are on each lead's page and counted in My numbers.

use axum::{
    Json, Router,
    extract::{Query, State},
    routing::get,
};
use chrono::{DateTime, NaiveDate, Utc};
use db::sales::sent::{self, SentFilter};
use db::tx::with_user_read_only;
use domain::capability::Cap;
use domain::sales::market::Market;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::SalesUser;
use crate::{AppState, error::ApiError};

/// Emails of a page.
const PAGE_SIZE: i64 = 50;

pub fn router() -> Router<AppState> {
    Router::new().route("/api/sales/emails/sent", get(sent_emails))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
struct SentQuery {
    rep_id: Option<Uuid>,
    /// Days in India time, both included.
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    market: Option<Market>,
    replied: Option<bool>,
    /// From 1.
    page: Option<u32>,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SentListItem {
    pub id: Uuid,
    pub at: DateTime<Utc>,
    pub rep_id: Uuid,
    pub rep_name: String,
    pub person_id: Uuid,
    pub person_name: String,
    pub company_name: Option<String>,
    pub to: Vec<String>,
    pub subject: String,
    pub has_attachments: bool,
    /// Sent from Gmail itself; else from the portal.
    pub from_gmail: bool,
    /// A message came back in the same thread after it (not an automatic reply).
    pub replied: bool,
}

#[derive(Debug, Serialize, utoipa::ToSchema)]
pub struct SentList {
    pub items: Vec<SentListItem>,
    /// How many match, on every page (0 for a page past the end).
    pub total: i64,
    pub page: u32,
    pub page_size: i64,
}

#[utoipa::path(
    get, path = "/api/sales/emails/sent", tag = "sales",
    security(("session" = [])),
    params(SentQuery),
    responses((status = 200, body = SentList), (status = 404))
)]
async fn sent_emails(
    State(state): State<AppState>,
    user: SalesUser,
    Query(q): Query<SentQuery>,
) -> Result<Json<SentList>, ApiError> {
    user.require(Cap::SalesSeeAll)?;
    let page = q.page.unwrap_or(1).max(1);
    let filter = SentFilter {
        rep: q.rep_id,
        from: q.from,
        to: q.to,
        market: q.market,
        replied: q.replied,
    };
    let rows = with_user_read_only(&state.db, user.0.user_id, async |c| {
        let offset = i64::from(page - 1) * PAGE_SIZE;
        Ok::<_, ApiError>(sent::list(c, &filter, PAGE_SIZE, offset).await?)
    })
    .await?;
    Ok(Json(SentList {
        total: rows.first().map_or(0, |r| r.total),
        items: rows
            .into_iter()
            .map(|r| SentListItem {
                id: r.id,
                at: r.at,
                rep_id: r.rep_id,
                rep_name: r.rep_name,
                person_id: r.person_id,
                person_name: r.person_name,
                company_name: r.company_name,
                to: r.to_addrs,
                subject: r.subject,
                has_attachments: r.has_attachments,
                from_gmail: r.from_gmail,
                replied: r.replied,
            })
            .collect(),
        page,
        page_size: PAGE_SIZE,
    }))
}

#[derive(utoipa::OpenApi)]
#[openapi(paths(sent_emails), components(schemas(SentListItem, SentList)))]
pub struct Doc;
