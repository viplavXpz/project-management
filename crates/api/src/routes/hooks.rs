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
use db::sales::chat::inbound;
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
        let sales = SalesSide::new(&state, &body);
        let mut sales_failed = false;
        let mut tx = state.db.begin().await?;
        for e in &events {
            // The sales side first (lane D): it stores what belongs to a sales person and tells
            // whether the studio should hear of it too. The portal's own handling is the same as
            // ever for everything else.
            let forward = match sales.handle(e, now, &mut tx).await {
                Ok(forward) => forward,
                Err(err) => {
                    tracing::error!("sales whatsapp handling failed: {err}");
                    sales_failed = true;
                    true
                }
            };
            if forward {
                meta::apply_meta(&mut tx, e, now).await?;
            }
        }
        tx.commit().await?;
        // Nothing of the studio's was lost; Meta sends it again so the sales side is saved (a
        // repeat is stored once).
        if sales_failed {
            return Err(ApiError::Internal("sales_whatsapp_failed"));
        }
    }
    Ok(StatusCode::OK.into_response())
}

/// The sales side of the shared WhatsApp number (lane D, design §8.4): a message from a sales
/// person's number goes to their thread and their rep's Inbox; a delivery status of a sales
/// message updates its ticks. Each runs in its own transaction in the sales system context (the
/// webhook has no signed-in user); the portal's handling happens in the caller's transaction.
struct SalesSide<'a> {
    state: &'a AppState,
    details: Vec<meta::InboundDetail>,
}

impl<'a> SalesSide<'a> {
    fn new(state: &'a AppState, body: &[u8]) -> Self {
        SalesSide {
            state,
            details: meta::parse_details(body),
        }
    }

    /// The only studio, when there is exactly one (the sales side needs a studio to work in).
    async fn studio(&self) -> Option<domain::ids::StudioId> {
        db::users::single_studio_id(&self.state.db).await.ok()
    }

    /// Handle `e` for sales. Answers whether the portal should handle it too.
    async fn handle(
        &self,
        e: &meta::MetaEvent,
        now: chrono::DateTime<chrono::Utc>,
        portal: &mut sqlx::PgConnection,
    ) -> Result<bool, sqlx::Error> {
        let Some(studio) = self.studio().await else {
            return Ok(true);
        };
        match e {
            meta::MetaEvent::Inbound {
                message_id,
                from_e164,
                text,
            } => {
                let detail = self.details.iter().find(|d| &d.message_id == message_id);
                let kind = detail.map_or("text", |d| d.kind.as_str());
                let is_text = matches!(kind, "text" | "button");
                let msg = inbound::InboundMessage {
                    wa_message_id: message_id.clone(),
                    from_e164: from_e164.clone(),
                    kind: kind.to_string(),
                    text: if is_text {
                        text.clone()
                    } else {
                        detail.and_then(|d| d.caption.clone()).unwrap_or_default()
                    },
                    media_id: detail.and_then(|d| d.media_id.clone()),
                    mime_type: detail.and_then(|d| d.mime_type.clone()),
                    file_name: detail.and_then(|d| d.file_name.clone()),
                    sent_at: detail
                        .and_then(|d| d.timestamp)
                        .and_then(|t| chrono::DateTime::from_timestamp(t, 0)),
                };
                let payload = detail.and_then(|d| d.button_payload.as_deref());
                let stop = (is_text && meta::is_stop(text)) || is_stop_button(kind, text, payload);
                let handled = db::sales::with_system(&self.state.db, studio, async |c| {
                    inbound::sales_inbound(c, studio, &msg, stop, now).await
                })
                .await?;
                Ok(handled.forward_to_studio())
            }
            meta::MetaEvent::Status {
                message_id,
                status,
                error_code,
            } => {
                if !matches!(status.as_str(), "sent" | "delivered" | "read" | "failed") {
                    return Ok(true);
                }
                let ours = db::sales::with_system(&self.state.db, studio, async |c| {
                    inbound::sales_status(c, studio, message_id, status, *error_code, now).await
                })
                .await?;
                if ours {
                    return Ok(false);
                }
                // Not a sales message we know: the portal's own send, or a sales message whose
                // id we have not saved yet. The portal looks first; if it is not its own, the
                // status waits for the sales message.
                if meta::apply_status(portal, message_id, status, *error_code, now).await? {
                    return Ok(false);
                }
                db::sales::with_system(&self.state.db, studio, async |c| {
                    inbound::park_status(c, studio, message_id, status, *error_code, now).await
                })
                .await?;
                Ok(false)
            }
            meta::MetaEvent::Preference { .. } => {
                db::sales::with_system(&self.state.db, studio, async |c| {
                    marketing_preference(c, studio, e, now).await
                })
                .await?;
                Ok(false)
            }
        }
    }
}

/// What the lead's history says when they stop marketing messages in WhatsApp itself (B14), or
/// a send fails with Meta's 131050 (B18).
pub use domain::sales::chat::refusal::STOPPED_MARKETING;
/// ... and when they turn them back on: logged only; a rep may turn WhatsApp back on (B6).
pub const RESUMED_MARKETING: &str =
    "Turned marketing messages back on in WhatsApp. WhatsApp stays off until a rep turns it on.";

/// The part of a preference query that keeps each event to one line per person (round 5, 4.1),
/// with `$3` Meta's timestamp (null when Meta gave none) and `$4` the value: an event with a
/// timestamp is new unless that person already has a line with the same value and timestamp; one
/// without is new unless it says what that person's latest preference line already says. A stop
/// without a timestamp is also new when a rep turned WhatsApp back on (B6) after that latest line:
/// the person stopped again, and is not opted out now (round 6, 4.7).
const NEW_PREFERENCE: &str = "\
    and case when $3::bigint is null then \
      coalesce((select t.data ->> 'wa_preference' from app.sales_timeline t \
        where t.person_id = p.id and t.kind = 'whatsapp' and t.data ? 'wa_preference' \
        order by t.at desc, t.id desc limit 1), '') <> $4::text \
      or ($4::text = 'stop' and not p.whatsapp_opt_out and exists ( \
        select 1 from app.sales_timeline c \
        where c.person_id = p.id and c.kind = 'change' \
          and c.data ->> 'field' = 'whatsapp_opt_out' and c.data -> 'to' = 'false'::jsonb \
          and c.at > (select t.at from app.sales_timeline t \
            where t.person_id = p.id and t.kind = 'whatsapp' and t.data ? 'wa_preference' \
            order by t.at desc, t.id desc limit 1))) \
    else not exists (select 1 from app.sales_timeline t \
        where t.person_id = p.id and t.kind = 'whatsapp' \
          and t.data ->> 'wa_preference' = $4::text and t.data -> 'wa_at' = to_jsonb($3::bigint)) \
    end";

/// Meta's `user_preferences` signal for a sales person's number (B14, the owner, 26 Dec): a
/// "stop" of marketing messages opts everyone in the book with that number out of WhatsApp, with
/// a line on their history, as B13's button tap does. A "resume" is only logged, for a lead who
/// is opted out: it never opts them back in. Meta sending the same event again writes nothing
/// more, and a stop sent again after a rep turned WhatsApp back on (B6) does not undo the rep's
/// choice: a stop older than the rep's change is skipped (round 5, 4.1).
async fn marketing_preference(
    c: &mut sqlx::PgConnection,
    studio: domain::ids::StudioId,
    e: &meta::MetaEvent,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), sqlx::Error> {
    use domain::sales::ids::SalesPersonId;
    use domain::sales::timeline::{EntryKind, NewEntry};
    let meta::MetaEvent::Preference {
        from_e164,
        category,
        value,
        at,
    } = e
    else {
        return Ok(());
    };
    if category != "marketing_messages" || !matches!(value.as_str(), "stop" | "resume") {
        return Ok(());
    }
    let stop = e.stops_marketing();
    let stamp = *at;
    let at = stamp
        .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
        .map_or(now, |t| t.min(now));
    let value = if stop { "stop" } else { "resume" };
    // Opted out at once (a stop), or the opted-out people a resume concerns; each once per
    // event (Meta retries). The number is matched within the studio, as its index is (4.4).
    let ids: Vec<Uuid> = if stop {
        sqlx::query_scalar(&format!(
            "update app.sales_people p set whatsapp_opt_out = true, updated_at = $5 \
             where p.studio_id = $1 and not p.whatsapp_opt_out and exists ( \
               select 1 from app.sales_phones ph \
               where ph.studio_id = $1 and ph.person_id = p.id and ph.e164 = $2) \
             {NEW_PREFERENCE} \
             and not exists (select 1 from app.sales_timeline t \
               where t.person_id = p.id and t.kind = 'change' \
                 and t.data ->> 'field' = 'whatsapp_opt_out' and t.data -> 'to' = 'false'::jsonb \
                 and t.at > $6) \
             returning p.id"
        ))
        .bind(studio.as_uuid())
        .bind(from_e164)
        .bind(stamp)
        .bind(value)
        .bind(now)
        .bind(at)
        .fetch_all(&mut *c)
        .await?
    } else {
        sqlx::query_scalar(&format!(
            "select p.id from app.sales_people p \
             where p.studio_id = $1 and p.whatsapp_opt_out and exists ( \
               select 1 from app.sales_phones ph \
               where ph.studio_id = $1 and ph.person_id = p.id and ph.e164 = $2) \
             {NEW_PREFERENCE}"
        ))
        .bind(studio.as_uuid())
        .bind(from_e164)
        .bind(stamp)
        .bind(value)
        .fetch_all(&mut *c)
        .await?
    };
    for id in ids {
        let person = SalesPersonId(id);
        db::sales::timeline::add(
            c,
            studio,
            &NewEntry {
                person,
                at,
                actor: None,
                kind: EntryKind::WhatsApp,
                summary: if stop {
                    STOPPED_MARKETING
                } else {
                    RESUMED_MARKETING
                }
                .into(),
                data: if stop {
                    serde_json::json!({ "opt_out": true, "wa_preference": value, "wa_at": stamp })
                } else {
                    serde_json::json!({ "wa_preference": value, "wa_at": stamp })
                },
                ref_id: None,
            },
        )
        .await?;
        let owner = db::sales::people::person(c, person)
            .await?
            .and_then(|p| p.owner());
        db::sales::people::hint_person(c, studio, owner, person).await?;
    }
    Ok(())
}

/// Meta's own opt-out button on marketing messages, "Stop promotions" (B13, the owner, 25 Dec):
/// a tap on it opts the lead out. Only as a tapped button (`button`, a template's quick reply),
/// matched whole; the same words typed as a message stay an ordinary reply a person reads (B7).
/// Round 4 (6.5): told apart by its payload too, which stays the same whatever language the
/// template's label is in. Case is ignored.
pub fn is_stop_button(kind: &str, text: &str, payload: Option<&str>) -> bool {
    if kind != "button" {
        return false;
    }
    let is = |s: &str, words: &[&str]| words.iter().any(|w| s.trim().eq_ignore_ascii_case(w));
    is(text, &STOP_BUTTON_LABELS) || payload.is_some_and(|p| is(p, &STOP_BUTTON_PAYLOADS))
}

/// The opt-out button's label as Meta shows it.
pub const STOP_BUTTON_LABELS: [&str; 1] = ["stop promotions"];
/// Its payload: the marketing opt-out button's own, or its label as a payload.
pub const STOP_BUTTON_PAYLOADS: [&str; 3] =
    ["marketing_opt_out", "stop_promotions", "stop promotions"];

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

#[cfg(test)]
mod tests {
    use super::is_stop_button;

    /// B13: only Meta's button, tapped, and only its own words.
    #[test]
    fn only_a_tapped_stop_promotions_button_stops() {
        assert!(is_stop_button("button", "Stop promotions", None));
        assert!(is_stop_button("button", " STOP PROMOTIONS ", None));
        assert!(!is_stop_button("text", "Stop promotions", None));
        assert!(!is_stop_button("button", "Stop promotions please", None));
        assert!(!is_stop_button("button", "Yes, interested", None));
    }

    /// Round 4 (6.5): the button in another language is known by its payload; a typed message
    /// never is, and another button's payload is not.
    #[test]
    fn the_opt_out_button_is_known_by_its_payload_in_any_language() {
        assert!(is_stop_button(
            "button",
            "प्रचार बंद करें",
            Some("MARKETING_OPT_OUT")
        ));
        assert!(is_stop_button(
            "button",
            "Werbung stoppen",
            Some("Stop_Promotions")
        ));
        assert!(!is_stop_button(
            "text",
            "Werbung stoppen",
            Some("MARKETING_OPT_OUT")
        ));
        assert!(!is_stop_button("button", "Yes, interested", Some("YES")));
    }
}
