//! Change cards (design 5.3). A card is made by the chat (`crate::assistant::cards`); here the
//! panel reads one back.
//!
//! - `GET /api/assistant/cards/{id}`: the card for its maker. Anyone else's, or none, is the
//!   uniform `404` (row-level security: a card is its maker's alone). A card past its 30 minutes
//!   reads as `expired`.

use axum::{
    Json, Router,
    extract::{Path, State},
    routing::get,
};
use chrono::{DateTime, SecondsFormat, Utc};
use db::tx::with_user_read_only;
use domain::assistant::card::CardLine;
use serde::Serialize;
use uuid::Uuid;

use crate::{AppState, error::ApiError, extract::Authed};

pub fn router() -> Router<AppState> {
    Router::new().route("/api/assistant/cards/{id}", get(read))
}

/// One line of a card, as the person reads it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct CardLineView {
    /// The line's number, from 1.
    pub n: u16,
    /// What the line does, in the server's words.
    pub text: String,
    /// What the person should know before confirming ("Emails Riya", "The client is notified").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// Where a card stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CardState {
    /// Waiting for Confirm or Cancel.
    Open,
    /// Being applied.
    Applying,
    Done,
    Cancelled,
    /// Not confirmed within 30 minutes: it can no longer be.
    Expired,
}

/// A change card: what the helper will do once the person confirms it.
#[derive(Debug, Clone, PartialEq, Serialize, utoipa::ToSchema)]
pub struct CardView {
    pub id: Uuid,
    pub lines: Vec<CardLineView>,
    /// When it can no longer be confirmed.
    pub expires_at: String,
    pub state: CardState,
}

/// A stored card as the person reads it at `now`.
pub fn view(card: &db::assistant::Card, now: DateTime<Utc>) -> Result<CardView, ApiError> {
    let lines: Vec<CardLine> = serde_json::from_value(card.lines.clone())
        .map_err(|_| ApiError::Internal("assistant card lines"))?;
    let state = match card.state.as_str() {
        "open" if now >= card.expires_at => CardState::Expired,
        "open" => CardState::Open,
        "applying" => CardState::Applying,
        "done" => CardState::Done,
        "cancelled" => CardState::Cancelled,
        _ => return Err(ApiError::Internal("assistant card state")),
    };
    Ok(CardView {
        id: card.id,
        lines: lines
            .into_iter()
            .map(|l| CardLineView {
                n: l.n,
                text: l.text,
                warning: l.warning,
            })
            .collect(),
        expires_at: card.expires_at.to_rfc3339_opts(SecondsFormat::Millis, true),
        state,
    })
}

#[utoipa::path(
    get, path = "/api/assistant/cards/{id}", tag = "assistant",
    operation_id = "assistant_card",
    security(("session" = [])),
    params(("id" = uuid::Uuid, Path, description = "Card id")),
    responses(
        (status = 200, body = CardView),
        (status = 401, description = "signed_out"),
        (status = 403, description = "preview_read_only"),
        (status = 404, description = "not_found: not the caller's card, or none")
    )
)]
async fn read(
    State(state): State<AppState>,
    Authed(p): Authed,
    Path(raw): Path<String>,
) -> Result<Json<CardView>, ApiError> {
    super::may_use(&state, &p).await?;
    let id: Uuid = raw.parse().map_err(|_| ApiError::NotFound)?;
    let card = with_user_read_only(&state.db, p.user_id, async |c| {
        db::assistant::card(c, id).await
    })
    .await?
    .ok_or(ApiError::NotFound)?;
    Ok(Json(view(&card, state.clock.now())?))
}

/// This module's slice of the OpenAPI contract (merged in `super::Doc`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(read), components(schemas(CardView, CardLineView, CardState)))]
pub struct Doc;
