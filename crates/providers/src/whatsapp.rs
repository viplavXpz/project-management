use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::{Value, json};

use crate::{ProviderError, ProviderMessageId, Result};

#[async_trait]
pub trait WhatsAppSender: Send + Sync {
    async fn send_template(
        &self,
        to_e164: &str,
        template: &str,
        params: Vec<String>,
    ) -> Result<ProviderMessageId>;
}

/// A recorded template send: (to, template, params).
pub type SentTemplate = (String, String, Vec<String>);

/// Test/dev sender that records template sends.
#[derive(Clone, Default)]
pub struct FakeWhatsApp {
    sent: Arc<Mutex<Vec<SentTemplate>>>,
}

impl FakeWhatsApp {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sent(&self) -> Vec<SentTemplate> {
        self.sent.lock().unwrap_or_else(|e| e.into_inner()).clone()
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
        let mut sent = self.sent.lock().unwrap_or_else(|e| e.into_inner());
        sent.push((to_e164.to_string(), template.to_string(), params));
        Ok(ProviderMessageId(format!("fake-wa-{}", sent.len())))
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
    /// Template language code, e.g. `en` or `en_US` (must match the approved template).
    pub language: String,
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
        if template == self.cfg.otp_template
            && let Some(code) = params.first()
        {
            components.push(json!({
                "type": "button",
                "sub_type": "url",
                "index": "0",
                "parameters": [text(code)],
            }));
        }
        json!({
            "messaging_product": "whatsapp",
            "recipient_type": "individual",
            "to": to_e164.trim_start_matches('+'),
            "type": "template",
            "template": {
                "name": template,
                "language": {"code": self.cfg.language},
                "components": components,
            }
        })
    }
}

#[async_trait]
impl WhatsAppSender for MetaCloudWhatsApp {
    async fn send_template(
        &self,
        to_e164: &str,
        template: &str,
        params: Vec<String>,
    ) -> Result<ProviderMessageId> {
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
            .json(&self.message_body(to_e164, template, &params))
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
            return Err(if status.is_server_error() || status.as_u16() == 429 {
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
