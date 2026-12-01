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
}

/// A recorded template send: (to, template, params).
pub type SentTemplate = (String, String, Vec<String>);

/// Test/dev sender that records template sends. Keeps only the newest
/// [`CAPTURE_LIMIT`](crate::CAPTURE_LIMIT) sends, so sign-in codes do not pile up in memory.
#[derive(Clone, Default)]
pub struct FakeWhatsApp {
    sent: Arc<Mutex<VecDeque<TemplateMessage>>>,
    count: Arc<AtomicUsize>,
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
        Ok(self.record(TemplateMessage {
            to_e164: to_e164.to_string(),
            template: template.to_string(),
            language: String::new(),
            body: params,
            url_suffix: None,
        }))
    }

    async fn send_message(&self, m: &TemplateMessage) -> Result<ProviderMessageId> {
        Ok(self.record(m.clone()))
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
        let is_otp = template == self.cfg.otp_template;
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
                ProviderError::Unavailable(format!("whatsapp request failed: {}", e.without_url()))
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
        match body["messages"][0]["id"].as_str() {
            Some(id) => Ok(ProviderMessageId(id.to_string())),
            None => Err(ProviderError::Rejected(
                "whatsapp response without message id".into(),
            )),
        }
    }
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
pub fn meta_error_is_transient(http_status: u16, code: i64) -> bool {
    http_status == 429
        || http_status >= 500
        || matches!(
            code,
            1 | 2 | 4 | 80007 | 130429 | 131000 | 131016 | 131048 | 131056
        )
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
}
