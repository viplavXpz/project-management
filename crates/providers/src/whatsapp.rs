use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::{ProviderError, ProviderMessageId, Result};

/// A notification template send (Plan 7): an approved template in an explicit language, its
/// positional body parameters, and the dynamic suffix of its URL button ("Open").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateMessage {
    pub to_e164: String,
    pub template: String,
    pub language: String,
    pub body: Vec<String>,
    /// The dynamic part of the template's URL button (index 0), e.g. the notice id.
    pub url_suffix: Option<String>,
}

/// One body parameter of a sales template. Templates made with named parameters (such as
/// `cgi_call_followup`) need the name on the send; positional ones leave it empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateParam {
    pub name: Option<String>,
    pub value: String,
}

/// A downloaded WhatsApp picture, document or other media.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaBytes {
    pub bytes: Vec<u8>,
    pub content_type: String,
}

/// A free-text send recorded by the fake: (to, body).
pub type SentText = (String, String);

/// A sales template send recorded by the fake: (to, template, language, params).
pub type SentNamedTemplate = (String, String, String, Vec<TemplateParam>);

#[async_trait]
pub trait WhatsAppSender: Send + Sync {
    async fn send_template(
        &self,
        to_e164: &str,
        template: &str,
        params: Vec<String>,
    ) -> Result<ProviderMessageId>;

    /// Send a notification template. The default ignores the language and the button (for
    /// senders that only know the sign-in path); the real and fake senders override it.
    async fn send_message(&self, m: &TemplateMessage) -> Result<ProviderMessageId> {
        self.send_template(&m.to_e164, &m.template, m.body.clone())
            .await
    }

    /// Sales: free text, allowed only inside the 24 hours after the person's last message
    /// (the caller checks). Senders that only know the sign-in path refuse.
    async fn send_text(&self, to_e164: &str, body: &str) -> Result<ProviderMessageId> {
        let _ = (to_e164, body);
        Err(ProviderError::Unavailable(
            "free text is not supported by this sender".into(),
        ))
    }

    /// Sales: an approved template with named or positional parameters. The default sends the
    /// values by position.
    async fn send_named_template(
        &self,
        to_e164: &str,
        template: &str,
        language: &str,
        params: &[TemplateParam],
    ) -> Result<ProviderMessageId> {
        let _ = language;
        self.send_template(
            to_e164,
            template,
            params.iter().map(|p| p.value.clone()).collect(),
        )
        .await
    }

    /// Sales: download a picture or document a person sent (by Meta's media id).
    async fn media(&self, media_id: &str) -> Result<MediaBytes> {
        let _ = media_id;
        Err(ProviderError::Unavailable(
            "media is not supported by this sender".into(),
        ))
    }

    /// Sales: the sending number's quality rating (`GREEN`, `YELLOW`, `RED`).
    async fn quality_rating(&self) -> Result<String> {
        Err(ProviderError::Unavailable(
            "quality rating is not supported by this sender".into(),
        ))
    }
}

/// A recorded template send: (to, template, params).
pub type SentTemplate = (String, String, Vec<String>);

/// Test/dev sender that records template sends. Keeps only the newest
/// [`CAPTURE_LIMIT`](crate::CAPTURE_LIMIT) sends, so sign-in codes do not pile up in memory.
#[derive(Clone, Default)]
pub struct FakeWhatsApp {
    sent: Arc<Mutex<VecDeque<TemplateMessage>>>,
    count: Arc<AtomicUsize>,
    texts: Arc<Mutex<VecDeque<SentText>>>,
    named: Arc<Mutex<VecDeque<SentNamedTemplate>>>,
    /// Refusals queued for the next sales sends (free text and named templates), oldest first.
    refusals: Arc<Mutex<VecDeque<FakeRefusal>>>,
    /// Refusals queued for the next template sends (`send_template`, `send_message`).
    template_refusals: Arc<Mutex<VecDeque<FakeRefusal>>>,
    media: Arc<Mutex<Vec<(String, MediaBytes)>>>,
    rating: Arc<Mutex<Option<String>>>,
}

/// A failure a test queues on the fake ([`ProviderError`] is not `Clone`).
#[derive(Debug, Clone)]
pub enum FakeRefusal {
    Rejected(String),
    Unavailable(String),
}

impl FakeWhatsApp {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sent(&self) -> Vec<SentTemplate> {
        self.sent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|m| (m.to_e164.clone(), m.template.clone(), m.body.clone()))
            .collect()
    }

    /// Every recorded send in full (language and button suffix included). Sends made through
    /// `send_template` have an empty language and no suffix.
    pub fn messages(&self) -> Vec<TemplateMessage> {
        self.sent
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    fn record(&self, m: TemplateMessage) -> ProviderMessageId {
        let mut sent = self.sent.lock().unwrap_or_else(|e| e.into_inner());
        if sent.len() >= crate::CAPTURE_LIMIT {
            sent.pop_front();
        }
        sent.push_back(m);
        let n = self.count.fetch_add(1, Ordering::Relaxed) + 1;
        ProviderMessageId(format!("fake-wa-{n}"))
    }

    /// Forget every recorded send.
    pub fn clear(&self) {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.texts.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.named.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// The free-text sends (sales), oldest first: (to, body).
    pub fn texts(&self) -> Vec<SentText> {
        self.texts
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    /// The sales template sends, oldest first: (to, template, language, params).
    pub fn named_templates(&self) -> Vec<SentNamedTemplate> {
        self.named
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }

    /// Make the next sales send (free text or template) fail with `error`.
    pub fn refuse_next(&self, error: FakeRefusal) {
        self.refusals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(error);
    }

    /// Make the next template send (`send_template` or `send_message`: sign-in codes,
    /// invitations, notices) fail with `error`. Nothing is recorded for it.
    pub fn refuse_next_template(&self, error: FakeRefusal) {
        self.template_refusals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push_back(error);
    }

    fn next_template_refusal(&self) -> Option<ProviderError> {
        self.template_refusals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
            .map(|e| match e {
                FakeRefusal::Rejected(m) => ProviderError::Rejected(m),
                FakeRefusal::Unavailable(m) => ProviderError::Unavailable(m),
            })
    }

    /// A picture or document `media` will return for `media_id`.
    pub fn add_media(&self, media_id: &str, bytes: &[u8], content_type: &str) {
        self.media.lock().unwrap_or_else(|e| e.into_inner()).push((
            media_id.to_string(),
            MediaBytes {
                bytes: bytes.to_vec(),
                content_type: content_type.to_string(),
            },
        ));
    }

    /// The rating `quality_rating` answers (default `GREEN`).
    pub fn set_rating(&self, rating: Option<&str>) {
        *self.rating.lock().unwrap_or_else(|e| e.into_inner()) = rating.map(str::to_string);
    }

    fn next_refusal(&self) -> Option<ProviderError> {
        self.refusals
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pop_front()
            .map(|e| match e {
                FakeRefusal::Rejected(m) => ProviderError::Rejected(m),
                FakeRefusal::Unavailable(m) => ProviderError::Unavailable(m),
            })
    }

    fn next_id(&self) -> ProviderMessageId {
        let n = self.count.fetch_add(1, Ordering::Relaxed) + 1;
        ProviderMessageId(format!("fake-wa-{n}"))
    }
}

#[async_trait]
impl WhatsAppSender for FakeWhatsApp {
    async fn send_template(
        &self,
        to_e164: &str,
        template: &str,
        params: Vec<String>,
    ) -> Result<ProviderMessageId> {
        if let Some(e) = self.next_template_refusal() {
            return Err(e);
        }
        Ok(self.record(TemplateMessage {
            to_e164: to_e164.to_string(),
            template: template.to_string(),
            language: String::new(),
            body: params,
            url_suffix: None,
        }))
    }

    async fn send_message(&self, m: &TemplateMessage) -> Result<ProviderMessageId> {
        if let Some(e) = self.next_template_refusal() {
            return Err(e);
        }
        Ok(self.record(m.clone()))
    }

    async fn send_text(&self, to_e164: &str, body: &str) -> Result<ProviderMessageId> {
        if let Some(e) = self.next_refusal() {
            return Err(e);
        }
        let mut texts = self.texts.lock().unwrap_or_else(|e| e.into_inner());
        if texts.len() >= crate::CAPTURE_LIMIT {
            texts.pop_front();
        }
        texts.push_back((to_e164.to_string(), body.to_string()));
        drop(texts);
        Ok(self.next_id())
    }

    async fn send_named_template(
        &self,
        to_e164: &str,
        template: &str,
        language: &str,
        params: &[TemplateParam],
    ) -> Result<ProviderMessageId> {
        if let Some(e) = self.next_refusal() {
            return Err(e);
        }
        let mut named = self.named.lock().unwrap_or_else(|e| e.into_inner());
        if named.len() >= crate::CAPTURE_LIMIT {
            named.pop_front();
        }
        named.push_back((
            to_e164.to_string(),
            template.to_string(),
            language.to_string(),
            params.to_vec(),
        ));
        drop(named);
        Ok(self.next_id())
    }

    async fn media(&self, media_id: &str) -> Result<MediaBytes> {
        self.media
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(id, _)| id == media_id)
            .map(|(_, m)| m.clone())
            .ok_or_else(|| ProviderError::Rejected("unknown media".into()))
    }

    async fn quality_rating(&self) -> Result<String> {
        Ok(self
            .rating
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .unwrap_or_else(|| "GREEN".to_string()))
    }
}

/// Settings for [`MetaCloudWhatsApp`].
#[derive(Clone)]
pub struct MetaConfig {
    /// `https://graph.facebook.com` in production; a local mock in tests.
    pub base_url: String,
    /// Graph API version, e.g. `v23.0`.
    pub api_version: String,
    pub phone_number_id: String,
    /// System-user access token (secret).
    pub token: String,
    /// Name of the approved *authentication* template used for sign-in codes. Sends of this
    /// template carry the copy-code button parameter.
    pub otp_template: String,
    /// Language code of the OTP template, e.g. `en` or `en_US` (must match the approved template).
    pub language: String,
    /// Language code used for every other template (the invitation), which is approved
    /// separately and may differ from the OTP template's.
    pub invite_language: String,
}

impl std::fmt::Debug for MetaConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MetaConfig")
            .field("base_url", &self.base_url)
            .field("api_version", &self.api_version)
            .field("phone_number_id", &self.phone_number_id)
            .field("token", &"<redacted>")
            .field("otp_template", &self.otp_template)
            .field("language", &self.language)
            .field("invite_language", &self.invite_language)
            .finish()
    }
}

/// WhatsApp Cloud API sender: `POST {base}/{version}/{phone_number_id}/messages`.
#[derive(Debug, Clone)]
pub struct MetaCloudWhatsApp {
    http: reqwest::Client,
    cfg: MetaConfig,
}

impl MetaCloudWhatsApp {
    pub fn new(cfg: MetaConfig) -> Result<MetaCloudWhatsApp> {
        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|e| ProviderError::Unavailable(format!("http client: {}", e.without_url())))?;
        Ok(MetaCloudWhatsApp { http, cfg })
    }

    /// The JSON request body for a template send.
    ///
    /// Body parameters are `params` in order. For the authentication (sign-in code) template,
    /// the copy-code button (`sub_type: url`, index 0) also gets the code, `params[0]`, as the
    /// Cloud API requires for authentication templates with a copy-code button.
    pub fn message_body(&self, to_e164: &str, template: &str, params: &[String]) -> Value {
        let text = |p: &String| json!({"type": "text", "text": p});
        let mut components = vec![json!({
            "type": "body",
            "parameters": params.iter().map(text).collect::<Vec<_>>(),
        })];
        // No sign-in template configured: nothing is the OTP template.
        let is_otp = !self.cfg.otp_template.is_empty() && template == self.cfg.otp_template;
        let language = if is_otp {
            &self.cfg.language
        } else {
            &self.cfg.invite_language
        };
        if is_otp && let Some(code) = params.first() {
            components.push(json!({
                "type": "button",
                "sub_type": "url",
                "index": "0",
                "parameters": [text(code)],
            }));
        }
        envelope(to_e164, template, language, components)
    }

    /// The JSON request body for a notification template (Plan 7): body parameters in order,
    /// the message's own language, and the URL button (index 0) with its dynamic suffix.
    pub fn template_message_body(&self, m: &TemplateMessage) -> Value {
        let text = |p: &String| json!({"type": "text", "text": p});
        let mut components = vec![json!({
            "type": "body",
            "parameters": m.body.iter().map(text).collect::<Vec<_>>(),
        })];
        if let Some(suffix) = &m.url_suffix {
            components.push(json!({
                "type": "button",
                "sub_type": "url",
                "index": "0",
                "parameters": [text(suffix)],
            }));
        }
        envelope(&m.to_e164, &m.template, &m.language, components)
    }

    /// The JSON request body for a free-text send (inside the 24-hour window).
    pub fn text_body(&self, to_e164: &str, body: &str) -> Value {
        json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": to_e164.trim_start_matches('+'),
            "type": "text",
            "text": {"preview_url": false, "body": body},
        })
    }

    /// The JSON request body for a sales template: body parameters in order, each with its
    /// `parameter_name` when the template was made with named parameters.
    pub fn named_template_body(
        &self,
        to_e164: &str,
        template: &str,
        language: &str,
        params: &[TemplateParam],
    ) -> Value {
        let parameters: Vec<Value> = params
            .iter()
            .map(|p| match &p.name {
                Some(n) => json!({"type": "text", "parameter_name": n, "text": p.value}),
                None => json!({"type": "text", "text": p.value}),
            })
            .collect();
        envelope(
            to_e164,
            template,
            language,
            vec![json!({"type": "body", "parameters": parameters})],
        )
    }

    fn graph_url(&self, tail: &str) -> String {
        format!(
            "{}/{}/{}",
            self.cfg.base_url.trim_end_matches('/'),
            self.cfg.api_version,
            tail
        )
    }

    async fn get_json(&self, url: &str) -> Result<Value> {
        let res = self
            .http
            .get(url)
            .bearer_auth(&self.cfg.token)
            .send()
            .await
            .map_err(|e| {
                ProviderError::Unavailable(format!("whatsapp request failed: {}", e.without_url()))
            })?;
        let status = res.status();
        let body: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let code = body["error"]["code"].as_i64().unwrap_or(0);
            let detail = format!("whatsapp http {}, meta error {code}/0", status.as_u16());
            return Err(if meta_error_is_transient(status.as_u16(), code) {
                ProviderError::Unavailable(detail)
            } else {
                ProviderError::Rejected(detail)
            });
        }
        Ok(body)
    }

    async fn post(&self, body: &Value) -> Result<ProviderMessageId> {
        let url = format!(
            "{}/{}/{}/messages",
            self.cfg.base_url.trim_end_matches('/'),
            self.cfg.api_version,
            self.cfg.phone_number_id
        );
        let res = self
            .http
            .post(url)
            .bearer_auth(&self.cfg.token)
            .json(body)
            .send()
            .await
            .map_err(|e| {
                // A connection that never opened sent nothing ([`surely_not_sent`]).
                let what = if e.is_connect() {
                    CONNECT_FAILED
                } else {
                    "whatsapp request failed"
                };
                ProviderError::Unavailable(format!("{what}: {}", e.without_url()))
            })?;
        let status = res.status();
        // Error bodies are reduced to the numeric error codes: the message text may echo
        // request content (such as the code), which must never reach a log.
        let body: Value = res.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            let code = body["error"]["code"].as_i64().unwrap_or(0);
            let sub = body["error"]["error_subcode"].as_i64().unwrap_or(0);
            let detail = format!("whatsapp http {}, meta error {code}/{sub}", status.as_u16());
            return Err(if meta_error_is_transient(status.as_u16(), code) {
                ProviderError::Unavailable(detail)
            } else {
                ProviderError::Rejected(detail)
            });
        }
        // Meta said yes (a 2xx) but the answer can't be read, or has no id: it may well have gone,
        // so it is never reported as a refusal that invites a second copy (round 5, 4.2).
        match body["messages"][0]["id"].as_str() {
            Some(id) => Ok(ProviderMessageId(id.to_string())),
            None => Err(ProviderError::Unavailable(ACCEPTED_UNREADABLE.into())),
        }
    }
}

/// A send Meta answered with a 2xx whose body is unreadable or has no message id: it may have
/// gone ([`surely_not_sent`] is false for it).
pub const ACCEPTED_UNREADABLE: &str =
    "whatsapp accepted the send but its answer had no message id: may have gone";

/// Meta said yes to the send (a 2xx) but gave no message id ([`ACCEPTED_UNREADABLE`]): it most
/// likely went, so the studio notifier records it as sent, unconfirmed, and never sends it again
/// (round 6, 4.1).
pub fn accepted_unreadable(e: &ProviderError) -> bool {
    matches!(e, ProviderError::Unavailable(m) if m == ACCEPTED_UNREADABLE)
}

fn envelope(to_e164: &str, template: &str, language: &str, components: Vec<Value>) -> Value {
    json!({
        "messaging_product": "whatsapp",
        "recipient_type": "individual",
        "to": to_e164.trim_start_matches('+'),
        "type": "template",
        "template": {
            "name": template,
            "language": {"code": language},
            "components": components,
        }
    })
}

/// Whether a failed Cloud API call is worth retrying (review O3-4): any 5xx or 429, and the
/// rate-limit and temporary-failure error codes, which Meta answers with a 400:
/// 130429 (throughput reached), 131056 (too many messages to this number), 131048 (spam rate
/// limit), 4 / 80007 (app or account rate limit), 1 / 2 / 131000 / 131016 (unknown or temporary
/// service error). Everything else (an invalid number, a template problem) is final.
/// How a send that never reached Meta (the connection did not open) begins.
pub const CONNECT_FAILED: &str = "whatsapp connect failed";

/// Meta surely sent nothing: the connection never opened, or Meta said "too many requests"
/// (HTTP 429, or its rate-limit codes). Any other `Unavailable` (a timeout, a dropped
/// connection, a 5xx) may come after Meta took the message, so it is not sent again (round 2,
/// 5.8). A refusal sent nothing either.
pub fn surely_not_sent(e: &ProviderError) -> bool {
    match e {
        ProviderError::Rejected(_) => true,
        ProviderError::Unavailable(m) => {
            m.starts_with(CONNECT_FAILED)
                || m.starts_with("whatsapp http 429")
                || RATE_LIMIT_CODES
                    .iter()
                    .any(|c| m.contains(&format!("meta error {c}/")))
        }
    }
}

/// Meta's "too many" codes: nothing was sent, try again later. The one list both
/// [`surely_not_sent`] and [`meta_error_is_transient`] read (round 3, 5.6: 131048, the spam
/// rate limit, was retried by one and "may have gone" to the other, so never sent).
pub const RATE_LIMIT_CODES: [i64; 5] = [4, 80007, 130429, 131048, 131056];

pub fn meta_error_is_transient(http_status: u16, code: i64) -> bool {
    http_status == 429
        || http_status >= 500
        || RATE_LIMIT_CODES.contains(&code)
        || matches!(code, 1 | 2 | 131000 | 131016)
}

#[async_trait]
impl WhatsAppSender for MetaCloudWhatsApp {
    async fn send_template(
        &self,
        to_e164: &str,
        template: &str,
        params: Vec<String>,
    ) -> Result<ProviderMessageId> {
        self.post(&self.message_body(to_e164, template, &params))
            .await
    }

    async fn send_message(&self, m: &TemplateMessage) -> Result<ProviderMessageId> {
        self.post(&self.template_message_body(m)).await
    }

    async fn send_text(&self, to_e164: &str, body: &str) -> Result<ProviderMessageId> {
        self.post(&self.text_body(to_e164, body)).await
    }

    async fn send_named_template(
        &self,
        to_e164: &str,
        template: &str,
        language: &str,
        params: &[TemplateParam],
    ) -> Result<ProviderMessageId> {
        self.post(&self.named_template_body(to_e164, template, language, params))
            .await
    }

    async fn media(&self, media_id: &str) -> Result<MediaBytes> {
        // Meta's media ids are digits; refuse anything else before it reaches a URL.
        if media_id.is_empty()
            || !media_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            return Err(ProviderError::Rejected("bad media id".into()));
        }
        let info = self.get_json(&self.graph_url(media_id)).await?;
        let url = info["url"]
            .as_str()
            .ok_or_else(|| ProviderError::Rejected("whatsapp media without a url".into()))?;
        let res = self
            .http
            .get(url)
            .bearer_auth(&self.cfg.token)
            .send()
            .await
            .map_err(|e| {
                ProviderError::Unavailable(format!("whatsapp media failed: {}", e.without_url()))
            })?;
        let status = res.status();
        if !status.is_success() {
            let detail = format!("whatsapp media http {}", status.as_u16());
            return Err(if meta_error_is_transient(status.as_u16(), 0) {
                ProviderError::Unavailable(detail)
            } else {
                ProviderError::Rejected(detail)
            });
        }
        let content_type = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .or_else(|| info["mime_type"].as_str().map(str::to_string))
            .unwrap_or_else(|| "application/octet-stream".to_string());
        let bytes = res.bytes().await.map_err(|e| {
            ProviderError::Unavailable(format!("whatsapp media failed: {}", e.without_url()))
        })?;
        Ok(MediaBytes {
            bytes: bytes.to_vec(),
            content_type,
        })
    }

    async fn quality_rating(&self) -> Result<String> {
        let url = format!(
            "{}?fields=quality_rating",
            self.graph_url(&self.cfg.phone_number_id)
        );
        let body = self.get_json(&url).await?;
        body["quality_rating"]
            .as_str()
            .map(str::to_ascii_uppercase)
            .ok_or_else(|| ProviderError::Rejected("whatsapp response without a rating".into()))
    }
}

/// The Meta error code inside a provider error's text (`... meta error 131047/0`), when there
/// is one. The sales screens turn it into plain words.
pub fn refusal_code(detail: &str) -> Option<i64> {
    let (_, tail) = detail.split_once("meta error ")?;
    let digits: String = tail.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|c: &i64| *c != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn meta() -> MetaCloudWhatsApp {
        MetaCloudWhatsApp::new(MetaConfig {
            base_url: "http://127.0.0.1:1".into(),
            api_version: "v23.0".into(),
            phone_number_id: "111".into(),
            token: "t".into(),
            otp_template: "otp".into(),
            language: "en".into(),
            invite_language: "en".into(),
        })
        .unwrap()
    }

    /// Round 2 (5.8): only a send that surely reached nobody is worth sending again.
    #[tokio::test]
    async fn only_a_send_that_never_reached_meta_is_surely_not_sent() {
        // Nothing listens on port 1: the connection never opens.
        let e = meta()
            .send_named_template("+919800000001", "meeting_reminder", "en", &[])
            .await
            .unwrap_err();
        assert!(surely_not_sent(&e), "{e}");
        for (detail, sure) in [
            ("whatsapp http 429, meta error 130429/0", true),
            ("whatsapp http 400, meta error 131056/0", true),
            ("whatsapp http 400, meta error 131048/0", true),
            ("whatsapp http 400, meta error 4/0", true),
            ("whatsapp http 400, meta error 14/0", false),
            ("whatsapp request failed: operation timed out", false),
            ("whatsapp http 503, meta error 0/0", false),
            ("whatsapp http 500, meta error 131000/0", false),
        ] {
            assert_eq!(
                surely_not_sent(&ProviderError::Unavailable(detail.into())),
                sure,
                "{detail}"
            );
        }
        assert!(surely_not_sent(&ProviderError::Rejected("x".into())));
    }

    /// Meta at `base` answers every send with HTTP `status` and the raw `body`.
    async fn meta_answering(status: u16, body: &'static str) -> MetaCloudWhatsApp {
        use axum::http::StatusCode;
        let app = axum::Router::new().fallback(axum::routing::any(move || async move {
            (StatusCode::from_u16(status).unwrap(), body)
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        MetaCloudWhatsApp::new(MetaConfig {
            base_url: format!("http://{addr}"),
            api_version: "v23.0".into(),
            phone_number_id: "111".into(),
            token: "t".into(),
            otp_template: "otp".into(),
            language: "en".into(),
            invite_language: "en".into(),
        })
        .unwrap()
    }

    /// Round 5 (4.2): a 2xx Meta answered with an unreadable body, or one without an id, may
    /// have gone: never a refusal, never "surely not sent".
    #[tokio::test]
    async fn a_yes_with_an_unreadable_answer_may_have_gone() {
        for body in ["not json at all", "{}", r#"{"messages":[]}"#] {
            let e = meta_answering(200, body)
                .await
                .send_text("+919800000001", "Hi")
                .await
                .unwrap_err();
            assert!(
                matches!(&e, ProviderError::Unavailable(m) if m == ACCEPTED_UNREADABLE),
                "{body}: {e:?}"
            );
            assert!(!surely_not_sent(&e), "{body}");
            assert!(accepted_unreadable(&e), "{body}");
        }
        // A readable yes still gives the id; a 400 is still a refusal.
        let id = meta_answering(200, r#"{"messages":[{"id":"wamid.ok"}]}"#)
            .await
            .send_text("+919800000001", "Hi")
            .await
            .unwrap();
        assert_eq!(id.0, "wamid.ok");
        let e = meta_answering(400, r#"{"error":{"code":131026}}"#)
            .await
            .send_text("+919800000001", "Hi")
            .await
            .unwrap_err();
        assert!(matches!(e, ProviderError::Rejected(_)), "{e:?}");
        assert!(!accepted_unreadable(&e));
        assert!(!accepted_unreadable(&ProviderError::Unavailable(
            "whatsapp request failed: operation timed out".into()
        )));
    }

    #[test]
    fn a_free_text_body_has_the_cloud_api_shape() {
        let b = meta().text_body("+919876501234", "Hello there");
        assert_eq!(b["messaging_product"], "whatsapp");
        assert_eq!(b["to"], "919876501234");
        assert_eq!(b["type"], "text");
        assert_eq!(b["text"]["body"], "Hello there");
        assert_eq!(b["text"]["preview_url"], false);
    }

    #[test]
    fn a_named_template_carries_each_parameter_name() {
        let params = [
            TemplateParam {
                name: Some("customer_name".into()),
                value: "Anita".into(),
            },
            TemplateParam {
                name: Some("sender_name".into()),
                value: "Ravi".into(),
            },
        ];
        let b = meta().named_template_body("+919876501234", "cgi_call_followup", "en", &params);
        let p = &b["template"]["components"][0]["parameters"];
        assert_eq!(b["template"]["name"], "cgi_call_followup");
        assert_eq!(b["template"]["language"]["code"], "en");
        assert_eq!(p[0]["parameter_name"], "customer_name");
        assert_eq!(p[0]["text"], "Anita");
        assert_eq!(p[1]["parameter_name"], "sender_name");
        // A positional template has no names.
        let params = [TemplateParam {
            name: None,
            value: "Anita".into(),
        }];
        let b = meta().named_template_body("+91987", "intro", "en", &params);
        assert!(
            b["template"]["components"][0]["parameters"][0]
                .get("parameter_name")
                .is_none()
        );
    }

    #[test]
    fn the_meta_error_code_is_read_from_the_detail() {
        assert_eq!(
            refusal_code("whatsapp http 400, meta error 131047/0"),
            Some(131047)
        );
        assert_eq!(refusal_code("whatsapp http 400, meta error 0/0"), None);
        assert_eq!(refusal_code("something else"), None);
    }

    #[tokio::test]
    async fn the_fake_records_texts_and_refuses_on_request() {
        let wa = FakeWhatsApp::new();
        let id = wa.send_text("+919876501234", "Hi").await.unwrap();
        assert_eq!(id.0, "fake-wa-1");
        assert_eq!(
            wa.texts(),
            [("+919876501234".to_string(), "Hi".to_string())]
        );
        wa.refuse_next(FakeRefusal::Rejected(
            "whatsapp http 400, meta error 131056/0".into(),
        ));
        assert!(wa.send_text("+919876501234", "Again").await.is_err());
        assert_eq!(wa.texts().len(), 1);
        assert_eq!(wa.quality_rating().await.unwrap(), "GREEN");
    }
}
