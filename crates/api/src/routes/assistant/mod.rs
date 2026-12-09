//! The AI helper's routes (design 5). Each concern has its own module, router and contract slice;
//! this module merges them, so `build_app` and the OpenAPI document each name the helper once.
//!
//! - [`chat`]: `POST /api/assistant/chat` (lane 2).
//! - [`status`]: `GET /api/assistant/status`, whether the web shows the Ask button (lane 2).
//! - [`settings`]: the studio's switch and limits on Admin > System (lane 2).
//! - [`cards`]: change cards and Confirm (lane 3).
//!
//! Every route asks [`may_use`] (or [`refusal`]) first. Who may use the helper is not whether it
//! is switched on: the chat answers a switched-off helper in words, Confirm and answering a card
//! are `409 assistant_off` (`cards`), and the status route says so.

pub mod cards;
pub mod chat;
pub mod settings;
pub mod status;

use axum::Router;
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::principal::Principal;

use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    chat::router()
        .merge(status::router())
        .merge(settings::router())
        .merge(cards::router())
}

/// Why a person may not use the helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refused {
    /// An Admin viewing as someone else.
    Preview,
    /// Their role lacks `assistant.use`, or they are a client.
    NotAllowed,
    /// Marked as a freelancer, whatever their role.
    Freelancer,
}

/// Who may use the helper (design 5.5): not in a preview, a person holding `assistant.use`
/// (studio-side only, studio-wide), and nobody marked as a freelancer, whatever their role,
/// because of the data the helper sends out. `None`: they may.
pub(crate) async fn refusal(state: &AppState, p: &Principal) -> Result<Option<Refused>, ApiError> {
    if p.preview_of.is_some() {
        return Ok(Some(Refused::Preview));
    }
    if !can(p, Cap::AssistantUse, None) {
        return Ok(Some(Refused::NotAllowed));
    }
    let freelancer: bool = with_user(&state.db, p.user_id, async |c| {
        sqlx::query_scalar("select app.current_user_is_freelancer()")
            .fetch_one(c)
            .await
    })
    .await?;
    Ok(freelancer.then_some(Refused::Freelancer))
}

/// [`refusal`] as the routes answer it: a preview gets `403 preview_read_only` (as every change
/// there; the preview guard already refuses any write), anyone else refused the uniform `404`.
pub(crate) async fn may_use(state: &AppState, p: &Principal) -> Result<(), ApiError> {
    match refusal(state, p).await? {
        None => Ok(()),
        Some(Refused::Preview) => Err(ApiError::PreviewReadOnly),
        Some(Refused::NotAllowed | Refused::Freelancer) => Err(ApiError::NotFound),
    }
}

/// The helper's slice of the OpenAPI contract: its modules' slices, merged.
pub struct Doc;

impl utoipa::OpenApi for Doc {
    fn openapi() -> utoipa::openapi::OpenApi {
        let mut doc = chat::Doc::openapi();
        doc.merge(status::Doc::openapi());
        doc.merge(settings::Doc::openapi());
        doc.merge(cards::Doc::openapi());
        doc
    }
}
