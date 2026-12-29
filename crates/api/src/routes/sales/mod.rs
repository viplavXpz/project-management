//! The sales area's API (contract C5). One module per lane; this file merges them and holds the
//! [`SalesUser`] extractor. Frozen after Wave 0: a lane edits only its own module(s).
//!
//! Owners: `people`, `settings` A · `day` B · `calls` C · `whatsapp`, `inbox` D · `google` E ·
//! `imports` F · `lead` H.

pub mod apollo_fetch;
pub mod bulk;
pub mod calls;
pub mod day;
pub mod email_rules;
pub mod google;
pub mod imports;
pub mod inbox;
pub mod lead;
pub mod markets;
pub mod people;
pub mod sent_emails;
pub mod settings;
pub mod tables;
pub mod views;
pub mod whatsapp;

use axum::{Router, extract::FromRequestParts, http::request::Parts};
use domain::can::can;
use domain::capability::Cap;
use domain::principal::Principal;
use utoipa::OpenApi;

use crate::{AppState, error::ApiError, extract::Authed};

/// A signed-in caller who may use the sales area (`sales.use` through either grant). Anyone
/// else gets `404` (the sales area does not exist for them); no session is `401`.
#[derive(Debug, Clone)]
pub struct SalesUser(pub Principal);

impl FromRequestParts<AppState> for SalesUser {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let Authed(p) = Authed::from_request_parts(parts, state).await?;
        if !can(&p, Cap::SalesUse, None) {
            return Err(ApiError::NotFound);
        }
        Ok(SalesUser(p))
    }
}

impl SalesUser {
    /// `404` unless the caller holds `cap` (a sales capability).
    pub fn require(&self, cap: Cap) -> Result<(), ApiError> {
        if can(&self.0, cap, None) {
            Ok(())
        } else {
            Err(ApiError::NotFound)
        }
    }
}

/// Every lane's routes.
pub fn router() -> Router<AppState> {
    Router::new()
        .merge(people::router())
        .merge(tables::router())
        .merge(views::router())
        .merge(bulk::router())
        .merge(settings::router())
        .merge(day::router())
        .merge(calls::router())
        .merge(whatsapp::router())
        .merge(inbox::router())
        .merge(google::router())
        .merge(imports::router())
        .merge(apollo_fetch::router())
        .merge(lead::router())
        .merge(markets::router())
        .merge(email_rules::router())
        .merge(sent_emails::router())
}

/// Every lane's slice of the OpenAPI contract, merged.
pub fn openapi() -> utoipa::openapi::OpenApi {
    let mut doc = people::Doc::openapi();
    for part in [
        settings::Doc::openapi(),
        tables::Doc::openapi(),
        views::Doc::openapi(),
        bulk::Doc::openapi(),
        day::Doc::openapi(),
        calls::Doc::openapi(),
        whatsapp::Doc::openapi(),
        inbox::Doc::openapi(),
        google::Doc::openapi(),
        imports::Doc::openapi(),
        apollo_fetch::Doc::openapi(),
        lead::Doc::openapi(),
        markets::Doc::openapi(),
        email_rules::Doc::openapi(),
        sent_emails::Doc::openapi(),
    ] {
        doc.merge(part);
    }
    doc
}
