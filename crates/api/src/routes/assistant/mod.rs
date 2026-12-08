//! The AI helper's routes (design 5). Each concern has its own module, router and contract slice;
//! this module merges them, so `build_app` and the OpenAPI document each name the helper once.
//!
//! - [`chat`]: `POST /api/assistant/chat` (lane 2).
//! - [`settings`]: the studio's switch and limits on Admin > System (lane 2).
//! - [`cards`]: change cards and Confirm (lane 3).
//!
//! Every route asks [`may_use`] first.

pub mod cards;
pub mod chat;
pub mod settings;

use axum::Router;
use db::tx::with_user;
use domain::can::can;
use domain::capability::Cap;
use domain::principal::Principal;

use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    chat::router()
        .merge(settings::router())
        .merge(cards::router())
}

/// Who may use the helper (design 5.5): not in a preview (`403 preview_read_only`, as every
/// change there; the preview guard already refuses any write), a person holding `assistant.use`
/// (studio-side only, studio-wide), and nobody marked as a freelancer, whatever their role,
/// because of the data the helper sends out. Anyone else gets the uniform `404`.
pub(crate) async fn may_use(state: &AppState, p: &Principal) -> Result<(), ApiError> {
    if p.preview_of.is_some() {
        return Err(ApiError::PreviewReadOnly);
    }
    if !can(p, Cap::AssistantUse, None) {
        return Err(ApiError::NotFound);
    }
    let freelancer: bool = with_user(&state.db, p.user_id, async |c| {
        sqlx::query_scalar("select app.current_user_is_freelancer()")
            .fetch_one(c)
            .await
    })
    .await?;
    if freelancer {
        return Err(ApiError::NotFound);
    }
    Ok(())
}

/// The helper's slice of the OpenAPI contract: its modules' slices, merged.
pub struct Doc;

impl utoipa::OpenApi for Doc {
    fn openapi() -> utoipa::openapi::OpenApi {
        let mut doc = chat::Doc::openapi();
        doc.merge(settings::Doc::openapi());
        doc.merge(cards::Doc::openapi());
        doc
    }
}
