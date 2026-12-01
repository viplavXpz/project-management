//! Provider webhooks and one-click unsubscribe (Plan 7, S3). None of them has a signed-in
//! user: each proves itself (an SNS signature, Meta's HMAC, a signed unsubscribe token) and
//! then writes through the definer functions of migration 0028.
//!
//! - `POST /api/hooks/ses`: SNS messages for our topic. `204` | `403` (anything unverified,
//!   with nothing done) | `413`.
//! - `GET /api/hooks/whatsapp`: Meta's handshake; the challenge only for our verify token.
//! - `POST /api/hooks/whatsapp`: `X-Hub-Signature-256` required. `200` once verified (so
//!   Meta does not retry what we have read) | `403` | `413`.
//! - `POST /api/notify/unsubscribe?u&c&ch&t`: RFC 8058 one-click, `204` | `404` (a bad token
//!   or a category that cannot be stopped). `GET` of the same URL (a person clicking the link
//!   in an email) goes to the confirmation page, so a link scanner never unsubscribes anyone.
//!
//! The bodies never appear in logs: only what kind of message arrived.

use std::sync::LazyLock;

use axum::{
    Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use domain::ids::UserId;
use domain::notify::catalogue::{Category, Channel};
use notify::webhooks::{
    MAX_BODY, meta,
    sns::{self, HttpCertFetcher, SnsMessage},
    unsubscribe::{self, Unsubscribed},
};
use serde::Deserialize;
use uuid::Uuid;

use crate::{AppState, error::ApiError};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/hooks/ses", post(ses))
        .route("/api/hooks/whatsapp", get(whatsapp_verify).post(whatsapp))
        .layer(DefaultBodyLimit::max(MAX_BODY))
        .route(
            "/api/notify/unsubscribe",
            get(unsubscribe_link).post(unsubscribe_one_click),
        )
}

static CERTS: LazyLock<HttpCertFetcher> = LazyLock::new(HttpCertFetcher::new);

fn forbidden() -> Response {
    StatusCode::FORBIDDEN.into_response()
}

/// `SES_SNS_TOPIC_ARN` when it is set, well formed and (if `AWS_SES_ACCOUNT_ID` is set) in
/// our account.
fn topic(state: &AppState) -> Option<&str> {
    let arn = state.config.ses_sns_topic_arn.as_str();
    let parts: Vec<&str> = arn.split(':').collect();
    let account = state.config.aws_ses_account_id.as_str();
    (parts.len() == 6
        && parts[0] == "arn"
        && parts[2] == "sns"
        && (account.is_empty() || parts[4] == account))
        .then_some(arn)
}

#[utoipa::path(
    post, path = "/api/hooks/ses", tag = "notify",
    request_body(content = String, content_type = "text/plain", description = "An SNS message (signed)"),
    responses((status = 204), (status = 403), (status = 413))
)]
async fn ses(State(state): State<AppState>, body: Bytes) -> Result<Response, ApiError> {
    let Some(topic) = topic(&state) else {
        return Ok(forbidden());
    };
    let message = match sns::verify(&body, topic, &*CERTS, state.clock.now()).await {
        Ok(m) => m,
        Err(e) => {
            tracing::warn!("ses webhook refused: {e}");
            return Ok(forbidden());
        }
    };
    match message {
        SnsMessage::Confirm { subscribe_url } => {
            if let Err(e) = sns::confirm(&subscribe_url, topic).await {
                tracing::warn!("sns subscription not confirmed: {e}");
                return Err(ApiError::Internal("sns_confirm_failed"));
            }
            tracing::info!("sns subscription confirmed");
        }
        SnsMessage::Notification { message } => match sns::parse_ses(&message) {
            Ok(event) => {
                let mut tx = state.db.begin().await?;
                sns::apply_ses(&mut tx, &event, state.clock.now()).await?;
                tx.commit().await?;
            }
            // Signed by SNS but not an SES event we use: nothing to do, nothing to retry.
            Err(e) => tracing::warn!("ses webhook: unreadable event: {e}"),
        },
        SnsMessage::Unsubscribe => tracing::warn!("sns reported an unsubscribe of our endpoint"),
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[derive(Debug, Deserialize)]
struct Handshake {
    #[serde(rename = "hub.mode")]
    mode: Option<String>,
    #[serde(rename = "hub.verify_token")]
    verify_token: Option<String>,
    #[serde(rename = "hub.challenge")]
    challenge: Option<String>,
}

#[utoipa::path(
    get, path = "/api/hooks/whatsapp", tag = "notify",
    params(
        ("hub.mode" = Option<String>, Query, description = "subscribe"),
        ("hub.verify_token" = Option<String>, Query, description = "WHATSAPP_WEBHOOK_VERIFY_TOKEN"),
        ("hub.challenge" = Option<String>, Query, description = "Echoed back")
    ),
    responses((status = 200, body = String, content_type = "text/plain"), (status = 403))
)]
async fn whatsapp_verify(State(state): State<AppState>, Query(q): Query<Handshake>) -> Response {
    let expected = state.config.whatsapp_webhook_verify_token.as_bytes();
    match (q.mode.as_deref(), q.verify_token, q.challenge) {
        (Some("subscribe"), Some(token), Some(challenge))
            if !expected.is_empty()
                && notify::webhooks::constant_time_eq(token.as_bytes(), expected) =>
        {
            ([(header::CONTENT_TYPE, "text/plain")], challenge).into_response()
        }
        _ => forbidden(),
    }
}

#[utoipa::path(
    post, path = "/api/hooks/whatsapp", tag = "notify",
    request_body(content = String, content_type = "application/json", description = "A Meta webhook body (signed)"),
    responses((status = 200), (status = 403), (status = 413))
)]
async fn whatsapp(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Response, ApiError> {
    let signature = headers
        .get("x-hub-signature-256")
        .and_then(|v| v.to_str().ok());
    if !meta::verify_signature(
        &body,
        signature,
        state.config.whatsapp_app_secret.as_bytes(),
    ) {
        return Ok(forbidden());
    }
    let events = match meta::parse(&body) {
        Ok(e) => e,
        // Verified but unreadable: acknowledge, or Meta retries it for days.
        Err(e) => {
            tracing::warn!("whatsapp webhook: unreadable body: {e}");
            return Ok(StatusCode::OK.into_response());
        }
    };
    if !events.is_empty() {
        let now = state.clock.now();
        let mut tx = state.db.begin().await?;
        for e in &events {
            meta::apply_meta(&mut tx, e, now).await?;
        }
        tx.commit().await?;
    }
    Ok(StatusCode::OK.into_response())
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct UnsubscribeQuery {
    /// The person.
    pub u: Option<String>,
    /// The category (`reviews`, …).
    pub c: Option<String>,
    /// The channel (`email`).
    pub ch: Option<String>,
    /// The signature S1 put in the link.
    pub t: Option<String>,
}

/// A checked unsubscribe link.
struct Link {
    user: UserId,
    category: Category,
    channel: Channel,
    token: String,
}

fn link(state: &AppState, q: UnsubscribeQuery) -> Option<Link> {
    let user = UserId(q.u?.parse::<Uuid>().ok()?);
    let category = Category::parse(&q.c?)?;
    let channel = Channel::parse(&q.ch?)?;
    let token = q.t?;
    if token.is_empty()
        || token.len() > 100
        || !token
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    // S-4: the notifier's own secret; none set, no link is valid.
    let secret = state.config.notify_unsubscribe_secret.as_str();
    if secret.is_empty() {
        return None;
    }
    let key = notify::config::unsubscribe_key(secret);
    unsubscribe::check(&key, user, category, channel, &token).then_some(Link {
        user,
        category,
        channel,
        token,
    })
}

#[utoipa::path(
    post, path = "/api/notify/unsubscribe", tag = "notify",
    params(UnsubscribeQuery),
    responses((status = 204), (status = 404))
)]
async fn unsubscribe_one_click(
    State(state): State<AppState>,
    Query(q): Query<UnsubscribeQuery>,
) -> Result<Response, ApiError> {
    let Some(l) = link(&state, q) else {
        return Err(ApiError::NotFound);
    };
    let mut conn = state.db.acquire().await?;
    match unsubscribe::apply(&mut conn, l.user, l.category, l.channel).await? {
        Unsubscribed::Done => Ok(StatusCode::NO_CONTENT.into_response()),
        // P-7: the settings page's rule; the page says why in a sentence of its own.
        Unsubscribed::LastChannel => Err(ApiError::Unprocessable("last_channel")),
        Unsubscribed::NotFound => Err(ApiError::NotFound),
    }
}

#[utoipa::path(
    get, path = "/api/notify/unsubscribe", tag = "notify",
    params(UnsubscribeQuery),
    responses((status = 303, description = "To the confirmation page"), (status = 404))
)]
async fn unsubscribe_link(
    State(state): State<AppState>,
    Query(q): Query<UnsubscribeQuery>,
) -> Result<Response, ApiError> {
    let Some(l) = link(&state, q) else {
        return Err(ApiError::NotFound);
    };
    Ok(Redirect::to(&format!(
        "{}/unsubscribe?u={}&c={}&ch={}&t={}",
        state.config.app_origin,
        l.user,
        l.category.as_str(),
        l.channel.as_str(),
        l.token
    ))
    .into_response())
}

/// This module's slice of the OpenAPI contract (merged in `crate::openapi`).
#[derive(utoipa::OpenApi)]
#[openapi(paths(
    ses,
    whatsapp_verify,
    whatsapp,
    unsubscribe_one_click,
    unsubscribe_link
))]
pub struct Doc;
